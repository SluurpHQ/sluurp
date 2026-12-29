//! Workflows: work in steps that survives crashes, waits for days, and wakes on events.
//!
//! ```js
//! // workflows/onboarding.js
//! export default async function (ctx) {
//!   const { input } = ctx.body;
//!   const user = await ctx.step("create", () => ctx.collection("people").create(input));
//!   await ctx.step("welcome", () => ctx.mail({ to: user.email, subject: "Welcome" }));
//!   await ctx.sleep("a day later", "1d");
//!   const answer = await ctx.waitFor("replied", "survey.answered", { match: { user: user.id }, timeout: "7d" });
//!   return { user: user.id, answered: answer !== null };
//! }
//!
//! // anywhere in server code
//! ctx.workflow("onboarding").start({ email: "ann@example.com" }, { key: "ann" });
//! ```
//!
//! # Durable execution
//!
//! A run is a row of `_workflow_runs`: its input, its status, and the result of every step it finished.
//! The workflow's code runs as a task (see `tasks`), from the top, every time it is resumed; a step it
//! has finished before is not run again, its saved result is answered instead. So a run that crashed in
//! its fifth step, or slept for a day, picks up where it was, and a step's side effect happens once per
//! run — at least once, strictly, if the server dies between doing it and saving it, so steps that call
//! out should be idempotent (a key, an "already sent?" check).
//!
//! - **`ctx.step(name, fn)`**: runs `fn` once per run; its result (JSON) is saved under `name`.
//! - **`ctx.sleep(name, duration)`**: the run parks and is resumed after `duration` ("30s", "2h", "7d").
//! - **`ctx.waitFor(name, event, { match, timeout })`**: the run parks until an event of that name is
//!   emitted (`ctx.emit`) whose data has the fields in `match`; answers its data, or `null` after
//!   `timeout`.
//! - Code between steps runs on every resume, so it should only compute: what touches the world goes
//!   in a step.
//! - A run that throws is retried as its task is (with backoff); out of attempts, the run has `failed`.
//!
//! In a swarm, runs are records like any other: every node has them, the leader runs them.

use crate::error::{Error, Result};
use crate::storage::Storage;
use serde_json::{Value, json};

/// The collection runs are kept in.
pub const RUNS: &str = "_workflow_runs";
/// Where an app's workflows live.
pub const WORKFLOWS: &str = "workflows/";
/// The queue a workflow's runs are tasks of.
pub const QUEUE_PREFIX: &str = "workflow:";
/// What a workflow's code throws to stop, parked, until it is resumed.
pub const PARK: &str = "__sluurp_park__";

pub fn collections() -> Vec<(&'static str, Value, Value, Value)> {
    vec![(
        RUNS,
        json!([
            { "name": "workflow", "type": "text", "required": true },
            { "name": "key", "type": "text" },
            { "name": "input", "type": "json" },
            { "name": "status", "type": "select", "values": ["running", "sleeping", "waiting", "succeeded", "failed", "cancelled"], "required": true },
            { "name": "steps", "type": "json" },
            { "name": "waiting", "type": "json" },
            { "name": "result", "type": "json" },
            { "name": "error", "type": "text" },
            { "name": "finished_at", "type": "number" }
        ]),
        json!([
            { "name": "run", "fields": ["workflow", "key"], "unique": true },
            { "name": "waiting_for", "fields": ["status", "workflow"] }
        ]),
        json!({}),
    )]
}

fn table() -> String {
    crate::schema::table_name_for(RUNS)
}

fn stamp() -> String {
    time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339).unwrap_or_default()
}

fn run_task(db: &dyn Storage, workflow: &str, run: &str, key: &str, at: Option<i64>) -> impl std::future::Future<Output = Result<Value>> {
    let options = match at {
        Some(at) => json!({ "key": key, "at": at, "attempts": 5 }),
        None => json!({ "key": key, "attempts": 5 }),
    };
    let queue = format!("{QUEUE_PREFIX}{workflow}");
    let run = run.to_string();
    async move { crate::tasks::add(db, &queue, json!({ "run": run }), &options).await }
}

/// Start a run: with a key the workflow has run under already, that run is returned and none started.
pub async fn start(db: &dyn Storage, workflow: &str, input: Value, options: &Value) -> Result<Value> {
    if workflow.is_empty() || workflow.len() > 100 {
        return Err(Error::bad("a workflow's name is 1 to 100 characters"));
    }
    let id = crate::sys::Ids::new_id(&crate::sys::RandomIds);
    let key = options.get("key").and_then(Value::as_str).map(str::to_string).unwrap_or_else(|| id.clone());
    let t = table();
    let made = db
        .sql_rows(
            &format!(
                "INSERT INTO \"{t}\" (id, created_at, updated_at, workflow, key, input, status, steps) VALUES (?1, ?2, ?2, ?3, ?4, ?5, 'running', '{{}}') \
                 ON CONFLICT (workflow, key) DO NOTHING RETURNING *"
            ),
            vec![json!(id), json!(stamp()), json!(workflow), json!(key), json!(input.to_string())],
        )
        .await?;
    if let Some(row) = made.into_iter().next() {
        run_task(db, workflow, &id, &format!("{id}:start"), None).await?;
        return Ok(Value::Object(row));
    }
    let there = db.sql_rows(&format!("SELECT * FROM \"{t}\" WHERE workflow = ?1 AND key = ?2"), vec![json!(workflow), json!(key)]).await?;
    there.into_iter().next().map(Value::Object).ok_or_else(|| Error::Other(anyhow::anyhow!("the run was neither started nor found")))
}

/// A run, as its code sees it when resumed: input, saved steps, what it waits for.
pub async fn load(db: &dyn Storage, run: &str) -> Result<Option<serde_json::Map<String, Value>>> {
    Ok(db.sql_rows(&format!("SELECT * FROM \"{}\" WHERE id = ?1", table()), vec![json!(run)]).await?.into_iter().next())
}

/// A finished step's result, saved.
pub async fn save_step(db: &dyn Storage, run: &str, name: &str, value: &Value) -> Result<()> {
    db.sql_batch(vec![(
        format!("UPDATE \"{}\" SET steps = json_set(COALESCE(steps, '{{}}'), '$.' || json_quote(?1), json(?2)), updated_at = ?3 WHERE id = ?4", table()),
        vec![json!(name), json!(json!({ "value": value }).to_string()), json!(stamp()), json!(run)],
    )])
    .await?;
    Ok(())
}

/// The run parks: asleep until a time (its step counts as done now), or waiting for an event until a
/// time. Its task is ended; a new one resumes it then.
pub async fn park(db: &dyn Storage, run: &str, name: &str, data: &Value) -> Result<()> {
    let Some(row) = load(db, run).await? else { return Err(Error::NotFound(format!("no run {run}"))) };
    let workflow = row.get("workflow").and_then(Value::as_str).unwrap_or("").to_string();
    let now = crate::tasks::now_ms();
    let t = table();
    if let Some(event) = data.get("event").and_then(Value::as_str) {
        let until = data.get("timeout").and_then(crate::tasks::duration_ms).map(|d| now + d);
        let waiting = json!({ "name": name, "event": event, "match": data.get("match").cloned().unwrap_or(Value::Null), "until": until });
        db.sql_batch(vec![(
            format!("UPDATE \"{t}\" SET status = 'waiting', waiting = ?1, updated_at = ?2 WHERE id = ?3"),
            vec![json!(waiting.to_string()), json!(stamp()), json!(run)],
        )])
        .await?;
        if let Some(until) = until {
            run_task(db, &workflow, run, &format!("{run}:{name}:timeout"), Some(until)).await?;
        }
    } else {
        let delay = data.get("delay").and_then(crate::tasks::duration_ms).unwrap_or(0);
        save_step(db, run, name, &Value::Null).await?;
        db.sql_batch(vec![(
            format!("UPDATE \"{t}\" SET status = 'sleeping', waiting = ?1, updated_at = ?2 WHERE id = ?3"),
            vec![json!(json!({ "name": name, "until": now + delay }).to_string()), json!(stamp()), json!(run)],
        )])
        .await?;
        run_task(db, &workflow, run, &format!("{run}:{name}"), Some(now + delay)).await?;
    }
    Ok(())
}

/// An event emitted: the runs waiting for it (whose `match` its data has) get it as their step's result
/// and are resumed. Answers how many.
pub async fn deliver(db: &dyn Storage, event: &str, data: &Value) -> Result<usize> {
    let t = table();
    let waiting = db
        .sql_rows(&format!("SELECT id, workflow, waiting FROM \"{t}\" WHERE status = 'waiting' AND json_extract(waiting, '$.event') = ?1"), vec![json!(event)])
        .await?;
    let mut n = 0;
    for row in waiting {
        let w: Value = row.get("waiting").and_then(Value::as_str).and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
        let matches = match w.get("match").and_then(Value::as_object) {
            Some(fields) => fields.iter().all(|(k, v)| data.get(k) == Some(v)),
            None => true,
        };
        if !matches {
            continue;
        }
        let (Some(run), Some(workflow), Some(name)) = (row.get("id").and_then(Value::as_str), row.get("workflow").and_then(Value::as_str), w.get("name").and_then(Value::as_str)) else { continue };
        save_step(db, run, name, data).await?;
        db.sql_batch(vec![(format!("UPDATE \"{t}\" SET status = 'running', waiting = NULL, updated_at = ?1 WHERE id = ?2 AND status = 'waiting'"), vec![json!(stamp()), json!(run)])]).await?;
        run_task(db, workflow, run, &format!("{run}:{name}:event"), None).await?;
        n += 1;
    }
    Ok(n)
}

/// A resumed run's task finished: the run's outcome, unless it parked again.
pub async fn settle(db: &dyn Storage, run: &str, outcome: std::result::Result<&Value, &str>, last_try: bool) -> Result<()> {
    let t = table();
    let now = crate::tasks::now_ms();
    match outcome {
        Ok(result) => {
            db.sql_batch(vec![(
                format!("UPDATE \"{t}\" SET status = 'succeeded', result = ?1, waiting = NULL, error = NULL, finished_at = ?2, updated_at = ?3 WHERE id = ?4"),
                vec![json!(result.to_string()), json!(now), json!(stamp()), json!(run)],
            )])
            .await?;
        }
        Err(e) if last_try => {
            db.sql_batch(vec![(
                format!("UPDATE \"{t}\" SET status = 'failed', error = ?1, finished_at = ?2, updated_at = ?3 WHERE id = ?4"),
                vec![json!(e.chars().take(2000).collect::<String>()), json!(now), json!(stamp()), json!(run)],
            )])
            .await?;
        }
        Err(e) => {
            db.sql_batch(vec![(format!("UPDATE \"{t}\" SET error = ?1, updated_at = ?2 WHERE id = ?3"), vec![json!(e.chars().take(2000).collect::<String>()), json!(stamp()), json!(run)])]).await?;
        }
    }
    Ok(())
}

/// Runs by workflow and status.
pub async fn stats(db: &dyn Storage) -> Result<Value> {
    let rows = db.sql_rows(&format!("SELECT workflow, status, COUNT(*) AS n FROM \"{}\" GROUP BY workflow, status", table()), vec![]).await?;
    let mut out = serde_json::Map::new();
    for r in rows {
        let w = r.get("workflow").and_then(Value::as_str).unwrap_or("").to_string();
        let entry = out.entry(w).or_insert_with(|| json!({}));
        entry[r.get("status").and_then(Value::as_str).unwrap_or("")] = r.get("n").cloned().unwrap_or(json!(0));
    }
    Ok(Value::Object(out))
}

/// A run stopped: it is not resumed again.
pub async fn cancel(db: &dyn Storage, run: &str) -> Result<bool> {
    let changed = db
        .sql_batch(vec![(
            format!("UPDATE \"{}\" SET status = 'cancelled', finished_at = ?1, updated_at = ?2 WHERE id = ?3 AND status IN ('running', 'sleeping', 'waiting')", table()),
            vec![json!(crate::tasks::now_ms()), json!(stamp()), json!(run)],
        )])
        .await?;
    Ok(changed.first().copied().unwrap_or(0) > 0)
}
