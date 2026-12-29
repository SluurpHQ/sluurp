//! Agents: an app's code that watches its data and answers it, as a person
//! at another screen would — Burn's multi-agent design, on Sluurp.
//!
//! ```ts
//! // agents/tutor.ts
//! export const watch = { collection: "study_events" };
//!
//! export async function act({ change, server, ai, agent }) {
//!   if (change.action !== "create" || change.record.author === `agent:${agent}`) return;
//!   const answer = await ai("You are a tutor…", prompt, schema);   // null without a model
//!   await server.collection("study_events").create({ author: `agent:${agent}`, … });
//! }
//! ```
//!
//! Each agent subscribes, as a synced page does, to the collection it names
//! (see `sync`, `realtime`), and each record created or changed there is one
//! call to its `act`, in the functions sandbox, one at a time and in order.
//! What it writes is announced like any other write, so the people in the
//! room and the other agents see it at once: memory is rows, and an agent's
//! context is what it reads of them. The file is read again for every call,
//! so an edit takes effect at the next change.
//!
//! An agent is the app's own code, like a job: it runs with the system's
//! rights, and says who it is in what it writes. It ignores what it wrote
//! itself, or it would answer itself for ever.

use crate::api::AppState;
use crate::auth::Auth;
use crate::realtime::Action;
use serde_json::json;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// The directory an app's agents are in.
pub const DIRECTORY: &str = "agents";

/// `export const watch = { collection: "…" }` or `{ event: "…" }`, read
/// without running it.
static WATCH: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r#"export\s+const\s+watch\s*=\s*\{[^}]*\b(collection|event)\s*:\s*["']([\w.:*-]+)["']"#,
    )
    .expect("a fixed pattern")
});

/// What an agent is called for.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Watch {
    /// Each change to a collection's rows.
    Collection(String),
    /// Each event of this name (see `events`), or of every name for `*`.
    Event(String),
}

impl std::fmt::Display for Watch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Watch::Collection(c) => write!(f, "collection {c}"),
            Watch::Event(e) => write!(f, "event {e}"),
        }
    }
}

/// The agents in `dir`, and what each watches.
pub fn found(dir: &Path) -> Vec<(String, PathBuf, Watch)> {
    let Ok(read) = std::fs::read_dir(dir.join(DIRECTORY)) else {
        return Vec::new();
    };
    let mut out: Vec<(String, PathBuf, Watch)> = read
        .flatten()
        .filter_map(|entry| {
            let path = entry.path();
            let name = path.file_stem()?.to_string_lossy().to_string();
            let ext = path.extension()?.to_string_lossy().to_string();
            if !["ts", "js"].contains(&ext.as_str()) || name.ends_with(".d") {
                return None;
            }
            let source = std::fs::read_to_string(&path).ok()?;
            let caught = WATCH.captures(&source)?;
            let what = caught.get(2)?.as_str().to_string();
            let watch = match caught.get(1)?.as_str() {
                "event" => Watch::Event(what),
                _ => Watch::Collection(what),
            };
            Some((name, path, watch))
        })
        .collect();
    out.sort();
    out
}

/// Set every agent in `dir` to work in `project`.
pub fn start(state: &AppState, project: &str, dir: &Path) {
    start_for(state, project, dir, "");
}

/// The same for an app mounted at `/<app>` (`""` for the one at `/`): its
/// agents hear events said to every app, and those said to it.
pub fn start_for(state: &AppState, project: &str, dir: &Path, app: &str) {
    for (name, path, watch) in found(dir) {
        tracing::info!(agent = %name, watches = %watch, app, "agent started");
        tokio::spawn(run(
            state.clone(),
            project.to_string(),
            name,
            path,
            watch,
            app.to_string(),
        ));
    }
}

/// What an agent is called with: a change to a collection, or an event.
enum Heard {
    Change(serde_json::Value),
    Event(serde_json::Value),
}

async fn run(
    state: AppState,
    project: String,
    name: String,
    path: PathBuf,
    watch: Watch,
    app: String,
) {
    let db = match state.projects.get(&project).await {
        Ok(db) => db,
        Err(e) => return tracing::warn!(agent = %name, "no project {project}: {e}"),
    };
    crate::functions::announce_through(&db, &state.hub, &project);
    let (tx, mut heard) = tokio::sync::mpsc::unbounded_channel::<Heard>();
    let subscription = match &watch {
        Watch::Collection(collection) => {
            let (id, mut changes) =
                state
                    .hub
                    .subscribe(project.clone(), vec![collection.clone()], Auth::superuser());
            tokio::spawn(async move {
                while let Some(change) = changes.recv().await {
                    let action = match change.action {
                        Action::Create => "create",
                        Action::Update => "update",
                        Action::Delete => "delete",
                    };
                    let said = json!({ "action": action, "collection": change.collection, "record": change.record });
                    if tx.send(Heard::Change(said)).is_err() {
                        break;
                    }
                }
            });
            Some(id)
        }
        Watch::Event(wanted) => {
            let mut events = crate::events::listen();
            let (wanted, project, scope, app) = (
                wanted.clone(),
                project.clone(),
                crate::events::scope_of(&state.hub),
                app.clone(),
            );
            tokio::spawn(async move {
                loop {
                    match events.recv().await {
                        Ok(e)
                            if e.scope == scope
                                && e.project == project
                                // Said to every app, or to this one.
                                && e.app.as_deref().is_none_or(|a| a == app)
                                && (wanted == "*" || e.name == wanted) =>
                        {
                            let said = json!({ "name": e.name, "data": e.data, "depth": e.depth });
                            if tx.send(Heard::Event(said)).is_err() {
                                break;
                            }
                        }
                        Ok(_) => {}
                        Err(tokio::sync::broadcast::error::RecvError::Lagged(n)) => {
                            tracing::warn!(missed = n, "an agent fell behind and missed events");
                        }
                        Err(_) => break,
                    }
                }
            });
            None
        }
    };

    // One at a time, in the order heard.
    while let Some(said) = heard.recv().await {
        // In a swarm, the leader answers: once, not once per node that heard.
        if !crate::swarm::runs_here() {
            continue;
        }
        let body = match said {
            Heard::Change(change) => json!({ "agent": name, "change": change }),
            Heard::Event(event) => json!({ "agent": name, "event": event }),
        };
        tracing::debug!(agent = %name, "agent heard {}", if body.get("event").is_some() { "an event" } else { "a change" });
        let Ok(source) = std::fs::read_to_string(&path) else {
            break;
        };
        // Its imports of the app's other modules, read from the same directory.
        let root = path
            .parent()
            .and_then(|p| p.parent())
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let reader = |p: String| -> futures::future::BoxFuture<'_, Option<String>> {
            let at = root.join(&p);
            Box::pin(async move { std::fs::read_to_string(at).ok() })
        };
        // The call is part of the module before it is linked, so it names
        // `act` as the file does, however bundling renames it.
        let source = format!(
            "{source}\nexport default async (ctx) => act({{ change: ctx.body.change, event: ctx.body.event, server: ctx, ai: ctx.ai, mail: ctx.mail, emit: ctx.emit, alert: ctx.alert, agent: ctx.body.agent }});\n"
        );
        let file = path
            .file_name()
            .map(|f| f.to_string_lossy().to_string())
            .unwrap_or_default();
        let module =
            crate::server_link::link(&format!("{DIRECTORY}/{file}"), source, &reader).await;
        let invocation = crate::functions::Invocation {
            params: None,
            path: None,
            ip: None,
            app_root: None,
            http: None,
            headers: None,
            name: format!("{DIRECTORY}/{name}"),
            method: "POST".into(),
            query: serde_json::Value::Null,
            body,
            auth: Auth::superuser(),
            project: project.clone(),
            // A listener is where a letter is sent from: a hook says what
            // happened, and the agent that hears it writes (see `events`).
            mail: crate::functions::Mailing::of(&state.sys, None),
        };
        if let Err(e) = crate::functions::invoke(db.clone(), module, invocation).await {
            tracing::warn!(agent = %name, "{e}");
        }
    }
    if let Some(id) = subscription {
        state.hub.unsubscribe(id);
    }
}
