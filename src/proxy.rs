//! Requests under a path sent on to another server, as Vite's
//! `server.proxy`: a Sluurp app beside an existing backend, the old site it
//! is replacing, an API served elsewhere — reached from the page as if they
//! were the same origin, with no CORS and no second address in the code.
//!
//! Said in `proxy.json`, beside the app's `index.html`:
//!
//! ```json
//! {
//!   "/legacy": "http://localhost:3000",
//!   "/reports": { "target": "http://localhost:4000", "rewrite": "/api/reports", "ws": true }
//! }
//! ```
//!
//! The longest prefix that matches wins; it matches the path itself or
//! anything under it (`/legacy`, `/legacy/x`, not `/legacyish`). The path is
//! sent as asked, or with its prefix replaced by `rewrite`. The request goes
//! with its method, headers and body, the target's own `Host`, and
//! `X-Forwarded-*` saying where it came from; the answer comes back as it
//! is, streamed — server-sent events included — and a redirect is handed to
//! the browser rather than followed. With `"ws": true` a WebSocket is
//! proxied too. Read again when the file changes, like `importmap.json`.

use axum::body::Body;
use axum::extract::{FromRequestParts, Request, State};
use axum::http::{HeaderMap, HeaderName, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::SystemTime;

#[derive(Clone, Debug, PartialEq)]
pub struct Route {
    pub prefix: String,
    pub target: String,
    pub rewrite: Option<String>,
    pub ws: bool,
}

/// The routes a `proxy.json` says, longest prefix first.
pub fn parse(text: &str) -> Result<Vec<Route>, String> {
    let value: serde_json::Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let object = value
        .as_object()
        .ok_or("proxy.json is an object of paths")?;
    let mut routes = Vec::new();
    for (prefix, how) in object {
        if !prefix.starts_with('/') {
            return Err(format!("{prefix}: a path starts with /"));
        }
        let (target, rewrite, ws) = match how {
            serde_json::Value::String(t) => (t.clone(), None, false),
            serde_json::Value::Object(o) => (
                o.get("target")
                    .and_then(|t| t.as_str())
                    .ok_or(format!("{prefix}: no target"))?
                    .to_string(),
                o.get("rewrite")
                    .and_then(|r| r.as_str())
                    .map(str::to_string),
                o.get("ws").and_then(|w| w.as_bool()).unwrap_or(false),
            ),
            _ => {
                return Err(format!(
                    "{prefix}: a target address, or {{ \"target\": … }}"
                ));
            }
        };
        if !(target.starts_with("http://") || target.starts_with("https://")) {
            return Err(format!(
                "{prefix}: the target is an http:// or https:// address"
            ));
        }
        routes.push(Route {
            prefix: prefix.trim_end_matches('/').to_string(),
            target: target.trim_end_matches('/').to_string(),
            rewrite,
            ws,
        });
    }
    routes.sort_by_key(|r| std::cmp::Reverse(r.prefix.len()));
    Ok(routes)
}

/// The route for a path, and the address it goes to.
pub fn route_for<'a>(routes: &'a [Route], path_and_query: &str) -> Option<(&'a Route, String)> {
    let path = path_and_query.split('?').next().unwrap_or(path_and_query);
    let route = routes.iter().find(|r| {
        path == r.prefix || path.starts_with(&format!("{}/", r.prefix)) || r.prefix.is_empty()
    })?;
    let rest = &path_and_query[route.prefix.len()..];
    let path = match &route.rewrite {
        Some(to) => format!("{}{rest}", to.trim_end_matches('/')),
        None => path_and_query.to_string(),
    };
    let path = if path.starts_with('/') || path.is_empty() {
        path
    } else {
        format!("/{path}")
    };
    Some((route, format!("{}{}", route.target, path)))
}

/// What `proxy.json` in `root` says, read again when it changes.
fn routes(root: &Path) -> Arc<Vec<Route>> {
    static READ: LazyLock<Mutex<Option<(PathBuf, Option<SystemTime>, Arc<Vec<Route>>)>>> =
        LazyLock::new(|| Mutex::new(None));
    let file = root.join("proxy.json");
    let modified = std::fs::metadata(&file).and_then(|m| m.modified()).ok();
    if let Ok(read) = READ.lock()
        && let Some((at, when, routes)) = read.as_ref()
        && *at == file
        && *when == modified
    {
        return routes.clone();
    }
    let routes = match modified.and_then(|_| std::fs::read_to_string(&file).ok()) {
        None => Vec::new(),
        Some(text) => match parse(&text) {
            Ok(routes) => {
                for r in &routes {
                    tracing::info!(from = %r.prefix, to = %r.target, "proxying");
                }
                routes
            }
            Err(e) => {
                tracing::warn!("ignoring {}: {e}", file.display());
                Vec::new()
            }
        },
    };
    let routes = Arc::new(routes);
    if let Ok(mut read) = READ.lock() {
        *read = Some((file, modified, routes.clone()));
    }
    routes
}

/// Headers that belong to one connection, not to the message: never passed on.
fn hop(name: &HeaderName) -> bool {
    matches!(
        name.as_str(),
        "connection"
            | "keep-alive"
            | "proxy-authenticate"
            | "proxy-authorization"
            | "te"
            | "trailer"
            | "transfer-encoding"
            | "upgrade"
            | "host"
            | "content-length"
    )
}

fn client() -> &'static reqwest::Client {
    static CLIENT: LazyLock<reqwest::Client> = LazyLock::new(|| {
        reqwest::Client::builder()
            // A redirect is the browser's to follow: followed here, the page
            // would land on the target's address without knowing it.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("a proxy client")
    });
    &CLIENT
}

pub async fn layer(
    State(root): State<Option<Arc<PathBuf>>>,
    request: Request,
    next: Next,
) -> Response {
    let Some(root) = root else {
        return next.run(request).await;
    };
    let routes = routes(&root);
    if routes.is_empty() {
        return next.run(request).await;
    }
    let path_and_query = request
        .uri()
        .path_and_query()
        .map(|p| p.as_str().to_string())
        .unwrap_or_default();
    let Some((route, to)) = route_for(&routes, &path_and_query) else {
        return next.run(request).await;
    };
    let route = route.clone();

    let upgrade = request
        .headers()
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case("websocket"));
    if upgrade {
        if !route.ws {
            return (
                StatusCode::BAD_GATEWAY,
                format!(
                    "{} is not proxied for WebSockets: add \"ws\": true",
                    route.prefix
                ),
            )
                .into_response();
        }
        return socket(request, to).await;
    }
    forward(request, &to).await
}

pub(crate) async fn forward(request: Request, to: &str) -> Response {
    let (parts, body) = request.into_parts();
    let mut headers = HeaderMap::new();
    for (name, value) in parts.headers.iter() {
        if !hop(name) {
            headers.append(name.clone(), value.clone());
        }
    }
    // Where it came from, for the target's logs and links.
    if let Some(host) = parts.headers.get(header::HOST) {
        headers.insert("x-forwarded-host", host.clone());
    }
    headers.insert(
        "x-forwarded-proto",
        header::HeaderValue::from_static("http"),
    );
    let sent = client()
        .request(parts.method.clone(), to)
        .headers(headers)
        .body(reqwest::Body::wrap_stream(body.into_data_stream()))
        .send()
        .await;
    let answer = match sent {
        Ok(answer) => answer,
        Err(e) => {
            tracing::warn!(to, "proxy: {e}");
            return (StatusCode::BAD_GATEWAY, format!("{to} did not answer: {e}")).into_response();
        }
    };
    let mut response = Response::builder().status(answer.status());
    for (name, value) in answer.headers() {
        if !hop(name) {
            response = response.header(name, value);
        }
    }
    response
        .body(Body::from_stream(answer.bytes_stream()))
        .unwrap_or_else(|_| StatusCode::BAD_GATEWAY.into_response())
}

async fn socket(request: Request, to: String) -> Response {
    use axum::extract::ws::{Message as Ours, WebSocketUpgrade};
    use futures::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message as Theirs;

    let (mut parts, _) = request.into_parts();
    let upgrade = match WebSocketUpgrade::from_request_parts(&mut parts, &()).await {
        Ok(u) => u,
        Err(e) => return e.into_response(),
    };
    let to = to.replacen("http", "ws", 1);
    let far = match tokio_tungstenite::connect_async(&to).await {
        Ok((far, _)) => far,
        Err(e) => {
            return (StatusCode::BAD_GATEWAY, format!("{to} did not answer: {e}")).into_response();
        }
    };
    upgrade.on_upgrade(move |near| async move {
        let (mut near_tx, mut near_rx) = near.split();
        let (mut far_tx, mut far_rx) = far.split();
        let up = async {
            while let Some(Ok(m)) = near_rx.next().await {
                let m = match m {
                    Ours::Text(t) => Theirs::text(t.as_str()),
                    Ours::Binary(b) => Theirs::binary(b),
                    Ours::Ping(p) => Theirs::Ping(p),
                    Ours::Pong(p) => Theirs::Pong(p),
                    Ours::Close(_) => break,
                };
                if far_tx.send(m).await.is_err() {
                    break;
                }
            }
            let _ = far_tx.close().await;
        };
        let down = async {
            while let Some(Ok(m)) = far_rx.next().await {
                let m = match m {
                    Theirs::Text(t) => Ours::Text(t.as_str().into()),
                    Theirs::Binary(b) => Ours::Binary(b),
                    Theirs::Ping(p) => Ours::Ping(p),
                    Theirs::Pong(p) => Ours::Pong(p),
                    Theirs::Close(_) => break,
                    Theirs::Frame(_) => continue,
                };
                if near_tx.send(m).await.is_err() {
                    break;
                }
            }
            let _ = near_tx.close().await;
        };
        tokio::select! { _ = up => {}, _ = down => {} }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A server on a port the OS chose, answering with `router`.
    async fn listen(router: axum::Router) -> String {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap();
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        format!("127.0.0.1:{}", at.port())
    }

    #[tokio::test]
    async fn requests_and_sockets_go_through_and_the_rest_stays() {
        use axum::extract::ws::{Message, WebSocketUpgrade};
        use axum::routing::{any, get};
        use futures::{SinkExt, StreamExt};

        // The server behind: says what it was asked, redirects, echoes a socket.
        let target = listen(
            axum::Router::new()
                .route(
                    "/v2/{*rest}",
                    any(|request: Request| async move {
                        let host = request
                            .headers()
                            .get("host")
                            .map(|h| h.to_str().unwrap().to_string())
                            .unwrap_or_default();
                        let method = request.method().to_string();
                        let uri = request.uri().to_string();
                        let body = axum::body::to_bytes(request.into_body(), usize::MAX)
                            .await
                            .unwrap();
                        format!(
                            "{method} {uri} {} host={host}",
                            String::from_utf8_lossy(&body)
                        )
                    }),
                )
                .route(
                    "/old",
                    get(|| async { axum::response::Redirect::temporary("/new") }),
                )
                .route(
                    "/socket",
                    get(|upgrade: WebSocketUpgrade| async move {
                        upgrade.on_upgrade(|mut socket| async move {
                            while let Some(Ok(Message::Text(t))) = socket.next().await {
                                let _ = socket
                                    .send(Message::Text(format!("echo {}", t.as_str()).into()))
                                    .await;
                            }
                        })
                    }),
                ),
        )
        .await;

        let nanos = SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("sluurp-proxy-{nanos}"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("proxy.json"),
            format!(r#"{{ "/legacy": {{ "target": "http://{target}", "rewrite": "/v2" }}, "/old": "http://{target}", "/live": {{ "target": "http://{target}", "rewrite": "/socket", "ws": true }} }}"#),
        )
        .unwrap();
        let front = listen(
            axum::Router::new()
                .route("/mine", get(|| async { "sluurp's own" }))
                .layer(axum::middleware::from_fn_with_state(
                    Some(Arc::new(root.clone())),
                    layer,
                )),
        )
        .await;

        let http = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .unwrap();
        let said = http
            .post(format!("http://{front}/legacy/users?page=2"))
            .body("hello")
            .send()
            .await
            .unwrap()
            .text()
            .await
            .unwrap();
        assert_eq!(said, format!("POST /v2/users?page=2 hello host={target}"));
        let moved = http
            .get(format!("http://{front}/old"))
            .send()
            .await
            .unwrap();
        assert_eq!(moved.status(), 307);
        assert_eq!(moved.headers()["location"], "/new");
        assert_eq!(
            http.get(format!("http://{front}/mine"))
                .send()
                .await
                .unwrap()
                .text()
                .await
                .unwrap(),
            "sluurp's own"
        );

        let (mut socket, _) = tokio_tungstenite::connect_async(format!("ws://{front}/live"))
            .await
            .unwrap();
        socket
            .send(tokio_tungstenite::tungstenite::Message::text("hi"))
            .await
            .unwrap();
        let back = socket.next().await.unwrap().unwrap();
        assert_eq!(back.into_text().unwrap().as_str(), "echo hi");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn the_longest_prefix_wins_and_a_rewrite_replaces_it() {
        let routes = parse(r#"{ "/api": "http://a:1", "/api/v2": { "target": "http://b:2/", "rewrite": "/v2", "ws": true } }"#).unwrap();
        assert_eq!(routes[0].prefix, "/api/v2");
        assert!(routes[0].ws);
        assert_eq!(
            route_for(&routes, "/api/v2/x?y=1").unwrap().1,
            "http://b:2/v2/x?y=1"
        );
        assert_eq!(route_for(&routes, "/api/v2").unwrap().1, "http://b:2/v2");
        assert_eq!(
            route_for(&routes, "/api/users").unwrap().1,
            "http://a:1/api/users"
        );
        assert!(route_for(&routes, "/apiary").is_none());
        assert!(route_for(&routes, "/").is_none());
        assert!(parse(r#"{ "api": "http://a" }"#).is_err());
        assert!(parse(r#"{ "/a": "ftp://a" }"#).is_err());
    }
}
