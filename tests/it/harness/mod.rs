//! Shared test harness: boots the real server on an ephemeral port and hands
//! out clients that carry (or deliberately lack) a token.

#![allow(dead_code)]

use futures::StreamExt;
use serde_json::{Value, json};
use sluurp::api::AppState;
use sluurp::projects::Projects;
use sluurp::sys::Sys;
use std::sync::Arc;

pub const ADMIN_EMAIL: &str = "principal@springfield.k12.us";
pub const ADMIN_PASSWORD: &str = "chalkboard-gag";
/// Every seeded user shares this, set by the import.
pub const USER_PASSWORD: &str = "springfield123";

pub struct Server {
    pub base: String,
    http: reqwest::Client,
    pub admin_token: String,
    projects: Arc<Projects>,
    /// The plugins of the app it serves, which take the import sections named for them (`pages`, `conversations`).
    plugins: Vec<String>,
}

/// A caller: the same server, seen through one identity.
pub struct Client {
    base: String,
    http: reqwest::Client,
    token: Option<String>,
    project: Option<String>,
    host: Option<String>,
    project_header: Option<String>,
    app: Option<String>,
    reason: Option<String>,
    headers: Vec<(String, String)>,
}

impl Server {
    pub async fn start() -> Server {
        Server::start_with(sluurp::Config::default()).await
    }

    /// A server that routes by hostname to whichever app claims it, which is
    /// what a test of served app files needs.
    pub async fn start_serving_apps() -> Server {
        Server::start_with(sluurp::Config {
            multi_app: true,
            ..sluurp::Config::default()
        })
        .await
    }

    /// A server whose ambient effects a test supplies — a fake directory, say.
    pub async fn start_with_sys(sys: Sys) -> Server {
        Server::start_with_both(sluurp::Config::default(), sys).await
    }

    pub async fn start_with(config: sluurp::Config) -> Server {
        Server::start_with_both(config, Sys::deterministic()).await
    }

    pub async fn start_with_both(config: sluurp::Config, sys: Sys) -> Server {
        Server::start_on(config, sys, None).await
    }

    /// A server serving an app's folder, as `--public` does: its schema, its plugins' migrations and its own
    /// run first, and its functions are found there.
    pub async fn start_serving(dir: &std::path::Path) -> Server {
        let config = sluurp::Config { public_dir: Some(dir.to_path_buf()), ..sluurp::Config::default() };
        Server::start_on(config, Sys::deterministic(), Some(dir.to_path_buf())).await
    }

    /// A server with the Pages plugin installed (copied from the plugins repository beside this one), for what
    /// reads or writes pages while they move from Sluurp into the plugin.
    pub async fn start_with_pages() -> Server {
        Server::start_with_pages_sys(Sys::deterministic()).await
    }

    pub async fn start_with_pages_sys(sys: Sys) -> Server {
        Server::start_with_plugins_sys(&["pages", "blocks"], sys).await
    }

    /// Pages with a model: the AI plugin besides.
    pub async fn start_with_ai() -> Server {
        Server::start_with_plugins(&["pages", "blocks", "ai"]).await
    }

    /// A server serving an app with these plugins and the plugins they need (copied from the plugins repositories
    /// beside this one: the free plugins', then the Pro plugins').
    pub async fn start_with_plugins(plugins: &[&str]) -> Server {
        Server::start_with_plugins_sys(plugins, Sys::deterministic()).await
    }

    pub async fn start_with_plugins_sys(plugins: &[&str], sys: Sys) -> Server {
        let app = scratch_dir("plugins-app");
        let beside = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut wanted: Vec<String> = plugins.iter().map(|p| p.to_string()).collect();
        while let Some(plugin) = wanted.pop() {
            let to = app.join(format!("plugins/{plugin}"));
            if to.exists() {
                continue;
            }
            let from = ["sluurp-plugins", "sluurp-plugins-pro"]
                .iter()
                .map(|repo| beside.join(repo).join(&plugin))
                .find(|dir| dir.join("plugin.json").is_file())
                .unwrap_or_else(|| panic!("no plugin {plugin} in the plugins repositories beside this one"));
            copy_dir(&from, &to);
            // What it needs, other plugins (not `npm:` or `font:` packages), comes with it.
            let manifest: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(from.join("plugin.json")).unwrap()).unwrap();
            wanted.extend(manifest["deps"].as_object().into_iter().flatten().map(|(k, _)| k.clone()).filter(|k| !k.contains(':')));
        }
        std::fs::write(app.join("index.html"), "<h1>app</h1>").unwrap();
        let config = sluurp::Config { public_dir: Some(app.clone()), ..sluurp::Config::default() };
        Server::start_on(config, sys, Some(app)).await
    }

    async fn start_on(config: sluurp::Config, sys: Sys, public: Option<std::path::PathBuf>) -> Server {
        sluurp::functions::bun::use_process_for_tests();
        let projects = Arc::new(Projects::in_memory(sys.clone()));
        let mut state = AppState::new(projects.clone(), sys);
        if let Some(dir) = &public {
            state.public_dir = Some(dir.clone());
            // Its plugins' migrations, as the server runs them at start, but with no snapshot: a database
            // kept only in memory cannot be copied out and put back.
            let db = projects.get(sluurp::projects::DEFAULT_PROJECT).await.unwrap();
            for (migrations, key) in sluurp::plugin_migrations_of(dir) {
                sluurp::app_migrations::run(db.clone(), &key, &migrations, &state.sys, false, None, Some(dir)).await.unwrap();
            }
        }
        let app = sluurp::app(state, config);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
            .unwrap();
        });

        let mut server = Server {
            base: format!("http://{addr}"),
            http: reqwest::Client::new(),
            admin_token: String::new(),
            projects,
            plugins: public.as_deref().map(sluurp::plugin_calls::installed).unwrap_or_default(),
        };
        server.admin_token = server.install_superuser(None).await;
        server
    }

    /// Create the first administrator of a project and return its token.
    pub async fn install_superuser(&self, project: Option<&str>) -> String {
        let client = Client {
            base: self.base.clone(),
            http: self.http.clone(),
            token: None,
            project: project.map(|p| p.to_string()),
            host: None,
            project_header: None,
            app: None,
            reason: None,
            headers: Vec::new(),
        };
        let (status, body) = client
            .post(
                "/api/superusers/install",
                &json!({ "email": ADMIN_EMAIL, "password": ADMIN_PASSWORD }),
            )
            .await;
        assert_eq!(status, 201, "installing superuser: {body}");

        let (status, body) = client
            .post(
                "/api/collections/_superusers/auth-with-password",
                &json!({ "identity": ADMIN_EMAIL, "password": ADMIN_PASSWORD }),
            )
            .await;
        assert_eq!(status, 200, "superuser login: {body}");
        body["token"].as_str().unwrap().to_string()
    }

    /// Where this server keeps uploaded bytes for a project.
    ///
    /// For the tests that care about the layout on disk rather than about
    /// what the API returns — sharding being the obvious one, since every
    /// observable behaviour is identical either way.
    pub fn files_dir(&self, project: &str) -> std::path::PathBuf {
        self.projects.files_dir(project)
    }

    /// The control-plane project, for tests that set up bundles directly.
    pub async fn control(&self) -> std::sync::Arc<dyn sluurp::storage::Storage> {
        self.projects.control().await.unwrap()
    }

    /// A project's store, for tests that set up what an older version wrote.
    pub async fn store(&self, project: &str) -> std::sync::Arc<dyn sluurp::storage::Storage> {
        self.projects.get(project).await.unwrap()
    }

    /// Database operations performed by a project's store so far.
    pub async fn store_ops(&self, project: &str) -> u64 {
        self.projects.get(project).await.unwrap().store_ops()
    }

    pub fn admin_token(&self) -> &str {
        &self.admin_token
    }

    pub fn admin(&self) -> Client {
        self.client(Some(self.admin_token.clone()), None)
    }

    /// Where this server keeps its backups.
    pub fn snapshots_dir(&self) -> std::path::PathBuf {
        self.projects.snapshots_dir()
    }

    pub fn anon(&self) -> Client {
        self.client(None, None)
    }

    pub fn admin_of(&self, project: &str, token: &str) -> Client {
        self.client(Some(token.to_string()), Some(project))
    }

    pub fn anon_of(&self, project: &str) -> Client {
        self.client(None, Some(project))
    }

    fn client(&self, token: Option<String>, project: Option<&str>) -> Client {
        Client {
            base: self.base.clone(),
            http: self.http.clone(),
            token,
            project: project.map(|p| p.to_string()),
            host: None,
            project_header: None,
            app: None,
            reason: None,
            headers: Vec::new(),
        }
    }

    /// A caller holding an arbitrary token, for cross-project checks.
    pub fn client_with_token(&self, token: &str) -> Client {
        self.client(Some(token.to_string()), None)
    }

    /// Sign in as a seeded user.
    pub async fn login(&self, collection: &str, email: &str, password: &str) -> Client {
        let (status, body) = self
            .anon()
            .post(
                &format!("/api/collections/{collection}/auth-with-password"),
                &json!({ "identity": email, "password": password }),
            )
            .await;
        assert_eq!(status, 200, "login as {email}: {body}");
        self.client(Some(body["token"].as_str().unwrap().to_string()), None)
    }

    /// Provision the whole school model from the example document.
    pub async fn seed_school(&self) -> Value {
        let mut doc: Value =
            serde_json::from_str(include_str!("../../fixtures/school.schema.json")).unwrap();
        // Each section and the plugin that takes it.
        for (section, plugin) in [("pages", "pages"), ("conversations", "conversations"), ("feeds", "social"), ("posts", "social")] {
            if !self.plugins.iter().any(|p| p == plugin) {
                doc.as_object_mut().unwrap().remove(section);
            }
        }
        let (status, report) = self.admin().post("/api/import", &doc).await;
        assert_eq!(status, 200, "import failed: {report}");
        report
    }
}

impl Client {
    /// The token it carries, for a request made by hand.
    pub fn token(&self) -> &str {
        self.token.as_deref().unwrap_or("")
    }

    fn url(&self, path: &str) -> String {
        match &self.project {
            None => format!("{}{path}", self.base),
            Some(p) => {
                let sep = if path.contains('?') { '&' } else { '?' };
                format!("{}{path}{sep}project={p}", self.base)
            }
        }
    }

    /// Pretend this request arrived on a given hostname.
    pub fn with_host(mut self, host: &str) -> Client {
        self.host = Some(host.to_string());
        self
    }

    /// Call as a page of a mounted frontend would: `X-Sluurp-App`.
    pub fn with_app(mut self, app: &str) -> Client {
        self.app = Some(app.to_string());
        self
    }

    /// Say why, as `X-Sluurp-Reason`: kept with the changes this makes.
    pub fn with_reason(mut self, reason: &str) -> Client {
        self.reason = Some(reason.to_string());
        self
    }

    /// Send a header with every request: as a proxy in front would (`x-forwarded-for`, `cf-ipcountry`).
    pub fn with_header(mut self, name: &str, value: &str) -> Client {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }

    /// Ask for a project explicitly, which a pinned app must ignore.
    pub fn with_project_header(mut self, project: &str) -> Client {
        self.project_header = Some(project.to_string());
        self
    }

    fn request(&self, method: reqwest::Method, path: &str) -> reqwest::RequestBuilder {
        let mut req = self.http.request(method, self.url(path));
        if let Some(host) = &self.host {
            req = req.header(reqwest::header::HOST, host);
        }
        if let Some(project) = &self.project_header {
            req = req.header("x-sluurp-project", project);
        }
        if let Some(app) = &self.app {
            req = req.header("x-sluurp-app", app);
        }
        if let Some(reason) = &self.reason {
            req = req.header("x-sluurp-reason", reason);
        }
        for (name, value) in &self.headers {
            req = req.header(name.as_str(), value.as_str());
        }
        match &self.token {
            Some(t) => req.bearer_auth(t),
            None => req,
        }
    }

    async fn send(&self, req: reqwest::RequestBuilder) -> (u16, Value) {
        let res = req.send().await.unwrap();
        let status = res.status().as_u16();
        (status, res.json().await.unwrap_or(Value::Null))
    }

    pub async fn get(&self, path: &str) -> (u16, Value) {
        self.send(self.request(reqwest::Method::GET, path)).await
    }

    pub async fn post(&self, path: &str, body: &Value) -> (u16, Value) {
        self.send(self.request(reqwest::Method::POST, path).json(body))
            .await
    }

    pub async fn patch(&self, path: &str, body: &Value) -> (u16, Value) {
        self.send(self.request(reqwest::Method::PATCH, path).json(body))
            .await
    }

    /// Any method, with a JSON body: a DELETE that says what to delete.
    pub async fn send_json(
        &self,
        method: reqwest::Method,
        path: &str,
        body: &Value,
    ) -> (u16, Value) {
        self.send(self.request(method, path).json(body)).await
    }

    pub async fn put(&self, path: &str, body: &Value) -> (u16, Value) {
        self.send(self.request(reqwest::Method::PUT, path).json(body))
            .await
    }

    /// Multipart upload of one file part named "file".
    pub async fn upload(&self, path: &str, filename: &str, bytes: Vec<u8>) -> (u16, Value) {
        let part = reqwest::multipart::Part::bytes(bytes).file_name(filename.to_string());
        let form = reqwest::multipart::Form::new().part("file", part);
        let req = self.request(reqwest::Method::POST, path).multipart(form);
        self.send(req).await
    }

    /// A record and its file in one multipart request: the fields as JSON in `data`, the file named for its field.
    pub async fn create_with_file(&self, path: &str, data: &Value, field: &str, filename: &str, bytes: Vec<u8>) -> (u16, Value) {
        let part = reqwest::multipart::Part::bytes(bytes).file_name(filename.to_string());
        let form = reqwest::multipart::Form::new().text("data", data.to_string()).part(field.to_string(), part);
        let req = self.request(reqwest::Method::POST, path).multipart(form);
        self.send(req).await
    }

    /// A file as the request body, with its content type.
    pub async fn post_bytes(&self, path: &str, content_type: &str, bytes: Vec<u8>) -> (u16, Value) {
        let req = self
            .request(reqwest::Method::POST, path)
            .header(reqwest::header::CONTENT_TYPE, content_type)
            .body(bytes);
        self.send(req).await
    }

    /// Raw bytes plus headers, for asserting on served files.
    pub async fn download(&self, path: &str) -> (u16, Vec<u8>, reqwest::header::HeaderMap) {
        let res = self
            .request(reqwest::Method::GET, path)
            .send()
            .await
            .unwrap();
        let status = res.status().as_u16();
        let headers = res.headers().clone();
        let bytes = res.bytes().await.unwrap().to_vec();
        (status, bytes, headers)
    }

    /// A download that offers an ETag, for asserting on revalidation.
    pub async fn download_if_none_match(
        &self,
        path: &str,
        etag: &str,
    ) -> (u16, Vec<u8>, reqwest::header::HeaderMap) {
        let res = self
            .request(reqwest::Method::GET, path)
            .header(reqwest::header::IF_NONE_MATCH, etag)
            .send()
            .await
            .unwrap();
        let status = res.status().as_u16();
        let headers = res.headers().clone();
        let bytes = res.bytes().await.unwrap().to_vec();
        (status, bytes, headers)
    }

    /// Open an SSE stream at an arbitrary path.
    /// Open a socket as this caller.
    ///
    /// A browser cannot set a header on a WebSocket handshake, so the token
    /// travels in the query exactly as the client library sends it — which
    /// is the path worth testing.
    pub async fn socket(&self, subscribe: &[&str]) -> Socket {
        let mut url = self.base.replace("http://", "ws://") + "/api/ws";
        let mut query = Vec::new();
        if !subscribe.is_empty() {
            query.push(format!("subscribe={}", subscribe.join(",")));
        }
        if let Some(token) = &self.token {
            query.push(format!("token={token}"));
        }
        if let Some(project) = &self.project {
            query.push(format!("project={project}"));
        }
        if !query.is_empty() {
            url.push('?');
            url.push_str(&query.join("&"));
        }

        let (stream, _) = tokio_tungstenite::connect_async(url)
            .await
            .expect("opening a socket");
        Socket { stream }
    }

    /// Open the sync socket (`/api/sync`) as this caller.
    pub async fn sync_socket(&self) -> Socket {
        let mut url = self.base.replace("http://", "ws://") + "/api/sync";
        if let Some(token) = &self.token {
            url.push_str(&format!("?token={token}"));
        }
        let (stream, _) = tokio_tungstenite::connect_async(url)
            .await
            .expect("opening the sync socket");
        Socket { stream }
    }

    pub async fn subscribe_raw(&self, path: &str) -> EventStream {
        let res = self
            .request(reqwest::Method::GET, path)
            .send()
            .await
            .unwrap();
        assert_eq!(res.status().as_u16(), 200, "subscribing to {path}");
        EventStream {
            bytes: res.bytes_stream().boxed(),
            buffer: String::new(),
        }
    }

    /// Open an SSE subscription to one collection.
    pub async fn subscribe(&self, collection: &str) -> EventStream {
        let res = self
            .request(
                reqwest::Method::GET,
                &format!("/api/realtime?subscribe={collection}"),
            )
            .send()
            .await
            .unwrap();
        assert_eq!(res.status().as_u16(), 200, "subscribing to {collection}");
        EventStream {
            bytes: res.bytes_stream().boxed(),
            buffer: String::new(),
        }
    }

    pub async fn delete(&self, path: &str) -> u16 {
        self.request(reqwest::Method::DELETE, path)
            .send()
            .await
            .unwrap()
            .status()
            .as_u16()
    }
}

/// A parsed server-sent event stream.
pub struct EventStream {
    bytes: futures::stream::BoxStream<'static, reqwest::Result<bytes::Bytes>>,
    buffer: String,
}

impl EventStream {
    /// Wait for the next event, failing the test if none arrives.
    pub async fn next_event(&mut self) -> (String, Value) {
        match self.try_next_event().await {
            Some(event) => event,
            None => panic!("expected an event, but the stream went quiet"),
        }
    }

    /// The next event, or None if none arrives within a short grace period.
    ///
    /// The wait has to be long enough that "nothing arrived" means the server
    /// chose not to send, rather than that the test simply looked too early.
    pub async fn try_next_event(&mut self) -> Option<(String, Value)> {
        let deadline = std::time::Duration::from_millis(1500);
        tokio::time::timeout(deadline, async {
            loop {
                if let Some(event) = self.take_buffered() {
                    return Some(event);
                }
                let chunk = self.bytes.next().await?;
                let chunk = chunk.ok()?;
                self.buffer.push_str(&String::from_utf8_lossy(&chunk));
            }
        })
        .await
        .unwrap_or(None)
    }

    fn take_buffered(&mut self) -> Option<(String, Value)> {
        let end = self.buffer.find(
            "

",
        )?;
        let frame: String = self.buffer.drain(..end + 2).collect();

        let mut name = "message".to_string();
        let mut data = String::new();
        for line in frame.lines() {
            if let Some(rest) = line.strip_prefix("event:") {
                name = rest.trim().to_string();
            } else if let Some(rest) = line.strip_prefix("data:") {
                data.push_str(rest.trim());
            }
        }
        if data.is_empty() {
            // A keep-alive comment: skip it and look again.
            return self.take_buffered();
        }
        Some((name, serde_json::from_str(&data).unwrap_or(Value::Null)))
    }
}

/// One open socket, as a test drives it.
pub struct Socket {
    stream: tokio_tungstenite::WebSocketStream<
        tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>,
    >,
}

impl Socket {
    /// Send a message as it is: a sync `sub`, say.
    pub async fn send_raw(&mut self, payload: Value) {
        self.send(payload).await;
    }

    async fn send(&mut self, payload: Value) {
        use futures::SinkExt;
        self.stream
            .send(tokio_tungstenite::tungstenite::Message::Text(
                payload.to_string().into(),
            ))
            .await
            .expect("sending on a socket");
    }

    pub async fn join(&mut self, topic: &str) {
        self.send(json!({ "type": "join", "topic": topic })).await;
    }

    pub async fn leave(&mut self, topic: &str) {
        self.send(json!({ "type": "leave", "topic": topic })).await;
    }

    pub async fn write(&mut self, collection: &str, data: Value) {
        self.send(json!({ "type": "send", "collection": collection, "data": data }))
            .await;
    }

    pub async fn emit(&mut self, topic: &str, event: &str, data: Value) {
        self.send(json!({ "type": "emit", "topic": topic, "event": event, "data": data }))
            .await;
    }

    /// The next message, whatever it is.
    ///
    /// Bounded, because a test that hangs waiting for a message that will
    /// never come tells you nothing except that it hung.
    pub async fn next(&mut self) -> Value {
        self.next_within(std::time::Duration::from_secs(5))
            .await
            .expect("a message within five seconds")
    }

    /// The next message of a given type, skipping the rest.
    ///
    /// A socket carries several kinds at once — a `ready`, a `presence`, the
    /// thing being waited for — and a test that asserts on whatever arrived
    /// first is a test that fails when something harmless is added.
    pub async fn next_of(&mut self, kind: &str) -> Value {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            let Some(message) = self.next_within(deadline - std::time::Instant::now()).await else {
                break;
            };
            if message["type"] == kind {
                return message;
            }
        }
        panic!("no {kind:?} message within five seconds");
    }

    /// Whether anything arrives shortly, for asserting that nothing does.
    pub async fn quiet_for(&mut self, how_long: std::time::Duration) -> bool {
        self.next_within(how_long).await.is_none()
    }

    async fn next_within(&mut self, how_long: std::time::Duration) -> Option<Value> {
        use futures::StreamExt;
        let next = tokio::time::timeout(how_long, self.stream.next())
            .await
            .ok()??;
        let message = next.ok()?;
        let text = message.into_text().ok()?;
        serde_json::from_str(&text).ok()
    }
}

/// A temporary folder of a test's own. Numbered, not timed: tests run in
/// parallel, and two started in the same tick of the clock were given one
/// folder — each writing its files over the other's.
pub fn scratch_dir(prefix: &str) -> std::path::PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "{prefix}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ))
}

/// A folder copied, as it is.
pub fn copy_dir(from: &std::path::Path, to: &std::path::Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()));
        } else {
            std::fs::copy(&path, to.join(entry.file_name())).unwrap();
        }
    }
}
