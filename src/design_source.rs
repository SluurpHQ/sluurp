//! What Hawkeye reads of an app and writes back: its pages with their addresses (`GET /_/design-files`), a file's
//! text with each element's span (`GET /_/design-source`), and a file written whole while developing
//! (`PUT /_/design-source`), the code beside the canvas and its undo. An element is named as `data-src` names it
//! (see `design_marks`): its file and its byte offset there.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use oxc::allocator::Allocator;
use oxc::ast::ast::JSXElement;
use oxc::ast_visit::{Visit, walk};
use oxc::parser::Parser;
use oxc::span::SourceType;
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;

const SOURCE_KINDS: &[&str] = &[".tsx", ".jsx", ".ts", ".js", ".md", ".css", ".json", ".html"];

/// `file` (as the app has it) in the app at `/`, when it is one of the app's sources and stays in the app.
fn app_file(state: &crate::api::AppState, file: &str) -> Option<PathBuf> {
    let safe = SOURCE_KINDS.iter().any(|k| file.ends_with(k))
        && !file.contains(['\\', ':'])
        && file.split('/').all(|p| !p.is_empty() && p != "." && p != "..");
    if !safe {
        return None;
    }
    state.public_dir.as_ref().map(|d| d.join(file))
}

struct Spans(Vec<(u32, u32)>);
impl<'a> Visit<'a> for Spans {
    fn visit_jsx_element(&mut self, e: &JSXElement<'a>) {
        self.0.push((e.span.start, e.span.end));
        walk::walk_jsx_element(self, e);
    }
}

/// A Markdown page's blocks, as offsets into the whole file.
fn md_blocks(source: &str) -> Vec<(usize, usize)> {
    let (_, body) = crate::markdown_pages::split(source);
    let base = source.len() - body.len();
    crate::markdown_pages::blocks(body).into_iter().map(|(s, e)| (base + s, base + e)).collect()
}

/// Every element's start and end in a file, for matching code to canvas.
pub fn spans(file: &str, source: &str) -> Vec<(u32, u32)> {
    if file.ends_with(".md") {
        return md_blocks(source).into_iter().map(|(s, e)| (s as u32, e as u32)).collect();
    }
    let allocator = Allocator::default();
    let Ok(st) = SourceType::from_path(file) else { return vec![] };
    let parsed = Parser::new(&allocator, source, st).parse();
    let mut s = Spans(Vec::new());
    s.visit_program(&parsed.program);
    s.0
}

#[derive(Deserialize)]
pub struct Read {
    file: String,
}

/// `GET /_/design-source?file=`: an app file's text, with its elements' spans.
pub async fn source(ctx: crate::api::Ctx, State(state): State<crate::api::AppState>, Query(q): Query<Read>) -> Response {
    if let Err(err) = ctx.require_superuser("designing") {
        return err.into_response();
    }
    let file = q.file.trim_start_matches('/');
    match app_file(&state, file).and_then(|p| std::fs::read_to_string(p).ok()) {
        Some(text) => Json(json!({ "file": file, "spans": spans(file, &text), "source": text })).into_response(),
        None => (StatusCode::NOT_FOUND, "no such file").into_response(),
    }
}

#[derive(Deserialize)]
pub struct Write {
    file: String,
    source: String,
}

/// `PUT /_/design-source`: an app file written whole, while developing.
pub async fn write(ctx: crate::api::Ctx, State(state): State<crate::api::AppState>, Json(w): Json<Write>) -> Response {
    if let Err(err) = ctx.require_superuser("designing") {
        return err.into_response();
    }
    if !crate::dev::HOT_SERVED.load(std::sync::atomic::Ordering::Relaxed) {
        return (StatusCode::FORBIDDEN, "design changes are made only while developing").into_response();
    }
    let file = w.file.trim_start_matches('/');
    let Some(path) = app_file(&state, file) else {
        return (StatusCode::BAD_REQUEST, "a file of the app: .tsx, .jsx, .ts, .js, .md, .css, .json or .html").into_response();
    };
    if w.source.len() > 1024 * 1024 {
        return (StatusCode::PAYLOAD_TOO_LARGE, "too large").into_response();
    }
    match std::fs::write(&path, &w.source) {
        Ok(()) => Json(json!({ "file": file, "spans": spans(file, &w.source) })).into_response(),
        Err(err) => (StatusCode::INTERNAL_SERVER_ERROR, err.to_string()).into_response(),
    }
}

/// `GET /_/design-files`: the app's sources, and its pages with their addresses.
pub async fn files(ctx: crate::api::Ctx, State(state): State<crate::api::AppState>) -> Response {
    if let Err(err) = ctx.require_superuser("designing") {
        return err.into_response();
    }
    let Some(root) = state.public_dir.clone() else {
        return Json(json!({ "files": [], "pages": [] })).into_response();
    };
    let mut found = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if path.is_dir() {
                if !name.starts_with('.') && !["node_modules", "vendor", "dist", "target"].contains(&name.as_str()) {
                    stack.push(path);
                }
            } else if SOURCE_KINDS.iter().any(|k| name.ends_with(k))
                && let Ok(rel) = path.strip_prefix(&root)
            {
                found.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    found.sort();
    let mut pages: Vec<_> = found
        .iter()
        .filter_map(|f| {
            // A page is markup: a .ts route is the server's.
            if !(f.ends_with(".tsx") || f.ends_with(".jsx") || f.ends_with(".md")) {
                return None;
            }
            let rest = f.strip_prefix("routes/")?;
            let stem = rest.trim_end_matches(".tsx").trim_end_matches(".jsx").trim_end_matches(".md");
            if stem.split('/').any(|p| p.starts_with('_') || p.contains('[')) {
                return None;
            }
            let url = format!("/{}", stem.trim_end_matches("index").trim_end_matches('/'));
            Some(json!({ "file": f, "url": url }))
        })
        .collect();
    // An app drawn in the browser from its index.html: one page, at its root.
    if pages.is_empty() && root.join("index.html").is_file() {
        pages.push(json!({ "file": "index.html", "url": "/" }));
    }
    Json(json!({ "files": found, "pages": pages })).into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_element_has_its_span() {
        let src = "export default () => <main><h1>Hi</h1></main>;";
        let s = spans("a.tsx", src);
        assert_eq!(s.len(), 2);
        assert_eq!(&src[s[1].0 as usize..s[1].1 as usize], "<h1>Hi</h1>");
    }
}
