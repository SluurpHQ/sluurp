//! Write hooks, shipped inside the app bundle.
//!
//! A file at `hooks/<collection>.js` runs on every write to that collection,
//! whatever made the write — the REST API, the dashboard, a JS endpoint or a
//! seed. Like a function it is content-addressed and versioned with the app,
//! so a rule rolls back exactly when the code that depends on it does.
//!
//! ```js
//! export async function beforeCreate({ record, db, reject }) {
//!   const held = await db.count("classes", `responsible = "${record.responsible}"`);
//!   if (held >= 2) reject(`already responsible for ${held} classes`);
//! }
//! ```
//!
//! # Why this is not an API rule
//!
//! A rule compiles to SQL and is evaluated per row, in the same query that
//! fetches or writes it. That makes it fast and impossible to bypass, and it
//! is why a rule cannot express "no more than two": the constraint is about
//! *other rows*, which the row being written knows nothing about. A hook is
//! the place for a constraint that has to count, compare across records, or
//! derive one field from another.
//!
//! # Hooks are privileged; functions are not
//!
//! A JS endpoint runs as its caller, so collection rules still apply to it. A
//! hook does the opposite: its reads bypass rules. A validation that can only
//! see the rows the caller is allowed to see cannot enforce a global
//! invariant — a teacher at capacity would look free to anyone who could not
//! list the classes they already hold. That makes a hook server-side policy
//! rather than user code, so it is worth reading like one.
//!
//! # What a hook can do
//!
//! * `reject(message)` refuses the write with a 403 and that message.
//! * Returning an object replaces the record, so a hook can normalise a value
//!   or derive a field rather than only refusing.
//! * `candidates` answers the picker: the same rule, in the form a UI needs,
//!   written once. Without it a constraint is enforced only on save, and a
//!   user finds out what they may do by being told no.
//!
//! # Atomicity
//!
//! A hook runs before the write, not inside its transaction, so a check and
//! the write it guards are not one atomic step. Two writes arriving in the
//! same instant can both see a count of one. Within a process they cannot:
//! writes to a hooked collection are serialised. Across a swarm they can, and
//! a constraint that must hold absolutely wants a unique index as well — a
//! hook gives a good message, an index gives a guarantee.

use crate::auth::Auth;
use crate::error::{Error, Result};
use crate::storage::{Record, Storage};
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::Mutex as AsyncMutex;

/// Where hooks live inside a bundle.
pub const DIRECTORY: &str = "hooks";

/// Which write is happening.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Event {
    BeforeCreate,
    BeforeUpdate,
    BeforeDelete,
}

impl Event {
    /// The export this event calls.
    fn export(self) -> &'static str {
        match self {
            Event::BeforeCreate => "beforeCreate",
            Event::BeforeUpdate => "beforeUpdate",
            Event::BeforeDelete => "beforeDelete",
        }
    }
}

/// A bundle path for a collection's hook.
///
/// The name comes from a URL, so anything that is not a plain collection name
/// is refused rather than allowed to reach other files in the bundle.
pub fn bundle_path(collection: &str) -> Option<String> {
    let valid = !collection.is_empty()
        && collection.len() <= 64
        && collection
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    valid.then(|| format!("{DIRECTORY}/{collection}.js"))
}

/// What a hook decided.
#[derive(Debug, Default)]
pub struct Decision {
    /// The record to write, if the hook replaced it.
    pub record: Option<Record>,
    /// What to say once the write has gone through (see `events`).
    pub after: Vec<crate::events::After>,
}

/// Everything a hook is told about the write it is guarding.
#[derive(Debug, Clone)]
pub struct Context {
    pub collection: String,
    pub event: Event,
    pub record: Record,
    pub previous: Option<Record>,
    pub auth: Auth,
    /// The app the write came through: what the hook's imports are found from, on Bun.
    pub app_root: Option<std::path::PathBuf>,
}

/// Serialises writes to one collection, so a count and the write it guards
/// cannot interleave within this process.
fn gate(project: &str, collection: &str) -> Arc<AsyncMutex<()>> {
    static GATES: OnceLock<Mutex<HashMap<String, Arc<AsyncMutex<()>>>>> = OnceLock::new();
    let gates = GATES.get_or_init(|| Mutex::new(HashMap::new()));
    let key = format!("{project}/{collection}");
    let mut map = gates.lock().expect("hook gate map is not poisoned");
    map.entry(key)
        .or_insert_with(|| Arc::new(AsyncMutex::new(())))
        .clone()
}

/// Take the write lock for a collection.
pub async fn hold(project: &str, collection: &str) -> tokio::sync::OwnedMutexGuard<()> {
    gate(project, collection).lock_owned().await
}

/// Run a hook for one write.
pub async fn run(db: Arc<dyn Storage>, source: String, context: Context) -> Result<Decision> {
    let handle = tokio::runtime::Handle::current();
    let collection = context.collection.clone();
    let kept = crate::dev::HOT_SERVED
        .load(std::sync::atomic::Ordering::Relaxed)
        .then(|| source.clone());
    let export = context.event.export();
    let argument = json!({
        "collection": context.collection,
        "event": export,
        "record": context.record,
        "previous": context.previous,
        "auth": describe_auth(&context.auth),
    });
    if !crate::functions::bun::active() {
        return Err(crate::functions::bun::absent());
    }
    let said = on_bun(&db, &handle, &source, &context.collection, export, argument, context.app_root.as_deref()).await;
    let result = (|| {
        let mut after = Vec::new();
        let value = match from_bun(said, &context.collection, &mut after) {
            Ok(value) => value,
            Err(e) => {
                // Refused, or broken: nothing it meant to say about the write
                // is true, but an alert is exactly what a refusal may leave.
                if let Some((hub, project)) = crate::functions::announcer_of(&db) {
                    for a in after {
                        if matches!(a, crate::events::After::Alert { .. }) {
                            a.say(
                                crate::events::scope_of(&hub),
                                &project,
                                &format!("hooks/{}", context.collection),
                            );
                        }
                    }
                }
                return Err(e);
            }
        };
        // Absent export, or a hook that returned nothing, means "no opinion".
        let record = match value {
            Some(Value::Object(map)) => Some(map.into_iter().collect()),
            _ => None,
        };
        Ok(Decision { record, after })
    })();
    // A hook that threw, not one that refused: `reject` is the hook doing
    // its work, and is the writer's to hear, not a failure to report.
    if let (Err(e), Some(source)) = (&result, kept)
        && !matches!(e, Error::Forbidden(_) | Error::Conflict(_))
    {
        crate::functions::tell(
            "hook",
            &format!("hooks/{collection}"),
            &source,
            &e.to_string(),
        );
    }
    result
}

/// Ask a hook which rows may be chosen for a relation field.
pub async fn candidates(
    db: Arc<dyn Storage>,
    source: String,
    collection: String,
    field: String,
    term: String,
    auth: Auth,
    app_root: Option<std::path::PathBuf>,
) -> Result<Option<Value>> {
    let handle = tokio::runtime::Handle::current();
    let argument = json!({
        "collection": collection,
        "field": field,
        "term": term,
        "auth": describe_auth(&auth),
    });
    if !crate::functions::bun::active() {
        return Err(crate::functions::bun::absent());
    }
    let said = on_bun(&db, &handle, &source, &collection, "candidates", argument, app_root.as_deref()).await;
    from_bun(said, &collection, &mut Vec::new())
}

/// One export of a hook run on Bun: its reads as the system's, as a hook's are (see the note at the top).
async fn on_bun(db: &Arc<dyn Storage>, handle: &tokio::runtime::Handle, source: &str, collection: &str, export: &str, argument: Value, app_root: Option<&std::path::Path>) -> std::result::Result<String, String> {
    let bridge: crate::functions::bun::Bridge = {
        let (db, handle) = (db.clone(), handle.clone());
        Arc::new(move |request: String| {
            let reply = crate::webapi::blocking(|| crate::functions::dispatch(&db, &handle, None, &Auth::superuser(), &request));
            serde_json::to_string(&reply).unwrap_or_else(|_| r#"{"ok":false,"error":"host reply could not be encoded"}"#.to_string())
        })
    };
    let job = json!({ "kind": "hook", "name": format!("hooks/{collection}"), "appRoot": app_root.map(|p| p.to_string_lossy().to_string()), "source": source, "export": export, "argument": argument });
    crate::functions::bun::job(db, handle, job, bridge).await
}

/// What a hook on Bun said, as QuickJS's would be read: its value (none when it has no such export) and what it
/// queued to say; a `reject` a refusal, anything else thrown a failure.
fn from_bun(said: std::result::Result<String, String>, collection: &str, after: &mut Vec<crate::events::After>) -> Result<Option<Value>> {
    let said: Value = match said {
        Ok(text) => serde_json::from_str(&text).unwrap_or(Value::Null),
        Err(e) => return Err(Error::bad(format!("{collection} hook failed: {e}"))),
    };
    if let Some(Value::Array(items)) = said.get("after") {
        after.extend(items.iter().filter_map(crate::events::After::from_json));
    }
    if let Some(thrown) = said.get("thrown").and_then(Value::as_str) {
        return Err(match thrown.strip_prefix(REFUSAL_PREFIX) {
            Some(message) => match (message.strip_prefix("{409}"), message.strip_prefix("{400}")) {
                (Some(m), _) => Error::Conflict(m.trim().to_string()),
                // What does not fit the collection's `input` shape: the writer's to fix.
                (_, Some(m)) => Error::bad(m.trim().to_string()),
                _ => Error::Forbidden(message.trim().to_string()),
            },
            None => Error::bad(format!("{collection} hook failed: {thrown}")),
        });
    }
    Ok(match said.get("value") {
        None | Some(Value::Null) => None,
        Some(v) => Some(v.clone()),
    })
}

fn describe_auth(auth: &Auth) -> Value {
    json!({
        "id": auth.id,
        "collection": auth.collection,
        "email": auth.email,
        "superuser": auth.superuser,
    })
}

/// Marks a message thrown by `reject`, so the host can tell it from a bug.
const REFUSAL_PREFIX: &str = "sluurp:reject:";

/// Injected ahead of the hook module.
pub const PRELUDE: &str = r#"
globalThis.__sluurp_hook_context = (argumentJson) => {
  const input = JSON.parse(argumentJson);

  const call = (payload) => {
    const reply = JSON.parse(__sluurp_host(JSON.stringify(payload)));
    if (!reply.ok) throw new Error(reply.error);
    return reply.value;
  };

  // Reads here are not subject to collection rules: a hook enforces policy,
  // so it has to see every row the policy is about.
  //
  // These are synchronous: the host call blocks. `await` in front of one is
  // harmless and reads better beside code that does await, but the result is
  // a value, not a promise, so `.then` and `.catch` are not available.
  const db = {
    count: (collection, filter = "") => call({ op: "count", collection, query: { filter } }),
    list: (collection, query = {}) => call({ op: "list", collection, query }),
    first: (collection, query = {}) => {
      const page = call({ op: "list", collection, query: { ...query, perPage: 1 } });
      return page.items.length ? page.items[0] : null;
    },
    get: (collection, id) => call({ op: "get", collection, id }),
  };

  /**
   * Run a block so that all of it happens or none of it does.
   *
   * For a hook this closes the gap the module header warns about: a count and
   * the write it guards stop being two steps another writer can get between.
   * `BEGIN IMMEDIATE` takes the write lock up front, so a second node
   * counting the same rows waits rather than races.
   */
  const transaction = (work) => {
    call({ op: "begin" });
    let result;
    try {
      result = work({ db });
    } catch (error) {
      call({ op: "rollback" });
      throw error;
    }
    call({ op: "commit" });
    return result;
  };

  // Refusing is not throwing: the prefix is what lets the host answer with a
  // 403 and this message, rather than reporting a broken hook.
  // A status other than 403 (409: taken meanwhile) goes before the message as {409}.
  const reject = (message, status) => {
    const tag = status && status !== 403 ? "{" + status + "}" : "";
    throw new Error("sluurp:reject:" + tag + (message ?? "not allowed"));
  };

  // Whether the writer passes a rule, as the collections' rules are read.
  const rule = (text) => call({ op: "rule", data: { rule: String(text), as: true, auth: input.auth } });

  // Said once the write has gone through (see `events`): a refused write
  // says nothing but its alerts.
  globalThis.__sluurp_after = [];
  const emit = (name, data = null) => {
    globalThis.__sluurp_after.push({ kind: "emit", name: String(name), data });
  };
  const alert = (message, details = null) => {
    globalThis.__sluurp_after.push({ kind: "alert", message: String(message), details });
  };

  return {
    collection: input.collection,
    event: input.event,
    record: input.record,
    previous: input.previous,
    auth: input.auth,
    field: input.field,
    term: input.term,
    db,
    reject,
    rule,
    transaction,
    emit,
    alert,
  };
};
"#;
