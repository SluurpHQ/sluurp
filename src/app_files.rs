//! The app's component and story files, read and written by the admin's agent while developing (the Storyboard's
//! tools): a superuser's, with hot reload on, and only `components/…` and `*.stories.tsx` in the app at `/`. Code
//! that does not parse is refused, its errors said back, so an agent fixes it before anything is written.

use crate::api::{AppState, Ctx};
use crate::error::{Error, Result};
use axum::extract::{Query, State};
use axum::Json;
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::PathBuf;

#[derive(Deserialize)]
pub struct At {
    path: String,
}

#[derive(Deserialize)]
pub struct Put {
    path: String,
    content: String,
}

/// Where `path` (as the app has it: `components/rating.tsx`) is on disk, when it is one of the files this is for.
fn place(state: &AppState, ctx: &Ctx, path: &str) -> Result<PathBuf> {
    if !crate::dev::HOT_SERVED.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(Error::NotFound("the app's files are written only while developing (hot reload on)".into()));
    }
    ctx.require_superuser("reading or writing the app's files")?;
    let dir = state.public_dir.as_ref().ok_or_else(|| Error::NotFound("no app is served here".into()))?;
    let rel = allowed(path).ok_or_else(|| Error::bad(format!("{path}: only a component (components/…) or a story file (….stories.tsx), .tsx, .ts or .css")))?;
    Ok(dir.join(rel))
}

/// `path` in the app, when it is a component's or a story's file and stays in the app.
fn allowed(path: &str) -> Option<&str> {
    let rel = path.trim_start_matches('/');
    let parts: Vec<&str> = rel.split('/').collect();
    let named = [".tsx", ".ts", ".css"].iter().any(|e| rel.ends_with(e));
    let inside = !rel.contains('\\') && !rel.contains(':') && parts.iter().all(|p| !p.is_empty() && !p.starts_with('.'));
    let ours = parts[0] == "components" || rel.ends_with(".stories.tsx");
    (named && inside && ours).then_some(rel)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_components_and_stories_in_the_app() {
        assert_eq!(allowed("components/rating.tsx"), Some("components/rating.tsx"));
        assert_eq!(allowed("/components/sluurp/x.css"), Some("components/sluurp/x.css"));
        assert_eq!(allowed("routes/rating.stories.tsx"), Some("routes/rating.stories.tsx"));
        for no in ["functions/api.ts", "components/../functions/api.ts", "components/.env.ts", "components\\x.tsx", "C:/x/components/a.tsx", "components/a.js", "components//a.tsx", "schema.json"] {
            assert_eq!(allowed(no), None, "{no}");
        }
    }

    #[test]
    fn code_that_does_not_parse_is_said() {
        assert!(problems("components/a.tsx", "export const A = () => <b>ok</b>;").is_empty());
        assert!(!problems("components/a.tsx", "export const A = () => <b>ok</c>;").is_empty());
        assert!(problems("components/a.css", "not { css").is_empty());
    }
}

/// What does not parse in `code`, one line each; empty when it does.
fn problems(path: &str, code: &str) -> Vec<String> {
    if path.ends_with(".css") {
        return Vec::new();
    }
    let allocator = oxc::allocator::Allocator::default();
    let kind = if path.ends_with(".tsx") { oxc::span::SourceType::tsx() } else { oxc::span::SourceType::ts() };
    let parsed = oxc::parser::Parser::new(&allocator, code, kind).parse();
    parsed.diagnostics.iter().map(|e| e.to_string()).collect()
}

/// `GET /api/dev/files?path=…`: a file as it is now (`{content}`).
pub async fn read(State(state): State<AppState>, ctx: Ctx, Query(at): Query<At>) -> Result<Json<Value>> {
    let file = place(&state, &ctx, &at.path)?;
    let content = std::fs::read_to_string(&file).map_err(|_| Error::NotFound(format!("{}: no such file", at.path)))?;
    Ok(Json(json!({ "content": content })))
}

/// `PUT /api/dev/files {path, content}`: a file written, when it parses (else what is wrong, nothing written).
pub async fn write(State(state): State<AppState>, ctx: Ctx, Json(put): Json<Put>) -> Result<Json<Value>> {
    let file = place(&state, &ctx, &put.path)?;
    let wrong = problems(&put.path, &put.content);
    if !wrong.is_empty() {
        return Err(Error::bad(format!("{} does not compile:\n{}", put.path, wrong.join("\n"))));
    }
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent).map_err(|e| Error::Other(e.into()))?;
    }
    std::fs::write(&file, &put.content).map_err(|e| Error::Other(e.into()))?;
    Ok(Json(json!({ "written": put.path })))
}
