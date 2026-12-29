//! sluurp/sqlite for Bun: Sluurp's SQLite (rusqlite, sqlite-vector compiled in) and its embeddings (sluurp-embed),
//! with the shape of bun:sqlite's Database.
use napi::bindgen_prelude::*;
use napi_derive::napi;
use rusqlite::types::{Value as Sql, ValueRef};
use serde_json::Value;
use std::sync::{Mutex, OnceLock};

mod chunk_plan;

#[cfg(windows)]
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

unsafe extern "C" {
    fn sqlite3_vector_init(db: *mut rusqlite::ffi::sqlite3, err: *mut *mut std::os::raw::c_char, api: *const std::ffi::c_void) -> std::os::raw::c_int;
}

unsafe extern "C" {
    fn sluurp_ext_sqlite3_vector_init(db: *mut std::ffi::c_void, err: *mut *mut std::os::raw::c_char, api: *const std::ffi::c_void) -> std::os::raw::c_int;
}

/// sqlite-vector for another SQLite in this process, loaded from this addon by its entry point:
/// `db.loadExtension(addon, "sqlite3_vectorext_init")` gives Bun's SQLite the vector functions Sluurp's has.
#[unsafe(no_mangle)]
pub extern "C" fn sqlite3_vectorext_init(db: *mut std::ffi::c_void, err: *mut *mut std::os::raw::c_char, api: *const std::ffi::c_void) -> std::os::raw::c_int {
    unsafe { sluurp_ext_sqlite3_vector_init(db, err, api) }
}

unsafe extern "C" {
    fn sluurp_embed_ext_init(db: *mut std::ffi::c_void, err: *mut *mut std::os::raw::c_char, api: *const std::ffi::c_void) -> std::os::raw::c_int;
}

/// `embed(text)` (and `embed(text, 'query')`) for another SQLite in this process, loaded from this addon:
/// `db.loadExtension(addon, "sqlite3_embedext_init")`. The vectors are the model's that `useModel` loaded.
#[unsafe(no_mangle)]
pub extern "C" fn sqlite3_embedext_init(db: *mut std::ffi::c_void, err: *mut *mut std::os::raw::c_char, api: *const std::ffi::c_void) -> std::os::raw::c_int {
    unsafe { sluurp_embed_ext_init(db, err, api) }
}

/// The extension's call: the text's vector into `out` (its length returned), or -1 and why into `why`.
#[unsafe(no_mangle)]
pub extern "C" fn sluurp_embed_into(text: *const u8, len: i32, query: i32, out: *mut *mut f32, why: *mut *mut std::os::raw::c_char) -> i32 {
    let text = String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(text, len.max(0) as usize) });
    // Nomic's way, as Sluurp's own search asks: a query and a document are embedded differently.
    let text = if query != 0 { format!("search_query: {text}") } else { format!("search_document: {text}") };
    let said = |e: String| {
        unsafe { *why = std::ffi::CString::new(e).unwrap_or_default().into_raw() };
        -1
    };
    let guard = EMBEDDER.get_or_init(|| Mutex::new(None)).lock().unwrap();
    let Some(model) = guard.as_ref() else { return said("embed: no model; call useModel(path) first".into()) };
    match model.embed(&text) {
        Ok(vector) => {
            let n = vector.len() as i32;
            unsafe { *out = Box::into_raw(vector.into_boxed_slice()) as *mut f32 };
            n
        }
        Err(e) => said(format!("embed: {e}")),
    }
}

/// The extension's vector and reason, given back.
#[unsafe(no_mangle)]
pub extern "C" fn sluurp_embed_free(vector: *mut f32, why: *mut std::os::raw::c_char) {
    // The length is not kept: the boxed slice is rebuilt by the model's dimension.
    if !vector.is_null() {
        let dim = EMBEDDER.get().and_then(|m| m.lock().ok()?.as_ref().map(|e| e.dim())).unwrap_or(0);
        unsafe { drop(Box::from_raw(std::ptr::slice_from_raw_parts_mut(vector, dim))) };
    }
    if !why.is_null() {
        unsafe { drop(std::ffi::CString::from_raw(why)) };
    }
}

/// Updraft from JavaScript: the stylesheet for the classes these sources use.
#[napi]
pub fn css(sources: Vec<String>) -> String {
    updraft::generate_from(sources.iter().map(String::as_str)).css
}

/// An app's `/_/tw.css` as the server makes it from the app's folder, for `sluurp build` to write into its dist/: built
/// where its stylesheets' packages are installed, served where they need not be.
#[napi]
pub fn app_stylesheet(dir: String) -> String {
    sluurp::tailwind::serve::Cache::default().sheet_for_dir(std::path::Path::new(&dir)).css.clone()
}

/// The React admin's folder in Sluurp's source tree, in a debug build that has one: served from it, hot-updated.
#[napi]
pub fn admin_dir() -> Option<String> {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../admin");
    (cfg!(debug_assertions) && dir.join("index.html").is_file()).then(|| dunce::canonicalize(&dir).unwrap_or(dir).to_string_lossy().into_owned())
}

/// Updraft as Tailwind's CLI: the stylesheet at `input`, with its classes found from `base` as Tailwind's CLI finds
/// them (its scanner, its rules): what `tailwindcss -i input` run in `base` writes.
#[napi]
pub fn tailwind(input: String, base: String) -> Result<String> {
    updraft::scan::build(std::path::Path::new(&input), std::path::Path::new(&base)).map(|(css, _)| css).map_err(Error::from_reason)
}

static EMBEDDER: OnceLock<Mutex<Option<sluurp_embed::Embedder>>> = OnceLock::new();

/// The embeddings model, a GGUF file (nomic-embed-text, among others), loaded once.
#[napi]
pub fn use_model(path: String) -> Result<u32> {
    let e = sluurp_embed::Embedder::open(std::path::Path::new(&path)).map_err(|e| Error::from_reason(e.to_string()))?;
    let dim = e.dim() as u32;
    *EMBEDDER.get_or_init(|| Mutex::new(None)).lock().unwrap() = Some(e);
    Ok(dim)
}

/// A text's embedding, by the model in use.
#[napi]
pub fn embed(text: String) -> Result<Float32Array> {
    let guard = EMBEDDER.get_or_init(|| Mutex::new(None)).lock().unwrap();
    let e = guard.as_ref().ok_or_else(|| Error::from_reason("no model: call useModel(path) first"))?;
    Ok(Float32Array::new(e.embed(&text).map_err(|e| Error::from_reason(e.to_string()))?))
}

#[napi]
pub struct Database {
    conn: Mutex<rusqlite::Connection>,
}

fn to_sql(v: &Value) -> Sql {
    match v {
        Value::Null => Sql::Null,
        Value::Bool(b) => Sql::Integer(*b as i64),
        Value::Number(n) => n.as_i64().map(Sql::Integer).unwrap_or_else(|| Sql::Real(n.as_f64().unwrap_or(0.0))),
        Value::String(s) => Sql::Text(s.clone()),
        other => Sql::Text(other.to_string()),
    }
}

fn from_sql(v: ValueRef) -> Value {
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => i.into(),
        ValueRef::Real(f) => f.into(),
        ValueRef::Text(t) => String::from_utf8_lossy(t).into_owned().into(),
        ValueRef::Blob(b) => b.len().into(),
    }
}

#[napi]
impl Database {
    /// A database file, or ":memory:"; sqlite-vector registered on it.
    #[napi(constructor)]
    pub fn new(path: String) -> Result<Self> {
        let conn = rusqlite::Connection::open(&path).map_err(|e| Error::from_reason(e.to_string()))?;
        let rc = unsafe { sqlite3_vector_init(conn.handle(), std::ptr::null_mut(), std::ptr::null()) };
        if rc != 0 {
            return Err(Error::from_reason(format!("sqlite-vector: {rc}")));
        }
        Ok(Database { conn: Mutex::new(conn) })
    }

    /// Every row, as objects: `db.all("select … where a = ?", [1])`.
    #[napi]
    pub fn all(&self, sql: String, params: Option<Vec<Value>>) -> Result<Vec<Value>> {
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn.prepare_cached(&sql).map_err(|e| Error::from_reason(e.to_string()))?;
        let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
        let params: Vec<Sql> = params.unwrap_or_default().iter().map(to_sql).collect();
        let mut rows = stmt.query(rusqlite::params_from_iter(params)).map_err(|e| Error::from_reason(e.to_string()))?;
        let mut out = Vec::new();
        while let Some(row) = rows.next().map_err(|e| Error::from_reason(e.to_string()))? {
            let mut obj = serde_json::Map::new();
            for (i, n) in names.iter().enumerate() {
                obj.insert(n.clone(), from_sql(row.get_ref(i).unwrap()));
            }
            out.push(Value::Object(obj));
        }
        Ok(out)
    }

    /// A statement that changes things: how many rows it changed.
    #[napi]
    pub fn run(&self, sql: String, params: Option<Vec<Value>>) -> Result<u32> {
        let conn = self.conn.lock().unwrap();
        let params: Vec<Sql> = params.unwrap_or_default().iter().map(to_sql).collect();
        conn.execute(&sql, rusqlite::params_from_iter(params)).map(|n| n as u32).map_err(|e| Error::from_reason(e.to_string()))
    }

    /// Several statements, no parameters (a schema).
    #[napi]
    pub fn exec(&self, sql: String) -> Result<()> {
        self.conn.lock().unwrap().execute_batch(&sql).map_err(|e| Error::from_reason(e.to_string()))
    }

    /// A text's embedding written into a row's BLOB column, by the model in use: `db.embedInto("notes", "embedding", id, text)`.
    #[napi]
    pub fn embed_into(&self, table: String, column: String, rowid: i64, text: String) -> Result<()> {
        let v = embed(text)?;
        let bytes: Vec<u8> = v.iter().flat_map(|f| f.to_le_bytes()).collect();
        self.conn
            .lock()
            .unwrap()
            .execute(&format!("UPDATE \"{table}\" SET \"{column}\" = ? WHERE rowid = ?"), rusqlite::params![bytes, rowid])
            .map(|_| ())
            .map_err(|e| Error::from_reason(e.to_string()))
    }

    /// The rows nearest a text in meaning: rowid and distance, nearest first.
    #[napi]
    pub fn near(&self, table: String, column: String, text: String, k: u32) -> Result<Vec<Value>> {
        let v = embed(text)?;
        let bytes: Vec<u8> = v.iter().flat_map(|f| f.to_le_bytes()).collect();
        let conn = self.conn.lock().unwrap();
        let mut stmt = conn
            .prepare(&format!("SELECT s.rowid AS id, s.distance AS distance FROM vector_full_scan('{table}', '{column}', ?) AS s ORDER BY s.distance LIMIT {k}"))
            .map_err(|e| Error::from_reason(e.to_string()))?;
        let rows = stmt
            .query_map([bytes], |r| Ok(serde_json::json!({ "id": r.get::<_, i64>(0)?, "distance": r.get::<_, f64>(1)? })))
            .map_err(|e| Error::from_reason(e.to_string()))?;
        rows.collect::<std::result::Result<Vec<_>, _>>().map_err(|e| Error::from_reason(e.to_string()))
    }
}

/// Sluurp itself, on a thread of its own in this process: its command line (`serve`, `cluster init`, …) says
/// what it does, as `sluurp.exe` would. Resolves to its exit code when the command is done (a server stopped,
/// `compile` written), for the host to end the process with on its own thread: ended from this one while Bun's
/// workers were starting, Windows stopped the process outright.
#[napi]
pub async fn start_sluurp(args: Vec<String>) -> i32 {
    let (done, code) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("sluurp".into())
        .stack_size(8 << 20)
        .spawn(move || {
            let code = match sluurp::cli::run(std::iter::once("sluurp".to_string()).chain(args)) {
                Ok(()) => 0,
                Err(e) => {
                    eprintln!("sluurp: {e:#}");
                    1
                }
            };
            let _ = done.send(code);
        })
        .expect("starting sluurp");
    code.await.unwrap_or(1)
}

/// Bun runs Sluurp's server code from now on (functions, hooks, jobs, views): `run(job)` is called with each run as
/// JSON and resolves to its outcome as JSON, or rejects with why it failed (`403 …` keeps a status).
#[napi]
pub fn use_script_runner(run: napi::threadsafe_function::ThreadsafeFunction<String, Promise<String>, String, Status, false>) {
    let run = std::sync::Arc::new(run);
    sluurp::functions::bun::use_runner(Box::new(move |job, said| {
        let run = run.clone();
        napi::bindgen_prelude::spawn(async move {
            let outcome = match run.call_async(job).await {
                Ok(promise) => promise.await.map_err(|e| e.reason.clone()),
                Err(e) => Err(e.reason.clone()),
            };
            let _ = said.send(outcome);
        });
    }));
}

/// A running script's call into Sluurp, by its run's token: the reply as JSON. Blocks the calling thread (a
/// worker's) while Sluurp answers, as a QuickJS script's call did.
#[napi]
pub fn host_call(token: i64, request: String) -> String {
    sluurp::functions::bun::host_call(token as u64, request)
}

/// What server code runs behind: the web platform's globals Bun lacks and `Sluurp.*` (each only where Bun has none),
/// then `ctx` built over the host call and the handler chosen for the method.
#[napi]
pub fn script_prelude() -> String {
    format!("{}\n{}\n{}", sluurp::webapi::PRELUDE, sluurp::functions::PRELUDE, sluurp::hooks::PRELUDE)
}

/// Code coloured as Sluurp's Markdown colours it: runs of [class, text], the class "" for plain text.
#[napi]
pub fn highlight(code: String, lang: String) -> Vec<Vec<String>> {
    sluurp::highlight::tokens(&code, &lang).into_iter().map(|(kind, text)| vec![kind.class().unwrap_or("").to_string(), text]).collect()
}

/// An app's plugins as the core keeps them (see `vfs`): from memory, or the disk for a linked plugin and anything
/// outside an app's `plugins/`. A file's bytes, or null when there is none.
#[napi]
pub fn vfs_read(path: String) -> Option<Buffer> {
    sluurp::vfs::read(std::path::Path::new(&path)).ok().map(Buffer::from)
}

/// An app's file as the browser gets it: each `"use server"` function's body a call to the server (see `rpc`).
/// `path` is the file's from the app's folder (`components/cart.tsx`), which the call names.
#[napi]
pub fn rpc_for_browser(source: String, path: String) -> String {
    sluurp::rpc::for_browser(&source, &path)
}

/// An app's file with each `schemaOf<T>()`, `mock<T>()` and `ctx.ai<T>(…)` given its type argument's schema, the
/// rest as written (see `ts_schema::given`): for Bun to compile next. `null` when the file has no such call.
#[napi]
pub fn schema_given(source: String, path: String) -> Option<String> {
    sluurp::ts_schema::given(&source, &path)
}

/// An app's .tsx or .jsx with each JSX element marked with where it is written (`data-src="<name>@<offset>"`, see
/// `design_marks::marked`), for Hawkeye while developing. `name` is the file as the app has it; `null` when unmarked.
#[napi]
pub fn design_marks(source: String, name: String) -> Option<String> {
    sluurp::design_marks::marked(&name, &source)
}

/// A Solid-style file's JSX with what can change marked for Twist (Twist's own compile pass); throws if it does not
/// parse.
#[napi]
pub fn twist_compile(source: String, path: String) -> napi::Result<String> {
    twist_compiler::compile(&source, &path).map_err(napi::Error::from_reason)
}

/// One of Twist's own files with its private property names made short, for a production browser bundle (Twist's
/// mangle pass); throws if it does not parse.
#[napi]
pub fn twist_mangle(source: String, path: String) -> napi::Result<String> {
    twist_compiler::mangle(&source, &path).map_err(napi::Error::from_reason)
}

/// Resolves once the served apps' plugins have been read, at start.
#[napi]
pub async fn vfs_ready() {
    sluurp::vfs::wait_loaded().await
}

#[napi]
pub fn vfs_is_file(path: String) -> bool {
    sluurp::vfs::is_file(std::path::Path::new(&path))
}

#[napi]
pub fn vfs_is_dir(path: String) -> bool {
    sluurp::vfs::is_dir(std::path::Path::new(&path))
}

/// What a folder holds: each name, and whether it is a folder.
#[napi(object)]
pub struct VfsEntry {
    pub name: String,
    pub dir: bool,
}

#[napi]
pub fn vfs_read_dir(path: String) -> Vec<VfsEntry> {
    sluurp::vfs::read_dir(std::path::Path::new(&path))
        .into_iter()
        .map(|e| VfsEntry { name: e.file_name().to_string_lossy().to_string(), dir: e.is_dir() })
        .collect()
}

/// A Markdown page as Sluurp serves it: its front matter, and its HTML (`<!-- include x -->` read beside it).
#[napi(object)]
pub struct Page {
    pub front: Value,
    pub html: String,
}

/// `name` (the page as the app has it, `routes/about.md`): its blocks marked with where they are written while
/// developing, for Hawkeye (see `design_marks`).
#[napi]
pub fn markdown(source: String, dir: Option<String>, app: Option<String>, name: Option<String>) -> Page {
    let (front, body) = sluurp::markdown_pages::split(&source);
    let base = source.len() - body.len();
    // `{{ sluurp.changelog }}`, `{{ app.version }}` beside the page's own values, as the core's own pages have them.
    let mut values = front.clone();
    if let Some(map) = values.as_object_mut() {
        let own = sluurp::changelog::sluurp();
        map.entry("sluurp").or_insert(serde_json::json!({ "version": own["version"], "changelog": own["markdown"] }));
        let mine = app.and_then(|a| std::fs::read_to_string(std::path::Path::new(&a).join("CHANGELOG.md")).ok()).map(|t| sluurp::changelog::parse(&t)).unwrap_or_default();
        map.entry("app").or_insert(serde_json::json!({ "version": mine["version"], "changelog": mine["markdown"] }));
    }
    let body = sluurp::markdown_pages::fill(body, &values);
    let include = |name: &str| dir.as_ref().and_then(|d| std::fs::read_to_string(std::path::Path::new(d).join(name)).ok());
    let html = match name.as_deref().filter(|n| sluurp::design_marks::wanted_markdown(n)) {
        Some(name) => sluurp::markdown_pages::to_html_marked(&body, &include, name.trim_start_matches('/'), base),
        None => sluurp::markdown_pages::to_html_with(&body, &include),
    };
    Page { html, front }
}

/// A `--public` value as a folder: a repository's URL cloned (or pulled) into `into` first, as `sluurp serve` does;
/// a folder as it is.
#[napi]
pub fn git_source(value: String, into: String) -> Result<String> {
    sluurp::git_source::resolve(&value, std::path::Path::new(&into)).map(|p| p.to_string_lossy().into_owned()).map_err(|e| Error::from_reason(format!("{e:#}")))
}

/// What goes wrong in server code while developing, each as JSON, for the host to tell the pages open on it.
#[napi]
pub fn on_problem(said: napi::threadsafe_function::ThreadsafeFunction<String, (), String, Status, false>) {
    let mut rx = sluurp::dev::problems();
    napi::bindgen_prelude::spawn(async move {
        loop {
            match rx.recv().await {
                Ok(text) => {
                    said.call(text, napi::threadsafe_function::ThreadsafeFunctionCallMode::NonBlocking);
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }
    });
}

/// Files of an app changed (the host watches them): what the core keeps of them made again when next asked.
#[napi]
pub fn files_changed(paths: Vec<String>) {
    sluurp::dev::files_changed(&paths);
}

/// Sluurp's answer to a request, for Bun to send.
#[napi(object)]
pub struct Answer {
    pub status: u32,
    /// Name and value, each header as many times as it is given (`set-cookie`).
    pub headers: Vec<Vec<String>>,
    pub body: Buffer,
}

/// What Bun's front answers a request before anything else (a scanner shut out: 403; a path only scanners ask for:
/// 404), or nothing (see sluurp's `guard`).
#[napi]
pub fn guard(path: String, headers: Vec<Vec<String>>, peer: String) -> Option<u16> {
    let mut map = axum::http::HeaderMap::new();
    for pair in &headers {
        if let [name, value] = pair.as_slice()
            && let (Ok(n), Ok(v)) = (axum::http::HeaderName::from_bytes(name.as_bytes()), axum::http::HeaderValue::from_str(value))
        {
            map.append(n, v);
        }
    }
    let peer = peer.parse::<std::net::SocketAddr>().map(|a| a.ip()).ok().or_else(|| peer.parse().ok());
    sluurp::guard::gate(peer, &map, &path)
}

/// A request Bun's server took, answered by Sluurp's router in this process. `null` while Sluurp is starting.
#[napi]
pub async fn handle(method: String, path: String, headers: Vec<Vec<String>>, body: Vec<u8>, peer: String) -> Result<Option<Answer>> {
    let mut request = axum::http::Request::builder().method(method.as_str()).uri(path.as_str());
    for h in &headers {
        if let [name, value] = h.as_slice() {
            request = request.header(name.as_str(), value.as_str());
        }
    }
    let request = request.body(axum::body::Body::from(body)).map_err(|e| Error::from_reason(e.to_string()))?;
    let peer = peer.parse().unwrap_or_else(|_| std::net::SocketAddr::from(([127, 0, 0, 1], 0)));
    let Some(response) = sluurp::edge::handle(request, peer).await else { return Ok(None) };
    let status = response.status().as_u16() as u32;
    let headers = response
        .headers()
        .iter()
        .map(|(n, v)| vec![n.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()])
        .collect();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX).await.map_err(|e| Error::from_reason(e.to_string()))?;
    Ok(Some(Answer { status, headers, body: bytes.to_vec().into() }))
}
