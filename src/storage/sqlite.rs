//! SQLite-backed storage: one database file per project.
//!
//! Collections are real tables, so SQLite's own
//! indexes, uniqueness and query planner do the work. The collection
//! definitions themselves live in the `__collections` system table.

use super::ProjectStats;
use super::{
    AuthLookup, ListQuery, Page, PendingSignIn, Record, Storage, TranslationRow, filter, migrations,
};
use crate::acl::Verdict;
use crate::apps::App;
use crate::auth::{self, Auth};
use crate::bundles::{BundleFile, Deployment, Manifest};
use crate::error::{Error, Result};
use crate::gitsync::AppSource;
use crate::metrics::Bucket;
use crate::schema::{
    self, Action, Collection, Field, FieldType, Index, NewCollection, SECRET_FIELDS, SYSTEM_FIELDS,
};
use crate::sys::Sys;
use async_trait::async_trait;
use r2d2_sqlite::SqliteConnectionManager;
use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, OptionalExtension, params_from_iter};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

pub type Pool = r2d2::Pool<SqliteConnectionManager>;

const COLLECTION_COLUMNS: &str =
    "id, name, type, schema, indexes, rules, created_at, updated_at, extends, carried";

/// `COLLECTION_COLUMNS` to read, with whether the collection keeps history.
const COLLECTION_READ: &str = "id, name, type, schema, indexes, rules, created_at, updated_at, extends, carried, \
     EXISTS (SELECT 1 FROM __history h WHERE h.collection = __collections.name), query";

/// Key of the per-project JWT signing secret in `_settings`.
const JWT_SECRET_KEY: &str = "jwt_secret";

/// How long a cached `token_key` is trusted.
///
/// Bounds how long a token revoked on *another* node stays usable. Locally,
/// changing a password invalidates the entry immediately, so this window only
/// applies across processes.
const TOKEN_KEY_TTL: Duration = Duration::from_secs(5);

pub struct SqliteStore {
    pool: Pool,
    /// The database's file, for a swarm's log beside it (none in memory).
    path: Option<Arc<PathBuf>>,
    sys: Sys,
    /// The project's signing secret never changes once migrated, so it is
    /// read once rather than on every authenticated request.
    secret: Arc<OnceLock<String>>,
    /// Per-record signing key components, cached briefly. Without this every
    /// authenticated request costs an extra query.
    token_keys: Arc<Mutex<HashMap<String, (String, Instant)>>>,
    /// Count of database operations, for diagnostics and for the admin stats.
    ops: Arc<AtomicU64>,
    /// Bumped on every app change made through this process.
    apps_generation: Arc<AtomicU64>,
}

/// One `_conversations` row.
fn sql_to_json(value: rusqlite::types::ValueRef<'_>) -> serde_json::Value {
    use rusqlite::types::ValueRef;
    match value {
        ValueRef::Null => serde_json::Value::Null,
        ValueRef::Integer(n) => serde_json::json!(n),
        ValueRef::Real(f) => serde_json::json!(f),
        ValueRef::Text(t) => serde_json::Value::String(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => serde_json::Value::String(format!("<{} bytes>", b.len())),
    }
}

/// The body of `query_readonly`, run with `query_only` already on.
fn run_readonly(conn: &Connection, sql: &str, limit: usize) -> Result<serde_json::Value> {
    use rusqlite::types::ValueRef;

    // rusqlite refuses a second statement after the first rather than
    // running one and dropping the other, which is the answer wanted: a
    // result shown as if it answered both would be a lie.
    let mut stmt = conn.prepare(sql).map_err(|e| match e {
        rusqlite::Error::MultipleStatement => Error::bad("one statement at a time"),
        other => Error::bad(other.to_string()),
    })?;

    // Stopped after five seconds, from another thread: a cross join of two
    // large tables is one keystroke away in a console.
    let interrupt = conn.get_interrupt_handle();
    let (done, finished) = std::sync::mpsc::channel::<()>();
    let watchdog = std::thread::spawn(move || {
        if finished
            .recv_timeout(std::time::Duration::from_secs(5))
            .is_err()
        {
            interrupt.interrupt();
        }
    });

    let columns: Vec<String> = stmt.column_names().iter().map(|c| c.to_string()).collect();
    let started = std::time::Instant::now();
    let mut rows = Vec::new();
    let mut more = false;
    let result = (|| -> rusqlite::Result<()> {
        let mut cursor = stmt.query([])?;
        while let Some(row) = cursor.next()? {
            if rows.len() == limit {
                more = true;
                break;
            }
            let mut out = Vec::with_capacity(columns.len());
            for i in 0..columns.len() {
                out.push(match row.get_ref(i)? {
                    ValueRef::Null => serde_json::Value::Null,
                    ValueRef::Integer(n) => serde_json::json!(n),
                    ValueRef::Real(f) => serde_json::json!(f),
                    ValueRef::Text(t) => {
                        serde_json::Value::String(String::from_utf8_lossy(t).into_owned())
                    }
                    // Described rather than dumped: a console is for reading.
                    ValueRef::Blob(b) => serde_json::Value::String(format!("<{} bytes>", b.len())),
                });
            }
            rows.push(out);
        }
        Ok(())
    })();
    let _ = done.send(());
    let _ = watchdog.join();

    match result {
        Ok(()) => Ok(serde_json::json!({
            "columns": columns,
            "rows": rows,
            "more": more,
            "ms": started.elapsed().as_millis() as u64,
        })),
        Err(rusqlite::Error::SqliteFailure(e, _))
            if e.code == rusqlite::ErrorCode::OperationInterrupted =>
        {
            Err(Error::bad("stopped after five seconds"))
        }
        Err(e) => Err(Error::bad(e.to_string())),
    }
}

/// One `__invites` row.
fn read_invite(row: &rusqlite::Row) -> rusqlite::Result<crate::invites::Invite> {
    // One JSON column holds everything an invitation carries beyond the
    // handful of things worth indexing. A column per list would be a
    // migration every time an invitation learns to say something new.
    let carried: String = row.get(3)?;
    // A row that will not parse is treated as carrying nothing rather than
    // failing the read: what it carries decides what the new account gets, and
    // "nothing" is the answer that cannot grant anything.
    let carried: Carried = serde_json::from_str(&carried).unwrap_or_default();
    Ok(crate::invites::Invite {
        id: row.get(0)?,
        collection: row.get(1)?,
        email: row.get(2)?,
        collect: carried.asks(),
        links: carried.links(),
        fields: carried.into_fields(),
        invited_by: row.get(4)?,
        expires: row.get(5)?,
        accepted: row.get(6)?,
        created_at: row.get(7)?,
    })
}

/// What the `fields` column holds.
///
/// Older rows are a bare object of fields, so that shape is still read: an
/// invitation sent before the column learned to carry a form is still an
/// invitation.
#[derive(Default, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
enum Carried {
    Full {
        #[serde(default)]
        fields: std::collections::BTreeMap<String, serde_json::Value>,
        #[serde(default)]
        collect: Vec<crate::invites::Ask>,
        #[serde(default)]
        links: Vec<crate::invites::Link>,
    },
    Fields(std::collections::BTreeMap<String, serde_json::Value>),
    #[default]
    Nothing,
}

impl Carried {
    fn asks(&self) -> Vec<crate::invites::Ask> {
        match self {
            Carried::Full { collect, .. } => collect.clone(),
            _ => Vec::new(),
        }
    }

    fn links(&self) -> Vec<crate::invites::Link> {
        match self {
            Carried::Full { links, .. } => links.clone(),
            _ => Vec::new(),
        }
    }

    fn into_fields(self) -> std::collections::BTreeMap<String, serde_json::Value> {
        match self {
            Carried::Full { fields, .. } => fields,
            Carried::Fields(fields) => fields,
            Carried::Nothing => Default::default(),
        }
    }
}

/// The partial unique index, in words.
fn already_invited(e: rusqlite::Error) -> Error {
    let msg = e.to_string();
    if msg.contains("UNIQUE") && msg.contains("_invites_pending") {
        return Error::bad("that address already has an invitation outstanding; revoke it first");
    }
    Error::from(e)
}

impl SqliteStore {
    /// Write a collection that has already been validated.
    ///
    /// Shared by the checked and the managed paths, so the only difference
    /// between them is which names each will accept.
    async fn insert_collection(&self, new: NewCollection) -> Result<Collection> {
        let now = self.sys.clock.now();
        let id = self.sys.ids.new_id();
        self.with_conn(move |conn| {
            let collection = Collection {
                history: new.history,
                query: new.query.clone(),
                id,
                name: new.name.clone(),
                collection_type: new.collection_type,
                schema: new.schema,
                indexes: new.indexes,
                rules: new.rules,
                carried: new.carried,
                extends: new.extends,
                created_at: now.clone(),
                updated_at: now,
            };
            let tx = write(conn)?;
            let existing: Option<i64> = tx
                .query_row("SELECT 1 FROM __collections WHERE name = ?1", [&collection.name], |r| {
                    r.get(0)
                })
                .optional()?;
            if existing.is_some() {
                return Err(Error::Conflict(format!(
                    "collection {:?} already exists",
                    collection.name
                )));
            }
            // A profile is nobody without the identity it extends.
            if let Some(identity) = &collection.extends {
                let known: Option<i64> = tx
                    .query_row(
                        "SELECT 1 FROM __collections WHERE name = ?1",
                        [identity],
                        |r| r.get(0),
                    )
                    .optional()?;
                if known.is_none() {
                    return Err(Error::bad(format!(
                        "cannot extend {identity:?}: there is no such collection"
                    )));
                }
            }
            tx.execute(
                &format!(
                    "INSERT INTO __collections ({COLLECTION_COLUMNS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)"
                ),
                rusqlite::params![
                    collection.id,
                    collection.name,
                    if collection.is_view() { "view" } else if collection.is_auth() { "auth" } else { "base" },
                    serde_json::to_string(&collection.schema).unwrap_or_else(|_| "[]".into()),
                    serde_json::to_string(&collection.indexes).unwrap_or_else(|_| "[]".into()),
                    serde_json::to_string(&collection.rules).unwrap_or_else(|_| "{}".into()),
                    collection.created_at,
                    collection.updated_at,
                    collection.extends,
                    serde_json::to_string(&collection.carried).unwrap_or_else(|_| "{}".into()),
                ],
            )?;
            // A view: its SELECT made a SQL view, its fields read off the
            // columns it returns where not declared, and nothing else.
            if collection.is_view() {
                let mut collection = collection;
                collection.schema = make_query_view(&tx, &collection)?;
                tx.execute(
                    "UPDATE __collections SET query = ?2, schema = ?3 WHERE name = ?1",
                    rusqlite::params![
                        collection.name,
                        collection.query,
                        serde_json::to_string(&collection.schema).unwrap_or_else(|_| "[]".into()),
                    ],
                )?;
                tx.commit()?;
                return Ok(collection);
            }
            tx.execute_batch(&collection.create_table_sql())?;
            for sql in collection.create_index_sql() {
                tx.execute_batch(&sql)?;
            }
            for sql in collection.write_once_sql() {
                tx.execute_batch(&sql)?;
            }
            for sql in collection.identity_view_sql() {
                tx.execute_batch(&sql)?;
            }
            if let Some(sql) = collection.create_search_sql() {
                tx.execute_batch(&sql)?;
            }
            if collection.history {
                set_history(&tx, &collection, true, &collection.created_at)?;
            }
            tx.commit()?;
            Ok(collection)
        })
        .await
    }

    pub fn open(path: &Path, sys: Sys) -> Result<Self> {
        super::attach::prepare(path)?;
        // A new file turned to WAL here, by one connection, before the pool opens several: each
        // turning it at once wants the same exclusive lock while holding a shared one, a deadlock
        // SQLite reports at once ("database is locked") rather than waiting it out.
        {
            let c = Connection::open(path)?;
            c.busy_handler(Some(busy))?;
            c.execute_batch("PRAGMA journal_mode = WAL;")?;
        }
        super::node::prepare(path)?;
        let hooked = path.to_path_buf();
        let manager = SqliteConnectionManager::file(path).with_init(move |c| {
            // Waiting for the one writer, in short steps (see `busy`). First:
            // the pool opens several connections at once, and the first to
            // turn a new file to WAL holds the others off for a moment.
            c.busy_handler(Some(busy))?;
            // WAL lets readers run during a write, which matters as soon as
            // the admin UI polls while an import is running. FULL: a commit
            // is on disk before it is answered, power cut or not (NORMAL can
            // lose the last ones to a power cut).
            c.execute_batch(
                "PRAGMA journal_mode = WAL;
                 PRAGMA foreign_keys = ON;
                 PRAGMA synchronous = FULL;",
            )?;
            super::node::on_connect(c, Some(&hooked))?;
            // In a swarm, every change is captured for the other nodes (see `swarm::data`).
            crate::swarm::data::on_connect(c, &hooked)?;
            super::attach::on_connect(c)
        });
        // WAL allows readers to run concurrently, so the pool should not be
        // the thing that caps them. Writers serialise in SQLite regardless.
        let readers = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(4, 32);
        let pool = r2d2::Pool::builder()
            .max_size(readers as u32)
            .build(manager)
            .map_err(|e| Error::Other(anyhow::anyhow!("opening {}: {e}", path.display())))?;
        let mut store = SqliteStore::from_pool(pool, sys);
        store.path = Some(Arc::new(path.to_path_buf()));
        Ok(store)
    }

    pub fn open_in_memory(sys: Sys) -> Result<Self> {
        let manager = SqliteConnectionManager::memory().with_init(|c| {
            c.execute_batch("PRAGMA foreign_keys = ON;")?;
            super::node::on_connect(c, None)?;
            super::attach::on_connect(c)
        });
        // An in-memory database lives inside one connection, so the pool must
        // hand out exactly one or each caller would see a different database.
        let pool = r2d2::Pool::builder()
            .max_size(1)
            .build(manager)
            .map_err(|e| Error::Other(anyhow::anyhow!("opening in-memory db: {e}")))?;
        Ok(SqliteStore::from_pool(pool, sys))
    }

    fn from_pool(pool: Pool, sys: Sys) -> Self {
        SqliteStore {
            pool,
            path: None,
            sys,
            secret: Arc::new(OnceLock::new()),
            token_keys: Arc::new(Mutex::new(HashMap::new())),
            ops: Arc::new(AtomicU64::new(0)),
            apps_generation: Arc::new(AtomicU64::new(0)),
        }
    }

    fn forget_token_key(&self, collection: &str, id: &str) {
        self.token_keys
            .lock()
            .expect("token key cache")
            .remove(&format!("{collection}/{id}"));
    }

    /// Run a blocking rusqlite closure on the blocking pool.
    async fn with_conn<T, F>(&self, f: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> Result<T> + Send + 'static,
    {
        // Inside a transaction, every operation has to run on the connection
        // that holds it — a second connection would sit outside and see none
        // of it. The transaction is bound to this thread, so the work runs
        // here rather than being handed to the pool.
        if HELD.with(|held| held.borrow().is_some()) {
            self.ops.fetch_add(1, Ordering::Relaxed);
            return HELD.with(|held| {
                let mut borrowed = held.borrow_mut();
                let conn = borrowed.as_mut().expect("checked just above");
                f(conn)
            });
        }

        let pool = self.pool.clone();
        self.ops.fetch_add(1, Ordering::Relaxed);
        tokio::task::spawn_blocking(move || {
            let mut conn = pool.get()?;
            f(&mut conn)
        })
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!("storage task panicked: {e}")))?
    }

    /// Open a transaction on this thread.
    ///
    /// Thread-bound on purpose. The only caller is the JavaScript bridge,
    /// which runs a whole script on one blocking thread, and binding it there
    /// means every operation the script makes lands inside the transaction
    /// without anything having to be threaded through by hand.
    ///
    /// `BEGIN IMMEDIATE` rather than the default deferred: a transaction that
    /// reads and then writes would otherwise discover halfway through that it
    /// cannot have the write lock, and SQLite's answer to that is to fail the
    /// upgrade rather than wait. Taking the lock at the start turns a possible
    /// mid-transaction failure into a wait at the beginning.
    fn begin_here(&self) -> Result<()> {
        if HELD.with(|held| held.borrow().is_some()) {
            return Err(Error::bad(
                "a transaction is already open on this call; they do not nest",
            ));
        }
        let conn = self.pool.get()?;
        conn.execute_batch("BEGIN IMMEDIATE")?;
        HELD.with(|held| *held.borrow_mut() = Some(conn));
        Ok(())
    }

    fn finish_here(&self, commit: bool) -> Result<()> {
        let Some(conn) = HELD.with(|held| held.borrow_mut().take()) else {
            return Err(Error::bad("no transaction is open on this call"));
        };
        // The connection goes back to the pool either way: leaving it out
        // would leak one per abandoned transaction.
        conn.execute_batch(if commit { "COMMIT" } else { "ROLLBACK" })?;
        Ok(())
    }
}

/// A write, with the write lock taken at its start.
///
/// A plain `savepoint()` on a connection outside any transaction begins a
/// *deferred* one: it reads (a rule check, the old row) and only asks for the
/// write lock at its first write. If another write committed in between,
/// SQLite will not upgrade it — it fails at once with "database is locked",
/// busy timeout or not. Two people saving at the same moment was enough.
/// `BEGIN IMMEDIATE` waits for the lock instead, up front. Inside a
/// transaction already open (a script's), it nests as a savepoint as before.
enum Write<'c> {
    Top(rusqlite::Transaction<'c>),
    Nested(rusqlite::Savepoint<'c>),
}

impl std::ops::Deref for Write<'_> {
    type Target = Connection;
    fn deref(&self) -> &Connection {
        match self {
            Write::Top(tx) => tx,
            Write::Nested(sp) => sp,
        }
    }
}

impl Write<'_> {
    fn commit(self) -> rusqlite::Result<()> {
        match self {
            Write::Top(tx) => tx.commit(),
            Write::Nested(sp) => sp.commit(),
        }
    }
}

/// Waiting for the database's one writer: tried again every 50 µs at
/// first, then every half millisecond, for five seconds in all.
///
/// SQLite's own `busy_timeout` sleeps 1, 2, 5, 10 … then 100 ms between
/// tries. A write holds the lock for a fraction of a millisecond, so under
/// load a writer slept through dozens of chances: 32 deletes at once spent
/// most of their time asleep (a tenth of them waited 200 ms), and managed a
/// hundred a second where the work itself allowed thousands.
fn busy(attempts: i32) -> bool {
    let (step, tried) = if attempts < 40 {
        (std::time::Duration::from_micros(50), 0)
    } else {
        (std::time::Duration::from_micros(500), attempts - 40)
    };
    // 40 × 50 µs, then 500 µs steps up to about five seconds.
    if tried > 10_000 {
        return false;
    }
    std::thread::sleep(step);
    true
}

fn write(conn: &mut Connection) -> rusqlite::Result<Write<'_>> {
    if conn.is_autocommit() {
        Ok(Write::Top(conn.transaction_with_behavior(
            rusqlite::TransactionBehavior::Immediate,
        )?))
    } else {
        Ok(Write::Nested(conn.savepoint()?))
    }
}

thread_local! {
    /// The connection a transaction on this thread is holding.
    ///
    /// A pooled connection rather than a `rusqlite::Transaction`, because the
    /// latter borrows its connection and cannot be stored beside it. `BEGIN`
    /// and `COMMIT` are issued directly instead, which is the same thing
    /// written out.
    static HELD: std::cell::RefCell<Option<r2d2::PooledConnection<SqliteConnectionManager>>> =
        const { std::cell::RefCell::new(None) };
}

fn load_collection(conn: &Connection, name: &str) -> Result<Collection> {
    conn.query_row(
        &format!("SELECT {COLLECTION_READ} FROM __collections WHERE name = ?1"),
        [name],
        row_to_collection,
    )
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("collection {name:?}")))
}

fn row_to_collection(row: &rusqlite::Row) -> rusqlite::Result<Collection> {
    let kind: String = row.get(2)?;
    let schema_json: String = row.get(3)?;
    let indexes_json: String = row.get(4)?;
    let rules_json: String = row.get(5)?;
    let carried_json: String = row.get(9).unwrap_or_default();
    Ok(Collection {
        id: row.get(0)?,
        name: row.get(1)?,
        collection_type: serde_json::from_value(serde_json::Value::String(kind))
            .unwrap_or_default(),
        schema: serde_json::from_str(&schema_json).unwrap_or_default(),
        indexes: serde_json::from_str(&indexes_json).unwrap_or_default(),
        rules: serde_json::from_str(&rules_json).unwrap_or_default(),
        carried: serde_json::from_str(&carried_json).unwrap_or_default(),
        created_at: row.get(6)?,
        updated_at: row.get(7)?,
        extends: row.get(8)?,
        // Only in what `COLLECTION_READ` selects.
        history: row.get::<_, bool>(10).unwrap_or(false),
        query: row.get::<_, Option<String>>(11).unwrap_or(None),
    })
}

/// Compile a collection's rule for one action into a SQL predicate.
///
/// `Ok(None)` means unrestricted. A superuser short-circuits every rule; an
/// absent rule is a locked collection, which is the default for anything
/// created without one.
fn rule_predicate(
    conn: &Connection,
    collection: &Collection,
    action: Action,
    auth: &Auth,
) -> Result<Option<filter::Compiled>> {
    // A view's rows are a SELECT's: there is nothing to write them to.
    if collection.is_view() && matches!(action, Action::Create | Action::Update | Action::Delete) {
        return Err(Error::bad(format!(
            "{} is a view: its rows are read, not written",
            collection.name
        )));
    }
    if auth.superuser {
        return Ok(None);
    }
    match collection.rules.for_action(action) {
        None => Err(Error::Forbidden(format!(
            "{} is not allowed on {:?}",
            action.as_str(),
            collection.name
        ))),
        Some(expr) if expr.trim().is_empty() => Ok(None),
        Some(expr) => {
            let context = rule_context(conn, expr, auth)?;
            Ok(Some(filter::compile_with(
                expr,
                &collection.known_columns(),
                &context,
            )?))
        }
    }
}

/// The values one rule can see, fetching the caller's own record if it needs
/// one.
///
/// Four things are always available and cost nothing, because they come out
/// of the token: the caller's id, collection, address, and whether they are a
/// superuser. Everything else about them is a row in a table.
///
/// A rule like `@request.auth.staff = true` — "only staff may read this" —
/// cannot be answered from the token, and it is the rule people reach for
/// first. So the row is loaded when, and only when, a rule asks for
/// something the token does not carry. The read happens on the connection
/// already in hand, inside the same transaction, which is why this is a
/// lookup by primary key rather than a round trip.
///
/// A rule that sticks to the four built-ins costs exactly what it did
/// before: nothing.
fn rule_context(conn: &Connection, expr: &str, auth: &Auth) -> Result<filter::Context> {
    let mut context = auth.context();

    let wanted: Vec<String> = filter::references(expr)
        .into_iter()
        .filter(|name| !context.contains_key(name))
        .filter_map(|name| {
            name.strip_prefix("@request.auth.")
                .map(|field| field.to_string())
        })
        .collect();

    if wanted.is_empty() {
        return Ok(context);
    }

    // Anonymous callers have no record, so everything a rule asks about them
    // stays NULL — which is what makes `@request.auth.staff = true` simply
    // false for them rather than an error.
    let (Some(collection), Some(id)) = (auth.collection.as_deref(), auth.id.as_deref()) else {
        return Ok(context);
    };

    let Ok(own) = load_collection(conn, collection) else {
        return Ok(context);
    };
    let table = own.read_source();

    // Only real columns, and quoted through the same validator every other
    // identifier goes through: a rule's text reaches this function, and a
    // field name interpolated into SQL is the one place that matters.
    //
    // `email` and `verified` count, because a profile collection carries them
    // as far as a rule is concerned: `@request.auth.verified = true` should
    // not start failing because the column moved next door.
    // A name through a relation (`org.ai`): the relation's column is read here, the field on the record it
    // points at once that is known.
    let hops: Vec<(String, String, String)> = wanted
        .iter()
        .filter_map(|name| {
            let (relation, field) = name.split_once('.')?;
            let target = own.field(relation)?.relation.clone()?;
            Some((relation.to_string(), field.to_string(), target))
        })
        .collect();
    let mut wanted = wanted;
    for (relation, _, _) in &hops {
        if !wanted.contains(relation) {
            wanted.push(relation.clone());
        }
    }
    let columns: Vec<&String> = wanted
        .iter()
        .filter(|field| {
            own.field(field).is_some()
                || *field == "id"
                || (own.carries_identity() && schema::AUTH_FIELDS.contains(&field.as_str()))
        })
        .collect();
    if columns.is_empty() {
        return Ok(context);
    }

    let selected = columns
        .iter()
        .map(|c| format!("\"{c}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let mut stmt = conn.prepare(&format!("SELECT {selected} FROM \"{table}\" WHERE id = ?1"))?;
    let mut rows = stmt.query([id])?;
    if let Some(row) = rows.next()? {
        for (at, field) in columns.iter().enumerate() {
            let value: rusqlite::types::Value = row.get(at)?;
            // Roles are stored as a JSON array and stay one: a rule asking
            // `@request.auth.roles ~ "teacher"` is asking about membership,
            // and membership tested against the text `["teacher"]` would
            // also say yes to `"teach"`.
            let resolved = match (field.as_str(), &value) {
                (schema::ROLES, rusqlite::types::Value::Text(json)) => {
                    filter::Ref::Many(role_list(json))
                }
                _ => filter::Ref::One(value),
            };
            context.insert(format!("@request.auth.{field}"), resolved);
        }
    }

    for (relation, field, target) in hops {
        let Some(filter::Ref::One(rusqlite::types::Value::Text(id))) = context.get(&format!("@request.auth.{relation}")).cloned() else {
            continue;
        };
        let Ok(other) = load_collection(conn, &target) else { continue };
        if other.field(&field).is_none() && field != "id" {
            continue;
        }
        let value: Option<rusqlite::types::Value> = conn
            .query_row(&format!("SELECT \"{field}\" FROM \"{}\" WHERE id = ?1", other.read_source()), [&id], |r| r.get(0))
            .optional()?;
        if let Some(value) = value {
            context.insert(format!("@request.auth.{relation}.{field}"), filter::Ref::One(value));
        }
    }

    Ok(context)
}

/// The roles in a stored `roles` column.
///
/// A column that is not an array of strings yields no roles rather than an
/// error: this is read while answering "may they?", and the safe reading of
/// a value nobody can make sense of is that it licenses nothing.
pub fn role_list(json: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(json).unwrap_or_default()
}

/// Prefix for the companion column that says whether a per-row field was
/// visible. Not a legal field name, so it cannot collide with one.
const VISIBLE_FLAG: &str = "__visible__";

/// What one field's rule — to see it, or to set it — works out to for this
/// caller.
enum Visibility {
    /// No rule, or a rule already satisfied: an ordinary column.
    Always,
    /// Settled against them before a row was looked at.
    Never,
    /// A question about the row, to be decided per row.
    PerRow(filter::Compiled),
}

/// Every field of this collection carrying the named rule, computed as far
/// as the caller alone can settle it.
///
/// `pick` chooses which rule — `visible` for reads, `writable` for writes.
/// One function for both because the two are the same computation asked of
/// different columns, and the day they drift apart is the day one of them
/// stops being enforced the way the other is.
fn field_rules(
    conn: &Connection,
    collection: &Collection,
    auth: &Auth,
    pick: fn(&Field) -> Option<&str>,
) -> Result<Vec<(String, Visibility)>> {
    let mut out = Vec::new();
    for field in collection.effective_schema() {
        let Some(expr) = pick(&field) else {
            continue;
        };
        // A superuser reads what is there. The dashboard is how somebody
        // finds out what a rule is doing, and a dashboard that cannot see
        // the column it is explaining is not much of one.
        if auth.superuser || expr.trim().is_empty() {
            continue;
        }
        let context = rule_context(conn, expr, auth)?;
        let compiled = filter::compile_with(expr, &collection.known_columns(), &context)?;
        out.push((
            field.name.clone(),
            match crate::acl::verdict_of(&compiled.sql) {
                crate::acl::Verdict::Allow => Visibility::Always,
                crate::acl::Verdict::Deny => Visibility::Never,
                crate::acl::Verdict::Conditional => Visibility::PerRow(compiled),
            },
        ));
    }
    Ok(out)
}

/// Who may see what, for this caller.
fn field_visibility(
    conn: &Connection,
    collection: &Collection,
    auth: &Auth,
) -> Result<Vec<(String, Visibility)>> {
    field_rules(conn, collection, auth, |f| f.visible.as_deref())
}

/// Who may set what, for this caller.
fn field_writability(
    conn: &Connection,
    collection: &Collection,
    auth: &Auth,
) -> Result<Vec<(String, Visibility)>> {
    field_rules(conn, collection, auth, |f| f.writable.as_deref())
}

/// The `SELECT` list for one caller, and the parameters it needs.
///
/// Not `SELECT *`. A field this caller may never see is not selected at all,
/// and one whose answer depends on the row is wrapped in a `CASE` so that
/// SQLite decides it: the value a caller may not have is never read out of
/// the database, rather than read out and then dropped on the way past.
///
/// A hidden field is *absent* from the record rather than null. Null is an
/// answer — "there is no phone number" — and a field somebody may not see
/// has not given one.
fn projection(
    collection: &Collection,
    visibility: &[(String, Visibility)],
) -> (String, Vec<SqlValue>) {
    if visibility.is_empty() {
        return ("*".to_string(), Vec::new());
    }
    let mut columns = Vec::new();
    let mut params = Vec::new();
    let named: Vec<&str> = SYSTEM_FIELDS
        .iter()
        .copied()
        .chain(collection.audit_columns())
        .chain(collection.effective_schema_names())
        .collect();
    for name in named {
        match visibility.iter().find(|(f, _)| f == name) {
            None | Some((_, Visibility::Always)) => columns.push(format!("\"{name}\"")),
            Some((_, Visibility::Never)) => {}
            Some((_, Visibility::PerRow(rule))) => {
                // Two columns: the value, and whether this caller may have
                // it. The flag is what keeps "hidden" and "empty" apart —
                // a bare CASE yields NULL for both, and NULL is an answer.
                // Both are bound twice because SQLite binds by position and
                // the same predicate appears in both expressions.
                params.extend(rule.params.iter().cloned());
                columns.push(format!(
                    "CASE WHEN ({}) THEN \"{name}\" END AS \"{name}\"",
                    rule.sql
                ));
                params.extend(rule.params.iter().cloned());
                columns.push(format!(
                    "CASE WHEN ({}) THEN 1 ELSE 0 END AS \"{VISIBLE_FLAG}{name}\"",
                    rule.sql
                ));
            }
        }
    }
    (columns.join(", "), params)
}

/// The columns a caller may filter and sort on.
///
/// A field they cannot see is not one they may search by either: `~` over a
/// hidden column reads it a character at a time, which is the same objection
/// that keeps `password_hash` out of `known_columns`. A per-row rule is
/// refused too — whether it would have let them see *this* row is not
/// knowable before the query that the filter is part of.
fn filterable<'a>(collection: &'a Collection, visibility: &[(String, Visibility)]) -> Vec<&'a str> {
    collection
        .known_columns()
        .into_iter()
        .filter(|name| {
            !visibility
                .iter()
                .any(|(f, v)| f == name && !matches!(v, Visibility::Always))
        })
        .collect()
}

/// The carried identity columns this submission sets, as columns.
///
/// They are written by `place_identity` rather than by the statement above,
/// so they are not in `values` — and a field rule on `roles` that only
/// examined `values` would be a rule on a column nobody writes that way.
fn identity_columns(collection: &Collection, data: &Record) -> Vec<(String, Value)> {
    if !collection.carries_identity() {
        return Vec::new();
    }
    schema::AUTH_FIELDS
        .iter()
        .filter_map(|name| {
            data.get(*name)
                .map(|value| ((*name).to_string(), value.clone()))
        })
        .collect()
}

/// Refuse a write that sets a field this caller may not set.
///
/// Refused rather than quietly dropped. A client that believed it was
/// changing somebody's mark and was answered "saved" has been lied to, and
/// the person who finds out is whoever reads the mark next.
///
/// `row` names the record the per-row rules are asked of, which is the
/// existing row for an update and the row as written for a create — the same
/// moment the collection's own create rule is checked, for the same reason:
/// what a create may do depends on what it wrote.
fn hold_field_rules(
    tx: &Connection,
    collection: &Collection,
    auth: &Auth,
    values: &[(String, Value)],
    row: &str,
) -> Result<()> {
    let rules = field_writability(tx, collection, auth)?;
    if rules.is_empty() {
        return Ok(());
    }
    for (name, _) in values {
        let Some((_, rule)) = rules.iter().find(|(f, _)| f == name) else {
            continue;
        };
        let allowed = match rule {
            Visibility::Always => true,
            Visibility::Never => false,
            Visibility::PerRow(compiled) => row_passes(
                tx,
                collection,
                row,
                &Some(filter::Compiled {
                    sql: compiled.sql.clone(),
                    params: compiled.params.clone(),
                }),
            )?,
        };
        if !allowed {
            return Err(Error::Forbidden(format!(
                "{name} cannot be set by this caller"
            )));
        }
    }
    Ok(())
}

/// The row a write just made, as its author is allowed to see it.
///
/// Through the same projection an ordinary read uses, because a caller who
/// may not see a field may not see it by writing to the record either — and
/// echoing the row back is exactly where that would otherwise slip through.
fn read_back(tx: &Connection, coll: &Collection, id: &str, auth: &Auth) -> Result<Record> {
    let visibility = field_visibility(tx, coll, auth)?;
    let (columns, mut params) = projection(coll, &visibility);
    params.push(SqlValue::Text(id.to_string()));
    Ok(tx.query_row(
        &format!(
            "SELECT {columns} FROM \"{}\" WHERE id = ?{}",
            coll.read_source(),
            params.len()
        ),
        params_from_iter(params.iter()),
        |row| row_to_record(row, coll),
    )?)
}

/// Does the row with this id satisfy the predicate?
fn row_passes(
    tx: &Connection,
    collection: &Collection,
    id: &str,
    predicate: &Option<filter::Compiled>,
) -> Result<bool> {
    let Some(rule) = predicate else {
        return Ok(true);
    };
    let sql = format!(
        "SELECT 1 FROM \"{}\" WHERE ({}) AND id = ?",
        collection.read_source(),
        rule.sql
    );
    let mut params = rule.params.clone();
    params.push(SqlValue::Text(id.to_string()));
    let hit: Option<i64> = tx
        .query_row(&sql, params_from_iter(params.iter()), |r| r.get(0))
        .optional()?;
    Ok(hit.is_some())
}

fn forbidden(action: Action, collection: &str) -> Error {
    Error::Forbidden(format!(
        "{} is not allowed on this {collection} record",
        action.as_str()
    ))
}

/// JSON value -> SQLite value. Field coercion has already run, so the shapes
/// here are known-good; anything unexpected becomes TEXT rather than an error.
fn to_sql(value: &Value) -> SqlValue {
    match value {
        Value::Null => SqlValue::Null,
        Value::Bool(b) => SqlValue::Integer(*b as i64),
        Value::Number(n) => match n.as_i64() {
            Some(i) => SqlValue::Integer(i),
            None => SqlValue::Real(n.as_f64().unwrap_or(0.0)),
        },
        Value::String(s) => SqlValue::Text(s.clone()),
        other => SqlValue::Text(other.to_string()),
    }
}

/// SQLite value -> JSON, steered by the declared field type so that a `bool`
/// comes back as `true` rather than `1` and a `json` field re-parses.
fn from_sql(raw: rusqlite::types::ValueRef, field: Option<&Field>) -> Value {
    use rusqlite::types::ValueRef;
    let ty = field.map(|f| f.field_type);
    match raw {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => match ty {
            Some(FieldType::Bool) => Value::Bool(i != 0),
            _ => Value::Number(i.into()),
        },
        ValueRef::Real(f) => serde_json::Number::from_f64(f)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        ValueRef::Text(t) => {
            let s = String::from_utf8_lossy(t).into_owned();
            match ty {
                Some(FieldType::Json) => serde_json::from_str(&s).unwrap_or(Value::String(s)),
                Some(FieldType::Bool) => Value::Bool(s == "true" || s == "1"),
                _ => Value::String(s),
            }
        }
        ValueRef::Blob(b) => Value::String(format!("<{} bytes>", b.len())),
    }
}

fn row_to_record(row: &rusqlite::Row, collection: &Collection) -> rusqlite::Result<Record> {
    let schema = collection.effective_schema();
    let mut rec = Record::new();

    // The fields this row withheld, read off their companion flags before
    // anything is copied out.
    let mut withheld: Vec<String> = Vec::new();
    for i in 0..row.as_ref().column_count() {
        if let Some(field) = row.as_ref().column_name(i)?.strip_prefix(VISIBLE_FLAG)
            && row.get::<_, i64>(i)? == 0
        {
            withheld.push(field.to_string());
        }
    }

    for i in 0..row.as_ref().column_count() {
        let name = row.as_ref().column_name(i)?.to_string();
        if name.starts_with(VISIBLE_FLAG) || withheld.contains(&name) {
            continue;
        }
        // password_hash is filtered here, at the single point every read goes
        // through, rather than at each call site.
        if SECRET_FIELDS.contains(&name.as_str()) {
            continue;
        }
        let field = schema.iter().find(|f| f.name == name);
        rec.insert(name, from_sql(row.get_ref(i)?, field));
    }
    Ok(rec)
}

/// Build `ORDER BY`, rejecting any column not in the collection.
fn order_by(
    sort: Option<&str>,
    collection: &Collection,
    visibility: &[(String, Visibility)],
) -> Result<String> {
    let Some(sort) = sort.filter(|s| !s.trim().is_empty()) else {
        return Ok("ORDER BY \"created_at\" DESC, \"id\" DESC".to_string());
    };
    let known = filterable(collection, visibility);
    let mut parts = Vec::new();
    for raw in sort.split(',') {
        let raw = raw.trim();
        if raw.is_empty() {
            continue;
        }
        let (dir, col) = match raw.strip_prefix('-') {
            Some(rest) => ("DESC", rest.trim()),
            None => ("ASC", raw.strip_prefix('+').unwrap_or(raw).trim()),
        };
        if !known.contains(&col) {
            return Err(Error::bad(format!("cannot sort by unknown field {col:?}")));
        }
        parts.push(format!("\"{col}\" {dir}"));
    }
    if parts.is_empty() {
        return Ok("ORDER BY \"created_at\" DESC, \"id\" DESC".to_string());
    }
    // Tie-break on id so paging is stable when the sort key has duplicates.
    parts.push("\"id\" DESC".to_string());
    Ok(format!("ORDER BY {}", parts.join(", ")))
}

/// Validate an incoming body against the collection schema, returning the
/// columns and values to write. `partial` skips required checks for fields the
/// caller did not mention (PATCH semantics).
fn prepare_write(
    collection: &Collection,
    data: &Record,
    partial: bool,
) -> Result<Vec<(String, Value)>> {
    let schema = collection.effective_schema();
    let audit = collection.audit_columns();
    for key in data.keys() {
        if SYSTEM_FIELDS.contains(&key.as_str()) || audit.contains(&key.as_str()) {
            // Ignored rather than rejected: clients routinely send a record
            // straight back, and failing on fields the server itself set
            // would make the obvious round trip an error.
            continue;
        }
        // `password` is accepted wherever there are credentials but is not a
        // column: it is hashed into password_hash by the caller.
        if collection.carries_identity() && key == "password" {
            continue;
        }
        if !schema.iter().any(|f| &f.name == key) {
            return Err(Error::bad(format!(
                "unknown field {key:?} for collection {:?}",
                collection.name
            )));
        }
    }
    let mut out = Vec::new();
    for field in &schema {
        // A profile's address and verified flag are the identity's columns.
        // Validated here like any other field, written next door.
        if collection.extends.is_some() && schema::AUTH_FIELDS.contains(&field.name.as_str()) {
            continue;
        }
        match data.get(&field.name) {
            Some(value) => out.push((field.name.clone(), schema::coerce(field, value)?)),
            None if partial => {}
            None if field.required => {
                return Err(Error::bad(format!("{} is required", field.name)));
            }
            // Omit the column entirely rather than writing NULL into it, so
            // the column's own DEFAULT applies. That matters for the NOT NULL
            // columns auth collections carry, such as `verified`.
            None => {}
        }
    }
    Ok(out)
}

/// Turn a submitted `password` into a `password_hash` column write.
///
/// Required when creating an auth record, optional when updating one.
fn password_columns(
    collection: &Collection,
    data: &Record,
    creating: bool,
    fresh_token_key: &str,
) -> Result<Vec<(String, Value)>> {
    // Only where the credentials physically are. A profile collection
    // carries a password in the sense that one can be submitted through it,
    // and `place_identity` writes it next door.
    if !collection.is_auth() {
        return Ok(Vec::new());
    }
    match data.get("password").and_then(|v| v.as_str()) {
        Some(raw) => Ok(vec![
            (
                "password_hash".to_string(),
                Value::String(auth::hash_password(raw)?),
            ),
            // Rotating the key here is what makes a password change log out
            // every existing session for this record.
            (
                "token_key".to_string(),
                Value::String(fresh_token_key.to_string()),
            ),
        ]),
        None if creating => Err(Error::bad("password is required")),
        None => Ok(Vec::new()),
    }
}

/// The part of a submitted record that belongs to the person rather than to
/// the application: their address, whether it is confirmed, and a password.
fn identity_part(data: &Record) -> Record {
    let mut out = Record::new();
    for key in schema::AUTH_FIELDS.iter().chain(["password"].iter()) {
        if let Some(value) = data.get(*key) {
            out.insert((*key).to_string(), value.clone());
        }
    }
    out
}

/// Settle who a profile row is about, creating the person if they are new.
///
/// Returns the id the profile must be written under, which is the person's
/// id: one row here, one row there, the same identifier in both. That is what
/// makes `@request.auth.id = user` go on meaning what it meant when the
/// application held its own accounts.
///
/// An id that already names a person links to them and refuses an address or
/// a password alongside it, because "create a profile for this person" and
/// "change this person's password" are different requests and only one of
/// them was made.
fn place_identity(
    tx: &Connection,
    collection: &Collection,
    data: &Record,
    wanted_id: &str,
    now: &str,
    token_key: &str,
) -> Result<String> {
    let Some(name) = collection.extends.as_deref() else {
        return Ok(wanted_id.to_string());
    };
    let identity = load_collection(tx, name)?;
    let table = identity.table_name();

    let known: Option<String> = tx
        .query_row(
            &format!("SELECT id FROM \"{table}\" WHERE id = ?1"),
            [wanted_id],
            |row| row.get(0),
        )
        .optional()?;
    if let Some(id) = known {
        let offered = identity_part(data);
        if !offered.is_empty() {
            return Err(Error::bad(format!(
                "{id} already exists in {name}; leave {} out to add a profile for them",
                offered.keys().cloned().collect::<Vec<_>>().join(" and "),
            )));
        }
        return Ok(id);
    }

    // Validated as the identity collection's own write, so "email is
    // required" and "password is required" are the same sentences here as
    // anywhere else, and the address is checked by the same coercion.
    let submitted = identity_part(data);
    let mut values = prepare_write(&identity, &submitted, false)?;
    values.extend(password_columns(&identity, &submitted, true, token_key)?);

    let mut cols = vec![
        "id".to_string(),
        "created_at".to_string(),
        "updated_at".to_string(),
    ];
    let mut binds: Vec<SqlValue> = vec![
        SqlValue::Text(wanted_id.to_string()),
        SqlValue::Text(now.to_string()),
        SqlValue::Text(now.to_string()),
    ];
    for (column, value) in &values {
        cols.push(column.clone());
        binds.push(to_sql(value));
    }
    let placeholders = (1..=cols.len())
        .map(|i| format!("?{i}"))
        .collect::<Vec<_>>();
    let quoted = cols.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>();
    tx.execute(
        &format!(
            "INSERT INTO \"{table}\" ({}) VALUES ({})",
            quoted.join(", "),
            placeholders.join(", ")
        ),
        params_from_iter(binds.iter()),
    )
    .map_err(constraint_to_error)?;

    Ok(wanted_id.to_string())
}

/// The additions in an update (`likes+: 1`, `stock-: 2`, PocketBase's way of writing them), taken out
/// of it: each a number field of the collection and a number, the amount signed. The rest, as given.
fn additions(coll: &Collection, data: Record) -> Result<(Record, Vec<(String, Value)>)> {
    let mut rest = Record::new();
    let mut adds = Vec::new();
    for (key, value) in data {
        let Some((name, negative)) = key.strip_suffix('+').map(|n| (n, false)).or_else(|| key.strip_suffix('-').map(|n| (n, true))) else {
            rest.insert(key, value);
            continue;
        };
        match coll.field(name) {
            Some(f) if matches!(f.field_type, crate::schema::FieldType::Number) => {}
            Some(_) => return Err(Error::bad(format!("{name} is not a number field: {key} adds to number fields only"))),
            None => return Err(Error::bad(format!("{coll_name} has no field {name}", coll_name = coll.name))),
        }
        let Some(n) = value.as_f64() else {
            return Err(Error::bad(format!("{key} takes a number to add")));
        };
        let amount = match value.as_i64() {
            Some(i) => Value::from(if negative { -i } else { i }),
            None => Value::from(if negative { -n } else { n }),
        };
        adds.push((name.to_string(), amount));
    }
    Ok((rest, adds))
}

/// Write the identity's share of an update: address, verified, password.
fn update_identity(
    tx: &Connection,
    collection: &Collection,
    id: &str,
    data: &Record,
    now: &str,
    token_key: &str,
) -> Result<()> {
    let Some(name) = collection.extends.as_deref() else {
        return Ok(());
    };
    let submitted = identity_part(data);
    if submitted.is_empty() {
        return Ok(());
    }
    let identity = load_collection(tx, name)?;
    let mut values = prepare_write(&identity, &submitted, true)?;
    values.extend(password_columns(&identity, &submitted, false, token_key)?);
    if values.is_empty() {
        return Ok(());
    }

    let mut assignments = vec!["\"updated_at\" = ?1".to_string()];
    let mut binds: Vec<SqlValue> = vec![SqlValue::Text(now.to_string())];
    for (column, value) in &values {
        binds.push(to_sql(value));
        assignments.push(format!("\"{column}\" = ?{}", binds.len()));
    }
    binds.push(SqlValue::Text(id.to_string()));
    tx.execute(
        &format!(
            "UPDATE \"{}\" SET {} WHERE id = ?{}",
            identity.table_name(),
            assignments.join(", "),
            binds.len()
        ),
        params_from_iter(binds.iter()),
    )
    .map_err(constraint_to_error)?;
    Ok(())
}

/// Remove the person a deleted profile was about, if nothing else knows them.
///
/// A profile is one application's record of somebody. Deleting it should not
/// delete them from an application that still has them — but leaving an
/// identity behind that no profile points at means their address stays taken,
/// and adding "the same person" again fails on a uniqueness constraint with
/// nothing on screen to explain it.
fn forget_identity_if_unused(tx: &Connection, collection: &Collection, id: &str) -> Result<()> {
    forget_identity_into(tx, collection, id, &mut Vec::new())
}

fn forget_identity_into(
    tx: &Connection,
    collection: &Collection,
    id: &str,
    journal: &mut Journal,
) -> Result<()> {
    let Some(name) = collection.extends.as_deref() else {
        return Ok(());
    };
    for other in collection_names(tx)? {
        if other == collection.name {
            continue;
        }
        let profile = load_collection(tx, &other)?;
        if profile.extends.as_deref() != Some(name) {
            continue;
        }
        let still_there: Option<i64> = tx
            .query_row(
                &format!("SELECT 1 FROM \"{}\" WHERE id = ?1", profile.table_name()),
                [id],
                |row| row.get(0),
            )
            .optional()?;
        if still_there.is_some() {
            return Ok(());
        }
    }
    let identity = load_collection(tx, name)?;
    take_rows(tx, &identity.table_name(), "id = ?1", &[&id], journal)?;
    tx.execute(
        &format!("DELETE FROM \"{}\" WHERE id = ?1", identity.table_name()),
        [id],
    )?;
    Ok(())
}

/// Reject relation values that point at a record which does not exist.
fn check_relations(
    tx: &Connection,
    collection: &Collection,
    values: &[(String, Value)],
) -> Result<()> {
    for (field, target) in collection.relations() {
        let Some((_, value)) = values.iter().find(|(n, _)| n == &field.name) else {
            continue;
        };
        // An empty one is none: a form sends "" for a link left blank.
        let Some(id) = value.as_str().filter(|id| !id.is_empty()) else { continue };
        let target_table = schema::table_name_for(target);
        let exists: Option<i64> = tx
            .query_row(
                &format!("SELECT 1 FROM \"{target_table}\" WHERE id = ?1"),
                [id],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| match e {
                rusqlite::Error::SqliteFailure(_, Some(ref msg))
                    if msg.contains("no such table") =>
                {
                    Error::bad(format!(
                        "{} points at collection {target:?}, which does not exist",
                        field.name
                    ))
                }
                other => Error::Sqlite(other),
            })?;
        if exists.is_none() {
            return Err(Error::bad(format!(
                "{} references {target}/{id}, which does not exist",
                field.name
            )));
        }
        // And is one of those the field allows: a pupil of 4B, not any user.
        if let Some(rule) = field.filter.as_deref().filter(|r| !r.trim().is_empty()) {
            let other = load_collection(tx, target)?;
            let compiled = filter::compile(rule, &other.known_columns())
                .map_err(|e| Error::bad(format!("{}'s filter {rule:?}: {e}", field.name)))?;
            if !row_passes(tx, &other, id, &Some(compiled))? {
                return Err(Error::bad(format!(
                    "{} cannot be {target}/{id}: it must match {rule}",
                    field.name
                )));
            }
        }
    }
    Ok(())
}

/// Apply this collection's deletion to anything referencing it: cascade where
/// the relation asked for it, null the reference otherwise. Depth-bounded so a
/// cyclic schema cannot spin forever.
/// Refuse an update that would change a write-once field.
///
/// Only a *different* value is refused. A client that reads a record, edits
/// one field and sends the whole thing back is doing the ordinary thing, and
/// failing that would turn "write once" into "never mention this field
/// again" — which every round trip breaks. An unchanged value is simply
/// dropped from the write.
fn hold_write_once(
    tx: &Connection,
    coll: &Collection,
    id: &str,
    values: &mut Vec<(String, Value)>,
) -> Result<()> {
    let schema = coll.effective_schema();
    let fixed: Vec<&str> = schema
        .iter()
        .filter(|f| f.immutable)
        .map(|f| f.name.as_str())
        .collect();
    if fixed.is_empty()
        || !values
            .iter()
            .any(|(name, _)| fixed.contains(&name.as_str()))
    {
        return Ok(());
    }

    let current = tx.query_row(
        &format!("SELECT * FROM \"{}\" WHERE id = ?1", coll.table_name()),
        [id],
        |row| row_to_record(row, coll),
    )?;

    let mut kept = Vec::with_capacity(values.len());
    for (name, value) in values.drain(..) {
        if !fixed.contains(&name.as_str()) {
            kept.push((name, value));
            continue;
        }
        let was = current.get(&name).cloned().unwrap_or(Value::Null);
        if was != value {
            return Err(Error::bad(format!(
                "{name} cannot be changed once the record exists"
            )));
        }
    }
    *values = kept;
    Ok(())
}

/// What a delete took, in order: `{"t": table, "r": row}` for a row removed,
/// `{"t": table, "f": field, "v": id, "ids": [..]}` for references cleared.
type Journal = Vec<Value>;

fn cell_json(v: rusqlite::types::ValueRef<'_>) -> Value {
    use rusqlite::types::ValueRef;
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(n) => Value::from(n),
        ValueRef::Real(f) => serde_json::Number::from_f64(f)
            .map(Value::Number)
            .unwrap_or(Value::Null),
        ValueRef::Text(t) => Value::String(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => {
            serde_json::json!({ "$b": b.iter().map(|x| format!("{x:02x}")).collect::<String>() })
        }
    }
}

fn json_cell(v: &Value) -> rusqlite::types::Value {
    use rusqlite::types::Value as V;
    match v {
        Value::Null => V::Null,
        Value::Bool(b) => V::Integer(*b as i64),
        Value::Number(n) => n
            .as_i64()
            .map(V::Integer)
            .unwrap_or_else(|| V::Real(n.as_f64().unwrap_or(0.0))),
        Value::String(s) => V::Text(s.clone()),
        Value::Object(o) if o.contains_key("$b") => {
            let hex = o["$b"].as_str().unwrap_or("");
            V::Blob(
                (0..hex.len() / 2)
                    .filter_map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok())
                    .collect(),
            )
        }
        other => V::Text(other.to_string()),
    }
}

/// Write down the rows about to go, whole.
/// An aggregate, asked of whatever `conn` reads as the collection's table.
fn aggregate_in(
    conn: &Connection,
    collection: &str,
    query: &crate::storage::AggregateQuery,
    auth: &Auth,
) -> Result<serde_json::Value> {
    let coll = load_collection(conn, collection)?;
    let rule = rule_predicate(conn, &coll, Action::List, auth)?;
    let visibility = field_visibility(conn, &coll, auth)?;
    let allowed = filterable(&coll, &visibility);
    // A field is named in SQL only after it is found among the
    // columns this caller may see: that is what makes quoting it
    // safe, and what keeps a hidden column from being summed.
    let column = |name: &str| -> Result<String> {
        if allowed.contains(&name) {
            Ok(format!("\"{name}\""))
        } else {
            Err(Error::bad(format!(
                "{name}: no such field to group or measure by"
            )))
        }
    };

    if query.group.len() > 2 {
        return Err(Error::bad("group by one or two fields"));
    }
    let mut keys = Vec::new();
    for spec in &query.group {
        let (name, bucket) = spec.split_once(':').unwrap_or((spec, ""));
        let col = column(name)?;
        keys.push(match bucket {
            "" => col,
            "year" => format!("substr({col}, 1, 4)"),
            "month" => format!("substr({col}, 1, 7)"),
            "day" => format!("substr({col}, 1, 10)"),
            other => {
                return Err(Error::bad(format!(
                    "{other}: a bucket is year, month or day"
                )));
            }
        });
    }
    let measure = match query.op.as_str() {
        "count" => "COUNT(*)".to_string(),
        op @ ("sum" | "avg" | "min" | "max") => {
            let field = query
                .field
                .as_deref()
                .ok_or_else(|| Error::bad(format!("{op} needs a field")))?;
            format!("{}({})", op.to_ascii_uppercase(), column(field)?)
        }
        other => return Err(Error::bad(format!("{other}: count, sum, avg, min or max"))),
    };

    let mut clauses: Vec<String> = Vec::new();
    let mut params: Vec<SqlValue> = Vec::new();
    if let Some(f) = query.filter.as_deref().filter(|f| !f.trim().is_empty()) {
        let follow = Relations {
            conn,
            from: &coll,
            auth,
        };
        let compiled = filter::compile_following(f, &allowed, &auth.context(), &follow)?;
        clauses.push(format!("({})", compiled.sql));
        params.extend(compiled.params);
    }
    if let Some(words) = query.search.as_deref().and_then(crate::storage::filter::match_query) {
        let fts = coll.search_table();
        clauses.push(format!(
            "id IN (SELECT t.id FROM \"{fts}\" JOIN \"{}\" t ON t.rowid = \"{fts}\".rowid WHERE \"{fts}\" MATCH ?)",
            coll.table_name()
        ));
        params.push(SqlValue::Text(words));
    }
    if let Some(r) = &rule {
        clauses.push(format!("({})", r.sql));
        params.extend(r.params.iter().cloned());
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };
    let select_keys = keys
        .iter()
        .enumerate()
        .map(|(i, k)| format!("{k} AS k{i}"))
        .collect::<Vec<_>>();
    let group_sql = if keys.is_empty() {
        String::new()
    } else {
        format!(
            "GROUP BY {} ORDER BY {}",
            (0..keys.len())
                .map(|i| format!("k{i}"))
                .collect::<Vec<_>>()
                .join(", "),
            (0..keys.len())
                .map(|i| format!("k{i}"))
                .collect::<Vec<_>>()
                .join(", ")
        )
    };
    // Largest first, or smallest: what the groups are ordered by instead of their keys, the keys breaking ties.
    let group_sql = match query.sort.as_deref().map(str::trim) {
        Some(by @ ("-value" | "value")) if !keys.is_empty() => {
            let dir = if by == "-value" { "DESC" } else { "ASC" };
            let keys_order = (0..keys.len()).map(|i| format!("k{i}")).collect::<Vec<_>>().join(", ");
            format!("{} ORDER BY v {dir}, {keys_order}", group_sql.split(" ORDER BY ").next().unwrap_or(&group_sql))
        }
        _ => group_sql,
    };
    let most = query.limit.unwrap_or(1000).clamp(1, 1000) as usize;
    let sql = format!(
        "SELECT {}{measure} AS v FROM \"{}\" {where_sql} {group_sql} LIMIT {}",
        select_keys
            .iter()
            .map(|k| format!("{k}, "))
            .collect::<String>(),
        coll.read_source(),
        most + 1,
    );
    let mut stmt = conn.prepare(&sql)?;
    let width = keys.len();
    let rows = stmt.query_map(params_from_iter(params.iter()), |row| {
        let mut key = Vec::with_capacity(width);
        for i in 0..width {
            key.push(sql_to_json(row.get_ref(i)?));
        }
        Ok(serde_json::json!({ "key": key, "value": sql_to_json(row.get_ref(width)?) }))
    })?;
    let mut groups = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let more = groups.len() > most;
    groups.truncate(most);
    Ok(serde_json::json!({ "groups": groups, "more": more }))
}

/// The collections a view's `SELECT` names after `FROM` and `JOIN`, as
/// written: what it reads, so none of them is deleted from under it.
fn query_names(query: &str) -> Vec<String> {
    view_tokens(query)
        .into_iter()
        .filter_map(|t| match t {
            ViewTok::Source(name) => Some(name),
            _ => None,
        })
        .collect()
}

enum ViewTok {
    /// Written as it was.
    Text(String),
    /// A name after FROM or JOIN (or a comma in a FROM list): a collection.
    Source(String),
}

/// A `SELECT` in pieces: strings and comments kept whole, and each name in
/// a FROM or JOIN picked out, to be put back as the table it means.
fn view_tokens(query: &str) -> Vec<ViewTok> {
    let chars: Vec<char> = query.chars().collect();
    let mut out = Vec::new();
    let mut text = String::new();
    let mut i = 0;
    // After FROM or JOIN a source is next; after one, a comma asks for another.
    let mut want = false;
    let mut in_from = false;
    while i < chars.len() {
        let c = chars[i];
        if c == '\'' {
            let start = i;
            i += 1;
            while i < chars.len() {
                if chars[i] == '\'' && chars.get(i + 1) == Some(&'\'') {
                    i += 2;
                } else if chars[i] == '\'' {
                    i += 1;
                    break;
                } else {
                    i += 1;
                }
            }
            text.extend(&chars[start..i]);
            continue;
        }
        if c == '-' && chars.get(i + 1) == Some(&'-') {
            while i < chars.len() && chars[i] != '\n' {
                text.push(chars[i]);
                i += 1;
            }
            continue;
        }
        if c.is_alphabetic() || c == '_' || c == '"' {
            let start = i;
            let word = if c == '"' {
                i += 1;
                while i < chars.len() && chars[i] != '"' {
                    i += 1;
                }
                i += 1;
                chars[start + 1..(i - 1).max(start + 1)]
                    .iter()
                    .collect::<String>()
            } else {
                while i < chars.len()
                    && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '.')
                {
                    i += 1;
                }
                chars[start..i].iter().collect::<String>()
            };
            let upper = word.to_ascii_uppercase();
            if want && c != '(' && !["SELECT", "WITH", "LATERAL"].contains(&upper.as_str()) {
                if !text.is_empty() {
                    out.push(ViewTok::Text(std::mem::take(&mut text)));
                }
                out.push(ViewTok::Source(word));
                want = false;
                continue;
            }
            match upper.as_str() {
                "FROM" | "JOIN" => {
                    want = true;
                    in_from = upper == "FROM" || in_from;
                }
                "WHERE" | "GROUP" | "ORDER" | "LIMIT" | "ON" | "USING" | "HAVING" | "UNION"
                | "EXCEPT" | "INTERSECT" | "SELECT" | "WINDOW" => {
                    in_from = false;
                }
                _ => {}
            }
            text.extend(&chars[start..i]);
            continue;
        }
        if c == ',' && in_from {
            want = true;
        }
        if c == '(' {
            want = false;
        }
        text.push(c);
        i += 1;
    }
    if !text.is_empty() {
        out.push(ViewTok::Text(text));
    }
    out
}

/// Make a view collection's SQL view: its `SELECT` with each collection
/// named put back as the table it reads, checked to be one statement that
/// only reads and returns an `id`; `created_at` and `updated_at` added empty
/// where it has none, so it sorts and lists as any collection does. The
/// fields: as declared, and any column not declared read off its values.
fn make_query_view(tx: &Connection, collection: &Collection) -> Result<Vec<schema::Field>> {
    let query = collection
        .query
        .as_deref()
        .map(str::trim)
        .map(|q| q.trim_end_matches(';').trim())
        .filter(|q| !q.is_empty())
        .ok_or_else(|| Error::bad("a view needs a query: the SELECT its rows come from"))?;
    let mut sql = String::new();
    for token in view_tokens(query) {
        match token {
            ViewTok::Text(t) => sql.push_str(&t),
            ViewTok::Source(name) => {
                let known = load_collection(tx, &name).map_err(|_| {
                    Error::bad(format!(
                        "the view reads {name:?}, which is not a collection"
                    ))
                })?;
                if known.name == collection.name {
                    return Err(Error::bad("a view cannot read itself"));
                }
                sql.push_str(&format!("\"{}\"", known.read_source()));
            }
        }
    }
    if sql.contains(';') {
        return Err(Error::bad("a view's query is one SELECT"));
    }
    let probe = tx
        .prepare(&format!("SELECT * FROM ({sql}) LIMIT 0"))
        .map_err(|e| Error::bad(format!("the view's query does not run: {e}")))?;
    if !probe.readonly() {
        return Err(Error::bad("a view's query only reads"));
    }
    let names: Vec<String> = probe
        .column_names()
        .into_iter()
        .map(str::to_string)
        .collect();
    drop(probe);
    if !names.iter().any(|n| n == "id") {
        return Err(Error::bad("a view's rows need an id: select one as id"));
    }
    let extra: String = ["created_at", "updated_at", "created_by", "updated_by"]
        .iter()
        .filter(|c| !names.iter().any(|n| n == *c))
        .map(|c| format!(", '' AS \"{c}\""))
        .collect();
    tx.execute_batch(&format!(
        "CREATE VIEW \"{}\" AS SELECT q.*{extra} FROM ({sql}) q",
        collection.read_source()
    ))?;

    // Declared fields as they are; the rest from what their values are.
    let mut fields = collection.schema.clone();
    let mut kinds: HashMap<String, bool> = HashMap::new();
    {
        let mut stmt = tx.prepare(&format!(
            "SELECT * FROM \"{}\" LIMIT 50",
            collection.read_source()
        ))?;
        let columns: Vec<String> = stmt
            .column_names()
            .into_iter()
            .map(str::to_string)
            .collect();
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            for (i, name) in columns.iter().enumerate() {
                let number = matches!(
                    row.get_ref(i)?,
                    rusqlite::types::ValueRef::Integer(_) | rusqlite::types::ValueRef::Real(_)
                );
                let text = matches!(row.get_ref(i)?, rusqlite::types::ValueRef::Text(_));
                let seen = kinds.entry(name.clone()).or_insert(number);
                if text {
                    *seen = false;
                }
            }
        }
    }
    for name in &names {
        if schema::SYSTEM_FIELDS.contains(&name.as_str()) || fields.iter().any(|f| &f.name == name)
        {
            continue;
        }
        schema::validate_ident("field", name)?;
        let kind = if kinds.get(name).copied().unwrap_or(false) {
            "number"
        } else {
            "text"
        };
        fields.push(
            serde_json::from_value(serde_json::json!({ "name": name, "type": kind }))
                .map_err(|e| Error::bad(format!("{name}: {e}")))?,
        );
    }
    Ok(fields)
}

/// How a filter follows a relation path (`pupil.class = "4A"`) here: the
/// collection the relation points at, the fields this caller may filter on
/// there, and its list rule as this caller has it. A collection they may not
/// list is followed to nothing, as listing it would find nothing.
struct Relations<'a> {
    conn: &'a Connection,
    from: &'a Collection,
    auth: &'a Auth,
}

impl filter::Follow for Relations<'_> {
    fn root(&self) -> Option<String> {
        Some(format!("\"{}\"", self.from.read_source()))
    }

    fn text(&self, collection: Option<&str>) -> Result<filter::TextIndex> {
        let coll = match collection {
            None => self.from.clone(),
            Some(name) => load_collection(self.conn, name)?,
        };
        let visibility = field_visibility(self.conn, &coll, self.auth)?;
        let visible = filterable(&coll, &visibility);
        Ok(filter::TextIndex {
            fts: coll.search_table(),
            table: coll.table_name(),
            fields: coll.searchable().into_iter().filter(|f| visible.contains(f)).map(str::to_string).collect(),
        })
    }

    fn hop(&self, from: Option<&str>, field: &str) -> Result<filter::Hop> {
        let here = match from {
            None => self.from.clone(),
            Some(name) => load_collection(self.conn, name)?,
        };
        // `comments_via_post`: the comments whose `post` is the row.
        let back = field.split_once("_via_").filter(|(c, f)| !c.is_empty() && !f.is_empty());
        let target = match back {
            Some((target, via)) => {
                let there = load_collection(self.conn, target)
                    .map_err(|_| Error::bad(format!("{field:?}: there is no collection {target:?}")))?;
                if !there.relations().into_iter().any(|(f, t)| f.name == via && t == here.name) {
                    return Err(Error::bad(format!("{field:?}: {target}.{via} is not a relation to {}", here.name)));
                }
                target.to_string()
            }
            None => here
                .relations()
                .into_iter()
                .find(|(f, _)| f.name == field)
                .map(|(_, t)| t.to_string())
                .ok_or_else(|| Error::bad(format!("{field:?} is not a relation of {}", here.name)))?,
        };
        let there = load_collection(self.conn, &target)?;
        let visibility = field_visibility(self.conn, &there, self.auth)?;
        let columns = filterable(&there, &visibility)
            .into_iter()
            .map(str::to_string)
            .collect();
        let rule = match rule_predicate(self.conn, &there, Action::List, self.auth) {
            Ok(rule) => rule,
            Err(Error::Forbidden(_)) => Some(filter::Compiled {
                sql: crate::acl::NEVER.to_string(),
                params: Vec::new(),
            }),
            Err(e) => return Err(e),
        };
        Ok(filter::Hop {
            target,
            source: format!("\"{}\"", there.read_source()),
            columns,
            rule,
            via: back.map(|(_, via)| via.to_string()),
        })
    }
}

/// A page of a list whose filter is one field's values (`feed = "a" || feed = "b"`, see
/// `filter::split_by_values`), sorted by one field, where an index leads with the two: each value's first rows
/// read from the index and merged, not every match sorted — the newest posts of the feeds one reads, of the
/// people one follows. None where the list is not of that shape.
#[allow(clippy::too_many_arguments)]
fn merged(
    conn: &Connection,
    coll: &Collection,
    query: &ListQuery,
    auth: &Auth,
    visibility: &[(String, Visibility)],
    projected: &[SqlValue],
    order: &str,
    (whole, whole_params): (&str, &[SqlValue]),
    offset: u32,
    per_page: u32,
) -> Result<Option<Vec<Record>>> {
    // SQLite takes at most 500 parts in one compound query: the parts go in groups of this many, and a list
    // of the groups is one more compound.
    const GROUP: usize = 400;
    // Unsorted is the newest first.
    let sort = query.sort.as_deref().map(str::trim).filter(|s| !s.is_empty()).unwrap_or("-created_at");
    if sort.contains(',') {
        return Ok(None);
    }
    let by = sort.trim_start_matches(['-', '+']);
    let Some((field, filters)) = query.filter.as_deref().and_then(filter::split_by_values) else {
        return Ok(None);
    };
    let indexed = coll.indexes.iter().any(|i| i.fields.len() >= 2 && i.fields[0] == field && i.fields[1] == by);
    if !indexed || filters.len() > GROUP * GROUP {
        return Ok(None);
    }
    let table = coll.read_source();
    let first = offset + per_page;
    let rows_of = |sql: &str, params: &[SqlValue]| -> Result<Option<Vec<Record>>> {
        let mut stmt = conn.prepare(sql)?;
        let rows = stmt.query_map(params_from_iter(params.iter()), |row| row_to_record(row, coll).map(highlights))?;
        Ok(Some(rows.collect::<rusqlite::Result<Vec<_>>>()?))
    };
    // Where matches are many — a share of the table above one value's in many — the sort's own index walked from
    // its first row finds the page soonest: it stops at the page's last row. Counted only that far.
    if let Some(walk) = coll.indexes.iter().find(|i| i.fields.first().map(String::as_str) == Some(by))
        && table == coll.table_name()
    {
        let rows: i64 = conn.query_row(&format!("SELECT COALESCE(MAX(rowid), 0) FROM \"{table}\""), [], |r| r.get(0))?;
        let enough = rows / filters.len() as i64 + 1;
        let found: i64 = conn.query_row(
            &format!("SELECT COUNT(*) FROM (SELECT 1 FROM \"{table}\" {whole} LIMIT {enough})"),
            params_from_iter(whole_params.iter()),
            |r| r.get(0),
        )?;
        if found >= enough {
            let mut all: Vec<SqlValue> = projected.to_vec();
            all.extend(whole_params.iter().cloned());
            let index = format!("idx_{}_{}", coll.name, walk.name);
            return rows_of(&format!("SELECT * FROM \"{table}\" INDEXED BY \"{index}\" {whole} {order} LIMIT {per_page} OFFSET {offset}"), &all);
        }
    }
    let mut arms = Vec::new();
    let mut all: Vec<SqlValue> = Vec::new();
    for f in filters {
        let one = ListQuery { filter: Some(f), ..query.clone() };
        let Some((where_sql, params, scores)) = list_where(conn, coll, &one, auth, visibility)? else { continue };
        if !scores.is_empty() {
            return Ok(None);
        }
        arms.push(format!("SELECT * FROM (SELECT * FROM \"{table}\" {where_sql} {order} LIMIT {first})"));
        all.extend(projected.iter().cloned());
        all.extend(params);
    }
    if arms.is_empty() {
        return Ok(Some(Vec::new()));
    }
    let groups: Vec<String> = arms.chunks(GROUP).map(|g| format!("SELECT * FROM ({})", g.join(" UNION ALL "))).collect();
    rows_of(&format!("SELECT * FROM ({}) {order} LIMIT {per_page} OFFSET {offset}", groups.join(" UNION ALL ")), &all)
}

/// A list, asked of whatever `conn` reads as the collection's table.
fn list_in(conn: &Connection, collection: &str, query: &ListQuery, auth: &Auth) -> Result<Page> {
    let coll = load_collection(conn, collection)?;
    let table = coll.read_source();
    let visibility = field_visibility(conn, &coll, auth)?;
    let Some((where_sql, params, scores)) = list_where(conn, &coll, query, auth, &visibility)? else {
        return Ok(Page {
            page: 1,
            per_page: 0,
            total_items: 0,
            total_pages: 0,
            items: Vec::new(),
        });
    };

    let total: i64 = if query.skip_total {
        -1
    } else {
        conn.query_row(
            &format!("SELECT COUNT(*) FROM \"{table}\" {where_sql}"),
            params_from_iter(params.iter()),
            |r| r.get(0),
        )?
    };

    let (page, per_page) = query.normalized();
    let offset = (page - 1) * per_page;
    // The projection's parameters come first because its columns do:
    // SQLite binds by position, and a SELECT list is read before the
    // WHERE clause that follows it.
    let (mut columns, mut all) = projection(&coll, &visibility);
    let mut order = order_by(query.sort.as_deref(), &coll, &visibility)?;
    if query.search.is_none()
        && scores.is_empty()
        && columns == "*"
        && let Some(items) = merged(conn, &coll, query, auth, &visibility, &all, &order, (&where_sql, &params), offset, per_page)?
    {
        return Ok(Page {
            page,
            per_page,
            total_items: total,
            total_pages: if total < 0 { -1 } else { (total + i64::from(per_page.max(1)) - 1) / i64::from(per_page.max(1)) },
            items,
        });
    }
    // A search ranks: each record found gets its BM25 `_score` and a
    // snippet per searchable field, best first unless a sort says otherwise.
    // A filter's `@@` ranks too, by the best of what it matched, related
    // records included; the scores add up.
    let ranked = query.search.as_deref().and_then(crate::storage::filter::match_query);
    let mut join = String::new();
    let mut parts: Vec<String> = Vec::new();
    if ranked.is_some() {
        let fts = coll.search_table();
        let snippets: String = coll
            .searchable()
            .iter()
            .enumerate()
            .map(|(i, f)| format!(", snippet(\"{fts}\", {i}, char(1), char(2), '…', 24) AS \"{HIGHLIGHT}{f}\""))
            .collect();
        join = format!(
            "JOIN (SELECT t.id AS \"_sid\", -bm25(\"{fts}\") AS \"{SCORE}search\"{snippets}
                   FROM \"{fts}\" JOIN \"{}\" t ON t.rowid = \"{fts}\".rowid WHERE \"{fts}\" MATCH ?) s
             ON s.\"_sid\" = \"{table}\".id",
            coll.table_name()
        );
        if columns == "*" {
            columns = format!("\"{table}\".*");
        }
        columns.push_str(", s.*");
        parts.push(format!("\"{SCORE}search\""));
    }
    if columns == "*" && !scores.is_empty() {
        columns = format!("\"{table}\".*");
    }
    // Each score its own column, so the caller can weigh them; the same
    // name twice is told apart by its place.
    let mut named: Vec<String> = Vec::new();
    for (name, score) in &scores {
        let mut label = name.clone();
        let mut n = 2;
        while named.contains(&label) || label == "search" {
            label = format!("{name}#{n}");
            n += 1;
        }
        columns.push_str(&format!(", {} AS \"{SCORE}{label}\"", score.sql));
        all.extend(score.params.iter().cloned());
        parts.push(format!("\"{SCORE}{label}\""));
        named.push(label);
    }
    if !parts.is_empty() && query.sort.as_deref().is_none_or(|s| s.trim().is_empty()) {
        let sum: Vec<String> = parts.iter().map(|p| format!("coalesce({p}, 0)")).collect();
        order = format!("ORDER BY {} DESC", sum.join(" + "));
    }
    if let Some(words) = ranked {
        all.push(SqlValue::Text(words));
    }
    all.extend(params);
    let sql = format!("SELECT {columns} FROM \"{table}\" {join} {where_sql} {order} LIMIT {per_page} OFFSET {offset}");
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(params_from_iter(all.iter()), |row| {
        row_to_record(row, &coll).map(highlights)
    })?;
    let items = rows.collect::<rusqlite::Result<Vec<_>>>()?;

    Ok(Page {
        page,
        per_page,
        total_items: total,
        total_pages: if total < 0 { -1 } else { (total + i64::from(per_page.max(1)) - 1) / i64::from(per_page.max(1)) },
        items,
    })
}

/// The prefix of a search's snippet columns, gathered by `highlights`.
const HIGHLIGHT: &str = "_hl:";
/// The prefix of a listing's score columns, gathered into `_scores`.
const SCORE: &str = "_sc:";

/// A searched record's snippets folded into `_highlight`: `{field: html}`,
/// the text escaped and the words found in `<mark>`. Only fields that
/// matched and that the record shows, so a hidden field leaks nothing.
fn highlights(mut rec: Record) -> Record {
    rec.remove("_sid");
    // Each score by name in `_scores`, and their sum, unweighted, in `_score`.
    let named: Vec<String> = rec.keys().filter(|k| k.starts_with(SCORE)).cloned().collect();
    if !named.is_empty() {
        let mut scores = serde_json::Map::new();
        let mut sum = 0.0;
        for key in named {
            let v = rec.remove(&key).unwrap_or(Value::Null);
            sum += v.as_f64().unwrap_or(0.0);
            scores.insert(key[SCORE.len()..].to_string(), v);
        }
        rec.insert("_scores".into(), Value::Object(scores));
        rec.insert("_score".into(), serde_json::json!(sum));
    }
    let keys: Vec<String> = rec.keys().filter(|k| k.starts_with(HIGHLIGHT)).cloned().collect();
    if keys.is_empty() {
        return rec;
    }
    let mut out = serde_json::Map::new();
    for key in keys {
        let snippet = rec.remove(&key);
        let field = &key[HIGHLIGHT.len()..];
        let Some(text) = snippet.as_ref().and_then(Value::as_str) else { continue };
        if !text.contains('\u{1}') || !rec.contains_key(field) {
            continue;
        }
        let html = text
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;")
            .replace('\u{1}', "<mark>")
            .replace('\u{2}', "</mark>");
        out.insert(field.to_string(), Value::String(html));
    }
    rec.insert("_highlight".into(), Value::Object(out));
    rec
}

/// How SQLite reads a list, as `EXPLAIN QUERY PLAN` says it: the same
/// WHERE and ORDER BY as `list_in`, a line per step.
fn plan_in(conn: &Connection, collection: &str, query: &ListQuery, auth: &Auth) -> Result<Vec<String>> {
    let coll = load_collection(conn, collection)?;
    let table = coll.read_source();
    let visibility = field_visibility(conn, &coll, auth)?;
    let Some((where_sql, params, _)) = list_where(conn, &coll, query, auth, &visibility)? else {
        return Ok(Vec::new());
    };
    let (_, per_page) = query.normalized();
    let sql = format!(
        "EXPLAIN QUERY PLAN SELECT id FROM \"{table}\" {where_sql} {} LIMIT {per_page}",
        order_by(query.sort.as_deref(), &coll, &visibility)?
    );
    let mut stmt = conn.prepare(&sql)?;
    let lines = stmt.query_map(params_from_iter(params.iter()), |row| row.get::<_, String>(3))?;
    Ok(lines.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// A list's WHERE clause and its values: the caller's filter, the
/// collection's rule and a search, ANDed. `None` for a search with no words
/// to look for, which finds nothing.
fn list_where(
    conn: &Connection,
    coll: &Collection,
    query: &ListQuery,
    auth: &Auth,
    visibility: &[(String, Visibility)],
) -> Result<Option<(String, Vec<SqlValue>, Vec<(String, filter::Compiled)>)>> {
    let rule = rule_predicate(conn, coll, Action::List, auth)?;
    let mut scores = Vec::new();
    // The caller's filter and the collection's rule are ANDed, with
    // parameters pushed in the same order the clauses appear.
    let mut clauses: Vec<String> = Vec::new();
    let mut params: Vec<SqlValue> = Vec::new();
    if let Some(f) = query.filter.as_deref().filter(|f| !f.trim().is_empty()) {
        let follow = Relations {
            conn,
            from: coll,
            auth,
        };
        let (compiled, ranks) = filter::compile_ranked(
            f,
            &filterable(coll, visibility),
            &auth.context(),
            &follow,
        )?;
        clauses.push(format!("({})", compiled.sql));
        params.extend(compiled.params);
        scores = ranks;
    }
    if let Some(r) = &rule {
        clauses.push(format!("({})", r.sql));
        params.extend(r.params.iter().cloned());
    }
    // `?search=`: the full-text index, asked in the same query as
    // the rules, so a search sees what a list would.
    if let Some(words) = query.search.as_deref().filter(|w| !w.trim().is_empty()) {
        if coll.searchable().is_empty() {
            return Err(Error::bad(format!(
                "{} has no searchable field; mark one `searchable` to search it",
                coll.name
            )));
        }
        let Some(query) = crate::storage::filter::match_query(words) else {
            return Ok(None);
        };
        clauses.push(format!(
                "id IN (SELECT id FROM \"{}\" WHERE rowid IN (SELECT rowid FROM \"{fts}\" WHERE \"{fts}\" MATCH ?))",
                coll.table_name(),
                fts = coll.search_table()
            ));
        params.push(SqlValue::Text(query));
    }
    let where_sql = if clauses.is_empty() {
        String::new()
    } else {
        format!("WHERE {}", clauses.join(" AND "))
    };
    Ok(Some((where_sql, params, scores)))
}

/// Run `f` with the collection's table in the shadow of a temporary one of
/// the same name holding `rows` (raw rows, as the change log keeps them):
/// SQLite reads `temp` before `main`, so every query `f` makes — rules,
/// field visibility, filters, sorting — sees those rows and nothing else.
fn with_rows<T>(
    conn: &Connection,
    coll: &Collection,
    rows: &[Value],
    f: impl FnOnce(&Connection) -> Result<T>,
) -> Result<T> {
    if coll.extends.is_some() {
        return Err(Error::bad(format!(
            "{} extends another collection, and its past is not kept apart from it",
            coll.name
        )));
    }
    let table = coll.table_name();
    conn.execute_batch(&format!(
        "DROP TABLE IF EXISTS temp.\"{table}\"; CREATE TEMP TABLE \"{table}\" AS SELECT * FROM main.\"{table}\" WHERE 0;"
    ))?;
    let placed = (|| -> Result<()> {
        for row in rows {
            let Some(row) = row.as_object() else { continue };
            let cols: Vec<&String> = row.keys().collect();
            let sql = format!(
                "INSERT INTO temp.\"{table}\" ({}) VALUES ({})",
                cols.iter()
                    .map(|c| format!("\"{c}\""))
                    .collect::<Vec<_>>()
                    .join(", "),
                (1..=cols.len())
                    .map(|i| format!("?{i}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            );
            let values: Vec<rusqlite::types::Value> =
                cols.iter().map(|c| json_cell(&row[c.as_str()])).collect();
            // A column the collection has since lost is left out.
            if let Err(e) = conn.execute(&sql, params_from_iter(values.iter()))
                && !e.to_string().contains("has no column")
            {
                return Err(e.into());
            }
        }
        Ok(())
    })();
    let out = placed.and_then(|_| f(conn));
    conn.execute_batch(&format!("DROP TABLE IF EXISTS temp.\"{table}\";"))?;
    out
}

/// `f` asked of the collection as it stood at `at`: its table shadowed, for
/// the length of the call, by a temporary one of each record's last logged
/// row by then (not one deleted by then).
///
/// Built by SQLite in one statement: each column taken out of the logged
/// JSON where it lies (`json_extract`), a blob from the hex it was logged
/// as — never parsed into Rust and written back a row at a time, which is
/// what made a list in the past take a second over a few thousand rows —
/// and kept on the connection for the next call about the same moment.
/// How many moments of a table one connection keeps built (see
/// `with_rows_as_of`).
const ASOF_KEPT: i64 = 4;

/// A turn at building the past: at most half the machine's cores build at
/// once, whoever asks, so a loop of `asOf` with a new moment each time slows
/// its own caller down rather than the whole server. A turn not had within a
/// second is refused, 429, rather than queued without end.
struct AsOfGate;

static ASOF_BUILDING: (std::sync::Mutex<usize>, std::sync::Condvar) =
    (std::sync::Mutex::new(0), std::sync::Condvar::new());

impl AsOfGate {
    fn enter() -> Result<AsOfGate> {
        let most = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).max(1));
        let (count, freed) = &ASOF_BUILDING;
        let guard = count.lock().unwrap_or_else(|e| e.into_inner());
        let (mut guard, waited) = freed
            .wait_timeout_while(guard, std::time::Duration::from_secs(1), |n| *n >= most)
            .unwrap_or_else(|e| e.into_inner());
        if waited.timed_out() && *guard >= most {
            return Err(Error::Busy(
                "Too many moments of the past are being built at once; try again shortly".into(),
            ));
        }
        *guard += 1;
        Ok(AsOfGate)
    }
}

impl Drop for AsOfGate {
    fn drop(&mut self) {
        let (count, freed) = &ASOF_BUILDING;
        *count.lock().unwrap_or_else(|e| e.into_inner()) -= 1;
        freed.notify_one();
    }
}

fn with_rows_as_of<T>(
    conn: &Connection,
    coll: &Collection,
    at: &str,
    f: impl FnOnce(&Connection) -> Result<T>,
) -> Result<T> {
    if !coll.history {
        return Err(Error::bad(format!(
            "{} does not keep its history; `history: true` makes it",
            coll.name
        )));
    }
    if coll.extends.is_some() {
        return Err(Error::bad(format!(
            "{} extends another collection, and its past is not kept apart from it",
            coll.name
        )));
    }
    let Some(ms) = millis_of(at) else {
        return Err(Error::bad(format!(
            "asOf {at:?} is not a date (2026-06-30) or a time (2026-06-30T17:00:00Z)"
        )));
    };
    let table = coll.table_name();
    let quoted = |c: &str| format!("\"{}\"", c.replace('"', "\"\""));
    let columns: Vec<String> = conn
        .prepare(&format!(
            "SELECT name FROM pragma_table_info('{}')",
            table.replace('\'', "''")
        ))?
        .query_map([], |r| r.get::<_, String>(0))?
        .filter_map(|c| c.ok())
        .collect();

    // Kept on this connection, to be used again: the past does not change.
    // What it was built from is its key — the moment, the last change logged
    // by then, and the table's columns — and anything logged since at or
    // before that moment, or a column added or taken away, builds it anew.
    //
    // A few moments are kept per table, the least recently used given up
    // first, so people looking at different moments do not throw out each
    // other's.
    let last: i64 = conn.query_row(
        "SELECT COALESCE(MAX(seq), 0) FROM __changes WHERE collection = ?1 AND at_ms <= ?2",
        rusqlite::params![coll.name, ms],
        |r| r.get(0),
    )?;
    let key = format!("{ms}:{last}:{}", columns.join(","));
    conn.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS __asof_slots (tbl TEXT NOT NULL, slot INTEGER NOT NULL, key TEXT NOT NULL, used INTEGER NOT NULL, PRIMARY KEY (tbl, slot))",
    )?;
    let found: Option<i64> = conn
        .query_row(
            "SELECT slot FROM temp.__asof_slots WHERE tbl = ?1 AND key = ?2",
            rusqlite::params![table, key],
            |r| r.get(0),
        )
        .ok();
    let slot = match found {
        Some(slot) => slot,
        None => {
            let taken: i64 = conn.query_row(
                "SELECT COUNT(*) FROM temp.__asof_slots WHERE tbl = ?1",
                [&table],
                |r| r.get(0),
            )?;
            let slot = if taken < ASOF_KEPT {
                taken
            } else {
                conn.query_row(
                    "SELECT slot FROM temp.__asof_slots WHERE tbl = ?1 ORDER BY used LIMIT 1",
                    [&table],
                    |r| r.get(0),
                )?
            };
            let kept = format!("_asof_{table}_{slot}");
            // Building the past is the costly part, and anyone may ask for
            // any moment: only so many are built at once across the server,
            // and a caller who cannot get a turn soon is told to come back.
            let _turn = AsOfGate::enter()?;
            let path = |c: &str| c.replace('\'', "''").replace('"', "\\\"");
            let picked: Vec<String> = columns
                .iter()
                .map(|c| {
                    let (at, blob) = (format!("'$.\"{}\"'", path(c)), format!("'$.\"{}\".\"$b\"'", path(c)));
                    format!("CASE WHEN json_type(row, {blob}) = 'text' THEN unhex(json_extract(row, {blob})) ELSE json_extract(row, {at}) END")
                })
                .collect();
            conn.execute_batch(&format!(
                "DROP TABLE IF EXISTS temp.{k}; CREATE TEMP TABLE {k} AS SELECT * FROM main.{t} WHERE 0;",
                k = quoted(&kept),
                t = quoted(&table)
            ))?;
            conn.execute(
                &format!(
                    "INSERT INTO temp.{k} ({cols}) SELECT {picked} FROM __changes WHERE seq IN (
                         SELECT MAX(seq) FROM __changes WHERE collection = ?1 AND at_ms <= ?2 GROUP BY record
                     ) AND row IS NOT NULL",
                    k = quoted(&kept),
                    cols = columns.iter().map(|c| quoted(c)).collect::<Vec<_>>().join(", "),
                    picked = picked.join(", "),
                ),
                rusqlite::params![coll.name, ms],
            )?;
            conn.execute(
                "INSERT OR REPLACE INTO temp.__asof_slots (tbl, slot, key, used) VALUES (?1, ?2, ?3, 0)",
                rusqlite::params![table, slot, key],
            )?;
            slot
        }
    };
    conn.execute(
        "UPDATE temp.__asof_slots SET used = (SELECT COALESCE(MAX(used), 0) + 1 FROM temp.__asof_slots) WHERE tbl = ?1 AND slot = ?2",
        rusqlite::params![table, slot],
    )?;
    let kept = format!("_asof_{table}_{slot}");

    // In the table's place for the length of the call — a rename, not a
    // copy — and put back aside after, whatever `f` did, so nothing else
    // on this connection ever reads the past for the present.
    conn.execute_batch(&format!(
        "ALTER TABLE temp.{} RENAME TO {};",
        quoted(&kept),
        quoted(&table)
    ))?;
    let out = f(conn);
    let back = conn.execute_batch(&format!(
        "ALTER TABLE temp.{} RENAME TO {};",
        quoted(&table),
        quoted(&kept)
    ));
    if back.is_err() {
        // It could not be put back aside: dropped, and forgotten, rather
        // than left shadowing the table.
        let _ = conn.execute_batch(&format!("DROP TABLE IF EXISTS temp.{};", quoted(&table)));
        let _ = conn.execute(
            "DELETE FROM temp.__asof_slots WHERE tbl = ?1 AND slot = ?2",
            rusqlite::params![table, slot],
        );
    }
    out
}

/// One logged version as `auth` may see it: `None` if the view rule, asked
/// of that version, says they may not.
fn version_seen(
    conn: &Connection,
    coll: &Collection,
    id: &str,
    row: &Value,
    auth: &Auth,
) -> Result<Option<Record>> {
    with_rows(conn, coll, std::slice::from_ref(row), |c| {
        let rule = rule_predicate(c, coll, Action::View, auth)?;
        if !row_passes(c, coll, id, &rule)? {
            return Ok(None);
        }
        read_back(c, coll, id, auth).map(Some)
    })
}

/// What changed between two versions of a record, field by field.
fn changed_fields(before: Option<&Record>, after: Option<&Record>) -> Vec<Value> {
    let empty = Record::new();
    let (b, a) = (before.unwrap_or(&empty), after.unwrap_or(&empty));
    let mut names: Vec<&String> = b.keys().chain(a.keys()).collect();
    names.sort();
    names.dedup();
    names
        .into_iter()
        .filter(|n| !matches!(n.as_str(), "updated_at" | "created_at" | "updated_by" | "created_by" | "collectionName" | "collectionId"))
        .filter(|n| b.get(*n) != a.get(*n))
        .map(|n| serde_json::json!({ "field": n, "from": b.get(n).cloned().unwrap_or(Value::Null), "to": a.get(n).cloned().unwrap_or(Value::Null) }))
        .collect()
}

/// Start or stop keeping a collection's history. Starting takes a baseline,
/// each record as it stands, so a record older than its history has a past
/// to begin from; stopping keeps what was logged.
fn set_history(tx: &Connection, coll: &Collection, on: bool, now: &str) -> Result<()> {
    let already: bool = tx.query_row(
        "SELECT EXISTS (SELECT 1 FROM __history WHERE collection = ?1)",
        [&coll.name],
        |r| r.get(0),
    )?;
    if !on {
        tx.execute("DELETE FROM __history WHERE collection = ?1", [&coll.name])?;
        return Ok(());
    }
    if already {
        return Ok(());
    }
    tx.execute(
        "INSERT INTO __history (collection, since) VALUES (?1, ?2)",
        rusqlite::params![coll.name, now],
    )?;
    let mut journal = Journal::new();
    take_rows(tx, &coll.table_name(), "1 = 1", &[], &mut journal)?;
    let at_ms = millis_of(now).unwrap_or_default();
    for entry in journal {
        let row = &entry["r"];
        let Some(id) = row["id"].as_str() else {
            continue;
        };
        tx.execute(
            "INSERT INTO __changes (collection, record, action, at, at_ms, who, row) VALUES (?1, ?2, 'baseline', ?3, ?4, '', ?5)",
            rusqlite::params![coll.name, id, now, at_ms, row.to_string()],
        )?;
    }
    Ok(())
}

/// A record's row as stored, column by column.
fn raw_row(tx: &Connection, table: &str, id: &str) -> Result<Option<Value>> {
    let mut journal = Journal::new();
    take_rows(tx, table, "id = ?1", &[&id], &mut journal)?;
    Ok(journal.into_iter().next().map(|entry| entry["r"].clone()))
}

/// Milliseconds since 1970 of an RFC 3339 time, or of a date (its start).
pub(crate) fn millis_of(at: &str) -> Option<i64> {
    let parsed = time::OffsetDateTime::parse(at, &time::format_description::well_known::Rfc3339)
        .ok()
        .or_else(|| {
            let date = time::Date::parse(
                at,
                time::macros::format_description!("[year]-[month]-[day]"),
            )
            .ok()?;
            Some(date.midnight().assume_utc())
        })?;
    Some((parsed.unix_timestamp_nanos() / 1_000_000) as i64)
}

/// The change log (see migration `history`): the record's row as it now
/// stands — none, for a delete — appended in the write's own transaction,
/// for a collection that keeps its history. Nothing, for one that does not.
fn log_change(
    tx: &Connection,
    coll: &Collection,
    id: &str,
    action: &str,
    auth: &Auth,
    now: &str,
) -> Result<()> {
    if !coll.history {
        return Ok(());
    }
    let row = if action == "delete" {
        None
    } else {
        raw_row(tx, &coll.table_name(), id)?
    };
    let who = auth.id.clone().unwrap_or_else(|| {
        if auth.superuser {
            "superuser".into()
        } else {
            String::new()
        }
    });
    tx.execute(
        "INSERT INTO __changes (collection, record, action, at, at_ms, who, row, reason) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        rusqlite::params![
            coll.name,
            id,
            action,
            now,
            millis_of(now).unwrap_or_default(),
            who,
            row.map(|r| r.to_string()),
            auth.reason,
        ],
    )?;
    Ok(())
}

fn take_rows(
    tx: &Connection,
    table: &str,
    where_sql: &str,
    params: &[&dyn rusqlite::ToSql],
    journal: &mut Journal,
) -> Result<()> {
    let mut stmt = tx.prepare(&format!("SELECT * FROM \"{table}\" WHERE {where_sql}"))?;
    let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let rows = stmt.query_map(params, |row| {
        let mut out = serde_json::Map::new();
        for (i, name) in names.iter().enumerate() {
            out.insert(name.clone(), cell_json(row.get_ref(i)?));
        }
        Ok(out)
    })?;
    for row in rows {
        journal.push(serde_json::json!({ "t": table, "r": Value::Object(row?) }));
    }
    Ok(())
}

fn cascade_delete(tx: &Connection, collection_name: &str, id: &str, depth: u32) -> Result<()> {
    cascade_delete_into(tx, collection_name, id, depth, &mut Vec::new())
}

fn cascade_delete_into(
    tx: &Connection,
    collection_name: &str,
    id: &str,
    depth: u32,
    journal: &mut Journal,
) -> Result<()> {
    if depth > 16 {
        return Err(Error::bad(
            "relation cascade exceeded 16 levels; check for a cycle in your schema",
        ));
    }
    let all: Vec<Collection> = {
        let mut stmt = tx.prepare(&format!("SELECT {COLLECTION_READ} FROM __collections"))?;
        let rows = stmt.query_map([], row_to_collection)?;
        rows.collect::<rusqlite::Result<_>>()?
    };
    for other in &all {
        for (field, target) in other.relations() {
            if target != collection_name {
                continue;
            }
            let table = other.table_name();
            if field.cascade_delete {
                let victims: Vec<String> = {
                    let mut stmt = tx.prepare(&format!(
                        "SELECT id FROM \"{table}\" WHERE \"{}\" = ?1",
                        field.name
                    ))?;
                    let rows = stmt.query_map([id], |r| r.get::<_, String>(0))?;
                    rows.collect::<rusqlite::Result<_>>()?
                };
                for victim in victims {
                    take_rows(tx, &table, "id = ?1", &[&victim], journal)?;
                    take_rows(
                        tx,
                        "__files",
                        "collection = ?1 AND record_id = ?2",
                        &[&other.name, &victim],
                        journal,
                    )?;
                    tx.execute(&format!("DELETE FROM \"{table}\" WHERE id = ?1"), [&victim])?;
                    // Its files stop counting against the allowance with it.
                    // The bytes on disk are cleaned up separately; what
                    // matters here is that a deleted record does not go on
                    // being charged for.
                    tx.execute(
                        "DELETE FROM __files WHERE collection = ?1 AND record_id = ?2",
                        rusqlite::params![&other.name, &victim],
                    )?;
                    cascade_delete_into(tx, &other.name, &victim, depth + 1, journal)?;
                }
            } else {
                let cleared: Vec<String> = {
                    let mut stmt = tx.prepare(&format!(
                        "SELECT id FROM \"{table}\" WHERE \"{}\" = ?1",
                        field.name
                    ))?;
                    let rows = stmt.query_map([id], |r| r.get::<_, String>(0))?;
                    rows.collect::<rusqlite::Result<_>>()?
                };
                if !cleared.is_empty() {
                    journal.push(
                        serde_json::json!({ "t": table, "f": field.name, "v": id, "ids": cleared }),
                    );
                }
                tx.execute(
                    &format!(
                        "UPDATE \"{table}\" SET \"{}\" = NULL WHERE \"{}\" = ?1",
                        field.name, field.name
                    ),
                    [id],
                )?;
            }
        }
    }
    Ok(())
}

/// Create the built-in administrators collection if it is absent.
///
/// It bypasses `validate_schema` deliberately: its name is reserved precisely
/// so that no user collection can collide with it.
/// The collection every person in every application is one row of.
///
/// Created on demand like `_superusers` rather than in a migration, so
/// deleting it heals on the next start, and so a database that has never had
/// a profile collection still has somewhere for sign-in to point.
///
/// Rules stay closed. An application reads people through its own collection,
/// where its own rules say who may see whom; this table is addresses and
/// password hashes, and there is no application that needs to list it.
fn ensure_users(conn: &Connection, sys: &Sys) -> Result<()> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM __collections WHERE name = ?1",
            [schema::USERS],
            |r| r.get(0),
        )
        .optional()?;
    if exists.is_some() {
        return Ok(());
    }
    let now = sys.clock.now();
    let collection = Collection {
        query: None,
        history: false,
        id: sys.ids.new_id(),
        name: schema::USERS.to_string(),
        collection_type: schema::CollectionType::Auth,
        schema: Vec::new(),
        indexes: Vec::new(),
        rules: schema::Rules::default(),
        carried: schema::Carried::new(),
        extends: None,
        created_at: now.clone(),
        updated_at: now,
    };
    conn.execute(
        &format!(
            "INSERT INTO __collections ({COLLECTION_COLUMNS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)"
        ),
        rusqlite::params![
            collection.id,
            collection.name,
            "auth",
            "[]",
            "[]",
            "{}",
            collection.created_at,
            collection.updated_at,
            Option::<String>::None,
            "{}",
        ],
    )?;
    conn.execute_batch(&collection.create_table_sql())?;
    Ok(())
}

/// The two built-in collections translations live in. See `i18n`.
///
/// Ordinary collections, so a translation is a record like any other: the
/// rules say who may read and write it, a write is published to whoever
/// subscribes, and the dashboard lists them. Created on demand, like the
/// others, so a project that never translates carries two empty tables and
/// nothing else.
fn ensure_translations(conn: &Connection, sys: &Sys) -> Result<()> {
    use serde_json::json;
    // Published rows (`session = ""`) are what every reader gets, so anybody
    // may read them. A session's drafts are the translators'.
    let readable = format!(
        "session = \"\" || @request.auth.roles ~ \"{}\"",
        crate::i18n::TRANSLATOR
    );
    let translator = format!("@request.auth.roles ~ \"{}\"", crate::i18n::TRANSLATOR);
    let built_in = [
        (
            crate::i18n::TRANSLATIONS,
            json!([
                { "name": "session", "type": "text" },
                { "name": "key", "type": "text", "required": true },
                { "name": "locale", "type": "text", "required": true },
                { "name": "text", "type": "text" },
                { "name": "updated_by", "type": "text" }
            ]),
            json!([{ "name": "entry", "fields": ["session", "key", "locale"], "unique": true }]),
            json!({ "list": readable, "view": readable }),
        ),
        (
            crate::i18n::SESSIONS,
            json!([
                { "name": "name", "type": "text", "required": true },
                { "name": "status", "type": "select", "values": ["open", "applied", "discarded"], "required": true },
                { "name": "created_by", "type": "text" },
                { "name": "closed_by", "type": "text" }
            ]),
            json!([]),
            json!({ "list": translator, "view": translator }),
        ),
    ];
    // The secret session links are signed with (see `i18n`). Made here, once,
    // and never overwritten: made on first use instead, two requests at once
    // could each make one, the second replacing the first, and every link
    // signed with the first would stop working.
    let secret: String = (0..4).map(|_| sys.ids.new_id()).collect();
    conn.execute(
        "INSERT OR IGNORE INTO __settings (key, value) VALUES (?1, ?2)",
        rusqlite::params![crate::i18n::LINK_SECRET, secret],
    )?;
    ensure_built_in(conn, sys, &built_in)
}

fn ensure_built_in(conn: &Connection, sys: &Sys, built_in: &[(&str, serde_json::Value, serde_json::Value, serde_json::Value)]) -> Result<()> {
    for (name, schema, indexes, rules) in built_in {
        let name = *name;
        let exists: Option<i64> = conn
            .query_row("SELECT 1 FROM __collections WHERE name = ?1", [name], |r| {
                r.get(0)
            })
            .optional()?;
        if exists.is_some() {
            continue;
        }
        let now = sys.clock.now();
        let bad = |e: serde_json::Error| Error::Other(anyhow::anyhow!(e));
        let collection = Collection {
            query: None,
            history: false,
            id: sys.ids.new_id(),
            name: name.to_string(),
            collection_type: schema::CollectionType::Base,
            schema: serde_json::from_value(schema.clone()).map_err(bad)?,
            indexes: serde_json::from_value(indexes.clone()).map_err(bad)?,
            rules: serde_json::from_value(rules.clone()).map_err(bad)?,
            carried: schema::Carried::new(),
            extends: None,
            created_at: now.clone(),
            updated_at: now,
        };
        conn.execute(
            &format!(
                "INSERT INTO __collections ({COLLECTION_COLUMNS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)"
            ),
            rusqlite::params![
                collection.id,
                collection.name,
                "base",
                schema.to_string(),
                indexes.to_string(),
                rules.to_string(),
                collection.created_at,
                collection.updated_at,
                Option::<String>::None,
                "{}",
            ],
        )?;
        conn.execute_batch(&collection.create_table_sql())?;
        for sql in collection.create_index_sql() {
            conn.execute_batch(&sql)?;
        }
    }
    Ok(())
}

/// Create, replace or remove one translation entry, inside the caller's
/// transaction.
fn put_translation(
    tx: &Connection,
    sys: &Sys,
    session: &str,
    key: &str,
    locale: &str,
    text: Option<&str>,
    by: &str,
) -> Result<(String, crate::realtime::Action)> {
    use crate::realtime::Action;
    let table = schema::table_name_for(crate::i18n::TRANSLATIONS);
    let existing: Option<String> = tx
        .query_row(
            &format!("SELECT id FROM \"{table}\" WHERE session = ?1 AND key = ?2 AND locale = ?3"),
            rusqlite::params![session, key, locale],
            |r| r.get(0),
        )
        .optional()?;
    let now = sys.clock.now();
    match (existing, text) {
        // Removing from the published table deletes the row. Removing in a
        // session keeps an empty draft: it is the session saying "take this
        // out", which applying has to see.
        (Some(id), None) if session.is_empty() => {
            tx.execute(&format!("DELETE FROM \"{table}\" WHERE id = ?1"), [&id])?;
            Ok((id, Action::Delete))
        }
        (Some(id), text) => {
            tx.execute(
                &format!(
                    "UPDATE \"{table}\" SET text = ?1, updated_at = ?2, updated_by = ?3 WHERE id = ?4"
                ),
                rusqlite::params![text.unwrap_or(""), now, by, id],
            )?;
            Ok((id, Action::Update))
        }
        (None, None) if session.is_empty() => Ok((String::new(), Action::Delete)),
        (None, text) => {
            let id = sys.ids.new_id();
            tx.execute(
                &format!(
                    "INSERT INTO \"{table}\" (id, created_at, updated_at, session, key, locale, text, updated_by)
                     VALUES (?1, ?2, ?2, ?3, ?4, ?5, ?6, ?7)"
                ),
                rusqlite::params![id, now, session, key, locale, text.unwrap_or(""), by],
            )?;
            Ok((id, Action::Create))
        }
    }
}

/// Refuse a session that is not open: applied and discarded are final.
/// One statement's rows as JSON objects (a BLOB as null).
fn rows_of(
    conn: &Connection,
    sql: &str,
    params: &[Value],
) -> Result<Vec<serde_json::Map<String, Value>>> {
    let mut stmt = conn.prepare(sql)?;
    let names: Vec<String> = stmt.column_names().iter().map(|s| s.to_string()).collect();
    let bound: Vec<rusqlite::types::Value> = params.iter().map(to_sql).collect();
    let rows = stmt.query_map(rusqlite::params_from_iter(bound.iter()), |row| {
        let mut out = serde_json::Map::new();
        for (i, name) in names.iter().enumerate() {
            let v = match row.get_ref(i)? {
                rusqlite::types::ValueRef::Null => Value::Null,
                rusqlite::types::ValueRef::Integer(n) => Value::from(n),
                rusqlite::types::ValueRef::Real(f) => Value::from(f),
                rusqlite::types::ValueRef::Text(t) => {
                    Value::String(String::from_utf8_lossy(t).into_owned())
                }
                rusqlite::types::ValueRef::Blob(_) => Value::Null,
            };
            out.insert(name.clone(), v);
        }
        Ok(out)
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn open_session(tx: &Connection, session: &str) -> Result<()> {
    let status: Option<String> = tx
        .query_row(
            &format!(
                "SELECT status FROM \"{}\" WHERE id = ?1",
                schema::table_name_for(crate::i18n::SESSIONS)
            ),
            [session],
            |r| r.get(0),
        )
        .optional()?;
    match status.as_deref() {
        Some("open") => Ok(()),
        Some(other) => Err(Error::Conflict(format!("this session is already {other}"))),
        None => Err(Error::NotFound(format!("translation session {session}"))),
    }
}

fn close_session(tx: &Connection, sys: &Sys, session: &str, status: &str, by: &str) -> Result<()> {
    tx.execute(
        &format!(
            "UPDATE \"{}\" SET status = ?1, closed_by = ?2, updated_at = ?3 WHERE id = ?4",
            schema::table_name_for(crate::i18n::SESSIONS)
        ),
        rusqlite::params![status, by, sys.clock.now(), session],
    )?;
    Ok(())
}

fn ensure_superusers(conn: &Connection, sys: &Sys) -> Result<()> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM __collections WHERE name = ?1",
            [auth::SUPERUSERS],
            |r| r.get(0),
        )
        .optional()?;
    if exists.is_some() {
        return Ok(());
    }
    let now = sys.clock.now();
    let collection = Collection {
        query: None,
        history: false,
        id: sys.ids.new_id(),
        name: auth::SUPERUSERS.to_string(),
        collection_type: schema::CollectionType::Auth,
        schema: Vec::new(),
        indexes: Vec::new(),
        // Every rule stays None: only a superuser token reaches these rows.
        rules: schema::Rules::default(),
        carried: schema::Carried::new(),
        extends: None,
        created_at: now.clone(),
        updated_at: now,
    };
    conn.execute(
        &format!(
            "INSERT INTO __collections ({COLLECTION_COLUMNS}) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)"
        ),
        rusqlite::params![
            collection.id,
            collection.name,
            "auth",
            "[]",
            "[]",
            "{}",
            collection.created_at,
            collection.updated_at,
            Option::<String>::None,
            "{}",
        ],
    )?;
    conn.execute_batch(&collection.create_table_sql())?;
    Ok(())
}


#[async_trait]
impl Storage for SqliteStore {
    fn sys(&self) -> &Sys {
        &self.sys
    }

    async fn migrate(&self) -> Result<()> {
        // In a swarm, the leader migrates; a follower's file is the leader's, page for page, migrations and all.
        if crate::swarm::data::follows() {
            return Ok(());
        }
        let sys = self.sys.clone();
        self.with_conn(move |conn| {
            migrations::run(conn, &sys)?;
            // Not a migration: the built-in administrators collection is
            // created on demand rather than versioned, so that deleting it
            // heals on the next start.
            ensure_superusers(conn, &sys)?;
            ensure_users(conn, &sys)?;
            ensure_translations(conn, &sys)?;
            ensure_built_in(conn, &sys, &crate::tasks::collections())?;
            ensure_built_in(conn, &sys, &crate::workflows::collections())?;
            ensure_built_in(conn, &sys, &crate::streams::collections())?;
            // The apps' plugins' files (see `vfs`).
            conn.execute_batch(crate::vfs::SCHEMA)?;
            super::attach::register(conn, &sys)?;
            // Nor is this. The write-once triggers are derived from the
            // schema rather than versioned, so a database written before
            // they existed — or one whose trigger somebody dropped — is
            // guarded again from the next start rather than from the next
            // time its schema happens to be edited.
            rebuild_write_once(conn)?;
            rebuild_identity_views(conn)?;
            heal_search(conn)?;
            Ok(())
        })
        .await
    }

    fn changed_beneath(&self) {
        self.token_keys.lock().expect("token key cache").clear();
        self.apps_generation.fetch_add(1, Ordering::Relaxed);
    }

    async fn migration_status(&self) -> Result<Vec<(i64, String, String)>> {
        self.with_conn(|conn| migrations::applied(conn)).await
    }

    async fn restore(&self, from: std::path::PathBuf) -> Result<()> {
        self.with_conn(move |conn| {
            let source =
                Connection::open_with_flags(&from, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                    .map_err(|e| {
                        Error::Other(anyhow::anyhow!("opening {}: {e}", from.display()))
                    })?;
            // All the pages in one step (-1), so nothing sees half of them.
            // (`run_to_completion` insists on a positive count.) Busy or
            // locked is another connection writing: tried again shortly.
            let backup = rusqlite::backup::Backup::new(&source, conn)?;
            for _ in 0..500 {
                match backup.step(-1)? {
                    rusqlite::backup::StepResult::Done => return Ok(()),
                    _ => std::thread::sleep(Duration::from_millis(10)),
                }
            }
            Err(Error::Other(anyhow::anyhow!(
                "the database stayed busy for 5 s"
            )))
        })
        .await?;
        self.changed_beneath();
        Ok(())
    }

    async fn read_pages(&self, mut visit: Box<dyn for<'a> FnMut(u32, &'a [u8]) -> Result<()> + Send>) -> Result<u32> {
        self.with_conn(move |conn| {
            // One read transaction: every page as one moment has them, while writers go on.
            let tx = conn.transaction()?;
            // A damaged database is said, not kept as if it were a good one: its last good backups
            // are then still the newest ones to restore.
            let checked: String = tx.query_row("PRAGMA quick_check", [], |r| r.get(0))?;
            if checked != "ok" {
                return Err(Error::Other(anyhow::anyhow!("the database is damaged ({checked}): not backed up; restore the last good backup")));
            }
            let size: u32 = tx.query_row("PRAGMA page_size", [], |r| r.get(0))?;
            {
                let mut pages = tx.prepare("SELECT pgno, data FROM sqlite_dbpage ORDER BY pgno")?;
                let mut rows = pages.query([])?;
                while let Some(row) = rows.next()? {
                    let number: u32 = row.get(0)?;
                    let data = row.get_ref(1)?.as_blob().map_err(|e| Error::Other(anyhow::anyhow!("page {number}: {e}")))?;
                    visit(number, data)?;
                }
            }
            tx.commit()?;
            Ok(size)
        })
        .await
    }

    async fn snapshot(&self, path: std::path::PathBuf) -> Result<u64> {
        self.with_conn(move |conn| {
            if let Some(parent) = path.parent() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    Error::Other(anyhow::anyhow!("creating {}: {e}", parent.display()))
                })?;
            }
            if path.exists() {
                return Err(Error::Conflict(format!(
                    "{} already exists",
                    path.display()
                )));
            }
            // VACUUM INTO writes a consistent copy without blocking writers,
            // and compacts it on the way out.
            let target = path.to_string_lossy().replace('\'', "''");
            conn.execute_batch(&format!("VACUUM INTO '{target}'"))?;
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            Ok(size)
        })
        .await
    }

    async fn jwt_secret(&self) -> Result<String> {
        if let Some(cached) = self.secret.get() {
            return Ok(cached.clone());
        }
        let loaded: String = self
            .with_conn(|conn| {
                Ok(conn.query_row(
                    "SELECT value FROM __settings WHERE key = ?1",
                    [JWT_SECRET_KEY],
                    |r| r.get(0),
                )?)
            })
            .await?;
        // A racing caller may have stored it first; either value is the same.
        let _ = self.secret.set(loaded.clone());
        Ok(loaded)
    }

    fn store_ops(&self) -> u64 {
        self.ops.load(Ordering::Relaxed)
    }

    async fn auth_lookup(&self, collection: &str, email: &str) -> Result<Option<AuthLookup>> {
        let collection = collection.to_string();
        let email = email.to_string();
        self.with_conn(move |conn| {
            let coll = load_collection(conn, &collection)?;
            if !coll.carries_identity() {
                return Err(Error::bad(format!(
                    "{collection:?} is not an auth collection"
                )));
            }
            // Credentials are the identity's, and for a profile collection
            // that is another table. The id is shared, so what comes back
            // identifies the row in *this* collection as well.
            let credentials = load_collection(
                conn,
                coll.identity_collection().unwrap_or(coll.name.as_str()),
            )?;
            let found = conn
                .query_row(
                    &format!(
                        "SELECT id, email, password_hash, verified, token_key FROM \"{}\" WHERE email = ?1",
                        credentials.table_name()
                    ),
                    [&email],
                    |r| {
                        Ok(AuthLookup {
                            id: r.get(0)?,
                            email: r.get(1)?,
                            password_hash: r.get(2)?,
                            verified: r.get::<_, i64>(3)? != 0,
                            token_key: r.get(4)?,
                        })
                    },
                )
                .optional()?;

            // Somebody Sluurp knows who has no profile in this application is
            // not a caller here. Reported as "no such account" rather than as
            // a refusal, because saying which of the two it was would tell an
            // anonymous caller where somebody does have an account.
            if let Some(hit) = &found
                && coll.extends.is_some()
            {
                let profile: Option<i64> = conn
                    .query_row(
                        &format!("SELECT 1 FROM \"{}\" WHERE id = ?1", coll.table_name()),
                        [&hit.id],
                        |r| r.get(0),
                    )
                    .optional()?;
                if profile.is_none() {
                    return Ok(None);
                }
            }
            Ok(found)
        })
        .await
    }

    async fn token_key(&self, collection: &str, id: &str) -> Result<Option<String>> {
        let cache_key = format!("{collection}/{id}");
        if let Some((value, at)) = self
            .token_keys
            .lock()
            .expect("token key cache")
            .get(&cache_key)
            && at.elapsed() < TOKEN_KEY_TTL
        {
            return Ok(Some(value.clone()));
        }

        let collection = collection.to_string();
        let id = id.to_string();
        let found: Option<String> = self
            .with_conn(move |conn| {
                let coll = load_collection(conn, &collection)?;
                if !coll.carries_identity() {
                    return Ok(None);
                }
                let credentials = load_collection(
                    conn,
                    coll.identity_collection().unwrap_or(coll.name.as_str()),
                )?;
                Ok(conn
                    .query_row(
                        &format!(
                            "SELECT token_key FROM \"{}\" WHERE id = ?1",
                            credentials.table_name()
                        ),
                        [&id],
                        |r| r.get(0),
                    )
                    .optional()?)
            })
            .await?;

        if let Some(value) = &found {
            self.token_keys
                .lock()
                .expect("token key cache")
                .insert(cache_key, (value.clone(), Instant::now()));
        }
        Ok(found)
    }

    async fn store_link(
        &self,
        token_hash: &str,
        purpose: &str,
        collection: &str,
        record: &str,
        expires: &str,
    ) -> Result<()> {
        let (hash, purpose, collection, record, expires) = (
            token_hash.to_string(),
            purpose.to_string(),
            collection.to_string(),
            record.to_string(),
            expires.to_string(),
        );
        let now = self.sys.clock.now();
        self.with_conn(move |conn| {
            conn.execute(
                "INSERT INTO __email_links
                     (token_hash, purpose, collection, record, expires, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![hash, purpose, collection, record, expires, now],
            )?;
            Ok(())
        })
        .await
    }

    async fn take_link(
        &self,
        token_hash: &str,
        purpose: &str,
        now: &str,
    ) -> Result<Option<(String, String)>> {
        let (hash, purpose, now) = (token_hash.to_string(), purpose.to_string(), now.to_string());
        self.with_conn(move |conn| {
            let tx = write(conn)?;
            // RFC 3339 in UTC sorts as text, which is what lets expiry be a
            // string comparison rather than a parse on every row.
            let found: Option<(String, String)> = tx
                .query_row(
                    "SELECT collection, record FROM __email_links
                     WHERE token_hash = ?1 AND purpose = ?2 AND used IS NULL AND expires > ?3",
                    rusqlite::params![hash, purpose, now],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((collection, record)) = &found {
                tx.execute(
                    "UPDATE __email_links SET used = ?4
                     WHERE collection = ?1 AND record = ?2 AND purpose = ?3 AND used IS NULL",
                    rusqlite::params![collection, record, purpose, now],
                )?;
            }
            tx.commit()?;
            Ok(found)
        })
        .await
    }

    async fn peek_link(
        &self,
        token_hash: &str,
        purpose: &str,
        now: &str,
    ) -> Result<Option<(String, String)>> {
        let (hash, purpose, now) = (token_hash.to_string(), purpose.to_string(), now.to_string());
        self.with_conn(move |conn| {
            Ok(conn
                .query_row(
                    "SELECT collection, record FROM __email_links
                     WHERE token_hash = ?1 AND purpose = ?2 AND used IS NULL AND expires > ?3",
                    rusqlite::params![hash, purpose, now],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?)
        })
        .await
    }

    async fn strike_link(&self, token_hash: &str, limit: i64, now: &str) -> Result<bool> {
        let (hash, now) = (token_hash.to_string(), now.to_string());
        self.with_conn(move |conn| {
            let tx = write(conn)?;
            tx.execute(
                "UPDATE __email_links SET attempts = attempts + 1 WHERE token_hash = ?1",
                [&hash],
            )?;
            // Closed in the same transaction as the strike that reached the
            // limit, so there is no moment where the count is over and the
            // link still answers.
            tx.execute(
                "UPDATE __email_links SET used = ?2
                 WHERE token_hash = ?1 AND used IS NULL AND attempts >= ?3",
                rusqlite::params![hash, now, limit],
            )?;
            let open: bool = tx
                .query_row(
                    "SELECT used IS NULL FROM __email_links WHERE token_hash = ?1",
                    [&hash],
                    |r| r.get(0),
                )
                .optional()?
                .unwrap_or(false);
            tx.commit()?;
            Ok(open)
        })
        .await
    }

    async fn two_factor(
        &self,
        collection: &str,
        record: &str,
    ) -> Result<Option<crate::storage::TwoFactor>> {
        let (collection, record) = (collection.to_string(), record.to_string());
        self.with_conn(move |conn| {
            Ok(conn
                .query_row(
                    "SELECT collection, record, secret, enabled, last_step FROM __two_factor
                     WHERE collection = ?1 AND record = ?2",
                    rusqlite::params![collection, record],
                    |r| {
                        Ok(crate::storage::TwoFactor {
                            collection: r.get(0)?,
                            record: r.get(1)?,
                            secret: r.get(2)?,
                            enabled: r.get::<_, i64>(3)? != 0,
                            last_step: r.get(4)?,
                        })
                    },
                )
                .optional()?)
        })
        .await
    }

    async fn put_two_factor(&self, factor: &crate::storage::TwoFactor) -> Result<()> {
        let factor = factor.clone();
        let now = self.sys.clock.now();
        self.with_conn(move |conn| {
            conn.execute(
                "INSERT INTO __two_factor (collection, record, secret, enabled, last_step, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (collection, record) DO UPDATE SET
                     secret = excluded.secret,
                     enabled = excluded.enabled,
                     last_step = excluded.last_step",
                rusqlite::params![
                    factor.collection,
                    factor.record,
                    factor.secret,
                    factor.enabled as i64,
                    factor.last_step,
                    now,
                ],
            )?;
            Ok(())
        })
        .await
    }

    async fn remove_two_factor(&self, collection: &str, record: &str) -> Result<()> {
        let (collection, record) = (collection.to_string(), record.to_string());
        self.with_conn(move |conn| {
            conn.execute(
                "DELETE FROM __two_factor WHERE collection = ?1 AND record = ?2",
                rusqlite::params![collection, record],
            )?;
            Ok(())
        })
        .await
    }

    async fn rotate_token_key(&self, collection: &str, id: &str) -> Result<()> {
        // Dropped from the cache first. A key cached under the old value for
        // the next few seconds is a revocation that has not happened yet,
        // and this is the one operation whose whole point is that it has.
        self.forget_token_key(collection, id);
        let fresh = self.sys.ids.new_id();
        let collection = collection.to_string();
        let id = id.to_string();
        let changed = self
            .with_conn(move |conn| {
                let coll = load_collection(conn, &collection)?;
                if !coll.carries_identity() {
                    return Err(Error::bad(format!(
                        "{collection} holds no credentials, so it issues no tokens"
                    )));
                }
                let credentials = load_collection(
                    conn,
                    coll.identity_collection().unwrap_or(coll.name.as_str()),
                )?;
                Ok(conn.execute(
                    &format!(
                        "UPDATE \"{}\" SET token_key = ?1 WHERE id = ?2",
                        credentials.table_name()
                    ),
                    rusqlite::params![fresh, id],
                )?)
            })
            .await?;
        if changed == 0 {
            return Err(Error::NotFound("record".into()));
        }
        Ok(())
    }

    async fn list_collections(&self) -> Result<Vec<Collection>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(&format!(
                "SELECT {COLLECTION_READ} FROM __collections ORDER BY name"
            ))?;
            let rows = stmt.query_map([], row_to_collection)?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
    }

    async fn may_set_field(&self, collection: &str, field: &str, auth: &Auth) -> Result<bool> {
        let collection = collection.to_string();
        let field = field.to_string();
        let auth = auth.clone();
        self.with_conn(move |conn| {
            let coll = load_collection(conn, &collection)?;
            let rules = field_writability(conn, &coll, &auth)?;
            match rules.iter().find(|(name, _)| name == &field) {
                None | Some((_, Visibility::Always)) => Ok(true),
                Some((_, Visibility::Never)) => Ok(false),
                Some((_, Visibility::PerRow(_))) => Err(Error::bad(format!(
                    "the write rule for {field:?} is about a record, and there is no                      record here to ask it of"
                ))),
            }
        })
        .await
    }

    async fn roles_in_use(&self) -> Result<Vec<(String, u32)>> {
        self.with_conn(move |conn| {
            let mut counts: std::collections::BTreeMap<String, u32> =
                std::collections::BTreeMap::new();
            let auth_collections: Vec<String> = {
                let mut stmt = conn
                    .prepare("SELECT name FROM __collections WHERE type = 'auth' ORDER BY name")?;
                let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            for name in auth_collections {
                let table = schema::table_name_for(&name);
                // `json_each` over the column rather than a scan in Rust:
                // the shape is already JSON and SQLite can take it apart.
                let mut stmt = conn.prepare(&format!(
                    "SELECT role.value, COUNT(*) FROM \"{table}\",
                            json_each(\"{table}\".\"{roles}\") AS role
                     WHERE json_valid(\"{table}\".\"{roles}\")
                     GROUP BY role.value",
                    roles = schema::ROLES,
                ))?;
                let rows = stmt.query_map([], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u32))
                })?;
                for row in rows {
                    let (role, count) = row?;
                    *counts.entry(role).or_default() += count;
                }
            }
            Ok(counts.into_iter().collect())
        })
        .await
    }

    async fn own_record(&self, collection: &str, id: &str, auth: &Auth) -> Result<Record> {
        let collection = collection.to_string();
        let id = id.to_string();
        let auth = auth.clone();
        self.with_conn(move |conn| {
            let coll = load_collection(conn, &collection)?;
            read_back(conn, &coll, &id, &auth)
                .map_err(|_| Error::NotFound(format!("record {collection}/{id}")))
        })
        .await
    }

    async fn permissions(
        &self,
        auth: &Auth,
    ) -> Result<std::collections::BTreeMap<String, std::collections::BTreeMap<String, Verdict>>>
    {
        let auth = auth.clone();
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare(&format!(
                "SELECT {COLLECTION_READ} FROM __collections ORDER BY name"
            ))?;
            let rows = stmt.query_map([], row_to_collection)?;
            let collections = rows.collect::<rusqlite::Result<Vec<_>>>()?;
            drop(stmt);

            let mut out = std::collections::BTreeMap::new();
            for coll in collections {
                let mut verdicts = std::collections::BTreeMap::new();
                for action in [
                    Action::List,
                    Action::View,
                    Action::Create,
                    Action::Update,
                    Action::Delete,
                ] {
                    let verdict = match rule_predicate(conn, &coll, action, &auth) {
                        // No predicate at all is the open case: a superuser,
                        // or a rule that is present and empty.
                        Ok(None) => Verdict::Allow,
                        // A rule that survived compilation still mentioning a
                        // column is a question about rows; one that folded to
                        // a constant was answered in full by who is asking.
                        Ok(Some(compiled)) => crate::acl::verdict_of(&compiled.sql),
                        Err(Error::Forbidden(_)) => Verdict::Deny,
                        // A rule that will not compile refuses everything,
                        // which is what it already does on the write path.
                        // Saying so here is how somebody finds out it is
                        // broken before a user does.
                        Err(_) => Verdict::Deny,
                    };
                    verdicts.insert(action.as_str().to_string(), verdict);
                }
                // A collection nothing may be done to is not the caller's
                // business at all, and listing it by name tells them what
                // exists. Deny is total, so leaving it out costs nothing.
                if verdicts.values().any(|v| v.possible()) {
                    out.insert(coll.name.clone(), verdicts);
                }
            }
            Ok(out)
        })
        .await
    }

    async fn fields_for(&self, name: &str, auth: &Auth) -> Result<Vec<serde_json::Value>> {
        let (name, auth) = (name.to_string(), auth.clone());
        self.with_conn(move |conn| {
            let coll = load_collection(conn, &name)?;
            let allowed = |action| match rule_predicate(conn, &coll, action, &auth) {
                Ok(None) => crate::acl::Verdict::Allow,
                Ok(Some(compiled)) => crate::acl::verdict_of(&compiled.sql),
                Err(_) => crate::acl::Verdict::Deny,
            };
            if !allowed(Action::List).possible() && !allowed(Action::View).possible() {
                return Err(Error::Forbidden(format!("{name}: not yours to read")));
            }
            let say = |v: Option<&Visibility>| match v {
                None | Some(Visibility::Always) => "allow",
                Some(Visibility::Never) => "deny",
                Some(Visibility::PerRow(_)) => "conditional",
            };
            let read = field_visibility(conn, &coll, &auth)?;
            let write = field_writability(conn, &coll, &auth)?;
            let may_write = allowed(Action::Create).possible() || allowed(Action::Update).possible();
            let find = |list: &Vec<(String, Visibility)>, n: &str| say(list.iter().find(|(k, _)| k == n).map(|(_, v)| v));
            let mut out = Vec::new();
            for field in coll.effective_schema() {
                let r = find(&read, &field.name);
                if r == "deny" {
                    continue;
                }
                let mut f = serde_json::to_value(&field).map_err(|e| Error::bad(e.to_string()))?;
                if let Some(o) = f.as_object_mut() {
                    // Who may see or set it is the caller's answer, not the rule's words.
                    o.remove("visible");
                    o.remove("writable");
                    o.remove("filter");
                    o.insert("read".into(), r.into());
                    o.insert("write".into(), if may_write { find(&write, &field.name) } else { "deny" }.into());
                }
                out.push(f);
            }
            Ok(out)
        })
        .await
    }

    async fn get_collection(&self, name: &str) -> Result<Collection> {
        let name = name.to_string();
        self.with_conn(move |conn| load_collection(conn, &name))
            .await
    }

    async fn create_collection(&self, new: NewCollection) -> Result<Collection> {
        schema::validate_schema(&new)?;
        self.insert_collection(new).await
    }

    async fn begin(&self) -> Result<()> {
        self.begin_here()
    }

    async fn commit(&self) -> Result<()> {
        self.finish_here(true)
    }

    async fn rollback(&self) -> Result<()> {
        self.finish_here(false)
    }

    /// Whether this thread is inside a transaction.
    fn in_transaction(&self) -> bool {
        HELD.with(|held| held.borrow().is_some())
    }

    async fn create_managed_collection(&self, new: NewCollection) -> Result<Collection> {
        schema::validate_managed_schema(&new)?;
        self.insert_collection(new).await
    }

    async fn update_collection(
        &self,
        name: &str,
        patch: schema::CollectionPatch,
    ) -> Result<Collection> {
        let name = name.to_string();
        let now = self.sys.clock.now();
        self.with_conn(move |conn| {
            let tx = write(conn)?;
            let mut collection = load_collection(&tx, &name)?;
            // A view's fields are its SELECT's columns: only its rules change here.
            if collection.is_view()
                && (patch.schema.is_some() || patch.indexes.is_some() || patch.history.is_some())
            {
                return Err(Error::bad(
                    "a view's fields are its query's: make it again to change them",
                ));
            }

            if let Some(wanted) = patch.schema {
                // The search index names columns in its triggers, and SQLite
                // will not drop a column a trigger names: it goes first, and
                // comes back below over whatever is searchable now.
                tx.execute_batch(&collection.drop_search_sql())?;
                let change = schema::diff_schema(&collection.schema, &wanted);

                // A type change would need the column rewritten and every
                // stored value reinterpreted, and there is no reading of
                // "text that is now a number" that is right for everyone.
                if !change.altered.is_empty() {
                    return Err(Error::bad(format!(
                        "the type or uniqueness of {} cannot be changed; \
                         remove the field and add it again if that is what you mean",
                        change.altered.join(", ")
                    )));
                }

                let table = schema::table_name_for(&collection.name);
                for field in &change.added {
                    schema::validate_ident("field", &field.name)?;
                    tx.execute_batch(&schema::Collection::add_column_sql(&table, field))?;
                    if field.unique {
                        tx.execute_batch(&format!(
                            "CREATE UNIQUE INDEX IF NOT EXISTS \"u_{}_{}\" ON \"{}\" (\"{}\")",
                            collection.name, field.name, table, field.name
                        ))?;
                    }
                }
                for field in &change.removed {
                    // An index over the field goes first, and is forgotten:
                    // SQLite will not drop a column an index still names.
                    for idx in collection
                        .indexes
                        .iter()
                        .filter(|i| i.fields.contains(&field.name))
                    {
                        tx.execute_batch(&format!(
                            "DROP INDEX IF EXISTS \"idx_{}_{}\"",
                            collection.name, idx.name
                        ))?;
                    }
                    collection
                        .indexes
                        .retain(|i| !i.fields.contains(&field.name));
                    // The data goes with the column. That is what removing a
                    // field means, and pretending otherwise would leave a
                    // table nobody can account for.
                    tx.execute_batch(&format!(
                        "ALTER TABLE \"{table}\" DROP COLUMN \"{}\"",
                        field.name
                    ))?;
                }
                collection.schema = wanted;
                // Rebuilt from the schema as it now is, so a field that
                // gained or lost the flag is guarded, or stops being, with
                // the same edit that said so.
                for sql in collection.write_once_sql() {
                    tx.execute_batch(&sql)?;
                }
                if let Some(sql) = collection.create_search_sql() {
                    tx.execute_batch(&sql)?;
                }
            }

            if let Some(rules) = patch.rules {
                collection.rules = rules;
            }
            if let Some(carried) = patch.carried {
                schema::validate_carried(&collection, &carried)?;
                collection.carried = carried;
            }
            if let Some(indexes) = patch.indexes {
                collection.indexes = indexes;
                for sql in collection.create_index_sql() {
                    tx.execute_batch(&sql)?;
                }
            }
            if let Some(on) = patch.history {
                set_history(&tx, &collection, on, &now)?;
                collection.history = on;
            }
            collection.updated_at = now;

            tx.execute(
                "UPDATE __collections
                    SET schema = ?2, indexes = ?3, rules = ?4, updated_at = ?5, carried = ?6
                 WHERE name = ?1",
                rusqlite::params![
                    &collection.name,
                    serde_json::to_string(&collection.schema).unwrap_or_else(|_| "[]".into()),
                    serde_json::to_string(&collection.indexes).unwrap_or_else(|_| "[]".into()),
                    serde_json::to_string(&collection.rules).unwrap_or_else(|_| "{}".into()),
                    &collection.updated_at,
                    serde_json::to_string(&collection.carried).unwrap_or_else(|_| "{}".into()),
                ],
            )?;
            tx.commit()?;
            Ok(collection)
        })
        .await
    }

    async fn delete_collection(&self, name: &str) -> Result<()> {
        let name = name.to_string();
        self.with_conn(move |conn| {
            let tx = write(conn)?;
            let collection = load_collection(&tx, &name)?;

            // Refuse while other collections still point here: silently
            // dropping their references would be worse than an error.
            let all: Vec<Collection> = {
                let mut stmt =
                    tx.prepare(&format!("SELECT {COLLECTION_READ} FROM __collections"))?;
                let rows = stmt.query_map([], row_to_collection)?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            let referrers: Vec<String> = all
                .iter()
                .filter(|c| c.name != name)
                .filter(|c| {
                    c.relations().iter().any(|(_, t)| *t == name)
                        || c.query
                            .as_deref()
                            .is_some_and(|q| query_names(q).contains(&name))
                })
                .map(|c| c.name.clone())
                .collect();
            if !referrers.is_empty() {
                return Err(Error::Conflict(format!(
                    "collection {name:?} is referenced by: {}",
                    referrers.join(", ")
                )));
            }

            tx.execute("DELETE FROM __collections WHERE name = ?1", [&name])?;
            if collection.is_view() {
                tx.execute_batch(&format!(
                    "DROP VIEW IF EXISTS \"{}\"",
                    collection.read_source()
                ))?;
                tx.commit()?;
                return Ok(());
            }
            tx.execute_batch(&collection.drop_search_sql())?;
            tx.execute_batch(&format!(
                "DROP TABLE IF EXISTS \"{}\"",
                collection.table_name()
            ))?;
            tx.commit()?;
            Ok(())
        })
        .await
    }

    async fn rename_collection(&self, from: &str, to: &str) -> Result<()> {
        let (from, to) = (from.to_string(), to.to_string());
        self.with_conn(move |conn| {
            let tx = write(conn)?;
            crate::schema::validate_ident("collection", &to)?;
            let mut collection = load_collection(&tx, &from)?;
            if load_collection(&tx, &to).is_ok() {
                return Err(Error::Conflict(format!("collection {to:?} already exists")));
            }
            if collection.is_view() {
                return Err(Error::bad(
                    "a view is renamed by making it again under the new name",
                ));
            }
            // A view joins an identity by name; a person's collection is not
            // renamed from under the people signed in to it.
            if collection.collection_type == crate::schema::CollectionType::Auth
                || collection.extends.is_some()
            {
                return Err(Error::Conflict(format!(
                    "collection {from:?} holds people and keeps its name"
                )));
            }
            let all: Vec<Collection> = {
                let mut stmt =
                    tx.prepare(&format!("SELECT {COLLECTION_READ} FROM __collections"))?;
                let rows = stmt.query_map([], row_to_collection)?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            let referrers: Vec<String> = all
                .iter()
                .filter(|c| c.relations().iter().any(|(_, t)| *t == from))
                .map(|c| c.name.clone())
                .collect();
            if !referrers.is_empty() {
                return Err(Error::Conflict(format!(
                    "collection {from:?} is referenced by: {}",
                    referrers.join(", ")
                )));
            }
            // What is named after it goes, and comes back under the new name.
            tx.execute_batch(&collection.drop_search_sql())?;
            tx.execute_batch(&format!("DROP TRIGGER IF EXISTS \"wo_{from}\""))?;
            for index in &collection.indexes {
                tx.execute_batch(&format!(
                    "DROP INDEX IF EXISTS \"idx_{from}_{}\"",
                    index.name
                ))?;
            }
            tx.execute_batch(&format!(
                "ALTER TABLE \"{}\" RENAME TO \"{}\"",
                crate::schema::table_name_for(&from),
                crate::schema::table_name_for(&to)
            ))?;
            tx.execute(
                "UPDATE __collections SET name = ?2 WHERE name = ?1",
                [&from, &to],
            )?;
            collection.name = to.clone();
            for sql in collection
                .create_index_sql()
                .into_iter()
                .chain(collection.write_once_sql())
            {
                tx.execute_batch(&sql)?;
            }
            if let Some(sql) = collection.create_search_sql() {
                tx.execute_batch(&sql)?;
            }
            tx.execute(
                "UPDATE __history SET collection = ?2 WHERE collection = ?1",
                [&from, &to],
            )?;
            tx.execute(
                "UPDATE __changes SET collection = ?2 WHERE collection = ?1",
                [&from, &to],
            )?;
            tx.commit()?;
            Ok(())
        })
        .await
    }

    async fn log_document(
        &self,
        entry: crate::storage::DocumentChange,
        keep: usize,
    ) -> Result<i64> {
        self.with_conn(move |conn| {
            let tx = write(conn)?;
            tx.execute(
                "INSERT INTO __changes (collection, record, action, at, at_ms, who, row, reason) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                rusqlite::params![
                    entry.kind,
                    entry.id,
                    entry.action,
                    entry.at,
                    millis_of(&entry.at).unwrap_or_default(),
                    entry.who,
                    entry.row.to_string(),
                    entry.reason,
                ],
            )?;
            let seq = tx.last_insert_rowid();
            tx.execute(
                "DELETE FROM __changes WHERE collection = ?1 AND record = ?2 AND seq NOT IN
                   (SELECT seq FROM __changes WHERE collection = ?1 AND record = ?2 ORDER BY seq DESC LIMIT ?3)",
                rusqlite::params![entry.kind, entry.id, keep as i64],
            )?;
            tx.commit()?;
            Ok(seq)
        })
        .await
    }

    async fn document_log(
        &self,
        kind: &str,
        id: &str,
    ) -> Result<Vec<crate::storage::DocumentChange>> {
        let (kind, id) = (kind.to_string(), id.to_string());
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT seq, action, at, who, reason, row FROM __changes WHERE collection = ?1 AND record = ?2 ORDER BY seq DESC",
            )?;
            let rows = stmt.query_map(rusqlite::params![kind, id], |r| {
                Ok(crate::storage::DocumentChange {
                    seq: r.get(0)?,
                    kind: kind.clone(),
                    id: id.clone(),
                    action: r.get(1)?,
                    at: r.get(2)?,
                    who: r.get(3)?,
                    reason: r.get(4)?,
                    row: r.get::<_, Option<String>>(5)?.and_then(|t| serde_json::from_str(&t).ok()).unwrap_or(Value::Null),
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .await
    }

    async fn clear_document_log(&self, kind: &str, id: &str) -> Result<()> {
        let (kind, id) = (kind.to_string(), id.to_string());
        self.with_conn(move |conn| {
            conn.execute(
                "DELETE FROM __changes WHERE collection = ?1 AND record = ?2",
                rusqlite::params![kind, id],
            )?;
            Ok(())
        })
        .await
    }

    async fn record_history(&self, collection: &str, id: &str, auth: &Auth) -> Result<Vec<Value>> {
        let collection = collection.to_string();
        let id = id.to_string();
        let auth = auth.clone();
        self.with_conn(move |conn| {
            let coll = load_collection(conn, &collection)?;
            if !coll.history {
                return Err(Error::bad(format!("{collection} does not keep its history")));
            }
            let entries: Vec<(i64, String, String, String, Option<String>, Option<String>)> = {
                let mut stmt = conn.prepare(
                    "SELECT seq, action, at, who, reason, row FROM __changes WHERE collection = ?1 AND record = ?2 ORDER BY seq",
                )?;
                let rows = stmt.query_map(rusqlite::params![collection, id], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?))
                })?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            // Each version as this caller may see it; one they may not see
            // is not in their history, and neither is what changed in it.
            let mut out = Vec::new();
            let mut last: Option<Record> = None;
            let mut seen_any = false;
            for (seq, action, at, who, reason, row) in entries {
                let now = match row.as_deref().and_then(|t| serde_json::from_str::<Value>(t).ok()) {
                    Some(row) => version_seen(conn, &coll, &id, &row, &auth)?,
                    None => None,
                };
                let visible = now.is_some() || (action == "delete" && last.is_some());
                if !visible {
                    last = None;
                    continue;
                }
                seen_any = true;
                out.push(serde_json::json!({
                    "seq": seq,
                    "action": action,
                    "at": at,
                    "who": who,
                    "reason": reason,
                    "record": now,
                    "changes": changed_fields(last.as_ref(), now.as_ref()),
                }));
                last = now;
            }
            if !seen_any {
                return Err(Error::NotFound(format!("record {collection}/{id}")));
            }
            out.reverse();
            Ok(out)
        })
        .await
    }

    async fn version_of(
        &self,
        collection: &str,
        id: &str,
        seq: i64,
        auth: &Auth,
    ) -> Result<Record> {
        let collection = collection.to_string();
        let id = id.to_string();
        let auth = auth.clone();
        self.with_conn(move |conn| {
            let coll = load_collection(conn, &collection)?;
            let row: Option<String> = conn
                .query_row(
                    "SELECT row FROM __changes WHERE collection = ?1 AND record = ?2 AND seq = ?3",
                    rusqlite::params![collection, id, seq],
                    |r| r.get(0),
                )
                .optional()?
                .flatten();
            let row: Value = row
                .and_then(|t| serde_json::from_str(&t).ok())
                .ok_or_else(|| Error::NotFound(format!("version {seq} of {collection}/{id}")))?;
            version_seen(conn, &coll, &id, &row, &auth)?
                .ok_or_else(|| Error::NotFound(format!("version {seq} of {collection}/{id}")))
        })
        .await
    }

    async fn changes_since(
        &self,
        collection: &str,
        since: i64,
        limit: u32,
        auth: &Auth,
    ) -> Result<Value> {
        let collection = collection.to_string();
        let auth = auth.clone();
        self.with_conn(move |conn| {
            let coll = load_collection(conn, &collection)?;
            if !coll.history {
                return Err(Error::bad(format!("{collection} does not keep its history")));
            }
            let limit = limit.clamp(1, 1000);
            let entries: Vec<(i64, String, String, String, String, Option<String>, Option<String>)> = {
                let mut stmt = conn.prepare(
                    "SELECT seq, record, action, at, who, reason, row FROM __changes
                      WHERE collection = ?1 AND seq > ?2 AND action != 'baseline' ORDER BY seq LIMIT ?3",
                )?;
                let rows = stmt.query_map(rusqlite::params![collection, since, limit], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?))
                })?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            let mut next = since;
            let mut out = Vec::new();
            for (seq, record, action, at, who, reason, row) in entries {
                next = seq;
                // What this caller may see of it: the version itself, or for
                // a delete, the version it took away.
                let shown = match row.as_deref().and_then(|t| serde_json::from_str::<Value>(t).ok()) {
                    Some(row) => version_seen(conn, &coll, &record, &row, &auth)?,
                    None => {
                        let before: Option<String> = conn
                            .query_row(
                                "SELECT row FROM __changes WHERE collection = ?1 AND record = ?2 AND seq < ?3 AND row IS NOT NULL ORDER BY seq DESC LIMIT 1",
                                rusqlite::params![collection, record, seq],
                                |r| r.get(0),
                            )
                            .optional()?;
                        match before.and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
                            Some(row) => version_seen(conn, &coll, &record, &row, &auth)?.map(|_| Record::new()),
                            None => None,
                        }
                    }
                };
                let Some(shown) = shown else { continue };
                out.push(serde_json::json!({
                    "seq": seq,
                    "id": record,
                    "action": action,
                    "at": at,
                    "who": who,
                    "reason": reason,
                    "record": if action == "delete" { Value::Null } else { serde_json::to_value(shown).unwrap_or(Value::Null) },
                }));
            }
            Ok(serde_json::json!({ "changes": out, "next": next }))
        })
        .await
    }

    async fn list_plan(&self, collection: &str, query: &ListQuery, auth: &Auth) -> Result<Vec<String>> {
        let collection = collection.to_string();
        let query = query.clone();
        let auth = auth.clone();
        self.with_conn(move |conn| plan_in(conn, &collection, &query, &auth))
            .await
    }

    async fn list_records(&self, collection: &str, query: &ListQuery, auth: &Auth) -> Result<Page> {
        let collection = collection.to_string();
        let query = query.clone();
        let auth = auth.clone();
        self.with_conn(move |conn| {
            // As the collection stood then: its rows at that moment in the
            // table's place, and the same list asked of them.
            if let Some(at) = query.as_of.clone() {
                let coll = load_collection(conn, &collection)?;
                if query
                    .search
                    .as_deref()
                    .is_some_and(|w| !w.trim().is_empty())
                {
                    return Err(Error::bad(
                        "a search cannot look into the past; filter instead",
                    ));
                }
                return with_rows_as_of(conn, &coll, &at, |c| {
                    list_in(c, &collection, &query, &auth)
                });
            }
            list_in(conn, &collection, &query, &auth)
        })
        .await
    }

    async fn aggregate_records(
        &self,
        collection: &str,
        query: &crate::storage::AggregateQuery,
        auth: &Auth,
    ) -> Result<serde_json::Value> {
        let collection = collection.to_string();
        let query = query.clone();
        let auth = auth.clone();
        self.with_conn(move |conn| {
            if let Some(at) = query.as_of.clone() {
                let coll = load_collection(conn, &collection)?;
                return with_rows_as_of(conn, &coll, &at, |c| {
                    aggregate_in(c, &collection, &query, &auth)
                });
            }
            aggregate_in(conn, &collection, &query, &auth)
        })
        .await
    }

    async fn get_record(&self, collection: &str, id: &str, auth: &Auth) -> Result<Record> {
        let collection = collection.to_string();
        let id = id.to_string();
        let auth = auth.clone();
        self.with_conn(move |conn| {
            let coll = load_collection(conn, &collection)?;
            let rule = rule_predicate(conn, &coll, Action::View, &auth)?;
            let tx = write(conn)?;
            // A record the rule hides is reported as missing rather than as
            // forbidden, so rules cannot be used to probe for existence.
            if !row_passes(&tx, &coll, &id, &rule)? {
                return Err(Error::NotFound(format!("record {collection}/{id}")));
            }
            let visibility = field_visibility(&tx, &coll, &auth)?;
            let (columns, mut params) = projection(&coll, &visibility);
            params.push(SqlValue::Text(id.clone()));
            tx.query_row(
                &format!(
                    "SELECT {columns} FROM \"{}\" WHERE id = ?{}",
                    coll.read_source(),
                    params.len()
                ),
                params_from_iter(params.iter()),
                |row| row_to_record(row, &coll),
            )
            .optional()?
            .ok_or_else(|| Error::NotFound(format!("record {collection}/{id}")))
        })
        .await
    }

    async fn create_record(&self, collection: &str, data: Record, auth: &Auth) -> Result<Record> {
        let collection = collection.to_string();
        let actor = super::actor_of(auth);
        let auth = auth.clone();
        let now = self.sys.clock.now();
        let new_id = self.sys.ids.new_id();
        let token_key = self.sys.ids.new_id();
        self.with_conn(move |conn| {
            let coll = load_collection(conn, &collection)?;
            let rule = rule_predicate(conn, &coll, Action::Create, &auth)?;
            let mut values = prepare_write(&coll, &data, false)?;
            values.extend(password_columns(&coll, &data, true, &token_key)?);

            // An explicit id is honoured so imports and seeds can be
            // idempotent; otherwise one is generated.
            let id = data
                .get("id")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string())
                .unwrap_or(new_id);

            let tx = write(conn)?;
            check_relations(&tx, &coll, &values)?;
            // The person first, because the profile's id is a foreign key to
            // them — and because an address already taken should fail before
            // anything else has been written.
            let id = place_identity(&tx, &coll, &data, &id, &now, &token_key)?;

            let mut cols = vec![
                "id".to_string(),
                "created_at".to_string(),
                "updated_at".to_string(),
            ];
            // When it was made: now, unless the system says otherwise (an import, a migration, a seed keeping its
            // dates) with a moment as Sluurp writes them.
            let made = data
                .get("created_at")
                .and_then(|v| v.as_str())
                .filter(|_| auth.superuser)
                .filter(|t| time::OffsetDateTime::parse(t, &time::format_description::well_known::Rfc3339).is_ok())
                .map(str::to_string)
                .unwrap_or_else(|| now.clone());
            let mut binds: Vec<SqlValue> = vec![
                SqlValue::Text(id.clone()),
                SqlValue::Text(made.clone()),
                SqlValue::Text(made),
            ];
            for (name, value) in &values {
                cols.push(name.clone());
                binds.push(to_sql(value));
            }
            // Who made it: filled in here, not by the caller, and after the field rules have had
            // their say about what the caller sent.
            for a in schema::AUDIT_FIELDS {
                if !cols.iter().any(|c| c == a) && coll.fills_audit(a, auth.collection.as_deref()) {
                    cols.push(a.to_string());
                    binds.push(SqlValue::Text(actor.clone()));
                }
            }
            let placeholders = (1..=cols.len())
                .map(|i| format!("?{i}"))
                .collect::<Vec<_>>();
            let quoted = cols.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>();
            tx.execute(
                &format!(
                    "INSERT INTO \"{}\" ({}) VALUES ({})",
                    coll.table_name(),
                    quoted.join(", "),
                    placeholders.join(", ")
                ),
                params_from_iter(binds.iter()),
            )
            .map_err(constraint_to_error)?;

            // The create rule is checked against the row as written, so it can
            // constrain the values the caller supplied. Returning here drops
            // the transaction, and nothing is persisted.
            if !row_passes(&tx, &coll, &id, &rule)? {
                return Err(forbidden(Action::Create, &collection));
            }
            // And the fields' own rules, against the same row for the same
            // reason: what a create may set can depend on what it set.
            hold_field_rules(&tx, &coll, &auth, &values, &id)?;
            // Including the ones that went next door, which are this
            // caller's writes too even though another table holds them.
            let carried = identity_columns(&coll, &data);
            if !carried.is_empty() {
                hold_field_rules(&tx, &coll, &auth, &carried, &id)?;
            }

            log_change(&tx, &coll, &id, "create", &auth, &now)?;
            let record = read_back(&tx, &coll, &id, &auth)?;
            tx.commit()?;
            Ok(record)
        })
        .await
    }

    async fn update_record(
        &self,
        collection: &str,
        id: &str,
        data: Record,
        auth: &Auth,
    ) -> Result<Record> {
        // Any update may have rotated this record's token_key, so drop the
        // cached copy rather than trying to detect which writes did.
        self.forget_token_key(collection, id);

        let collection = collection.to_string();
        let id = id.to_string();
        let actor = super::actor_of(auth);
        let auth = auth.clone();
        let now = self.sys.clock.now();
        let token_key = self.sys.ids.new_id();
        self.with_conn(move |conn| {
            let coll = load_collection(conn, &collection)?;
            let rule = rule_predicate(conn, &coll, Action::Update, &auth)?;
            // `likes+: 1`, `stock-: 2`: a number added to what is there, not a value put in its place.
            // Two people adding at once both count, here and on every node of a swarm.
            let (data, adds) = additions(&coll, data)?;
            let mut values = prepare_write(&coll, &data, true)?;
            values.extend(password_columns(&coll, &data, false, &token_key)?);

            let tx = write(conn)?;
            if !row_passes(&tx, &coll, &id, &rule)? {
                return Err(Error::NotFound(format!("record {collection}/{id}")));
            }
            hold_write_once(&tx, &coll, &id, &mut values)?;
            // Asked of the row as it stands: whether somebody may set this
            // field is a question about the record they are setting it on.
            hold_field_rules(&tx, &coll, &auth, &values, &id)?;
            if !adds.is_empty() {
                hold_field_rules(&tx, &coll, &auth, &adds, &id)?;
            }
            let carried = identity_columns(&coll, &data);
            if !carried.is_empty() {
                hold_field_rules(&tx, &coll, &auth, &carried, &id)?;
            }
            check_relations(&tx, &coll, &values)?;
            update_identity(&tx, &coll, &id, &data, &now, &token_key)?;

            let mut assignments = vec!["\"updated_at\" = ?1".to_string()];
            let mut binds: Vec<SqlValue> = vec![SqlValue::Text(now.clone())];
            for (name, value) in &values {
                binds.push(to_sql(value));
                assignments.push(format!("\"{name}\" = ?{}", binds.len()));
            }
            for (name, amount) in &adds {
                binds.push(to_sql(amount));
                assignments.push(format!("\"{name}\" = COALESCE(\"{name}\", 0) + ?{}", binds.len()));
            }
            // Who changed it last: as made, filled in here.
            if !values.iter().any(|(n, _)| n == "updated_by")
                && coll.fills_audit("updated_by", auth.collection.as_deref())
                && coll.read_source() == coll.table_name()
            {
                binds.push(SqlValue::Text(actor));
                assignments.push(format!("\"updated_by\" = ?{}", binds.len()));
            }
            binds.push(SqlValue::Text(id.clone()));
            // In a swarm, the additions travel as additions (see `swarm::data`), the rest as values.
            let table = coll.table_name();
            let marked = adds.iter().map(|(c, v)| (table.clone(), id.clone(), c.clone(), v.clone())).collect();
            crate::swarm::data::adding(marked, || {
                tx.execute(
                    &format!(
                        "UPDATE \"{}\" SET {} WHERE id = ?{}",
                        table,
                        assignments.join(", "),
                        binds.len()
                    ),
                    params_from_iter(binds.iter()),
                )
            })
            .map_err(constraint_to_error)?;

            // Re-checked after writing: an update may not move a row out of
            // the set the caller is allowed to touch.
            if !row_passes(&tx, &coll, &id, &rule)? {
                return Err(forbidden(Action::Update, &collection));
            }
            log_change(&tx, &coll, &id, "update", &auth, &now)?;

            let record = read_back(&tx, &coll, &id, &auth)?;
            tx.commit()?;
            Ok(record)
        })
        .await
    }

    async fn delete_record(&self, collection: &str, id: &str, auth: &Auth) -> Result<()> {
        self.delete_record_binned(collection, id, auth)
            .await
            .map(|_| ())
    }

    async fn delete_record_binned(
        &self,
        collection: &str,
        id: &str,
        auth: &Auth,
    ) -> Result<String> {
        let collection = collection.to_string();
        let id = id.to_string();
        let auth = auth.clone();
        let bin = self.sys.ids.new_id();
        let now = self.sys.clock.now();
        self.with_conn(move |conn| {
            let coll = load_collection(conn, &collection)?;
            let rule = rule_predicate(conn, &coll, Action::Delete, &auth)?;
            let tx = write(conn)?;
            if !row_passes(&tx, &coll, &id, &rule)? {
                return Err(Error::NotFound(format!("record {collection}/{id}")));
            }
            let mut journal = Journal::new();
            take_rows(&tx, &coll.table_name(), "id = ?1", &[&id], &mut journal)?;
            take_rows(&tx, "__files", "collection = ?1 AND record_id = ?2", &[&coll.name, &id], &mut journal)?;
            // Counted over the whole connection: a delete through an attached
            // table's view is its trigger's, which the statement's own count
            // does not include.
            let before = tx.total_changes();
            let affected = tx.execute(
                &format!("DELETE FROM \"{}\" WHERE id = ?1", coll.table_name()),
                [&id],
            )?;
            if affected == 0 && tx.total_changes() == before {
                return Err(Error::NotFound(format!("record {collection}/{id}")));
            }
            // The row's own files, as the cascade does for everything it
            // takes with it. In the same transaction, so a delete that rolls
            // back does not quietly refund storage nobody released.
            tx.execute(
                "DELETE FROM __files WHERE collection = ?1 AND record_id = ?2",
                rusqlite::params![&coll.name, &id],
            )?;
            cascade_delete_into(&tx, &coll.name, &id, 0, &mut journal)?;
            forget_identity_into(&tx, &coll, &id, &mut journal)?;
            let who = auth.id.clone().unwrap_or_else(|| if auth.superuser { "superuser".into() } else { String::new() });
            tx.execute(
                "INSERT INTO __bin (id, collection, record, who, at, entries) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                rusqlite::params![bin, coll.name, id, who, now, Value::Array(journal).to_string()],
            )?;
            log_change(&tx, &coll, &id, "delete", &auth, &now)?;
            // The bin keeps the last thousand deletes, not everything ever:
            // what is older than the thousandth, found on the `at` index —
            // not the whole bin set against its newest thousand each time.
            tx.execute(
                "DELETE FROM __bin WHERE at < (SELECT at FROM __bin ORDER BY at DESC LIMIT 1 OFFSET 999)",
                [],
            )?;
            tx.commit()?;
            Ok(bin)
        })
        .await
    }

    async fn bin_list(&self, collection: Option<&str>, auth: &Auth) -> Result<Vec<Value>> {
        let collection = collection.map(str::to_string);
        let auth = auth.clone();
        self.with_conn(move |conn| {
            // Only what this person deleted: a trash is one's own. In SQL, newest first, the one collection asked for.
            let who = auth.id.clone().unwrap_or_default();
            let mut stmt = conn.prepare(
                "SELECT id, collection, record, who, at, entries FROM __bin
                 WHERE (?1 IS NULL OR collection = ?1) AND (?2 OR who = ?3)
                 ORDER BY at DESC LIMIT 500",
            )?;
            let rows = stmt.query_map(rusqlite::params![collection, auth.superuser, who], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?))
            })?;
            let mut out = Vec::new();
            for row in rows {
                let (id, collection, record, who, at, entries) = row?;
                // The record as it was: the first row the delete took is its own.
                let journal: Journal = serde_json::from_str(&entries).unwrap_or_default();
                let record_row = journal.first().map(|e| e["r"].clone()).unwrap_or(Value::Null);
                out.push(serde_json::json!({ "id": id, "collection": collection, "record": record, "deletedBy": who, "deletedAt": at, "row": record_row }));
            }
            Ok(out)
        })
        .await
    }

    async fn restore_bin(&self, bin: &str, auth: &Auth) -> Result<(String, String)> {
        let bin = bin.to_string();
        let auth = auth.clone();
        let now = self.sys.clock.now();
        self.with_conn(move |conn| {
            let (collection, record, who, entries): (String, String, String, String) = conn
                .query_row("SELECT collection, record, who, entries FROM __bin WHERE id = ?1", [&bin], |r| {
                    Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
                })
                .optional()?
                .ok_or_else(|| Error::NotFound(format!("bin {bin}")))?;
            if !auth.superuser && auth.id.as_deref() != Some(who.as_str()) {
                return Err(Error::Forbidden("only whoever deleted it may put it back".into()));
            }
            let journal: Journal = serde_json::from_str(&entries).unwrap_or_default();
            let tx = write(conn)?;
            for entry in &journal {
                let table = entry["t"].as_str().unwrap_or("");
                if let Some(row) = entry["r"].as_object() {
                    let cols: Vec<&String> = row.keys().collect();
                    let sql = format!(
                        "INSERT INTO \"{table}\" ({}) VALUES ({})",
                        cols.iter().map(|c| format!("\"{c}\"")).collect::<Vec<_>>().join(", "),
                        (1..=cols.len()).map(|i| format!("?{i}")).collect::<Vec<_>>().join(", ")
                    );
                    let values: Vec<rusqlite::types::Value> = cols.iter().map(|c| json_cell(&row[c.as_str()])).collect();
                    tx.execute(&sql, params_from_iter(values.iter())).map_err(|e| match e {
                        rusqlite::Error::SqliteFailure(f, _) if f.code == rusqlite::ErrorCode::ConstraintViolation => {
                            Error::bad("something made since has taken its place; it cannot be put back")
                        }
                        e => e.into(),
                    })?;
                } else if let Some(field) = entry["f"].as_str() {
                    let value = entry["v"].as_str().unwrap_or("");
                    for id in entry["ids"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                        tx.execute(
                            &format!("UPDATE \"{table}\" SET \"{field}\" = ?1 WHERE id = ?2 AND \"{field}\" IS NULL"),
                            rusqlite::params![value, id],
                        )?;
                    }
                }
            }
            tx.execute("DELETE FROM __bin WHERE id = ?1", [&bin])?;
            if let Ok(coll) = load_collection(&tx, &collection) {
                log_change(&tx, &coll, &record, "restore", &auth, &now)?;
            }
            tx.commit()?;
            Ok((collection, record))
        })
        .await
    }

    async fn delete_where(&self, collection: &str, filter: &str, auth: &Auth) -> Result<usize> {
        let collection = collection.to_string();
        let filter = filter.to_string();
        let auth = auth.clone();
        let now = self.sys.clock.now();
        self.with_conn(move |conn| {
            // An empty filter would mean "everything", which nobody should
            // get by leaving an argument out.
            if filter.trim().is_empty() {
                return Err(Error::bad("deleteMany needs a filter"));
            }
            let coll = load_collection(conn, &collection)?;
            let rule = rule_predicate(conn, &coll, Action::Delete, &auth)?;
            let visibility = field_visibility(conn, &coll, &auth)?;
            let follow = Relations {
                conn,
                from: &coll,
                auth: &auth,
            };
            let compiled = filter::compile_following(
                &filter,
                &filterable(&coll, &visibility),
                &auth.context(),
                &follow,
            )?;
            let mut sql = format!(
                "SELECT id FROM \"{}\" WHERE ({})",
                coll.read_source(),
                compiled.sql
            );
            let mut params = compiled.params;
            if let Some(r) = &rule {
                sql.push_str(&format!(" AND ({})", r.sql));
                params.extend(r.params.iter().cloned());
            }
            let tx = write(conn)?;
            // Ids first, then each row the way delete_record takes it: its
            // files, its cascade and its identity go with it, which one
            // DELETE ... WHERE would leave behind.
            let ids: Vec<String> = {
                let mut stmt = tx.prepare(&sql)?;
                let rows = stmt.query_map(params_from_iter(params.iter()), |r| r.get(0))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            for id in &ids {
                tx.execute(
                    &format!("DELETE FROM \"{}\" WHERE id = ?1", coll.table_name()),
                    [id],
                )?;
                tx.execute(
                    "DELETE FROM __files WHERE collection = ?1 AND record_id = ?2",
                    rusqlite::params![&coll.name, id],
                )?;
                cascade_delete(&tx, &coll.name, id, 0)?;
                forget_identity_if_unused(&tx, &coll, id)?;
                log_change(&tx, &coll, id, "delete", &auth, &now)?;
            }
            tx.commit()?;
            Ok(ids.len())
        })
        .await
    }

    // ---------------------------------------------- translations

    async fn translation_rows(&self, session: Option<&str>) -> Result<Vec<TranslationRow>> {
        let session = session.unwrap_or("").to_string();
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare(&format!(
                "SELECT id, session, key, locale, COALESCE(text, ''), updated_at, COALESCE(updated_by, '')
                   FROM \"{}\" WHERE session = '' OR session = ?1
                  ORDER BY key, locale",
                schema::table_name_for(crate::i18n::TRANSLATIONS)
            ))?;
            let rows = stmt.query_map([&session], |r| {
                Ok(TranslationRow {
                    id: r.get(0)?,
                    session: r.get(1)?,
                    key: r.get(2)?,
                    locale: r.get(3)?,
                    text: r.get(4)?,
                    updated_at: r.get(5)?,
                    updated_by: r.get(6)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .await
    }

    async fn translation_put(
        &self,
        session: &str,
        entries: Vec<(String, String, Option<String>)>,
        by: &str,
    ) -> Result<Vec<(String, crate::realtime::Action)>> {
        let (session, by) = (session.to_string(), by.to_string());
        let sys = self.sys.clone();
        self.with_conn(move |conn| {
            let tx = write(conn)?;
            let outcomes = entries
                .iter()
                .map(|(key, locale, text)| put_translation(&tx, &sys, &session, key, locale, text.as_deref(), &by))
                .collect::<Result<Vec<_>>>()?;
            tx.commit()?;
            Ok(outcomes)
        })
        .await
    }

    async fn translation_apply(
        &self,
        session: &str,
        by: &str,
    ) -> Result<Vec<(String, crate::realtime::Action)>> {
        let (session, by) = (session.to_string(), by.to_string());
        let sys = self.sys.clone();
        self.with_conn(move |conn| {
            let tx = write(conn)?;
            open_session(&tx, &session)?;
            let table = schema::table_name_for(crate::i18n::TRANSLATIONS);
            let drafts: Vec<(String, String, String)> = {
                let mut stmt = tx.prepare(&format!(
                    "SELECT key, locale, COALESCE(text, '') FROM \"{table}\" WHERE session = ?1"
                ))?;
                let rows = stmt.query_map([&session], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
                rows.collect::<rusqlite::Result<_>>()?
            };
            let mut written = Vec::new();
            for (key, locale, text) in &drafts {
                // An emptied draft is a request to take the text out.
                let text = (!text.is_empty()).then_some(text.as_str());
                written.push(put_translation(&tx, &sys, "", key, locale, text, &by)?);
            }
            tx.execute(
                &format!("DELETE FROM \"{table}\" WHERE session = ?1"),
                [&session],
            )?;
            close_session(&tx, &sys, &session, "applied", &by)?;
            tx.commit()?;
            Ok(written)
        })
        .await
    }

    async fn translation_revert(
        &self,
        session: &str,
        key: &str,
        locale: &str,
    ) -> Result<Option<String>> {
        let (session, key, locale) = (session.to_string(), key.to_string(), locale.to_string());
        self.with_conn(move |conn| {
            let tx = write(conn)?;
            open_session(&tx, &session)?;
            let table = schema::table_name_for(crate::i18n::TRANSLATIONS);
            let id: Option<String> = tx
                .query_row(
                    &format!(
                        "SELECT id FROM \"{table}\" WHERE session = ?1 AND key = ?2 AND locale = ?3"
                    ),
                    rusqlite::params![session, key, locale],
                    |r| r.get(0),
                )
                .optional()?;
            if let Some(id) = &id {
                tx.execute(&format!("DELETE FROM \"{table}\" WHERE id = ?1"), [id])?;
            }
            tx.commit()?;
            Ok(id)
        })
        .await
    }

    async fn translation_discard(&self, session: &str, by: &str) -> Result<usize> {
        let (session, by) = (session.to_string(), by.to_string());
        let sys = self.sys.clone();
        self.with_conn(move |conn| {
            let tx = write(conn)?;
            open_session(&tx, &session)?;
            let gone = tx.execute(
                &format!(
                    "DELETE FROM \"{}\" WHERE session = ?1",
                    schema::table_name_for(crate::i18n::TRANSLATIONS)
                ),
                [&session],
            )?;
            close_session(&tx, &sys, &session, "discarded", &by)?;
            tx.commit()?;
            Ok(gone)
        })
        .await
    }

    // ---------------------------------------------- control plane

    async fn bundle_push(&self, manifest: Manifest, files: Vec<BundleFile>) -> Result<Manifest> {
        self.with_conn(move |conn| {
            let tx = write(conn)?;

            let existing: Option<String> = tx
                .query_row(
                    "SELECT id FROM __bundles WHERE id = ?1",
                    [&manifest.id],
                    |r| r.get(0),
                )
                .optional()?;
            if existing.is_some() {
                // The id is the content hash, so this is the same bundle. Keep
                // the original label and timestamp: a bundle is immutable.
                tx.commit()?;
                return load_manifest(conn, &manifest.id);
            }

            tx.execute(
                "INSERT INTO __bundles (id, label, created_at, files, bytes, commit_sha)
                 VALUES (?1,?2,?3,?4,?5,?6)",
                rusqlite::params![
                    manifest.id,
                    manifest.label,
                    manifest.created_at,
                    manifest.files as i64,
                    manifest.bytes as i64,
                    manifest.commit,
                ],
            )?;

            for file in &files {
                let hash = crate::bundles::blob_hash(&file.contents);
                // Blobs are shared: two versions differing in one file store
                // one copy of everything else.
                tx.execute(
                    "INSERT OR IGNORE INTO __bundle_blobs (hash, bytes) VALUES (?1, ?2)",
                    rusqlite::params![hash, file.contents],
                )?;
                tx.execute(
                    "INSERT INTO __bundle_files (bundle_id, path, hash) VALUES (?1, ?2, ?3)",
                    rusqlite::params![manifest.id, file.path, hash],
                )?;
            }

            tx.commit()?;
            Ok(manifest)
        })
        .await
    }

    async fn bundle_list(&self) -> Result<Vec<Manifest>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, label, created_at, files, bytes, commit_sha FROM __bundles ORDER BY created_at DESC",
            )?;
            let rows = stmt.query_map([], row_to_manifest)?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
    }

    async fn bundle_manifest(&self, id: &str) -> Result<Manifest> {
        let id = id.to_string();
        self.with_conn(move |conn| load_manifest(conn, &id)).await
    }

    async fn bundle_file(&self, id: &str, path: &str) -> Result<Option<Vec<u8>>> {
        let id = id.to_string();
        let path = path.to_string();
        self.with_conn(move |conn| {
            Ok(conn
                .query_row(
                    "SELECT b.bytes FROM __bundle_files f
                       JOIN __bundle_blobs b ON b.hash = f.hash
                      WHERE f.bundle_id = ?1 AND f.path = ?2",
                    rusqlite::params![id, path],
                    |r| r.get(0),
                )
                .optional()?)
        })
        .await
    }

    async fn fs_read(&self, path: &str) -> Result<Option<Vec<u8>>> {
        let path = path.to_string();
        self.with_conn(move |conn| {
            Ok(conn
                .query_row("SELECT data FROM __fs WHERE path = ?1", [&path], |r| r.get(0))
                .optional()?)
        })
        .await
    }

    async fn fs_write(&self, path: &str, data: Vec<u8>) -> Result<()> {
        let path = path.to_string();
        let now = self.sys.clock.now();
        self.with_conn(move |conn| {
            conn.execute(
                "INSERT INTO __fs (path, data, size, modified) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT(path) DO UPDATE SET data = excluded.data, size = excluded.size, modified = excluded.modified",
                rusqlite::params![path, data, data.len() as i64, now],
            )?;
            Ok(())
        })
        .await
    }

    async fn fs_list(&self, prefix: &str) -> Result<Vec<(String, i64, String)>> {
        let prefix = prefix.to_string();
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT path, size, modified FROM __fs WHERE substr(path, 1, length(?1)) = ?1 ORDER BY path",
            )?;
            let rows = stmt.query_map([&prefix], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
    }

    async fn fs_remove(&self, path: &str) -> Result<u64> {
        let path = path.to_string();
        self.with_conn(move |conn| {
            let under = format!("{path}/");
            let gone = conn.execute(
                "DELETE FROM __fs WHERE path = ?1 OR substr(path, 1, length(?2)) = ?2",
                rusqlite::params![path, under],
            )?;
            Ok(gone as u64)
        })
        .await
    }

    async fn fs_rename(&self, from: &str, to: &str) -> Result<u64> {
        let (from, to) = (from.to_string(), to.to_string());
        let now = self.sys.clock.now();
        self.with_conn(move |conn| {
            let tx = conn.unchecked_transaction()?;
            let under = format!("{from}/");
            // What is moved over is replaced, as a rename does.
            tx.execute(
                "DELETE FROM __fs WHERE path = ?1 OR substr(path, 1, length(?2)) = ?2",
                rusqlite::params![to, format!("{to}/")],
            )?;
            let moved = tx.execute(
                "UPDATE __fs SET path = ?3 || substr(path, length(?1) + 1), modified = ?4
                 WHERE path = ?1 OR substr(path, 1, length(?2)) = ?2",
                rusqlite::params![from, under, to, now],
            )?;
            tx.commit()?;
            Ok(moved as u64)
        })
        .await
    }

    async fn bundle_paths(&self, id: &str) -> Result<Vec<String>> {
        let id = id.to_string();
        self.with_conn(move |conn| {
            let mut stmt =
                conn.prepare("SELECT path FROM __bundle_files WHERE bundle_id = ?1 ORDER BY path")?;
            let rows = stmt.query_map([&id], |r| r.get::<_, String>(0))?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
    }

    async fn channels(&self) -> Result<std::collections::BTreeMap<String, String>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT name, bundle_id FROM __channels ORDER BY name")?;
            let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .await
    }

    async fn set_channel(&self, deployment: Deployment) -> Result<()> {
        self.with_conn(move |conn| {
            let tx = write(conn)?;
            // The bundle has to exist before a channel can point at it.
            load_manifest(&tx, &deployment.bundle)?;
            tx.execute(
                "INSERT INTO __channels (name, bundle_id, updated_at) VALUES (?1, ?2, ?3)
                 ON CONFLICT(name) DO UPDATE SET bundle_id = excluded.bundle_id,
                                                 updated_at = excluded.updated_at",
                rusqlite::params![deployment.channel, deployment.bundle, deployment.at],
            )?;
            tx.execute(
                "INSERT INTO __deployments (channel, bundle, previous, action, at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                rusqlite::params![
                    deployment.channel,
                    deployment.bundle,
                    deployment.previous,
                    deployment.action,
                    deployment.at,
                ],
            )?;
            tx.commit()?;
            Ok(())
        })
        .await
    }

    async fn deployments(&self, channel: Option<&str>, limit: u32) -> Result<Vec<Deployment>> {
        let channel = channel.map(|c| c.to_string());
        self.with_conn(move |conn| {
            let sql = format!(
                "SELECT channel, bundle, previous, action, at FROM __deployments {} \
                 ORDER BY seq DESC LIMIT {limit}",
                if channel.is_some() {
                    "WHERE channel = ?1"
                } else {
                    ""
                }
            );
            let mut stmt = conn.prepare(&sql)?;
            let map = |r: &rusqlite::Row| {
                Ok(Deployment {
                    channel: r.get(0)?,
                    bundle: r.get(1)?,
                    previous: r.get(2)?,
                    action: r.get(3)?,
                    at: r.get(4)?,
                })
            };
            let rows = match &channel {
                Some(c) => stmt
                    .query_map([c], map)?
                    .collect::<rusqlite::Result<Vec<_>>>()?,
                None => stmt
                    .query_map([], map)?
                    .collect::<rusqlite::Result<Vec<_>>>()?,
            };
            Ok(rows)
        })
        .await
    }

    // ------------------------------------ control plane: git-published apps

    async fn put_app_source(&self, source: AppSource) -> Result<()> {
        self.with_conn(move |conn| {
            conn.execute(
                "INSERT INTO __app_sources
                     (name, repo, branch, subdir, channel, token, webhook_secret,
                      last_commit, last_synced, created_at)
                 VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
                 ON CONFLICT(name) DO UPDATE SET
                     repo           = excluded.repo,
                     branch         = excluded.branch,
                     subdir         = excluded.subdir,
                     channel        = excluded.channel,
                     token          = excluded.token,
                     webhook_secret = excluded.webhook_secret",
                rusqlite::params![
                    source.name,
                    source.repo,
                    source.branch,
                    source.subdir,
                    source.channel,
                    source.token,
                    source.webhook_secret,
                    source.last_commit,
                    source.last_synced,
                    source.created_at,
                ],
            )?;
            Ok(())
        })
        .await
    }

    async fn app_source(&self, name: &str) -> Result<Option<AppSource>> {
        let name = name.to_string();
        self.with_conn(move |conn| {
            Ok(conn
                .query_row(
                    &format!("SELECT {APP_SOURCE_COLUMNS} FROM __app_sources WHERE name = ?1"),
                    [&name],
                    row_to_app_source,
                )
                .optional()?)
        })
        .await
    }

    async fn app_sources(&self) -> Result<Vec<AppSource>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(&format!(
                "SELECT {APP_SOURCE_COLUMNS} FROM __app_sources ORDER BY name"
            ))?;
            let rows = stmt.query_map([], row_to_app_source)?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
    }

    async fn delete_app_source(&self, name: &str) -> Result<()> {
        let name = name.to_string();
        self.with_conn(move |conn| {
            let affected = conn.execute("DELETE FROM __app_sources WHERE name = ?1", [&name])?;
            if affected == 0 {
                return Err(Error::NotFound(format!("app {name:?}")));
            }
            Ok(())
        })
        .await
    }

    async fn record_sync(&self, name: &str, commit: &str, at: &str) -> Result<()> {
        let name = name.to_string();
        let commit = commit.to_string();
        let at = at.to_string();
        self.with_conn(move |conn| {
            conn.execute(
                "UPDATE __app_sources SET last_commit = ?2, last_synced = ?3 WHERE name = ?1",
                rusqlite::params![name, commit, at],
            )?;
            Ok(())
        })
        .await
    }

    // --------------------------------------------------- control plane: apps

    fn apps_generation(&self) -> u64 {
        self.apps_generation.load(Ordering::Relaxed)
    }

    async fn put_app(&self, app: App) -> Result<()> {
        crate::apps::validate(&app)?;
        let generation = self.apps_generation.clone();
        self.with_conn(move |conn| {
            let tx = write(conn)?;

            // Update then insert, rather than an upsert on the name.
            // `ON CONFLICT(name)` only resolves a *name* collision, so
            // re-registering an app that keeps its hostname would trip the
            // host index before the name conflict was ever considered — and
            // running `app add` twice is the most ordinary thing there is.
            let updated = tx
                .execute(
                    "UPDATE __apps SET project = ?2, channel = ?3, host = ?4, signups = ?5 WHERE name = ?1",
                    rusqlite::params![
                        app.name,
                        app.project,
                        app.channel,
                        app.host,
                        app.signups.as_str()
                    ],
                )
                .map_err(|e| host_taken(&app, e))?;

            if updated == 0 {
                tx.execute(
                    "INSERT INTO __apps (name, project, channel, host, created_at, signups)
                     VALUES (?1,?2,?3,?4,?5,?6)",
                    rusqlite::params![
                        app.name,
                        app.project,
                        app.channel,
                        app.host,
                        app.created_at,
                        app.signups.as_str()
                    ],
                )
                .map_err(|e| host_taken(&app, e))?;
            }

            tx.commit()?;
            generation.fetch_add(1, Ordering::Relaxed);
            Ok(())
        })
        .await
    }

    async fn app(&self, name: &str) -> Result<Option<App>> {
        let name = name.to_string();
        self.with_conn(move |conn| {
            Ok(conn
                .query_row(
                    "SELECT name, project, channel, host, created_at, signups FROM __apps WHERE name = ?1",
                    [&name],
                    row_to_app,
                )
                .optional()?)
        })
        .await
    }

    async fn mail_settings(&self) -> Result<crate::mail::Settings> {
        self.with_conn(|conn| {
            let raw: Option<String> = conn
                .query_row(
                    "SELECT value FROM __settings WHERE key = ?1",
                    [crate::mail::SETTING],
                    |row| row.get(0),
                )
                .optional()?;
            // Settings that will not parse mean no mail rather than an
            // error: a notification is a courtesy, and a broken one must
            // not stop the message it is about from being posted.
            Ok(raw
                .and_then(|v| serde_json::from_str(&v).ok())
                .unwrap_or_default())
        })
        .await
    }

    async fn set_mail_settings(&self, settings: &crate::mail::Settings) -> Result<()> {
        let json = serde_json::to_string(settings)
            .map_err(|e| Error::bad(format!("mail settings: {e}")))?;
        self.with_conn(move |conn| {
            conn.execute(
                "INSERT INTO __settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = ?2",
                rusqlite::params![crate::mail::SETTING, json],
            )?;
            Ok(())
        })
        .await
    }

    async fn put_file(&self, file: &crate::quota::StoredFile) -> Result<()> {
        let file = file.clone();
        self.with_conn(move |conn| {
            // Keyed on the place rather than on the id: one field of one
            // record holds one file, and replacing it should replace the row
            // rather than leave the old size counted twice.
            conn.execute(
                "INSERT INTO __files
                     (id, collection, record_id, field, name, bytes, content_type, created_at, owner, sha256)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(collection, record_id, field) DO UPDATE SET
                     id = ?1, name = ?5, bytes = ?6, content_type = ?7, created_at = ?8, owner = ?9, sha256 = ?10",
                rusqlite::params![
                    &file.id,
                    &file.collection,
                    &file.record,
                    &file.field,
                    &file.name,
                    &(file.bytes as i64),
                    &file.content_type,
                    &file.created_at,
                    &file.owner,
                    &file.sha256,
                ],
            )?;
            Ok(())
        })
        .await
    }

    async fn file_at(
        &self,
        collection: &str,
        record: &str,
        field: &str,
    ) -> Result<Option<crate::quota::StoredFile>> {
        let (collection, record, field) = (
            collection.to_string(),
            record.to_string(),
            field.to_string(),
        );
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT id, collection, record_id, field, name, bytes, content_type, created_at, owner, sha256
                 FROM __files WHERE collection = ?1 AND record_id = ?2 AND field = ?3",
            )?;
            let mut rows = stmt.query(rusqlite::params![&collection, &record, &field])?;
            match rows.next()? {
                Some(row) => Ok(Some(stored_file(row)?)),
                None => Ok(None),
            }
        })
        .await
    }

    async fn file_like(&self, sha256: &str, content_type: Option<&str>) -> Result<Option<crate::quota::StoredFile>> {
        let (sha256, content_type) = (sha256.to_string(), content_type.map(str::to_string));
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT id, collection, record_id, field, name, bytes, content_type, created_at, owner, sha256
                 FROM __files WHERE sha256 = ?1 AND content_type IS ?2 LIMIT 1",
            )?;
            Ok(stmt.query_row(rusqlite::params![&sha256, &content_type], stored_file).optional()?)
        })
        .await
    }

    async fn forget_file(&self, collection: &str, record: &str, field: &str) -> Result<u64> {
        let (collection, record, field) = (
            collection.to_string(),
            record.to_string(),
            field.to_string(),
        );
        self.with_conn(move |conn| {
            let freed: i64 = conn
                .query_row(
                    "SELECT COALESCE(SUM(bytes), 0) FROM __files
                     WHERE collection = ?1 AND record_id = ?2 AND field = ?3",
                    rusqlite::params![&collection, &record, &field],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            conn.execute(
                "DELETE FROM __files WHERE collection = ?1 AND record_id = ?2 AND field = ?3",
                rusqlite::params![&collection, &record, &field],
            )?;
            Ok(freed.max(0) as u64)
        })
        .await
    }

    async fn forget_record_files(&self, collection: &str, record: &str) -> Result<u64> {
        let (collection, record) = (collection.to_string(), record.to_string());
        self.with_conn(move |conn| {
            let freed: i64 = conn
                .query_row(
                    "SELECT COALESCE(SUM(bytes), 0) FROM __files
                     WHERE collection = ?1 AND record_id = ?2",
                    rusqlite::params![&collection, &record],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            conn.execute(
                "DELETE FROM __files WHERE collection = ?1 AND record_id = ?2",
                rusqlite::params![&collection, &record],
            )?;
            Ok(freed.max(0) as u64)
        })
        .await
    }

    async fn files_total(&self) -> Result<u64> {
        self.with_conn(|conn| {
            let total: i64 = conn
                .query_row(
                    "SELECT (SELECT COALESCE(SUM(bytes), 0) FROM __files)
                          + (SELECT COALESCE(SUM(size), 0) FROM __blobs)",
                    [],
                    |row| row.get(0),
                )
                .unwrap_or(0);
            Ok(total.max(0) as u64)
        })
        .await
    }

    async fn files(&self) -> Result<Vec<crate::quota::StoredFile>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, collection, record_id, field, name, bytes, content_type, created_at, owner, sha256
                 FROM __files ORDER BY created_at DESC",
            )?;
            let rows = stmt.query_map([], stored_file)?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
    }

    async fn bytes_of(&self, person: &str) -> Result<u64> {
        let person = person.to_string();
        self.with_conn(move |conn| {
            let total: i64 = conn.query_row(
                "SELECT (SELECT COALESCE(SUM(bytes), 0) FROM __files WHERE owner = ?1)
                      + (SELECT COALESCE(SUM(size), 0) FROM __blobs WHERE owner = ?1)",
                [&person],
                |row| row.get(0),
            )?;
            Ok(total.max(0) as u64)
        })
        .await
    }

    async fn bytes_by_person(&self) -> Result<Vec<(String, u64)>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT owner, SUM(n) FROM (
                     SELECT owner, bytes AS n FROM __files
                     UNION ALL SELECT owner, size FROM __blobs
                 ) WHERE owner <> '' GROUP BY owner ORDER BY SUM(n) DESC",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?.max(0) as u64))
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .await
    }

    async fn person_quotas(&self) -> Result<Vec<(String, u64)>> {
        self.with_conn(|conn| {
            let mut stmt =
                conn.prepare("SELECT person, bytes FROM __person_quotas ORDER BY person")?;
            let rows = stmt.query_map([], |r| {
                Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?.max(0) as u64))
            })?;
            Ok(rows.collect::<rusqlite::Result<_>>()?)
        })
        .await
    }

    async fn set_person_quota(&self, person: &str, bytes: Option<u64>) -> Result<()> {
        let person = person.to_string();
        self.with_conn(move |conn| {
            match bytes {
                Some(b) => conn.execute(
                    "INSERT INTO __person_quotas (person, bytes) VALUES (?1, ?2)
                     ON CONFLICT(person) DO UPDATE SET bytes = ?2",
                    rusqlite::params![person, b as i64],
                )?,
                None => conn.execute("DELETE FROM __person_quotas WHERE person = ?1", [&person])?,
            };
            Ok(())
        })
        .await
    }

    async fn blob_put(&self, plugin: &str, key: &str, owner: &str, content_type: &str, bytes: Vec<u8>, now: &str) -> Result<()> {
        let (plugin, key, owner, content_type, now) = (plugin.to_string(), key.to_string(), owner.to_string(), content_type.to_string(), now.to_string());
        let sha = crate::storage::migrations::sha256_hex(&bytes);
        self.with_conn(move |conn| {
            // The same bytes already kept are shared, not stored again.
            conn.execute("INSERT OR IGNORE INTO __blob_bytes (sha256, bytes) VALUES (?1, ?2)", rusqlite::params![sha, bytes])?;
            conn.execute(
                "INSERT INTO __blobs (plugin, key, owner, type, size, sha256, created_at) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(plugin, key) DO UPDATE SET owner = ?3, type = ?4, size = ?5, sha256 = ?6, created_at = ?7",
                rusqlite::params![plugin, key, owner, content_type, bytes.len() as i64, sha, now],
            )?;
            conn.execute(UNUSED_BYTES, [])?;
            Ok(())
        })
        .await
    }

    async fn blob(&self, plugin: &str, key: &str) -> Result<Option<(String, Vec<u8>)>> {
        let (plugin, key) = (plugin.to_string(), key.to_string());
        self.with_conn(move |conn| {
            Ok(conn
                .query_row(
                    "SELECT b.type, s.bytes FROM __blobs b JOIN __blob_bytes s ON s.sha256 = b.sha256 WHERE b.plugin = ?1 AND b.key = ?2",
                    [&plugin, &key],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?)
        })
        .await
    }

    async fn blob_size(&self, plugin: &str, key: &str) -> Result<u64> {
        let (plugin, key) = (plugin.to_string(), key.to_string());
        self.with_conn(move |conn| {
            let n: Option<i64> = conn
                .query_row("SELECT size FROM __blobs WHERE plugin = ?1 AND key = ?2", [&plugin, &key], |r| r.get(0))
                .optional()?;
            Ok(n.unwrap_or(0).max(0) as u64)
        })
        .await
    }

    async fn blob_delete(&self, plugin: &str, key: &str) -> Result<()> {
        let (plugin, key) = (plugin.to_string(), key.to_string());
        self.with_conn(move |conn| {
            if key.ends_with('/') {
                conn.execute("DELETE FROM __blobs WHERE plugin = ?1 AND substr(key, 1, length(?2)) = ?2", [&plugin, &key])?;
            } else {
                conn.execute("DELETE FROM __blobs WHERE plugin = ?1 AND key = ?2", [&plugin, &key])?;
            }
            conn.execute(UNUSED_BYTES, [])?;
            Ok(())
        })
        .await
    }

    async fn storage_quota(&self) -> Result<Option<u64>> {
        self.with_conn(|conn| {
            let raw: Option<String> = conn
                .query_row(
                    "SELECT value FROM __settings WHERE key = ?1",
                    [crate::quota::SETTING],
                    |row| row.get(0),
                )
                .optional()?;
            // A stored value that will not parse is treated as no limit
            // rather than as a limit of zero, which would lock the project
            // out of its own storage over a typo.
            Ok(raw.and_then(|v| v.parse::<u64>().ok()))
        })
        .await
    }

    async fn set_storage_quota(&self, bytes: Option<u64>) -> Result<()> {
        self.with_conn(move |conn| {
            match bytes {
                Some(limit) => conn.execute(
                    "INSERT INTO __settings (key, value) VALUES (?1, ?2)
                     ON CONFLICT(key) DO UPDATE SET value = ?2",
                    rusqlite::params![crate::quota::SETTING, limit.to_string()],
                )?,
                // Removed rather than set to a sentinel: absent already means
                // no limit everywhere else that reads it.
                None => conn.execute(
                    "DELETE FROM __settings WHERE key = ?1",
                    [crate::quota::SETTING],
                )?,
            };
            Ok(())
        })
        .await
    }

    async fn put_invite(&self, invite: &crate::invites::Invite) -> Result<()> {
        let invite = invite.clone();
        self.with_conn(move |conn| {
            let fields = serde_json::to_string(&Carried::Full {
                fields: invite.fields.clone(),
                collect: invite.collect.clone(),
                links: invite.links.clone(),
            })
            .map_err(|e| Error::bad(format!("invitation fields: {e}")))?;
            conn.execute(
                "INSERT INTO __invites
                     (id, collection, email, fields, invited_by, expires, accepted, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(id) DO UPDATE SET
                     email = ?3, fields = ?4, expires = ?6, accepted = ?7",
                rusqlite::params![
                    &invite.id,
                    &invite.collection,
                    &invite.email,
                    &fields,
                    &invite.invited_by,
                    &invite.expires,
                    &invite.accepted,
                    &invite.created_at,
                ],
            )
            .map_err(already_invited)?;
            Ok(())
        })
        .await
    }

    async fn invite(&self, id: &str) -> Result<Option<crate::invites::Invite>> {
        let id = id.to_string();
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT id, collection, email, fields, invited_by, expires, accepted, created_at
                 FROM __invites WHERE id = ?1",
            )?;
            let mut rows = stmt.query([&id])?;
            match rows.next()? {
                Some(row) => Ok(Some(read_invite(row)?)),
                None => Ok(None),
            }
        })
        .await
    }

    async fn invites(&self, collection: &str) -> Result<Vec<crate::invites::Invite>> {
        let collection = collection.to_string();
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT id, collection, email, fields, invited_by, expires, accepted, created_at
                 FROM __invites WHERE collection = ?1 ORDER BY created_at DESC",
            )?;
            let rows = stmt.query_map([&collection], read_invite)?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
    }

    async fn delete_invite(&self, id: &str) -> Result<()> {
        let id = id.to_string();
        self.with_conn(move |conn| {
            let affected = conn.execute("DELETE FROM __invites WHERE id = ?1", [&id])?;
            if affected == 0 {
                return Err(Error::NotFound(format!("invitation {id:?}")));
            }
            Ok(())
        })
        .await
    }

    async fn accept_invite(&self, id: &str, now: &str) -> Result<bool> {
        let (id, now) = (id.to_string(), now.to_string());
        self.with_conn(move |conn| {
            // `accepted IS NULL` in the statement rather than in a read before
            // it: whichever of two simultaneous sign-ups reaches here first
            // updates a row, and the other updates none.
            let affected = conn.execute(
                "UPDATE __invites SET accepted = ?2 WHERE id = ?1 AND accepted IS NULL",
                rusqlite::params![&id, &now],
            )?;
            Ok(affected == 1)
        })
        .await
    }





    async fn put_oauth_provider(&self, name: &str, settings: &str, now: &str) -> Result<()> {
        let (name, settings, now) = (name.to_string(), settings.to_string(), now.to_string());
        self.with_conn(move |conn| {
            conn.execute(
                "INSERT INTO __oauth_providers (name, settings, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?3)
                 ON CONFLICT(name) DO UPDATE SET settings = ?2, updated_at = ?3",
                rusqlite::params![&name, &settings, &now],
            )?;
            Ok(())
        })
        .await
    }

    async fn oauth_provider(&self, name: &str) -> Result<Option<String>> {
        let name = name.to_string();
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare("SELECT settings FROM __oauth_providers WHERE name = ?1")?;
            let mut rows = stmt.query([&name])?;
            match rows.next()? {
                Some(row) => Ok(Some(row.get::<_, String>(0)?)),
                None => Ok(None),
            }
        })
        .await
    }

    async fn oauth_providers(&self) -> Result<Vec<String>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT settings FROM __oauth_providers ORDER BY name")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
    }

    async fn delete_oauth_provider(&self, name: &str) -> Result<()> {
        let name = name.to_string();
        self.with_conn(move |conn| {
            let affected = conn.execute("DELETE FROM __oauth_providers WHERE name = ?1", [&name])?;
            if affected == 0 {
                return Err(Error::NotFound(format!("provider {name:?}")));
            }
            Ok(())
        })
        .await
    }

    async fn put_oauth_state(
        &self,
        state: &str,
        provider: &str,
        collection: &str,
        verifier: &str,
        redirect: &str,
        now: &str,
        expires: &str,
    ) -> Result<()> {
        let (state, provider, collection) = (
            state.to_string(),
            provider.to_string(),
            collection.to_string(),
        );
        let (verifier, redirect, now, expires) = (
            verifier.to_string(),
            redirect.to_string(),
            now.to_string(),
            expires.to_string(),
        );
        self.with_conn(move |conn| {
            // Abandoned attempts are swept here rather than on a timer: the
            // only moment one matters is when another begins.
            conn.execute("DELETE FROM __oauth_states WHERE expires < ?1", [&now])?;
            conn.execute(
                "INSERT INTO __oauth_states
                     (state, provider, collection, verifier, redirect, created_at, expires)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                rusqlite::params![
                    &state,
                    &provider,
                    &collection,
                    &verifier,
                    &redirect,
                    &now,
                    &expires
                ],
            )?;
            Ok(())
        })
        .await
    }

    async fn take_oauth_state(&self, state: &str, now: &str) -> Result<Option<PendingSignIn>> {
        let (state, now) = (state.to_string(), now.to_string());
        self.with_conn(move |conn| {
            // Deleting and returning in one statement, so two callbacks racing
            // on the same state cannot both succeed.
            let mut stmt = conn.prepare(
                "DELETE FROM __oauth_states WHERE state = ?1 AND expires >= ?2
                 RETURNING provider, collection, verifier, redirect",
            )?;
            let mut rows = stmt.query(rusqlite::params![&state, &now])?;
            match rows.next()? {
                Some(row) => Ok(Some(PendingSignIn {
                    provider: row.get::<_, String>(0)?,
                    collection: row.get::<_, String>(1)?,
                    verifier: row.get::<_, String>(2)?,
                    redirect: row.get::<_, String>(3)?,
                })),
                None => Ok(None),
            }
        })
        .await
    }

    async fn oauth_identity(
        &self,
        provider: &str,
        external_id: &str,
    ) -> Result<Option<(String, String)>> {
        let (provider, external_id) = (provider.to_string(), external_id.to_string());
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT collection, record_id FROM __oauth_identities
                 WHERE provider = ?1 AND external_id = ?2",
            )?;
            let mut rows = stmt.query(rusqlite::params![&provider, &external_id])?;
            match rows.next()? {
                Some(row) => Ok(Some((row.get::<_, String>(0)?, row.get::<_, String>(1)?))),
                None => Ok(None),
            }
        })
        .await
    }

    async fn link_oauth_identity(
        &self,
        provider: &str,
        external_id: &str,
        collection: &str,
        record_id: &str,
        email: Option<&str>,
        now: &str,
    ) -> Result<()> {
        let (provider, external_id) = (provider.to_string(), external_id.to_string());
        let (collection, record_id) = (collection.to_string(), record_id.to_string());
        let (email, now) = (email.map(String::from), now.to_string());
        self.with_conn(move |conn| {
            conn.execute(
                "INSERT INTO __oauth_identities
                     (provider, external_id, collection, record_id, email, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT(provider, external_id) DO UPDATE
                     SET collection = ?3, record_id = ?4, email = ?5",
                rusqlite::params![
                    &provider,
                    &external_id,
                    &collection,
                    &record_id,
                    &email,
                    &now
                ],
            )?;
            Ok(())
        })
        .await
    }

    async fn put_directory(&self, name: &str, settings: &str, now: &str) -> Result<()> {
        let (name, settings, now) = (name.to_string(), settings.to_string(), now.to_string());
        self.with_conn(move |conn| {
            conn.execute(
                "INSERT INTO __directories (name, settings, created_at, updated_at)
                 VALUES (?1, ?2, ?3, ?3)
                 ON CONFLICT(name) DO UPDATE SET settings = ?2, updated_at = ?3",
                rusqlite::params![&name, &settings, &now],
            )?;
            Ok(())
        })
        .await
    }

    async fn directory(&self, name: &str) -> Result<Option<String>> {
        let name = name.to_string();
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare("SELECT settings FROM __directories WHERE name = ?1")?;
            let mut rows = stmt.query([&name])?;
            match rows.next()? {
                Some(row) => Ok(Some(row.get::<_, String>(0)?)),
                None => Ok(None),
            }
        })
        .await
    }

    async fn directories(&self) -> Result<Vec<String>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT settings FROM __directories ORDER BY name")?;
            let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
    }

    async fn delete_directory(&self, name: &str) -> Result<()> {
        let name = name.to_string();
        self.with_conn(move |conn| {
            let affected = conn.execute("DELETE FROM __directories WHERE name = ?1", [&name])?;
            if affected == 0 {
                return Err(Error::NotFound(format!("directory {name:?}")));
            }
            Ok(())
        })
        .await
    }

    async fn put_node(&self, id: &str, address: &str, now: &str) -> Result<()> {
        let (id, address, now) = (id.to_string(), address.to_string(), now.to_string());
        self.with_conn(move |conn| {
            conn.execute(
                "INSERT INTO __nodes (id, address, seen) VALUES (?1, ?2, ?3)
                 ON CONFLICT(id) DO UPDATE SET address = ?2, seen = ?3",
                rusqlite::params![&id, &address, &now],
            )?;
            Ok(())
        })
        .await
    }

    async fn node(&self, id: &str) -> Result<Option<crate::cluster::Node>> {
        let id = id.to_string();
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare("SELECT id, address, seen FROM __nodes WHERE id = ?1")?;
            let mut rows = stmt.query([&id])?;
            match rows.next()? {
                Some(row) => Ok(Some(crate::cluster::Node {
                    id: row.get(0)?,
                    address: row.get(1)?,
                    seen: row.get(2)?,
                })),
                None => Ok(None),
            }
        })
        .await
    }

    async fn nodes(&self) -> Result<Vec<crate::cluster::Node>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT id, address, seen FROM __nodes ORDER BY id")?;
            let rows = stmt.query_map([], |row| {
                Ok(crate::cluster::Node {
                    id: row.get(0)?,
                    address: row.get(1)?,
                    seen: row.get(2)?,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
    }

    async fn apps(&self) -> Result<Vec<App>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT name, project, channel, host, created_at, signups
                     FROM __apps ORDER BY name",
            )?;
            let rows = stmt.query_map([], row_to_app)?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
    }

    async fn delete_app(&self, name: &str) -> Result<()> {
        let name = name.to_string();
        let generation = self.apps_generation.clone();
        self.with_conn(move |conn| {
            let affected = conn.execute("DELETE FROM __apps WHERE name = ?1", [&name])?;
            if affected == 0 {
                return Err(Error::NotFound(format!("app {name:?}")));
            }
            generation.fetch_add(1, Ordering::Relaxed);
            Ok(())
        })
        .await
    }

    // ------------------------------------------------ control plane: metrics

    async fn query_readonly(&self, sql: &str, limit: usize) -> Result<serde_json::Value> {
        let sql = sql.trim().trim_end_matches(';').trim().to_string();
        if sql.is_empty() {
            return Err(Error::bad("nothing to run"));
        }
        self.with_conn(move |conn| {
            // The engine refuses writes while this is on, whatever the
            // statement says, so "read-only" is SQLite's promise rather than
            // a guess about the text. It is put back however the query ends:
            // this connection goes back to a pool that writes.
            conn.pragma_update(None, "query_only", true)?;
            let outcome = run_readonly(conn, &sql, limit);
            let reset = conn.pragma_update(None, "query_only", false);
            let value = outcome?;
            reset?;
            Ok(value)
        })
        .await
    }

    async fn sql_rows(
        &self,
        sql: &str,
        params: Vec<Value>,
    ) -> Result<Vec<serde_json::Map<String, Value>>> {
        let sql = sql.to_string();
        self.with_conn(move |conn| rows_of(conn, &sql, &params))
            .await
    }

    async fn vector_steps(
        &self,
        steps: Vec<(String, Vec<Value>)>,
    ) -> Result<Vec<serde_json::Map<String, Value>>> {
        self.with_conn(move |conn| {
            crate::semantic::set_up(conn)?;
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let mut last = vec![];
            for (sql, params) in &steps {
                last = rows_of(&tx, sql, params)?;
            }
            tx.commit()?;
            Ok(last)
        })
        .await
    }

    async fn sql_script(&self, sql: &str) -> Result<()> {
        let sql = sql.to_string();
        self.with_conn(move |conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            tx.execute_batch(&sql)?;
            tx.commit()?;
            Ok(())
        })
        .await
    }

    async fn sql_batch(&self, statements: Vec<(String, Vec<Value>)>) -> Result<Vec<usize>> {
        self.with_conn(move |conn| {
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let mut changed = Vec::new();
            for (sql, params) in &statements {
                let bound: Vec<rusqlite::types::Value> = params.iter().map(to_sql).collect();
                changed.push(tx.execute(sql, rusqlite::params_from_iter(bound.iter()))?);
            }
            tx.commit()?;
            Ok(changed)
        })
        .await
    }

    async fn setting(&self, key: &str) -> Result<Option<String>> {
        let key = key.to_string();
        self.with_conn(move |conn| {
            Ok(conn
                .query_row(
                    "SELECT value FROM __settings WHERE key = ?1",
                    [&key],
                    |row| row.get(0),
                )
                .optional()?)
        })
        .await
    }

    async fn put_setting(&self, key: &str, value: &str) -> Result<()> {
        let (key, value) = (key.to_string(), value.to_string());
        self.with_conn(move |conn| {
            conn.execute(
                "INSERT INTO __settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [&key, &value],
            )?;
            Ok(())
        })
        .await
    }

    async fn put_logs(&self, entries: Vec<crate::metrics::LogEntry>) -> Result<()> {
        self.with_conn(move |conn| {
            let tx = write(conn)?;
            {
                let mut insert = tx.prepare(
                    "INSERT INTO __logs (time, method, path, status, ms, ip, who)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                )?;
                for e in &entries {
                    insert.execute(rusqlite::params![
                        e.time,
                        e.method,
                        e.path,
                        e.status,
                        e.ms as i64,
                        e.ip,
                        e.who
                    ])?;
                }
            }
            tx.commit()?;
            Ok(())
        })
        .await
    }

    async fn take_logs(&self, before: &str) -> Result<Vec<crate::metrics::LogEntry>> {
        let before = before.to_string();
        self.with_conn(move |conn| {
            let tx = write(conn)?;
            let taken = {
                let mut stmt = tx.prepare("SELECT id, time, method, path, status, ms, ip, who FROM __logs WHERE time < ?1 ORDER BY id")?;
                let rows = stmt.query_map([&before], log_row)?;
                rows.collect::<rusqlite::Result<Vec<_>>>()?
            };
            tx.execute("DELETE FROM __logs WHERE time < ?1", [&before])?;
            tx.commit()?;
            Ok(taken)
        })
        .await
    }

    async fn logs(
        &self,
        query: &crate::metrics::LogQuery,
    ) -> Result<Vec<crate::metrics::LogEntry>> {
        let query = query.clone();
        self.with_conn(move |conn| read_logs(conn, &query)).await
    }

    async fn put_metrics(&self, buckets: Vec<Bucket>) -> Result<()> {
        if buckets.is_empty() {
            return Ok(());
        }
        self.with_conn(move |conn| {
            let tx = write(conn)?;
            for bucket in &buckets {
                // Replacing rather than adding: a flush may re-offer a minute
                // it already wrote, and the in-memory bucket is authoritative.
                tx.execute(
                    "INSERT INTO __metrics
                         (minute, requests, errors, latency_ms_total, latency_ms_max)
                     VALUES (?1,?2,?3,?4,?5)
                     ON CONFLICT(minute) DO UPDATE SET
                         requests         = excluded.requests,
                         errors           = excluded.errors,
                         latency_ms_total = excluded.latency_ms_total,
                         latency_ms_max   = excluded.latency_ms_max",
                    rusqlite::params![
                        bucket.minute,
                        bucket.requests as i64,
                        bucket.errors as i64,
                        bucket.latency_ms_total as i64,
                        bucket.latency_ms_max as i64,
                    ],
                )?;
            }
            tx.commit()?;
            Ok(())
        })
        .await
    }

    async fn metrics_since(&self, since: i64) -> Result<Vec<Bucket>> {
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT minute, requests, errors, latency_ms_total, latency_ms_max
                   FROM __metrics WHERE minute >= ?1 ORDER BY minute",
            )?;
            let rows = stmt.query_map([since], |r| {
                Ok(Bucket {
                    minute: r.get(0)?,
                    requests: r.get::<_, i64>(1)? as u64,
                    errors: r.get::<_, i64>(2)? as u64,
                    latency_ms_total: r.get::<_, i64>(3)? as u64,
                    latency_ms_max: r.get::<_, i64>(4)? as u64,
                })
            })?;
            Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
    }

    async fn prune_metrics(&self, before: i64) -> Result<()> {
        self.with_conn(move |conn| {
            conn.execute("DELETE FROM __metrics WHERE minute < ?1", [before])?;
            Ok(())
        })
        .await
    }

    async fn check_rule(&self, rule: String, auth: Auth) -> Result<bool> {
        if rule.trim().is_empty() {
            return Ok(true);
        }
        self.with_conn(move |conn| {
            // No columns are in scope, so a rule mentioning one is rejected by
            // the compiler rather than quietly evaluating to nothing. The
            // caller's own fields are: `@request.auth.staff`,
            // `@request.auth.birthday` are read from their record, as a
            // collection's rules read them — without this, every rule asking
            // about more than the id and the address saw nothing and said no.
            let context = rule_context(conn, &rule, &auth)?;
            let compiled = filter::compile_with(&rule, &[], &context)?;
            let allowed: i64 = conn.query_row(
                &format!("SELECT ({})", compiled.sql),
                params_from_iter(compiled.params.iter()),
                |r| r.get(0),
            )?;
            Ok(allowed != 0)
        })
        .await
    }

    async fn project_stats(&self) -> Result<ProjectStats> {
        self.with_conn(|conn| {
            let collections: Vec<String> = {
                let mut stmt = conn.prepare("SELECT name FROM __collections")?;
                let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
                rows.collect::<rusqlite::Result<_>>()?
            };

            let mut records = 0u64;
            for name in &collections {
                let table = schema::table_name_for(name);
                // A dropped table would otherwise fail the whole snapshot, so
                // a collection whose table is missing simply counts zero.
                let count: i64 = conn
                    .query_row(&format!("SELECT COUNT(*) FROM \"{table}\""), [], |r| {
                        r.get(0)
                    })
                    .unwrap_or(0);
                records += count as u64;
            }

            // SQLite's own view of its size, which needs no filesystem access
            // and so works the same for a file and for memory.
            let pages: i64 = conn.query_row("PRAGMA page_count", [], |r| r.get(0))?;
            let page_size: i64 = conn.query_row("PRAGMA page_size", [], |r| r.get(0))?;

            Ok(ProjectStats {
                collections: collections.len() as u32,
                records,
                database_bytes: (pages * page_size) as u64,
            })
        })
        .await
    }
}

const APP_SOURCE_COLUMNS: &str =
    "name, repo, branch, subdir, channel, token, webhook_secret, last_commit, last_synced, created_at";

/// Turn a hostname collision into something an operator can act on.
fn host_taken(app: &App, e: rusqlite::Error) -> Error {
    let collided = matches!(
        &e,
        rusqlite::Error::SqliteFailure(f, Some(msg))
            if f.code == rusqlite::ErrorCode::ConstraintViolation
                && (msg.contains("_apps.host") || msg.contains("_apps_host"))
    );
    if collided {
        Error::Conflict(format!(
            "another app already answers on {:?}",
            app.host.clone().unwrap_or_default()
        ))
    } else {
        Error::Sqlite(e)
    }
}

fn row_to_app(row: &rusqlite::Row) -> rusqlite::Result<App> {
    Ok(App {
        name: row.get(0)?,
        project: row.get(1)?,
        channel: row.get(2)?,
        host: row.get(3)?,
        created_at: row.get(4)?,
        signups: crate::invites::Signups::parse(&row.get::<_, String>(5)?),
    })
}

fn row_to_app_source(row: &rusqlite::Row) -> rusqlite::Result<AppSource> {
    Ok(AppSource {
        name: row.get(0)?,
        repo: row.get(1)?,
        branch: row.get(2)?,
        subdir: row.get(3)?,
        channel: row.get(4)?,
        token: row.get(5)?,
        webhook_secret: row.get(6)?,
        last_commit: row.get(7)?,
        last_synced: row.get(8)?,
        created_at: row.get(9)?,
    })
}

fn row_to_manifest(row: &rusqlite::Row) -> rusqlite::Result<Manifest> {
    Ok(Manifest {
        id: row.get(0)?,
        label: row.get(1)?,
        created_at: row.get(2)?,
        files: row.get::<_, i64>(3)? as usize,
        bytes: row.get::<_, i64>(4)? as u64,
        commit: row.get(5)?,
    })
}

fn load_manifest(conn: &Connection, id: &str) -> Result<Manifest> {
    conn.query_row(
        "SELECT id, label, created_at, files, bytes, commit_sha FROM __bundles WHERE id = ?1",
        [id],
        row_to_manifest,
    )
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("bundle {id}")))
}

/// Turn SQLite's constraint failures into something a client can act on.
/// Put every profile collection's view back the way its schema says.
fn rebuild_identity_views(conn: &Connection) -> Result<()> {
    for name in collection_names(conn)? {
        let collection = load_collection(conn, &name)?;
        for sql in collection.identity_view_sql() {
            conn.execute_batch(&sql)?;
        }
    }
    Ok(())
}

fn collection_names(conn: &Connection) -> Result<Vec<String>> {
    let mut stmt = conn.prepare("SELECT name FROM __collections")?;
    let rows = stmt.query_map([], |row| row.get::<_, String>(0))?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Put every collection's write-once trigger back the way its schema says.
fn rebuild_write_once(conn: &Connection) -> Result<()> {
    for name in collection_names(conn)? {
        let collection = load_collection(conn, &name)?;
        for sql in collection.write_once_sql() {
            conn.execute_batch(&sql)?;
        }
    }
    Ok(())
}

/// Each collection's full-text index made to match the fields its schema
/// says are searchable: built where missing (a collection from before
/// searching was automatic), rebuilt where the fields differ, dropped where
/// none are left. An index already right is left alone.
fn heal_search(conn: &Connection) -> Result<()> {
    for name in collection_names(conn)? {
        let collection = load_collection(conn, &name)?;
        if collection.is_view() || collection.extends.is_some() {
            continue;
        }
        let fts = collection.search_table();
        let have: Vec<String> = conn
            .prepare(&format!("PRAGMA table_info(\"{fts}\")"))?
            .query_map([], |r| r.get::<_, String>(1))?
            .collect::<rusqlite::Result<_>>()?;
        if have.iter().map(String::as_str).eq(collection.searchable()) {
            continue;
        }
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(&collection.drop_search_sql())?;
        if let Some(sql) = collection.create_search_sql() {
            tx.execute_batch(&sql)?;
        }
        tx.commit()?;
    }
    Ok(())
}

fn constraint_to_error(e: rusqlite::Error) -> Error {
    match &e {
        rusqlite::Error::SqliteFailure(f, Some(msg))
            if f.code == rusqlite::ErrorCode::ConstraintViolation =>
        {
            if msg.contains("UNIQUE") {
                Error::Conflict(format!("uniqueness constraint failed ({msg})"))
            } else {
                Error::BadRequest(msg.clone())
            }
        }
        _ => Error::Sqlite(e),
    }
}

/// Re-exported so callers can build an index list without importing `schema`.
pub type CollectionIndex = Index;

/// One row of `__logs` as an entry.
fn log_row(row: &rusqlite::Row) -> rusqlite::Result<crate::metrics::LogEntry> {
    Ok(crate::metrics::LogEntry {
        id: row.get(0)?,
        time: row.get(1)?,
        method: row.get(2)?,
        path: row.get(3)?,
        status: row.get::<_, i64>(4)? as u16,
        ms: row.get::<_, i64>(5)? as u64,
        ip: row.get(6)?,
        who: row.get(7)?,
    })
}

/// A search of `__logs` on any connection: the database's own, or one in
/// memory holding archived days (see `log_archive`).
pub(crate) fn read_logs(
    conn: &rusqlite::Connection,
    query: &crate::metrics::LogQuery,
) -> Result<Vec<crate::metrics::LogEntry>> {
    // Built from fixed pieces with every value bound, never pasted: the
    // search is somebody's typing.
    let mut sql =
        String::from("SELECT id, time, method, path, status, ms, ip, who FROM __logs WHERE 1 = 1");
    let mut values: Vec<rusqlite::types::Value> = Vec::new();
    if let Some(status) = query.status.as_deref().filter(|s| !s.is_empty()) {
        match status {
            "2xx" | "3xx" | "4xx" | "5xx" => {
                let floor = i64::from(status.as_bytes()[0] - b'0') * 100;
                sql.push_str(" AND status >= ? AND status < ?");
                values.push(floor.into());
                values.push((floor + 100).into());
            }
            exact => {
                if let Ok(code) = exact.parse::<i64>() {
                    sql.push_str(" AND status = ?");
                    values.push(code.into());
                }
            }
        }
    }
    if let Some(method) = query.method.as_deref().filter(|m| !m.is_empty()) {
        sql.push_str(" AND method = ?");
        values.push(method.to_ascii_uppercase().into());
    }
    if let Some(q) = query.q.as_deref().filter(|q| !q.is_empty()) {
        sql.push_str(" AND instr(path, ?) > 0");
        values.push(q.to_string().into());
    }
    if let Some(text) = query.filter.as_deref().filter(|t| !t.trim().is_empty()) {
        let (condition, bound) = crate::log_query::compile(text)?;
        sql.push_str(" AND ");
        sql.push_str(&condition);
        values.extend(bound);
    }
    // The window, as RFC 3339 text: it sorts as time does.
    if let Some(from) = query.from.as_deref().filter(|t| !t.is_empty()) {
        sql.push_str(" AND time >= ?");
        values.push(from.to_string().into());
    }
    if let Some(to) = query.to.as_deref().filter(|t| !t.is_empty()) {
        sql.push_str(" AND time < ?");
        values.push(to.to_string().into());
    }
    if let Some(before) = query.before {
        sql.push_str(" AND id < ?");
        values.push(before.into());
    }
    sql.push_str(" ORDER BY id DESC LIMIT ?");
    values.push(i64::from(query.limit.unwrap_or(100).clamp(1, 500)).into());
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map(rusqlite::params_from_iter(values), log_row)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

/// Bytes no blob points at any more.
const UNUSED_BYTES: &str = "DELETE FROM __blob_bytes WHERE sha256 NOT IN (SELECT sha256 FROM __blobs)";

/// A `__files` row, its columns in the order the queries name them.
fn stored_file(row: &rusqlite::Row) -> rusqlite::Result<crate::quota::StoredFile> {
    Ok(crate::quota::StoredFile {
        id: row.get(0)?,
        collection: row.get(1)?,
        record: row.get(2)?,
        field: row.get(3)?,
        name: row.get(4)?,
        bytes: row.get::<_, i64>(5)?.max(0) as u64,
        content_type: row.get(6)?,
        created_at: row.get(7)?,
        owner: row.get(8)?,
        sha256: row.get(9)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn kept(db: &SqliteStore) -> i64 {
        db.with_conn(|conn| Ok(conn.query_row("SELECT COUNT(*) FROM __blob_bytes", [], |r| r.get(0))?)).await.unwrap()
    }

    #[tokio::test]
    async fn the_same_bytes_are_kept_once_until_nothing_points_at_them() {
        let db = SqliteStore::open_in_memory(crate::sys::Sys::production()).unwrap();
        db.migrate().await.unwrap();
        let now = "2026-10-06T00:00:00Z";
        db.blob_put("pages", "cover/a", "lisa", "image/png", b"one picture".to_vec(), now).await.unwrap();
        db.blob_put("social", "media/b", "edna", "image/png", b"one picture".to_vec(), now).await.unwrap();
        assert_eq!(kept(&db).await, 1);

        // A purge of one (a prefix, as a cascade does) leaves the other whole.
        db.blob_delete("pages", "cover/").await.unwrap();
        assert_eq!(db.blob("social", "media/b").await.unwrap().map(|(_, b)| b), Some(b"one picture".to_vec()));
        assert_eq!(kept(&db).await, 1);

        // Replaced, the old bytes go with the last row that had them.
        db.blob_put("social", "media/b", "edna", "image/png", b"another".to_vec(), now).await.unwrap();
        assert_eq!(kept(&db).await, 1);
        db.blob_delete("social", "media/b").await.unwrap();
        assert_eq!(kept(&db).await, 0);
    }
}
