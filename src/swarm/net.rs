//! The cluster port: TLS both ways between nodes, and Raft's messages over it.

use super::{Member, Node, TypeConfig};
use anyhow::{Context, Result, anyhow};
use axum::extract::{Extension, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use openraft::error::{InstallSnapshotError, NetworkError, RPCError, RaftError, RemoteError, Unreachable};
use openraft::network::{RPCOption, RaftNetwork, RaftNetworkFactory};
use openraft::raft::{AppendEntriesRequest, AppendEntriesResponse, InstallSnapshotRequest, InstallSnapshotResponse, VoteRequest, VoteResponse};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::sync::Arc;

type NodeId = u64;

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn certs(pem: &str) -> Result<Vec<CertificateDer<'static>>> {
    CertificateDer::pem_slice_iter(pem.as_bytes()).collect::<std::result::Result<_, _>>().map_err(|e| anyhow!("certificates: {e:?}"))
}

fn roots(ca: &str) -> Result<rustls::RootCertStore> {
    let mut roots = rustls::RootCertStore::empty();
    for c in certs(ca)? {
        roots.add(c)?;
    }
    Ok(roots)
}

/// A client that shows this node's certificate and trusts only the cluster's CA.
pub fn client(ca: &str, cert: &str, key: &str) -> Result<reqwest::Client> {
    let config = rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots(ca)?)
        .with_client_auth_cert(certs(cert)?, PrivateKeyDer::from_pem_slice(key.as_bytes()).map_err(|e| anyhow!("key: {e:?}"))?)?;
    Ok(reqwest::Client::builder().tls_backend_preconfigured(config).timeout(std::time::Duration::from_secs(10)).build()?)
}

/// A client for a node's first call, before it knows the CA: whatever the other side shows is taken,
/// and what it answers is checked against the token's fingerprint by the caller.
pub fn first_contact() -> Result<reqwest::Client> {
    #[derive(Debug)]
    struct Any;
    impl rustls::client::danger::ServerCertVerifier for Any {
        fn verify_server_cert(&self, _: &CertificateDer<'_>, _: &[CertificateDer<'_>], _: &rustls::pki_types::ServerName<'_>, _: &[u8], _: rustls::pki_types::UnixTime) -> std::result::Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
            Ok(rustls::client::danger::ServerCertVerified::assertion())
        }
        fn verify_tls12_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
            rustls::crypto::verify_tls12_signature(m, c, d, &provider().signature_verification_algorithms)
        }
        fn verify_tls13_signature(&self, m: &[u8], c: &CertificateDer<'_>, d: &rustls::DigitallySignedStruct) -> std::result::Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
            rustls::crypto::verify_tls13_signature(m, c, d, &provider().signature_verification_algorithms)
        }
        fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
            provider().signature_verification_algorithms.supported_schemes()
        }
    }
    let config = rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(Any))
        .with_no_client_auth();
    Ok(reqwest::Client::builder().tls_backend_preconfigured(config).timeout(std::time::Duration::from_secs(10)).build()?)
}

/// Whether the caller showed a certificate from the cluster's CA (rustls has checked it).
#[derive(Clone, Copy)]
pub struct Peer(pub bool);

/// Before anything of the request is read: only a node with the cluster's certificate gets further.
async fn member_only(Extension(peer): Extension<Peer>, request: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    use axum::response::IntoResponse;
    if peer.0 { next.run(request).await } else { (axum::http::StatusCode::FORBIDDEN, "only the cluster's nodes").into_response() }
}

type Answer<T> = std::result::Result<Json<T>, (axum::http::StatusCode, String)>;

async fn append(State(node): State<Arc<Node>>, Json(rpc): Json<AppendEntriesRequest<TypeConfig>>) -> Answer<std::result::Result<AppendEntriesResponse<NodeId>, RaftError<NodeId>>> {
    Ok(Json(node.raft.append_entries(rpc).await))
}

async fn vote(State(node): State<Arc<Node>>, Json(rpc): Json<VoteRequest<NodeId>>) -> Answer<std::result::Result<VoteResponse<NodeId>, RaftError<NodeId>>> {
    Ok(Json(node.raft.vote(rpc).await))
}

async fn snapshot(State(node): State<Arc<Node>>, Json(rpc): Json<InstallSnapshotRequest<TypeConfig>>) -> Answer<std::result::Result<InstallSnapshotResponse<NodeId>, RaftError<NodeId, InstallSnapshotError>>> {
    Ok(Json(node.raft.install_snapshot(rpc).await))
}

async fn status(State(node): State<Arc<Node>>) -> Answer<serde_json::Value> {
    Ok(Json(node.status().await))
}

async fn bus(Json(body): Json<serde_json::Value>) -> &'static str {
    super::bus::deliver(&body);
    "ok"
}

async fn ping() -> &'static str {
    "pong"
}

fn data_of(node: &Node) -> std::path::PathBuf {
    node.dir.parent().map(std::path::Path::to_path_buf).unwrap_or_default()
}

/// The projects this node keeps, for a node that joins.
async fn projects(State(node): State<Arc<Node>>) -> Json<Vec<String>> {
    Json(super::data::projects(&data_of(&node)))
}

#[derive(serde::Deserialize)]
struct At {
    at: u64,
}

/// A project's hash at a log position, for the leader to compare with its own.
async fn digest(State(node): State<Arc<Node>>, axum::extract::Path(project): axum::extract::Path<String>, axum::extract::Query(q): axum::extract::Query<At>) -> Json<serde_json::Value> {
    let data = data_of(&node);
    let got = tokio::task::spawn_blocking(move || super::data::digest_at(&data, &project, q.at)).await.ok().and_then(|r| r.ok()).flatten();
    Json(serde_json::json!({ "digest": got }))
}

/// The leader found this node's copy of a project differs from its own: the leader's taken, in the background.
async fn heal(axum::extract::Path(project): axum::extract::Path<String>) -> &'static str {
    if !project.is_empty() && !project.contains(['/', '\\', '.']) && !project.starts_with('_') {
        tokio::spawn(super::data::heal(project));
    }
    "ok"
}

/// A whole copy of a project as an LTX snapshot, its log position in `X-Sluurp-Index`: where a node that joins, or
/// that fell out of step, starts.
async fn copy(State(node): State<Arc<Node>>, axum::extract::Path(project): axum::extract::Path<String>) -> std::result::Result<([(&'static str, String); 1], Vec<u8>), (axum::http::StatusCode, String)> {
    let data = data_of(&node);
    let (bytes, at) = tokio::task::spawn_blocking(move || super::data::snapshot(&data, &project))
        .await
        .map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| (axum::http::StatusCode::NOT_FOUND, format!("{e:#}")))?;
    Ok(([("x-sluurp-index", at.to_string())], bytes))
}

/// A follower's task call (claim, beat, succeed, fail), answered on the leader; see `tasks`.
async fn tasks(axum::extract::Path(op): axum::extract::Path<String>, Json(body): Json<serde_json::Value>) -> Answer<serde_json::Value> {
    crate::tasks::serve_remote(&op, body).await.map(Json).map_err(|e| (axum::http::StatusCode::MISDIRECTED_REQUEST, e.to_string()))
}

async fn write(State(node): State<Arc<Node>>, Json(request): Json<super::Request>) -> Answer<serde_json::Value> {
    if node.raft.metrics().borrow().current_leader != Some(node.identity.id) {
        return Err((axum::http::StatusCode::MISDIRECTED_REQUEST, "not the leader".into()));
    }
    node.raft.client_write(request).await.map(|_| Json(serde_json::json!({ "ok": true }))).map_err(|e| (axum::http::StatusCode::SERVICE_UNAVAILABLE, e.to_string()))
}

#[derive(serde::Deserialize)]
struct Range {
    offset: Option<u64>,
    len: Option<u64>,
}

/// A kept file, or a region of it: read from the file as it is asked for.
async fn blob_get(State(node): State<Arc<Node>>, axum::extract::Path(hash): axum::extract::Path<String>, axum::extract::Query(r): axum::extract::Query<Range>) -> std::result::Result<Vec<u8>, axum::http::StatusCode> {
    match (r.offset, r.len) {
        (Some(offset), Some(len)) => node.read_range(&hash, offset, len),
        _ => node.read_blob(&hash),
    }
    .ok_or(axum::http::StatusCode::NOT_FOUND)
}

#[derive(serde::Deserialize)]
struct Piece {
    size: u64,
    offset: u64,
    piece: String,
}

async fn piece_put(State(node): State<Arc<Node>>, axum::extract::Path(hash): axum::extract::Path<String>, axum::extract::Query(p): axum::extract::Query<Piece>, body: axum::body::Bytes) -> Answer<serde_json::Value> {
    node.write_piece(&hash, p.size, p.offset, &p.piece, &body).map(|_| Json(serde_json::json!({ "ok": true }))).map_err(|e| (axum::http::StatusCode::BAD_REQUEST, format!("{e:#}")))
}

async fn piece_done(State(node): State<Arc<Node>>, axum::extract::Path(hash): axum::extract::Path<String>) -> Answer<serde_json::Value> {
    node.finish(&hash).map(|_| Json(serde_json::json!({ "ok": true }))).map_err(|e| (axum::http::StatusCode::BAD_REQUEST, format!("{e:#}")))
}

async fn token(State(node): State<Arc<Node>>) -> Answer<serde_json::Value> {
    node.token().map(|t| Json(serde_json::json!({ "token": t }))).map_err(|e| (axum::http::StatusCode::INTERNAL_SERVER_ERROR, format!("{e:#}")))
}

async fn lead(State(node): State<Arc<Node>>) -> Answer<&'static str> {
    node.lead().await.map(|_| Json("ok")).map_err(|e| (axum::http::StatusCode::CONFLICT, format!("{e:#}")))
}

async fn leave(State(node): State<Arc<Node>>) -> Answer<&'static str> {
    node.leave().await.map(|_| Json("ok")).map_err(|e| (axum::http::StatusCode::CONFLICT, format!("{e:#}")))
}

async fn step_aside(State(node): State<Arc<Node>>, axum::extract::Path(id): axum::extract::Path<u64>) -> Answer<&'static str> {
    node.step_aside(id).await.map(|_| Json("ok")).map_err(|e| (axum::http::StatusCode::CONFLICT, format!("{e:#}")))
}

async fn remove(State(node): State<Arc<Node>>, axum::extract::Path(id): axum::extract::Path<u64>) -> Answer<&'static str> {
    node.remove(id).await.map(|_| Json("ok")).map_err(|e| (axum::http::StatusCode::CONFLICT, format!("{e:#}")))
}

async fn ca(State(node): State<Arc<Node>>) -> String {
    node.ca.clone()
}

async fn join(State(node): State<Arc<Node>>, Json(request): Json<super::JoinRequest>) -> Answer<super::JoinAnswer> {
    node.admit(request).await.map(Json).map_err(|e| (axum::http::StatusCode::BAD_REQUEST, format!("{e:#}")))
}

/// Serve the cluster port until the process ends.
pub async fn serve(node: Arc<Node>, listen: &str, cert: &str, key: &str) -> Result<()> {
    let verifier = rustls::server::WebPkiClientVerifier::builder_with_provider(Arc::new(roots(&node.ca)?), provider())
        .allow_unauthenticated()
        .build()?;
    let mut config = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()?
        .with_client_cert_verifier(verifier)
        .with_single_cert(certs(cert)?, PrivateKeyDer::from_pem_slice(key.as_bytes()).map_err(|e| anyhow!("key: {e:?}"))?)?;
    config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let members = Router::new()
        // Entries carry pages: a node catching up takes many at once, past the 2 MB a request may bring by default.
        .route("/swarm/raft/append", post(append).layer(axum::extract::DefaultBodyLimit::max(256 << 20)))
        .route("/swarm/raft/vote", post(vote))
        .route("/swarm/raft/snapshot", post(snapshot))
        .route("/swarm/status", get(status))
        .route("/swarm/token", get(token))
        .route("/swarm/lead", post(lead))
        .route("/swarm/leave", post(leave))
        .route("/swarm/remove/{id}", post(remove))
        .route("/swarm/step-aside/{id}", post(step_aside))
        .route("/swarm/ping", get(ping))
        .route("/swarm/bus", post(bus))
        .route("/swarm/write", post(write))
        .route("/swarm/tasks/{op}", post(tasks))
        .route("/swarm/projects", get(projects))
        .route("/swarm/copy/{project}", get(copy))
        .route("/swarm/digest/{project}", get(digest))
        .route("/swarm/heal/{project}", post(heal))
        .route("/swarm/blob/{hash}", get(blob_get))
        .route("/swarm/piece/{hash}", axum::routing::put(piece_put).layer(axum::extract::DefaultBodyLimit::max(super::files::CHUNK + 1024)))
        .route("/swarm/piece/{hash}/done", post(piece_done))
        .route_layer(axum::middleware::from_fn(member_only));
    let router = Router::new().route("/swarm/ca", get(ca)).route("/swarm/join", post(join)).merge(members).with_state(node);
    let listener = tokio::net::TcpListener::bind(listen).await.with_context(|| format!("the cluster port, {listen}"))?;
    tracing::info!(listen, "cluster port open");
    loop {
        let (tcp, _) = listener.accept().await?;
        let (acceptor, router) = (acceptor.clone(), router.clone());
        tokio::spawn(async move {
            let Ok(tls) = acceptor.accept(tcp).await else { return };
            let peer = Peer(tls.get_ref().1.peer_certificates().is_some_and(|c| !c.is_empty()));
            let service = hyper_util::service::TowerToHyperService::new(router.layer(Extension(peer)));
            let _ = hyper_util::server::conn::auto::Builder::new(hyper_util::rt::TokioExecutor::new())
                .serve_connection(hyper_util::rt::TokioIo::new(tls), service)
                .await;
        });
    }
}

/// Raft's way to the other nodes.
#[derive(Clone)]
pub struct Network {
    pub client: reqwest::Client,
}

pub struct Connection {
    client: reqwest::Client,
    target: NodeId,
    addr: String,
}

impl RaftNetworkFactory<TypeConfig> for Network {
    type Network = Connection;
    async fn new_client(&mut self, target: NodeId, node: &Member) -> Connection {
        Connection { client: self.client.clone(), target, addr: node.addr.clone() }
    }
}

impl Connection {
    async fn call<Req: Serialize, Resp: DeserializeOwned, E: std::error::Error + DeserializeOwned>(&self, path: &str, rpc: &Req) -> std::result::Result<Resp, RPCError<NodeId, Member, RaftError<NodeId, E>>> {
        let res = self
            .client
            .post(format!("https://{}/swarm/raft/{path}", self.addr))
            .json(rpc)
            .send()
            .await
            .map_err(|e| RPCError::Unreachable(Unreachable::new(&e)))?;
        if !res.status().is_success() {
            let e = std::io::Error::other(format!("{} answered {}", self.addr, res.status()));
            return Err(RPCError::Network(NetworkError::new(&e)));
        }
        let answer: std::result::Result<Resp, RaftError<NodeId, E>> = res.json().await.map_err(|e| RPCError::Network(NetworkError::new(&e)))?;
        answer.map_err(|e| RPCError::RemoteError(RemoteError::new(self.target, e)))
    }
}

impl RaftNetwork<TypeConfig> for Connection {
    async fn append_entries(&mut self, rpc: AppendEntriesRequest<TypeConfig>, _: RPCOption) -> std::result::Result<AppendEntriesResponse<NodeId>, RPCError<NodeId, Member, RaftError<NodeId>>> {
        self.call("append", &rpc).await
    }

    async fn install_snapshot(&mut self, rpc: InstallSnapshotRequest<TypeConfig>, _: RPCOption) -> std::result::Result<InstallSnapshotResponse<NodeId>, RPCError<NodeId, Member, RaftError<NodeId, InstallSnapshotError>>> {
        self.call("snapshot", &rpc).await
    }

    async fn vote(&mut self, rpc: VoteRequest<NodeId>, _: RPCOption) -> std::result::Result<VoteResponse<NodeId>, RPCError<NodeId, Member, RaftError<NodeId>>> {
        self.call("vote", &rpc).await
    }
}
