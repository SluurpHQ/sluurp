//! Sluurp's own tables: the migrations every project's database runs.
//!
//! They are files in `schema/`, named as an app's are (`V1__schema.sql`,
//! `V2__<words>.sql`), embedded in the binary. A version runs once per
//! database and is never run again, even if its file has changed; a change
//! goes in a new version. Most are SQL. A step SQL cannot say (hashing,
//! files, Sluurp's own code) is a Rust function in the same list, `Step::Rust`,
//! named `V<n>__<words>.rs`.
//!
//! What ran is kept in `__migrations`, for auditing: each step's text as it
//! ran (a Rust step's name) and that text's SHA-256, when, how long it took,
//! and which Sluurp ran it.

use crate::error::{Error, Result};
use crate::sys::Sys;
use rusqlite::Connection;
use sha2::{Digest, Sha256};

pub struct Migration {
    pub version: i64,
    /// The file it is, as an app's migration is named: `V1__schema.sql`.
    pub name: &'static str,
    pub step: Step,
}

pub enum Step {
    Sql(&'static str),
    /// For what SQL cannot say. Takes a `&Connection`: whether it runs in a
    /// transaction or a savepoint of one is the runner's business.
    Rust(fn(&Connection, &Sys) -> Result<()>),
}

pub const MIGRATIONS: &[Migration] = &[
    Migration {
        version: 1,
        name: "V1__schema.sql",
        step: Step::Sql(include_str!("schema/V1__schema.sql")),
    },
    Migration {
        version: 2,
        name: "V2__blobs.rs",
        step: Step::Rust(blobs),
    },
    Migration {
        version: 3,
        name: "V3__e2e_passkeys.sql",
        step: Step::Sql(include_str!("schema/V3__e2e_passkeys.sql")),
    },
    Migration {
        version: 4,
        name: "V4__security_log.sql",
        step: Step::Sql(include_str!("schema/V4__security_log.sql")),
    },
    Migration {
        version: 5,
        name: "V5__same_bytes_once.rs",
        step: Step::Rust(same_bytes_once),
    },
    Migration {
        version: 6,
        name: "V6__node_tables_apart.rs",
        step: Step::Rust(node_tables_apart),
    },
    Migration {
        version: 7,
        name: "V7__e2e_asks.sql",
        step: Step::Sql(include_str!("schema/V7__e2e_asks.sql")),
    },
];

/// What is about this server alone (its logs, metrics, sign-ins under way…) moved to its own file (see `node`).
fn node_tables_apart(conn: &Connection, _: &Sys) -> Result<()> {
    super::node::move_out(conn)
}

/// The SHA-256 of some bytes, in hex: what identical uploads are known by.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// Identical bytes kept once. Plugins' blobs point at `__blob_bytes` by their hash, each row keeping its own
/// name, type and owner; stored files note theirs in `__files.sha256`, for an upload of the same to share them.
fn same_bytes_once(conn: &Connection, _: &Sys) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE __blob_bytes (sha256 TEXT PRIMARY KEY, bytes BLOB NOT NULL);
         CREATE TABLE __blobs_new (
           plugin TEXT NOT NULL,
           key TEXT NOT NULL,
           owner TEXT NOT NULL,
           type TEXT NOT NULL,
           size INTEGER NOT NULL,
           sha256 TEXT NOT NULL,
           created_at TEXT NOT NULL,
           PRIMARY KEY (plugin, key)
         );
         ALTER TABLE __files ADD COLUMN sha256 TEXT NOT NULL DEFAULT '';
         CREATE INDEX __files_sha256 ON __files (sha256, content_type);",
    )?;
    let rows: Vec<(String, String, String, String, i64, Vec<u8>, String)> = {
        let mut stmt = conn.prepare("SELECT plugin, key, owner, type, size, bytes, created_at FROM __blobs")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for (plugin, key, owner, kind, size, bytes, at) in rows {
        let sha = sha256_hex(&bytes);
        conn.execute("INSERT OR IGNORE INTO __blob_bytes (sha256, bytes) VALUES (?1, ?2)", rusqlite::params![sha, bytes])?;
        conn.execute(
            "INSERT INTO __blobs_new (plugin, key, owner, type, size, sha256, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![plugin, key, owner, kind, size, sha, at],
        )?;
    }
    conn.execute_batch(
        "DROP TABLE __blobs;
         ALTER TABLE __blobs_new RENAME TO __blobs;
         CREATE INDEX __blobs_owner ON __blobs (owner);
         CREATE INDEX __blobs_sha256 ON __blobs (sha256);",
    )?;
    Ok(())
}

/// Plugins' files in one table, `__blobs` (plugin, key): pages' covers (`cover/<page>`) and boards' pictures
/// (`image/<page>/<id>`) moved into it from their own tables, which go.
fn blobs(conn: &Connection, _: &Sys) -> Result<()> {
    use base64::Engine;
    conn.execute_batch(
        "CREATE TABLE __blobs (
           plugin TEXT NOT NULL,
           key TEXT NOT NULL,
           owner TEXT NOT NULL,
           type TEXT NOT NULL,
           size INTEGER NOT NULL,
           bytes BLOB NOT NULL,
           created_at TEXT NOT NULL,
           PRIMARY KEY (plugin, key)
         );
         CREATE INDEX __blobs_owner ON __blobs (owner);
         INSERT INTO __blobs SELECT 'pages', 'cover/' || page, owner, type, size, bytes, created_at FROM __page_covers;
         DROP TABLE __page_covers;",
    )?;
    let images: Vec<(String, String, String, String, String, String)> = {
        let mut stmt = conn.prepare("SELECT id, page, owner, type, data, created_at FROM __page_images")?;
        let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for (id, page, owner, kind, data, at) in images {
        let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(data) else { continue };
        conn.execute(
            "INSERT INTO __blobs (plugin, key, owner, type, size, bytes, created_at) VALUES ('pages', ?1, ?2, ?3, ?4, ?5, ?6)",
            rusqlite::params![format!("image/{page}/{id}"), owner, kind, bytes.len() as i64, bytes, at],
        )?;
    }
    conn.execute_batch("DROP TABLE __page_images;")?;
    Ok(())
}

pub fn latest_version() -> i64 {
    MIGRATIONS.last().map(|m| m.version).unwrap_or(0)
}

/// A step's text, as the ledger keeps it: the SQL, or a Rust step's name.
fn content_of(m: &Migration) -> &'static str {
    match m.step {
        Step::Sql(sql) => sql,
        Step::Rust(_) => m.name,
    }
}

fn sha256(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Versions this database has applied: version, file, when.
pub fn applied(conn: &Connection) -> Result<Vec<(i64, String, String)>> {
    ensure_ledger(conn)?;
    let mut stmt = conn.prepare("SELECT version, name, applied_at FROM __migrations ORDER BY version")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn ensure_ledger(conn: &Connection) -> Result<()> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS __migrations (
           version INTEGER PRIMARY KEY,
           name TEXT NOT NULL,
           applied_at TEXT NOT NULL,
           took_ms INTEGER NOT NULL,
           sluurp TEXT NOT NULL,
           checksum TEXT NOT NULL,
           content TEXT NOT NULL
         );",
    )?;
    Ok(())
}

/// Apply every version this database has not run. Returns what was applied.
///
/// # Two processes, one file
///
/// A swarm shares a data directory, so two nodes starting together both open
/// the same database and both arrive here. `BEGIN IMMEDIATE` takes the write
/// lock *before* the ledger is read, so the second process waits and then
/// reads a finished ledger instead of an empty one. The connection carries a
/// busy timeout, which is what makes waiting the behaviour rather than an
/// immediate `SQLITE_BUSY`.
///
/// # All of them, or none
///
/// One transaction for the whole run, a savepoint for each step so a failure
/// names the one that failed: a failure halfway leaves the database as it
/// was, not at a version no release ever shipped.
pub fn run(conn: &mut Connection, sys: &Sys) -> Result<Vec<&'static str>> {
    let mut tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    ensure_ledger(&tx)?;

    let done: Vec<i64> = {
        let mut stmt = tx.prepare("SELECT version FROM __migrations")?;
        let rows = stmt.query_map([], |r| r.get(0))?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    if let Some(newer) = done.iter().copied().filter(|v| *v > latest_version()).max() {
        return Err(Error::Other(anyhow::anyhow!(
            "this database has run migration {newer}, but this build only knows up to {}. \
             It was written by a newer Sluurp; upgrade the binary rather than downgrading the data.",
            latest_version()
        )));
    }

    let mut applied = Vec::new();
    for migration in MIGRATIONS.iter().filter(|m| !done.contains(&m.version)) {
        let step = tx.savepoint()?;
        let started = std::time::Instant::now();
        match migration.step {
            Step::Sql(sql) => step.execute_batch(sql).map_err(Error::from),
            Step::Rust(up) => up(&step, sys),
        }
        .map_err(|e| Error::Other(anyhow::anyhow!("migration {} failed: {e}", migration.name)))?;
        let content = content_of(migration);
        step.execute(
            "INSERT INTO __migrations (version, name, applied_at, took_ms, sluurp, checksum, content)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            rusqlite::params![
                migration.version,
                migration.name,
                sys.clock.now(),
                started.elapsed().as_millis() as i64,
                env!("CARGO_PKG_VERSION"),
                sha256(content),
                content
            ],
        )?;
        step.commit()?;
        applied.push(migration.name);
    }

    tx.commit()?;

    // Logged after the commit, because a migration that was rolled back was
    // not applied and saying so would be a lie in the one place somebody
    // looks when a database is wrong.
    for name in &applied {
        tracing::info!(migration = name, "applied migration");
    }
    Ok(applied)
}
