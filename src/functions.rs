//! Endpoints written in JavaScript, shipped inside the app bundle.
//!
//! A file at `functions/<name>.js` becomes `/api/fn/<name>`. Because it lives
//! in the bundle it is content-addressed, versioned and committed with the
//! rest of the app, so a function rolls back exactly when its frontend does —
//! which is the whole reason to put it there rather than in a database row.
//!
//! ```js
//! export const rule = "@request.auth.id != null";
//!
//! export default async function (ctx) {
//!   const page = await ctx.collection("absences")
//!     .list({ filter: `user = "${ctx.auth.id}"` });
//!   return { absences: page.totalItems };
//! }
//! ```
//!
//! Two properties matter more than the feature itself:
//!
//! 1. **Access is declared in the language you already write rules in.** The
//!    `rule` export is evaluated before the function runs, with the same
//!    `@request.auth.*` terms and the same meaning. An absent rule is
//!    superuser-only, matching a collection with no rules.
//! 2. **A function has no privileges of its own.** Every collection call it
//!    makes runs as the caller, so collection rules still apply and a function
//!    cannot be used to read past them. It also runs in the app's pinned
//!    project, so it cannot reach another app's data.
//!
//! It runs on Bun, in a worker of Sluurp's host (see `bun` below), and reaches Sluurp only through the one host
//! call: every collection call is the core's, under its rules. Bun's `fetch` asks the core first, so it stays
//! off private addresses and inside the script's own reach; see `webapi`. Server code is trusted, as an app's own
//! code is: it has what Bun has (`process`, `node:fs`), so only plugins one trusts are installed.

use crate::auth::Auth;
use crate::error::{Error, Result};
use crate::storage::{ListQuery, Record, Storage};
use serde::Deserialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Duration;

/// Longest a function may run before it is interrupted.
pub const DEADLINE: Duration = Duration::from_secs(5);

/// Memory ceiling for one invocation.
pub const MEMORY_LIMIT: usize = 64 * 1024 * 1024;

/// Where functions live inside a bundle.
pub const DIRECTORY: &str = "functions";

/// The request, as the function sees it.
#[derive(Debug, Clone)]
pub struct Invocation {
    pub name: String,
    pub method: String,
    pub query: Value,
    pub body: Value,
    pub auth: Auth,
    pub project: String,
    /// How `ctx.mail` sends, where it may: a function's or a job's, never a
    /// hook's or a view's. `None` answers every `ctx.mail` with "not sent".
    pub mail: Option<Mailing>,
    /// The app the call is for: its folder, whose `.env` files `ctx.env` reads (the app at `/` when none).
    pub app_root: Option<std::path::PathBuf>,
    /// The caller's address, for an HTTP call: `ctx.request.ip`.
    pub ip: Option<String>,
    /// What the address said past the function's name (`/api/fn/forms/form/feedback`): `ctx.params.path`.
    pub path: Option<String>,
    /// A route's segments (`routes/posts/[slug].ts`): `ctx.params.slug`.
    pub params: Option<Value>,
    /// The HTTP request's context, for what needs the caller's whole context (a record written as them).
    pub http: Option<crate::api::Ctx>,
    /// The HTTP request's headers, by lower-case name (not its credentials): `ctx.request.headers`.
    pub headers: Option<Value>,
}

/// What `ctx.mail` needs: the process's mailer (a recording one in tests)
/// and the host the app is served at, for links in what it sends.
#[derive(Clone)]
pub struct Mailing {
    pub mailer: Arc<dyn crate::mail::Mailer>,
    pub host: Option<String>,
}

impl std::fmt::Debug for Mailing {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Mailing").field("host", &self.host).finish()
    }
}

impl Mailing {
    pub fn of(sys: &crate::sys::Sys, host: Option<String>) -> Option<Mailing> {
        Some(Mailing {
            mailer: sys.mailer.clone(),
            host,
        })
    }
}

/// `ctx.mail({ to, subject, text })` and `ctx.link(path)`: sent through the
/// project's own mail settings, as Sluurp's own notifications are.
///
/// `mail` answers whether it went — `false` where mail is not set up, which
/// is a perfectly good way to run and not an error. `link` makes a path in
/// the app a link to put in a letter, by the settings' base URL or the host.
fn mail_call(
    db: &Arc<dyn Storage>,
    handle: &tokio::runtime::Handle,
    mail: &Option<Mailing>,
    raw: &str,
) -> Option<Value> {
    let call: Value = serde_json::from_str(raw).ok()?;
    let op = call["op"].as_str()?;
    if op != "mail" && op != "link" {
        return None;
    }
    let settings = match handle.block_on(db.mail_settings()) {
        Ok(s) => s,
        Err(e) => return Some(json!({ "ok": false, "error": e.to_string() })),
    };
    let host = mail.as_ref().and_then(|m| m.host.clone());
    if op == "link" {
        let path = call["path"].as_str().unwrap_or("");
        let path = format!("/{}", path.trim_start_matches('/'));
        return Some(
            json!({ "ok": true, "value": crate::mail::link_for(&settings, host.as_deref(), &path) }),
        );
    }
    let Some(mail) = mail else {
        return Some(json!({ "ok": true, "value": false }));
    };
    if !settings.usable() {
        return Some(json!({ "ok": true, "value": false }));
    }
    let to = call["to"].as_str().unwrap_or("").trim();
    if !to.contains('@') {
        return Some(
            json!({ "ok": false, "error": format!("ctx.mail: {to:?} is not an address") }),
        );
    }
    let letter = crate::mail::Letter {
        to: to.to_string(),
        subject: call["subject"].as_str().unwrap_or("").to_string(),
        body: call["text"].as_str().unwrap_or("").to_string(),
        html: call["html"].as_str().filter(|h| !h.trim().is_empty()).map(String::from),
    };
    match handle.block_on(mail.mailer.send(&settings, &letter)) {
        Ok(()) => Some(json!({ "ok": true, "value": true })),
        Err(e) => {
            tracing::warn!(to = %letter.to, error = %e, "ctx.mail not sent");
            Some(json!({ "ok": true, "value": false }))
        }
    }
}

/// What a function returned.
#[derive(Debug)]
pub struct Outcome {
    pub status: u16,
    pub body: Value,
    /// Headers the function answered with (`{ status, body, headers }`): `etag`, `cache-control`, `content-type`.
    pub headers: Vec<(String, String)>,
}

/// A bundle path for a function name, rejecting anything that is not a plain
/// name — the name arrives in a URL, and `..` in it would otherwise reach
/// other files in the bundle.
pub fn bundle_path(name: &str) -> Result<String> {
    let valid = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !valid {
        return Err(Error::NotFound(format!("function {name:?}")));
    }
    Ok(format!("{DIRECTORY}/{name}.js"))
}

/// A plugin's function: `/api/fn/<plugin>/<name>` is `plugins/<plugin>/functions/<name>.js`.
pub fn plugin_path(plugin: &str, name: &str) -> Result<String> {
    let own = bundle_path(name)?;
    bundle_path(plugin).map_err(|_| Error::NotFound(format!("function {plugin}/{name}")))?;
    Ok(format!("plugins/{plugin}/{own}"))
}

/// Exports read off a function module before it is called.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Declarations {
    /// Access rule, in the collection rule language.
    rule: Option<String>,
    /// Restrict to one HTTP method. Absent means any.
    method: Option<String>,
    /// `"system"` to read and write as the system rather than the caller.
    ///
    /// For what anybody may know but nobody may read row by row: a count
    /// of pupils, a school's attendance today. The caller's `rule` is still
    /// asked first, and `ctx.auth` is still the caller; only the collection
    /// calls stop being subject to the caller's rules. That makes the
    /// function the policy, the way a hook is, and it has to be written like
    /// one — return totals, never the rows it read to make them.
    run_as: Option<String>,
}

/// Run one function.
///
/// As a task on the script runtime (`webapi::SCRIPTS`), with an event loop
/// of its own: while it waits on a fetch or a timer it holds no thread. When
/// the caller stops waiting — the client went away — the task is cancelled.
pub async fn invoke(
    db: Arc<dyn Storage>,
    source: String,
    invocation: Invocation,
) -> Result<Outcome> {
    let handle = tokio::runtime::Handle::current();
    let name = invocation.name.clone();
    let depth = invocation
        .body
        .pointer("/event/depth")
        .and_then(|d| d.as_u64())
        .map(|d| d.min(255) as u8);
    // Kept only while developing, for saying where it failed.
    let kept = crate::dev::HOT_SERVED
        .load(std::sync::atomic::Ordering::Relaxed)
        .then(|| source.clone());
    struct Cancel(tokio::task::AbortHandle);
    impl Drop for Cancel {
        fn drop(&mut self) {
            self.0.abort();
        }
    }
    if !bun::active() {
        return Err(bun::absent());
    }
    let task = crate::webapi::SCRIPTS.spawn(async move { bun::run(db, handle, source, invocation, depth, "function").await });
    let _cancel = Cancel(task.abort_handle());
    let result = task
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!("function task failed: {e}")))?;
    if let (Err(e), Some(source)) = (&result, kept)
        && !matches!(
            e,
            Error::Forbidden(_) | Error::Unauthorized(_) | Error::NotFound(_)
        )
    {
        let origin = if name.starts_with("agents/") {
            "agent"
        } else if name.starts_with("jobs/") {
            "job"
        } else {
            "function"
        };
        tell(origin, &name, &source, &e.to_string());
    }
    result
}

/// Tell the dev server's open pages that server code failed (see
/// `dev::problem`), at the line of its source when the error says one and
/// the source carries its map.
pub(crate) fn tell(origin: &str, name: &str, source: &str, said: &str) {
    let (file, line, column) = place(source, said).unwrap_or((None, 0, 0));
    crate::dev::problem(crate::dev::Problem {
        origin: origin.to_string(),
        message: if said.contains(name) {
            said.to_string()
        } else {
            format!("{name}: {said}")
        },
        file,
        path: None,
        line,
        column,
        fatal: false,
    });
}

/// Where in its source a script failed: `function:12:5` in what the engine
/// ran, less the preludes before the source, through the source's inline
/// map when it has one — to the file as written, counted from 1.
pub(crate) fn place(source: &str, said: &str) -> Option<(Option<String>, u32, u32)> {
    static AT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?:function|view|hook):(\d+):(\d+)").expect("a fixed pattern")
    });
    let caps = AT.captures(said)?;
    let line: u32 = caps[1].parse().ok()?;
    let column: u32 = caps[2].parse().ok()?;
    use base64::Engine;
    const MARK: &str = "//# sourceMappingURL=data:application/json;base64,";
    let map = source.rfind(MARK).and_then(|at| {
        let json = base64::engine::general_purpose::STANDARD
            .decode(source[at + MARK.len()..].trim())
            .ok()?;
        let parsed: oxc_sourcemap::JSONSourceMap = serde_json::from_slice(&json).ok()?;
        oxc_sourcemap::SourceMap::from_json(parsed).ok()
    });
    let Some(map) = map else {
        return Some((None, line, column));
    };
    let table = map.generate_lookup_table();
    let token = map.lookup_token(&table, line.saturating_sub(1), column.saturating_sub(1))?;
    let file = token
        .get_source_id()
        .and_then(|id| map.get_source(id))
        .map(|s| {
            let mut s = s.replace('\\', "/");
            while let Some(rest) = s.strip_prefix("../").or_else(|| s.strip_prefix("./")) {
                s = rest.to_string();
            }
            s
        });
    Some((file, token.get_src_line() + 1, token.get_src_col() + 1))
}

/// Undo a transaction a script left open.
///
/// A script can `begin` and then throw outside its own handler, or run into
/// the deadline mid-transaction. Either way the connection is still held and
/// the work is still uncommitted; rolling back is both the safe reading and
/// the only way to get the connection back into the pool.
pub(crate) fn release_dangling(db: &Arc<dyn Storage>, handle: &tokio::runtime::Handle) {
    if !db.in_transaction() {
        return;
    }
    tracing::warn!("a script ended inside a transaction; rolling it back");
    let _ = handle.block_on(db.rollback());
}

/// Server code on Bun: the host that loads this core as an addon runs every function, hook, job and view in its
/// own JavaScript engine, and says so here (`use_runner`). Each run is handed over as a job (JSON: which script,
/// its file, its compiled source, the request) with a token; whatever the script asks of Sluurp comes back through
/// `host_call` with that token, to the same bridge QuickJS had, so the rules, the database and every `ctx` call are
/// this core's as before. Without a runner (tests, a core run on its own) QuickJS still runs them.
pub mod bun {
    use super::*;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{LazyLock, Mutex, OnceLock};

    /// What the host gives: a job, and where to say how it went (its outcome as JSON, or why it failed).
    pub type Runner = Box<dyn Fn(String, tokio::sync::oneshot::Sender<std::result::Result<String, String>>) + Send + Sync>;
    /// What a run's calls into Sluurp are answered by.
    pub type Bridge = Arc<dyn Fn(String) -> String + Send + Sync>;

    static RUNNER: OnceLock<Runner> = OnceLock::new();
    static BRIDGES: LazyLock<Mutex<HashMap<u64, Bridge>>> = LazyLock::new(Default::default);
    static NEXT: AtomicU64 = AtomicU64::new(1);

    /// The host runs server code from now on.
    pub fn use_runner(runner: Runner) {
        let _ = RUNNER.set(runner);
    }

    /// Server code run by `bun` in a process of its own for each run (host/runtime/stdio-worker.ts), for a core
    /// started without the host: its tests. Slower than the host's workers, and the same code.
    pub fn use_process(bun: std::path::PathBuf, worker: std::path::PathBuf) {
        use std::io::{BufRead, Write};
        let prelude = serde_json::to_string(&format!("{}\n{}\n{}", crate::webapi::PRELUDE, PRELUDE, crate::hooks::PRELUDE)).expect("a string");
        use_runner(Box::new(move |job, said| {
            let (bun, worker, prelude) = (bun.clone(), worker.clone(), prelude.clone());
            std::thread::spawn(move || {
                let run = || -> std::result::Result<String, String> {
                    let token = serde_json::from_str::<Value>(&job).ok().and_then(|j| j["token"].as_u64()).unwrap_or(0);
                    let mut child = std::process::Command::new(&bun)
                        .arg(&worker)
                        .stdin(std::process::Stdio::piped())
                        .stdout(std::process::Stdio::piped())
                        .spawn()
                        .map_err(|e| format!("bun could not start: {e}"))?;
                    let mut stdin = child.stdin.take().expect("stdin");
                    let stdout = std::io::BufReader::new(child.stdout.take().expect("stdout"));
                    writeln!(stdin, "{prelude}\n{job}").map_err(|e| e.to_string())?;
                    // Its lines read beside it, so a run past the host's wall (scripts.ts) is ended as there.
                    let (lines, said_lines) = std::sync::mpsc::channel();
                    std::thread::spawn(move || {
                        for line in stdout.lines() {
                            if lines.send(line).is_err() {
                                break;
                            }
                        }
                    });
                    let now = std::time::Instant::now;
                    let wall = now() + std::time::Duration::from_secs(60);
                    // Computing past its deadline, as its beats stopping say (scripts.ts): waiting does not count.
                    let deadline = serde_json::from_str::<Value>(&job).ok().and_then(|j| j["deadlineMs"].as_u64()).map(std::time::Duration::from_millis).unwrap_or(std::time::Duration::from_secs(60));
                    let mut beaten = now();
                    loop {
                        let until = wall.min(beaten + deadline);
                        let line = match said_lines.recv_timeout(until.saturating_duration_since(now())) {
                            Ok(line) => line.map_err(|e| e.to_string())?,
                            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                                let _ = child.kill();
                                return Err(if until == wall {
                                    "ran for more than 60s, and was stopped".to_string()
                                } else {
                                    format!("computed for more than {}s, and was stopped", deadline.as_secs())
                                });
                            }
                            Err(_) => break,
                        };
                        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
                        if message.get("beat").is_some() {
                            beaten = now();
                        } else if let Some(request) = message["call"].as_str() {
                            let reply = serde_json::to_string(&host_call(token, request.to_string())).expect("a string");
                            writeln!(stdin, "{reply}").map_err(|e| e.to_string())?;
                        } else if let Some(done) = message.get("done") {
                            let _ = child.wait();
                            return if done["ok"].as_bool() == Some(true) {
                                Ok(done["outcome"].as_str().unwrap_or("null").to_string())
                            } else {
                                Err(done["error"].as_str().unwrap_or("the script failed").to_string())
                            };
                        }
                    }
                    let _ = child.wait();
                    Err("the script's process ended without an answer".to_string())
                };
                let _ = said.send(run());
            });
        }));
    }

    /// For tests: server code run by the `bun` on the PATH, unless something runs it already.
    pub fn use_process_for_tests() {
        if RUNNER.get().is_some() {
            return;
        }
        let worker = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("host/runtime/stdio-worker.ts");
        use_process("bun".into(), worker);
    }

    /// Whether the host runs server code.
    pub fn active() -> bool {
        // The core's own tests run server code on the `bun` on the PATH.
        #[cfg(test)]
        if RUNNER.get().is_none() {
            use_process_for_tests();
        }
        RUNNER.get().is_some()
    }

    /// Why server code cannot run: it runs on Bun, and this core was started without Sluurp's Bun host.
    pub fn absent() -> Error {
        Error::Other(anyhow::anyhow!("server code runs on Bun: start Sluurp as sluurp.exe, not its core alone"))
    }

    /// A script's call into Sluurp, by its run's token: the reply as JSON.
    pub fn host_call(token: u64, request: String) -> String {
        let bridge = BRIDGES.lock().expect("bridges").get(&token).cloned();
        match bridge {
            Some(bridge) => bridge(request),
            None => r#"{"ok":false,"error":"this run is over"}"#.to_string(),
        }
    }

    /// A bridge kept while its run lasts.
    struct Held(u64);
    impl Drop for Held {
        fn drop(&mut self) {
            BRIDGES.lock().expect("bridges").remove(&self.0);
        }
    }

    /// Hand one job to the host, its calls answered by `bridge` while it runs: what it said (JSON), or why it
    /// failed. A transaction it left open is rolled back.
    pub(crate) async fn job(db: &Arc<dyn Storage>, handle: &tokio::runtime::Handle, mut job: Value, bridge: Bridge) -> std::result::Result<String, String> {
        let runner = RUNNER.get().expect("a runner");
        let token = NEXT.fetch_add(1, Ordering::Relaxed);
        BRIDGES.lock().expect("bridges").insert(token, bridge);
        let _held = Held(token);
        job["token"] = json!(token);
        crate::server_link::attach(&mut job);
        let (tx, rx) = tokio::sync::oneshot::channel();
        runner(job.to_string(), tx);
        let said = rx.await.unwrap_or_else(|_| Err("the script runner went away".to_string()));
        let (db, handle) = (db.clone(), handle.clone());
        crate::webapi::blocking(move || release_dangling(&db, &handle));
        said
    }

    /// The same, for a caller that cannot wait as a task does (a build plugin asked mid-request): this thread
    /// waits for the answer. Never called from the host's own JavaScript thread, which would wait on itself.
    pub(crate) fn job_blocking(mut job: Value, bridge: Bridge) -> std::result::Result<String, String> {
        let runner = RUNNER.get().expect("a runner");
        let token = NEXT.fetch_add(1, Ordering::Relaxed);
        BRIDGES.lock().expect("bridges").insert(token, bridge);
        let _held = Held(token);
        job["token"] = json!(token);
        crate::server_link::attach(&mut job);
        let (tx, rx) = tokio::sync::oneshot::channel();
        runner(job.to_string(), tx);
        futures::executor::block_on(rx).unwrap_or_else(|_| Err("the script runner went away".to_string()))
    }

    /// A file of code compiled by Bun (see `transpile` in host/runtime/script-worker.ts): types erased and JSX made
    /// React's, by `path`'s extension; with `minify`, one module made small, its names shortened and its imports
    /// left as they are. What does not compile says why.
    pub fn transpile(path: &str, source: &str, minify: bool) -> std::result::Result<String, String> {
        if !active() {
            return Err(absent().to_string());
        }
        let bridge: Bridge = Arc::new(|_| r#"{"ok":false,"error":"compiling asks nothing of Sluurp"}"#.to_string());
        let job = json!({ "kind": "transpile", "name": path, "path": path, "source": source, "minify": minify });
        let said = job_blocking(job, bridge)?;
        serde_json::from_str(&said).map_err(|e| e.to_string())
    }

    /// Hand one run to the host and wait for how it went.
    pub(crate) async fn run(
        db: Arc<dyn Storage>,
        handle: tokio::runtime::Handle,
        source: String,
        invocation: Invocation,
        depth: Option<u8>,
        kind: &str,
    ) -> Result<Outcome> {
        let (reactor, _settled) = crate::webapi::Reactor::new(handle.clone(), DEADLINE);
        reactor.named(&invocation.name);
        reactor.rooted(invocation.app_root.as_deref());
        // Who the collection calls are made as: the caller, until the script's `runAs = "system"` is let through.
        let acting = Arc::new(Mutex::new(invocation.auth.clone()));
        let bridge: Bridge = {
            let db = db.clone();
            let handle = handle.clone();
            let acting = acting.clone();
            let mail = invocation.mail.clone();
            let app_root = invocation.app_root.clone();
            let http = invocation.http.clone();
            let plugin = invocation.name.split('/').next().unwrap_or("").to_string();
            let space = blob_space(&invocation.name);
            let invocation = invocation.clone();
            Arc::new(move |request: String| -> String {
                // Its declarations, read by the host as the module loads: its rule asked, its runAs taken.
                if let Some(declared) = request.strip_prefix("declare:") {
                    let declarations: Declarations = serde_json::from_str(declared).unwrap_or_default();
                    if let Some(required) = &declarations.method
                        && !required.eq_ignore_ascii_case(&invocation.method)
                    {
                        return json!({ "ok": false, "status": 405, "error": format!("{} expects {}, not {}", invocation.name, required, invocation.method) }).to_string();
                    }
                    if let Err(e) = check_access(&db, &handle, &declarations, &invocation) {
                        return json!({ "ok": false, "status": e.status().as_u16(), "error": e.to_string() }).to_string();
                    }
                    match declarations.run_as.as_deref() {
                        None => {}
                        Some("system") => *acting.lock().expect("acting") = Auth::superuser(),
                        Some(other) => return json!({ "ok": false, "error": format!("{}: runAs is \"system\" or absent, not {other:?}", invocation.name) }).to_string(),
                    }
                    return json!({ "ok": true, "value": null }).to_string();
                }
                let auth = acting.lock().expect("acting").clone();
                let call = || {
                    mail_call(&db, &handle, &mail, &request)
                        .or_else(|| env_call(&db, &handle, app_root.as_deref(), &request))
                        .or_else(|| http_call(&db, app_root.as_deref(), http.as_ref(), &plugin, &handle, &request))
                        .or_else(|| blob_call(&db, http.as_ref(), &space, &handle, &request))
                        .unwrap_or_else(|| dispatch(&db, &handle, Some(&reactor), &auth, &request))
                };
                let reply = crate::webapi::blocking(|| match depth {
                    Some(depth) => crate::events::within(depth, call),
                    None => call(),
                });
                serde_json::to_string(&reply).unwrap_or_else(|_| r#"{"ok":false,"error":"host reply could not be encoded"}"#.to_string())
            })
        };
        let mut params = invocation.params.clone().filter(Value::is_object).unwrap_or_else(|| json!({}));
        if let Some(p) = &invocation.path {
            params["path"] = json!(p);
        }
        let work = json!({
            "kind": kind,
            "name": invocation.name,
            "appRoot": invocation.app_root.as_ref().map(|p| p.to_string_lossy().to_string()),
            "source": source,
            "deadlineMs": DEADLINE.as_millis() as u64,
            "request": {
                "method": invocation.method,
                "query": invocation.query,
                "body": invocation.body,
                "auth": {
                    "id": invocation.auth.id,
                    "collection": invocation.auth.collection,
                    "email": invocation.auth.email,
                    "superuser": invocation.auth.superuser,
                    "reason": invocation.auth.reason,
                },
                "project": invocation.project,
                "name": invocation.name,
                "ip": invocation.ip,
                "headers": invocation.headers.clone().unwrap_or_else(|| json!({})),
                "lang": invocation.http.as_ref().map(|c| c.lang).unwrap_or("en"),
                "appName": invocation.http.as_ref().and_then(|c| c.app.as_ref().map(|a| a.name.clone())),
                "params": params,
                "raw": invocation.http.as_ref().and_then(|c| c.raw.clone()),
            },
        });
        match self::job(&db, &handle, work, bridge).await {
            Ok(outcome) => {
                let json: Value = serde_json::from_str(&outcome).unwrap_or(Value::Null);
                Ok(outcome_of(json))
            }
            // A status the script threw (an HttpError, a refused rule) is kept: `403 …`.
            Err(e) => Err(match e.split_once(' ').and_then(|(s, m)| s.parse::<u16>().ok().map(|s| (s, m))) {
                Some((401, m)) => Error::Unauthorized(m.to_string()),
                Some((403, m)) => Error::Forbidden(m.to_string()),
                Some((404, m)) => Error::NotFound(m.to_string()),
                Some((_, m)) => Error::bad(m.to_string()),
                None => Error::bad(e),
            }),
        }
    }
}

/// `{ status, body }` sets the status, and `headers` the response's; anything else is the body itself.
fn outcome_of(json: Value) -> Outcome {
    match (&json.get("status"), &json.get("body")) {
        (Some(status), Some(body)) if status.is_number() => Outcome {
            status: status.as_u64().unwrap_or(200) as u16,
            body: (*body).clone(),
            headers: json
                .get("headers")
                .and_then(Value::as_object)
                .into_iter()
                .flatten()
                .filter_map(|(k, v)| v.as_str().map(|v| (k.to_ascii_lowercase(), v.to_string())))
                .collect(),
        },
        _ => Outcome { status: 200, body: json, headers: Vec::new() },
    }
}
/// Apply the function's `rule` before it runs.
fn check_access(
    db: &Arc<dyn Storage>,
    handle: &tokio::runtime::Handle,
    declarations: &Declarations,
    invocation: &Invocation,
) -> Result<()> {
    match declarations.rule.as_deref() {
        // No rule is superuser-only, the same default a collection has.
        None => {
            if invocation.auth.superuser {
                Ok(())
            } else {
                Err(Error::Forbidden(format!(
                    "{} declares no rule, so only a superuser may call it",
                    invocation.name
                )))
            }
        }
        Some(rule) if rule.trim().is_empty() => Ok(()),
        Some(rule) => {
            if invocation.auth.superuser {
                return Ok(());
            }
            let allowed =
                handle.block_on(db.check_rule(rule.to_string(), invocation.auth.clone()))?;
            if allowed {
                Ok(())
            } else {
                Err(Error::Forbidden(format!(
                    "{} is not allowed for this caller",
                    invocation.name
                )))
            }
        }
    }
}

/// Where a project's changes are announced, by its database: so what a
/// function, a hook or an agent writes reaches realtime and sync as a REST
/// write does. Registered by whoever opens a request or runs an agent.
static ANNOUNCERS: std::sync::LazyLock<
    std::sync::Mutex<
        std::collections::HashMap<usize, (std::sync::Weak<crate::realtime::Hub>, String)>,
    >,
> = std::sync::LazyLock::new(Default::default);

fn key_of(db: &Arc<dyn Storage>) -> usize {
    Arc::as_ptr(db) as *const () as usize
}

/// Say where `db`'s changes are to be announced.
pub fn announce_through(db: &Arc<dyn Storage>, hub: &Arc<crate::realtime::Hub>, project: &str) {
    if let Ok(mut all) = ANNOUNCERS.lock() {
        all.entry(key_of(db))
            .or_insert_with(|| (Arc::downgrade(hub), project.to_string()));
    }
}

/// The hub and project a database's changes are announced through, for
/// what else needs its project (a hook's events).
pub fn announcer_of(db: &Arc<dyn Storage>) -> Option<(Arc<crate::realtime::Hub>, String)> {
    announcer(db)
}

fn announcer(db: &Arc<dyn Storage>) -> Option<(Arc<crate::realtime::Hub>, String)> {
    let all = ANNOUNCERS.lock().ok()?;
    let (hub, project) = all.get(&key_of(db))?;
    Some((hub.upgrade()?, project.clone()))
}

async fn announce(
    db: &Arc<dyn Storage>,
    collection: &str,
    action: crate::realtime::Action,
    id: &str,
) {
    if let Some((hub, project)) = announcer(db) {
        hub.publish(db.as_ref(), &project, collection, action, id)
            .await;
    }
}

/// Who may hear of a delete, asked while the row is still there.
async fn watchers_of(
    db: &Arc<dyn Storage>,
    collection: &str,
    id: &str,
) -> Option<(Arc<crate::realtime::Hub>, Vec<u64>)> {
    let (hub, project) = announcer(db)?;
    let watchers = hub
        .visible_watchers(db.as_ref(), &project, collection, id)
        .await;
    Some((hub, watchers))
}

/// `ctx.env.NAME`: the value in this environment, from the calling app's own `.env` files when it has a
/// folder of its own (a mounted app), the admin and the process; `None` for any other call.
fn env_call(db: &Arc<dyn Storage>, handle: &tokio::runtime::Handle, root: Option<&std::path::Path>, raw: &str) -> Option<Value> {
    let call: Value = serde_json::from_str(raw).ok()?;
    if call["op"] != "env" {
        return None;
    }
    let name = call["data"]["name"].as_str().unwrap_or("").to_string();
    let value = match name.as_str() {
        "ENVIRONMENT" => Some(crate::config::environment()),
        _ => handle.block_on(crate::config::value_in(db.as_ref(), root, &name)),
    };
    Some(json!({ "ok": true, "value": value }))
}

/// The caller a call names (`data.auth`, as the request had it): not the system a function may run as.
fn caller_of(data: &Record) -> Auth {
    let who = data.get("auth").cloned().unwrap_or(Value::Null);
    Auth {
        id: who["id"].as_str().map(str::to_string),
        collection: who["collection"].as_str().map(str::to_string),
        email: who["email"].as_str().map(str::to_string),
        superuser: who["superuser"].as_bool().unwrap_or(false),
        ..Auth::default()
    }
}

/// What a script asks that needs the HTTP call it answers: its caller's context, its sockets, its plugins.
fn http_call(db: &Arc<dyn Storage>, root: Option<&std::path::Path>, http: Option<&crate::api::Ctx>, plugin: &str, handle: &tokio::runtime::Handle, raw: &str) -> Option<Value> {
    let call: Value = serde_json::from_str(raw).ok()?;
    // `ctx.exports.list(name)` and `.call(file, name, method, args)`: what the app's plugins export by a name (an
    // `invoiceFormat`, Peppol's), each file's answer to it, and one of them asked to do something.
    if call["op"] == "exports" {
        let d = &call["data"];
        let name = d["name"].as_str().unwrap_or("");
        let Some(root) = http.and_then(|c| c.public_dir.as_deref()).or(root) else {
            return Some(json!({ "ok": true, "value": [] }));
        };
        let all = crate::plugins::exporting(root, name);
        let label = |f: &std::path::Path| f.strip_prefix(root).unwrap_or(f).to_string_lossy().replace('\\', "/");
        return Some(match d["file"].as_str() {
            None => json!({ "ok": true, "value": all.iter().filter_map(|(f, s)| crate::plugins::call(s, name, None, None).ok().map(|meta| json!({ "file": label(f), "meta": meta }))).collect::<Vec<_>>() }),
            Some(file) => match all.iter().find(|(f, _)| label(f) == file) {
                Some((_, source)) => match crate::plugins::call(source, name, d["method"].as_str(), Some(d["args"].clone())) {
                    Ok(v) => json!({ "ok": true, "value": v }),
                    Err(e) => json!({ "ok": false, "error": e, "status": 400 }),
                },
                None => json!({ "ok": false, "error": format!("no {name} in {file}"), "status": 404 }),
            },
        });
    }
    // `ctx.models.files()`: the models on this machine, for the plugin giving the app a model (see `model`), which
    // cannot look at the disk itself.
    // `ctx.models.fit(text, schema)`: a model's answer read leniently as JSON and made to fit the schema where it
    // plainly means to ("3" for a number), with what still does not fit, said to the model when asked again.
    if call["op"] == "modelsFit" {
        let d = &call["data"];
        let Some(v) = crate::ts_schema::lenient_json(d["text"].as_str().unwrap_or("")) else {
            return Some(json!({ "ok": true, "value": null }));
        };
        let mut wrong = Vec::new();
        let value = crate::ts_schema::fit(v, &d["schema"], "", &mut wrong);
        return Some(json!({ "ok": true, "value": { "value": value, "wrong": wrong } }));
    }
    if call["op"] == "modelsFiles" {
        return Some(json!({ "ok": true, "value": crate::model::files() }));
    }
    // `ctx.serverFunctions.describe([{ path, name }])` and `.call(path, name, input)`: the app's `"use server"`
    // functions as a model's tools, each described by its doc comment and its parameters' types, a call run as
    // the person asking (every rule holds).
    // `ctx.tools.list()` and `ctx.tools.call(name, input)`: the app's sections' tools (see `app_mcp`), as the caller.
    if matches!(call["op"].as_str(), Some("toolsList" | "toolsCall")) {
        let Some(ctx) = http else {
            return Some(json!({ "ok": false, "error": "the app's tools are reached from an HTTP call", "status": 400 }));
        };
        let d = &call["data"];
        let outcome: crate::error::Result<Value> = handle.block_on(async {
            if call["op"] == "toolsList" {
                return Ok(Value::Array(crate::app_mcp::tools(ctx).await.iter().map(crate::app_mcp::Tool::described).collect()));
            }
            crate::app_mcp::call(ctx, d["name"].as_str().unwrap_or(""), d["input"].clone()).await
        });
        return Some(match outcome {
            Ok(v) => json!({ "ok": true, "value": v }),
            Err(e) => json!({ "ok": false, "error": e.to_string(), "status": e.status().as_u16() }),
        });
    }
    if matches!(call["op"].as_str(), Some("serverDescribe" | "serverCall")) {
        let Some(ctx) = http else {
            return Some(json!({ "ok": false, "error": "server functions are reached from an HTTP call", "status": 400 }));
        };
        let d = &call["data"];
        let outcome: crate::error::Result<Value> = handle.block_on(async {
            if call["op"] == "serverDescribe" {
                let mut out = Vec::new();
                for r in d["refs"].as_array().into_iter().flatten().take(24) {
                    let (Some(path), Some(name)) = (r["path"].as_str().and_then(crate::rpc::checked_path), r["name"].as_str()) else { continue };
                    let Some(source) = crate::api::app_file(ctx, &path).await else { continue };
                    if let Some(f) = crate::rpc::find(&source).into_iter().find(|f| f.name == name) {
                        let description = if f.doc.is_empty() { format!("{} (from {path})", f.name) } else { f.doc.clone() };
                        out.push(json!({ "path": path, "name": f.name, "description": description, "input": f.input_schema() }));
                    }
                }
                return Ok(Value::Array(out));
            }
            let path = d["path"].as_str().and_then(crate::rpc::checked_path).ok_or_else(|| Error::bad("no such file"))?;
            let name = d["name"].as_str().unwrap_or("");
            let source = crate::api::app_file(ctx, &path).await.ok_or_else(|| Error::NotFound(path.clone()))?;
            let f = crate::rpc::find(&source).into_iter().find(|f| f.name == name).ok_or_else(|| Error::NotFound(name.to_string()))?;
            let args = crate::rpc::arguments(&f, d["input"].clone());
            crate::api::run_server_function(ctx, &path, &f.name, args).await
        });
        return Some(match outcome {
            Ok(v) => json!({ "ok": true, "value": v }),
            Err(e) => json!({ "ok": false, "error": e.to_string(), "status": e.status().as_u16() }),
        });
    }
    // `ctx.rest.create(collection, data)`, `.update(collection, id, data)`, `.delete(collection, id)`: a write made as
    // the REST API makes it for the caller — their rules, the collection's hooks, realtime and live views — for a
    // plugin that is another way in to the records (the Elasticsearch API).
    if matches!(call["op"].as_str(), Some("restCreate" | "restUpdate" | "restDelete")) {
        let Some(ctx) = http else {
            return Some(json!({ "ok": false, "error": "ctx.rest is for an HTTP call", "status": 400 }));
        };
        let d = &call["data"];
        let name = d["collection"].as_str().unwrap_or("").to_string();
        let id = d["id"].as_str().unwrap_or("").to_string();
        let body: Record = d["data"].as_object().cloned().map(|m| m.into_iter().collect()).unwrap_or_default();
        use axum::extract::{Path, State};
        let state = State(ctx.state.clone());
        let outcome: crate::error::Result<Value> = handle.block_on(async {
            match call["op"].as_str() {
                Some("restCreate") => crate::api::create_record(state, ctx.clone(), Path(name), axum::Json(body)).await.map(|(_, axum::Json(r))| json!(r)),
                Some("restUpdate") => crate::api::update_record(state, ctx.clone(), Path((name, id)), axum::Json(body)).await.map(|axum::Json(r)| json!(r)),
                _ => crate::api::delete_record(state, ctx.clone(), Path((name, id))).await.map(|axum::Json(v)| v),
            }
        });
        return Some(match outcome {
            Ok(v) => json!({ "ok": true, "value": v }),
            Err(e) => json!({ "ok": false, "error": e.to_string(), "status": e.status().as_u16() }),
        });
    }
    if call["op"] == "roomEmit" {
        return Some(room_emit(db, root, http, plugin, &call["data"]));
    }
    // To these people wherever they are, on every socket they have open: a message (`message`), or something
    // said in a topic (`emitTo`); and whether somebody has the app open at all (`online`).
    if matches!(call["op"].as_str(), Some("sendTo" | "online")) {
        let Some(ctx) = http else {
            return Some(json!({ "ok": false, "error": "people are told from an HTTP call", "status": 400 }));
        };
        let d = &call["data"];
        if call["op"] == "online" {
            return Some(json!({ "ok": true, "value": ctx.rooms.is_online(&ctx.project, d["person"].as_str().unwrap_or("")) }));
        }
        let people: Vec<String> = d["people"].as_array().into_iter().flatten().filter_map(|p| p.as_str().map(str::to_string)).collect();
        let frame = match d["frame"].as_str() {
            Some("emit") => crate::ws::Outgoing::Emit {
                topic: d["topic"].as_str().unwrap_or("").to_string(),
                event: d["event"].as_str().unwrap_or("").to_string(),
                from: ctx.auth.id.clone(),
                data: d["data"].clone(),
            },
            _ => crate::ws::Outgoing::Message { message: d["message"].clone() },
        };
        ctx.rooms.send_to(&ctx.project, &people, frame);
        return Some(json!({ "ok": true, "value": true }));
    }
    // `ctx.plugins.ask(file, body)`: each installed plugin's `file` (`payees`), as `[{ plugin, answer }]`, those that have
    // one and answer. How a plugin lets other plugins add to what it does.
    if call["op"] == "pluginsAsk" {
        let Some(ctx) = http else {
            return Some(json!({ "ok": true, "value": [] }));
        };
        let file = call["data"]["file"].as_str().unwrap_or("").to_string();
        if file.is_empty() || !file.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_')) {
            return Some(json!({ "ok": false, "error": format!("{file:?} is not a plugin file's name"), "status": 400 }));
        }
        let body = call["data"]["body"].clone();
        let answers = if call["data"]["asCaller"].as_bool() == Some(true) {
            match handle.block_on(Box::pin(crate::plugin_calls::each_as(ctx, &file, "GET", body))) {
                Ok(a) => a,
                Err(e) => return Some(json!({ "ok": false, "error": e.to_string(), "status": e.status().as_u16() })),
            }
        } else {
            handle.block_on(Box::pin(crate::plugin_calls::each(ctx, &file, "GET", body)))
        };
        let value: Vec<Value> = answers.into_iter().map(|(plugin, answer)| json!({ "plugin": plugin, "answer": answer })).collect();
        return Some(json!({ "ok": true, "value": value }));
    }
    // `ctx.plugins.call(plugin, name, body)`: another plugin's `calls/<name>.ts`, as the caller, told who asked.
    if call["op"] == "pluginCall" {
        let Some(ctx) = http else {
            return Some(json!({ "ok": false, "error": "a plugin is called from an HTTP call", "status": 400 }));
        };
        let d = &call["data"];
        let (to, name) = (d["plugin"].as_str().unwrap_or("").to_string(), d["name"].as_str().unwrap_or("").to_string());
        let outcome = handle.block_on(Box::pin(crate::plugin_calls::call_plugin(ctx, plugin, &to, &name, d["body"].clone())));
        return Some(match outcome {
            Ok(v) => json!({ "ok": true, "value": v }),
            Err(e) => json!({ "ok": false, "error": e.to_string(), "status": e.status().as_u16() }),
        });
    }
    // `ctx.app.call(file, body)`: an app's own server file (`agent-tools.js`), run as whoever called; its answer, or
    // null when the app has no such file. How a plugin lets an app add to what it does.
    if call["op"] == "appCall" {
        let Some(ctx) = http else {
            return Some(json!({ "ok": false, "error": "an app's file is called from an HTTP call", "status": 400 }));
        };
        let file = call["data"]["file"].as_str().unwrap_or("").to_string();
        let plain = !file.is_empty() && file.len() <= 64 && (file.ends_with(".js") || file.ends_with(".ts")) && file.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')) && !file.contains("..");
        if !plain {
            return Some(json!({ "ok": false, "error": format!("{file:?} is not an app file's name"), "status": 400 }));
        }
        let body = call["data"]["body"].clone();
        let outcome = handle.block_on(async {
            let Some(source) = crate::api::app_source(ctx, &file).await else { return Ok(Value::Null) };
            Box::pin(invoke(ctx.db.clone(), source, Invocation {
                params: None,
                path: None,
                ip: None,
                app_root: ctx.public_dir.clone(),
                http: Some(ctx.clone()),
                headers: None,
                name: file.clone(),
                method: "POST".into(),
                query: Value::Null,
                body,
                auth: ctx.auth.clone(),
                project: ctx.project.clone(),
                mail: None,
            }))
            .await
            .map(|o| if o.status < 400 { o.body } else { json!({ "error": o.body["message"].as_str().unwrap_or("refused") }) })
        });
        return Some(match outcome {
            Ok(value) => json!({ "ok": true, "value": value }),
            Err(e) => json!({ "ok": false, "error": e.to_string(), "status": e.status().as_u16() }),
        });
    }
    // `ctx.write(value)`: a line of the answer, sent now, when the caller asked for lines; false when not.
    if call["op"] == "write" {
        let sent = http.and_then(|c| c.lines.as_ref()).is_some_and(|tx| tx.send(format!("{}\n", call["data"]["value"])).is_ok());
        return Some(json!({ "ok": true, "value": sent }));
    }
    None
}

/// Whose files a script's `ctx.blobs` reaches: a plugin's (`<plugin>/…`), or the app's.
pub fn blob_space(name: &str) -> String {
    match name.split_once('/') {
        Some((plugin, _)) => plugin.to_string(),
        None => "app".to_string(),
    }
}

/// `ctx.blobs`: a script's files, kept by Sluurp. `keep` stores the request's own (`ctx.upload`) under a key,
/// within the caller's allowance; `size` and `delete` (a key ending in `/`: all under it) need no request.
fn blob_call(db: &Arc<dyn Storage>, http: Option<&crate::api::Ctx>, space: &str, handle: &tokio::runtime::Handle, raw: &str) -> Option<Value> {
    let call: Value = serde_json::from_str(raw).ok()?;
    let op = call["op"].as_str()?;
    if op == "blobUpload" {
        let value = http.and_then(|c| c.upload.as_ref()).map_or(Value::Null, |(kind, bytes)| json!({ "type": kind, "size": bytes.len() }));
        return Some(json!({ "ok": true, "value": value }));
    }
    if !matches!(op, "blobKeep" | "blobSize" | "blobDelete") {
        return None;
    }
    let key = call["data"]["key"].as_str().unwrap_or("").to_string();
    if key.is_empty() || key.len() > 200 {
        return Some(json!({ "ok": false, "error": "a file's key is 1 to 200 characters", "status": 400 }));
    }
    let outcome: Result<Value> = handle.block_on(async {
        match op {
            "blobSize" => db.blob_size(space, &key).await.map(|n| json!(n)),
            "blobDelete" => db.blob_delete(space, &key).await.map(|_| Value::Bool(true)),
            _ => {
                let Some(ctx) = http else { return Err(Error::bad("a file is kept from the HTTP call that brought it")) };
                let Some((kind, bytes)) = ctx.upload.as_ref() else { return Err(Error::bad("this request brought no file")) };
                let replacing = db.blob_size(space, &key).await?;
                crate::quota::check(ctx, bytes.len() as u64, replacing).await?;
                let owner = if ctx.auth.superuser { String::new() } else { ctx.auth.id.clone().unwrap_or_default() };
                db.blob_put(space, &key, &owner, kind, bytes.to_vec(), &ctx.sys.clock.now()).await?;
                Ok(json!({ "type": kind, "size": bytes.len() }))
            }
        }
    });
    Some(match outcome {
        Ok(value) => json!({ "ok": true, "value": value }),
        Err(e) => json!({ "ok": false, "error": e.to_string(), "status": e.status().as_u16() }),
    })
}

/// `ctx.realtime.emit(topic, event, data)`: said in a live room whose joining the plugin decides (`rooms/<prefix>.ts`),
/// from the caller.
fn room_emit(db: &Arc<dyn Storage>, root: Option<&std::path::Path>, http: Option<&crate::api::Ctx>, plugin: &str, d: &Value) -> Value {
    let topic = d["topic"].as_str().unwrap_or("");
    let root = http.and_then(|c| c.public_dir.as_deref()).or(root);
    let owns = root.is_some_and(|root| crate::plugin_calls::room_of(root, topic).as_deref() == Some(plugin));
    if !owns {
        return json!({ "ok": false, "error": format!("{topic:?} is not a room of the {plugin} plugin"), "status": 403 });
    }
    // From a request, its rooms; from a job or a queue, the rooms its database's project is spoken in.
    let (rooms, project) = match http {
        Some(ctx) => (ctx.rooms.clone(), ctx.project.clone()),
        None => match rooms_of(db) {
            Some(found) => found,
            None => return json!({ "ok": true, "value": false }),
        },
    };
    rooms.emit(
        topic,
        &project,
        crate::ws::Outgoing::Emit {
            topic: topic.to_string(),
            event: d["event"].as_str().unwrap_or("").to_string(),
            from: http.and_then(|c| c.auth.id.clone()),
            data: d["data"].clone(),
        },
    );
    json!({ "ok": true, "value": true })
}

/// Each database's live rooms, kept as its announcer is, for what a job or a queue says in them.
static ROOMS: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<usize, (std::sync::Weak<crate::ws::Rooms>, String)>>> =
    std::sync::LazyLock::new(Default::default);

/// Say where `db`'s rooms are.
pub fn rooms_through(db: &Arc<dyn Storage>, rooms: &Arc<crate::ws::Rooms>, project: &str) {
    if let Ok(mut all) = ROOMS.lock() {
        all.entry(key_of(db)).or_insert_with(|| (Arc::downgrade(rooms), project.to_string()));
    }
}

fn rooms_of(db: &Arc<dyn Storage>) -> Option<(Arc<crate::ws::Rooms>, String)> {
    let all = ROOMS.lock().ok()?;
    let (rooms, project) = all.get(&key_of(db))?;
    Some((rooms.upgrade()?, project.clone()))
}

/// `ctx.limit`: whether one more for `key` keeps it within `count` in `window`, counted if so.
fn within_limit(key: &str, count: usize, window: std::time::Duration) -> bool {
    use std::sync::{LazyLock, Mutex};
    static SEEN: LazyLock<Mutex<std::collections::HashMap<String, Vec<std::time::Instant>>>> = LazyLock::new(Default::default);
    let now = std::time::Instant::now();
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    // Kept small: keys with nothing in their window go.
    if seen.len() > 10_000 {
        seen.retain(|_, at| at.iter().any(|t| now.duration_since(*t) < window));
    }
    let at = seen.entry(key.to_string()).or_default();
    at.retain(|t| now.duration_since(*t) < window);
    if at.len() >= count {
        return false;
    }
    at.push(now);
    true
}

/// Serve one request from the JavaScript side.
///
/// Everything runs as the caller: a function holds no privileges of its own,
/// so collection rules apply to it exactly as they do to a REST request.
pub(crate) fn dispatch(
    db: &Arc<dyn Storage>,
    handle: &tokio::runtime::Handle,
    reactor: Option<&crate::webapi::Reactor>,
    auth: &Auth,
    raw: &str,
) -> Value {
    #[derive(Deserialize)]
    struct Call {
        op: String,
        #[serde(default)]
        collection: String,
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        data: Option<Record>,
        #[serde(default)]
        query: Option<ListQuery>,
        /// Read as somebody else (`"anyone"`, or the caller's auth): the system's code seeing only what they would.
        #[serde(default, rename = "as")]
        as_who: Option<Value>,
    }

    // `fetch`, randomness, digests and logging: the web platform's half.
    if let Some(reply) = crate::webapi::handle(db, handle, reactor, raw) {
        return reply;
    }
    let call: Call = match serde_json::from_str(raw) {
        Ok(call) => call,
        Err(e) => return json!({ "ok": false, "error": format!("malformed host call: {e}") }),
    };

    // The data each script reaches, learned and held to as its hosts are (see `webapi::may_use`).
    if let Some(who) = reactor.and_then(|r| r.who()) {
        let kind = match call.op.as_str() {
            "list" | "count" | "history" | "changes" | "get" | "fields" => Some("read"),
            "create" | "update" | "delete" => Some("write"),
            _ => None,
        };
        if let (Some(kind), false) = (kind, call.collection.is_empty()) {
            if let Err(e) = handle.block_on(crate::webapi::may_use(db, &who, kind, &call.collection)) {
                return json!({ "ok": false, "error": e.to_string() });
            }
        }
    }
    // Reads as somebody else: only for the system, and only ever seeing less than it does.
    let lowered: Auth;
    let auth = match &call.as_who {
        None | Some(Value::Null) => auth,
        Some(_) if !auth.superuser => {
            return json!({ "ok": false, "error": "reading as somebody else is the system's: export const runAs = \"system\"", "status": 403 });
        }
        Some(_) if !matches!(call.op.as_str(), "list" | "get" | "count") => {
            return json!({ "ok": false, "error": "only reads are made as somebody else", "status": 400 });
        }
        Some(Value::String(s)) if s == "anyone" => {
            lowered = Auth::anonymous();
            &lowered
        }
        Some(who) => {
            let mut data = Record::new();
            data.insert("auth".into(), who.clone());
            lowered = caller_of(&data);
            &lowered
        }
    };
    let outcome = handle.block_on(async {
        match call.op.as_str() {
            // A transaction is bound to this thread, so it needs no handle:
            // every call the script makes afterwards is already inside it.
            "begin" => db.begin().await.map(|_| Value::Bool(true)),
            "commit" => db.commit().await.map(|_| Value::Bool(true)),
            "rollback" => db.rollback().await.map(|_| Value::Bool(true)),
            // A collection's definition, or null: `ctx.collections.get(name)`.
            // Every collection's definition: `ctx.collections.list()`.
            "collectionList" => db.list_collections().await.map(|all| serde_json::to_value(all).unwrap_or(Value::Null)),
            "collectionGet" => match db.get_collection(&call.collection).await {
                Ok(c) => Ok(serde_json::to_value(c).unwrap_or(Value::Null)),
                Err(Error::NotFound(_)) => Ok(Value::Null),
                Err(e) => Err(e),
            },
            // A new collection, from code run as the system: a plugin's own (`_forms_trip`) is managed.
            "collectionCreate" => {
                if !auth.superuser {
                    Err(Error::Forbidden("creating a collection needs the system: export const runAs = \"system\"".into()))
                } else {
                    match serde_json::from_value::<crate::schema::NewCollection>(Value::Object(call.data.clone().unwrap_or_default())) {
                        Err(e) => Err(Error::bad(format!("not a collection: {e}"))),
                        Ok(new) if crate::schema::is_managed(&new.name) => db.create_managed_collection(new).await.map(|c| serde_json::to_value(c).unwrap_or(Value::Null)),
                        Ok(new) => db.create_collection(new).await.map(|c| serde_json::to_value(c).unwrap_or(Value::Null)),
                    }
                }
            }
            // The clock and the ids Sluurp writes with: the same in a test that fixes them.
            "now" => Ok(Value::String(db.sys().clock.now())),
            "newId" => Ok(Value::String(db.sys().ids.new_id())),
            // A collection changed or removed, from code run as the system.
            "collectionUpdate" | "collectionDelete" if !auth.superuser => {
                Err(Error::Forbidden("changing a collection needs the system: export const runAs = \"system\"".into()))
            }
            "collectionUpdate" => match serde_json::from_value::<crate::schema::CollectionPatch>(Value::Object(call.data.clone().unwrap_or_default())) {
                Err(e) => Err(Error::bad(format!("not a change to a collection: {e}"))),
                Ok(patch) => db.update_collection(&call.collection, patch).await.map(|c| serde_json::to_value(c).unwrap_or(Value::Null)),
            },
            "collectionDelete" => db.delete_collection(&call.collection).await.map(|_| Value::Bool(true)),
            // What is wrong with a rule as written, or null: whether it compiles, not whether the caller passes it.
            "ruleError" => {
                let data = call.data.clone().unwrap_or_default();
                let rule = data.get("rule").and_then(Value::as_str).unwrap_or("");
                let caller = caller_of(&data);
                Ok(match crate::storage::filter::compile_with(rule, &[], &caller.context()) {
                    Ok(_) => Value::Null,
                    Err(e) => Value::String(e.to_string()),
                })
            }
            // A document's change log (`ctx.documents`): kinds named for the plugin (`_pages`), run as the system.
            "documentLog" | "documentList" | "documentClear" => {
                let data = call.data.clone().unwrap_or_default();
                let kind = data.get("kind").and_then(Value::as_str).unwrap_or("").to_string();
                let plugin = data.get("plugin").and_then(Value::as_str).unwrap_or("");
                let id = data.get("id").and_then(Value::as_str).unwrap_or("").to_string();
                if !auth.superuser || plugin.is_empty() || !(kind == format!("_{plugin}") || kind.starts_with(&format!("_{plugin}_"))) {
                    Err(Error::Forbidden(format!("{kind:?} is not this plugin's log: run as the system, a plugin keeps _{plugin}…")))
                } else {
                    match call.op.as_str() {
                        "documentList" => db
                            .document_log(&kind, &id)
                            .await
                            .map(|l| serde_json::to_value(l).unwrap_or(Value::Null)),
                        "documentClear" => db.clear_document_log(&kind, &id).await.map(|_| Value::Bool(true)),
                        _ => {
                            let text = |k: &str| data.get(k).and_then(Value::as_str).map(str::to_string);
                            let keep = data.get("keep").and_then(Value::as_u64).unwrap_or(50) as usize;
                            db.log_document(
                                crate::storage::DocumentChange {
                                    seq: 0,
                                    kind,
                                    id,
                                    action: text("action").unwrap_or_else(|| "version".into()),
                                    at: text("at").unwrap_or_else(|| db.sys().clock.now()),
                                    who: text("who").unwrap_or_default(),
                                    reason: text("reason"),
                                    row: data.get("row").cloned().unwrap_or(Value::Null),
                                },
                                keep,
                            )
                            .await
                            .map(|seq| json!(seq))
                        }
                    }
                }
            }
            // Whether the caller (not the system a function may run as) passes a rule.
            "rule" => {
                let data = call.data.clone().unwrap_or_default();
                if data.get("as").and_then(Value::as_bool) == Some(true) && !auth.superuser {
                    return Err(Error::Forbidden("a rule is checked as somebody else by the system only".into()));
                }
                let caller = caller_of(&data);
                let rule = data.get("rule").and_then(Value::as_str).unwrap_or("").to_string();
                if caller.superuser {
                    Ok(Value::Bool(true))
                } else {
                    db.check_rule(rule, caller).await.map(Value::Bool)
                }
            }
            // At most `count` in `seconds` for one key (an address, a form): true while under it.
            "limit" => {
                let data = call.data.clone().unwrap_or_default();
                let key = data.get("key").and_then(Value::as_str).unwrap_or("").to_string();
                let count = data.get("count").and_then(Value::as_u64).unwrap_or(20) as usize;
                let seconds = data.get("seconds").and_then(Value::as_u64).unwrap_or(60);
                Ok(Value::Bool(within_limit(&key, count, std::time::Duration::from_secs(seconds))))
            }
            "list" => db
                .list_records(&call.collection, &call.query.unwrap_or_default(), auth)
                .await
                .map(|page| serde_json::to_value(page).unwrap_or(Value::Null)),
            // `ctx.collection(name).near(words, { filter, on, perPage })`: rows closest in meaning first, each `_score`d.
            "near" => {
                let data = call.data.clone().unwrap_or_default();
                let words = data.get("words").and_then(Value::as_str).unwrap_or("").to_string();
                let on = data.get("on").and_then(Value::as_str).map(str::to_string);
                crate::semantic::near(db.as_ref(), &call.collection, &call.query.clone().unwrap_or_default(), &words, on.as_deref(), auth)
                    .await
                    .map(|page| serde_json::to_value(page).unwrap_or(Value::Null))
            }
            // `ctx.collection(name).aggregate({ group, op, field, filter })`: counts and totals, grouped, in SQL.
            "aggregate" => match serde_json::from_value::<crate::storage::AggregateQuery>(Value::Object(call.data.clone().unwrap_or_default().into_iter().collect())) {
                Ok(q) => db.aggregate_records(&call.collection, &q, auth).await,
                Err(e) => Err(Error::bad(format!("aggregate: {e}"))),
            },
            "count" => {
                // One row fetched, the total read off the page: the storage
                // layer already computes it for paging.
                let mut query = call.query.unwrap_or_default();
                query.per_page = 1;
                db.list_records(&call.collection, &query, auth)
                    .await
                    .map(|page| json!(page.total_items))
            }
            // A record's past, and the collection's changes since a point
            // (`page` carries the point, `perPage` how many).
            "history" => {
                let id = call.id.unwrap_or_default();
                db.record_history(&call.collection, &id, auth)
                    .await
                    .map(Value::Array)
            }
            "changes" => {
                let query = call.query.unwrap_or_default();
                db.changes_since(&call.collection, query.page as i64, query.per_page, auth)
                    .await
            }
            // The fields the caller may see, as `GET /api/collections/{name}/fields` answers.
            "fields" => db.fields_for(&call.collection, auth).await.map(|f| serde_json::to_value(f).unwrap_or(Value::Null)),
            "get" => {
                let id = call.id.unwrap_or_default();
                db.get_record(&call.collection, &id, auth)
                    .await
                    .map(|r| serde_json::to_value(r).unwrap_or(Value::Null))
            }
            // A configuration value (`ctx.env.NAME`), or null where it is not set in this environment.
            "env" => {
                let name = call.data.as_ref().and_then(|d| d.get("name")).and_then(|v| v.as_str()).unwrap_or("").to_string();
                Ok(match name.as_str() {
                    "ENVIRONMENT" => Value::String(crate::config::environment()),
                    _ => crate::config::value(db.as_ref(), &name).await.map(Value::String).unwrap_or(Value::Null),
                })
            }
            // A model's JSON answer, or null where none is set up.
            // A task for later: `ctx.queue(name).add(payload, options)`; see `tasks`.
            "enqueue" => {
                let data = call.data.unwrap_or_default();
                let queue = data.get("queue").and_then(|v| v.as_str()).unwrap_or("").to_string();
                crate::tasks::add(db.as_ref(), &queue, data.get("payload").cloned().unwrap_or(Value::Null), data.get("options").unwrap_or(&Value::Null)).await
            }
            // An event onto a stream: `ctx.stream(name).send(data, options)`; see `streams`.
            "stream_send" => {
                let data = call.data.unwrap_or_default();
                let stream = data.get("stream").and_then(|v| v.as_str()).unwrap_or("").to_string();
                crate::streams::send(db.as_ref(), &stream, data.get("data").cloned().unwrap_or(Value::Null), data.get("options").unwrap_or(&Value::Null)).await
            }
            // Workflows: a run started, a step's result saved, a run parked; see `workflows`.
            "wf_start" => {
                let data = call.data.unwrap_or_default();
                let name = data.get("workflow").and_then(|v| v.as_str()).unwrap_or("").to_string();
                crate::workflows::start(db.as_ref(), &name, data.get("input").cloned().unwrap_or(Value::Null), data.get("options").unwrap_or(&Value::Null)).await
            }
            "wf_step" => {
                let data = call.data.unwrap_or_default();
                let (run, name) = (data.get("run").and_then(|v| v.as_str()).unwrap_or(""), data.get("name").and_then(|v| v.as_str()).unwrap_or(""));
                crate::workflows::save_step(db.as_ref(), run, name, data.get("value").unwrap_or(&Value::Null)).await.map(|_| Value::Null)
            }
            "wf_park" => {
                let data = call.data.unwrap_or_default();
                let (run, name) = (data.get("run").and_then(|v| v.as_str()).unwrap_or(""), data.get("name").and_then(|v| v.as_str()).unwrap_or(""));
                crate::workflows::park(db.as_ref(), run, name, &Value::Object(data.clone())).await.map(|_| Value::Null)
            }
            "emit" | "alert" => {
                let data = call.data.unwrap_or_default();
                // Runs waiting for this event are resumed with its data.
                if call.op == "emit"
                    && let Some(name) = data.get("name").and_then(|v| v.as_str())
                    && let Err(e) = crate::workflows::deliver(db.as_ref(), name, data.get("data").unwrap_or(&Value::Null)).await
                {
                    tracing::warn!(event = name, "resuming the workflows waiting for an event: {e}");
                }
                let Some((hub, project)) = announcer(db) else {
                    return Err(Error::bad("events are not heard here"));
                };
                let scope = crate::events::scope_of(&hub);
                if call.op == "emit" {
                    let name = data.get("name").and_then(|v| v.as_str()).unwrap_or("");
                    crate::events::emit(
                        scope,
                        &project,
                        name,
                        data.get("data").cloned().unwrap_or(Value::Null),
                    )
                    .map(|_| Value::Null)
                } else {
                    let message = data.get("message").and_then(|v| v.as_str()).unwrap_or("");
                    let source = data
                        .get("source")
                        .and_then(|v| v.as_str())
                        .unwrap_or("server code");
                    crate::events::alert(
                        scope,
                        &project,
                        source,
                        message,
                        data.get("details").cloned().unwrap_or(Value::Null),
                    );
                    Ok(Value::Null)
                }
            }
            "highlight" => {
                let data = call.data.unwrap_or_default();
                let text = |k: &str| {
                    data.get(k)
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string()
                };
                let runs: Vec<Value> = crate::highlight::tokens(&text("code"), &text("lang"))
                    .into_iter()
                    .map(|(kind, text)| json!([kind.class().unwrap_or(""), text]))
                    .collect();
                Ok(Value::Array(runs))
            }
            // A project setting named for the plugin asking (`pages.create` for the Pages plugin): its own, and no
            // other — never the project's secrets.
            "setting" => {
                let data = call.data.clone().unwrap_or_default();
                let key = data.get("key").and_then(Value::as_str).unwrap_or("");
                let plugin = data.get("plugin").and_then(Value::as_str).unwrap_or("");
                if plugin.is_empty() || !(key == plugin || key.starts_with(&format!("{plugin}."))) {
                    Err(Error::Forbidden(format!("{key:?} is not this plugin's to read: a plugin reads the settings named for it ({plugin}, {plugin}.…)")))
                } else {
                    db.setting(key).await.map(|v| v.map(Value::String).unwrap_or(Value::Null))
                }
            }
            "settingPut" => {
                let data = call.data.clone().unwrap_or_default();
                let key = data.get("key").and_then(Value::as_str).unwrap_or("");
                let plugin = data.get("plugin").and_then(Value::as_str).unwrap_or("");
                if !auth.superuser || plugin.is_empty() || !(key == plugin || key.starts_with(&format!("{plugin}."))) {
                    Err(Error::Forbidden(format!("{key:?} is not this plugin's to write: run as the system, a plugin writes the settings named for it ({plugin}, {plugin}.…)")))
                } else {
                    db.put_setting(key, data.get("value").and_then(Value::as_str).unwrap_or("")).await.map(|_| Value::Bool(true))
                }
            }
            // Whether a model is set up (the plugin giving one, see `model`): what `ctx.ai` would answer with.
            "aiReady" => Ok(Value::Bool(crate::model::ready(db.as_ref()).await)),
            // Whether mail is set up: what `ctx.mail` would send with.
            "mailReady" => db.mail_settings().await.map(|s| Value::Bool(s.usable())),
            // Those watching a topic of the plugin's own (`_pages_…`) told something changed: everyone, or one person.
            "ping" => {
                let data = call.data.clone().unwrap_or_default();
                let topic = data.get("topic").and_then(Value::as_str).unwrap_or("").to_string();
                let plugin = data.get("plugin").and_then(Value::as_str).unwrap_or("");
                if plugin.is_empty() || !(topic == format!("_{plugin}") || topic.starts_with(&format!("_{plugin}_"))) {
                    Err(Error::Forbidden(format!("{topic:?} is not this plugin's topic: a plugin pings _{plugin}…")))
                } else {
                    let about: Record = data.get("about").and_then(Value::as_object).cloned().unwrap_or_default();
                    let to = data.get("to").and_then(Value::as_str).map(str::to_string);
                    if let Some((hub, project)) = announcer(db) {
                        hub.ping(&project, &topic, about, move |a| to.as_deref().is_none_or(|t| a.id.as_deref() == Some(t)));
                    }
                    Ok(Value::Bool(true))
                }
            }
            // One turn of an agent whose tools are the script's: `ctx.ai.step({ system, messages, prompt, results,
            // tools })` → `{ messages, text, calls }`, the conversation kept by the script.
            "aiStep" => crate::model::step(db.as_ref(), Value::Object(call.data.unwrap_or_default().into_iter().collect())).await,
            "ai" => {
                let data = call.data.unwrap_or_default();
                let text = |k: &str| {
                    data.get(k)
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string()
                };
                let schema = data
                    .get("schema")
                    .cloned()
                    .unwrap_or_else(|| json!({ "type": "object" }));
                crate::model::json(db.as_ref(), &text("system"), &text("prompt"), &schema)
                    .await
                    .map(|v| v.unwrap_or(Value::Null))
            }
            "create" => {
                let made = db
                    .create_record(&call.collection, call.data.unwrap_or_default(), auth)
                    .await;
                if let Ok(r) = &made
                    && let Some(id) = r.get("id").and_then(|v| v.as_str())
                {
                    announce(db, &call.collection, crate::realtime::Action::Create, id).await;
                }
                made.map(|r| serde_json::to_value(r).unwrap_or(Value::Null))
            }
            // `ctx.collection(name).upsert(match, set)`: the row matching `match` given `set`, or one made of both;
            // two at once make one, as the collection's unique index on `match` has it, the other updating it.
            "upsert" => {
                let data = call.data.unwrap_or_default();
                let matched = data.get("match").and_then(Value::as_object).cloned().unwrap_or_default();
                let set = data.get("set").and_then(Value::as_object).cloned().unwrap_or_default();
                let named = |k: &String| !k.is_empty() && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
                if matched.is_empty() || !matched.keys().all(named) {
                    Err(Error::bad("upsert matches on fields: upsert({ person, feed }, { at })"))
                } else {
                    let filter = matched.iter().map(|(k, v)| format!("{k} = {v}")).collect::<Vec<_>>().join(" && ");
                    let query: crate::storage::ListQuery = serde_json::from_value(json!({ "filter": filter, "perPage": 1, "skipTotal": true })).expect("a list query");
                    let find = async || -> Result<Option<String>> {
                        let page = db.list_records(&call.collection, &query, auth).await?;
                        Ok(page.items.first().and_then(|r| r.get("id")).and_then(Value::as_str).map(str::to_string))
                    };
                    let mut both = matched.clone();
                    both.extend(set.clone());
                    let outcome = match find().await {
                        Ok(Some(id)) => db.update_record(&call.collection, &id, set.clone(), auth).await.map(|r| (r, false)),
                        Ok(None) => match db.create_record(&call.collection, both, auth).await {
                            Ok(r) => Ok((r, true)),
                            // Made by another at the same moment: that one, given `set`.
                            Err(Error::Conflict(e)) => match find().await {
                                Ok(Some(id)) => db.update_record(&call.collection, &id, set.clone(), auth).await.map(|r| (r, false)),
                                Ok(None) => Err(Error::Conflict(e)),
                                Err(e) => Err(e),
                            },
                            Err(e) => Err(e),
                        },
                        Err(e) => Err(e),
                    };
                    if let Ok((r, made)) = &outcome
                        && let Some(id) = r.get("id").and_then(Value::as_str)
                    {
                        let action = if *made { crate::realtime::Action::Create } else { crate::realtime::Action::Update };
                        announce(db, &call.collection, action, id).await;
                    }
                    outcome.map(|(r, _)| serde_json::to_value(r).unwrap_or(Value::Null))
                }
            }
            "update" => {
                let id = call.id.unwrap_or_default();
                let changed = db
                    .update_record(&call.collection, &id, call.data.unwrap_or_default(), auth)
                    .await;
                if changed.is_ok() {
                    announce(db, &call.collection, crate::realtime::Action::Update, &id).await;
                }
                changed.map(|r| serde_json::to_value(r).unwrap_or(Value::Null))
            }
            "delete" => {
                let id = call.id.unwrap_or_default();
                let told = watchers_of(db, &call.collection, &id).await;
                let gone = db.delete_record(&call.collection, &id, auth).await;
                if gone.is_ok()
                    && let Some((hub, watchers)) = told
                {
                    hub.publish_delete(watchers, &call.collection, &id);
                }
                gone.map(|_| Value::Null)
            }
            "deleteMany" => {
                let filter = call.query.and_then(|q| q.filter).unwrap_or_default();
                db.delete_where(&call.collection, &filter, auth)
                    .await
                    .map(|n| json!(n))
            }
            other => Err(Error::bad(format!("unknown operation {other:?}"))),
        }
    });

    match outcome {
        Ok(value) => json!({ "ok": true, "value": value }),
        // The message is the same one the REST API would have given, so a
        // rule refusing a function's call says so plainly.
        Err(e) => json!({ "ok": false, "error": e.to_string(), "status": e.status().as_u16() }),
    }
}

/// Injected ahead of the user's module.
///
/// Deliberately small: it exists to make the single host binding pleasant to
/// call, not to provide a standard library.
pub const PRELUDE: &str = r#"
// Escapes text interpolated into a view.
//
// Templates are HTML, so a value carrying markup would otherwise be markup.
// Escaping here rather than at the call site means a view author cannot
// forget: `${user.name}` is safe by construction.
const __escape = (value) => {
  if (value === null || value === undefined) return "";
  // `in`, not truthiness: raw("") is empty markup, and treating it as an
  // ordinary object printed "[object Object]" where nothing was meant.
  if (typeof value === "object" && "__raw" in value) return value.__raw;
  return String(value)
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;")
    .replace(/'/g, "&#39;");
};

// Opt out, for a value that really is markup.
globalThis.raw = (markup) => ({ __raw: String(markup) });

// Code as runs, [[class, text], ...], for a page to put in spans: "k" a
// keyword, "s" a string, "c" a comment, "" plain (see `highlight`).
globalThis.highlight = (code, lang = "") => {
  const reply = JSON.parse(__sluurp_host(JSON.stringify({ op: "highlight", data: { code: String(code), lang } })));
  if (!reply.ok) throw new Error(reply.error);
  return reply.value;
};

// The tagged template the whole diff rests on. JavaScript hands a tag
// function the literal parts and the values already separated, which is
// exactly the split a small patch needs — no template parser required.
// A nested html`` result renders whole, and so does a list of them — a
// `.map()` in a template — at any depth; only the outer template's slots
// are diffed.
const __slot = (value) => {
  if (value && typeof value === "object" && Array.isArray(value.s)) {
    let out = "";
    value.s.forEach((part, i) => {
      out += part + (i < value.d.length ? value.d[i] : "");
    });
    return out;
  }
  if (Array.isArray(value)) return value.map(__slot).join("");
  return __escape(value);
};
globalThis.html = (statics, ...values) => ({ s: Array.from(statics), d: values.map(__slot) });

/**
 * Paths and methods to handlers, as Express has them: `router().get("/", list).post("/:name", answer)`.
 * `:name` is put in `ctx.params`; a path matched by another method answers 405, none 404. Given to
 * `export default`, it answers what is past the function's own name (`/api/fn/forms/form/feedback` is "/feedback").
 */
const __METHODS = ["GET", "POST", "PUT", "PATCH", "DELETE"];
globalThis.router = () => {
  const routes = [];
  const compile = (pattern) => {
    const keys = [];
    const body = String(pattern).replace(/\/+$/, "")
      .replace(/[.+?^${}()|[\]\\]/g, "\\$&")
      .replace(/\/:([A-Za-z_][A-Za-z0-9_]*)/g, (_, k) => (keys.push(k), "/([^/]+)"))
      .replace(/\/\*$/, "(?:/(.*))?");
    return { re: new RegExp(`^${body}/?$`), keys };
  };
  const self = {};
  for (const m of [...__METHODS, "ALL"]) {
    self[m.toLowerCase()] = (pattern, ...handlers) => (routes.push({ method: m, ...compile(pattern), handlers }), self);
  }
  self.handle = async (ctx) => {
    const path = "/" + String(ctx.params?.path ?? "").replace(/^\/+/, "");
    const method = String(ctx.method).toUpperCase() === "HEAD" ? "GET" : String(ctx.method).toUpperCase();
    const allowed = new Set();
    for (const r of routes) {
      const hit = r.re.exec(path);
      if (!hit) continue;
      if (r.method !== "ALL" && r.method !== method) { allowed.add(r.method); continue; }
      r.keys.forEach((k, i) => (ctx.params[k] = decodeURIComponent(hit[i + 1])));
      // Several handlers run in turn until one answers (returns something): the earlier ones guard.
      for (const h of r.handlers) {
        const answer = await h(ctx);
        if (answer !== undefined) return answer;
      }
      return null;
    }
    return allowed.size
      ? { status: 405, body: { message: `${method} ${path} is not answered here; ${[...allowed].join(", ")} is` } }
      : { status: 404, body: { message: `nothing at ${path}` } };
  };
  return self;
};

/** An answer with a status, thrown from anywhere in a handler: `throw new HttpError(400, "a page needs a name")`. */
globalThis.HttpError = class HttpError extends Error {
  constructor(status, message) {
    super(message);
    this.status = status;
  }
};

/** The handler for this call, an HttpError thrown answered as its status and message. */
globalThis.__sluurp_dispatch = (mod, ctx) =>
  Promise.resolve()
    .then(() => __sluurp_handler(mod, ctx))
    .catch((e) => {
      if (e instanceof HttpError) return { status: e.status, body: { status: e.status, message: e.message } };
      throw e;
    });

/** The handler for this call: the method's own export (`export function POST`), else a router, else the default. */
const __sluurp_handler = (mod, ctx) => {
  const method = String(ctx.method).toUpperCase();
  const own = mod[method] ?? (method === "HEAD" ? mod.GET : undefined);
  if (typeof own === "function") return own(ctx);
  const d = mod.default;
  if (d && typeof d.handle === "function") return d.handle(ctx);
  if (typeof d === "function") return d(ctx);
  const has = __METHODS.filter((m) => typeof mod[m] === "function");
  if (has.length) return { status: 405, body: { message: `${method} is not answered here; ${has.join(", ")} is` } };
  throw new Error("no default export to call, and no handler for its method (export function GET, POST…)");
};

globalThis.__sluurp_context = (requestJson) => {
  const request = JSON.parse(requestJson);

  const call = (payload) => {
    const reply = JSON.parse(__sluurp_host(JSON.stringify(payload)));
    if (!reply.ok) throw reply.status && reply.status < 500 ? new HttpError(reply.status, reply.error) : new Error(reply.error);
    return reply.value;
  };

  /**
   * Send a letter through the project's mail settings: `true` if it went,
   * `false` where mail is not set up (or from a hook or a view, which may
   * not send). `ctx.link('#/grades')` is that place as a whole link.
   * `html`, when given, goes beside `text` as its alternative; `text` is
   * still what mail read as text shows, so it says everything too.
   */
  const mail =({ to, subject, text, html }) => call({ op: "mail", to, subject, text, html });
  const link = (path) => call({ op: "link", path });
  /**
   * Say that something happened: every agent that watches this event is
   * called with it (see \`events\`). And \`alert\`, for something suspicious:
   * logged, shown while developing, and an \`alert\` event.
   */
  const emit = (name, data = null) => call({ op: "emit", data: { name: String(name), data } });
  const alert = (message, details = null) => call({ op: "alert", data: { message: String(message), details, source: request.name ?? "server code" } });
  /**
   * A model's answer as JSON shaped by `schema`, or null where no model is
   * set up — so code that asks can do without one. A Standard Schema (zod,
   * Valibot, ArkType, schemaOf) gives the model its JSON Schema and checks
   * the answer: one that does not fit is asked again once, told what was
   * wrong, then refused.
   */
  const ai = (system, prompt, schema) => {
    const standard = schema?.["~standard"];
    if (!standard) return call({ op: "ai", data: { system, prompt, schema } });
    if (!standard.jsonSchema) throw new Error(`ctx.ai: this ${standard.vendor} schema cannot say its JSON Schema (Standard JSON Schema: zod 4.2 or later, or schemaOf<T>())`);
    const { $schema, ...shape } = standard.jsonSchema.output({ target: "draft-2020-12" });
    const said = (issues) => issues.map((i) => (i.path?.length ? `${i.path.map((p) => p?.key ?? p).join(".")}: ` : "") + i.message).join("; ");
    return (async () => {
      let ask = prompt;
      for (let tries = 0; ; tries++) {
        const answer = call({ op: "ai", data: { system, prompt: ask, schema: shape } });
        if (answer === null) return null;
        const checked = await standard.validate(answer);
        if (!checked.issues) return checked.value;
        if (tries) throw new Error(`ctx.ai: the model's answer does not fit: ${said(checked.issues)}`);
        ask = `${prompt}\n\nYour last answer was ${JSON.stringify(answer)}, which does not fit: ${said(checked.issues)}. Answer again.`;
      }
    })();
  };
  /** Whether a model is set up, so code can offer what needs one only where it works. */
  ai.ready = () => call({ op: "aiReady" });
  /** One turn of an agent whose tools are yours: run its `calls`, then step again with their `results`. */
  ai.step = (asked) => call({ op: "aiStep", data: asked });
  /** The models on this machine (\`files()\`), and a model's answer fitted to a schema (\`fit(text, schema)\`). */
  const models = {
    files: () => call({ op: "modelsFiles" }),
    fit: (text, schema) => call({ op: "modelsFit", data: { text, schema } }),
  };
  /** Writes as the REST API makes them for the caller: their rules, the collection's hooks, realtime, live views. */
  const rest = {
    create: (collection, data) => call({ op: "restCreate", data: { collection, data } }),
    update: (collection, id, data) => call({ op: "restUpdate", data: { collection, id, data } }),
    delete: (collection, id) => call({ op: "restDelete", data: { collection, id } }),
  };
  /** The app's \`"use server"\` functions as a model's tools: \`describe([{ path, name }])\`, \`call(path, name, input)\`. */
  const serverFunctions = {
    describe: (refs) => call({ op: "serverDescribe", data: { refs } }),
    call: (path, name, input) => call({ op: "serverCall", data: { path, name, input } }),
  };
  /** The app's sections' tools (\`tools/*.ts\`, as \`/api/mcp\` lists them): \`list()\` and \`call(name, input)\`, as the caller. */
  const tools = {
    list: () => call({ op: "toolsList" }),
    call: (name, input) => call({ op: "toolsCall", data: { name, input } }),
  };

  /**
   * The app's configuration in the environment it runs as: \`ctx.env.STRIPE_KEY\`, from its .env files,
   * the admin or the process (see config.rs); undefined where it is not set. \`ctx.env.ENVIRONMENT\` is
   * the environment's name.
   */
  const env = new Proxy({}, {
    get: (_, name) => (typeof name === "string" ? (call({ op: "env", data: { name } }) ?? undefined) : undefined),
    set: () => { throw new Error("ctx.env is read only: set values in .env files or Settings → Environment"); },
  });

  /**
   * A queue of work done later, durably, at least once: \`ctx.queue("emails").add({ to }, { delay: "10m", key: "welcome-ann" })\`.
   * Its handler is \`queues/emails.js\`. Options: delay ("30s", "10m", "2h", "1d" or ms), at (ms since
   * the epoch), priority (higher first), key (the same key twice is one task), attempts.
   */
  const queue = (name) => ({
    add: (payload, options = {}) => call({ op: "enqueue", data: { queue: name, payload, options } }),
  });

  /**
   * Workflows: \`ctx.workflow("onboarding").start(input, { key })\` starts a run of
   * \`workflows/onboarding.js\`. Inside one, \`ctx.step(name, fn)\` runs fn once per run and saves its
   * result, \`ctx.sleep(name, "1d")\` parks the run until then, and \`ctx.waitFor(name, event, { match,
   * timeout })\` parks it until that event is emitted (its data) or the timeout passes (null).
   */
  /**
   * A stream of events read by every consumer, each at its own pace: \`ctx.stream("orders").send(data, { key })\`.
   * Consumers are \`streams/<name>.js\` saying \`export const from = "orders"\`.
   */
  const stream = (name) => ({
    send: (data, options = {}) => call({ op: "stream_send", data: { stream: name, data, options } }),
  });
  const workflow = (name) => ({
    start: (input, options = {}) => call({ op: "wf_start", data: { workflow: name, input, options } }),
  });
  const run = request.body && request.body.__workflow;
  const PARK = "__sluurp_park__";
  const inRun = (what) => {
    if (!run) throw new Error(`ctx.${what} is for workflows: write it in workflows/<name>.js`);
    return run;
  };
  const step = async (name, fn) => {
    const r = inRun("step");
    if (Object.prototype.hasOwnProperty.call(r.steps, name)) return r.steps[name].value;
    const value = (await fn()) ?? null;
    call({ op: "wf_step", data: { run: r.id, name, value } });
    r.steps[name] = { value };
    return value;
  };
  const sleep = async (name, duration) => {
    const r = inRun("sleep");
    if (Object.prototype.hasOwnProperty.call(r.steps, name)) return null;
    call({ op: "wf_park", data: { run: r.id, name, delay: duration } });
    throw new Error(PARK);
  };
  const waitFor = async (name, event, options = {}) => {
    const r = inRun("waitFor");
    if (Object.prototype.hasOwnProperty.call(r.steps, name)) return r.steps[name].value;
    // Its timeout came first: null, saved, and on.
    if (r.waiting && r.waiting.name === name && r.waiting.until && r.waiting.until <= Date.now()) {
      call({ op: "wf_step", data: { run: r.id, name, value: null } });
      r.steps[name] = { value: null };
      return null;
    }
    call({ op: "wf_park", data: { run: r.id, name, event, match: options.match ?? null, timeout: options.timeout ?? null } });
    throw new Error(PARK);
  };

  // `as`: reads made as somebody else, for code run as the system — "anyone", or "caller" (who called).
  const collection = (name, { as } = {}) => {
    const who = as === "caller" ? request.auth : as === "anyone" ? "anyone" : undefined;
    return {
    list: (query = {}) => call({ op: "list", collection: name, query, as: who }),
    getOne: (id) => call({ op: "get", collection: name, id, as: who }),
    create: (data) => call({ op: "create", collection: name, data }),
    update: (id, data) => call({ op: "update", collection: name, id, data }),
    /** The row matching `match` given `set`, or one made of both: `upsert({ person, feed }, { at })`. */
    upsert: (match, set = {}) => call({ op: "upsert", collection: name, data: { match, set } }),
    delete: (id) => call({ op: "delete", collection: name, id }),
    deleteMany: (filter) => call({ op: "deleteMany", collection: name, query: { filter } }),
    count: (filter = "") => call({ op: "count", collection: name, query: { filter }, as: who }),
    /** The fields its reader may read; refused to one who may neither list nor view it. */
    fields: () => call({ op: "fields", collection: name, as: who }),
    /** Counts and totals, grouped, in SQL: `{ group: "feed" (or "a,b"), op: "count", field?, filter? }`. */
    aggregate: (query) => call({ op: "aggregate", collection: name, data: query, as: who }),
    /** The rows closest in meaning to `words` first, each with its `_score`: `{ filter, on, perPage }`. */
    near: (words, { on, ...query } = {}) => call({ op: "near", collection: name, query, data: { words: String(words), on: on ?? null }, as: who }),
    };
  };

  /**
   * Run a block of work so that all of it happens, or none of it does.
   *
   *     ctx.transaction((tx) => {
   *       const from = tx.collection("accounts").getOne(a);
   *       tx.collection("accounts").update(a, { balance: from.balance - 10 });
   *       tx.collection("accounts").update(b, { balance: to.balance + 10 });
   *     });
   *
   * Reads inside see the writes made inside, which is the point: a check
   * that cannot see what the same block just wrote is not a check.
   *
   * Throwing anywhere inside rolls the whole thing back, including a
   * rejection from a rule — so a write the caller was not allowed to make
   * takes the rest of the block with it rather than leaving half of one.
   *
   * It does not nest. A transaction inside a transaction reads as though the
   * inner one could be undone on its own, and it cannot be, so asking is an
   * error rather than a quiet no-op.
   */
  const transaction = (work) => {
    call({ op: "begin" });
    let result;
    try {
      result = work(inside);
    } catch (error) {
      call({ op: "rollback" });
      throw error;
    }
    call({ op: "commit" });
    return result;
  };

  // What the block is handed. The same collections: while a transaction is
  // open every call is already inside it, so there is nothing to thread
  // through — and nothing to forget to thread through.
  const inside = { collection, auth: request.auth, project: request.project };

  return {
    method: request.method,
    query: request.query,
    body: request.body,
    /** The body exactly as it came (JSON, a form, XML), for checking a signature over it; null for a file or none. */
    rawBody: request.raw ?? null,
    auth: request.auth,
    project: request.project,
    // A page's own URL and the segments matched out of it. Empty for
    // anything that is not answering one: a live view is mounted inside
    // whatever page is already open, and has no URL of its own.
    url: request.url ?? "",
    params: request.params ?? {},
    // The form action this page is answering, if any (see routes::act).
    action: request.action ?? null,
    // Who is asking, for an HTTP call: the address it came from.
    request: { ip: request.ip ?? null, headers: request.headers ?? {} },
    /** A project setting named for this plugin (`ctx.setting("pages.create")` in the Pages plugin), or null. */
    setting: (key) => call({ op: "setting", data: { key: String(key), plugin: String(request.name ?? "").split("/")[0] } }),
    /** A project setting of this plugin's own (`content.locales`), kept as text: run as the system. */
    setSetting: (key, value) => call({ op: "settingPut", data: { key: String(key), value: String(value), plugin: String(request.name ?? "").split("/")[0] } }),
    /** Collections themselves: `get(name)` (null when there is none) and, run as the system, `create(definition)`. */
    collections: {
      list: () => call({ op: "collectionList" }),
      get: (name) => call({ op: "collectionGet", collection: String(name) }),
      create: (definition) => call({ op: "collectionCreate", data: definition }),
      /** Run as the system: `update(name, { schema?, rules? })` and `delete(name)`. */
      update: (name, patch) => call({ op: "collectionUpdate", collection: String(name), data: patch }),
      delete: (name) => call({ op: "collectionDelete", collection: String(name) }),
    },
    /** What is wrong with a rule as written, or null when it compiles. */
    ruleError: (rule) => call({ op: "ruleError", data: { rule: String(rule ?? ""), auth: request.auth } }),
    /** Now, as Sluurp stores times (RFC 3339), and a new id as its records have. */
    now: () => call({ op: "now" }),
    newId: () => call({ op: "newId" }),
    /** A document's change log, kinds named for the plugin (`_pages`): `log(kind, id, { row, who?, reason?, action? }, keep)`, `list(kind, id)` newest first, `clear(kind, id)`. */
    documents: {
      log: (kind, id, entry, keep = 50) => call({ op: "documentLog", data: { ...entry, kind, id, keep, plugin: String(request.name ?? "").split("/")[0] } }),
      list: (kind, id) => call({ op: "documentList", data: { kind, id, plugin: String(request.name ?? "").split("/")[0] } }),
      clear: (kind, id) => call({ op: "documentClear", data: { kind, id, plugin: String(request.name ?? "").split("/")[0] } }),
    },
    /** Whether the caller passes a rule, written as a collection's are ("" is anyone); run as the system, as
     * somebody else: `ctx.rule(rule, { id, collection })`. */
    rule: (rule, as) => call({ op: "rule", data: as ? { rule: String(rule ?? ""), auth: as, as: true } : { rule: String(rule ?? ""), auth: request.auth } }),
    /** What the app's plugins export by a name (`invoiceFormat`): `list(name)` → [{ file, meta }], `call(file, name, method, args)`. */
    exports: {
      list: (name) => call({ op: "exports", data: { name: String(name) } }),
      call: (file, name, method, args = null) => call({ op: "exports", data: { file: String(file), name: String(name), method: String(method), args } }),
    },
    /** The language the caller reads (`en`, `fr`…). */
    lang: request.lang ?? "en",
    /** The app the call came to, by its name, when one claims the host. */
    appName: request.appName ?? null,
    /** Whether mail is set up, so a letter is sent at all. */
    mailReady: () => call({ op: "mailReady" }),
    /** Realtime: those watching a topic of the plugin's own told something changed (`{ to }`: one person). */
    realtime: {
      ping: (topic, about = {}, options = {}) => call({ op: "ping", data: { topic: String(topic), about, to: options.to ?? null, plugin: String(request.name ?? "").split("/")[0] } }),
      /** Said to everyone in a live room the plugin keeps (`rooms/<prefix>.ts`), from the caller. */
      emit: (topic, event, data = null) => call({ op: "roomEmit", data: { topic: String(topic), event: String(event), data } }),
      /** A message frame to these people, on every socket they have open, whatever they are looking at. */
      message: (people, message) => call({ op: "sendTo", data: { frame: "message", people, message } }),
      /** Said in a topic, to these people only, wherever they are. */
      emitTo: (people, topic, event, data = null) => call({ op: "sendTo", data: { frame: "emit", people, topic: String(topic), event: String(event), data } }),
      /** Whether somebody has the app open, anywhere. */
      online: (person) => call({ op: "online", data: { person: String(person) } }),
    },
    /** The app's own server files: `call(file, body)` runs one (`agent-tools.js`) as the caller; null when it has none. */
    app: { call: (file, body = null) => call({ op: "appCall", data: { file: String(file), body } }) },
    /** The installed plugins: `ask("payees")` runs each one's `payees.ts` (as the system; `{ asCaller: true }`, as the
     * caller), `[{ plugin, answer }]`; `call("payments",
     * "start", body)` runs that plugin's `calls/start.ts` as the caller, and answers what it answered. */
    plugins: {
      ask: (file, body = null, options = {}) => call({ op: "pluginsAsk", data: { file: String(file), body, asCaller: !!options.asCaller } }),
      call: (plugin, name, body = null) => call({ op: "pluginCall", data: { plugin: String(plugin), name: String(name), body } }),
    },
    /** A line of the answer sent now (the caller asked for `application/x-ndjson`); the returned value is the last. */
    write: (value) => call({ op: "write", data: { value } }),
    /** The file this request brought (a body not JSON or text): `{ type, size }`, or null. */
    get upload() { return call({ op: "blobUpload" }); },
    /** Files kept by Sluurp, the plugin's own: `keep(key)` the request's file, `answer(key)` to send one back. */
    blobs: {
      keep: (key) => call({ op: "blobKeep", data: { key: String(key) } }),
      size: (key) => call({ op: "blobSize", data: { key: String(key) } }),
      delete: (key) => call({ op: "blobDelete", data: { key: String(key) } }),
      answer: (key) => ({ $blob: String(key) }),
    },
    /** Whether one more for `key` stays within `count` in `seconds` (counted if so): `ctx.limit(ctx.request.ip, 20, 60)`. */
    limit: (key, count = 20, seconds = 60) => call({ op: "limit", data: { key: `${request.project}:${request.name ?? ""}:${key}`, count, seconds } }),
    collection,
    queue,
    stream,
    workflow,
    step,
    sleep,
    waitFor,
    transaction,
    mail,
    link,
    ai,
    models,
    serverFunctions,
    tools,
    rest,
    emit,
    alert,
    env,
  };
};
"#;

// ------------------------------------------------------------------ views

/// Which part of a view to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Build initial state.
    Mount,
    /// Turn state into a template.
    Render,
    /// Fold an event into state.
    Handle,
    /// Gather what a server-rendered page needs, before rendering it.
    ///
    /// The same shape as `mount` and deliberately a different name. A page is
    /// not mounted: nothing of it survives the response, there is no session
    /// and no state to fold events into. Calling it `mount` would invite
    /// somebody to keep something there.
    Load,
    /// Re-read the world, keeping whatever of the state is the reader's own.
    ///
    /// Called when a collection the view watches changes, from whatever
    /// caused it — another tab, another person, a script. The state a view
    /// holds is a mix of data and interface (which class is selected, which
    /// date), and only the view knows which half to rebuild.
    Refresh,
    /// Read the `watch` export. Not a call: it is a list, not a function.
    Watch,
}

/// One call into a view module.
#[derive(Debug, Clone)]
pub struct ViewCall {
    /// The app it is for: what its imports are found from, on Bun.
    pub app_root: Option<std::path::PathBuf>,
    pub name: String,
    pub step: Step,
    pub state: Value,
    pub event: String,
    pub payload: Value,
    pub auth: Auth,
    pub project: String,
    /// Check the `rule` export before running. Only needed when mounting:
    /// once a session exists it has already been admitted.
    pub enforce_rule: bool,
    /// The URL this is answering, for a page. A live view leaves it empty.
    pub request: Option<PageRequest>,
}

/// What a server-rendered page is answering.
#[derive(Debug, Clone, Default)]
pub struct PageRequest {
    pub url: String,
    pub params: Value,
    pub query: Value,
    /// A form action just run for this page: `{ name, ok, error, result, fields }`.
    pub action: Value,
}

/// Run one step of a view.
pub async fn call_view(db: Arc<dyn Storage>, source: String, call: ViewCall) -> Result<Value> {
    let handle = tokio::runtime::Handle::current();
    if !bun::active() {
        return Err(bun::absent());
    }
    view_on_bun(db, handle, source, call).await
}
/// What a view's module adds on Bun: its steps, by name, as an export the host reads (QuickJS's postlude put
/// them on a global, which one engine shared by every view cannot).
const VIEW_EXPORT: &str = r#"
export const __sluurp_view = {
  mount: typeof mount === "function" ? mount : null,
  load: typeof load === "function" ? load : null,
  render: typeof render === "function" ? render : null,
  handle: typeof handle === "function" ? handle : null,
  refresh: typeof refresh === "function" ? refresh : null,
  watch: typeof watch !== "undefined" ? watch : null,
};
"#;

/// One step of a view, run on Bun: as the caller (its rule asked first when mounting), with no request's file.
async fn view_on_bun(db: Arc<dyn Storage>, handle: tokio::runtime::Handle, source: String, call: ViewCall) -> Result<Value> {
    let bridge: bun::Bridge = {
        let (db, handle, auth) = (db.clone(), handle.clone(), call.auth.clone());
        let invocation = Invocation {
            params: None,
            path: None,
            ip: None,
            app_root: None,
            http: None,
            headers: None,
            name: call.name.clone(),
            method: "GET".into(),
            query: Value::Null,
            body: Value::Null,
            auth: call.auth.clone(),
            project: call.project.clone(),
            mail: None,
        };
        Arc::new(move |request: String| -> String {
            if let Some(declared) = request.strip_prefix("declare:") {
                let declarations: Declarations = serde_json::from_str(declared).unwrap_or_default();
                return match crate::webapi::blocking(|| check_access(&db, &handle, &declarations, &invocation)) {
                    Ok(()) => json!({ "ok": true, "value": null }).to_string(),
                    Err(e) => json!({ "ok": false, "status": e.status().as_u16(), "error": e.to_string() }).to_string(),
                };
            }
            // A view is given no request's file: `ctx.upload` is null here, as it is for a request without one.
            let reply = match serde_json::from_str::<Value>(&request).ok().filter(|r| r["op"] == "blobUpload") {
                Some(_) => json!({ "ok": true, "value": null }),
                None => crate::webapi::blocking(|| dispatch(&db, &handle, None, &auth, &request)),
            };
            serde_json::to_string(&reply).unwrap_or_else(|_| r#"{"ok":false,"error":"host reply could not be encoded"}"#.to_string())
        })
    };
    let step = match call.step {
        Step::Mount => "mount",
        Step::Load => "load",
        Step::Render => "render",
        Step::Handle => "handle",
        Step::Refresh => "refresh",
        Step::Watch => "watch",
    };
    let page = call.request.clone().unwrap_or_default();
    let job = json!({
        "kind": "view",
        "name": call.name,
        "appRoot": call.app_root.as_ref().map(|p| p.to_string_lossy().to_string()),
        "source": format!("{source}\n{VIEW_EXPORT}"),
        "step": step,
        "state": call.state,
        "event": call.event,
        "payload": call.payload,
        "enforceRule": call.enforce_rule,
        "request": {
            "auth": { "id": call.auth.id, "collection": call.auth.collection, "email": call.auth.email, "superuser": call.auth.superuser },
            "project": call.project,
            "url": page.url,
            "params": page.params,
            "query": page.query,
            "action": page.action,
        },
    });
    match bun::job(&db, &handle, job, bridge).await {
        Ok(text) => Ok(serde_json::from_str(&text).unwrap_or(Value::Null)),
        Err(e) => Err(match e.split_once(' ').and_then(|(s, m)| s.parse::<u16>().ok().map(|s| (s, m))) {
            Some((401, m)) => Error::Unauthorized(m.to_string()),
            Some((403, m)) => Error::Forbidden(m.to_string()),
            Some((_, m)) => Error::bad(m.to_string()),
            None => Error::bad(e),
        }),
    }
}

