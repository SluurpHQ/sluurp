//! Modules for workers: `new Worker(new URL("./crunch.ts", import.meta.url), { type: "module" })`.
//!
//! A worker's TypeScript is compiled like any module; what does not work in
//! a worker is the import map. A page's map is the page's, and a worker has
//! none, so `import { signal } from "@sluurp/twist/signals"` inside one fails to
//! resolve. So a module a worker asks for is sent with its bare imports
//! written as the addresses the map would give them, and every import marked
//! `?worker`, so what it imports is sent the same way in turn.
//!
//! A worker is known by the browser's `Sec-Fetch-Dest: worker` (or
//! `sharedworker`, `serviceworker`) on the first request, and by `?worker` on
//! the rest — what a worker's modules import is fetched as a plain script.

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::header;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::path::PathBuf;
use std::sync::Arc;

/// Whether a request is for a worker's module.
fn for_worker(request: &Request) -> bool {
    let dest = request
        .headers()
        .get("sec-fetch-dest")
        .and_then(|d| d.to_str().ok())
        .unwrap_or("");
    let flagged = request.uri().query().is_some_and(|q| {
        q.split('&')
            .any(|p| p == "worker" || p.starts_with("worker="))
    });
    matches!(dest, "worker" | "sharedworker" | "serviceworker") || flagged
}

/// A name through the import map: exactly, or by the longest `prefix/` it starts with.
fn mapped(map: &serde_json::Map<String, serde_json::Value>, name: &str) -> Option<String> {
    if let Some(url) = map.get(name).and_then(|v| v.as_str()) {
        return Some(url.to_string());
    }
    map.iter()
        .filter(|(k, _)| k.ends_with('/') && name.starts_with(k.as_str()))
        .max_by_key(|(k, _)| k.len())
        .and_then(|(k, v)| v.as_str().map(|v| format!("{v}{}", &name[k.len()..])))
}

/// A worker's module with its imports resolved and marked.
pub fn rewrite(js: &str, map: &serde_json::Map<String, serde_json::Value>) -> String {
    use oxc::ast::ast::{Expression, ImportExpression, Statement};
    use oxc::ast_visit::{Visit, walk};

    struct Dynamic(Vec<(usize, usize, String)>);
    impl<'a> Visit<'a> for Dynamic {
        fn visit_import_expression(&mut self, it: &ImportExpression<'a>) {
            if let Expression::StringLiteral(s) = &it.source {
                self.0.push((
                    s.span.start as usize,
                    s.span.end as usize,
                    s.value.to_string(),
                ));
            }
            walk::walk_import_expression(self, it);
        }
    }

    let allocator = oxc::allocator::Allocator::default();
    let parsed = oxc::parser::Parser::new(&allocator, js, oxc::span::SourceType::mjs()).parse();
    if !parsed.diagnostics.is_empty() {
        return js.to_string();
    }
    let mut found: Vec<(usize, usize, String)> = parsed
        .program
        .body
        .iter()
        .filter_map(|s| {
            let source = match s {
                Statement::ImportDeclaration(i) => &i.source,
                Statement::ExportFromDeclaration(e) => &e.source,
                Statement::ExportAllDeclaration(e) => &e.source,
                _ => return None,
            };
            Some((
                source.span.start as usize,
                source.span.end as usize,
                source.value.to_string(),
            ))
        })
        .collect();
    let mut dynamic = Dynamic(Vec::new());
    dynamic.visit_program(&parsed.program);
    found.extend(dynamic.0);
    found.sort_by_key(|f| std::cmp::Reverse(f.0));

    let mut out = js.to_string();
    for (start, end, name) in found {
        let local = name.starts_with("./") || name.starts_with("../") || name.starts_with('/');
        let url = if local {
            name.clone()
        } else if let Some(url) = mapped(map, &name) {
            url
        } else {
            continue;
        };
        // A library from elsewhere (`https://…`) is its own business.
        if url.contains("://") {
            if url != name {
                out.replace_range(start..end, &serde_json::to_string(&url).unwrap_or_default());
            }
            continue;
        }
        let marked = format!("{url}{}worker", if url.contains('?') { '&' } else { '?' });
        out.replace_range(
            start..end,
            &serde_json::to_string(&marked).unwrap_or_default(),
        );
    }
    out
}

/// Rewrite what a worker's module imports, whoever served it: the app's own
/// modules and Sluurp's library alike.
pub async fn layer(
    State(root): State<Option<Arc<PathBuf>>>,
    request: Request,
    next: Next,
) -> Response {
    if !for_worker(&request) {
        return next.run(request).await;
    }
    let response = next.run(request).await;
    let javascript = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("javascript"));
    if !javascript || !response.status().is_success() {
        return response;
    }
    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, usize::MAX).await else {
        return axum::http::StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let Ok(js) = std::str::from_utf8(&bytes) else {
        return Response::from_parts(parts, Body::from(bytes));
    };
    let mut map = crate::dev::standard_imports();
    if let Some(root) = root.as_deref() {
        map.extend(crate::dev::app_import_map(root));
    }
    parts.headers.remove(header::CONTENT_LENGTH);
    parts.headers.remove(header::ETAG);
    Response::from_parts(parts, Body::from(rewrite(js, &map)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bare_imports_are_resolved_and_every_import_marked() {
        let mut map = serde_json::Map::new();
        map.insert("@sluurp/twist/signals".into(), "/sluurp-reactive.js".into());
        map.insert("sluurp/kit/".into(), "/kit/".into());
        map.insert("far".into(), "https://cdn.example/far.js".into());
        let js = "import { signal } from \"@sluurp/twist/signals\";\nimport { a } from \"./a.ts\";\nimport b from \"./b.txt?raw\";\nimport { Button } from \"sluurp/kit/button.js\";\nimport far from \"far\";\nimport nope from \"unknown\";\nconst c = await import(\"./c.ts\");\n";
        let out = rewrite(js, &map);
        assert!(out.contains("from \"/sluurp-reactive.js?worker\""), "{out}");
        assert!(out.contains("from \"./a.ts?worker\""), "{out}");
        assert!(out.contains("from \"./b.txt?raw&worker\""), "{out}");
        assert!(out.contains("from \"/kit/button.js?worker\""), "{out}");
        assert!(out.contains("from \"https://cdn.example/far.js\""), "{out}");
        assert!(out.contains("from \"unknown\""), "{out}");
        assert!(out.contains("import(\"./c.ts?worker\")"), "{out}");
        assert_eq!(out.lines().count(), js.lines().count());
    }
}
