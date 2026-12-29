//! Server-rendered pages.
//!
//! A page is `routes/<path>.js` in the app, and the file's own path is the
//! URL:
//!
//! ```text
//! routes/index.js          ->  /
//! routes/about.js          ->  /about
//! routes/blog/index.js     ->  /blog
//! routes/posts/[slug].js   ->  /posts/anything
//! routes/files/[...rest].js ->  /files/a/b/c
//! ```
//!
//! ```js
//! // routes/posts/[slug].js
//! export const rule = "@request.auth.id != null";   // without one, anyone may see it
//!
//! export async function load({ params, collections }) {
//!   const posts = await collections.posts.list({ filter: `slug = "${params.slug}"` });
//!   return { post: posts.items[0] };
//! }
//!
//! export function render({ post }, html) {
//!   return html`<article><h1>${post.title}</h1>${raw(post.body)}</article>`;
//! }
//! ```
//!
//! A `.tsx` (or `.jsx`) page is a server component instead: its default
//! export is a component, `async` if it likes, rendered to HTML with the
//! same JSX runtime, kit and SDK the browser uses, islands from `islands/`
//! marked for the browser to take over. See `server_jsx`.
//!
//! # Why the directory is `routes/` and not `pages/`
//!
//! Because `pages/` is already taken, by applications that keep their
//! *client* modules there — the example app has ten of them. Turning that
//! directory into one the server executes would silently start running
//! somebody's browser code on the server, with a database handle, the first
//! time they upgraded. A new name costs one convention; the alternative costs
//! trust.
//!
//! # What this is not
//!
//! Not isomorphic rendering. The `html` a page is handed builds a *string*,
//! with escaping, and it has no `signal`, no `on`, no directives — the
//! server has no DOM and no events to bind. Interactivity comes from islands,
//! which hydrate the parts that need it and leave the rest as the HTML it
//! already was.
//!
//! That is a deliberate line. The alternative — one component tree rendered
//! on the server and adopted by the client — needs the client renderer to
//! attach to nodes it did not create, which is a large and subtle job, and
//! buys little once islands cover the interactive parts.
//!
//! # How it sits beside the rest
//!
//! A page here, a live view at `views/`, an island, and a single-page app can
//! all be one application. They meet in two places: `sluurp-nav`, which swaps
//! `sluurp-partial` regions so navigating between them keeps the shell and
//! whatever state lives outside the partial; and the injected import map, so
//! every one of them says `import … from "sluurp/ui"` and means it.

use crate::error::{Error, Result};
use crate::functions::Step;

/// `export const rule`, in a page as written.
static RULE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?m)^\s*export\s+(const|let|var)\s+rule\b").expect("a fixed pattern")
});

/// The directory pages live in, inside the app.
pub const DIRECTORY: &str = "routes";

/// One piece of a route's path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Segment {
    /// Matches itself and nothing else.
    Literal(String),
    /// `[slug]` — matches one segment, and names it.
    Param(String),
    /// `[...rest]` — matches the rest of the path, however many segments.
    Rest(String),
}

/// A page, and the shape of the URLs it answers.
#[derive(Debug, Clone)]
pub struct Route {
    /// Where the module is, relative to the app root.
    pub file: String,
    pub segments: Vec<Segment>,
}

impl Route {
    /// Read a route out of a file path, or `None` if that file is not one.
    ///
    /// `_layout.js` and anything else beginning with `_` is deliberately not
    /// a route: a file the framework treats specially has to be
    /// distinguishable from a page at a glance, and a leading underscore is
    /// the convention every framework with this layout has settled on.
    pub fn from_file(file: &str) -> Option<Route> {
        let rest = file.strip_prefix(DIRECTORY)?.strip_prefix('/')?;
        let stem = [".tsx", ".jsx", ".js", ".ts", ".md"]
            .iter()
            .find_map(|e| rest.strip_suffix(e))?;
        if stem.is_empty() {
            return None;
        }

        let mut segments = Vec::new();
        for part in stem.split('/') {
            if part.starts_with('_') {
                return None;
            }
            if part == "index" {
                // `blog/index.js` is `/blog`, not `/blog/index`. The trailing
                // segment simply goes.
                continue;
            }
            segments.push(parse_segment(part)?);
        }

        Some(Route {
            file: file.to_string(),
            segments,
        })
    }

    /// Does this route answer `path`, and with what parameters?
    pub fn match_path(&self, path: &str) -> Option<Vec<(String, String)>> {
        let parts: Vec<&str> = path
            .trim_matches('/')
            .split('/')
            .filter(|p| !p.is_empty())
            .collect();

        let mut params = Vec::new();
        let mut at = 0;

        for (index, segment) in self.segments.iter().enumerate() {
            match segment {
                Segment::Literal(want) => {
                    if parts.get(at) != Some(&want.as_str()) {
                        return None;
                    }
                    at += 1;
                }
                Segment::Param(name) => {
                    let value = parts.get(at)?;
                    // A file is not a page's parameter: `/[locale]` must not answer `/sluurp-jsx-runtime.js`,
                    // which the server asks itself for while rendering that very page.
                    if is_asset(value) {
                        return None;
                    }
                    params.push((name.clone(), decode(value)));
                    at += 1;
                }
                Segment::Rest(name) => {
                    // Only ever last, which `parse_segment` does not enforce
                    // and this does: a catch-all in the middle would match
                    // greedily and make the segments after it unreachable.
                    if index != self.segments.len() - 1 {
                        return None;
                    }
                    let rest = parts[at..].join("/");
                    params.push((name.clone(), decode(&rest)));
                    at = parts.len();
                }
            }
        }

        (at == parts.len()).then_some(params)
    }

    /// How specific this route is, for ordering.
    ///
    /// A literal beats a parameter and a parameter beats a catch-all, so
    /// `/posts/new` wins over `/posts/[slug]` however the files happened to
    /// be listed. Without this the answer depends on directory order, which
    /// is to say on the filesystem, which is to say it differs between the
    /// machine it was written on and the one it runs on.
    fn specificity(&self) -> (usize, usize, usize) {
        let literals = self
            .segments
            .iter()
            .filter(|s| matches!(s, Segment::Literal(_)))
            .count();
        let catchalls = self
            .segments
            .iter()
            .filter(|s| matches!(s, Segment::Rest(_)))
            .count();
        (literals, self.segments.len(), usize::MAX - catchalls)
    }
}

fn is_asset(value: &str) -> bool {
    const EXT: &[&str] = &["js", "mjs", "ts", "tsx", "jsx", "css", "json", "map", "wasm", "svg", "png", "jpg", "jpeg", "gif", "webp", "avif", "ico", "woff", "woff2", "xml", "txt"];
    value.rsplit_once('.').is_some_and(|(_, e)| EXT.contains(&e.to_ascii_lowercase().as_str()))
}

fn parse_segment(part: &str) -> Option<Segment> {
    let Some(inner) = part.strip_prefix('[').and_then(|p| p.strip_suffix(']')) else {
        return Some(Segment::Literal(part.to_string()));
    };
    if let Some(name) = inner.strip_prefix("...") {
        return is_name(name).then(|| Segment::Rest(name.to_string()));
    }
    is_name(inner).then(|| Segment::Param(inner.to_string()))
}

fn is_name(name: &str) -> bool {
    !name.is_empty()
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        && !name.chars().next().is_some_and(|c| c.is_ascii_digit())
}

/// Percent-decoding, so `/posts/hello%20world` gives `hello world`.
pub(crate) fn decode(value: &str) -> String {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(byte) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| value.to_string())
}

/// Choose the route that answers `path`, most specific first.
pub fn resolve(files: &[String], path: &str) -> Option<(Route, Vec<(String, String)>)> {
    let mut routes: Vec<Route> = files.iter().filter_map(|f| Route::from_file(f)).collect();
    // Descending, so the first match is the best one.
    routes.sort_by_key(|r| std::cmp::Reverse(r.specificity()));

    routes
        .into_iter()
        .find_map(|route| route.match_path(path).map(|params| (route, params)))
}

/// The layout wrapping a page, if the app has one.
///
/// `routes/_layout.js` exports `render(content, data, html)` and returns the
/// whole document. Optional: without it a page is wrapped in a minimal one,
/// which is enough to be a valid page and not enough to be a design.
pub fn layout_file() -> String {
    format!("{DIRECTORY}/_layout.js")
}

/// Wrap rendered body content in a minimal document: its links and forms taken
/// over by `sluurp-nav` (the page's content swapped in place, islands and scroll
/// kept), working as plain links and forms before that script loads or without it.
pub fn plain_document(title: &str, body: &str) -> String {
    let title = title
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{title}</title>\n\
         <link rel=\"stylesheet\" href=\"/_/tw.css\">\n\
         <link rel=\"stylesheet\" href=\"/_/theme.css\">\n</head>\n<body sluurp-nav>\n<div sluurp-partial=\"page\" style=\"display:contents\">\n{body}\n</div>\n</body>\n</html>\n"
    )
}

/// Reject a path that could not be a route file, before it is looked up.
pub fn check_file(file: &str) -> Result<()> {
    let ok = file.starts_with(&format!("{DIRECTORY}/"))
        && [".js", ".ts", ".tsx", ".jsx", ".md"]
            .iter()
            .any(|e| file.ends_with(e))
        && !file.contains("..")
        && !file.contains('\\');
    if ok {
        Ok(())
    } else {
        Err(Error::NotFound(format!("route {file:?}")))
    }
}

/* ===================================================================
Serving
=================================================================== */

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

/// Answer with a page, or hand the request on.
///
/// A middleware rather than a route, because what it sits in front of is a
/// static file service and a single-page app's catch-all. A page, a bundle
/// of files and an application that owns its own routing all live at `/`
/// together, and the order between them has to be: a page if one claims this
/// path, otherwise whatever was there before. Registering this as a
/// fallback instead would put it *after* the catch-all, which never
/// declines.
pub async fn layer(
    State(state): State<crate::api::AppState>,
    request: Request,
    next: Next,
) -> Response {
    // Only GET, and only a request that wants a document. A page that
    // answered a fetch for JSON with a rendering of itself would be a
    // confusing thing to debug.
    // A Markdown page's source, asked for by its path with `.md`: the page
    // as written, for a reader or a tool that would rather have the text.
    // `/llms.txt` and `/llms-full.txt` (llmstxt.org), made from the site's
    // Markdown pages, for a site that has some and has not written its own.
    let wanted = request.uri().path().to_string();
    // `/sitemap.xml`, and a folder's `feed.xml` (Atom): made from the site's
    // pages for a site that has not written its own.
    if request.method() == axum::http::Method::GET && (wanted == "/sitemap.xml" || wanted.ends_with("/feed.xml")) {
        let origin = origin_of(&request);
        let (mut parts, body) = request.into_parts();
        let ctx = <crate::api::Ctx as axum::extract::FromRequestParts<crate::api::AppState>>::from_request_parts(&mut parts, &state).await;
        if let Ok(ctx) = ctx
            && crate::api::app_file(&ctx, wanted.trim_start_matches('/')).await.is_none()
        {
            let made = if wanted == "/sitemap.xml" {
                sitemap(&ctx, &origin).await.map(|x| ("application/xml; charset=utf-8", x))
            } else {
                match crate::plugin_calls::feed(&ctx, &origin, wanted.trim_end_matches("feed.xml")).await {
                    Some(x) => Some(x),
                    None => feed(&ctx, &origin, wanted.trim_end_matches("feed.xml")).await,
                }
                .map(|x| ("application/atom+xml; charset=utf-8", x))
            };
            if let Some((kind, text)) = made {
                return ([(header::CONTENT_TYPE, kind)], text).into_response();
            }
        }
        return next.run(Request::from_parts(parts, body)).await;
    }
    let wanted = wanted.as_str();
    if request.method() == axum::http::Method::GET
        && (wanted == "/llms.txt" || wanted == "/llms-full.txt")
    {
        let full = wanted == "/llms-full.txt";
        let origin = {
            let h = request.headers();
            let host = h
                .get(header::HOST)
                .and_then(|v| v.to_str().ok())
                .unwrap_or("localhost");
            let https = h
                .get("x-forwarded-proto")
                .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"https"));
            format!("{}://{host}", if https { "https" } else { "http" })
        };
        let (mut parts, body) = request.into_parts();
        // Built from every page, so kept until a file changes (a minute, with no watcher counting
        // changes), and answered "not modified" to a browser that has it: the docs' search reads it.
        type Kept = std::collections::HashMap<(String, bool), (u64, std::time::Instant, std::sync::Arc<(String, String)>)>;
        static KEPT: std::sync::LazyLock<std::sync::Mutex<Kept>> = std::sync::LazyLock::new(Default::default);
        let ctx = <crate::api::Ctx as axum::extract::FromRequestParts<crate::api::AppState>>::from_request_parts(&mut parts, &state).await;
        // The site's own file wins, at once: checked before anything kept is answered.
        let own = if full { "llms-full.txt" } else { "llms.txt" };
        if let Ok(ctx) = &ctx
            && crate::api::app_file(ctx, own).await.is_some()
        {
            return next.run(Request::from_parts(parts, body)).await;
        }
        // One kept per app: apps mounted on one server share an origin, not their pages.
        let app = ctx.as_ref().map(|c| format!("{}|{}|{}|{}", c.project, c.mount.as_deref().unwrap_or(""), c.app.as_ref().map(|a| a.channel.as_str()).unwrap_or(""), c.public_dir.as_ref().map(|p| p.display().to_string()).unwrap_or_default())).unwrap_or_default();
        let key = (format!("{origin}|{app}"), full);
        let now = crate::tailwind::serve::generation();
        let fresh = |at: &std::time::Instant| crate::tailwind::serve::is_watched() || at.elapsed() < std::time::Duration::from_secs(60);
        let kept = KEPT.lock().ok().and_then(|k| k.get(&key).filter(|(g, at, _)| *g == now && fresh(at)).map(|(_, _, t)| t.clone()));
        let made = match kept {
            Some(made) => Some(made),
            None => {
                match ctx {
                    Ok(ctx) => llms_txt(&ctx, &origin, full).await.map(|text| {
                        use std::hash::{Hash, Hasher};
                        let mut h = std::collections::hash_map::DefaultHasher::new();
                        text.hash(&mut h);
                        let made = std::sync::Arc::new((text, format!("\"{:x}\"", h.finish())));
                        if let Ok(mut k) = KEPT.lock() {
                            k.insert(key, (now, std::time::Instant::now(), made.clone()));
                        }
                        made
                    }),
                    Err(_) => None,
                }
            }
        };
        if let Some(made) = made {
            let (text, etag) = (&made.0, &made.1);
            if parts.headers.get(header::IF_NONE_MATCH).and_then(|v| v.to_str().ok()) == Some(etag.as_str()) {
                return (axum::http::StatusCode::NOT_MODIFIED, [(header::ETAG, etag.clone())]).into_response();
            }
            return ([(header::CONTENT_TYPE, "text/plain; charset=utf-8".to_string()), (header::ETAG, etag.clone())], text.clone()).into_response();
        }
        return next.run(Request::from_parts(parts, body)).await;
    }
    if request.method() == axum::http::Method::GET && request.uri().path().ends_with(".md") {
        let path = request.uri().path().to_string();
        let (mut parts, body) = request.into_parts();
        let ctx = <crate::api::Ctx as axum::extract::FromRequestParts<crate::api::AppState>>::from_request_parts(&mut parts, &state).await;
        let browser = parts
            .headers
            .get(header::ACCEPT)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|a| a.contains("text/html"));
        if let Ok(ctx) = ctx
            && let Some(text) = markdown_source(&ctx, path.trim_end_matches(".md")).await
        {
            // A browser gets the text on a plain white page, since its own
            // viewer for text is grey; anything else, the Markdown itself.
            if browser {
                let escape = |t: &str| {
                    t.replace('&', "&amp;")
                        .replace('<', "&lt;")
                        .replace('>', "&gt;")
                };
                let (escaped, path) = (escape(&text), escape(&path));
                let page = format!(
                    "<!doctype html><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>{path}</title>                     <body style=\"margin:0;background:#fff;color:#111\"><pre style=\"margin:0;padding:24px;white-space:pre-wrap;overflow-wrap:anywhere;font:14px/1.6 ui-monospace,SFMono-Regular,Menlo,Consolas,monospace\">{escaped}</pre>"
                );
                return ([(header::CONTENT_TYPE, "text/html; charset=utf-8")], page)
                    .into_response();
            }
            return (
                [(header::CONTENT_TYPE, "text/markdown; charset=utf-8")],
                text,
            )
                .into_response();
        }
        return next.run(Request::from_parts(parts, body)).await;
    }
    // An API route: a `.ts`/`.js` route answering methods (`export function GET`, `POST`…, or a router), as a
    // function does, for any method.
    let request = match api_route(&state, request).await {
        Ok(response) => return response,
        Err(request) => request,
    };
    if request.method() == axum::http::Method::POST && request.uri().query().is_some_and(|q| q.contains("_action=")) && wants_html(&request) {
        return act(state, request, next).await;
    }
    if request.method() != axum::http::Method::GET || !wants_html(&request) {
        return next.run(request).await;
    }

    let path = request.uri().path().to_string();
    let query = query_of(request.uri().query().unwrap_or_default());

    let (mut parts, body) = request.into_parts();
    let extracted = <crate::api::Ctx as axum::extract::FromRequestParts<crate::api::AppState>>::from_request_parts(
        &mut parts, &state,
    )
    .await;
    let ctx = match extracted {
        Ok(ctx) => ctx,
        // Not being able to say who is asking is not a reason to refuse to
        // serve a file. The page itself is what checks a rule.
        Err(_) => return next.run(Request::from_parts(parts, body)).await,
    };

    // A page moved: its Markdown says where to (`redirect: /new-place`).
    if let Some(to) = redirect_of(&ctx, &path).await {
        return (StatusCode::MOVED_PERMANENTLY, [(header::LOCATION, to)]).into_response();
    }
    match answer(&ctx, &state, &path, query).await {
        Some((_, Ok(html))) => {
            // What the app's plugins say of the page at this address in its head (a content entry's
            // description, share picture, address and languages).
            let origin = origin_of(&Request::from_parts(parts, body));
            let html = match crate::plugin_calls::head(&ctx, &origin, &path).await {
                Some((title, tags)) => crate::plugin_calls::with_head(html, title, &tags),
                None => html,
            };
            html_response(html)
        }
        Some((_, Err(Error::NotFound(_)))) if path != "/404" => not_found(&ctx, &state, &path).await,
        Some((file, Err(error))) => error_page(&ctx, &path, &file, error),
        None => {
            let response = next.run(Request::from_parts(parts, body)).await;
            // Pages only: a missing script or image stays a plain 404.
            let page = !path.rsplit('/').next().unwrap_or("").contains('.');
            if response.status() == StatusCode::NOT_FOUND && path != "/404" && page {
                return not_found(&ctx, &state, &path).await;
            }
            response
        }
    }
}

/// The request as an API route's, answered; or handed back when its path is not one (`Err`).
async fn api_route(state: &crate::api::AppState, request: Request) -> std::result::Result<Response, Request> {
    static ANSWERS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"export\s+(async\s+)?function\s+(GET|POST|PUT|PATCH|DELETE)\b|export\s+const\s+(GET|POST|PUT|PATCH|DELETE)\b|export\s+default\s+router\(").expect("valid")
    });
    let path = request.uri().path().to_string();
    if path.starts_with("/api/") || path.starts_with("/_") {
        return Err(request);
    }
    let (mut parts, body) = request.into_parts();
    let Ok(ctx) = <crate::api::Ctx as axum::extract::FromRequestParts<crate::api::AppState>>::from_request_parts(&mut parts, state).await else {
        return Err(Request::from_parts(parts, body));
    };
    let files = catalogue(&ctx).await;
    let Some((route, params)) = resolve(&files, &path).filter(|(r, _)| r.file.ends_with(".ts") || r.file.ends_with(".js")) else {
        return Err(Request::from_parts(parts, body));
    };
    if !crate::api::app_file(&ctx, &route.file).await.is_some_and(|s| ANSWERS.is_match(&s)) {
        return Err(Request::from_parts(parts, body));
    }
    let peer = parts
        .extensions
        .get::<axum::extract::ConnectInfo<std::net::SocketAddr>>()
        .map(|c| c.0)
        .unwrap_or_else(|| std::net::SocketAddr::from(([127, 0, 0, 1], 0)));
    let raw = match axum::body::to_bytes(body, 16 * 1024 * 1024).await {
        Ok(raw) => raw,
        Err(_) => return Ok((StatusCode::PAYLOAD_TOO_LARGE, "the body is too large").into_response()),
    };
    let query = parts
        .uri
        .query()
        .map(|q| query_of(q).as_object().into_iter().flatten().map(|(k, v)| (k.clone(), v.as_str().unwrap_or_default().to_string())).collect())
        .unwrap_or_default();
    let params = Value::Object(params.into_iter().map(|(k, v)| (k, Value::String(v))).collect());
    let name = route.file.trim_end_matches(".ts").trim_end_matches(".js").to_string();
    Ok(crate::api::run_function(ctx, name, route.file.clone(), None, Some(params), peer, parts.method, query, parts.headers, raw)
        .await
        .unwrap_or_else(|e| e.into_response()))
}

/// A form posted to a page with `?_action=name`: the page file's `"use server"`
/// function of that name, run with the form's fields as its argument, as the
/// person signed in. Then, in the same answer, the page again with what
/// changed — one trip, not a write and then a read. The page sees the
/// outcome as `action`: `{ name, ok, error, result, fields }`.
///
/// Without JavaScript the browser shows that answer too. When it worked, it is
/// sent as a redirect back instead, so reloading doesn't post the form again;
/// when it failed, the page is shown with the error, and the fields kept.
async fn act(state: crate::api::AppState, request: Request, next: Next) -> Response {
    let path = request.uri().path().to_string();
    let mut query = query_of(request.uri().query().unwrap_or_default());
    let name = query["_action"].as_str().unwrap_or("").to_string();
    if let Some(q) = query.as_object_mut() {
        q.remove("_action");
    }
    let partial = request.headers().contains_key("x-sluurp-partial");
    let kind = request.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_string();
    let (mut parts, body) = request.into_parts();
    let Ok(ctx) = <crate::api::Ctx as axum::extract::FromRequestParts<crate::api::AppState>>::from_request_parts(&mut parts, &state).await else {
        return next.run(Request::from_parts(parts, body)).await;
    };
    let fields = match form_fields(&kind, Request::from_parts(parts, body), &state).await {
        Some(fields) => fields,
        None => return (StatusCode::BAD_REQUEST, "the form could not be read").into_response(),
    };

    let files = catalogue(&ctx).await;
    let Some((route, _)) = resolve(&files, &path) else {
        return (StatusCode::NOT_FOUND, "no page here").into_response();
    };
    let outcome = crate::api::run_server_function(&ctx, &route.file, &name, json!([fields.clone()])).await;
    let action = match &outcome {
        Ok(result) => json!({ "name": name, "ok": true, "error": null, "result": result, "fields": fields }),
        Err(e) => json!({ "name": name, "ok": false, "error": e.to_string(), "result": null, "fields": fields }),
    };
    let clean = {
        let rest: Vec<String> = query
            .as_object()
            .into_iter()
            .flatten()
            .map(|(k, v)| format!("{}={}", encode(k), encode(v.as_str().unwrap_or(""))))
            .collect();
        if rest.is_empty() { path.clone() } else { format!("{path}?{}", rest.join("&")) }
    };
    // Where the function says to go next: `return { redirect: "/orders/1" }`.
    if let Ok(result) = &outcome
        && let Some(to) = result["redirect"].as_str()
        && to.starts_with('/')
    {
        return (StatusCode::SEE_OTHER, [(header::LOCATION, to.to_string())]).into_response();
    }
    if outcome.is_ok() && !partial {
        return (StatusCode::SEE_OTHER, [(header::LOCATION, clean)]).into_response();
    }
    let status = if outcome.is_ok() { StatusCode::OK } else { StatusCode::UNPROCESSABLE_ENTITY };
    match render_with(&ctx, &state, &path, query, action).await {
        Some(Ok(html)) => {
            let mut response = (status, html_response(html)).into_response();
            if let Ok(v) = header::HeaderValue::from_str(&clean) {
                response.headers_mut().insert("x-sluurp-url", v);
            }
            response
        }
        Some(Err(e)) => error_page(&ctx, &path, &route.file, e),
        None => (StatusCode::NOT_FOUND, "no page here").into_response(),
    }
}

/// The page at `path`, drawn knowing the action it answers.
async fn render_with(ctx: &crate::api::Ctx, state: &crate::api::AppState, path: &str, query: Value, action: Value) -> Option<Result<String>> {
    let files = catalogue(ctx).await;
    let (route, params) = resolve(&files, path)?;
    Some(render(ctx, state, &route, params, path, query, action).await)
}

/// A posted form as an object: each field by name, a field given twice as a
/// list of its values, a file by its name, size and type.
async fn form_fields(kind: &str, request: Request, state: &crate::api::AppState) -> Option<Value> {
    use axum::extract::FromRequest;
    let mut out = serde_json::Map::new();
    let mut put = |name: String, value: Value| match out.get_mut(&name) {
        Some(Value::Array(list)) => list.push(value),
        Some(one) => *one = Value::Array(vec![one.take(), value]),
        None => {
            out.insert(name, value);
        }
    };
    if kind.starts_with("multipart/form-data") {
        let mut parts = axum::extract::Multipart::from_request(request, state).await.ok()?;
        while let Ok(Some(field)) = parts.next_field().await {
            let name = field.name().unwrap_or("").to_string();
            let file = field.file_name().map(str::to_string);
            let kind = field.content_type().map(str::to_string);
            let data = field.bytes().await.ok()?;
            match file {
                Some(file) if !file.is_empty() => put(name, json!({ "name": file, "size": data.len(), "type": kind })),
                Some(_) => {}
                None => put(name, Value::String(String::from_utf8_lossy(&data).into_owned())),
            }
        }
    } else {
        let bytes = axum::body::to_bytes(request.into_body(), 8 * 1024 * 1024).await.ok()?;
        let text = String::from_utf8_lossy(&bytes);
        for pair in text.split('&').filter(|p| !p.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            put(decode(&k.replace('+', " ")), Value::String(decode(&v.replace('+', " "))));
        }
    }
    Some(Value::Object(out))
}

/// A query value, percent-encoded.
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

/// The site's own 404 page (`routes/404.md` or `routes/404.tsx`) with the
/// status it says; a plain one when the site has none.
async fn not_found(ctx: &crate::api::Ctx, state: &crate::api::AppState, path: &str) -> Response {
    match answer(ctx, state, "/404", json!({})).await {
        Some((_, Ok(html))) => (StatusCode::NOT_FOUND, html_response(html)).into_response(),
        _ => (StatusCode::NOT_FOUND, html_response(plain_document("Page not found", &not_found_body(path)))).into_response(),
    }
}

/// The 404 shown when a site has none of its own: a signpost, the address asked for, and a way home.
pub fn not_found_body(path: &str) -> String {
    let path = path.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    format!(
        r##"<style>
body{{margin:0}}
.nf{{--ink:#18181b;--soft:#71717a;--line:#e4e4e7;--bg:#fafafa;--accent:#7c3aed;min-height:100dvh;margin:0;display:grid;place-items:center;padding:24px 16px;box-sizing:border-box;background:var(--bg);color:var(--ink);font-family:"Inter var",Inter,ui-sans-serif,system-ui,-apple-system,"Segoe UI",Roboto,sans-serif;-webkit-font-smoothing:antialiased;text-align:center}}
@media (prefers-color-scheme:dark){{.nf{{--ink:#f4f4f5;--soft:#a1a1aa;--line:#27272a;--bg:#09090b;--accent:#a78bfa}}}}
.nf svg{{width:180px;height:auto;margin:0 auto 28px;display:block}}
.nf h1{{font-size:28px;line-height:1.2;font-weight:650;letter-spacing:-.02em;margin:0;text-wrap:balance}}
.nf p{{color:var(--soft);font-size:15px;line-height:1.6;margin:10px auto 0;max-width:36ch;text-wrap:pretty}}
.nf code{{font-family:ui-monospace,"SF Mono",Menlo,Consolas,monospace;font-size:13px;color:var(--ink);background:color-mix(in oklab,var(--ink) 6%,transparent);border:1px solid var(--line);border-radius:6px;padding:1px 6px;overflow-wrap:anywhere}}
.nf a{{display:inline-block;margin-top:28px;padding:9px 16px;border-radius:10px;background:var(--accent);color:#fff;font-weight:550;font-size:14px;text-decoration:none;transition:transform .2s ease-out}}
.nf a:active{{transform:scale(.97)}}
</style>
<main class="nf"><div>
<svg viewBox="0 0 200 160" fill="none" aria-hidden="true">
<ellipse cx="100" cy="150" rx="64" ry="5" fill="currentColor" opacity=".08"/>
<rect x="96" y="30" width="8" height="120" rx="3" fill="currentColor" opacity=".35"/>
<circle cx="100" cy="26" r="6" fill="currentColor" opacity=".35"/>
<path d="M108 40h56l14 13-14 13h-56z" fill="#f97316"/>
<path d="M92 76H40L26 89l14 13h52z" fill="#8b5cf6"/>
<text x="137" y="58.5" text-anchor="middle" font-size="15" font-weight="700" font-family="ui-sans-serif,system-ui,sans-serif" fill="#fff">404</text>
<text x="61" y="94.5" text-anchor="middle" font-size="15" font-weight="700" font-family="ui-sans-serif,system-ui,sans-serif" fill="#fff">?</text>
</svg>
<h1>This page isn't here</h1>
<p>Nothing is at <code>{path}</code>. The address may be mistyped, or the page has moved.</p>
<a href="/">Go to the home page</a>
</div></main>"##
    )
}

/// Whether pages are served for development: drafts shown, and so on.
fn developing() -> bool {
    crate::dev::HOT_SERVED.load(std::sync::atomic::Ordering::Relaxed)
}

/// A draft is shown while developing, and not otherwise.
fn hidden(front: &Value) -> bool {
    front["draft"].as_bool() == Some(true) && !developing()
}

/// Where a Markdown page at `path` sends its readers, if it says.
async fn redirect_of(ctx: &crate::api::Ctx, path: &str) -> Option<String> {
    let files = catalogue(ctx).await;
    let (route, _) = resolve(&files, path)?;
    if !route.file.ends_with(".md") {
        return None;
    }
    let text = crate::api::app_file(ctx, &route.file).await?;
    let (front, _) = crate::markdown_pages::split(&text);
    front["redirect"].as_str().map(str::to_string)
}

/// The address a request came to, as a visitor sees it.
fn origin_of(request: &Request) -> String {
    let h = request.headers();
    let host = h.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("localhost");
    let https = h.get("x-forwarded-proto").is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"https"));
    format!("{}://{host}", if https { "https" } else { "http" })
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Every page with an address of its own: not a draft, a redirect, a page
/// that says `noindex: true`, the 404 page, or one with a parameter.
async fn sitemap(ctx: &crate::api::Ctx, origin: &str) -> Option<String> {
    let files = catalogue(ctx).await;
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\" xmlns:xhtml=\"http://www.w3.org/1999/xhtml\">\n");
    // What the app's plugins add: content entries at their addresses, in all their languages.
    let entries = crate::plugin_calls::sitemap(ctx, origin).await;
    let mut any = !entries.is_empty();
    out.push_str(&entries);
    for file in files.iter().filter(|f| f.starts_with("routes/")) {
        let Some(route) = Route::from_file(file) else { continue };
        let Some(url) = url_of(&route) else { continue };
        if url == "/404" {
            continue;
        }
        let mut modified = None;
        if file.ends_with(".md") {
            let Some(text) = crate::api::app_file(ctx, file).await else { continue };
            let (front, _) = crate::markdown_pages::split(&text);
            if front["draft"].as_bool() == Some(true) || front.get("redirect").is_some() || front["noindex"].as_bool() == Some(true) {
                continue;
            }
            modified = front["updated"].as_str().or(front["date"].as_str()).map(str::to_string);
        }
        any = true;
        out.push_str(&format!("  <url><loc>{}</loc>", xml_escape(&format!("{origin}{url}"))));
        if let Some(m) = modified {
            out.push_str(&format!("<lastmod>{}</lastmod>", xml_escape(&m)));
        }
        out.push_str("</url>\n");
    }
    out.push_str("</urlset>\n");
    any.then_some(out)
}

/// A folder's Markdown pages that say a `date`, newest first, as an Atom
/// feed: `/blog/feed.xml` for `routes/blog/`. None when none has a date.
async fn feed(ctx: &crate::api::Ctx, origin: &str, dir: &str) -> Option<String> {
    let files = catalogue(ctx).await;
    let folder = format!("routes{}", if dir.ends_with('/') { dir.to_string() } else { format!("{dir}/") });
    let mut posts: Vec<Value> = markdown_pages_in(ctx, &files, &folder)
        .await
        .into_iter()
        .filter(|p| p["date"].is_string() && p.get("redirect").is_none())
        .collect();
    if posts.is_empty() {
        return None;
    }
    posts.sort_by(|a, b| b["date"].as_str().cmp(&a["date"].as_str()));
    posts.truncate(50);
    // The folder's own page names the feed: `routes/blog/index.md`'s title.
    let index = format!("{folder}index.md");
    let title = match crate::api::app_file(ctx, &index).await {
        Some(text) => title_of(&crate::markdown_pages::split(&text).0),
        None => String::new(),
    };
    let title = if title.is_empty() { dir.trim_matches('/').to_string() } else { title };
    let stamp = |d: &str| if d.len() == 10 { format!("{d}T00:00:00Z") } else { d.to_string() };
    let updated = stamp(posts[0]["date"].as_str().unwrap_or_default());
    let mut out = format!(
        "<?xml version=\"1.0\" encoding=\"utf-8\"?>\n<feed xmlns=\"http://www.w3.org/2005/Atom\">\n  <title>{}</title>\n  <id>{}</id>\n  <link href=\"{}\"/>\n  <link rel=\"self\" href=\"{}\"/>\n  <updated>{}</updated>\n",
        xml_escape(if title.is_empty() { "Feed" } else { &title }),
        xml_escape(&format!("{origin}{dir}")),
        xml_escape(&format!("{origin}{dir}")),
        xml_escape(&format!("{origin}{dir}feed.xml")),
        xml_escape(&updated),
    );
    for p in &posts {
        let url = format!("{origin}{}", p["url"].as_str().unwrap_or("/"));
        out.push_str(&format!(
            "  <entry>\n    <title>{}</title>\n    <id>{}</id>\n    <link href=\"{}\"/>\n    <updated>{}</updated>\n{}  </entry>\n",
            xml_escape(&title_of(p)),
            xml_escape(&url),
            xml_escape(&url),
            xml_escape(&stamp(p["date"].as_str().unwrap_or_default())),
            p["description"].as_str().map(|d| format!("    <summary>{}</summary>\n", xml_escape(d))).unwrap_or_default(),
        ));
    }
    out.push_str("</feed>\n");
    Some(out)
}

/// The source of the Markdown page at `path`, if one is there. Markdown
/// pages say no rule — they are public — so their text is too.
async fn markdown_source(ctx: &crate::api::Ctx, path: &str) -> Option<String> {
    let files = catalogue(ctx).await;
    let (route, params) = resolve(&files, path)?;
    if !params.is_empty() || !route.file.ends_with(".md") {
        return None;
    }
    // As the page reads: its `{{ … }}` computed, its frontmatter kept.
    let text = crate::api::app_file(ctx, &route.file).await?;
    let (front, body) = crate::markdown_pages::split(&text);
    let head = &text[..text.len() - body.len()];
    Some(format!("{head}{}", crate::markdown_pages::fill(body, &front)))
}

/// `None` when no page claims this path — which is not an error, and is what
/// lets a page and a single-page app share one directory.
async fn answer(
    ctx: &crate::api::Ctx,
    state: &crate::api::AppState,
    path: &str,
    query: Value,
) -> Option<(String, Result<String>)> {
    let files = catalogue(ctx).await;
    let (route, params) = resolve(&files, path)?;
    Some((
        route.file.clone(),
        render(ctx, state, &route, params, path, query, Value::Null).await,
    ))
}

/// A page's source as the host runs it. A `.tsx` or `.jsx` page is a React server component, Bun's to render.
async fn page_source(
    ctx: &crate::api::Ctx,
    _state: &crate::api::AppState,
    route: &Route,
) -> Result<String> {
    if route.file.ends_with(".tsx") || route.file.ends_with(".jsx") {
        return Err(Error::bad(format!("{}: a component page is rendered by React (an app with react in its package.json)", route.file)));
    }
    crate::api::app_source(ctx, &route.file)
        .await
        .ok_or_else(|| Error::NotFound(format!("route {:?}", route.file)))
}

async fn render(
    ctx: &crate::api::Ctx,
    state: &crate::api::AppState,
    route: &Route,
    params: Vec<(String, String)>,
    path: &str,
    query: Value,
    action: Value,
) -> Result<String> {
    check_file(&route.file)?;

    let request = crate::functions::PageRequest {
        url: path.to_string(),
        params: Value::Object(
            params
                .into_iter()
                .map(|(name, value)| (name, Value::String(value)))
                .collect(),
        ),
        query,
        action,
    };

    let (data, body) = if route.file.ends_with(".md") {
        // Markdown: its frontmatter the data, its body the page. See
        // `markdown_pages`.
        let text = crate::api::app_file(ctx, &route.file)
            .await
            .ok_or_else(|| Error::NotFound(format!("route {:?}", route.file)))?;
        let (front, markdown) = crate::markdown_pages::split(&text);
        if hidden(&front) {
            return Err(Error::NotFound(format!("route {:?}", route.file)));
        }
        // A fence's `src="…"`, relative to the page's own file: the app's
        // files, or — the app served from a directory — the rest of the tree
        // the server was started in, never above it.
        let page_dir = ctx
            .public_dir
            .as_ref()
            .map(|d| d.join(&route.file))
            .and_then(|f| f.parent().map(|p| p.to_path_buf()));
        let include = |src: &str| -> Option<String> {
            let file = page_dir.as_ref()?.join(src).canonicalize().ok()?;
            let within = std::env::current_dir().ok()?.canonicalize().ok()?;
            if !file.starts_with(&within) || !file.is_file() {
                return None;
            }
            std::fs::read_to_string(file).ok()
        };
        // `{{ … }}` computed from the frontmatter (see `markdown_pages::fill`).
        let base = text.len() - markdown.len();
        // `{{ app.version }}`, `{{ sluurp.changelog }}` beside the page's own values.
        let mut values = front.clone();
        if let Some(map) = values.as_object_mut() {
            let app = crate::changelog::app(ctx).await;
            let sluurp = crate::changelog::sluurp();
            map.entry("app").or_insert(json!({ "version": app["version"], "changelog": app["markdown"] }));
            map.entry("sluurp").or_insert(json!({ "version": sluurp["version"], "changelog": sluurp["markdown"] }));
        }
        let filled = crate::markdown_pages::fill(markdown, &values);
        let markdown = filled.as_str();
        // Each block marked for the Design tools while developing (see design_marks).
        let html = if crate::design_marks::wanted_markdown(&route.file) {
            crate::markdown_pages::to_html_marked(markdown, &include, route.file.trim_start_matches('/'), base)
        } else {
            crate::markdown_pages::to_html_with(markdown, &include)
        };
        (front, html)
    } else {
        // Data first, then markup. Two steps rather than one function
        // returning both, so that a page with nothing to fetch omits `load`
        // entirely and a page with nothing to render is an error rather than
        // a blank response.
        let source = page_source(ctx, state, route).await?;
        // A page that says no `rule` is public, as a static file beside it
        // is: what it shows it reads as the visitor, so the collections'
        // rules still decide what that is. One that says a rule is held to it.
        let written = crate::api::app_file(ctx, &route.file)
            .await
            .unwrap_or_default();
        let guarded = RULE.is_match(&written);
        let data = call(
            ctx,
            route,
            &source,
            &request,
            Step::Load,
            Value::Null,
            guarded,
        )
        .await?;
        let body = call(
            ctx,
            route,
            &source,
            &request,
            Step::Render,
            data.clone(),
            false,
        )
        .await?;
        (data, crate::live::rendered_from(&body)?.to_html())
    };
    // No title said: the page's first heading is its title.
    let mut data = if data.is_null() { json!({}) } else { data };
    // The page's sections, for a layout's table of contents: `data.headings`.
    if let Some(map) = data.as_object_mut()
        && !map.contains_key("headings")
    {
        map.insert("headings".into(), headings_of(&body));
    }
    if title_of(&data).is_empty()
        && let Some(heading) = first_heading(&body)
        && let Some(map) = data.as_object_mut()
    {
        map.insert("title".into(), Value::String(heading));
    }

    // Layouts, innermost first: `routes/docs/_layout.js` around a page in
    // `routes/docs/`, then `routes/_layout.js` around that. Each is handed
    // what is inside it as markup rather than as text, so it can put it in
    // without the escaping every other interpolation gets; the page's data;
    // the URL; and the Markdown pages in its directory, for a sidebar that
    // grows by a file being written.
    let mut content = body;
    let mut wrapped_any = false;
    let files = catalogue(ctx).await;
    for layout_path in layouts_for(&route.file) {
        let Some(layout) = crate::api::app_source(ctx, &layout_path).await else {
            continue;
        };
        let dir = layout_path.trim_end_matches("_layout.js");
        let pages = markdown_pages_in(ctx, &files, dir).await;
        let wrapped = crate::functions::call_view(
            ctx.db.clone(),
            layout,
            crate::functions::ViewCall {
            app_root: ctx.public_dir.clone(),
                name: "_layout".into(),
                step: Step::Render,
                state: json!({ "content": { "__raw": content }, "data": data, "url": path, "pages": pages, "app": { "version": crate::changelog::app(ctx).await["version"] }, "sluurp": { "version": crate::changelog::sluurp()["version"] } }),
                event: String::new(),
                payload: Value::Null,
                auth: ctx.auth.clone(),
                project: ctx.project.clone(),
                enforce_rule: false,
                request: Some(request.clone()),
            },
        )
        .await?;
        content = crate::live::rendered_from(&wrapped)?.to_html();
        wrapped_any = true;
    }
    if !wrapped_any {
        return Ok(plain_document(&title_of(&data), &content));
    }
    Ok(content)
}

/// The layouts a page may sit in, innermost first: its own directory's
/// `_layout.js`, then each one above it up to `routes/_layout.js`.
fn layouts_for(file: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut dir = file.rsplit_once('/').map(|(d, _)| d).unwrap_or(DIRECTORY);
    loop {
        out.push(format!("{dir}/_layout.js"));
        if dir == DIRECTORY {
            break;
        }
        match dir.rsplit_once('/') {
            Some((up, _)) => dir = up,
            None => break,
        }
    }
    out
}

/// A route's URL, when it has no parameters: `/docs/sync` for
/// `routes/docs/sync.md`.
fn url_of(route: &Route) -> Option<String> {
    let mut url = String::new();
    for segment in &route.segments {
        let Segment::Literal(name) = segment else {
            return None;
        };
        url.push('/');
        url.push_str(name);
    }
    Some(if url.is_empty() { "/".into() } else { url })
}

/// A site's `llms.txt`: what `routes/_llms.md` says first — a title, a
/// line on what the site is, how to read it — then every Markdown page,
/// linked as its `.md` source and grouped by its `section`, in the order
/// `_llms.md`'s `sections` gives. `full`, the pages' own text follows each
/// heading instead of a link: `llms-full.txt`, the whole site in one file.
/// Links are from the site's root, so the file holds wherever the site is
/// published, as a static copy too. `None` for a site with no Markdown
/// pages, or one with a file of that name of its own.
async fn llms_txt(ctx: &crate::api::Ctx, origin: &str, full: bool) -> Option<String> {
    let files = catalogue(ctx).await;
    let own = if full { "llms-full.txt" } else { "llms.txt" };
    if crate::api::app_file(ctx, own).await.is_some() {
        return None;
    }
    let pages = markdown_pages_in(ctx, &files, "routes/").await;
    if pages.is_empty() {
        return None;
    }
    let intro = crate::api::app_file(ctx, "routes/_llms.md").await;
    let (front, head) = match &intro {
        Some(text) => {
            let (front, body) = crate::markdown_pages::split(text);
            (front, body.trim().to_string())
        }
        None => (
            Value::Null,
            format!("# {}", origin.split("://").nth(1).unwrap_or(origin)),
        ),
    };
    let mut sections: Vec<String> = front["sections"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|s| s.as_str().map(String::from))
                .collect()
        })
        .unwrap_or_default();
    let section_of = |p: &Value| p["section"].as_str().unwrap_or("Pages").to_string();
    for page in &pages {
        let name = section_of(page);
        if !sections.contains(&name) {
            sections.push(name);
        }
    }
    let mut out = format!(
        "{head}
"
    );
    for section in &sections {
        let here: Vec<&Value> = pages.iter().filter(|p| &section_of(p) == section).collect();
        if here.is_empty() {
            continue;
        }
        out.push_str(&format!(
            "
## {section}
"
        ));
        for page in here {
            let url = page["url"].as_str().unwrap_or("/");
            let title = title_of(page);
            let description = page["description"].as_str().unwrap_or("");
            let source = if url == "/" {
                "/index.md".to_string()
            } else {
                format!("{url}.md")
            };
            if full {
                let text = markdown_source(ctx, url).await.unwrap_or_default();
                let (_, body) = crate::markdown_pages::split(&text);
                out.push_str(&format!(
                    "
<page url=\"{url}\">

{}

</page>
",
                    body.trim()
                ));
            } else if description.is_empty() {
                out.push_str(&format!(
                    "
- [{title}]({source})"
                ));
            } else {
                out.push_str(&format!(
                    "
- [{title}]({source}): {description}"
                ));
            }
        }
        if !full {
            out.push('\n');
        }
    }
    Some(out)
}

/// The Markdown pages under `dir` (`routes/docs/`): each one's URL and its
/// frontmatter, `title` from its first heading when it says none; in
/// `order`, then by title.
async fn markdown_pages_in(ctx: &crate::api::Ctx, files: &[String], dir: &str) -> Vec<Value> {
    let mut pages = Vec::new();
    for file in files
        .iter()
        .filter(|f| f.starts_with(dir) && f.ends_with(".md"))
    {
        let Some(route) = Route::from_file(file) else {
            continue;
        };
        let Some(url) = url_of(&route) else { continue };
        let Some(text) = crate::api::app_file(ctx, file).await else {
            continue;
        };
        let (mut front, markdown) = crate::markdown_pages::split(&text);
        if hidden(&front) {
            continue;
        }
        let Some(map) = front.as_object_mut() else {
            continue;
        };
        if !map.contains_key("title")
            && let Some(heading) = markdown.lines().find_map(|l| l.strip_prefix("# "))
        {
            map.insert("title".into(), Value::String(heading.trim().to_string()));
        }
        map.insert("url".into(), Value::String(url));
        pages.push(front);
    }
    pages.sort_by(|a, b| {
        let order = |v: &Value| v["order"].as_f64().unwrap_or(f64::MAX);
        order(a)
            .total_cmp(&order(b))
            .then_with(|| title_of(a).cmp(&title_of(b)))
    });
    pages
}

async fn call(
    ctx: &crate::api::Ctx,
    route: &Route,
    source: &str,
    request: &crate::functions::PageRequest,
    step: Step,
    state: Value,
    enforce_rule: bool,
) -> Result<Value> {
    crate::functions::call_view(
        ctx.db.clone(),
        source.to_string(),
        crate::functions::ViewCall {
            app_root: ctx.public_dir.clone(),
            name: route.file.clone(),
            step,
            state,
            event: String::new(),
            payload: Value::Null,
            auth: ctx.auth.clone(),
            project: ctx.project.clone(),
            enforce_rule,
            request: Some(request.clone()),
        },
    )
    .await
}

/// A page may name itself by returning a `title`, which is all the minimal
/// document needs from it. An app that wants more writes a layout.
/// The text of the first `<h1>` in rendered markup, its tags and entities
/// taken out.
/// The second- and third-level headings that carry an id: `{ level, id, text }` each.
fn headings_of(html: &str) -> Value {
    static H: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r#"(?s)<h([23])\b[^>]*\bid="([^"]+)"[^>]*>(.*?)</h[23]>"#).expect("a sound pattern"));
    static TAGS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"<[^>]+>").expect("a sound pattern"));
    Value::Array(
        H.captures_iter(html)
            .map(|c| json!({ "level": c[1].parse::<u8>().unwrap_or(2), "id": &c[2], "text": TAGS.replace_all(&c[3], "").trim() }))
            .collect(),
    )
}

fn first_heading(html: &str) -> Option<String> {
    let start = html.find("<h1")?;
    let open = start + html[start..].find('>')? + 1;
    let close = open + html[open..].find("</h1>")?;
    let mut text = String::new();
    let mut in_tag = false;
    // A line break in a heading is a space in its title.
    let heading = html[open..close].replace("<br", " <br");
    for c in heading.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            c if !in_tag => text.push(c),
            _ => {}
        }
    }
    let text = text
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&");
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

fn title_of(data: &Value) -> String {
    data.get("title")
        .and_then(|t| t.as_str())
        .unwrap_or("")
        .to_string()
}

/// Every file the app has, so the dynamic segments can be discovered.
///
/// There is no way to match `[slug]` without knowing the file is there: the
/// request says `hello`, and only the listing says that `hello` is a `slug`.
async fn catalogue(ctx: &crate::api::Ctx) -> Vec<String> {
    let mut found = Vec::new();

    // The directory being served, when one is, because `--public` is
    // somebody saying *serve this* — the same order `views/` uses, and for
    // the same reason: a published bundle silently outranking the files
    // being edited makes every change appear to do nothing.
    if let Some(dir) = ctx.public_dir.as_ref() {
        walk(&dir.join(DIRECTORY), DIRECTORY, &mut found);
    }
    if !found.is_empty() {
        return found;
    }

    if let Some(app) = ctx.app.as_ref()
        && let Ok(control) = ctx.projects.control().await
        && let Ok(paths) = crate::bundles::channel_paths(control.as_ref(), &app.channel).await
    {
        return paths;
    }

    found
}

fn walk(dir: &std::path::Path, prefix: &str, found: &mut Vec<String>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        let path = entry.path();
        let at = format!("{prefix}/{name}");
        if path.is_dir() {
            walk(&path, &at, found);
        } else if name.ends_with(".md")
            || name.ends_with(".js")
            || name.ends_with(".tsx")
            || name.ends_with(".jsx")
            || (name.ends_with(".ts") && !name.ends_with(".d.ts"))
        {
            found.push(at);
        }
    }
}

/// Does this request want a document, as opposed to data or an asset?
///
/// Read from `Accept` rather than guessed from the extension. A page's URL
/// has no extension and neither does an API path, so the extension says
/// nothing; what a browser asking for a page always says is that it would
/// like some HTML.
fn wants_html(request: &Request) -> bool {
    // A path under the API or the admin is never a page, whatever it asks
    // for. Checking here keeps a route file from being able to shadow them.
    let path = request.uri().path();
    if path.starts_with("/api/") || path.starts_with("/_/") || path.starts_with("/_sluurp/") {
        return false;
    }

    request
        .headers()
        .get(header::ACCEPT)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|accept| accept.contains("text/html") || accept.contains("*/*"))
}

fn query_of(raw: &str) -> Value {
    let mut out = serde_json::Map::new();
    for pair in raw.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        out.insert(
            decode(key),
            Value::String(decode(value.replace('+', " ").as_str())),
        );
    }
    Value::Object(out)
}

/// A page that could not be rendered, as a page, not the API's JSON. In
/// development it is handed to the dev server's error overlay — the one a
/// module that fails in the browser gets — at the line of the source it
/// failed on, with the lines around it; saving a
/// fix brings the page back by itself. Otherwise it says what went wrong,
/// and nothing of the source.
fn error_page(ctx: &crate::api::Ctx, path: &str, file: &str, error: Error) -> Response {
    let status = error.status();
    if status == StatusCode::INTERNAL_SERVER_ERROR {
        tracing::error!(error = %error, "page failed");
    }
    let escape = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    // Messages arrive with their line breaks written out.
    let message = error.to_string().replace("\\n", "\n");
    let prefix = ctx
        .mount
        .as_deref()
        .map(|m| format!("/{m}"))
        .unwrap_or_default();
    let place: Option<(String, u32, u32)> = None;
    let dev = crate::dev::HOT_SERVED.load(std::sync::atomic::Ordering::Relaxed);
    let report = if dev {
        // Where the overlay reads the file from to show it: the dev server's
        // own copy of the app's source (see `dev::source`).
        let (source, line, column) = match &place {
            Some((source, line, column)) => {
                (source.trim_start_matches("./").to_string(), *line, *column)
            }
            None => (file.to_string(), 0, 0),
        };
        let source = format!("{prefix}/_sluurp/source/{}", source.trim_start_matches('/'));
        let said = serde_json::json!({ "message": message, "filename": source, "lineno": line, "colno": column });
        format!(
            "<script type=\"module\">await import(\"/_sluurp/hot.js\");const said = {};dispatchEvent(new ErrorEvent(\"error\", {{ ...said, error: {{ sluurpOrigin: \"page\" }} }}));</script>",
            said.to_string().replace("</", "<\\/")
        )
    } else {
        String::new()
    };
    let html = format!(
        "<!doctype html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>{code} · {path}</title>\n</head>\n\
         <body style=\"font:15px/1.5 system-ui,sans-serif;margin:40px\">\n\
         <p><b>{code}</b> — {path} could not be drawn.</p>\n<pre style=\"white-space:pre-wrap\">{shown}</pre>\n{report}\n</body>\n</html>\n",
        code = status.as_u16(),
        path = escape(path),
        shown = escape(&message),
    );
    let mut response = html_response(html);
    *response.status_mut() = status;
    response
}

fn html_response(html: String) -> Response {
    // Said on the page, for hot reload: a page rendered on the server loads
    // none of the files it was rendered from, so a change to one of them is
    // this page's change, though the page never saw the file.
    let html = match html.find("</head>") {
        Some(at) => format!(
            "{}<meta name=\"sluurp-rendered\" content=\"server\">{}",
            &html[..at],
            &html[at..]
        ),
        None => html,
    };
    Response::builder()
        .header(header::CONTENT_TYPE, "text/html; charset=utf-8")
        // A page is rendered per request and may depend on who is asking, so
        // it is never held. A page that wants caching is a page that wants
        // to be static, which is a different thing to ask for.
        .header(header::CACHE_CONTROL, "no-store")
        .body(Body::from(html))
        .unwrap_or_else(|_| StatusCode::INTERNAL_SERVER_ERROR.into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> Vec<String> {
        [
            "routes/index.js",
            "routes/about.js",
            "routes/blog/index.js",
            "routes/posts/new.js",
            "routes/posts/[slug].js",
            "routes/files/[...rest].js",
            "routes/_layout.js",
            "routes/_helper.js",
            "pages/not-a-route.js",
            "routes/notes.txt",
        ]
        .map(String::from)
        .to_vec()
    }

    fn matched(path: &str) -> Option<(String, Vec<(String, String)>)> {
        resolve(&files(), path).map(|(route, params)| (route.file, params))
    }

    #[test]
    fn a_file_path_is_the_url() {
        assert_eq!(matched("/").unwrap().0, "routes/index.js");
        assert_eq!(matched("/about").unwrap().0, "routes/about.js");
        assert_eq!(matched("/blog").unwrap().0, "routes/blog/index.js");
    }

    #[test]
    fn a_bracketed_segment_is_a_parameter() {
        let (file, params) = matched("/posts/hello").unwrap();
        assert_eq!(file, "routes/posts/[slug].js");
        assert_eq!(params, vec![("slug".into(), "hello".into())]);
    }

    #[test]
    fn a_literal_beats_a_parameter() {
        // Otherwise which page `/posts/new` reaches depends on the order the
        // filesystem happened to list two files in.
        assert_eq!(matched("/posts/new").unwrap().0, "routes/posts/new.js");
    }

    #[test]
    fn a_catch_all_takes_the_rest() {
        let (file, params) = matched("/files/a/b/c").unwrap();
        assert_eq!(file, "routes/files/[...rest].js");
        assert_eq!(params, vec![("rest".into(), "a/b/c".into())]);
    }

    #[test]
    fn an_underscore_is_not_a_route() {
        // `_layout.js` is the framework's, and a file the framework treats
        // specially has to be tellable from a page at a glance.
        assert!(Route::from_file("routes/_layout.js").is_none());
        assert!(Route::from_file("routes/_helper.js").is_none());
        assert!(matched("/_layout").is_none());
    }

    #[test]
    fn only_javascript_under_the_routes_directory() {
        assert!(Route::from_file("pages/not-a-route.js").is_none());
        assert!(Route::from_file("routes/notes.txt").is_none());
    }

    #[test]
    fn a_parameter_is_percent_decoded() {
        let (_, params) = matched("/posts/hello%20world").unwrap();
        assert_eq!(params[0].1, "hello world");
    }

    #[test]
    fn no_route_is_not_an_error() {
        // It falls through to the static files, which is what makes a page
        // and a single-page app able to live in one directory.
        assert!(matched("/nothing/here").is_none());
    }

    #[test]
    fn a_path_cannot_climb_out_of_the_routes_directory() {
        assert!(check_file("routes/../../secret.js").is_err());
        assert!(check_file("views/thing.js").is_err());
        assert!(check_file("routes/ok.js").is_ok());
    }

    #[test]
    fn a_trailing_slash_is_the_same_page() {
        assert_eq!(matched("/about/").unwrap().0, "routes/about.js");
    }
}
