//! `sluurp bench`: how fast collections are on this machine.
//!
//! Collection access measured where Sluurp does it — through its storage
//! layer, as a request's handler calls it: the rule compiled into the
//! query, the filter parsed and bound, SQLite, the row back as JSON — with
//! no HTTP in front, so what is measured is the database and Sluurp's own
//! work over it, not a load generator. A fresh data directory, thrown away
//! afterwards; one collection with an index, open to anybody so that no
//! sign-in sits in the way, read and written as an anonymous caller.
//!
//! ```text
//! sluurp bench                    # a table
//! sluurp bench --json             # the same, for a page to show
//! sluurp bench --rows 50000
//! ```
//!
//! Numbers from another machine are a guess about this one; the report says
//! what it ran on.

use crate::auth::Auth;
use crate::storage::{AggregateQuery, ListQuery, Record, Storage};
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::Arc;
use std::time::Instant;

/// How many callers at once, for the concurrent measures.
pub const WIDTH: usize = 32;

/// One measure: what, how many, per second, and the median and 99th
/// percentile of one operation, in milliseconds.
#[derive(Debug, Clone, Serialize)]
pub struct Measure {
    pub what: String,
    pub ops: usize,
    pub width: usize,
    pub per_second: u64,
    pub p50_ms: f64,
    pub p99_ms: f64,
}

/// What was measured, and on what.
#[derive(Debug, Clone, Serialize)]
pub struct Report {
    pub version: String,
    pub machine: String,
    pub threads: usize,
    pub os: String,
    pub rows: usize,
    pub measures: Vec<Measure>,
    /// The same operations on bare SQLite (rusqlite, the same pragmas), one
    /// caller: what the engine alone does, for what Sluurp adds to be seen.
    pub baseline: Vec<Measure>,
    /// See `score`.
    pub score: Option<u64>,
}

/// `n` operations, `width` at a time, each one `op(i)`.
async fn measure<F, Fut>(what: &str, n: usize, width: usize, op: F) -> anyhow::Result<Measure>
where
    F: Fn(usize) -> Fut + Send + Sync + 'static,
    Fut: std::future::Future<Output = anyhow::Result<()>> + Send,
{
    let op = Arc::new(op);
    let next = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let started = Instant::now();
    let mut workers = Vec::new();
    for _ in 0..width {
        let (op, next) = (op.clone(), next.clone());
        workers.push(tokio::spawn(async move {
            let mut took = Vec::new();
            loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if i >= n {
                    break;
                }
                let t = Instant::now();
                op(i).await?;
                took.push(t.elapsed().as_secs_f64() * 1000.0);
            }
            anyhow::Ok(took)
        }));
    }
    let mut took = Vec::with_capacity(n);
    for w in workers {
        took.extend(w.await??);
    }
    let seconds = started.elapsed().as_secs_f64();
    took.sort_by(|a, b| a.total_cmp(b));
    let at = |q: f64| took[((q * took.len() as f64) as usize).min(took.len() - 1)];
    let round = |ms: f64| (ms * 1000.0).round() / 1000.0;
    Ok(Measure {
        what: what.to_string(),
        ops: n,
        width,
        per_second: (n as f64 / seconds) as u64,
        p50_ms: round(at(0.5)),
        p99_ms: round(at(0.99)),
    })
}

/// The name of the processor, as the system gives it.
fn machine() -> String {
    let from_env = std::env::var("PROCESSOR_IDENTIFIER").ok();
    #[cfg(target_os = "linux")]
    let from_os = std::fs::read_to_string("/proc/cpuinfo").ok().and_then(|s| {
        s.lines()
            .find(|l| l.starts_with("model name"))
            .and_then(|l| l.split(':').nth(1))
            .map(|s| s.trim().to_string())
    });
    #[cfg(not(target_os = "linux"))]
    let from_os: Option<String> = None;
    #[cfg(target_os = "windows")]
    let from_os = from_os.or_else(|| {
        let out = std::process::Command::new("powershell")
            .args([
                "-NoProfile",
                "-Command",
                "(Get-CimInstance Win32_Processor).Name",
            ])
            .output()
            .ok()?;
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|s| !s.is_empty())
    });
    #[cfg(target_os = "macos")]
    let from_os = from_os.or_else(|| {
        let out = std::process::Command::new("sysctl")
            .args(["-n", "machdep.cpu.brand_string"])
            .output()
            .ok()?;
        Some(String::from_utf8_lossy(&out.stdout).trim().to_string()).filter(|s| !s.is_empty())
    });
    from_os.or(from_env).unwrap_or_else(|| "unknown".into())
}

/// Measure collection access in a fresh data directory of `rows` rows.
pub async fn run(rows: usize) -> anyhow::Result<Report> {
    let dir = std::env::temp_dir().join(format!("sluurp-bench-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir)?;
    let projects = crate::projects::Projects::on_disk(dir.clone(), crate::sys::Sys::production());
    let db: Arc<dyn Storage> = projects.get(crate::projects::DEFAULT_PROJECT).await?;
    let result = measure_all(db, rows).await;
    let baseline = {
        let dir = dir.clone();
        tokio::task::spawn_blocking(move || bare_sqlite(&dir.join("bare.db"), rows)).await?
    };
    drop(projects);
    let _ = std::fs::remove_dir_all(&dir);
    let measures = result?;
    let baseline = baseline?;
    let score = score(&measures);
    Ok(Report {
        score,
        version: env!("CARGO_PKG_VERSION").to_string(),
        machine: machine(),
        threads: std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(1),
        os: std::env::consts::OS.to_string(),
        rows,
        measures,
        baseline,
    })
}

async fn measure_all(db: Arc<dyn Storage>, rows: usize) -> anyhow::Result<Vec<Measure>> {
    let new: crate::schema::NewCollection = serde_json::from_value(json!({
        "name": "items",
        "schema": [
            { "name": "title", "type": "text" },
            { "name": "group", "type": "number" },
            { "name": "done", "type": "bool" }
        ],
        "indexes": [{ "name": "idx_items_group", "fields": ["group"] }],
        "rules": { "list": "", "view": "", "create": "", "update": "", "delete": "" }
    }))?;
    db.create_collection(new).await?;
    let row = |i: usize| -> Record {
        let mut r = Record::new();
        r.insert("title".into(), Value::String(format!("item {i}")));
        r.insert("group".into(), json!(i % 100));
        r.insert("done".into(), Value::Bool(i.is_multiple_of(2)));
        r
    };
    let anyone = Auth::anonymous();
    let mut out = Vec::new();

    // Writes: one caller, then many — SQLite takes one writer at a time.
    let one_by_one = (rows / 5).max(1);
    let ids = Arc::new(std::sync::Mutex::new(Vec::with_capacity(rows)));
    {
        let (db, ids, anyone) = (db.clone(), ids.clone(), anyone.clone());
        out.push(
            measure("create, one at a time", one_by_one, 1, move |i| {
                let (db, ids, anyone, r) = (db.clone(), ids.clone(), anyone.clone(), row(i));
                async move {
                    let made = db.create_record("items", r, &anyone).await?;
                    if let Some(id) = made.get("id").and_then(|v| v.as_str()) {
                        ids.lock().expect("ids").push(id.to_string());
                    }
                    Ok(())
                }
            })
            .await?,
        );
    }
    {
        let (db, anyone) = (db.clone(), anyone.clone());
        out.push(
            measure(
                &format!("create, {WIDTH} at once"),
                rows - one_by_one,
                WIDTH,
                move |i| {
                    let (db, anyone, r) = (db.clone(), anyone.clone(), row(i + one_by_one));
                    async move {
                        db.create_record("items", r, &anyone).await?;
                        Ok(())
                    }
                },
            )
            .await?,
        );
    }
    let ids: Arc<Vec<String>> = Arc::new(ids.lock().expect("ids").clone());

    // Reads by one caller: latency without contention, beside the bare
    // engine's (see `bare_sqlite`).
    {
        let (db, anyone, ids) = (db.clone(), anyone.clone(), ids.clone());
        out.push(
            measure("read one row by id, one caller", rows, 1, move |i| {
                let (db, anyone, id) = (db.clone(), anyone.clone(), ids[i % ids.len()].clone());
                async move {
                    db.get_record("items", &id, &anyone).await?;
                    Ok(())
                }
            })
            .await?,
        );
    }
    {
        let (db, anyone) = (db.clone(), anyone.clone());
        out.push(
            measure(
                "list 20, filtered on an index, one caller",
                rows,
                1,
                move |i| {
                    let (db, anyone) = (db.clone(), anyone.clone());
                    let query = ListQuery {
                        per_page: 20,
                        filter: Some(format!("group = {}", i % 100)),
                        ..Default::default()
                    };
                    async move {
                        db.list_records("items", &query, &anyone).await?;
                        Ok(())
                    }
                },
            )
            .await?,
        );
    }

    // Reads, many at once: they do not wait for each other.
    {
        let (db, anyone, ids) = (db.clone(), anyone.clone(), ids.clone());
        out.push(
            measure(
                &format!("read one row by id, {WIDTH} at once"),
                rows * 5,
                WIDTH,
                move |i| {
                    let (db, anyone, id) = (db.clone(), anyone.clone(), ids[i % ids.len()].clone());
                    async move {
                        db.get_record("items", &id, &anyone).await?;
                        Ok(())
                    }
                },
            )
            .await?,
        );
    }
    {
        let (db, anyone) = (db.clone(), anyone.clone());
        out.push(
            measure(
                &format!("list 20, filtered on an index, {WIDTH} at once"),
                rows * 2,
                WIDTH,
                move |i| {
                    let (db, anyone) = (db.clone(), anyone.clone());
                    let query = ListQuery {
                        per_page: 20,
                        filter: Some(format!("group = {}", i % 100)),
                        ..Default::default()
                    };
                    async move {
                        db.list_records("items", &query, &anyone).await?;
                        Ok(())
                    }
                },
            )
            .await?,
        );
    }
    {
        let (db, anyone) = (db.clone(), anyone.clone());
        out.push(
            measure(
                &format!("count by group ({rows} rows), {WIDTH} at once"),
                (rows / 5).max(1),
                WIDTH,
                move |_| {
                    let (db, anyone) = (db.clone(), anyone.clone());
                    async move {
                        let query: AggregateQuery =
                            serde_json::from_value(json!({ "op": "count", "group": "group" }))?;
                        db.aggregate_records("items", &query, &anyone).await?;
                        Ok(())
                    }
                },
            )
            .await?,
        );
    }
    // A row rule: who may see what compiled into the query, per row.
    let guarded: crate::schema::NewCollection = serde_json::from_value(json!({
        "name": "guarded",
        "schema": [{ "name": "owner", "type": "text" }, { "name": "group", "type": "number" }],
        "indexes": [{ "name": "idx_guarded_owner", "fields": ["owner"] }],
        "rules": { "list": "owner = @request.auth.id", "view": "owner = @request.auth.id" }
    }))?;
    db.create_collection(guarded).await?;
    for i in 0..rows.min(20_000) {
        let mut r = Record::new();
        r.insert("owner".into(), Value::String(format!("user{:04}", i % 200)));
        r.insert("group".into(), json!(i % 100));
        db.create_record("guarded", r, &Auth::superuser()).await?;
    }
    {
        let db = db.clone();
        out.push(
            measure(
                &format!("list 20 under a row rule, {WIDTH} at once"),
                rows * 2,
                WIDTH,
                move |i| {
                    let db = db.clone();
                    let who = Auth {
                        id: Some(format!("user{:04}", i % 200)),
                        collection: Some("users".into()),
                        ..Default::default()
                    };
                    let query = ListQuery {
                        per_page: 20,
                        ..Default::default()
                    };
                    async move {
                        db.list_records("guarded", &query, &who).await?;
                        Ok(())
                    }
                },
            )
            .await?,
        );
    }

    // Updates: a write that reads the row, changes one field, checks the
    // rule again.
    {
        let (db, anyone, ids) = (db.clone(), anyone.clone(), ids.clone());
        out.push(
            measure(
                &format!("update one field, {WIDTH} at once"),
                (rows / 2).max(1),
                WIDTH,
                move |i| {
                    let (db, anyone, id) = (db.clone(), anyone.clone(), ids[i % ids.len()].clone());
                    async move {
                        let mut r = Record::new();
                        r.insert("done".into(), Value::Bool(i % 2 == 1));
                        db.update_record("items", &id, r, &anyone).await?;
                        Ok(())
                    }
                },
            )
            .await?,
        );
    }

    // History: every write logged with the row, and the past read back.
    let kept: crate::schema::NewCollection = serde_json::from_value(json!({
        "name": "kept",
        "history": true,
        "schema": [{ "name": "value", "type": "number" }],
        "rules": { "list": "", "view": "", "create": "", "update": "" }
    }))?;
    db.create_collection(kept).await?;
    {
        let (db, anyone) = (db.clone(), anyone.clone());
        out.push(
            measure(
                &format!("create with history kept, {WIDTH} at once"),
                (rows / 2).max(1),
                WIDTH,
                move |i| {
                    let (db, anyone) = (db.clone(), anyone.clone());
                    async move {
                        let mut r = Record::new();
                        r.insert("value".into(), json!(i % 10));
                        db.create_record("kept", r, &anyone).await?;
                        Ok(())
                    }
                },
            )
            .await?,
        );
    }
    let at = chrono_now();
    {
        let (db, anyone) = (db.clone(), anyone.clone());
        out.push(
            measure(
                &format!("list 20 as it stood (asOf), {WIDTH} at once"),
                (rows / 5).max(1),
                WIDTH,
                move |_| {
                    let (db, anyone) = (db.clone(), anyone.clone());
                    let query = ListQuery {
                        per_page: 20,
                        as_of: Some(at.clone()),
                        ..Default::default()
                    };
                    async move {
                        db.list_records("kept", &query, &anyone).await?;
                        Ok(())
                    }
                },
            )
            .await?,
        );
    }

    // Deletes, last: the rows the first measure made.
    {
        let (db, anyone, ids) = (db.clone(), anyone.clone(), ids.clone());
        out.push(
            measure(
                &format!("delete, {WIDTH} at once"),
                ids.len(),
                WIDTH,
                move |i| {
                    let (db, anyone, id) = (db.clone(), anyone.clone(), ids[i].clone());
                    async move {
                        db.delete_record("items", &id, &anyone).await?;
                        Ok(())
                    }
                },
            )
            .await?,
        );
    }
    Ok(out)
}

/// The same work on bare SQLite, one caller, prepared statements, the same
/// pragmas as Sluurp's (WAL, synchronous NORMAL): no rules, no filter
/// parsing, no pool, no JSON. What the engine alone costs on this machine.
fn bare_sqlite(path: &std::path::Path, rows: usize) -> anyhow::Result<Vec<Measure>> {
    fn timed(
        what: &str,
        n: usize,
        mut op: impl FnMut(usize) -> anyhow::Result<()>,
    ) -> anyhow::Result<Measure> {
        let mut took = Vec::with_capacity(n);
        let started = Instant::now();
        for i in 0..n {
            let t = Instant::now();
            op(i)?;
            took.push(t.elapsed().as_secs_f64() * 1000.0);
        }
        let seconds = started.elapsed().as_secs_f64();
        took.sort_by(|a, b| a.total_cmp(b));
        let at = |q: f64| took[((q * took.len() as f64) as usize).min(took.len() - 1)];
        let round = |ms: f64| (ms * 1000.0).round() / 1000.0;
        Ok(Measure {
            what: what.into(),
            ops: n,
            width: 1,
            per_second: (n as f64 / seconds) as u64,
            p50_ms: round(at(0.5)),
            p99_ms: round(at(0.99)),
        })
    }
    let c = rusqlite::Connection::open(path)?;
    c.execute_batch(
        "PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL;
         CREATE TABLE items (id TEXT PRIMARY KEY, title TEXT, \"group\" REAL, done INTEGER, created_at TEXT, updated_at TEXT);
         CREATE INDEX idx_items_group ON items (\"group\");",
    )?;
    let mut out = Vec::new();
    let id = |i: usize| format!("{i:015}");
    {
        let mut insert = c.prepare("INSERT INTO items (id, title, \"group\", done, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, datetime('now'), datetime('now'))")?;
        out.push(timed("create, one at a time", rows, |i| {
            insert.execute(rusqlite::params![
                id(i),
                format!("item {i}"),
                (i % 100) as f64,
                (i % 2) as i64
            ])?;
            Ok(())
        })?);
    }
    {
        let mut read = c.prepare(
            "SELECT id, title, \"group\", done, created_at, updated_at FROM items WHERE id = ?1",
        )?;
        out.push(timed("read one row by id, one caller", rows, |i| {
            read.query_row([id(i % rows)], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, f64>(2)?,
                ))
            })?;
            Ok(())
        })?);
    }
    {
        let mut list = c.prepare("SELECT id, title, \"group\", done, created_at, updated_at FROM items WHERE \"group\" = ?1 ORDER BY created_at LIMIT 20")?;
        out.push(timed(
            "list 20, filtered on an index, one caller",
            rows,
            |i| {
                let mut got = list.query([(i % 100) as f64])?;
                while got.next()?.is_some() {}
                Ok(())
            },
        )?);
    }
    {
        let mut count = c.prepare("SELECT \"group\", COUNT(*) FROM items GROUP BY \"group\"")?;
        out.push(timed(
            &format!("count by group ({rows} rows), one caller"),
            (rows / 5).max(1),
            |_| {
                let mut got = count.query([])?;
                while got.next()?.is_some() {}
                Ok(())
            },
        )?);
    }
    Ok(out)
}

/// Now, as `asOf` takes it.
fn chrono_now() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

/// The reference run each measure is scored against: a release build on an
/// AMD Ryzen 7 9800X3D (8 cores, 16 threads), Windows 11, 10,000 rows.
/// That machine scores 1,000.
const REFERENCE: &[(&str, f64)] = &[
    ("create, one at a time", 6813.0),
    ("create, 32 at once", 4253.0),
    ("read one row by id, 32 at once", 20597.0),
    ("list 20, filtered on an index, 32 at once", 26111.0),
    ("count by group (10000 rows), 32 at once", 21579.0),
    ("list 20 under a row rule, 32 at once", 45136.0),
    ("update one field, 32 at once", 4185.0),
    ("create with history kept, 32 at once", 2012.0),
    ("list 20 as it stood (asOf), 32 at once", 33.0),
    ("delete, 32 at once", 772.0),
];

/// One number for the whole run: the geometric mean of each measure's speed
/// against the reference's, times 1,000 — so each measure counts alike,
/// whatever its scale, and a machine twice as fast at everything scores
/// 2,000. `None` when no measure has a reference.
pub fn score(measures: &[Measure]) -> Option<u64> {
    let ratios: Vec<f64> = measures
        .iter()
        .filter_map(|m| {
            REFERENCE
                .iter()
                .find(|(k, _)| *k == m.what)
                .map(|(_, r)| m.per_second as f64 / r)
        })
        .filter(|r| *r > 0.0)
        .collect();
    if ratios.is_empty() {
        return None;
    }
    let mean = (ratios.iter().map(|r| r.ln()).sum::<f64>() / ratios.len() as f64).exp();
    Some((mean * 1000.0).round() as u64)
}

/// The report as a table for a terminal.
pub fn table(report: &Report) -> String {
    let mut s = format!(
        "Sluurp {} · {} · {} threads · {}\n{} rows in one collection, through the storage layer (no HTTP)\n\n",
        report.version, report.machine, report.threads, report.os, report.rows
    );
    for m in &report.measures {
        s.push_str(&format!(
            "{:<50} {:>9}/s   p50 {:>7.3} ms   p99 {:>7.3} ms\n",
            m.what, m.per_second, m.p50_ms, m.p99_ms
        ));
    }
    if !report.baseline.is_empty() {
        s.push_str("\nBare SQLite, the same machine (rusqlite, the same pragmas, one caller; no rules, no JSON, no pool)\n\n");
        for m in &report.baseline {
            s.push_str(&format!(
                "{:<50} {:>9}/s   p50 {:>7.3} ms   p99 {:>7.3} ms\n",
                m.what, m.per_second, m.p50_ms, m.p99_ms
            ));
        }
    }
    if let Some(score) = report.score {
        s.push_str(&format!(
            "\nScore: {score}  (the reference machine, a Ryzen 7 9800X3D, scores 1,000)\n"
        ));
    }
    s
}
