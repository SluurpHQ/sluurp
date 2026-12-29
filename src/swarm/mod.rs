//! Sluurp swarms: many servers acting as one. See `docs/swarm.md` for the whole design; this is its
//! first phase, the cluster itself.
//!
//! ```sh
//! sluurp cluster init --cluster-addr 10.0.0.1:7946      # prints a join token
//! sluurp serve --join <token> --cluster-addr 10.0.0.2:7946
//! sluurp cluster status
//! ```
//!
//! - **Who is in it** is agreed with Raft (openraft): the first 3 nodes vote (5 from 7 nodes), the
//!   rest follow the log as learners; a node that joins is promoted to voter by the leader when it has
//!   caught up and voters are missing.
//! - **Trust**: the cluster has a CA of its own, made by `init`. Every connection between nodes is TLS
//!   both ways with certificates it signed. The token pins the CA by its fingerprint and carries a
//!   secret; a node that proves the secret gets a certificate for its key, made from its request (its
//!   key never leaves it).
//! - **What is kept** is in `<dir>/swarm/`: this node's identity (`node.json`), certificate and key,
//!   the CA's certificate, and Raft's log (`raft.db`). The CA's key and the join secret are in the
//!   agreed state, so any voter can admit a node.

pub mod bus;
pub mod data;
pub mod dns;
pub mod files;
pub mod net;
pub mod pki;
pub mod plugins;
pub mod store;
pub mod upgrade;
pub mod wal;

use anyhow::{Context, Result, anyhow, bail};
use openraft::{ChangeMembers, Raft};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The cluster port, unless said otherwise.
pub const PORT: u16 = 7946;

/// A node as the cluster knows it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Member {
    pub name: String,
    /// Where its cluster port is reached: `host:port`.
    pub addr: String,
    /// What fails together with it (a rack, a data centre, a cloud zone), for placement.
    #[serde(default)]
    pub zone: String,
}

impl std::fmt::Display for Member {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} ({})", self.name, self.addr)
    }
}

/// What a change to the agreed state asks.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Request {
    /// The cluster's identity, written once by the node that made it.
    Setup { cluster: String, ca_cert: String, ca_key: String, secret: String },
    /// A new join secret: tokens made with the old one stop working.
    Rotate { secret: String },
    /// A setting every node reads alike.
    Set { key: String, value: Value },
    /// A file is kept: its key (where the app knows it) and its content's hash.
    File {
        key: String,
        hash: String,
        size: u64,
        #[serde(default)]
        chunks: Vec<String>,
    },
    /// A file is gone; its content goes when nothing else refers to it.
    Forget { key: String },
    /// Transactions committed on the leader: the pages they wrote, as an LTX file (none when it only says what
    /// changed), and the records they changed.
    Data {
        project: String,
        /// The node that wrote it, and its own mark for it: that node has it already.
        origin: u64,
        nonce: u64,
        // Absent in entries written before pages (rows then): those apply nothing, the file having them already.
        #[serde(default, with = "data::bytes64")]
        ltx: Vec<u8>,
        #[serde(default)]
        changes: Vec<data::Change>,
    },
}

/// A file as the cluster knows it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FileEntry {
    pub hash: String,
    pub size: u64,
    /// Its chunks' hashes, in order; empty when the file is one chunk, its own content.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chunks: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
}

/// What the cluster has agreed, beside who is in it.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Machine {
    pub cluster: String,
    pub ca_cert: String,
    pub ca_key: String,
    pub secret: String,
    pub config: BTreeMap<String, Value>,
    /// Every file kept in the cluster, by key.
    #[serde(default)]
    pub files: BTreeMap<String, FileEntry>,
}

impl Machine {
    fn apply(&mut self, request: &Request) -> Response {
        match request {
            Request::Setup { cluster, ca_cert, ca_key, secret } => {
                if self.cluster.is_empty() {
                    (self.cluster, self.ca_cert, self.ca_key, self.secret) = (cluster.clone(), ca_cert.clone(), ca_key.clone(), secret.clone());
                }
            }
            Request::Rotate { secret } => self.secret = secret.clone(),
            Request::Set { key, value } => {
                // A node says about itself what it knows when it knows it: its engine as it starts, its apps' data
                // model once they are open. What it said before about something else stands (see `Node::report`).
                match (key.starts_with("node:"), self.config.get_mut(key).and_then(Value::as_object_mut), value.as_object()) {
                    (true, Some(old), Some(new)) => old.extend(new.iter().map(|(k, v)| (k.clone(), v.clone()))),
                    _ => {
                        self.config.insert(key.clone(), value.clone());
                    }
                }
            }
            Request::File { key, hash, size, chunks } => {
                self.files.insert(key.clone(), FileEntry { hash: hash.clone(), size: *size, chunks: chunks.clone() });
            }
            Request::Forget { key } => {
                self.files.remove(key);
            }
            // Applied to the project's database by the store, not kept here.
            Request::Data { .. } => {}
        }
        Response { ok: true }
    }
}

openraft::declare_raft_types!(
    pub TypeConfig:
        D = Request,
        R = Response,
        NodeId = u64,
        Node = Member,
        Entry = openraft::Entry<TypeConfig>,
        SnapshotData = std::io::Cursor<Vec<u8>>,
        AsyncRuntime = openraft::TokioRuntime,
);

/// This node, as kept in `swarm/node.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Identity {
    pub id: u64,
    pub name: String,
    pub cluster: String,
    /// Where the cluster port listens.
    pub listen: String,
    /// Where other nodes reach it.
    pub addr: String,
    #[serde(default)]
    pub zone: String,
    /// Made by `cluster init` and not yet started: the first start makes the cluster.
    #[serde(default)]
    pub bootstrap: bool,
    /// What `init` made, written into the agreed state at the first start, then forgotten.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub setup: Option<(String, String)>,
}

pub fn dir_of(data: &Path) -> PathBuf {
    data.join("swarm")
}

/// The SQLite this build carries, as `SQLITE_VERSION_NUMBER` (3.46.0 is 3046000). Every node reads the leader's pages
/// with its own engine: a node must not follow one whose engine is newer, or it reads them its own way.
pub fn engine() -> i64 {
    rusqlite::version_number() as i64
}

/// An engine number as people write it: 3046000 is 3.46.0.
pub fn engine_text(n: i64) -> String {
    format!("{}.{}.{}", n / 1_000_000, n / 1000 % 1000, n % 1000)
}

/// Whether this data directory belongs to a swarm.
pub fn configured(data: &Path) -> bool {
    dir_of(data).join("node.json").exists()
}

fn write_private(path: &Path, text: &str) -> Result<()> {
    std::fs::write(path, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    }
    Ok(())
}

fn random_secret() -> String {
    let bytes: [u8; 24] = rand::random();
    data_encoding::BASE64URL_NOPAD.encode(&bytes)
}

fn sha(text: &str) -> String {
    use sha2::{Digest, Sha256};
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

fn hostname() -> String {
    std::env::var("HOSTNAME").or_else(|_| std::env::var("COMPUTERNAME")).unwrap_or_else(|_| "node".into()).to_lowercase()
}

/// The token another node joins with.
#[derive(Debug, Serialize, Deserialize)]
pub struct Token {
    /// The cluster's id.
    pub c: String,
    /// Nodes to ask.
    pub a: Vec<String>,
    /// The CA's fingerprint.
    pub f: String,
    /// The join secret.
    pub s: String,
}

impl Token {
    pub fn encode(&self) -> String {
        format!("SLUURP1-{}", data_encoding::BASE64URL_NOPAD.encode(&serde_json::to_vec(self).expect("a token")))
    }

    pub fn decode(text: &str) -> Result<Token> {
        let b64 = text.trim().strip_prefix("SLUURP1-").ok_or_else(|| anyhow!("not a Sluurp join token"))?;
        Ok(serde_json::from_slice(&data_encoding::BASE64URL_NOPAD.decode(b64.as_bytes()).map_err(|_| anyhow!("not a Sluurp join token"))?)?)
    }
}

/// A data directory's install id, made once and kept in its `install-id`.
pub fn install_id(data: &Path) -> String {
    let path = data.join("install-id");
    if let Ok(id) = std::fs::read_to_string(&path)
        && !id.trim().is_empty()
    {
        return id.trim().to_string();
    }
    let id = format!("{:016x}", rand::random::<u64>());
    let _ = std::fs::create_dir_all(data);
    let _ = std::fs::write(&path, &id);
    id
}

/// `sluurp cluster init`: a new cluster, of this node alone; it is made when the server next starts.
pub fn init(data: &Path, addr: &str, listen: Option<&str>, name: Option<&str>, zone: &str) -> Result<String> {
    let dir = dir_of(data);
    if configured(data) {
        bail!("{} is in a cluster already", data.display());
    }
    std::fs::create_dir_all(&dir)?;
    let cluster = install_id(data);
    let (ca_cert, ca_key) = pki::new_ca(&cluster)?;
    let name = name.map(str::to_string).unwrap_or_else(hostname);
    let (key, csr) = pki::new_key()?;
    let cert = pki::sign(&ca_cert, &ca_key, &csr, &name, addr)?;
    std::fs::write(dir.join("ca.pem"), &ca_cert)?;
    std::fs::write(dir.join("node.pem"), &cert)?;
    write_private(&dir.join("node.key"), &key.serialize_pem())?;
    let secret = random_secret();
    let identity = Identity {
        id: rand::random::<u64>() >> 1,
        name,
        cluster: cluster.clone(),
        listen: listen.unwrap_or(addr).to_string(),
        addr: addr.to_string(),
        zone: zone.to_string(),
        bootstrap: true,
        setup: Some((ca_key, secret.clone())),
    };
    write_private(&dir.join("node.json"), &serde_json::to_string_pretty(&identity)?)?;
    Ok(Token { c: cluster, a: vec![addr.to_string()], f: pki::fingerprint(&ca_cert)?, s: secret }.encode())
}

#[derive(Debug, Serialize, Deserialize)]
pub struct JoinRequest {
    pub secret: String,
    pub csr: String,
    pub id: u64,
    pub name: String,
    pub addr: String,
    #[serde(default)]
    pub zone: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct JoinAnswer {
    pub cluster: String,
    pub cert: String,
}

/// `sluurp serve --join <token>`, the first time: this node's certificate from the cluster, and its
/// identity written; the server then starts as one of its nodes.
pub async fn join(data: &Path, token: &str, addr: &str, listen: Option<&str>, name: Option<&str>, zone: &str) -> Result<()> {
    let token = Token::decode(token)?;
    let dir = dir_of(data);
    std::fs::create_dir_all(&dir)?;
    let first = net::first_contact()?;
    let mut last = anyhow!("no node in the token");
    for seed in &token.a {
        let ca = match first.get(format!("https://{seed}/swarm/ca")).send().await {
            Ok(r) => r.text().await?,
            Err(e) => {
                last = anyhow!("{seed}: {e}");
                continue;
            }
        };
        if pki::fingerprint(&ca)? != token.f {
            bail!("{seed} shows a CA that is not the token's: refusing to join");
        }
        let (key, csr) = pki::new_key()?;
        let name = name.map(str::to_string).unwrap_or_else(hostname);
        let id = rand::random::<u64>() >> 1;
        // Now the CA is known: the seed is checked against it, as every node from here on.
        let roots = reqwest::Certificate::from_pem(ca.as_bytes())?;
        let checked = reqwest::Client::builder().tls_certs_only([roots]).build()?;
        let request = JoinRequest { secret: token.s.clone(), csr, id, name: name.clone(), addr: addr.to_string(), zone: zone.to_string() };
        let res = checked.post(format!("https://{seed}/swarm/join")).json(&request).send().await.with_context(|| format!("joining through {seed}"))?;
        if !res.status().is_success() {
            bail!("{seed} refused: {}", res.text().await.unwrap_or_default());
        }
        let answer: JoinAnswer = res.json().await?;
        std::fs::write(dir.join("ca.pem"), &ca)?;
        std::fs::write(dir.join("node.pem"), &answer.cert)?;
        write_private(&dir.join("node.key"), &key.serialize_pem())?;
        // The cluster's data, copied before this node opens any of its own: what was here before is
        // replaced, so every node holds the same. The log goes on from each copy's position.
        let member = net::client(&ca, &answer.cert, &key.serialize_pem())?;
        let names: Vec<String> = member.get(format!("https://{seed}/swarm/projects")).send().await?.error_for_status()?.json().await?;
        for project in names {
            let res = member.get(format!("https://{seed}/swarm/copy/{project}")).send().await?;
            if !res.status().is_success() {
                bail!("copying {project} from {seed}: {}", res.text().await.unwrap_or_default());
            }
            let at: u64 = res.headers().get("x-sluurp-index").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).ok_or_else(|| anyhow!("{seed} sent {project} without its log position"))?;
            let bytes = res.bytes().await?;
            data::install(data, &project, &bytes, at)?;
            tracing::info!(project = %project, bytes = bytes.len(), at, "copied from the swarm");
        }
        let identity = Identity { id, name, cluster: answer.cluster, listen: listen.unwrap_or(addr).to_string(), addr: addr.to_string(), zone: zone.to_string(), bootstrap: false, setup: None };
        write_private(&dir.join("node.json"), &serde_json::to_string_pretty(&identity)?)?;
        return Ok(());
    }
    Err(last)
}

/// This process's node, when its data directory is in a swarm.
pub static NODE: std::sync::OnceLock<Arc<Node>> = std::sync::OnceLock::new();

/// Whether what must happen once in the whole swarm (a scheduled job, an agent's answer) happens here:
/// on a server of its own, always; in a swarm, on the leader only, the one node that writes. Elsewhere
/// it would run once per node: its writes refused, its emails sent again.
pub fn runs_here() -> bool {
    NODE.get().is_none() || data::leading()
}

/// In a swarm, only the leader writes: a request that may write (anything but GET, HEAD and OPTIONS,
/// and not a WebSocket) reaching another node is passed to the leader, and its answer passed back.
/// Reads stay where they land.
pub async fn forward_writes(request: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    use axum::response::IntoResponse;
    let Some(node) = NODE.get() else { return next.run(request).await };
    // A search by meaning (`?near=`) makes and keeps the vectors it lacks: a write.
    let near = request.uri().query().is_some_and(|q| q.split('&').any(|p| p.starts_with("near=")));
    let reads = matches!(*request.method(), axum::http::Method::GET | axum::http::Method::HEAD | axum::http::Method::OPTIONS) && !near;
    let socket = request.headers().get(axum::http::header::UPGRADE).is_some();
    // Passed on once: a node that thought it led and did not answers rather than passing it again.
    let passed = request.headers().contains_key("x-sluurp-forwarded");
    if reads || socket || passed || data::leading() {
        return next.run(request).await;
    }
    let mut web = None;
    for _ in 0..40 {
        let leader = node.raft.metrics().borrow().current_leader;
        if leader == Some(node.identity.id) {
            // Leading, and catching up with the log before it writes: a moment.
            if data::leading() {
                return next.run(request).await;
            }
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            continue;
        }
        web = leader.and_then(|id| node.store.machine().config.get(&format!("web:{id:016x}")).and_then(Value::as_str).map(str::to_string));
        if web.is_some() {
            break;
        }
        // An election under way: a moment, rather than an error.
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    let Some(web) = web else {
        return (axum::http::StatusCode::SERVICE_UNAVAILABLE, "the swarm has no leader just now: try again in a moment").into_response();
    };
    let target = format!("http://{web}{}", request.uri().path_and_query().map(|p| p.as_str()).unwrap_or("/"));
    let mut request = request;
    request.headers_mut().insert("x-sluurp-forwarded", axum::http::HeaderValue::from_static("1"));
    crate::proxy::forward(request, &target).await
}

/// This node, running in the swarm.
pub struct Node {
    pub identity: Identity,
    pub raft: Raft<TypeConfig>,
    pub store: store::Store,
    pub client: reqwest::Client,
    pub ca: String,
    /// `<dir>/swarm`: this node's files, its blobs among them.
    pub dir: PathBuf,
    /// When each other node last answered a ping.
    pub seen: std::sync::Mutex<std::collections::HashMap<u64, std::time::Instant>>,
}

/// How often the background work runs: a minute, or `SLUURP_SWARM_TICK` seconds (tests).
pub fn tick_seconds() -> u64 {
    std::env::var("SLUURP_SWARM_TICK").ok().and_then(|v| v.parse().ok()).unwrap_or(60)
}

/// How long a node may be silent before it is taken out and its files kept elsewhere: 10 minutes, or
/// `SLUURP_SWARM_GRACE` seconds. Also how long a content no file refers to is kept.
pub fn grace() -> std::time::Duration {
    std::time::Duration::from_secs(std::env::var("SLUURP_SWARM_GRACE").ok().and_then(|v| v.parse().ok()).unwrap_or(600))
}

/// How many voters a cluster of `n` nodes keeps.
fn voters_for(n: usize) -> usize {
    if n >= 7 { 5 } else { 3.min(n) }
}

impl Node {
    /// The node as `swarm/node.json` and its files say, its cluster port open and Raft running.
    pub async fn start(data: &Path) -> Result<Arc<Node>> {
        let dir = dir_of(data);
        let _ = data::RUNTIME.set(tokio::runtime::Handle::current());
        let mut identity: Identity = serde_json::from_str(&std::fs::read_to_string(dir.join("node.json"))?)?;
        let ca = std::fs::read_to_string(dir.join("ca.pem"))?;
        let cert = std::fs::read_to_string(dir.join("node.pem"))?;
        let key = std::fs::read_to_string(dir.join("node.key"))?;
        let client = net::client(&ca, &cert, &key)?;
        let store = store::Store::open(&dir.join("raft.db"))?;
        // The cluster's files were written with the engine its leader had (see `engine`): a node whose own is older
        // reads those pages its way. Better to stop and say so than to take a copy it would misread.
        if let Some(agreed) = store.machine().config.get("sqlite").and_then(Value::as_i64)
            && agreed > engine()
        {
            bail!("this node runs SQLite {} and the swarm's files were written with {}: upgrade this node before it starts again", engine_text(engine()), engine_text(agreed));
        }
        // The log is kept whole: a node that joins later replays every write from it.
        let config = openraft::Config {
            cluster_name: identity.cluster.clone(),
            heartbeat_interval: 250,
            election_timeout_min: 1000,
            election_timeout_max: 2000,
            snapshot_policy: openraft::SnapshotPolicy::Never,
            // Each entry is a transaction's pages: a node catching up takes them a few dozen at a time.
            max_payload_entries: 64,
            ..Default::default()
        };
        // Projects brought up to what this node has applied, before the log goes on.
        let (entries, at) = (store.data_entries()?, data.to_path_buf());
        let stale = tokio::task::spawn_blocking(move || data::recover(&at, entries)).await?;
        let (log, machine) = openraft::storage::Adaptor::new(store.clone());
        let raft = Raft::new(identity.id, Arc::new(config.validate()?), net::Network { client: client.clone() }, log, machine).await?;
        let node = Arc::new(Node { identity: identity.clone(), raft, store, client, ca, dir: dir.clone(), seen: Default::default() });
        let serving = node.clone();
        let (listen, cert2, key2) = (identity.listen.clone(), cert.clone(), key.clone());
        tokio::spawn(async move {
            if let Err(e) = net::serve(serving, &listen, &cert2, &key2).await {
                tracing::error!("the cluster port stopped: {e:#}");
            }
        });
        if identity.bootstrap {
            let me = Member { name: identity.name.clone(), addr: identity.addr.clone(), zone: identity.zone.clone() };
            node.raft.initialize(BTreeMap::from([(identity.id, me)])).await.ok();
            node.raft.wait(Some(std::time::Duration::from_secs(10))).current_leader(identity.id, "this node leads").await?;
            if let Some((ca_key, secret)) = identity.setup.take() {
                let ca_cert = node.ca.clone();
                node.raft.client_write(Request::Setup { cluster: identity.cluster.clone(), ca_cert, ca_key, secret }).await.map_err(|e| anyhow!("{e}"))?;
            }
            identity.bootstrap = false;
            write_private(&dir.join("node.json"), &serde_json::to_string_pretty(&identity)?)?;
        }
        let promoting = node.clone();
        tokio::spawn(async move { promoting.keep_voters().await });
        // What this node runs, said as it starts, whether or not an app is served: its version, and the SQLite it
        // reads the log's pages with (an app adds its data model's code later, see `report`).
        let saying = node.clone();
        tokio::spawn(async move {
            let value = json!({ "version": env!("CARGO_PKG_VERSION"), "sqlite": engine() });
            if let Err(e) = saying.write(Request::Set { key: format!("node:{:016x}", saying.identity.id), value }).await {
                tracing::warn!("saying this node's version and SQLite: {e:#}");
            }
        });
        let comparing = node.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(tick_seconds().max(1) * 5)).await;
                if comparing.raft.metrics().borrow().current_leader == Some(comparing.identity.id) {
                    data::compare(comparing.clone()).await;
                }
            }
        });
        let (pinging, filing, leading) = (node.clone(), node.clone(), node.clone());
        tokio::spawn(async move { leading.watch_lead().await });
        tokio::spawn(data::resync_all(stale));
        tokio::spawn(async move { pinging.keep_watch().await });
        tokio::spawn(async move { filing.keep_files().await });
        tracing::info!(node = %identity.name, id = identity.id, cluster = %identity.cluster, "in the swarm");
        eprintln!("Sluurp: node {} of swarm {}", identity.name, identity.cluster);
        Ok(node)
    }

    /// The leader's own address, if another node leads.
    /// What this node runs, said to the cluster for `cluster status`: Sluurp's version and, by app, the data model
    /// its code is for (see `model_code`), which the leader's agreed one is compared with.
    pub async fn report(&self, models: BTreeMap<String, String>) {
        let value = json!({ "version": env!("CARGO_PKG_VERSION"), "sqlite": engine(), "models": models });
        if let Err(e) = self.write(Request::Set { key: format!("node:{:016x}", self.identity.id), value }).await {
            tracing::warn!("this node's version could not be said: {e:#}");
        }
    }

    /// Whether node `id`'s code is for the data model the cluster agreed, for every app it serves: only such a
    /// node takes requests (see `dns::live` and `until_ready`). During an upgrade a node with older code than the
    /// model, or newer code the leader has not migrated to yet, steps aside rather than serve against the wrong one.
    pub fn in_step(&self, id: u64) -> bool {
        let config = &self.store.machine().config;
        // A node that has said nothing (no app, or not yet started one) holds no code for a model.
        let Some(said) = config.get(&format!("node:{id:016x}")) else { return true };
        said["models"].as_object().into_iter().flatten().all(|(app, code)| match config.get(&format!("migrated@{app}")) {
            Some(agreed) => agreed == code,
            None => true,
        })
    }

    /// The SQLite a node said it runs as it started (`report`), as `SQLITE_VERSION_NUMBER`; none until it has said.
    pub fn said_engine(&self, id: u64) -> Option<i64> {
        self.store.machine().config.get(&format!("node:{id:016x}")).and_then(|said| said["sqlite"].as_i64())
    }

    /// Whether this node leads now.
    pub fn is_leader(&self) -> bool {
        self.raft.metrics().borrow().current_leader == Some(self.identity.id)
    }

    pub fn leader_addr(&self) -> Option<String> {
        let m = self.raft.metrics().borrow().clone();
        let leader = m.current_leader?;
        if leader == self.identity.id {
            return None;
        }
        m.membership_config.membership().get_node(&leader).map(|n| n.addr.clone())
    }

    /// A node asks in: its secret checked, its certificate signed, and it is added as a learner. Asked of
    /// another node than the leader, it is passed on to the leader.
    pub async fn admit(&self, request: JoinRequest) -> Result<JoinAnswer> {
        if let Some(leader) = self.leader_addr() {
            let res = self.client.post(format!("https://{leader}/swarm/join")).json(&request).send().await?;
            if !res.status().is_success() {
                bail!("{}", res.text().await.unwrap_or_default());
            }
            return Ok(res.json().await?);
        }
        let machine = self.store.machine();
        if machine.secret.is_empty() || sha(&request.secret) != sha(&machine.secret) {
            bail!("the token's secret is not this cluster's (was it rotated?)");
        }
        let members = self.raft.metrics().borrow().membership_config.membership().nodes().map(|(id, _)| *id).collect::<BTreeSet<_>>();
        if members.contains(&request.id) {
            bail!("a node with id {} is in the cluster already", request.id);
        }
        let cert = pki::sign(&machine.ca_cert, &machine.ca_key, &request.csr, &request.name, &request.addr)?;
        let member = Member { name: request.name.clone(), addr: request.addr.clone(), zone: request.zone.clone() };
        self.raft.add_learner(request.id, member, false).await.map_err(|e| anyhow!("{e}"))?;
        tracing::info!(node = %request.name, addr = %request.addr, "a node joined");
        Ok(JoinAnswer { cluster: machine.cluster, cert })
    }

    /// While this node leads: learners that have caught up become voters, until the cluster has as many
    /// as its size wants.
    async fn keep_voters(self: Arc<Self>) {
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(1)).await;
            let m = self.raft.metrics().borrow().clone();
            if m.current_leader != Some(self.identity.id) {
                continue;
            }
            let membership = m.membership_config.membership().clone();
            let voters: BTreeSet<u64> = membership.voter_ids().collect();
            // A node that stepped aside (a handover) is not given its vote back: it is about to leave.
            let stepped: Vec<u64> = membership.nodes().map(|(id, _)| *id).filter(|id| !voters.contains(id) && self.store.machine().config.get(&format!("aside:{id:016x}")).is_some()).collect();
            let all: Vec<u64> = membership.nodes().map(|(id, _)| *id).collect();
            if voters.len() >= voters_for(all.len()) {
                continue;
            }
            let last = m.last_log_index.unwrap_or(0);
            let caught_up = |id: &u64| m.replication.as_ref().and_then(|r| r.get(id).cloned().flatten()).is_some_and(|l| l.index + 10 >= last);
            // The engine a node reads the leader's pages with: the one it said as it started (`report`). A node that
            // has not said, or said an older one, follows the log but does not vote until it runs a newer build.
            let engine = engine();
            let reads = |id: &u64| self.said_engine(*id).is_some_and(|said| said >= engine);
            if let Some(next) = all.iter().find(|id| !voters.contains(id) && !stepped.contains(id) && caught_up(id)) {
                if !reads(next) {
                    tracing::debug!(id = next, mine = engine_text(engine), "a node that has not said its SQLite (or said an older one): a learner until it runs a newer build");
                    continue;
                }
                match self.raft.change_membership(ChangeMembers::AddVoterIds(BTreeSet::from([*next])), false).await {
                    Ok(_) => tracing::info!(id = next, "a node votes now"),
                    Err(e) => tracing::warn!("promoting {next}: {e}"),
                }
            }
        }
    }

    /// Where this node takes web requests (`host:port`), for the others and for DNS (see `dns`): said
    /// once it has started, and again whenever it starts.
    pub fn announce_web(self: &Arc<Self>, web: String) {
        let node = self.clone();
        tokio::spawn(async move {
            let key = format!("web:{:016x}", node.identity.id);
            if node.store.machine().config.get(&key).and_then(Value::as_str) == Some(web.as_str()) {
                return;
            }
            if let Err(e) = node.write(Request::Set { key, value: json!(web) }).await {
                tracing::warn!("saying where this node takes requests: {e:#}");
            }
        });
    }

    /// A change to the agreed state: made here when this node leads, else sent to the leader.
    pub async fn write(&self, request: Request) -> Result<()> {
        for _ in 0..20 {
            match self.leader_addr() {
                None if self.raft.metrics().borrow().current_leader == Some(self.identity.id) => {
                    self.raft.client_write(request).await.map_err(|e| anyhow!("{e}"))?;
                    return Ok(());
                }
                None => tokio::time::sleep(std::time::Duration::from_millis(250)).await,
                Some(leader) => {
                    let res = self.client.post(format!("https://{leader}/swarm/write")).json(&request).send().await?;
                    if res.status().is_success() {
                        return Ok(());
                    }
                    tracing::debug!("{leader} did not take the write: {}", res.text().await.unwrap_or_default());
                    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                }
            }
        }
        bail!("no leader took the change")
    }

    /// As this node starts leading a term: once every entry before its own is applied here, it writes (`data::leading`),
    /// and does what a writer does as it starts (`data::LED`: its open projects migrated).
    async fn watch_lead(self: Arc<Self>) {
        let mut metrics = self.raft.metrics();
        loop {
            let (leads, term, last) = {
                let m = metrics.borrow_and_update();
                (m.current_leader == Some(self.identity.id), m.current_term, m.last_log_index.unwrap_or(0))
            };
            if leads && data::READY_TERM.load(std::sync::atomic::Ordering::SeqCst) != term {
                // Every entry this node had when it took the lead, its own term's first included, applied.
                let caught_up = self.raft.wait(Some(std::time::Duration::from_secs(30))).applied_index_at_least(Some(last), "caught up with the log").await;
                // A majority still follows it in this term: a node restarted as the leader it was is not, once the
                // others have moved on.
                let confirmed = caught_up.is_ok() && tokio::time::timeout(std::time::Duration::from_secs(5), self.raft.ensure_linearizable()).await.is_ok_and(|r| r.is_ok());
                let still = { let m = self.raft.metrics(); let m = m.borrow(); m.current_leader == Some(self.identity.id) && m.current_term == term };
                if !confirmed {
                    if still {
                        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
                    } else if metrics.changed().await.is_err() {
                        return;
                    }
                    continue;
                }
                if still {
                    data::took_lead();
                    data::READY_TERM.store(term, std::sync::atomic::Ordering::SeqCst);
                    tracing::info!(term, "leading the swarm, caught up with the log");
                    // What this node's files are written with, agreed before the first page (a migration's among
                    // them): a node whose engine is older stops or stays a learner rather than read them its own way.
                    let engine = engine();
                    if self.store.machine().config.get("sqlite").and_then(Value::as_i64) != Some(engine) {
                        match self.raft.client_write(Request::Set { key: "sqlite".to_string(), value: json!(engine) }).await {
                            Ok(_) => tracing::info!(sqlite = %engine_text(engine), "the swarm's files are written with this node's SQLite"),
                            Err(e) => tracing::warn!("saying this node's SQLite: {e}"),
                        }
                    }
                    if let Some(led) = data::LED.get() {
                        led().await;
                    }
                }
                continue;
            }
            if metrics.changed().await.is_err() {
                return;
            }
        }
    }

    /// Ping every other node every 2 seconds. While this node leads, a node silent for longer than the
    /// grace period is taken out of the cluster, so placement keeps its files on others.
    async fn keep_watch(self: Arc<Self>) {
        let started = std::time::Instant::now();
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
            let members: Vec<(u64, Member)> = self.raft.metrics().borrow().membership_config.membership().nodes().map(|(id, m)| (*id, m.clone())).collect();
            for (id, m) in &members {
                if *id == self.identity.id {
                    continue;
                }
                let up = self.client.get(format!("https://{}/swarm/ping", m.addr)).timeout(std::time::Duration::from_secs(2)).send().await.is_ok_and(|r| r.status().is_success());
                if up {
                    self.seen.lock().expect("seen").insert(*id, std::time::Instant::now());
                } else if self.seen.lock().expect("seen").get(id).is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(6)) {
                    // Silent a few seconds: its people are no longer in rooms here.
                    bus::gone(*id);
                }
            }
            if self.raft.metrics().borrow().current_leader != Some(self.identity.id) || started.elapsed() < grace() {
                continue;
            }
            let gone: BTreeSet<u64> = {
                let seen = self.seen.lock().expect("seen");
                members.iter().map(|(id, _)| *id).filter(|id| *id != self.identity.id && seen.get(id).is_none_or(|t| t.elapsed() > grace())).collect()
            };
            // Never below a majority of what is left: a split must not shrink both sides.
            if gone.is_empty() || gone.len() * 2 >= members.len() {
                continue;
            }
            for id in &gone {
                tracing::warn!(id, "silent for longer than the grace period: taken out of the cluster");
            }
            let voters: BTreeSet<u64> = self.raft.metrics().borrow().membership_config.membership().voter_ids().filter(|v| gone.contains(v)).collect();
            if !voters.is_empty() {
                let _ = self.raft.change_membership(ChangeMembers::RemoveVoters(voters), false).await;
            }
            let _ = self.raft.change_membership(ChangeMembers::RemoveNodes(gone), false).await;
        }
    }

    /// The cluster as this node sees it.
    pub async fn status(&self) -> Value {
        let m = self.raft.metrics().borrow().clone();
        let membership = m.membership_config.membership().clone();
        let voters: BTreeSet<u64> = membership.voter_ids().collect();
        let last = m.last_log_index.unwrap_or(0);
        let agreed = self.store.machine().config.get("sqlite").and_then(Value::as_i64);
        let nodes: Vec<Value> = membership
            .nodes()
            .map(|(id, n)| {
                let matched = m.replication.as_ref().and_then(|r| r.get(id).cloned().flatten()).map(|l| l.index);
                // Its version, and whether it waits for the leader to make the data model its code is for.
                let config = &self.store.machine().config;
                let said = config.get(&format!("node:{id:016x}")).cloned().unwrap_or(Value::Null);
                let waiting = said["models"].as_object().into_iter().flatten().any(|(app, code)| config.get(&format!("migrated@{app}")) != Some(code));
                let sqlite = said["sqlite"].as_i64();
                json!({
                    "version": said["version"],
                    "sqlite": sqlite.map(engine_text).unwrap_or_default(),
                    "sqlite_behind": sqlite.zip(agreed).is_some_and(|(said, agreed)| said < agreed),
                    "waiting": waiting,
                    "id": id.to_string(), "name": n.name, "addr": n.addr, "zone": n.zone,
                    "role": if Some(*id) == m.current_leader { "leader" } else if voters.contains(id) { "voter" } else { "learner" },
                    "behind": matched.map(|i| last.saturating_sub(i)),
                    "me": *id == self.identity.id,
                })
            })
            .collect();
        json!({
            "cluster": self.identity.cluster,
            "me": self.identity.id.to_string(),
            "leader": m.current_leader.map(|l| l.to_string()),
            "term": m.current_term,
            "log": last,
            "sqlite": engine_text(engine()),
            "applied": m.last_applied.map(|l| l.index),
            "nodes": nodes,
            "drifted": data::DRIFTED.lock().expect("drifted").clone(),
        })
    }

    /// This node leads: the leader is asked to step aside for it (see `step_aside`), and this node, by then the one
    /// with the vote, is elected. Waits until it leads. A live leader's lease makes an election called from here
    /// fail, so the leader hands over rather than being outvoted.
    pub async fn lead(&self) -> Result<()> {
        if self.is_leader() {
            return Ok(());
        }
        for _ in 0..40 {
            if let Some(leader) = self.leader_addr() {
                let res = self.client.post(format!("https://{leader}/swarm/step-aside/{}", self.identity.id)).send().await?;
                if !res.status().is_success() {
                    bail!("the leader would not hand over: {}", res.text().await.unwrap_or_default());
                }
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        self.raft
            .wait(Some(std::time::Duration::from_secs(8)))
            .current_leader(self.identity.id, "this node leads")
            .await
            .map_err(|e| anyhow!("this node did not become the leader: {e}"))?;
        tracing::info!("this node leads, as asked");
        Ok(())
    }

    /// On the leader: it gives up its vote for node `to` (a voter that has caught up), staying in the cluster as a
    /// learner; with the vote theirs, the others elect `to`. The leader's node can then leave, or vote again.
    pub async fn step_aside(&self, to: u64) -> Result<()> {
        if !self.is_leader() {
            bail!("this node does not lead");
        }
        let m = self.raft.metrics().borrow().clone();
        let membership = m.membership_config.membership().clone();
        if !membership.voter_ids().any(|v| v == to) {
            bail!("node {to} does not vote yet: wait until it has caught up");
        }
        let last = m.last_log_index.unwrap_or(0);
        if !m.replication.as_ref().and_then(|r| r.get(&to).cloned().flatten()).is_some_and(|l| l.index + 2 >= last) {
            bail!("node {to} has not caught up yet");
        }
        // Said first, so the next leader does not give it its vote back: it is about to leave.
        self.raft
            .client_write(Request::Set { key: format!("aside:{:016x}", self.identity.id), value: json!(true) })
            .await
            .map_err(|e| anyhow!("{e}"))?;
        self.raft
            .change_membership(ChangeMembers::RemoveVoters(BTreeSet::from([self.identity.id])), true)
            .await
            .map_err(|e| anyhow!("{e}"))?;
        tracing::info!(to, "stepped aside: node {to} leads now");
        Ok(())
    }

    /// On the leader: a node taken out of the cluster, its vote first.
    pub async fn remove(&self, id: u64) -> Result<()> {
        if !self.is_leader() {
            bail!("only the leader changes who is in the cluster");
        }
        if id == self.identity.id {
            bail!("the leader cannot take itself out: another node leads first");
        }
        let membership = self.raft.metrics().borrow().membership_config.membership().clone();
        if membership.voter_ids().any(|v| v == id) {
            self.raft.change_membership(ChangeMembers::RemoveVoters(BTreeSet::from([id])), false).await.map_err(|e| anyhow!("{e}"))?;
        }
        self.raft.change_membership(ChangeMembers::RemoveNodes(BTreeSet::from([id])), false).await.map_err(|e| anyhow!("{e}"))?;
        tracing::info!(id, "a node left the cluster");
        Ok(())
    }

    /// This node leaves the cluster, to be stopped: leading, it first hands the lead to a voter that has caught
    /// up; then the leader takes it out. Its data stays as it was; the others go on without it.
    pub async fn leave(&self) -> Result<()> {
        if self.is_leader() {
            let m = self.raft.metrics().borrow().clone();
            let membership = m.membership_config.membership().clone();
            let last = m.last_log_index.unwrap_or(0);
            let next = membership
                .voter_ids()
                .filter(|id| *id != self.identity.id)
                .find(|id| m.replication.as_ref().and_then(|r| r.get(id).cloned().flatten()).is_some_and(|l| l.index + 2 >= last))
                .ok_or_else(|| anyhow!("no other node votes and has caught up: start the next one first"))?;
            self.step_aside(next).await?;
        }
        for _ in 0..40 {
            if let Some(leader) = self.leader_addr() {
                let res = self.client.post(format!("https://{leader}/swarm/remove/{}", self.identity.id)).send().await?;
                if res.status().is_success() {
                    return Ok(());
                }
                tracing::debug!("{leader} did not take this node out yet: {}", res.text().await.unwrap_or_default());
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
        bail!("no leader took this node out")
    }

    /// A join token for this cluster now: its secret, and the voters' addresses to ask.
    pub fn token(&self) -> Result<String> {
        let machine = self.store.machine();
        let m = self.raft.metrics().borrow().clone();
        let membership = m.membership_config.membership();
        let addrs = membership.voter_ids().filter_map(|id| membership.get_node(&id).map(|n| n.addr.clone())).collect();
        Ok(Token { c: machine.cluster, a: addrs, f: pki::fingerprint(&self.ca)?, s: machine.secret }.encode())
    }
}

/// `sluurp cluster lead` and `leave`, asked of the node running on this data directory.
pub async fn order(data: &Path, what: &str) -> Result<()> {
    let dir = dir_of(data);
    let identity: Identity = serde_json::from_str(&std::fs::read_to_string(dir.join("node.json")).context("this directory is in no cluster")?)?;
    let client = net::client(&std::fs::read_to_string(dir.join("ca.pem"))?, &std::fs::read_to_string(dir.join("node.pem"))?, &std::fs::read_to_string(dir.join("node.key"))?)?;
    let res = client.post(format!("https://{}/swarm/{what}", identity.addr)).send().await.context("is the server running? (sluurp serve)")?;
    if !res.status().is_success() {
        bail!("{}", res.text().await.unwrap_or_default());
    }
    Ok(())
}

/// `sluurp cluster status` and `token`, asked of the node running on this data directory.
pub async fn ask(data: &Path, what: &str) -> Result<Value> {
    let dir = dir_of(data);
    let identity: Identity = serde_json::from_str(&std::fs::read_to_string(dir.join("node.json")).context("this directory is in no cluster")?)?;
    let client = net::client(&std::fs::read_to_string(dir.join("ca.pem"))?, &std::fs::read_to_string(dir.join("node.pem"))?, &std::fs::read_to_string(dir.join("node.key"))?)?;
    let res = client.get(format!("https://{}/swarm/{what}", identity.addr)).send().await.context("is the server running? (sluurp serve)")?;
    Ok(res.json().await?)
}
