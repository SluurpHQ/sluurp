//! Streams: events kept in order, read by as many consumers as want them, each at its own pace.
//!
//! ```js
//! // anywhere in server code
//! ctx.stream("orders").send({ id: order.id, total: order.total }, { key: order.id });
//!
//! // streams/invoicing.js — one consumer of the stream
//! export const from = "orders";   // the stream it reads
//! export const batch = 100;       // events at a time, at most (default 50)
//! export const start = "earliest"; // a new consumer reads from the beginning (default: only new events)
//! export default async function (ctx) {
//!   for (const e of ctx.body.events) { … e.seq, e.data, e.at … }
//! }
//! ```
//!
//! Where a queue's task is done once by one worker, a stream's event is read by every consumer: an
//! order sent once is invoiced by one consumer, counted by another and mailed by a third, each keeping
//! its own place. This is the design of PgQ, in SQLite:
//!
//! - **An append-only log.** Events are written once and never changed: `_stream_events`, numbered in
//!   order (`seq`). A key names an event, so sending it twice keeps one.
//! - **A cursor per consumer.** `_stream_cursors` holds how far each consumer has read. A consumer is
//!   handed the events after its cursor, a batch at a time, and its cursor moves past them only when it
//!   has handled them all: a consumer that fails reads the same batch again.
//! - **No ticks.** PgQ cuts its log into batches with ticks because concurrent transactions commit out
//!   of order. SQLite has one writer: numbers are given out and made visible in the same order, so a
//!   cursor never passes an event that was still being written.
//! - **Retries, then dead letters.** A batch that throws is tried again after 2ⁿ seconds; after its
//!   attempts (default 5) its events are put aside as dead tasks of the queue `stream:<consumer>` (see
//!   `tasks`) and the consumer moves on. Retrying one runs the consumer again with that event.
//! - **Rotation.** Events every consumer has read, older than the stream's retention (7 days), are
//!   removed.
//!
//! In a swarm, events and cursors are records in the log like any other; the leader runs the consumers.

use crate::error::{Error, Result};
use crate::storage::Storage;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub const EVENTS: &str = "_stream_events";
pub const CURSORS: &str = "_stream_cursors";
/// Where an app's consumers live.
pub const STREAMS: &str = "streams/";
/// The queue a consumer's dead letters are tasks of.
pub const DEAD_PREFIX: &str = "stream:";
const KEEP_MS: i64 = 7 * 24 * 3600 * 1000;

pub fn collections() -> Vec<(&'static str, Value, Value, Value)> {
    vec![
        (
            EVENTS,
            json!([
                { "name": "stream", "type": "text", "required": true },
                { "name": "seq", "type": "number", "required": true },
                { "name": "key", "type": "text" },
                { "name": "data", "type": "json" },
                { "name": "at", "type": "number" }
            ]),
            json!([
                { "name": "order", "fields": ["stream", "seq"], "unique": true },
                { "name": "once", "fields": ["stream", "key"], "unique": true }
            ]),
            json!({}),
        ),
        (
            CURSORS,
            json!([
                { "name": "stream", "type": "text", "required": true },
                { "name": "consumer", "type": "text", "required": true },
                { "name": "position", "type": "number" },
                { "name": "attempt", "type": "number" },
                { "name": "retry_at", "type": "number" },
                { "name": "error", "type": "text" },
                { "name": "read_at", "type": "number" }
            ]),
            json!([{ "name": "consumer", "fields": ["stream", "consumer"], "unique": true }]),
            json!({}),
        ),
    ]
}

fn events() -> String {
    crate::schema::table_name_for(EVENTS)
}
fn cursors() -> String {
    crate::schema::table_name_for(CURSORS)
}
fn stamp() -> String {
    time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339).unwrap_or_default()
}
fn new_id() -> String {
    crate::sys::Ids::new_id(&crate::sys::RandomIds)
}

/// An event appended: the next number of its stream. With a key the stream has, the event there is
/// answered and nothing is added.
pub async fn send(db: &dyn Storage, stream: &str, data: Value, options: &Value) -> Result<Value> {
    if stream.is_empty() || stream.len() > 100 {
        return Err(Error::bad("a stream's name is 1 to 100 characters"));
    }
    let id = new_id();
    let key = options.get("key").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| id.clone());
    let t = events();
    let rows = db
        .sql_rows(
            &format!(
                "INSERT INTO \"{t}\" (id, created_at, updated_at, stream, seq, key, data, at) \
                 VALUES (?1, ?2, ?2, ?3, (SELECT COALESCE(MAX(seq), 0) + 1 FROM \"{t}\" WHERE stream = ?3), ?4, ?5, ?6) \
                 ON CONFLICT (stream, key) DO NOTHING RETURNING id, stream, seq, key, at"
            ),
            vec![json!(id), json!(stamp()), json!(stream), json!(key), json!(data.to_string()), json!(crate::tasks::now_ms())],
        )
        .await?;
    if let Some(row) = rows.into_iter().next() {
        crate::tasks::wake();
        return Ok(Value::Object(row));
    }
    let there = db.sql_rows(&format!("SELECT id, stream, seq, key, at FROM \"{t}\" WHERE stream = ?1 AND key = ?2"), vec![json!(stream), json!(key)]).await?;
    there.into_iter().next().map(Value::Object).ok_or_else(|| Error::Other(anyhow::anyhow!("the event was neither sent nor found")))
}

/// A consumer's cursor, made where it starts: after the newest event, or at the beginning.
async fn cursor(db: &dyn Storage, stream: &str, consumer: &str, earliest: bool) -> Result<serde_json::Map<String, Value>> {
    let c = cursors();
    let found = db.sql_rows(&format!("SELECT * FROM \"{c}\" WHERE stream = ?1 AND consumer = ?2"), vec![json!(stream), json!(consumer)]).await?;
    if let Some(row) = found.into_iter().next() {
        return Ok(row);
    }
    let start = if earliest { "0".to_string() } else { format!("(SELECT COALESCE(MAX(seq), 0) FROM \"{}\" WHERE stream = ?3)", events()) };
    db.sql_batch(vec![(
        format!("INSERT INTO \"{c}\" (id, created_at, updated_at, stream, consumer, position, attempt, retry_at) VALUES (?1, ?2, ?2, ?3, ?4, {start}, 0, 0) ON CONFLICT (stream, consumer) DO NOTHING"),
        vec![json!(new_id()), json!(stamp()), json!(stream), json!(consumer)],
    )])
    .await?;
    let made = db.sql_rows(&format!("SELECT * FROM \"{c}\" WHERE stream = ?1 AND consumer = ?2"), vec![json!(stream), json!(consumer)]).await?;
    made.into_iter().next().ok_or_else(|| Error::Other(anyhow::anyhow!("no cursor for {consumer}")))
}

/// The next batch for a consumer, if it has one due: its events after its cursor.
pub async fn next_batch(db: &dyn Storage, stream: &str, consumer: &str, size: usize, earliest: bool) -> Result<Option<(Vec<Value>, i64)>> {
    let cur = cursor(db, stream, consumer, earliest).await?;
    if cur.get("retry_at").and_then(Value::as_f64).unwrap_or(0.0) as i64 > crate::tasks::now_ms() {
        return Ok(None);
    }
    let position = cur.get("position").and_then(Value::as_f64).unwrap_or(0.0) as i64;
    let rows = db
        .sql_rows(
            &format!("SELECT seq, key, data, at FROM \"{}\" WHERE stream = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3", events()),
            vec![json!(stream), json!(position), json!(size as i64)],
        )
        .await?;
    if rows.is_empty() {
        return Ok(None);
    }
    let attempt = cur.get("attempt").and_then(Value::as_f64).unwrap_or(0.0) as i64 + 1;
    let batch = rows
        .into_iter()
        .map(|r| {
            let data: Value = r.get("data").and_then(Value::as_str).and_then(|s| serde_json::from_str(s).ok()).unwrap_or(Value::Null);
            json!({ "seq": r.get("seq"), "key": r.get("key"), "data": data, "at": r.get("at") })
        })
        .collect();
    Ok(Some((batch, attempt)))
}

/// A batch handled: the cursor past it.
pub async fn advance(db: &dyn Storage, stream: &str, consumer: &str, to: i64) -> Result<()> {
    db.sql_batch(vec![(
        format!("UPDATE \"{}\" SET position = MAX(position, ?1), attempt = 0, retry_at = 0, error = NULL, read_at = ?2, updated_at = ?3 WHERE stream = ?4 AND consumer = ?5", cursors()),
        vec![json!(to), json!(crate::tasks::now_ms()), json!(stamp()), json!(stream), json!(consumer)],
    )])
    .await?;
    Ok(())
}

/// A batch failed: tried again after 2ⁿ seconds; out of attempts, its events become dead tasks of
/// `stream:<consumer>` and the cursor moves past them.
pub async fn failed(db: &dyn Storage, stream: &str, consumer: &str, batch: &[Value], attempt: i64, attempts: i64, error: &str) -> Result<()> {
    let error: String = error.chars().take(2000).collect();
    if attempt < attempts {
        let wait = (1000i64 << attempt.min(6)).min(60_000);
        db.sql_batch(vec![(
            format!("UPDATE \"{}\" SET attempt = ?1, retry_at = ?2, error = ?3, updated_at = ?4 WHERE stream = ?5 AND consumer = ?6", cursors()),
            vec![json!(attempt), json!(crate::tasks::now_ms() + wait), json!(error), json!(stamp()), json!(stream), json!(consumer)],
        )])
        .await?;
        return Ok(());
    }
    for e in batch {
        let seq = e.get("seq").and_then(Value::as_f64).unwrap_or(0.0) as i64;
        let mut letter = e.clone();
        letter["stream"] = json!(stream);
        // Added dead, in one statement: never pending, so never claimed before it is put aside.
        crate::tasks::add(db, &format!("{DEAD_PREFIX}{consumer}"), letter, &json!({ "key": format!("{stream}:{seq}"), "dead": true, "error": error, "attempts": attempts })).await?;
    }
    let last = batch.last().and_then(|e| e.get("seq")).and_then(Value::as_f64).unwrap_or(0.0) as i64;
    advance(db, stream, consumer, last).await
}

/// Events every consumer of their stream has read, older than the retention, removed.
pub async fn rotate(db: &dyn Storage) -> Result<usize> {
    let (t, c) = (events(), cursors());
    let changed = db
        .sql_batch(vec![(
            format!(
                "DELETE FROM \"{t}\" WHERE at < ?1 AND seq <= COALESCE((SELECT MIN(position) FROM \"{c}\" WHERE \"{c}\".stream = \"{t}\".stream), seq)"
            ),
            vec![json!(crate::tasks::now_ms() - KEEP_MS)],
        )])
        .await?;
    Ok(changed.first().copied().unwrap_or(0))
}

/// Each stream: its newest number, how many events are kept, and each consumer's place and lag.
pub async fn stats(db: &dyn Storage) -> Result<Value> {
    let (t, c) = (events(), cursors());
    let streams = db.sql_rows(&format!("SELECT stream, MAX(seq) AS head, COUNT(*) AS kept, MAX(at) AS last_at FROM \"{t}\" GROUP BY stream"), vec![]).await?;
    let consumers = db.sql_rows(&format!("SELECT stream, consumer, position, attempt, retry_at, error, read_at FROM \"{c}\" ORDER BY stream, consumer"), vec![]).await?;
    let mut out = serde_json::Map::new();
    for s in streams {
        let name = s.get("stream").and_then(Value::as_str).unwrap_or("").to_string();
        out.insert(name, json!({ "head": s.get("head"), "kept": s.get("kept"), "last_at": s.get("last_at"), "consumers": [] }));
    }
    for c in consumers {
        let name = c.get("stream").and_then(Value::as_str).unwrap_or("").to_string();
        let entry = out.entry(name).or_insert_with(|| json!({ "head": 0, "kept": 0, "consumers": [] }));
        let head = entry["head"].as_f64().unwrap_or(0.0);
        let position = c.get("position").and_then(Value::as_f64).unwrap_or(0.0);
        let mut c = Value::Object(c);
        c["lag"] = json!((head - position).max(0.0));
        if let Some(list) = entry["consumers"].as_array_mut() {
            list.push(c);
        }
    }
    Ok(Value::Object(out))
}

/// What a consumer says of itself: `from`, `batch`, `start` and `attempts`, read off the source.
#[derive(Debug, Clone)]
pub struct Consumer {
    pub from: Option<String>,
    pub batch: usize,
    pub earliest: bool,
    pub attempts: i64,
}

pub fn declared(source: &str) -> Consumer {
    let value = |name: &str| {
        source.lines().find_map(|line| {
            let rest = line.trim().strip_prefix(&format!("export const {name}"))?.trim_start().strip_prefix('=')?;
            Some(rest.trim().trim_end_matches(';').trim().trim_matches(|c| c == '"' || c == '\'' || c == '`').to_string())
        })
    };
    Consumer {
        from: value("from").filter(|s| !s.is_empty()),
        batch: value("batch").and_then(|v| v.parse::<f64>().ok()).map(|n| n.clamp(1.0, 1000.0) as usize).unwrap_or(50),
        earliest: value("start").is_some_and(|v| v == "earliest"),
        attempts: value("attempts").and_then(|v| v.parse::<f64>().ok()).map(|n| n.clamp(1.0, 100.0) as i64).unwrap_or(5),
    }
}

/// Consumers busy with a batch now, so one batch at a time each.
static BUSY: std::sync::LazyLock<Mutex<std::collections::HashSet<(String, String)>>> = std::sync::LazyLock::new(Default::default);
static LAST_ROTATE: std::sync::LazyLock<Mutex<HashMap<String, std::time::Instant>>> = std::sync::LazyLock::new(Default::default);

/// One pass of the consumers: each idle one with a batch due is given it. Called by the task runner's
/// loop (see `tasks::start`), on the leader.
pub async fn pump(state: &crate::api::AppState) {
    for script in crate::crons::app_scripts(state, STREAMS).await {
        let consumer = declared(&script.source);
        let Some(stream) = consumer.from.clone() else { continue };
        let slot = (script.project.clone(), script.name.clone());
        if !BUSY.lock().expect("busy").insert(slot.clone()) {
            continue;
        }
        let Ok(db) = state.projects.get(&script.project).await else {
            BUSY.lock().expect("busy").remove(&slot);
            continue;
        };
        {
            let mut last = LAST_ROTATE.lock().expect("rotate");
            let due = last.get(&script.project).is_none_or(|t| t.elapsed() > std::time::Duration::from_secs(600));
            if due {
                last.insert(script.project.clone(), std::time::Instant::now());
                let db = db.clone();
                tokio::spawn(async move {
                    if let Ok(n) = rotate(db.as_ref()).await
                        && n > 0
                    {
                        tracing::info!(n, "stream events every consumer had read were removed");
                    }
                });
            }
        }
        let batch = match next_batch(db.as_ref(), &stream, &script.name, consumer.batch, consumer.earliest).await {
            Ok(Some(b)) => b,
            Ok(None) => {
                BUSY.lock().expect("busy").remove(&slot);
                continue;
            }
            Err(e) => {
                tracing::warn!(consumer = %script.name, "reading a stream: {e}");
                BUSY.lock().expect("busy").remove(&slot);
                continue;
            }
        };
        let state = state.clone();
        tokio::spawn(async move {
            run_batch(&state, db, &script.project, &stream, &script.name, script.linked, batch.0, batch.1, consumer.attempts).await;
            BUSY.lock().expect("busy").remove(&slot);
            crate::tasks::wake();
        });
    }
}

/// A consumer handed its events; its cursor moved, or the batch failed.
#[allow(clippy::too_many_arguments)]
pub async fn run_batch(state: &crate::api::AppState, db: Arc<dyn Storage>, project: &str, stream: &str, consumer: &str, linked: String, batch: Vec<Value>, attempt: i64, attempts: i64) {
    let last = batch.last().and_then(|e| e.get("seq")).and_then(Value::as_f64).unwrap_or(0.0) as i64;
    let outcome = crate::functions::invoke(
        db.clone(),
        linked,
        crate::functions::Invocation {
            params: None,
            path: None,
            ip: None,
            app_root: None,
            http: None,
            headers: None,
            name: format!("{STREAMS}{consumer}"),
            method: "STREAM".into(),
            query: Value::Null,
            body: json!({ "stream": stream, "consumer": consumer, "events": batch, "attempt": attempt }),
            auth: crate::auth::Auth::superuser(),
            project: project.to_string(),
            mail: crate::functions::Mailing::of(&state.sys, None),
        },
    )
    .await;
    let done = match outcome {
        Ok(o) if o.status < 400 => advance(db.as_ref(), stream, consumer, last).await,
        Ok(o) => failed(db.as_ref(), stream, consumer, &batch, attempt, attempts, &format!("answered {}: {}", o.status, o.body)).await,
        Err(e) => failed(db.as_ref(), stream, consumer, &batch, attempt, attempts, &e.to_string()).await,
    };
    if let Err(e) = done {
        tracing::warn!(consumer, "moving a stream's cursor: {e}");
    }
}
