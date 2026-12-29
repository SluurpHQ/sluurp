//! Tasks: work queued now and done later, durably, at least once.
//!
//! ```js
//! // anywhere in server code (a function, a hook, a job, another task)
//! ctx.queue("emails").add({ to: "ann@example.com" }, { delay: "10m", key: "welcome-ann" });
//!
//! // queues/emails.js — what to do with each one
//! export const concurrency = 4;   // at once, at most (default 1)
//! export const attempts = 5;      // tries before it is dead (default 3)
//! export default async function (ctx) {
//!   const { payload, attempt } = ctx.body;
//!   ctx.mail({ to: payload.to, subject: "Welcome", text: "…" });
//!   return { sent: true };         // kept as the task's result
//! }
//! ```
//!
//! # How it works
//!
//! Every task is a row of `_tasks` (a collection Sluurp keeps, so the admin lists it and the API reads
//! it): its queue, payload, status, when it may run, how many tries it had and the lease of whoever runs
//! it. The design is the one long-running job queues in a database settle on:
//!
//! - **Claimed in one statement.** `UPDATE … WHERE id = (SELECT … LIMIT 1) RETURNING`: a task is handed
//!   to exactly one runner, however many ask at once (SQLite has one writer, so no row is ever handed
//!   out twice).
//! - **Leased, with a heartbeat.** A running task holds a lease (30 s), renewed every 10 s while its
//!   handler runs. A runner that dies stops renewing; the reaper puts its task back as pending, its
//!   attempt counted.
//! - **Short transactions.** Claiming, renewing and finishing are each one quick write; the work in
//!   between holds no transaction open.
//! - **Retries with backoff.** A handler that throws (or answers 4xx/5xx) is tried again after 2ⁿ seconds
//!   (a minute at most), until its attempts are spent; then it is `dead`, its last error kept, until
//!   somebody retries or deletes it.
//! - **Idempotent adds.** A `key` names the work: adding a task with a key its queue already has returns
//!   the one there. Handlers run at least once, so whatever they write should be keyed by the work too.
//! - **Delayed and ordered.** `delay` (or `at`) for later; `priority` (higher first), then oldest first.
//!
//! # In a swarm
//!
//! Tasks are records, so they are in the Raft log like any other: every node has the queue, and only
//! the leader writes it. The leader runs every queue's handlers; a handler that says
//! `export const anywhere = true` runs on every node: a follower claims its tasks, renews their
//! leases and writes their outcomes through the leader (over the cluster's own TLS), so the work spreads
//! across the swarm while the queue stays in one place. Such a handler computes or calls out (HTTP,
//! mail, AI) and returns its result: a follower's databases take no writes but the log's, so it does
//! not write records itself. When the leader fails, the new one finds the tasks whose leases ran out
//! and puts them back.

use crate::error::{Error, Result};
use crate::storage::Storage;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// The collection the tasks are kept in.
pub const TASKS: &str = "_tasks";
/// Where an app's queue handlers live.
pub const QUEUES: &str = "queues/";

const LEASE_MS: i64 = 30_000;
const BEAT_MS: u64 = 10_000;
/// Succeeded tasks are kept this long for a look, then removed.
const KEEP_DONE_MS: i64 = 7 * 24 * 3600 * 1000;

/// The collections tasks need, made once on every project (see `storage::sqlite::ensure_built_in`).
pub fn collections() -> Vec<(&'static str, Value, Value, Value)> {
    vec![(
        TASKS,
        json!([
            { "name": "queue", "type": "text", "required": true },
            { "name": "key", "type": "text" },
            { "name": "payload", "type": "json" },
            { "name": "status", "type": "select", "values": ["pending", "running", "succeeded", "dead", "cancelled"], "required": true },
            { "name": "priority", "type": "number" },
            { "name": "attempt", "type": "number" },
            { "name": "attempts", "type": "number" },
            { "name": "run_at", "type": "number" },
            { "name": "lease_owner", "type": "text" },
            { "name": "lease_until", "type": "number" },
            { "name": "heartbeat_at", "type": "number" },
            { "name": "started_at", "type": "number" },
            { "name": "finished_at", "type": "number" },
            { "name": "error", "type": "text" },
            { "name": "result", "type": "json" }
        ]),
        json!([
            { "name": "work", "fields": ["queue", "key"], "unique": true },
            { "name": "claim", "fields": ["status", "queue", "priority", "run_at"] }
        ]),
        // Admins only: tasks carry whatever their payloads do.
        json!({}),
    )]
}

fn table() -> String {
    crate::schema::table_name_for(TASKS)
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

fn stamp() -> String {
    time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339).unwrap_or_default()
}

/// A duration as written: a number of milliseconds, or "30s", "10m", "2h", "1d".
pub fn duration_ms(v: &Value) -> Option<i64> {
    if let Some(n) = v.as_f64() {
        return Some(n as i64);
    }
    let s = v.as_str()?.trim();
    let (num, unit) = s.split_at(s.find(|c: char| !c.is_ascii_digit() && c != '.').unwrap_or(s.len()));
    let n: f64 = num.parse().ok()?;
    let k = match unit.trim() {
        "" | "ms" => 1.0,
        "s" => 1e3,
        "m" => 60e3,
        "h" => 3600e3,
        "d" => 86400e3,
        _ => return None,
    };
    Some((n * k) as i64)
}

/// Add a task: `options` may say `delay`, `at` (ms since the epoch), `priority`, `key` and `attempts`.
/// With a key the queue already has, the task already there is returned and nothing is added.
pub async fn add(db: &dyn Storage, queue: &str, payload: Value, options: &Value) -> Result<Value> {
    if queue.is_empty() || queue.len() > 100 {
        return Err(Error::bad("a queue's name is 1 to 100 characters"));
    }
    // Ids sort as made: the oldest task of a priority runs first.
    let id = crate::sys::Ids::new_id(&crate::sys::RandomIds);
    let key = options.get("key").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| id.clone());
    let now = now_ms();
    let run_at = options.get("at").and_then(Value::as_i64).unwrap_or_else(|| now + options.get("delay").and_then(duration_ms).unwrap_or(0));
    let priority = options.get("priority").and_then(Value::as_f64).unwrap_or(0.0);
    let attempts = options.get("attempts").and_then(Value::as_f64).unwrap_or(0.0);
    // Sluurp's own: a stream's dead letter is added already dead, its error with it.
    let dead = options.get("dead").and_then(Value::as_bool).unwrap_or(false);
    let (status, error, attempt) = if dead { ("dead", options.get("error").cloned().unwrap_or(Value::Null), attempts) } else { ("pending", Value::Null, 0.0) };
    let t = table();
    let at = stamp();
    let inserted = db
        .sql_rows(
            &format!(
                "INSERT INTO \"{t}\" (id, created_at, updated_at, queue, key, payload, status, priority, attempt, attempts, run_at, error, finished_at) \
                 VALUES (?1, ?2, ?2, ?3, ?4, ?5, ?9, ?6, ?11, ?7, ?8, ?10, CASE WHEN ?9 = 'dead' THEN ?8 END) ON CONFLICT (queue, key) DO NOTHING RETURNING *"
            ),
            vec![json!(id), json!(at), json!(queue), json!(key), json!(payload.to_string()), json!(priority), json!(attempts), json!(run_at), json!(status), error, json!(attempt)],
        )
        .await?;
    if let Some(row) = inserted.into_iter().next() {
        wake();
        return Ok(Value::Object(row));
    }
    let there = db.sql_rows(&format!("SELECT * FROM \"{t}\" WHERE queue = ?1 AND key = ?2"), vec![json!(queue), json!(key)]).await?;
    there.into_iter().next().map(Value::Object).ok_or_else(|| Error::Other(anyhow::anyhow!("the task was neither added nor found")))
}

/// The next task of a queue that may run now, leased to `owner`: one statement, so one runner each.
pub async fn claim(db: &dyn Storage, queue: &str, owner: &str) -> Result<Option<serde_json::Map<String, Value>>> {
    let t = table();
    let now = now_ms();
    let rows = db
        .sql_rows(
            &format!(
                "UPDATE \"{t}\" SET status = 'running', lease_owner = ?1, lease_until = ?2, heartbeat_at = ?3, started_at = ?3, \
                 attempt = attempt + 1, updated_at = ?4 \
                 WHERE id = (SELECT id FROM \"{t}\" WHERE status = 'pending' AND queue = ?5 AND run_at <= ?3 \
                             ORDER BY priority DESC, run_at, id LIMIT 1) RETURNING *"
            ),
            vec![json!(owner), json!(now + LEASE_MS), json!(now), json!(stamp()), json!(queue)],
        )
        .await?;
    Ok(rows.into_iter().next())
}

/// The lease renewed; false when the task is no longer this owner's (the reaper took it back).
pub async fn heartbeat(db: &dyn Storage, id: &str, owner: &str) -> Result<bool> {
    let now = now_ms();
    let changed = db
        .sql_batch(vec![(
            format!("UPDATE \"{}\" SET lease_until = ?1, heartbeat_at = ?2 WHERE id = ?3 AND lease_owner = ?4 AND status = 'running'", table()),
            vec![json!(now + LEASE_MS), json!(now), json!(id), json!(owner)],
        )])
        .await?;
    Ok(changed.first().copied().unwrap_or(0) > 0)
}

/// Done: its result kept.
pub async fn succeed(db: &dyn Storage, id: &str, owner: &str, result: &Value) -> Result<()> {
    db.sql_batch(vec![(
        format!(
            "UPDATE \"{}\" SET status = 'succeeded', result = ?1, error = NULL, finished_at = ?2, lease_until = NULL, updated_at = ?3 \
             WHERE id = ?4 AND lease_owner = ?5 AND status = 'running'",
            table()
        ),
        vec![json!(result.to_string()), json!(now_ms()), json!(stamp()), json!(id), json!(owner)],
    )])
    .await?;
    Ok(())
}

/// Failed: tried again after 2ⁿ seconds (a minute at most) while attempts remain, else dead.
pub async fn fail(db: &dyn Storage, id: &str, owner: &str, error: &str, attempts: i64) -> Result<()> {
    let now = now_ms();
    db.sql_batch(vec![(
        format!(
            "UPDATE \"{}\" SET \
               status = CASE WHEN attempt >= COALESCE(NULLIF(attempts, 0), ?1) THEN 'dead' ELSE 'pending' END, \
               run_at = ?2 + MIN(60000, 1000 * (1 << MIN(attempt, 6))), \
               error = ?3, finished_at = CASE WHEN attempt >= COALESCE(NULLIF(attempts, 0), ?1) THEN ?2 ELSE NULL END, \
               lease_owner = NULL, lease_until = NULL, updated_at = ?4 \
             WHERE id = ?5 AND lease_owner = ?6 AND status = 'running'",
            table()
        ),
        vec![json!(attempts), json!(now), json!(error.chars().take(2000).collect::<String>()), json!(stamp()), json!(id), json!(owner)],
    )])
    .await?;
    Ok(())
}

/// Tasks whose runner stopped renewing their lease: back to pending, or dead when their attempts are spent.
/// Then succeeded tasks older than a week, removed.
pub async fn reap(db: &dyn Storage, default_attempts: i64) -> Result<usize> {
    let now = now_ms();
    let t = table();
    let changed = db
        .sql_batch(vec![
            (
                format!(
                    "UPDATE \"{t}\" SET status = CASE WHEN attempt >= COALESCE(NULLIF(attempts, 0), ?1) THEN 'dead' ELSE 'pending' END, \
                     error = COALESCE(error, 'its runner stopped (the lease ran out)'), lease_owner = NULL, lease_until = NULL, updated_at = ?2 \
                     WHERE status = 'running' AND lease_until < ?3"
                ),
                vec![json!(default_attempts), json!(stamp()), json!(now)],
            ),
            (format!("DELETE FROM \"{t}\" WHERE status = 'succeeded' AND finished_at < ?1"), vec![json!(now - KEEP_DONE_MS)]),
        ])
        .await?;
    Ok(changed.first().copied().unwrap_or(0))
}

/// A dead or cancelled task, pending again with its attempts reset.
pub async fn retry(db: &dyn Storage, id: &str) -> Result<bool> {
    let changed = db
        .sql_batch(vec![(
            format!("UPDATE \"{}\" SET status = 'pending', attempt = 0, run_at = ?1, error = NULL, finished_at = NULL, updated_at = ?2 WHERE id = ?3 AND status IN ('dead', 'cancelled')", table()),
            vec![json!(now_ms()), json!(stamp()), json!(id)],
        )])
        .await?;
    wake();
    Ok(changed.first().copied().unwrap_or(0) > 0)
}

/// A pending task, not to run.
pub async fn cancel(db: &dyn Storage, id: &str) -> Result<bool> {
    let changed = db
        .sql_batch(vec![(
            format!("UPDATE \"{}\" SET status = 'cancelled', finished_at = ?1, updated_at = ?2 WHERE id = ?3 AND status = 'pending'", table()),
            vec![json!(now_ms()), json!(stamp()), json!(id)],
        )])
        .await?;
    Ok(changed.first().copied().unwrap_or(0) > 0)
}

/// Each queue's counts by status, the oldest pending task's wait, and running tasks' heartbeat age.
pub async fn stats(db: &dyn Storage) -> Result<Value> {
    let t = table();
    let now = now_ms();
    let rows = db
        .sql_rows(
            &format!(
                "SELECT queue, status, COUNT(*) AS n, MIN(CASE WHEN status = 'pending' THEN run_at END) AS oldest, \
                 MAX(CASE WHEN status = 'running' THEN ?1 - heartbeat_at END) AS stale FROM \"{t}\" GROUP BY queue, status"
            ),
            vec![json!(now)],
        )
        .await?;
    let mut out: serde_json::Map<String, Value> = Default::default();
    for r in rows {
        let q = r.get("queue").and_then(Value::as_str).unwrap_or("").to_string();
        let entry = out.entry(q).or_insert_with(|| json!({ "pending": 0, "running": 0, "succeeded": 0, "dead": 0, "cancelled": 0 }));
        let status = r.get("status").and_then(Value::as_str).unwrap_or("").to_string();
        entry[&status] = r.get("n").cloned().unwrap_or(json!(0));
        if let Some(oldest) = r.get("oldest").and_then(Value::as_f64) {
            entry["waiting_ms"] = json!((now as f64 - oldest).max(0.0));
        }
        if let Some(stale) = r.get("stale").and_then(Value::as_f64) {
            entry["heartbeat_age_ms"] = json!(stale);
        }
    }
    Ok(Value::Object(out))
}

/// How the queues are doing over the last `minutes`: a point a minute (tasks added, done and dead, the
/// average wait before a task started and how long it ran), what is running and waiting now, and what
/// each runner (a node, and its process) has been doing. Read off `_tasks` itself: a finished task keeps
/// when it was due, started and finished, and who ran it.
pub async fn overview(db: &dyn Storage, minutes: i64) -> Result<Value> {
    let t = table();
    let now = now_ms();
    let from = now - minutes * 60_000;
    let series = db
        .sql_rows(
            &format!(
                "WITH w AS (SELECT * FROM \"{t}\" WHERE finished_at >= ?1 OR run_at >= ?1) \
                 SELECT m, SUM(added) AS added, SUM(done) AS done, SUM(dead) AS dead, AVG(wait) AS wait_ms, AVG(took) AS run_ms FROM ( \
                   SELECT CAST(run_at / 60000 AS INTEGER) AS m, 1 AS added, 0 AS done, 0 AS dead, NULL AS wait, NULL AS took FROM w WHERE run_at >= ?1 AND run_at <= ?2 \
                   UNION ALL \
                   SELECT CAST(finished_at / 60000 AS INTEGER), 0, status = 'succeeded', status = 'dead', \
                          CASE WHEN status = 'succeeded' THEN MAX(0, started_at - run_at) END, CASE WHEN status = 'succeeded' THEN finished_at - started_at END \
                   FROM w WHERE finished_at >= ?1) GROUP BY m ORDER BY m"
            ),
            vec![json!(from), json!(now)],
        )
        .await?;
    let now_rows = db
        .sql_rows(
            &format!(
                "SELECT SUM(status = 'pending' AND run_at <= ?1) AS waiting, SUM(status = 'pending' AND run_at > ?1) AS scheduled, \
                 SUM(status = 'running') AS running, SUM(status = 'dead') AS dead, \
                 MIN(CASE WHEN status = 'pending' AND run_at <= ?1 THEN run_at END) AS oldest FROM \"{t}\""
            ),
            vec![json!(now)],
        )
        .await?;
    let runners = db
        .sql_rows(
            &format!(
                "SELECT substr(lease_owner, 1, instr(lease_owner, '-') - 1) AS node, lease_owner AS runner, \
                 SUM(status = 'running') AS running, SUM(status = 'succeeded' AND finished_at >= ?1) AS done_5m, \
                 SUM(status = 'succeeded' AND finished_at >= ?2) AS done, MAX(heartbeat_at) AS last_beat, \
                 GROUP_CONCAT(DISTINCT CASE WHEN status = 'running' THEN queue END) AS busy_with \
                 FROM \"{t}\" WHERE lease_owner IS NOT NULL AND (status = 'running' OR finished_at >= ?2) GROUP BY lease_owner ORDER BY node, runner"
            ),
            vec![json!(now - 300_000), json!(from)],
        )
        .await?;
    let mut totals = Value::Object(now_rows.into_iter().next().unwrap_or_default());
    if let Some(oldest) = totals.get("oldest").and_then(Value::as_f64) {
        totals["oldest_wait_ms"] = json!((now as f64 - oldest).max(0.0));
    }
    Ok(json!({
        "now": now,
        "minutes": minutes,
        "series": series,
        "totals": totals,
        "runners": runners,
        "queues": stats(db).await?,
    }))
}

// ------------------------------------------------------------------ the runner

/// What a queue's handler says of itself.
#[derive(Debug, Clone)]
pub struct Handler {
    pub concurrency: usize,
    pub attempts: i64,
    /// Runs on every node of a swarm, not only the leader.
    pub anywhere: bool,
}

/// `export const concurrency = 4` and `export const attempts = 5`, read off the source as written.
pub fn declared(source: &str) -> Handler {
    let number = |name: &str| {
        source.lines().find_map(|line| {
            let line = line.trim();
            let rest = line.strip_prefix(&format!("export const {name}"))?.trim_start().strip_prefix('=')?;
            rest.trim().trim_end_matches(';').trim().parse::<f64>().ok()
        })
    };
    Handler {
        concurrency: number("concurrency").map(|n| n.clamp(1.0, 64.0) as usize).unwrap_or(1),
        attempts: number("attempts").map(|n| n.clamp(1.0, 100.0) as i64).unwrap_or(3),
        anywhere: source.lines().any(|l| {
            let l = l.trim();
            l.starts_with("export const anywhere") && l.contains("true")
        }),
    }
}

/// Where a runner's claims and outcomes are written: here, or — a follower in a swarm — on the leader.
#[derive(Clone)]
pub enum Writer {
    Here(Arc<dyn Storage>),
    Leader(String),
}

/// The projects, for the leader to answer a follower's task calls with (see `serve_remote`).
static PROJECTS: std::sync::OnceLock<Arc<crate::projects::Projects>> = std::sync::OnceLock::new();

/// A task call to the leader, over the cluster's TLS.
async fn on_leader(op: &str, body: Value) -> Result<Value> {
    let node = crate::swarm::NODE.get().ok_or_else(|| Error::bad("not in a swarm"))?;
    let leader = node.leader_addr().ok_or_else(|| Error::bad("no other node leads the swarm just now"))?;
    let res = node.client.post(format!("https://{leader}/swarm/tasks/{op}")).json(&body).send().await.map_err(|e| Error::Other(anyhow::anyhow!("asking the leader: {e}")))?;
    if !res.status().is_success() {
        return Err(Error::Other(anyhow::anyhow!("the leader: {}", res.text().await.unwrap_or_default())));
    }
    res.json().await.map_err(|e| Error::Other(anyhow::anyhow!("the leader's answer: {e}")))
}

impl Writer {
    async fn claim(&self, queue: &str, owner: &str) -> Result<Option<serde_json::Map<String, Value>>> {
        match self {
            Writer::Here(db) => claim(db.as_ref(), queue, owner).await,
            Writer::Leader(project) => Ok(on_leader("claim", json!({ "project": project, "queue": queue, "owner": owner })).await?.as_object().cloned()),
        }
    }
    async fn beat(&self, id: &str, owner: &str) -> Result<bool> {
        match self {
            Writer::Here(db) => heartbeat(db.as_ref(), id, owner).await,
            Writer::Leader(project) => Ok(on_leader("beat", json!({ "project": project, "id": id, "owner": owner })).await?.as_bool().unwrap_or(false)),
        }
    }
    async fn succeed(&self, id: &str, owner: &str, result: &Value) -> Result<()> {
        match self {
            Writer::Here(db) => succeed(db.as_ref(), id, owner, result).await,
            Writer::Leader(project) => on_leader("succeed", json!({ "project": project, "id": id, "owner": owner, "result": result })).await.map(|_| ()),
        }
    }
    async fn fail(&self, id: &str, owner: &str, error: &str, attempts: i64) -> Result<()> {
        match self {
            Writer::Here(db) => fail(db.as_ref(), id, owner, error, attempts).await,
            Writer::Leader(project) => on_leader("fail", json!({ "project": project, "id": id, "owner": owner, "error": error, "attempts": attempts })).await.map(|_| ()),
        }
    }
}

/// On the leader: a follower's task call, answered from the project's database.
pub async fn serve_remote(op: &str, body: Value) -> Result<Value> {
    if !crate::swarm::runs_here() {
        return Err(Error::bad("this node does not lead the swarm"));
    }
    let projects = PROJECTS.get().ok_or_else(|| Error::bad("tasks are not running here"))?;
    let s = |k: &str| body.get(k).and_then(Value::as_str).unwrap_or("").to_string();
    let db = projects.get(&s("project")).await?;
    Ok(match op {
        "claim" => claim(db.as_ref(), &s("queue"), &s("owner")).await?.map(Value::Object).unwrap_or(Value::Null),
        "beat" => json!(heartbeat(db.as_ref(), &s("id"), &s("owner")).await?),
        "succeed" => {
            succeed(db.as_ref(), &s("id"), &s("owner"), body.get("result").unwrap_or(&Value::Null)).await?;
            json!(true)
        }
        "fail" => {
            fail(db.as_ref(), &s("id"), &s("owner"), &s("error"), body.get("attempts").and_then(Value::as_i64).unwrap_or(3)).await?;
            json!(true)
        }
        _ => return Err(Error::bad("no such task call")),
    })
}

static WAKE: std::sync::LazyLock<tokio::sync::Notify> = std::sync::LazyLock::new(tokio::sync::Notify::new);

/// A task was added or put back: the runner looks now rather than at its next tick.
pub fn wake() {
    WAKE.notify_one();
}

/// Run the app's queues: on a server of its own always, in a swarm on the leader. Wakes when a task is
/// added and every second besides (for delays and retries coming due), reaps every 10 seconds.
pub fn start(state: crate::api::AppState) {
    let _ = PROJECTS.set(state.projects.clone());
    // How many of each queue's tasks this server runs now, by project and queue: its own, as a server is.
    let running: Arc<Mutex<HashMap<(String, String), usize>>> = Default::default();
    tokio::spawn(async move {
        let owner = format!("{}-{}", crate::swarm::NODE.get().map(|n| n.identity.id).unwrap_or(0), std::process::id());
        let mut last_reap = std::time::Instant::now() - std::time::Duration::from_secs(60);
        loop {
            tokio::select! {
                _ = WAKE.notified() => {}
                _ = tokio::time::sleep(std::time::Duration::from_secs(1)) => {}
            }
            let leading = crate::swarm::runs_here();
            let mut scripts = crate::crons::app_scripts(&state, QUEUES).await;
            for mut w in crate::crons::app_scripts(&state, crate::workflows::WORKFLOWS).await {
                w.name = format!("{}{}", crate::workflows::QUEUE_PREFIX, w.name);
                scripts.push(w);
            }
            // A stream consumer's dead letters, retried, run through it as a task each.
            for mut c in crate::crons::app_scripts(&state, crate::streams::STREAMS).await {
                c.name = format!("{}{}", crate::streams::DEAD_PREFIX, c.name);
                scripts.push(c);
            }
            if leading {
                crate::streams::pump(&state).await;
            }
            if leading && last_reap.elapsed() > std::time::Duration::from_secs(10) {
                last_reap = std::time::Instant::now();
                let mut projects: Vec<&str> = scripts.iter().map(|s| s.project.as_str()).collect();
                projects.dedup();
                for p in projects {
                    if let Ok(db) = state.projects.get(p).await
                        && let Ok(n) = reap(db.as_ref(), 3).await
                        && n > 0
                    {
                        tracing::warn!(project = p, n, "tasks whose runner stopped were put back");
                    }
                }
            }
            for script in scripts {
                let handler = declared(&script.source);
                // A follower runs only what may run anywhere; workflows write, so they never do.
                if !leading && (!handler.anywhere || script.name.starts_with(crate::workflows::QUEUE_PREFIX)) {
                    continue;
                }
                let slot = (script.project.clone(), script.name.clone());
                loop {
                    let busy = *running.lock().expect("running").get(&slot).unwrap_or(&0);
                    if busy >= handler.concurrency {
                        break;
                    }
                    let Ok(db) = state.projects.get(&script.project).await else { break };
                    let writer = if leading { Writer::Here(db.clone()) } else { Writer::Leader(script.project.clone()) };
                    let task = match writer.claim(&script.name, &owner).await {
                        Ok(Some(task)) => task,
                        Ok(None) => break,
                        Err(e) => {
                            tracing::warn!(queue = %script.name, "claiming a task: {e}");
                            break;
                        }
                    };
                    *running.lock().expect("running").entry(slot.clone()).or_default() += 1;
                    let (state, owner, slot, linked, attempts, running) = (state.clone(), owner.clone(), slot.clone(), script.linked.clone(), handler.attempts, running.clone());
                    tokio::spawn(async move {
                        run_one(&state, db, writer, &slot.0, &slot.1, linked, task, &owner, attempts).await;
                        if let Some(n) = running.lock().expect("running").get_mut(&slot) {
                            *n = n.saturating_sub(1);
                        }
                        wake();
                    });
                }
            }
        }
    });
}

/// A run of a workflow resumed: its code run from the top with its saved steps, then the task and
/// the run settled — succeeded, parked (the task done, the run waiting), or failed (retried).
#[allow(clippy::too_many_arguments)]
async fn run_workflow(state: &crate::api::AppState, db: Arc<dyn Storage>, project: &str, workflow: &str, linked: String, id: &str, payload: Value, owner: &str, attempts: i64, attempt: i64) {
    let run = payload.get("run").and_then(Value::as_str).unwrap_or("").to_string();
    let row = match crate::workflows::load(db.as_ref(), &run).await {
        Ok(Some(row)) => row,
        _ => {
            let _ = succeed(db.as_ref(), id, owner, &json!({ "skipped": "no such run" })).await;
            return;
        }
    };
    let status = row.get("status").and_then(Value::as_str).unwrap_or("");
    if matches!(status, "succeeded" | "failed" | "cancelled") {
        let _ = succeed(db.as_ref(), id, owner, &json!({ "skipped": status })).await;
        return;
    }
    let parse = |k: &str| row.get(k).and_then(Value::as_str).and_then(|s| serde_json::from_str::<Value>(s).ok()).unwrap_or(Value::Null);
    let steps = match parse("steps") { Value::Object(m) => Value::Object(m), _ => json!({}) };
    let body = json!({
        "input": parse("input"),
        "run": run,
        "attempt": attempt,
        "__workflow": { "id": run, "steps": steps, "waiting": parse("waiting") },
    });
    let beat = {
        let (db, id, owner) = (db.clone(), id.to_string(), owner.to_string());
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(BEAT_MS)).await;
                if !matches!(heartbeat(db.as_ref(), &id, &owner).await, Ok(true)) {
                    break;
                }
            }
        })
    };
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
            name: format!("{}{workflow}", crate::workflows::WORKFLOWS),
            method: "WORKFLOW".into(),
            query: Value::Null,
            body,
            auth: crate::auth::Auth::superuser(),
            project: project.to_string(),
            mail: crate::functions::Mailing::of(&state.sys, None),
        },
    )
    .await;
    beat.abort();
    let failure = match &outcome {
        Ok(o) if o.status < 400 => None,
        Ok(o) => Some(format!("answered {}: {}", o.status, o.body)),
        Err(e) => Some(e.to_string()),
    };
    let parked = failure.as_deref().is_some_and(|f| f.contains(crate::workflows::PARK));
    let written = match (&outcome, failure) {
        (_, Some(_)) if parked => succeed(db.as_ref(), id, owner, &json!({ "parked": true })).await,
        (Ok(o), None) => {
            let _ = crate::workflows::settle(db.as_ref(), &run, Ok(&o.body), false).await;
            succeed(db.as_ref(), id, owner, &json!({ "finished": true })).await
        }
        (_, Some(f)) => {
            let _ = crate::workflows::settle(db.as_ref(), &run, Err(&f), attempt >= attempts.max(5)).await;
            fail(db.as_ref(), id, owner, &f, attempts.max(5)).await
        }
        (Err(_), None) => Ok(()),
    };
    if let Err(e) = written {
        tracing::warn!(workflow, run = %run, "writing a run's outcome: {e}");
    }
}

/// One task: its handler run with the lease renewed meanwhile, then its outcome written.
#[allow(clippy::too_many_arguments)]
async fn run_one(state: &crate::api::AppState, db: Arc<dyn Storage>, writer: Writer, project: &str, queue: &str, linked: String, task: serde_json::Map<String, Value>, owner: &str, attempts: i64) {
    let id = task.get("id").and_then(Value::as_str).unwrap_or("").to_string();
    let payload: Value = task.get("payload").and_then(Value::as_str).and_then(|p| serde_json::from_str(p).ok()).unwrap_or(Value::Null);
    // A stream's dead letter, retried: its consumer given that one event.
    let body = if let Some(consumer) = queue.strip_prefix(crate::streams::DEAD_PREFIX) {
        Some(json!({ "stream": payload.get("stream"), "consumer": consumer, "events": [payload.clone()], "attempt": task.get("attempt").cloned().unwrap_or(json!(1)), "retry": true }))
    } else {
        None
    };
    if let Some(workflow) = queue.strip_prefix(crate::workflows::QUEUE_PREFIX) {
        return run_workflow(state, db, project, workflow, linked, &id, payload, owner, attempts, task.get("attempt").and_then(Value::as_f64).unwrap_or(1.0) as i64).await;
    }
    let body = body.unwrap_or_else(|| json!({
        "id": id,
        "queue": queue,
        "payload": payload,
        "attempt": task.get("attempt").cloned().unwrap_or(json!(1)),
        "key": task.get("key").cloned().unwrap_or(Value::Null),
    }));
    // The heartbeat, while the handler runs.
    let beat = {
        let (writer, id, owner) = (writer.clone(), id.clone(), owner.to_string());
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(std::time::Duration::from_millis(BEAT_MS)).await;
                if !matches!(writer.beat(&id, &owner).await, Ok(true)) {
                    break;
                }
            }
        })
    };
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
            name: match queue.strip_prefix(crate::streams::DEAD_PREFIX) {
                Some(consumer) => format!("{}{consumer}", crate::streams::STREAMS),
                None => crate::crons::script_name(QUEUES, queue),
            },
            method: if queue.starts_with(crate::streams::DEAD_PREFIX) { "STREAM".into() } else { "TASK".into() },
            query: Value::Null,
            body,
            auth: crate::auth::Auth::superuser(),
            project: project.to_string(),
            mail: crate::functions::Mailing::of(&state.sys, None),
        },
    )
    .await;
    beat.abort();
    let written = match outcome {
        Ok(o) if o.status < 400 => writer.succeed(&id, owner, &o.body).await,
        Ok(o) => writer.fail(&id, owner, &format!("answered {}: {}", o.status, o.body), attempts).await,
        Err(e) => writer.fail(&id, owner, &e.to_string(), attempts).await,
    };
    if let Err(e) = written {
        tracing::warn!(queue, task = %id, "writing a task's outcome: {e}");
    }
}
