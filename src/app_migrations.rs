//! An app's migrations: `migrations/` beside its pages, run in order, each
//! once, as Flyway runs them.
//!
//! ```text
//! migrations/
//!   V1__init.json          collections (and records), as schema.json has them
//!   V2__trips.json         a new collection, or fields added to one
//!   V3__split_names.js     data moved, filled, renamed — with ctx.collection()
//!   V4__tidy.sql           SQL, when that is the simplest thing to say
//!   R__views.sql           repeatable: again whenever its text changes
//! ```
//!
//! Demo data — a sample company, people, posts — stays out of `migrations/`: it goes in `demo/` beside it, named
//! the same way, and is made only on a server started with `SLUURP_DEMO=1`. Its files run in among the others, by
//! version, so a later migration that reshapes data reshapes the demo's too; a real install never sees them.
//!
//! A versioned file (`V<version>__<words>`) runs once, in version order
//! (`V1_1` after `V1`, before `V2`); what ran is kept in `__app_migrations`
//! in `__app_migrations`, for auditing: its text as it ran and that text's
//! SHA-256 (`content`, `checksum`; line endings as `\n`, so the one checks
//! the other), when, how long it took, how (`ran`, `baseline`) and which
//! Sluurp did it. `sluurp migrate --history` lists it. A version that ran is
//! skipped, always: a file changed after it ran is not run again, and the
//! change is recorded beside it (`changed`, `changed_content`,
//! `changed_checksum`) and said in the log, so a fixed first file serves new
//! databases while old ones keep what they did. A repeatable
//! file (`R__<words>`) runs after the versioned ones, and again each time
//! its text changes.
//!
//! * `.json` is an import document, as `schema.json` is — the first one
//!   usually is the app's `schema.json` — its collections brought in as
//!   `sluurp schema apply` would (added, changed, nothing dropped), then its
//!   records. A record whose id is `"$id_<name>"` gets one the server makes,
//!   and that text anywhere else in the document stands for it (see
//!   `api::apply_import`). Or a patch, `{ "patch": … }`: a JSON merge patch (RFC 7386)
//!   over the data model by name, which is how a later version says what
//!   changed —
//!
//!   ```json
//!   { "patch": {
//!       "trips": { "fields": { "price": { "type": "number" }, "old_note": null } },
//!       "invoices": null
//!   } }
//!   ```
//!
//!   A field or collection given is added or changed; one given `null` is
//!   taken away, with what it held — the one kind of migration that drops
//!   anything, because it says so by name.
//! * `.sql` runs as one script, in one transaction.
//! * `.js` and `.ts` export a default function, run in the sandbox as a job
//!   is, with the job's `ctx`: `ctx.collection("trips").update(…)`, as a
//!   superuser. What it returns, if it is a document (`{ records: … }`, a
//!   `patch`), goes in as a `.json` file's would: the way to make a lot of
//!   data, which the sandbox's five seconds would not see written one
//!   record at a time.
//!
//! # All or nothing
//!
//! Before the first migration that is due, the database is snapshotted, as a
//! backup is: `snapshots/<when>-migration/`. Then they run, in order, each
//! recorded as it finishes. If one fails, the snapshot is put back — the
//! schema, the data and the record of what ran, as they were before this
//! run — and the error says which file. So a `.json` file's collections
//! and records, and every write a `.js` file made before it threw, go with
//! it, as do the versions before it in the same run: an app starts with all
//! of its migrations or none of the new ones. The snapshot is kept, a
//! backup from just before the upgrade.
//!
//! Migrations run when the server starts, before the app's agents, and with
//! `sluurp migrate`.

use crate::api::ImportDoc;
use crate::error::{Error, Result};
use crate::storage::Storage;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// One file in `migrations/`.
#[derive(Debug, Clone)]
pub struct Migration {
    /// `1.1` for `V1_1__x`; `R` for a repeatable one.
    pub version: String,
    /// For ordering: `V1_1` is `[1, 1]`.
    order: Vec<u64>,
    pub description: String,
    pub file: PathBuf,
    pub checksum: String,
    /// The text the checksum is of: the file, line endings as `\n`.
    pub content: String,
    pub repeatable: bool,
}

/// What a run did.
#[derive(Debug, Default, serde::Serialize)]
pub struct Report {
    pub applied: Vec<String>,
    pub pending: Vec<String>,
    /// Files that ran before and have changed since: skipped, and noted.
    pub changed: Vec<String>,
    /// The snapshot taken before they ran, when any did.
    pub snapshot: Option<PathBuf>,
}

const TABLE: &str = "CREATE TABLE IF NOT EXISTS __app_migrations (
    app TEXT NOT NULL,
    version TEXT NOT NULL,
    description TEXT NOT NULL,
    file TEXT NOT NULL,
    checksum TEXT NOT NULL,
    applied TEXT NOT NULL,
    PRIMARY KEY (app, version, description)
)";

/// Whether this server makes the apps' demo data (`demo/` beside `migrations/`): `SLUURP_DEMO` set, and not `0`.
pub fn wants_demo() -> bool {
    std::env::var("SLUURP_DEMO").is_ok_and(|v| !v.is_empty() && v != "0" && v != "false")
}

/// The files in `dir`, an app's `migrations/`, in the order they run.
pub fn discover(dir: &Path) -> Result<Vec<Migration>> {
    discover_with(dir, wants_demo())
}

/// The files in `dir`, and in the `demo/` beside it when `demo`, in the order they run.
pub fn discover_with(dir: &Path, demo: bool) -> Result<Vec<Migration>> {
    let mut found = Vec::new();
    // A plugin's from the store (see `vfs`), the app's own from its folder; and, where demo data is wanted
    // (`SLUURP_DEMO`), the `demo/` beside it, its versions in among the others.
    let entries = crate::vfs::read_dir(dir).into_iter().chain(if demo { crate::vfs::read_dir(&dir.with_file_name("demo")) } else { Vec::new() });
    for entry in entries {
        let path = entry.path();
        if entry.is_dir() {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        let Some((stem, extension)) = name.rsplit_once('.') else {
            continue;
        };
        // A declaration (V3__columns.d.ts, shipped with a sealed plugin) is no migration.
        if !matches!(extension, "json" | "sql" | "js" | "ts") || name.ends_with(".d.ts") {
            continue;
        }
        let Some((head, description)) = stem.split_once("__") else {
            return Err(Error::bad(format!(
                "migrations/{name}: not V<version>__<words> or R__<words>"
            )));
        };
        let (repeatable, version, order) = if head == "R" {
            (true, "R".to_string(), vec![u64::MAX])
        } else if let Some(v) = head.strip_prefix('V').or_else(|| head.strip_prefix('v')) {
            let order: Option<Vec<u64>> = v.split(['_', '.']).map(|p| p.parse().ok()).collect();
            let Some(order) = order.filter(|o| !o.is_empty()) else {
                return Err(Error::bad(format!(
                    "migrations/{name}: {v:?} is not a version like 1, 2 or 1_1"
                )));
            };
            (
                false,
                order
                    .iter()
                    .map(u64::to_string)
                    .collect::<Vec<_>>()
                    .join("."),
                order,
            )
        } else {
            return Err(Error::bad(format!(
                "migrations/{name}: not V<version>__<words> or R__<words>"
            )));
        };
        let bytes = crate::vfs::read(&path)
            .map_err(|e| Error::Other(anyhow::anyhow!("reading {}: {e}", path.display())))?;
        // Line endings do not make a different migration: a checkout on
        // Windows and one on Linux are the same file.
        let normal: Vec<u8> = bytes.iter().copied().filter(|b| *b != b'\r').collect();
        found.push(Migration {
            version,
            order,
            description: description.replace('_', " "),
            content: String::from_utf8_lossy(&normal).into_owned(),
            checksum: Sha256::digest(&normal)
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect(),
            file: path,
            repeatable,
        });
    }
    found.sort_by(|a, b| {
        a.order
            .cmp(&b.order)
            .then(a.description.cmp(&b.description))
    });
    for pair in found.windows(2) {
        if !pair[0].repeatable && pair[0].order == pair[1].order {
            return Err(Error::bad(format!(
                "two migrations are version {}: {} and {}",
                pair[0].version,
                pair[0].file.display(),
                pair[1].file.display()
            )));
        }
    }
    Ok(found)
}

/// Run what has not run from `dir`, for `app` (`""` for the app at `/`).
/// With `plan`, only say what would run.
/// Run what is due. `snapshot` is where the database is copied first, to be
/// put back if one fails (see "All or nothing"); `None` runs without one.
/// `root` is the app the migrations are of, whose plugins take their sections (`conversations`, `pages`): migrations
/// beside the app rather than in it say nothing of it themselves.
pub async fn run(
    db: Arc<dyn Storage>,
    app: &str,
    dir: &Path,
    sys: &crate::sys::Sys,
    plan: bool,
    snapshot: Option<PathBuf>,
    root: Option<&Path>,
) -> Result<Report> {
    let migrations = discover(dir)?;
    let mut report = Report::default();
    if migrations.is_empty() {
        return Ok(report);
    }
    db.sql_script(TABLE).await?;
    // A run stopped before it finished (the process killed, the machine off) left part of its work
    // behind, and no undo: its snapshot goes back first, so this run starts from what was there.
    if !plan {
        let stopped = db.sql_rows("SELECT snapshot, started FROM __app_migrations_running WHERE app = ?1", vec![app.into()]).await?;
        if let Some(row) = stopped.first() {
            let path = PathBuf::from(row["snapshot"].as_str().unwrap_or_default());
            if !path.is_file() {
                return Err(Error::Other(anyhow::anyhow!(
                    "migrations were stopped part way on {} and their snapshot, {}, is gone: put a backup back (sluurp restore) before starting again",
                    row["started"].as_str().unwrap_or_default(),
                    path.display()
                )));
            }
            tracing::warn!(app, snapshot = %path.display(), "migrations were stopped part way last time: the database is put back as it was before them, and they run again");
            db.restore(path).await?;
            db.sql_script(TABLE).await?;
        }
    }
    ledger(&db).await?;
    let done = db
        .sql_rows(
            "SELECT version, description, checksum, changed_checksum FROM __app_migrations WHERE app = ?1",
            vec![app.into()],
        )
        .await?;
    let ran = |m: &Migration| {
        done.iter().find(|r| {
            r["version"] == m.version.as_str() && r["description"] == m.description.as_str()
        })
    };
    // What is due, decided before anything runs. A version that ran is
    // skipped even if its file has changed since; the change is noted.
    let mut due = Vec::new();
    for m in &migrations {
        let label = m
            .file
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default()
            .to_string();
        match ran(m) {
            Some(r) if r["checksum"] == m.checksum.as_str() => continue,
            Some(r) if !m.repeatable => {
                if r["changed_checksum"] != m.checksum.as_str() && !plan {
                    tracing::warn!(app, migration = %label, "changed after it ran: skipped, as it ran; the change is noted");
                    db.sql_batch(vec![(
                        "UPDATE __app_migrations SET changed = ?1, changed_checksum = ?2, changed_content = ?3 WHERE app = ?4 AND version = ?5 AND description = ?6".into(),
                        vec![sys.clock.now().into(), m.checksum.clone().into(), m.content.clone().into(), app.into(), m.version.clone().into(), m.description.clone().into()],
                    )])
                    .await?;
                }
                report.changed.push(label);
                continue;
            }
            _ => {}
        }
        due.push((m, label));
    }
    if plan {
        report.pending = due.into_iter().map(|(_, label)| label).collect();
        return Ok(report);
    }
    if due.is_empty() {
        return Ok(report);
    }
    if let Some(path) = &snapshot {
        db.snapshot(path.clone()).await?;
        tracing::info!(app, snapshot = %path.display(), "snapshot before migrating");
        report.snapshot = Some(path.clone());
        // Said after the snapshot, so the snapshot does not have it: put back, it is gone with the rest.
        db.sql_batch(vec![(
            "INSERT OR REPLACE INTO __app_migrations_running (app, snapshot, started) VALUES (?1, ?2, ?3)".into(),
            vec![app.into(), path.to_string_lossy().into_owned().into(), sys.clock.now().into()],
        )])
        .await?;
    }
    for (m, label) in due {
        if let Err(e) = migrate_one(&db, app, m, &label, sys, root).await {
            let Some(path) = &snapshot else {
                return Err(Error::Other(anyhow::anyhow!("migrations/{label}: {e}")));
            };
            return Err(match db.restore(path.clone()).await {
                Ok(()) => Error::Other(anyhow::anyhow!(
                    "migrations/{label}: {e}; the database is back as it was before this run (from {})",
                    path.display()
                )),
                Err(undo) => Error::Other(anyhow::anyhow!(
                    "migrations/{label}: {e}; and putting the snapshot back failed too ({undo}): stop the server and copy {} over the project's file",
                    path.display()
                )),
            });
        }
        report.applied.push(label);
    }
    if snapshot.is_some() {
        db.sql_batch(vec![("DELETE FROM __app_migrations_running WHERE app = ?1".into(), vec![app.into()])]).await?;
    }
    Ok(report)
}

/// A database that already has what the files up to `upto` make (made
/// before it kept a record, or by hand): those files recorded as run,
/// without running them, as Flyway's baseline does. Later ones then run as
/// usual. Answers the files recorded.
pub async fn baseline(db: Arc<dyn Storage>, app: &str, dir: &Path, sys: &crate::sys::Sys, upto: &str) -> Result<Vec<String>> {
    let migrations = discover(dir)?;
    let upto = upto.trim_start_matches(['V', 'v']);
    if !migrations.iter().any(|m| !m.repeatable && m.version == upto) {
        return Err(Error::bad(format!("no migration V{upto} in {}", dir.display())));
    }
    db.sql_script(TABLE).await?;
    ledger(&db).await?;
    let done = db
        .sql_rows("SELECT version, description FROM __app_migrations WHERE app = ?1", vec![app.into()])
        .await?;
    let mut recorded = Vec::new();
    for m in migrations.iter().filter(|m| !m.repeatable) {
        let label = m.file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let known = done.iter().any(|r| r["version"] == m.version.as_str() && r["description"] == m.description.as_str());
        if !known {
            db.sql_batch(vec![(
                "INSERT OR REPLACE INTO __app_migrations (app, version, description, file, checksum, applied, how, sluurp, content) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'baseline', ?7, ?8)".into(),
                vec![app.into(), m.version.clone().into(), m.description.clone().into(), label.clone().into(), m.checksum.clone().into(), sys.clock.now().into(), env!("CARGO_PKG_VERSION").into(), m.content.clone().into()],
            )])
            .await?;
            recorded.push(label);
        }
        if m.version == upto {
            break;
        }
    }
    Ok(recorded)
}

/// One file, run and recorded.
async fn migrate_one(
    db: &Arc<dyn Storage>,
    app: &str,
    m: &Migration,
    label: &str,
    sys: &crate::sys::Sys,
    root: Option<&Path>,
) -> Result<()> {
    let started = std::time::Instant::now();
    apply(db.clone(), m, label, root).await?;
    let took = started.elapsed().as_millis() as i64;
    db.sql_batch(vec![(
        "INSERT OR REPLACE INTO __app_migrations (app, version, description, file, checksum, applied, took_ms, how, sluurp, content) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'ran', ?8, ?9)".into(),
        vec![app.into(), m.version.clone().into(), m.description.clone().into(), label.into(), m.checksum.clone().into(), sys.clock.now().into(), took.into(), env!("CARGO_PKG_VERSION").into(), m.content.clone().into()],
    )])
    .await?;
    tracing::info!(app, migration = %label, "migrated");
    Ok(())
}

/// The ledger's columns beyond the first ones, added to a table made before
/// them: how long a file took, how it got there (`ran`, `baseline`), the
/// Sluurp that did it, its text as it ran, and a change to its file seen
/// after it ran (when, the new text, its checksum).
async fn ledger(db: &Arc<dyn Storage>) -> Result<()> {
    let have: Vec<String> = db
        .sql_rows("SELECT name FROM pragma_table_info('__app_migrations')", vec![])
        .await?
        .iter()
        .filter_map(|r| r["name"].as_str().map(str::to_string))
        .collect();
    for (name, kind) in [
        ("took_ms", "INTEGER"),
        ("how", "TEXT"),
        ("sluurp", "TEXT"),
        ("content", "TEXT"),
        ("changed", "TEXT"),
        ("changed_checksum", "TEXT"),
        ("changed_content", "TEXT"),
    ] {
        if !have.iter().any(|h| h == name) {
            db.sql_script(&format!("ALTER TABLE __app_migrations ADD COLUMN {name} {kind}")).await?;
        }
    }
    Ok(())
}

/// What ran for `app`, oldest first: each file, when, how long, how, by which
/// Sluurp, its checksum, and whether its file has changed since.
pub async fn history(db: Arc<dyn Storage>, app: &str) -> Result<Vec<serde_json::Value>> {
    db.sql_script(TABLE).await?;
    ledger(&db).await?;
    let rows = db
        .sql_rows(
            "SELECT file, version, applied, took_ms, how, sluurp, checksum, changed FROM __app_migrations WHERE app = ?1 ORDER BY applied, rowid",
            vec![app.into()],
        )
        .await?;
    Ok(rows.into_iter().map(serde_json::Value::Object).collect())
}

/// What a migration's writes say wrote them: `migration:V2`, `migration:R__views`.
fn actor_of(m: &Migration) -> String {
    if m.repeatable { format!("migration:R__{}", m.description) } else { format!("migration:V{}", m.version) }
}

async fn apply(db: Arc<dyn Storage>, m: &Migration, label: &str, root: Option<&Path>) -> Result<()> {
    // The app the migrations are of, as the caller says, else the one the file is in (`app/migrations/V1__x.json`):
    // its plugins take their sections.
    let root = root.map(Path::to_path_buf).or_else(|| m.file.parent().and_then(Path::parent).map(Path::to_path_buf));
    let text =
        crate::vfs::read_to_string(&m.file).map_err(|e| Error::Other(anyhow::anyhow!("{e}")))?;
    match m
        .file
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or_default()
    {
        "json" => {
            let value: serde_json::Value =
                serde_json::from_str(&text).map_err(|e| Error::bad(format!("not JSON: {e}")))?;
            crate::storage::ACTOR.scope(actor_of(m), apply_doc(&db, value, root.as_deref())).await
        }
        "sql" => db.sql_script(&text).await,
        _ => {
            // Linked with what it imports (`../server/core.ts`), read from beside its folder, as server code is.
            // The folder the migrations folder is in, whichever app they are of: a plugin's own, for a plugin's.
            let base = m.file.parent().and_then(Path::parent).map(Path::to_path_buf).unwrap_or_default();
            let entry = format!("migrations/{}", m.file.file_name().and_then(|n| n.to_str()).unwrap_or(label));
            let reader = |p: String| -> futures::future::BoxFuture<'_, Option<String>> {
                let at = base.join(&p);
                Box::pin(async move { crate::vfs::read_to_string(&at).ok() })
            };
            let source = Box::pin(crate::server_link::link(&entry, text, &reader)).await;
            let outcome = crate::functions::invoke(
                db.clone(),
                source,
                crate::functions::Invocation {
                    params: None,
                    path: None,
                    ip: None,
                    app_root: None,
                    http: None,
                    headers: None,
                    name: format!("migrations/{label}"),
                    method: "MIGRATE".into(),
                    query: serde_json::Value::Null,
                    body: serde_json::json!({ "version": m.version, "description": m.description }),
                    auth: crate::auth::Auth { actor: Some(actor_of(m)), ..crate::auth::Auth::superuser() },
                    project: crate::projects::DEFAULT_PROJECT.into(),
                    mail: None,
                },
            )
            .await?;
            if outcome.status >= 400 {
                return Err(Error::Other(anyhow::anyhow!(
                    "returned {}: {}",
                    outcome.status,
                    outcome.body
                )));
            }
            // What it returned, if that is a document — records it made up,
            // a patch it computed — goes in as a `.json` file's would: in
            // Rust, in relation order, and not against the sandbox's clock.
            let said = outcome.body;
            if [
                "patch",
                "collections",
                "records",
                "conversations",
                "feeds",
                "posts",
                "pages",
                "settings",
            ]
            .iter()
            .any(|k| said.get(k).is_some())
            {
                apply_doc(&db, said, root.as_deref()).await?;
            }
            Ok(())
        }
    }
}

/// An import document or a patch (see the module's notes), from a `.json`
/// file or what a `.js` one returned: the patch first, then collections,
/// then records — a version's data model and its data together.
/// An `outbound` block: the rules replaced (`rules`), or added to and taken from (`add`, `remove`), and
/// Only these turned on or off (`only`).
pub async fn apply_outbound(db: &dyn Storage, out: &serde_json::Value) -> Result<()> {
    let list = |v: &serde_json::Value| -> Vec<String> {
        match v {
            serde_json::Value::String(s) => s.lines().map(str::to_string).collect(),
            serde_json::Value::Array(a) => a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect(),
            _ => Vec::new(),
        }
    };
    let now = db.setting(crate::webapi::RULES_SETTING).await?.unwrap_or_default();
    let base = match out.get("rules") {
        Some(r) => list(r).join("\n"),
        None => now,
    };
    let rules = crate::webapi::edit_rules(&base, &out.get("add").map(list).unwrap_or_default(), &out.get("remove").map(list).unwrap_or_default());
    db.put_setting(crate::webapi::RULES_SETTING, &rules).await?;
    if let Some(only) = out.get("only").and_then(serde_json::Value::as_bool) {
        db.put_setting(crate::webapi::LOCKED_SETTING, if only { "1" } else { "" }).await?;
    }
    Ok(())
}

async fn apply_doc(arc: &Arc<dyn Storage>, mut value: serde_json::Value, root: Option<&Path>) -> Result<()> {
    let db: &dyn Storage = arc.as_ref();
    // Sections named for the app's plugins (`{ "content": { "collections": ["articles"], "locales": ["en", "fr"] } }`):
    // each given to its plugin's migrate.ts once the file's own collections are there.
    let sections: Vec<(String, String, serde_json::Value)> = match (root, value.as_object_mut()) {
        (Some(root), Some(o)) => crate::plugin_calls::sections(root).into_iter().filter_map(|(key, p)| o.remove(&key).map(|v| (key, p, v))).collect(),
        _ => Vec::new(),
    };
    if let Some(patch) = value.as_object_mut().and_then(|o| o.remove("patch")) {
        apply_patch(db, &patch).await?;
    }
    // What server code may fetch: `{ "outbound": { "rules": [...] | "add": [...], "remove": [...], "only": true } }`,
    // the rules as Settings and `sluurp outbound` write them (see `webapi::verdict`).
    if let Some(out) = value.as_object_mut().and_then(|o| o.remove("outbound")) {
        apply_outbound(db, &out).await?;
    }
    // Where the app's pages may connect: `{ "connections": { "mode": "enforce", "allow": ["https://api.example.com/*"] } }`.
    if let Some(c) = value.as_object_mut().and_then(|o| o.remove("connections")) {
        let p: crate::connections::Policy = serde_json::from_value(c).map_err(|e| Error::bad(format!("connections: {e}")))?;
        crate::connections::set(db, p).await?;
    }
    let collections: Vec<crate::schema::NewCollection> = match value.as_object_mut().and_then(|o| o.remove("collections")) {
        Some(c) => serde_json::from_value(c).map_err(|e| Error::bad(format!("not an import document: {e}")))?,
        None => Vec::new(),
    };
    // Checked as a document, and kept as JSON: its placeholders are resolved wherever they are.
    let doc: ImportDoc = serde_json::from_value(value.clone())
        .map_err(|e| Error::bad(format!("not an import document: {e}")))?;
    if !collections.is_empty() {
        crate::schema_sync::apply(db, collections, false).await?;
    }
    let mut ids = std::collections::HashMap::new();
    // Anything besides collections: records, settings, and sections for plugins (refused when none takes them).
    if !(doc.records.is_empty() && doc.settings.is_empty() && doc.others.keys().all(|k| k.starts_with('$') || k.starts_with("//"))) {
        // Records go in relation order, so a class is there before the
        // absences that point at it; the import skips collections that
        // exist, and only reads the order.
        let made = db.list_collections().await?;
        let ordered: Vec<serde_json::Value> = in_relation_order(&made)
            .into_iter()
            // Sluurp's own (`_superusers`) are not the import's to name.
            .filter(|c| !c.name.starts_with('_'))
            .filter_map(|c| serde_json::to_value(c).ok())
            .collect();
        value["collections"] = serde_json::Value::Array(ordered);
        ids = crate::api::apply_import_value_ids(db, value).await?.1;
    }
    // Then the plugins' sections, the records' `$id_` placeholders put in: a conversation's people, made above.
    for (key, plugin, mut section) in sections {
        crate::api::resolve_deep(&mut section, &ids);
        // Boxed: the plugin's runtime is a deep future of its own.
        if !Box::pin(crate::plugin_calls::migrate_section(arc.clone(), root.expect("sections come with a root"), &plugin, &key, section)).await? {
            return Err(Error::bad(format!("the {plugin} plugin takes no migration section (it has no migrate.ts)")));
        }
    }
    Ok(())
}

/// Collections so that each comes after the ones its relations point at:
/// a class before the absences that name it. A cycle (a class naming its
/// teacher, a user naming their class) is broken where it is met; the
/// import sees to those records itself.
fn in_relation_order(all: &[crate::schema::Collection]) -> Vec<&crate::schema::Collection> {
    fn visit<'a>(
        c: &'a crate::schema::Collection,
        all: &'a [crate::schema::Collection],
        seen: &mut Vec<String>,
        out: &mut Vec<&'a crate::schema::Collection>,
    ) {
        if seen.contains(&c.name) {
            return;
        }
        seen.push(c.name.clone());
        for target in c.schema.iter().filter_map(|f| f.relation.as_deref()) {
            if let Some(t) = all.iter().find(|x| x.name == target) {
                visit(t, all, seen, out);
            }
        }
        out.push(c);
    }
    let (mut seen, mut out) = (Vec::new(), Vec::new());
    for c in all {
        visit(c, all, &mut seen, &mut out);
    }
    out
}

/// The data model by name: `{ collection: { ..., "fields": { field: {...} } } }`.
fn by_name(collection: &serde_json::Value) -> serde_json::Value {
    let mut c = collection.clone();
    let fields: serde_json::Map<String, serde_json::Value> = c["schema"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|f| Some((f["name"].as_str()?.to_string(), f.clone())))
                .collect()
        })
        .unwrap_or_default();
    if let Some(o) = c.as_object_mut() {
        o.remove("schema");
        o.insert("fields".into(), serde_json::Value::Object(fields));
    }
    c
}

/// And back: fields in the order they were, new ones after.
fn by_list(name: &str, collection: &serde_json::Value) -> serde_json::Value {
    let mut c = collection.clone();
    let fields: Vec<serde_json::Value> = c["fields"]
        .as_object()
        .map(|o| {
            o.iter()
                .map(|(k, f)| {
                    let mut f = f.clone();
                    f["name"] = serde_json::Value::String(k.clone());
                    f
                })
                .collect()
        })
        .unwrap_or_default();
    if let Some(o) = c.as_object_mut() {
        o.remove("fields");
        o.insert("schema".into(), serde_json::Value::Array(fields));
        o.insert("name".into(), serde_json::Value::String(name.to_string()));
    }
    c
}

/// RFC 7386: an object merges into an object, `null` takes away, anything
/// else replaces.
fn merge(target: &mut serde_json::Value, patch: &serde_json::Value) {
    match (target.as_object_mut(), patch.as_object()) {
        (Some(t), Some(p)) => {
            for (k, v) in p {
                if v.is_null() {
                    t.remove(k);
                } else {
                    merge(t.entry(k.clone()).or_insert(serde_json::Value::Null), v);
                }
            }
        }
        _ => *target = patch.clone(),
    }
}

async fn apply_patch(db: &dyn Storage, patch: &serde_json::Value) -> Result<()> {
    let Some(changes) = patch.as_object() else {
        return Err(Error::bad("a patch is an object of collections by name"));
    };
    let current = db.list_collections().await?;
    let mut wanted = Vec::new();
    let mut dropping: Vec<&crate::schema::Collection> = Vec::new();
    for (name, change) in changes {
        let now = current.iter().find(|c| &c.name == name);
        if change.is_null() {
            dropping.extend(now);
            continue;
        }
        let mut model = match now {
            Some(c) => by_name(&serde_json::to_value(c).map_err(|e| Error::Other(e.into()))?),
            None => serde_json::json!({ "fields": {} }),
        };
        merge(&mut model, change);
        // Fields named in the patch, and the patch's order for new ones.
        if let (Some(fields), Some(said)) = (
            model["fields"].as_object_mut(),
            change["fields"].as_object(),
        ) {
            for (k, v) in said {
                if !v.is_null() && !fields.contains_key(k) {
                    fields.insert(k.clone(), v.clone());
                }
            }
        }
        let collection: crate::schema::NewCollection =
            serde_json::from_value(by_list(name, &model))
                .map_err(|e| Error::bad(format!("{name}, as patched, is not a collection: {e}")))?;
        wanted.push(collection);
    }
    if !wanted.is_empty() {
        // Dropping allowed: a field said `null` is to go.
        crate::schema_sync::apply(db, wanted, true).await?;
    }
    // Collections going together go in the order that lets them: one that
    // another still names waits until that other has gone — enrolments
    // before the optionals they are of, whatever order the patch says them in.
    while !dropping.is_empty() {
        let named = |c: &crate::schema::Collection| {
            dropping.iter().any(|o| {
                o.name != c.name
                    && o.schema
                        .iter()
                        .any(|f| f.relation.as_deref() == Some(c.name.as_str()))
            })
        };
        let Some(at) = dropping.iter().position(|c| !named(c)) else {
            return Err(Error::bad(
                "collections that name each other cannot be dropped together",
            ));
        };
        let gone = dropping.remove(at);
        db.delete_collection(&gone.name).await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_patch_adds_changes_and_takes_away_by_name() {
        let now = serde_json::json!({ "name": "trips", "schema": [{ "name": "title", "type": "text" }, { "name": "note", "type": "text" }], "rules": { "list": "" } });
        let mut model = by_name(&now);
        merge(
            &mut model,
            &serde_json::json!({ "fields": { "price": { "type": "number" }, "note": null }, "rules": { "view": "" } }),
        );
        let back = by_list("trips", &model);
        let names: Vec<&str> = back["schema"]
            .as_array()
            .unwrap()
            .iter()
            .map(|f| f["name"].as_str().unwrap())
            .collect();
        assert_eq!(names, ["title", "price"]);
        assert_eq!(back["rules"], serde_json::json!({ "list": "", "view": "" }));
    }

    #[test]
    fn demo_data_runs_in_among_the_migrations_only_when_wanted() {
        let root = std::env::temp_dir().join(format!("sluurp-demo-migrations-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (dir, demo) = (root.join("migrations"), root.join("demo"));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&demo).unwrap();
        for name in ["V1__init.json", "V3__reshape.js"] {
            std::fs::write(dir.join(name), "{}").unwrap();
        }
        std::fs::write(demo.join("V2__sample.json"), "{}").unwrap();
        let names = |demo: bool| -> Vec<String> { discover_with(&dir, demo).unwrap().iter().map(|m| m.file.file_name().unwrap().to_string_lossy().into_owned()).collect() };
        assert_eq!(names(true), ["V1__init.json", "V2__sample.json", "V3__reshape.js"]);
        assert_eq!(names(false), ["V1__init.json", "V3__reshape.js"]);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn files_run_in_version_order_and_a_repeatable_one_last() {
        let dir = std::env::temp_dir().join(format!("sluurp-migrations-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        for name in [
            "V2__trips.json",
            "V1__init.json",
            "V1_1__fix.sql",
            "R__views.sql",
            "V10__later.js",
            "V2_10__tenth.sql",
            "V2_1__first.sql",
            "V2_2__second.sql",
            "V2.03__third.sql",
            "notes.md",
        ] {
            std::fs::write(dir.join(name), "{}").unwrap();
        }
        let order: Vec<String> = discover(&dir)
            .unwrap()
            .iter()
            .map(|m| m.file.file_name().unwrap().to_string_lossy().into_owned())
            .collect();
        // By number, not by text: 2.1, 2.2, 2.03, 2.10 (_ or ., leading zeros or not).
        assert_eq!(
            order,
            [
                "V1__init.json",
                "V1_1__fix.sql",
                "V2__trips.json",
                "V2_1__first.sql",
                "V2_2__second.sql",
                "V2.03__third.sql",
                "V2_10__tenth.sql",
                "V10__later.js",
                "R__views.sql"
            ]
        );
        std::fs::write(dir.join("V1__again.sql"), "").unwrap();
        assert!(discover(&dir).is_err(), "two files are version 1");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
