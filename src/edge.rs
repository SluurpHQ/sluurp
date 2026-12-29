//! Requests handed to Sluurp by a host in the same process (Bun's HTTP server in front): answered by the very
//! router `serve` listens with, swarm write forwarding included, on Sluurp's own runtime. The caller's address is
//! given by the host, as a connection would give it, for what asks where a request came from (setup from this machine).

use axum::Router;
use axum::body::Body;
use axum::extract::ConnectInfo;
use std::net::SocketAddr;
use std::sync::OnceLock;
use tower::ServiceExt;

static EDGE: OnceLock<(Router, tokio::runtime::Handle)> = OnceLock::new();

/// The router `serve` answers with, kept for hosts; called once it is made, on Sluurp's runtime.
pub fn install(router: Router) {
    let _ = EDGE.set((router, tokio::runtime::Handle::current()));
}

/// Whether Sluurp is ready to answer (its server has started).
pub fn ready() -> bool {
    EDGE.get().is_some()
}

/// One request, answered as Sluurp's own server would. `None` while Sluurp is still starting.
pub async fn handle(mut request: axum::http::Request<Body>, peer: SocketAddr) -> Option<axum::http::Response<Body>> {
    let (router, runtime) = EDGE.get()?.clone();
    request.extensions_mut().insert(ConnectInfo(peer));
    // On Sluurp's runtime, whatever runtime the host awaits it on: what a handler spawns or times lives there.
    let answered = runtime.spawn(async move { router.oneshot(request).await });
    match answered.await {
        Ok(Ok(response)) => Some(response),
        _ => Some(axum::http::Response::builder().status(500).body(Body::from("sluurp: the request failed")).expect("a response")),
    }
}
