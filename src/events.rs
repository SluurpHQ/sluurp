//! Events: something that happened, said by name, heard by whoever listens.
//!
//! ```ts
//! // hooks/orders.ts — says it, once the write has gone through
//! export function beforeUpdate({ record, previous, emit, alert }) {
//!   const order = { ...previous, ...record };           // `record` is only what changes
//!   if (order.paid && !previous.paid) emit("order.paid", { id: order.id, total: order.total });
//!   if (String(record.note ?? "").includes("<script")) alert("A script in an order's note", { id: record.id });
//!   return record;
//! }
//!
//! // agents/receipts.ts — hears it, and does something about it
//! export const watch = { event: "order.paid" };
//! export async function act({ event, server, mail }) {
//!   const order = server.collection("orders").getOne(event.data.id);
//!   mail({ to: order.email, subject: "Thank you", text: `Paid: ${order.total}` });
//!   server.emit("receipt.sent", { order: order.id });   // and others may hear that
//! }
//! ```
//!
//! Any server code may `emit(name, data)` — a function, a job, an agent, a
//! hook — and an agent that watches `{ event: name }` is called for each,
//! in order, in the functions sandbox. What a listener emits is heard by
//! other listeners in turn; a chain deeper than [`DEPTH_LIMIT`] is refused,
//! so a loop fails loudly rather than running for ever.
//!
//! A hook's events wait for its write: said only once the write has gone
//! through, and not at all if it was refused or failed — except an
//! `alert`, which is exactly what a refused write may want to leave behind.
//!
//! `alert(message, details)` is an event too, named `alert`, and more: it is
//! logged as a warning and shown in the dev server's problem counter, so a
//! suspicious write is seen whether or not anybody listens yet.
//!
//! Nothing is stored: an event is heard by the listeners running when it is
//! said, in the process that says it.

use serde_json::Value;
use std::cell::Cell;
use std::sync::LazyLock;
use tokio::sync::broadcast;

/// How deep listeners may emit into listeners.
pub const DEPTH_LIMIT: u8 = 8;

/// One event, as listeners hear it.
#[derive(Debug, Clone)]
pub struct Event {
    /// The server it was said in (see `scope_of`): two in one process —
    /// tests, a desktop app beside a dev server — do not hear each other's.
    pub scope: usize,
    pub project: String,
    /// The app it is for — a mounted one's name, `""` for the one at `/` —
    /// or every app when `None`.
    pub app: Option<String>,
    pub name: String,
    pub data: Value,
    /// How many listeners deep it was said: 0 from a request, a job or a
    /// hook; one more for each listener that says another.
    pub depth: u8,
}

static BUS: LazyLock<broadcast::Sender<Event>> = LazyLock::new(|| broadcast::channel(1024).0);

thread_local! {
    /// The depth of the event the script running on this thread was called
    /// for, if it was (see `agents`).
    static DEPTH: Cell<u8> = const { Cell::new(0) };
}

/// Which server a hub belongs to, for an event's `scope`.
pub fn scope_of(hub: &std::sync::Arc<crate::realtime::Hub>) -> usize {
    std::sync::Arc::as_ptr(hub) as usize
}

/// Run `f` as a listener for an event of `depth`: what it emits is one deeper.
pub fn within<T>(depth: u8, f: impl FnOnce() -> T) -> T {
    let before = DEPTH.with(|d| d.replace(depth.saturating_add(1)));
    let out = f();
    DEPTH.with(|d| d.set(before));
    out
}

/// Whether a name is one an event may have: `order.paid`, `user:signed-in`.
pub fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._:-".contains(c))
}

/// Say that `name` happened, with `data`, to `project`'s listeners.
pub fn emit(scope: usize, project: &str, name: &str, data: Value) -> crate::error::Result<()> {
    emit_to(scope, project, None, name, data)
}

/// The same, to one app's listeners (`Some("")` the app at `/`), or all.
pub fn emit_to(
    scope: usize,
    project: &str,
    app: Option<&str>,
    name: &str,
    data: Value,
) -> crate::error::Result<()> {
    if !valid_name(name) {
        return Err(crate::error::Error::bad(format!(
            "{name:?} is not an event's name: letters, digits and . _ : -"
        )));
    }
    let depth = DEPTH.with(|d| d.get());
    if depth > DEPTH_LIMIT {
        return Err(crate::error::Error::bad(format!(
            "{name}: events emitted inside listeners more than {DEPTH_LIMIT} deep — a loop?"
        )));
    }
    // Nobody listening is not an error: an event is said, not delivered.
    let _ = BUS.send(Event {
        scope,
        project: project.to_string(),
        app: app.map(str::to_string),
        name: name.to_string(),
        data,
        depth,
    });
    Ok(())
}

/// Something suspicious, said loudly: logged, shown to the dev server's
/// open pages, and an `alert` event for whoever listens.
pub fn alert(scope: usize, project: &str, source: &str, message: &str, details: Value) {
    tracing::warn!(project, source, details = %details, "alert: {message}");
    crate::dev::problem(crate::dev::Problem {
        origin: "alert".into(),
        message: format!("{source}: {message}"),
        file: None,
        path: None,
        line: 0,
        column: 0,
        fatal: false,
    });
    let _ = emit(
        scope,
        project,
        "alert",
        serde_json::json!({ "message": message, "source": source, "details": details }),
    );
}

/// Hear every event from now on (see `agents`).
pub fn listen() -> broadcast::Receiver<Event> {
    BUS.subscribe()
}

/// A payload from outside, as JSON whatever it came as: JSON itself,
/// MessagePack or CBOR decoded, and any other bytes as `{ "bytes": base64 }`.
/// `kind` is a Content-Type (`application/msgpack`), or empty to tell by
/// the first byte — what a datagram, which has no header, needs.
pub fn decode(kind: &str, bytes: &[u8]) -> Value {
    use base64::Engine;
    let kind = kind
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let as_json = || serde_json::from_slice::<Value>(bytes).ok();
    // Each binary form only when it reads every byte: a CBOR map's first
    // byte is also a short MessagePack string, and the other way round.
    let as_msgpack = || {
        use serde::Deserialize;
        let mut de = rmp_serde::Deserializer::new(std::io::Cursor::new(bytes));
        let v = Value::deserialize(&mut de).ok()?;
        (de.get_ref().position() as usize == bytes.len()).then_some(v)
    };
    let as_cbor = || {
        let mut cursor = std::io::Cursor::new(bytes);
        let v: Value = ciborium::de::from_reader(&mut cursor).ok()?;
        (cursor.position() as usize == bytes.len()).then_some(v)
    };
    let found = match kind.as_str() {
        "application/json" | "text/json" => as_json(),
        "application/msgpack" | "application/x-msgpack" | "application/vnd.msgpack" => as_msgpack(),
        "application/cbor" => as_cbor(),
        "" => match bytes.first() {
            None => Some(Value::Null),
            // JSON begins with text; anything else is tried as each binary form.
            Some(b) if b"{[\"tfn-0123456789 \t\r\n".contains(b) => as_json(),
            Some(_) => as_msgpack().or_else(as_cbor),
        },
        _ => None,
    };
    found.unwrap_or_else(
        || serde_json::json!({ "bytes": base64::engine::general_purpose::STANDARD.encode(bytes) }),
    )
}

/// Where `serve --events` said to listen, taken up by the server as it starts.
static UDP: std::sync::OnceLock<std::net::SocketAddr> = std::sync::OnceLock::new();

/// The address `sluurp serve --events` listens on when it is given none, and
/// `sluurp emit` sends to.
pub const DEFAULT_UDP: &str = "127.0.0.1:9900";

/// Ask the server about to start to listen for events at `addr`.
pub fn listen_on(addr: std::net::SocketAddr) {
    let _ = UDP.set(addr);
}

/// Start listening, once, if asked to (see `listen_on`).
pub fn start_listening(hub: &std::sync::Arc<crate::realtime::Hub>) {
    static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    if let Some(addr) = UDP.get()
        && !STARTED.swap(true, std::sync::atomic::Ordering::SeqCst)
    {
        tokio::spawn(listen_udp(*addr, hub.clone()));
    }
}

/// Listen for events on a UDP address: each datagram one event, a map of
/// `name`, `data` and, to reach one app only, `app` — in JSON, MessagePack or
/// CBOR, told apart by its first byte. Said to the default project.
///
/// UDP because it is the one thing every system and every language can send
/// without a connection or a library: a shell with `ncat -u`, a sensor, a
/// script, another program. Bound to the loopback by default: whoever can
/// send to it can say anything, so it is for this machine's programs.
pub async fn listen_udp(addr: std::net::SocketAddr, hub: std::sync::Arc<crate::realtime::Hub>) {
    let socket = match tokio::net::UdpSocket::bind(addr).await {
        Ok(s) => s,
        Err(e) => return tracing::warn!(%addr, "events not listened for: {e}"),
    };
    tracing::info!(%addr, "listening for events over UDP");
    let scope = scope_of(&hub);
    let mut buffer = vec![0u8; 64 * 1024];
    loop {
        let Ok((n, from)) = socket.recv_from(&mut buffer).await else {
            continue;
        };
        let said = decode("", &buffer[..n]);
        let Some(name) = said.get("name").and_then(|v| v.as_str()) else {
            tracing::warn!(%from, "an event without a name: {said}");
            continue;
        };
        let app = said.get("app").and_then(|v| v.as_str());
        let data = said.get("data").cloned().unwrap_or(Value::Null);
        if let Err(e) = emit_to(scope, crate::projects::DEFAULT_PROJECT, app, name, data) {
            tracing::warn!(%from, "{e}");
        }
    }
}

/// What a hook asked to be said once its write has gone through.
#[derive(Debug, Clone)]
pub enum After {
    Emit { name: String, data: Value },
    Alert { message: String, details: Value },
}

impl After {
    /// Read from what the hook's script queued: `{ kind, … }` each.
    pub fn from_json(v: &Value) -> Option<After> {
        match v["kind"].as_str()? {
            "emit" => Some(After::Emit {
                name: v["name"].as_str()?.to_string(),
                data: v["data"].clone(),
            }),
            "alert" => Some(After::Alert {
                message: v["message"].as_str()?.to_string(),
                details: v["details"].clone(),
            }),
            _ => None,
        }
    }

    pub fn say(self, scope: usize, project: &str, source: &str) {
        match self {
            After::Emit { name, data } => {
                if let Err(e) = emit(scope, project, &name, data) {
                    tracing::warn!(source, "{e}");
                }
            }
            After::Alert { message, details } => alert(scope, project, source, &message, details),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn events_are_heard_and_a_chain_has_an_end() {
        let mut heard = listen();
        emit(1, "p", "order.paid", serde_json::json!({ "id": 1 })).unwrap();
        let got = heard.try_recv().unwrap();
        assert_eq!((got.name.as_str(), got.depth), ("order.paid", 0));
        assert!(emit(1, "p", "no spaces", Value::Null).is_err());
        // A listener's events are one deeper; past the limit, refused.
        within(3, || {
            emit(1, "p", "receipt.sent", Value::Null).unwrap();
        });
        assert_eq!(heard.try_recv().unwrap().depth, 4);
        within(DEPTH_LIMIT, || {
            assert!(emit(1, "p", "again", Value::Null).is_err())
        });
    }

    #[test]
    fn what_comes_from_outside_is_json() {
        let v = serde_json::json!({ "name": "door.opened", "data": { "door": 3, "at": 1.5 } });
        assert_eq!(decode("application/json", v.to_string().as_bytes()), v);
        assert_eq!(decode("", v.to_string().as_bytes()), v);
        let packed = rmp_serde::to_vec_named(&v).unwrap();
        assert_eq!(decode("application/msgpack", &packed), v);
        assert_eq!(decode("", &packed), v);
        let mut cbor = Vec::new();
        ciborium::ser::into_writer(&v, &mut cbor).unwrap();
        assert_eq!(decode("application/cbor", &cbor), v);
        assert_eq!(decode("", &cbor), v);
        assert_eq!(
            decode("image/png", &[1, 2, 3]),
            serde_json::json!({ "bytes": "AQID" })
        );
    }
}
