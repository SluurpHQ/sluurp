//! What a project keeps about this server alone, apart from its records: `_node/<project>.db` beside the
//! project's file, attached to each of its connections as `_node`.
//!
//! Its request log and metrics, an OAuth sign-in under way, the swarm's nodes as this one saw them, an app
//! migration it is running, dev tools' plugin files. In a swarm the project's own file is the same on every
//! node, page for page; these differ from node to node, so they live here. SQLite finds a table in an
//! attached database by its bare name when the main one has none, so the code using them names them as before.

use rusqlite::Connection;
use std::path::{Path, PathBuf};

/// The schema name it is attached under: an `--attach` name starts with a letter, so none can take it.
pub const SCHEMA: &str = "_node";

/// Its tables, made as each connection opens: a file lost or new is made again.
const TABLES: &str = "
CREATE TABLE IF NOT EXISTS _node.__logs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  time TEXT NOT NULL,
  method TEXT NOT NULL,
  path TEXT NOT NULL,
  status INTEGER NOT NULL,
  ms INTEGER NOT NULL,
  ip TEXT,
  who TEXT
);
CREATE INDEX IF NOT EXISTS _node.__logs_time ON __logs (time);
CREATE TABLE IF NOT EXISTS _node.__metrics (
  minute INTEGER PRIMARY KEY,
  requests INTEGER NOT NULL,
  errors INTEGER NOT NULL,
  latency_ms_total INTEGER NOT NULL,
  latency_ms_max INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS _node.__nodes (
  id TEXT PRIMARY KEY,
  address TEXT NOT NULL,
  seen TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS _node.__oauth_states (
  state TEXT PRIMARY KEY,
  provider TEXT NOT NULL,
  collection TEXT NOT NULL,
  verifier TEXT NOT NULL,
  redirect TEXT NOT NULL,
  created_at TEXT NOT NULL,
  expires TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS _node.__app_migrations_running (
  app TEXT PRIMARY KEY,
  snapshot TEXT NOT NULL,
  started TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS _node.__plugin_files_local (app TEXT NOT NULL, path TEXT NOT NULL, data TEXT NOT NULL, PRIMARY KEY (app, path));
";

/// The tables above, by name: what a database written before them keeps in its own file (see migration 6).
pub const TABLE_NAMES: [&str; 6] = ["__logs", "__metrics", "__nodes", "__oauth_states", "__app_migrations_running", "__plugin_files_local"];

/// Where a project's file keeps its node's: `<dir>/_node/<project>.db`.
pub fn path_for(db: &Path) -> PathBuf {
    let dir = db.parent().unwrap_or(Path::new("."));
    dir.join(SCHEMA).join(db.file_name().unwrap_or_default())
}

/// On each connection as it opens: the node's file attached (in memory for a database in memory), its tables made.
pub fn on_connect(conn: &Connection, db: Option<&Path>) -> rusqlite::Result<()> {
    let file = match db {
        Some(db) => {
            let path = path_for(db);
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir).map_err(|e| rusqlite::Error::ToSqlConversionFailure(Box::new(e)))?;
            }
            path.to_string_lossy().to_string()
        }
        None => ":memory:".to_string(),
    };
    conn.execute("ATTACH DATABASE ?1 AS _node", [file])?;
    // Lost to a power cut, a last log line or metric is nothing to wait a disk flush for.
    conn.execute_batch("PRAGMA _node.synchronous = NORMAL;")?;
    conn.execute_batch(TABLES)
}

/// Before the pool opens several connections: the file turned to WAL by one (see `SqliteStore::open`).
pub fn prepare(db: &Path) -> rusqlite::Result<()> {
    let conn = Connection::open(db)?;
    on_connect(&conn, Some(db))?;
    conn.execute_batch("PRAGMA _node.journal_mode = WAL;")
}

/// Migration 6: the node's tables, kept until now in the project's file, moved to the node's.
pub fn move_out(conn: &Connection) -> crate::error::Result<()> {
    for t in TABLE_NAMES {
        let there: bool = conn.query_row("SELECT count(*) FROM main.sqlite_schema WHERE type = 'table' AND name = ?1", [t], |r| r.get::<_, i64>(0))? > 0;
        if there {
            conn.execute_batch(&format!("INSERT OR IGNORE INTO _node.\"{t}\" SELECT * FROM main.\"{t}\"; DROP TABLE main.\"{t}\";"))?;
        }
    }
    Ok(())
}
