//! Server-rendered views that update over a live connection.
//!
//! A view is `views/<name>.js` in the app bundle:
//!
//! ```js
//! export const rule = "@request.auth.id != null";
//!
//! export function mount(ctx) {
//!   return { count: 0 };
//! }
//!
//! export function render(state, html) {
//!   return html`<button sluurp-click="bump">Clicked ${state.count} times</button>`;
//! }
//!
//! export function handle(event, payload, state, ctx) {
//!   if (event === "bump") return { ...state, count: state.count + 1 };
//!   return state;
//! }
//! ```
//!
//! State lives on the server; the browser sends events and receives patches.
//! That makes it the right shape for anything server-authoritative — a
//! register, a dashboard, a form — where the client has no business holding
//! the truth and offline editing is not wanted.
//!
//! # How the diff stays small
//!
//! `render` is handed an `html` **tagged template**, which is the whole trick.
//! JavaScript hands a tag function the literal parts and the interpolated
//! values already separated:
//!
//! ```text
//! html`<b>${name}</b> is ${age}`  ->  statics  ["<b>", "</b> is ", ""]
//!                                     dynamics [name, age]
//! ```
//!
//! The statics never change between renders, so only dynamics are compared and
//! only the ones that differ are sent. A counter ticking from 41 to 42 puts
//! three bytes on the wire, not a document — and none of it needs a template
//! parser, because the language already did the parsing.
//!
//! # What this is not
//!
//! It is not a CRDT. Two people editing the same text field will still
//! overwrite each other, because the server applies events in the order it
//! receives them. That is the correct trade for server-authoritative UI and
//! the wrong one for collaborative documents.

use crate::auth::Auth;
use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Where views live inside a bundle.
pub const DIRECTORY: &str = "views";

/// A session with no traffic for this long is discarded.
///
/// Sessions hold state the client cannot reconstruct, so they outlive a brief
/// disconnection — but not a closed tab, which never says goodbye.
pub const SESSION_IDLE: Duration = Duration::from_secs(30 * 60);

/// One render: the unchanging parts, and the values between them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Rendered {
    /// Literal parts of the template. Always one more than `dynamics`.
    #[serde(rename = "s")]
    pub statics: Vec<String>,
    /// Interpolated values, already rendered to strings.
    #[serde(rename = "d")]
    pub dynamics: Vec<String>,
}

impl Rendered {
    /// The complete document, for a first load.
    pub fn to_html(&self) -> String {
        let mut out = String::new();
        for (i, part) in self.statics.iter().enumerate() {
            out.push_str(part);
            if let Some(value) = self.dynamics.get(i) {
                out.push_str(value);
            }
        }
        out
    }

    /// What changed since `previous`.
    ///
    /// `None` when nothing did, so an event that alters no output sends
    /// nothing at all rather than an empty patch.
    pub fn diff(&self, previous: &Rendered) -> Option<Patch> {
        // Different statics mean a different template — a branch was taken —
        // so there is nothing to diff against and the whole view is replaced.
        if self.statics != previous.statics {
            return Some(Patch::Replace {
                html: self.to_html(),
            });
        }

        let changed: HashMap<usize, String> = self
            .dynamics
            .iter()
            .enumerate()
            .filter(|(i, value)| previous.dynamics.get(*i) != Some(value))
            .map(|(i, value)| (i, value.clone()))
            .collect();

        if changed.is_empty() {
            None
        } else {
            Some(Patch::Dynamics { changed })
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Patch {
    /// Only these slots differ; the client already has the statics.
    Dynamics {
        #[serde(rename = "d")]
        changed: HashMap<usize, String>,
    },
    /// The template itself changed, so send the document.
    Replace { html: String },
}

/// One connected client's view.
pub struct Session {
    pub id: String,
    pub view: String,
    pub channel: String,
    pub project: String,
    pub auth: Auth,
    /// Collections whose changes should make this session re-read.
    pub watch: Vec<String>,
    /// Opaque to the server: whatever `mount` and `handle` return.
    pub state: Value,
    /// Last render, to diff the next one against.
    pub last: Rendered,
    pub touched: Instant,
    pub patches: tokio::sync::mpsc::UnboundedSender<Patch>,
    /// Held from reading the state to storing the next one.
    ///
    /// Two events for one session can be in flight at once — a person
    /// clicking "next day" three times does not wait for the first to land —
    /// and each is handled from a snapshot. Without this, both start from the
    /// same state and the second to finish overwrites the first: the page
    /// says one day and the view is on another.
    pub turn: Arc<tokio::sync::Mutex<()>>,
    /// Handed to the event stream when the browser connects.
    ///
    /// A session is created by the mount request and attached to by a second,
    /// separate request, so the receiving end has to wait here in between.
    pub inbox: Option<tokio::sync::mpsc::UnboundedReceiver<Patch>>,
}

/// Every live session on this node.
#[derive(Default)]
pub struct Sessions {
    live: Mutex<HashMap<String, Session>>,
}

impl Sessions {
    pub fn new() -> Arc<Sessions> {
        Arc::new(Sessions::default())
    }

    pub fn insert(&self, session: Session) {
        let mut live = self.live.lock().expect("sessions");
        live.insert(session.id.clone(), session);
    }

    /// The session's turn, to hold across a snapshot and its commit.
    pub fn turn(&self, id: &str) -> Option<Arc<tokio::sync::Mutex<()>>> {
        let live = self.live.lock().expect("sessions");
        live.get(id).map(|session| session.turn.clone())
    }

    pub fn count(&self) -> usize {
        self.live.lock().expect("sessions").len()
    }

    pub fn remove(&self, id: &str) {
        self.live.lock().expect("sessions").remove(id);
    }

    /// Everything a handler needs, copied out so the lock is not held across
    /// an await — running JavaScript while holding it would serialise every
    /// session on the node behind one slow view.
    pub fn snapshot(&self, id: &str) -> Option<(String, String, String, Auth, Value, Rendered)> {
        let mut live = self.live.lock().expect("sessions");
        let session = live.get_mut(id)?;
        session.touched = Instant::now();
        Some((
            session.view.clone(),
            session.channel.clone(),
            session.project.clone(),
            session.auth.clone(),
            session.state.clone(),
            session.last.clone(),
        ))
    }

    /// Store the result of handling an event and deliver the patch.
    pub fn commit(&self, id: &str, state: Value, rendered: Rendered, patch: Option<Patch>) {
        let live = &mut *self.live.lock().expect("sessions");
        let Some(session) = live.get_mut(id) else {
            return;
        };
        session.state = state;
        session.last = rendered;
        session.touched = Instant::now();
        if let Some(patch) = patch {
            // A closed receiver means the browser went away; the stream's own
            // cleanup removes the session.
            let _ = session.patches.send(patch);
        }
    }

    /// Hand the patch stream to whoever attaches, once.
    ///
    /// Taking it means a second attach to the same session finds nothing,
    /// which is the desired behaviour: two streams would each receive half
    /// the patches and neither would render correctly.
    pub fn take_receiver(&self, id: &str) -> Option<tokio::sync::mpsc::UnboundedReceiver<Patch>> {
        let mut live = self.live.lock().expect("sessions");
        let session = live.get_mut(id)?;
        session.touched = Instant::now();
        session.inbox.take()
    }

    /// What one session follows.
    pub fn watch_list(&self, id: &str) -> Vec<String> {
        self.live
            .lock()
            .expect("sessions")
            .get(id)
            .map(|s| s.watch.clone())
            .unwrap_or_default()
    }

    /// Which sessions follow a collection in a project.
    ///
    /// Ids only: the work of re-rendering happens outside the lock, because
    /// running a view's JavaScript while holding it would put every session on
    /// the node behind one slow render.
    pub fn watching(&self, project: &str, collection: &str) -> Vec<String> {
        self.live
            .lock()
            .expect("sessions")
            .values()
            .filter(|s| s.project == project && s.watch.iter().any(|w| w == collection))
            .map(|s| s.id.clone())
            .collect()
    }

    /// Drop sessions nobody has touched in a while.
    pub fn sweep(&self) -> usize {
        let mut live = self.live.lock().expect("sessions");
        let before = live.len();
        live.retain(|_, s| s.touched.elapsed() < SESSION_IDLE);
        before - live.len()
    }
}

/// Start the periodic sweep. Without it, an abandoned tab holds its state for
/// as long as the process runs.
pub fn spawn_sweeper(sessions: Arc<Sessions>) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(60));
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let dropped = sessions.sweep();
            if dropped > 0 {
                tracing::debug!(dropped, "swept idle live sessions");
            }
        }
    });
}

/// A view file's path in a bundle, validated the same way a function's is.
pub fn bundle_path(name: &str) -> Result<String> {
    let valid = !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !valid {
        return Err(Error::NotFound(format!("view {name:?}")));
    }
    Ok(format!("{DIRECTORY}/{name}.js"))
}

/// Read a `{ s, d }` object back from JavaScript.
pub fn rendered_from(value: &Value) -> Result<Rendered> {
    let statics = value
        .get("s")
        .and_then(|v| v.as_array())
        .ok_or_else(|| Error::bad("render must return an html`` template"))?
        .iter()
        .map(|v| v.as_str().unwrap_or_default().to_string())
        .collect::<Vec<_>>();

    let dynamics = value
        .get("d")
        .and_then(|v| v.as_array())
        .map(|values| {
            values
                .iter()
                .map(|v| match v {
                    Value::String(s) => s.clone(),
                    Value::Null => String::new(),
                    other => other.to_string(),
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();

    Ok(Rendered { statics, dynamics })
}

/// The payload a freshly mounted view sends to the browser.
pub fn mount_payload(session_id: &str, rendered: &Rendered) -> Value {
    json!({
        "session": session_id,
        "html": rendered.to_html(),
        "statics": rendered.statics,
        "dynamics": rendered.dynamics,
    })
}

/// Removes a session when its event stream ends.
///
/// A closed tab never says goodbye, but its SSE connection does end, which
/// makes this the earliest reliable moment to release the state. The sweeper
/// remains as the backstop for a connection that dies without unwinding.
pub struct Attached {
    pub id: String,
    pub sessions: Arc<Sessions>,
}

impl Drop for Attached {
    fn drop(&mut self) {
        self.sessions.remove(&self.id);
    }
}
