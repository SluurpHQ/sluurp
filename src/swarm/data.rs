//! Records on every node, written on one: the leader. A project's file is the same on every node, page for page.
//!
//! - **One writer.** Only the Raft leader writes a project's file. Another node passes writes on to it (`forward_writes`),
//!   and its own connections refuse any commit to the file that is not the log being applied.
//! - **Pages, as SQLite wrote them.** A transaction committed on the leader is read back from SQLite's WAL (`wal`): the
//!   pages it wrote, as one LTX file (`ltx`), with the file's checksum before and after. That file is the log's entry.
//!   Whatever wrote (the API, server code, a migration, a trigger, a full-text or vector index), every node ends with the
//!   same bytes.
//! - **Answered once a majority has it.** The commit is on the leader's disk first; the statement that committed it
//!   returns once a majority of nodes has stored the entry, and fails when they have not (celld's model: a write is
//!   answered once it is durable). A leader whose entry was not taken holds a write the cluster lacks: the next leader's
//!   entries do not start where it is, and it takes a whole copy.
//! - **Applied where it starts, through SQLite.** A follower applies an entry only to the file the entry starts from (its
//!   checksum before), with `sqlite_dbpage`, in one transaction: its readers see before or after, never between. A node
//!   whose file is anywhere else takes a whole copy from the leader (`resync`).
//! - **What changed, said.** An entry also names the records it changed, for each node's realtime subscribers; a node
//!   reads again what it keeps in memory from the file (`RELOAD`).
//! - **Read your writes.** An answer to a write carries its log position (`X-Sluurp-Seen`); a request carrying it, on any
//!   node, waits until that node has applied it.
//!
//! Page 1 travels with its change counter and SQLite's version (bytes 24–27 and 92–99) zeroed: each node's SQLite
//! stamps its own as it commits, and they say nothing about the records.

use super::wal;
use crate::ltx;
use anyhow::{Context, Result, anyhow};
use rusqlite::{Connection, OptionalExtension, ffi};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

/// A record changed by an entry, for realtime and for what is kept in memory: `upsert`, `delete`, or `schema` (a table
/// made, changed or dropped).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Change {
    pub kind: String,
    pub tbl: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub rid: String,
}

/// Bytes in the log's JSON, as base64.
pub mod bytes64 {
    use serde::Deserialize;
    pub fn serialize<S: serde::Serializer>(b: &[u8], s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&data_encoding::BASE64.encode(b))
    }
    pub fn deserialize<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Vec<u8>, D::Error> {
        let text = String::deserialize(d)?;
        data_encoding::BASE64.decode(text.as_bytes()).map_err(serde::de::Error::custom)
    }
}

/// The highest log position this node has applied (its own writes included).
static APPLIED: AtomicU64 = AtomicU64::new(0);
/// The position of the last write this node made as leader: what its answers carry.
static LAST: AtomicU64 = AtomicU64::new(0);
static APPLIED_CHANGED: LazyLock<tokio::sync::Notify> = LazyLock::new(tokio::sync::Notify::new);

/// What an answer carries for the client to send back: the newest write this node made.
pub fn seen_token() -> Option<String> {
    let last = LAST.load(Ordering::SeqCst);
    (last > 0).then(|| last.to_string())
}

/// A request that carries a log position waits until this node has applied it: a reader sent to
/// another node than the one it wrote through still reads its own write.
pub async fn wait_for(token: &str) {
    let Ok(want) = token.parse::<u64>() else { return };
    let deadline = tokio::time::Instant::now() + std::time::Duration::from_secs(5);
    while APPLIED.load(Ordering::SeqCst) < want {
        let notified = APPLIED_CHANGED.notified();
        if APPLIED.load(Ordering::SeqCst) >= want || tokio::time::timeout_at(deadline, notified).await.is_err() {
            return;
        }
    }
}

/// The log position of each project's newest entry, as this node knows it: where the projects are compared.
static NEWEST: LazyLock<Mutex<HashMap<String, u64>>> = LazyLock::new(Default::default);

fn newest(project: &str, index: u64) {
    let mut all = NEWEST.lock().expect("newest");
    let at = all.entry(project.to_string()).or_insert(0);
    *at = (*at).max(index);
}

fn applied_up_to(index: u64) {
    APPLIED.fetch_max(index, Ordering::SeqCst);
    APPLIED_CHANGED.notify_waiters();
}

fn me() -> u64 {
    super::NODE.get().map(|n| n.identity.id).unwrap_or(0)
}

/// The term in which this node, leading, had applied every entry before its own: from then it writes.
pub(super) static READY_TERM: AtomicU64 = AtomicU64::new(0);

/// Whether this node leads now, caught up with the log: the only one that writes.
pub fn leading() -> bool {
    super::NODE.get().is_some_and(|n| {
        let m = n.raft.metrics();
        let m = m.borrow();
        m.current_leader == Some(n.identity.id) && READY_TERM.load(Ordering::SeqCst) == m.current_term
    })
}

/// As this node starts writing: its files are the cluster's from here, a write it held that the cluster did not take
/// included (the others, not where its next entries start, take copies of its files).
pub(super) fn took_lead() {
    let all: Vec<Arc<Replica>> = REPLICAS.lock().expect("replicas").values().cloned().collect();
    for r in all {
        let mut st = r.state.lock().expect("replica");
        if std::mem::replace(&mut st.ahead, false) {
            tracing::warn!(project = %r.project, "leading with a write the swarm did not take: the others take this node's copy");
        }
    }
}

/// In a swarm and not its writer: what this node has is the leader's.
pub fn follows() -> bool {
    super::NODE.get().is_some() && !leading()
}

/// The server's runtime, kept when the node starts.
pub static RUNTIME: std::sync::OnceLock<tokio::runtime::Handle> = std::sync::OnceLock::new();

/// What a node does as it starts writing (its open projects migrated, see `cli`).
pub type Led = Arc<dyn Fn() -> futures::future::BoxFuture<'static, ()> + Send + Sync>;
pub static LED: std::sync::OnceLock<Led> = std::sync::OnceLock::new();

/// What a project's storage does once its file was written beneath it: what it keeps in memory read again.
pub type Reload = Arc<dyn Fn(String) -> futures::future::BoxFuture<'static, ()> + Send + Sync>;
pub static RELOAD: std::sync::OnceLock<Reload> = std::sync::OnceLock::new();

/// What is told when a change from the log lands here: realtime, for this node's subscribers. A delete
/// carries who could see the record before it went.
pub type Announcer = Arc<dyn Fn(&str, &str, &str, Option<Vec<u64>>) + Send + Sync>;
pub static ANNOUNCE: std::sync::OnceLock<Announcer> = std::sync::OnceLock::new();

/// Who may see a record now: asked before a delete from the log is applied, while it is still there.
pub type Watchers = Arc<dyn Fn(String, String, String) -> futures::future::BoxFuture<'static, Vec<u64>> + Send + Sync>;
pub static WATCHERS: std::sync::OnceLock<Watchers> = std::sync::OnceLock::new();

/// Kept for callers that mark additions (`likes+: 1`): with one writer, the value the leader computes
/// is the value, so additions need nothing of their own.
pub fn adding<T>(_adds: Vec<(String, String, String, Value)>, write: impl FnOnce() -> T) -> T {
    write()
}

// -------------------------------------------------------------- one project

/// Where a project's file is in the log: the last entry it holds, that entry's transaction, the file's checksum.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Mark {
    idx: u64,
    txid: u64,
    checksum: u64,
}

const MARK: &str = "CREATE TABLE IF NOT EXISTS _node.__swarm_applied (k INTEGER PRIMARY KEY CHECK (k = 1), idx INTEGER NOT NULL, txid INTEGER NOT NULL, checksum TEXT NOT NULL)";

struct Replica {
    db_path: PathBuf,
    project: String,
    /// Captures, applies and copies one after another.
    state: Mutex<State>,
    /// Changes committed on this node and not yet in an entry, in commit order.
    changes: Mutex<Vec<Change>>,
    /// Each collection table's `id` column, by its place: what a changed row is named by.
    ids: Mutex<HashMap<String, Option<usize>>>,
    /// While a whole copy is being taken: the entries that came meanwhile, applied after it.
    resyncing: Mutex<Option<Vec<(u64, Arc<ltx::File>)>>>,
}

#[derive(Default)]
struct State {
    /// The project's file and its node's, opened apart from the server's own connections: applies, reads pages, keeps
    /// the mark.
    conn: Option<Connection>,
    loaded: bool,
    page_size: u32,
    /// Each page's part of the checksum (0 for none: the lock page, or past the end).
    sums: Vec<u64>,
    /// The parts, XORed, without the flag; and how many there are.
    xor: u64,
    count: usize,
    at: Mark,
    /// Where in the WAL what this file holds ends: what the leader captures from.
    place: wal::Place,
    /// A write this node committed as leader that the cluster did not take: no more until it holds the cluster's again.
    ahead: bool,
}

static REPLICAS: LazyLock<Mutex<HashMap<String, Arc<Replica>>>> = LazyLock::new(Default::default);

fn project_of(db_path: &Path) -> String {
    db_path.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()
}

fn replica_for(db_path: &Path) -> Arc<Replica> {
    let project = project_of(db_path);
    REPLICAS
        .lock()
        .expect("replicas")
        .entry(project.clone())
        .or_insert_with(|| Arc::new(Replica { db_path: db_path.to_path_buf(), project, state: Default::default(), changes: Default::default(), ids: Default::default(), resyncing: Default::default() }))
        .clone()
}

fn data_dir() -> PathBuf {
    super::NODE.get().and_then(|n| n.dir.parent().map(Path::to_path_buf)).unwrap_or_default()
}

fn wal_of(db: &Path) -> PathBuf {
    let mut p = db.as_os_str().to_owned();
    p.push("-wal");
    PathBuf::from(p)
}

/// Page 1 as it travels: the change counter and SQLite's version, which each node's SQLite writes for itself, zeroed.
fn plain(pgno: u32, data: &mut [u8]) {
    if pgno == 1 && data.len() >= 100 {
        data[24..28].fill(0);
        data[92..100].fill(0);
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

impl State {
    fn checksum(&self) -> u64 {
        if self.count > 0 { ltx::CHECKSUM_FLAG | self.xor } else { 0 }
    }

    fn set_page(&mut self, pgno: u32, data: &[u8]) {
        let i = pgno as usize - 1;
        if i >= self.sums.len() {
            self.sums.resize(i + 1, 0);
        }
        let new = if pgno == ltx::lock_pgno(self.page_size) { 0 } else { ltx::checksum_page(pgno, data) };
        let old = std::mem::replace(&mut self.sums[i], new);
        if old != 0 {
            self.xor ^= old & !ltx::CHECKSUM_FLAG;
            self.count -= 1;
        }
        if new != 0 {
            self.xor ^= new & !ltx::CHECKSUM_FLAG;
            self.count += 1;
        }
    }

    fn cut(&mut self, size: u32) {
        while self.sums.len() > size as usize {
            if let Some(old) = self.sums.pop()
                && old != 0
            {
                self.xor ^= old & !ltx::CHECKSUM_FLAG;
                self.count -= 1;
            }
        }
    }

    fn conn(&mut self, db: &Path) -> Result<&Connection> {
        if self.conn.is_none() {
            let c = Connection::open(db)?;
            c.busy_timeout(std::time::Duration::from_secs(30))?;
            // Relations held on the leader, which wrote them: these are its pages.
            c.execute_batch("PRAGMA foreign_keys = OFF;")?;
            crate::storage::node::on_connect(&c, Some(db))?;
            c.execute_batch(MARK)?;
            self.conn = Some(c);
        }
        Ok(self.conn.as_ref().expect("just opened"))
    }

    /// Every page read, in one read transaction, as `visit` wants them (page 1 plain).
    fn pages(&mut self, db: &Path, mut visit: impl FnMut(u32, &[u8])) -> Result<u32> {
        let c = self.conn(db)?;
        // In the transaction under way (a copy, a comparison, writes held off), or in one of their own.
        let own = c.is_autocommit();
        if own {
            c.execute_batch("BEGIN")?;
        }
        let read = (|| -> Result<u32> {
            let page_size: u32 = c.query_row("PRAGMA main.page_size", [], |r| r.get(0))?;
            let mut stmt = c.prepare("SELECT pgno, data FROM sqlite_dbpage('main') ORDER BY pgno")?;
            let mut rows = stmt.query([])?;
            while let Some(row) = rows.next()? {
                let pgno: u32 = row.get(0)?;
                let mut data: Vec<u8> = row.get(1)?;
                plain(pgno, &mut data);
                visit(pgno, &data);
            }
            Ok(page_size)
        })();
        if own {
            let _ = c.execute_batch("COMMIT");
        }
        read
    }

    /// The file's checksum from its pages, and where its WAL ends, before anything is captured or applied.
    fn load(&mut self, db: &Path) -> Result<()> {
        if self.loaded {
            return Ok(());
        }
        // Where the WAL ends first: a transaction committed meanwhile is read again with the next, which changes nothing.
        self.place = wal::end(&wal_of(db))?;
        let mut pages = Vec::new();
        let page_size = self.pages(db, |pgno, data| pages.push((pgno, ltx::checksum_page(pgno, data))))?;
        self.page_size = page_size;
        let lock = ltx::lock_pgno(page_size);
        for (pgno, sum) in pages {
            let i = pgno as usize - 1;
            if i >= self.sums.len() {
                self.sums.resize(i + 1, 0);
            }
            if pgno != lock {
                self.sums[i] = sum;
                self.xor ^= sum & !ltx::CHECKSUM_FLAG;
                self.count += 1;
            }
        }
        let saved = self.read_mark(db)?;
        let checksum = self.checksum();
        if let Some(m) = saved
            && m.checksum != checksum
        {
            tracing::warn!(file = %db.display(), "this project is not where the swarm's log left it: it takes the leader's copy");
        }
        let m = saved.unwrap_or_default();
        self.at = Mark { idx: m.idx, txid: m.txid.max(1), checksum };
        self.loaded = true;
        Ok(())
    }

    fn read_mark(&mut self, db: &Path) -> Result<Option<Mark>> {
        let c = self.conn(db)?;
        Ok(c.query_row("SELECT idx, txid, checksum FROM _node.__swarm_applied WHERE k = 1", [], |r| {
            Ok(Mark { idx: r.get::<_, i64>(0)? as u64, txid: r.get::<_, i64>(1)? as u64, checksum: u64::from_str_radix(&r.get::<_, String>(2)?, 16).unwrap_or(0) })
        })
        .optional()?)
    }

    fn save_mark(&mut self, db: &Path) -> Result<()> {
        let m = self.at;
        let c = self.conn(db)?;
        c.execute(
            "INSERT INTO _node.__swarm_applied (k, idx, txid, checksum) VALUES (1, ?1, ?2, ?3) ON CONFLICT (k) DO UPDATE SET idx = excluded.idx, txid = excluded.txid, checksum = excluded.checksum",
            rusqlite::params![m.idx as i64, m.txid as i64, format!("{:016x}", m.checksum)],
        )?;
        Ok(())
    }

    /// What was committed here since the last capture, as one LTX file starting where the file was. None for nothing.
    fn capture(&mut self, db: &Path) -> Result<Option<Vec<u8>>> {
        let Some(mut c) = wal::read_after(&wal_of(db), self.place)? else { return Ok(None) };
        if c.page_size != self.page_size {
            return Err(anyhow!("the WAL's page size {} is not the file's {}", c.page_size, self.page_size));
        }
        let pre = self.at;
        for (pgno, data) in c.pages.iter_mut() {
            plain(*pgno, data);
        }
        for (pgno, data) in &c.pages {
            if *pgno <= c.size {
                self.set_page(*pgno, data);
            }
        }
        self.cut(c.size);
        let post = self.checksum();
        let (bytes, _) = ltx::encode(c.page_size, c.size, ltx::Pos { txid: pre.txid, checksum: pre.checksum }, pre.txid + 1, now_ms(), &c.pages, post)?;
        self.place = c.place;
        self.at = Mark { idx: pre.idx, txid: pre.txid + 1, checksum: post };
        Ok(Some(bytes))
    }

    /// An entry's pages written through SQLite, in one transaction, and the cut to its size. Checked: the file must
    /// start where the entry does (a whole copy starts anywhere), and end where it says.
    fn write(&mut self, db: &Path, file: &ltx::File) -> Result<()> {
        let h = file.header;
        let size = self.sums.len() as u32;
        let c = self.conn(db)?;
        // Pages written through `sqlite_dbpage` leave what SQLite decoded from them before as it was: this connection
        // reads nothing through its tables while it writes (its size is the one counted here), and forgets every
        // page it holds once it has written them.
        let forget = |c: &Connection| unsafe {
            ffi::sqlite3_db_release_memory(c.handle());
        };
        let tx = c.unchecked_transaction()?;
        if size == 0 {
            tx.execute_batch(&format!("PRAGMA main.page_size = {}", h.page_size))?;
        }
        {
            let mut put = tx.prepare("INSERT INTO sqlite_dbpage (pgno, data, schema) VALUES (?1, ?2, 'main')")?;
            // Page 1 last: it holds the schema's version, which makes the next statement read the schema again.
            for (pgno, data) in file.pages.iter().filter(|(p, _)| *p != 1).chain(file.pages.iter().filter(|(p, _)| *p == 1)) {
                put.execute(rusqlite::params![pgno, data]).with_context(|| format!("writing page {pgno} of {}", file.pages.len()))?;
            }
        }
        tx.commit().context("committing")?;
        forget(c);
        // Pages past the new end: gone, in a transaction of their own, read from what was just written. Until then
        // they are past the size page 1 says, which readers go by.
        if size > h.commit {
            let tx = c.unchecked_transaction()?;
            tx.execute("INSERT INTO sqlite_dbpage (pgno, data, schema) VALUES (?1, NULL, 'main')", [h.commit + 1]).with_context(|| format!("cutting the file to {} pages from {size}", h.commit))?;
            tx.commit().context("committing the cut")?;
            forget(c);
        }
        if h.is_snapshot() {
            self.sums.clear();
            self.xor = 0;
            self.count = 0;
            self.page_size = h.page_size;
        }
        for (pgno, data) in &file.pages {
            self.set_page(*pgno, data);
        }
        self.cut(h.commit);
        self.place = wal::end(&wal_of(db))?;
        let now = self.checksum();
        if now != file.trailer.post_apply_checksum {
            return Err(anyhow!("after the entry the file's checksum is {now:016x}, the entry says {:016x}", file.trailer.post_apply_checksum));
        }
        Ok(())
    }
}

/// What applying an entry came to.
#[derive(Debug, PartialEq)]
enum Applied {
    /// Written now.
    Written,
    /// The file has it already (this node wrote it, or applied it before stopping).
    Had,
    /// The file is not where the entry starts: it takes a whole copy.
    OutOfStep,
}

impl Replica {
    fn apply_file(&self, index: u64, file: &ltx::File) -> Result<Applied> {
        let mut st = self.state.lock().expect("replica");
        st.load(&self.db_path)?;
        let h = file.header;
        // A whole copy is taken whatever position this file claims: it is what the file is not.
        if index <= st.at.idx && !h.is_snapshot() {
            return Ok(Applied::Had);
        }
        if st.at.checksum == file.trailer.post_apply_checksum {
            st.at = Mark { idx: index.max(st.at.idx), txid: h.max_txid, checksum: st.at.checksum };
            st.ahead = false;
            st.save_mark(&self.db_path)?;
            return Ok(Applied::Had);
        }
        if !h.is_snapshot() && h.pre_apply_checksum != st.at.checksum {
            return Ok(Applied::OutOfStep);
        }
        let was = APPLYING.with(|a| a.replace(true));
        let written = st.write(&self.db_path, file);
        APPLYING.with(|a| a.set(was));
        written?;
        st.at = Mark { idx: index.max(st.at.idx), txid: h.max_txid, checksum: file.trailer.post_apply_checksum };
        st.ahead = false;
        st.save_mark(&self.db_path)?;
        Ok(Applied::Written)
    }

    /// Writes held off and everything committed here sent: `work` sees the file as the log has it.
    fn still<T>(&self, work: impl FnOnce(&mut State) -> Result<T>) -> Result<T> {
        let mut st = self.state.lock().expect("replica");
        st.load(&self.db_path)?;
        let c = st.conn(&self.db_path)?;
        c.execute_batch("BEGIN IMMEDIATE")?;
        let out = (|| {
            if leading() {
                self.send(&mut st)?;
            }
            work(&mut st)
        })();
        if let Some(c) = st.conn.as_ref() {
            let _ = c.execute_batch("ROLLBACK");
        }
        out
    }

    /// What was committed here and not yet sent, into the log, waiting until a majority has it. A failure leaves this
    /// node ahead of the cluster: its writes refused until it holds the cluster's file again.
    fn send(&self, st: &mut State) -> Result<()> {
        if st.ahead {
            return Err(anyhow!("this node holds a write the swarm did not take: no more until it has the leader's copy"));
        }
        let pages = st.capture(&self.db_path)?;
        // SLUURP_SWARM_CHECK: each capture checked against the file's every page (slow; for finding a capture that
        // missed a write).
        if pages.is_some() && std::env::var_os("SLUURP_SWARM_CHECK").is_some() {
            let kept = st.checksum();
            let whole = whole_checksum(st, &self.db_path)?;
            if kept != whole {
                tracing::error!(project = %self.project, kept = format!("{kept:016x}"), whole = format!("{whole:016x}"), place = ?st.place, "a capture does not end where the file is");
            }
        }
        let changes = std::mem::take(&mut *self.changes.lock().expect("changes"));
        if pages.is_none() && changes.is_empty() {
            return Ok(());
        }
        match propose(&self.project, pages.clone().unwrap_or_default(), changes) {
            Ok(index) => {
                if pages.is_some() {
                    st.at.idx = index;
                    if let Err(e) = st.save_mark(&self.db_path) {
                        tracing::warn!("saving the swarm's log position: {e:#}");
                    }
                }
                Ok(())
            }
            Err(e) => {
                if pages.is_some() {
                    st.ahead = true;
                }
                Err(e)
            }
        }
    }

    /// Each collection table's `id` column, by its place.
    fn id_column(&self, table: &str) -> Option<usize> {
        if let Some(at) = self.ids.lock().expect("ids").get(table) {
            return *at;
        }
        let c = Connection::open_with_flags(&self.db_path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
        let names: Vec<String> = c
            .prepare(&format!("SELECT name FROM pragma_table_info('{}')", table.replace('\'', "''")))
            .ok()?
            .query_map([], |r| r.get(0))
            .ok()?
            .collect::<rusqlite::Result<_>>()
            .ok()?;
        let at = names.iter().position(|n| n == "id");
        if !names.is_empty() {
            self.ids.lock().expect("ids").insert(table.to_string(), at);
        }
        at
    }
}

/// The entries this node proposed and has not seen applied yet, by nonce: it has them already.
static PROPOSED: LazyLock<Mutex<HashSet<u64>>> = LazyLock::new(Default::default);

/// Wait for a future from any thread: a pool's, a blocking task's, or a runtime worker's.
fn wait<T: Send + 'static>(fut: impl std::future::Future<Output = T> + Send + 'static) -> Option<T> {
    let handle = RUNTIME.get()?;
    let (tx, rx) = std::sync::mpsc::channel();
    handle.spawn(async move {
        let _ = tx.send(fut.await);
    });
    let take = move || rx.recv_timeout(std::time::Duration::from_secs(15)).ok();
    match tokio::runtime::Handle::try_current() {
        Ok(h) if h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => tokio::task::block_in_place(take),
        _ => take(),
    }
}

/// An entry into the log, waiting until a majority has it. The log position, or why not.
fn propose(project: &str, ltx: Vec<u8>, changes: Vec<Change>) -> Result<u64> {
    let node = super::NODE.get().ok_or_else(|| anyhow!("not in a swarm"))?.clone();
    if !leading() {
        return Err(anyhow!("this node does not lead the swarm: writes go to the leader"));
    }
    let nonce: u64 = rand::random();
    PROPOSED.lock().expect("proposed").insert(nonce);
    let request = super::Request::Data { project: project.to_string(), origin: me(), nonce, ltx, changes };
    let written = wait(async move { node.raft.client_write(request).await.map(|r| r.log_id.index).map_err(|e| anyhow!("{e}")) });
    let index = match written {
        Some(Ok(index)) => index,
        Some(Err(e)) => {
            PROPOSED.lock().expect("proposed").remove(&nonce);
            return Err(e);
        }
        None => {
            PROPOSED.lock().expect("proposed").remove(&nonce);
            return Err(anyhow!("the swarm did not answer in time"));
        }
    };
    LAST.fetch_max(index, Ordering::SeqCst);
    newest(project, index);
    applied_up_to(index);
    Ok(index)
}

// -------------------------------------------------------------- the server's connections

thread_local! {
    /// Set while this thread applies the log: what it writes is the log's.
    static APPLYING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What one connection's hooks know: its project, and the changes of the transaction under way.
struct Hook {
    replica: Arc<Replica>,
    pending: Mutex<Vec<Change>>,
    /// Committed and not yet handed to the replica (by the WAL hook, once the commit is in the WAL).
    committed: Mutex<Vec<Change>>,
}

// SQLite's pre-update hook, compiled in with SQLITE_ENABLE_PREUPDATE_HOOK (.cargo/config.toml).
unsafe extern "C" {
    fn sqlite3_preupdate_hook(
        db: *mut ffi::sqlite3,
        hook: Option<unsafe extern "C" fn(*mut std::ffi::c_void, *mut ffi::sqlite3, std::ffi::c_int, *const std::ffi::c_char, *const std::ffi::c_char, i64, i64)>,
        arg: *mut std::ffi::c_void,
    ) -> *mut std::ffi::c_void;
    fn sqlite3_preupdate_new(db: *mut ffi::sqlite3, i: std::ffi::c_int, out: *mut *mut ffi::sqlite3_value) -> std::ffi::c_int;
    fn sqlite3_preupdate_old(db: *mut ffi::sqlite3, i: std::ffi::c_int, out: *mut *mut ffi::sqlite3_value) -> std::ffi::c_int;
    fn sqlite3_preupdate_depth(db: *mut ffi::sqlite3) -> std::ffi::c_int;
    fn sqlite3_wal_hook(
        db: *mut ffi::sqlite3,
        hook: Option<unsafe extern "C" fn(*mut std::ffi::c_void, *mut ffi::sqlite3, *const std::ffi::c_char, std::ffi::c_int) -> std::ffi::c_int>,
        arg: *mut std::ffi::c_void,
    ) -> *mut std::ffi::c_void;
}

/// The table a statement makes, changes or drops, when it is one that does (`CREATE TABLE IF NOT EXISTS "x"`,
/// `ALTER TABLE x …`, `DROP INDEX x`, a trigger, a view, a virtual table); none for any other statement.
fn ddl_target(sql: &str) -> Option<String> {
    let words: Vec<&str> = sql.split_whitespace().take(9).collect();
    let verb = words.first()?.to_ascii_uppercase();
    if !matches!(verb.as_str(), "CREATE" | "ALTER" | "DROP") {
        return None;
    }
    let mut rest = words[1..].iter().map(|w| w.to_ascii_uppercase()).collect::<Vec<_>>();
    // A temporary table is the connection's alone.
    if rest.first().is_some_and(|w| w == "TEMP" || w == "TEMPORARY") {
        return None;
    }
    rest.retain(|w| !matches!(w.as_str(), "UNIQUE" | "VIRTUAL"));
    if !rest.first().is_some_and(|w| matches!(w.as_str(), "TABLE" | "INDEX" | "TRIGGER" | "VIEW")) {
        return None;
    }
    let skip = ["TABLE", "INDEX", "TRIGGER", "VIEW", "IF", "NOT", "EXISTS"];
    let at = words[1..].iter().position(|w| !skip.contains(&w.to_ascii_uppercase().as_str()) && !matches!(w.to_ascii_uppercase().as_str(), "UNIQUE" | "VIRTUAL"))?;
    let name = words[1 + at].split('(').next()?.trim_matches(['"', '`', '[', ']', ';']);
    // `main.x` is `x`; the node's own file (`_node.x`) is not the project's.
    let mut parts = name.rsplitn(2, '.');
    let table = parts.next()?.trim_matches(['"', '`', '[', ']']).to_string();
    match parts.next().map(|s| s.trim_matches(['"', '`', '[', ']'])) {
        None | Some("main") => Some(table),
        Some(_) => None,
    }
}

/// A statement starting: one that makes, changes or drops a table of the project's file is a change of its own.
unsafe extern "C" fn on_statement(mask: std::ffi::c_uint, arg: *mut std::ffi::c_void, _stmt: *mut std::ffi::c_void, sql: *mut std::ffi::c_void) -> std::ffi::c_int {
    if mask != ffi::SQLITE_TRACE_STMT as std::ffi::c_uint || sql.is_null() || APPLYING.with(|a| a.get()) {
        return 0;
    }
    let hook = unsafe { &*(arg as *const Hook) };
    let text = unsafe { std::ffi::CStr::from_ptr(sql as *const std::ffi::c_char) }.to_string_lossy();
    let text = text.trim();
    if text.starts_with("--") {
        return 0;
    }
    if let Some(table) = ddl_target(text) {
        hook.replica.ids.lock().expect("ids").clear();
        hook.pending.lock().expect("pending").push(Change { kind: "schema".into(), tbl: table, rid: String::new() });
    }
    0
}

unsafe extern "C" fn on_change(arg: *mut std::ffi::c_void, db: *mut ffi::sqlite3, op: std::ffi::c_int, schema: *const std::ffi::c_char, table: *const std::ffi::c_char, _old: i64, _new: i64) {
    let hook = unsafe { &*(arg as *const Hook) };
    let (schema, table) = unsafe { (std::ffi::CStr::from_ptr(schema).to_string_lossy(), std::ffi::CStr::from_ptr(table).to_string_lossy()) };
    // A trigger's own changes come with the change that fired it.
    if schema != "main" || APPLYING.with(|a| a.get()) || unsafe { sqlite3_preupdate_depth(db) } > 0 || table.starts_with("sqlite_") {
        return;
    }
    let id = |new: bool| -> Option<String> {
        let at = hook.replica.id_column(&table)?;
        let mut v: *mut ffi::sqlite3_value = std::ptr::null_mut();
        let rc = unsafe { if new { sqlite3_preupdate_new(db, at as _, &mut v) } else { sqlite3_preupdate_old(db, at as _, &mut v) } };
        if rc != ffi::SQLITE_OK || v.is_null() || unsafe { ffi::sqlite3_value_type(v) } != ffi::SQLITE_TEXT {
            return None;
        }
        let p = unsafe { ffi::sqlite3_value_text(v) };
        let n = unsafe { ffi::sqlite3_value_bytes(v) } as usize;
        (!p.is_null()).then(|| String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(p, n) }).to_string())
    };
    // Sluurp's own tables, and any without an id: named, not their rows.
    if table.starts_with("__") || hook.replica.id_column(&table).is_none() {
        let change = Change { kind: "upsert".into(), tbl: table.to_string(), rid: String::new() };
        let mut pending = hook.pending.lock().expect("pending");
        if !pending.contains(&change) {
            pending.push(change);
        }
        return;
    }
    let (old, new) = match op {
        ffi::SQLITE_INSERT => (None, id(true)),
        ffi::SQLITE_DELETE => (id(false), None),
        _ => (id(false), id(true)),
    };
    // An update that changed the id: the old row is gone.
    if let Some(old) = old.filter(|o| new.as_deref() != Some(o)) {
        hook.pending.lock().expect("pending").push(Change { kind: "delete".into(), tbl: table.to_string(), rid: old });
    }
    if let Some(new) = new {
        hook.pending.lock().expect("pending").push(Change { kind: "upsert".into(), tbl: table.to_string(), rid: new });
    }
}

/// After a commit is in the WAL: on the leader, what it wrote goes into the log, and the statement that committed
/// returns once a majority has it (an error when not). Then what SQLite's own WAL hook does, which this one replaces: a
/// checkpoint past 1000 pages, with writes held off so nothing uncaptured is checkpointed away.
unsafe extern "C" fn on_wal(arg: *mut std::ffi::c_void, _db: *mut ffi::sqlite3, name: *const std::ffi::c_char, pages: std::ffi::c_int) -> std::ffi::c_int {
    let hook = unsafe { &*(arg as *const Hook) };
    if unsafe { std::ffi::CStr::from_ptr(name) }.to_bytes() != b"main" || APPLYING.with(|a| a.get()) || !leading() {
        return ffi::SQLITE_OK;
    }
    let mine = std::mem::take(&mut *hook.committed.lock().expect("committed"));
    let replica = hook.replica.clone();
    replica.changes.lock().expect("changes").extend(mine);
    let sent = {
        let mut st = replica.state.lock().expect("replica");
        match st.load(&replica.db_path) {
            Ok(()) => replica.send(&mut st),
            Err(e) => Err(e),
        }
    };
    if pages >= 1000
        && let Some(h) = RUNTIME.get()
    {
        let r = replica.clone();
        h.spawn_blocking(move || {
            if let Err(e) = r.still(|st| {
                let c = Connection::open(&r.db_path)?;
                c.query_row("PRAGMA wal_checkpoint(PASSIVE)", [], |_| Ok(()))?;
                st.place = wal::end(&wal_of(&r.db_path))?;
                Ok(())
            }) {
                tracing::warn!("checkpointing a project in the swarm: {e:#}");
            }
        });
    }
    match sent {
        Ok(()) => ffi::SQLITE_OK,
        Err(e) => {
            tracing::warn!("a write was not taken by the swarm: {e:#}");
            ffi::SQLITE_IOERR
        }
    }
}

/// Called for every new connection of a project's database: in a swarm, its commits go through the log, and only the
/// leader's are allowed.
pub fn on_connect(conn: &Connection, db_path: &Path) -> rusqlite::Result<()> {
    // The control database (apps, deploys) is the cluster's to agree on through its own state.
    if super::NODE.get().is_none() || db_path.file_stem().is_some_and(|s| s.to_string_lossy().starts_with('_')) {
        return Ok(());
    }
    let replica = replica_for(db_path);
    {
        // Its pages counted before this connection, or any, writes.
        let mut st = replica.state.lock().expect("replica");
        st.load(db_path).map_err(|e| rusqlite::Error::ToSqlConversionFailure(e.into()))?;
    }
    // Lives as long as the connection: pooled connections are kept for the server's life.
    let hook: &'static Hook = Box::leak(Box::new(Hook { replica, pending: Default::default(), committed: Default::default() }));
    let arg = hook as *const Hook as *mut std::ffi::c_void;
    unsafe {
        // A connection closing does not checkpoint: only `on_wal` does, once what it would move is sent.
        ffi::sqlite3_db_config(conn.handle(), ffi::SQLITE_DBCONFIG_NO_CKPT_ON_CLOSE, 1 as std::ffi::c_int, std::ptr::null_mut::<std::ffi::c_int>());
        sqlite3_preupdate_hook(conn.handle(), Some(on_change), arg);
        ffi::sqlite3_trace_v2(conn.handle(), ffi::SQLITE_TRACE_STMT as std::ffi::c_uint, Some(on_statement), arg);
        sqlite3_wal_hook(conn.handle(), Some(on_wal), arg);
    }
    conn.commit_hook(Some(move || {
        let changes = std::mem::take(&mut *hook.pending.lock().expect("pending"));
        if changes.is_empty() || APPLYING.with(|a| a.get()) {
            return false;
        }
        if !leading() {
            tracing::warn!("a write on a node that does not lead the swarm was refused");
            return true;
        }
        hook.committed.lock().expect("committed").extend(changes);
        false
    }))?;
    conn.rollback_hook(Some(move || {
        hook.pending.lock().expect("pending").clear();
    }))?;
    Ok(())
}

// -------------------------------------------------------------- applying the log

/// One entry of the log, applied here: its pages, then what it changed said. Never an error: a node that cannot apply
/// an entry takes a whole copy from the leader, and the log goes on.
pub async fn apply(index: u64, project: &str, origin: u64, nonce: u64, bytes: &[u8], changes: &[Change]) {
    if project.is_empty() || project.contains(['/', '\\', '.']) {
        tracing::error!("an entry for {project:?}, which is not a project");
        return;
    }
    newest(project, index);
    // Written here, as leader: this node has it.
    if origin == me() && PROPOSED.lock().expect("proposed").remove(&nonce) {
        applied_up_to(index);
        return;
    }
    let replica = replica_for(&data_dir().join(format!("{project}.db")));
    let mut watchers = Vec::new();
    for c in changes.iter().filter(|c| c.kind == "delete") {
        watchers.push(match WATCHERS.get() {
            Some(w) => w(project.to_string(), c.tbl.clone(), c.rid.clone()).await,
            None => Vec::new(),
        });
    }
    if !bytes.is_empty() {
        let file = match ltx::decode_bytes(bytes) {
            Ok(f) => f,
            Err(e) => {
                tracing::error!(project, index, "an entry that is not an LTX file: {e}");
                return;
            }
        };
        let file = Arc::new(file);
        // A copy is being taken: this entry waits for it.
        let queued = match replica.resyncing.lock().expect("resyncing").as_mut() {
            Some(queue) => {
                queue.push((index, file.clone()));
                true
            }
            None => false,
        };
        if queued {
            applied_up_to(index);
            after(project, changes, watchers).await;
            return;
        }
        let (r, f) = (replica.clone(), file.clone());
        let done = tokio::task::spawn_blocking(move || r.apply_file(index, &f)).await;
        let behind = match done {
            Ok(Ok(Applied::OutOfStep)) => {
                tracing::warn!(project, index, "this node's copy is not where the entry starts: it takes the leader's");
                true
            }
            Ok(Ok(outcome)) => {
                tracing::debug!(project, index, ?outcome, "an entry");
                false
            }
            Ok(Err(e)) => {
                tracing::error!(project, index, "applying an entry: {e:#}");
                true
            }
            Err(e) => {
                tracing::error!(project, index, "applying an entry: {e}");
                false
            }
        };
        if behind {
            begin_resync(&replica, index, Some((index, file)));
        }
    }
    applied_up_to(index);
    after(project, changes, watchers).await;
}

/// What an applied entry changed, said: the node's caches read again, its subscribers told.
async fn after(project: &str, changes: &[Change], watchers: Vec<Vec<u64>>) {
    if changes.iter().any(|c| c.tbl.starts_with('_') || c.kind == "schema")
        && let Some(reload) = RELOAD.get()
    {
        reload(project.to_string()).await;
    }
    // The apps' plugins changed on the leader (installed, updated, removed): read again here (see `vfs`).
    if changes.iter().any(|c| c.tbl == crate::vfs::TABLE) {
        crate::vfs::changed_all().await;
    }
    if let Some(announce) = ANNOUNCE.get() {
        let mut gone = watchers.into_iter();
        for c in changes.iter().filter(|c| !c.tbl.starts_with("__") && !c.rid.is_empty()) {
            let w = if c.kind == "delete" { Some(gone.next().unwrap_or_default()) } else { None };
            announce(project, &c.tbl, &c.rid, w);
        }
    }
}

/// A whole copy of the leader's taken in the background, never waited for here: applying the log goes on (waiting, it
/// would hold up this node's answers to the leader, which may be holding the copy until they come). Entries that come
/// meanwhile wait, and go on top of the copy (those it has already are left).
fn begin_resync(replica: &Arc<Replica>, index: u64, first: Option<(u64, Arc<ltx::File>)>) {
    {
        let mut on = replica.resyncing.lock().expect("resyncing");
        if let Some(queue) = on.as_mut() {
            queue.extend(first);
            return;
        }
        *on = Some(first.into_iter().collect());
    }
    let replica = replica.clone();
    tokio::spawn(async move {
        resync(&replica, index).await;
        loop {
            let waiting = {
                let mut on = replica.resyncing.lock().expect("resyncing");
                let queue = on.as_mut().map(std::mem::take).unwrap_or_default();
                if queue.is_empty() {
                    *on = None;
                    break;
                }
                queue
            };
            let r = replica.clone();
            let _ = tokio::task::spawn_blocking(move || {
                for (i, f) in waiting {
                    match r.apply_file(i, &f) {
                        Ok(Applied::OutOfStep) => tracing::error!(project = %r.project, index = i, "an entry does not follow on from the leader's copy: the next comparison puts it right"),
                        Err(e) => tracing::error!(project = %r.project, index = i, "applying an entry after the leader's copy: {e:#}"),
                        Ok(_) => {}
                    }
                }
            })
            .await;
        }
    });
}

/// A whole copy of a project from the leader, applied here in place: what a node out of step does. Tried for a while
/// (an election may be under way); given up after, said loudly: the next entry tries again.
async fn resync(replica: &Arc<Replica>, index: u64) {
    let Some(node) = super::NODE.get() else { return };
    for _ in 0..40 {
        let leader = { node.raft.metrics().borrow().current_leader };
        if leader == Some(node.identity.id) && !leading() {
            // Not confirmed by a majority yet (it may be the leader it was before a restart): a moment.
            tokio::time::sleep(std::time::Duration::from_millis(500)).await;
            continue;
        }
        if leader == Some(node.identity.id) {
            // This node leads: its file is the cluster's from here; the others take copies of it.
            let r = replica.clone();
            let _ = tokio::task::spawn_blocking(move || {
                let mut st = r.state.lock().expect("replica");
                st.at.idx = st.at.idx.max(index);
                st.ahead = false;
                st.save_mark(&r.db_path)
            })
            .await;
            tracing::warn!(project = %replica.project, "this node leads with a copy that is not where the log was: the others take copies of it");
            return;
        }
        let addr = leader.and_then(|l| node.raft.metrics().borrow().membership_config.membership().get_node(&l).map(|m| m.addr.clone()));
        if let Some(addr) = addr {
            match fetch_copy(node, &addr, &replica.project).await {
                Ok((bytes, at)) => {
                    let r = replica.clone();
                    let done = tokio::task::spawn_blocking(move || -> Result<()> {
                        let file = ltx::decode_bytes(&bytes)?;
                        r.apply_file(at, &file).map(drop)
                    })
                    .await;
                    match done {
                        Ok(Ok(())) => {
                            tracing::info!(project = %replica.project, at, "took a whole copy from the leader");
                            if let Some(reload) = RELOAD.get() {
                                reload(replica.project.clone()).await;
                            }
                            crate::vfs::changed_all().await;
                            return;
                        }
                        Ok(Err(e)) => tracing::warn!(project = %replica.project, "applying the leader's copy: {e:#}"),
                        Err(e) => tracing::warn!(project = %replica.project, "applying the leader's copy: {e}"),
                    }
                }
                Err(e) => tracing::warn!(project = %replica.project, "taking a copy from the leader: {e:#}"),
            }
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    tracing::error!(project = %replica.project, "this node's copy is not the cluster's, and no copy could be taken from the leader");
}

async fn fetch_copy(node: &super::Node, addr: &str, project: &str) -> Result<(Vec<u8>, u64)> {
    let res = node.client.get(format!("https://{addr}/swarm/copy/{project}")).timeout(std::time::Duration::from_secs(60)).send().await?;
    if !res.status().is_success() {
        return Err(anyhow!("{}", res.text().await.unwrap_or_default()));
    }
    let at = res.headers().get("x-sluurp-index").and_then(|v| v.to_str().ok()).and_then(|v| v.parse().ok()).ok_or_else(|| anyhow!("a copy without its log position"))?;
    Ok((res.bytes().await?.to_vec(), at))
}

/// At start, before the log goes on: each project brought up to what this node has applied, from the log itself (a
/// node that stopped between storing an entry and applying it lacks it). Answers the projects whose copy is not the
/// log's (a leader stopped with a write the cluster did not take): they take the leader's once there is one.
pub fn recover(data: &Path, entries: Vec<(u64, String, Vec<u8>)>) -> Vec<String> {
    let mut stale: Vec<String> = Vec::new();
    for project in projects(data) {
        let replica = replica_for(&data.join(format!("{project}.db")));
        let mut st = replica.state.lock().expect("replica");
        match st.load(&replica.db_path).and_then(|()| st.read_mark(&replica.db_path)) {
            Ok(Some(m)) if m.checksum != st.at.checksum => stale.push(project),
            Ok(_) => {}
            Err(e) => tracing::warn!(project = %project, "reading a project as the node starts: {e:#}"),
        }
    }
    for (index, project, bytes) in entries {
        let path = data.join(format!("{project}.db"));
        if bytes.is_empty() || !path.exists() {
            continue;
        }
        let replica = replica_for(&path);
        let applied = ltx::decode_bytes(&bytes).map_err(anyhow::Error::from).and_then(|f| replica.apply_file(index, &f));
        match applied {
            Ok(Applied::Written) => {
                tracing::info!(project = %project, index, "made again a write this node lacked");
                stale.retain(|p| *p != project);
            }
            Ok(Applied::Had) => {}
            Ok(Applied::OutOfStep) => {
                if !stale.contains(&project) {
                    stale.push(project.clone());
                }
            }
            Err(e) => tracing::warn!(project = %project, index, "bringing a project up to the log: {e:#}"),
        }
        newest(&project, index);
    }
    stale
}

/// The projects found out of step as the node started, each taking the leader's copy once there is a leader.
pub async fn resync_all(stale: Vec<String>) {
    if stale.is_empty() {
        return;
    }
    // Once the node is up, and some node leads that a majority follows.
    for _ in 0..600 {
        if let Some(node) = super::NODE.get()
            && node.raft.metrics().borrow().current_leader.is_some_and(|l| l != node.identity.id || leading())
        {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    for project in stale {
        let replica = replica_for(&data_dir().join(format!("{project}.db")));
        let at = replica.state.lock().expect("replica").at.idx;
        begin_resync(&replica, at, None);
    }
}

// -------------------------------------------------------------- the same on every node

/// This project's checksum, from its pages, once it has applied the log up to `at` (waiting a little for it); None
/// when it is past it already or did not get there in time.
pub fn digest_at(data_dir: &Path, project: &str, at: u64) -> Result<Option<String>> {
    if project.is_empty() || project.contains(['/', '\\', '.']) || project.starts_with('_') {
        return Err(anyhow!("not a project: {project}"));
    }
    let replica = replica_for(&data_dir.join(format!("{project}.db")));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        {
            let mut st = replica.state.lock().expect("replica");
            st.load(&replica.db_path)?;
            if st.at.idx == at {
                return Ok(Some(format!("{:016x}", whole_checksum(&mut st, &replica.db_path)?)));
            }
            if st.at.idx > at || std::time::Instant::now() > deadline {
                tracing::debug!(project, at, here = st.at.idx, "not compared: this node is elsewhere in the log");
                return Ok(None);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// The checksum of every page as the file has them now: not the one kept as entries apply, which a file changed by hand
/// would not move.
fn whole_checksum(st: &mut State, db: &Path) -> Result<u64> {
    let (mut xor, mut count) = (0u64, 0usize);
    let page_size = st.page_size;
    st.pages(db, |pgno, data| {
        if pgno != ltx::lock_pgno(page_size) {
            xor ^= ltx::checksum_page(pgno, data) & !ltx::CHECKSUM_FLAG;
            count += 1;
        }
    })?;
    Ok(if count > 0 { ltx::CHECKSUM_FLAG | xor } else { 0 })
}

/// Projects whose copy on some node differs from the leader's, with which nodes: for `cluster status`.
pub static DRIFTED: LazyLock<Mutex<HashMap<String, Vec<String>>>> = LazyLock::new(Default::default);

/// On the leader: each project's checksum here, writes held off for the moment it takes, compared with every other
/// node's at the same position. A node that differs is said, loudly, and told to take the leader's copy.
pub async fn compare(node: Arc<super::Node>) {
    let data = data_dir();
    for project in projects(&data) {
        let replica = replica_for(&data.join(format!("{project}.db")));
        let (tx, rx) = tokio::sync::oneshot::channel::<Result<(u64, String)>>();
        let (release, held) = std::sync::mpsc::channel::<()>();
        tokio::task::spawn_blocking(move || {
            let mut sent = Some(tx);
            let done = replica.still(|st| {
                let sum = whole_checksum(st, &replica.db_path)?;
                if let Some(tx) = sent.take() {
                    let _ = tx.send(Ok((st.at.idx, format!("{sum:016x}"))));
                }
                let _ = held.recv_timeout(std::time::Duration::from_secs(10));
                Ok(())
            });
            if let (Err(e), Some(tx)) = (done, sent.take()) {
                let _ = tx.send(Err(e));
            }
        });
        let (at, mine) = match rx.await {
            Ok(Ok(got)) => got,
            Ok(Err(e)) => {
                tracing::warn!(project = %project, "comparing the swarm's copies: {e:#}");
                continue;
            }
            Err(_) => continue,
        };
        if at == 0 {
            let _ = release.send(());
            continue;
        }
        let peers: Vec<(String, String)> = node.raft.metrics().borrow().membership_config.membership().nodes().filter(|(id, _)| **id != node.identity.id).map(|(_, m)| (m.name.clone(), m.addr.clone())).collect();
        let mut differ = Vec::new();
        for (name, addr) in peers {
            let answer = node.client.get(format!("https://{addr}/swarm/digest/{project}?at={at}")).timeout(std::time::Duration::from_secs(8)).send().await;
            let theirs = match answer {
                Ok(r) => r.json::<Value>().await.ok().and_then(|v| v["digest"].as_str().map(str::to_string)),
                Err(_) => None,
            };
            match theirs {
                Some(theirs) if theirs != mine => {
                    tracing::error!(project = %project, node = %name, at, mine = %mine, theirs = %theirs, "this node's copy differs from the leader's: it takes the leader's");
                    let heal = node.client.post(format!("https://{addr}/swarm/heal/{project}")).timeout(std::time::Duration::from_secs(8)).send();
                    tokio::spawn(async move {
                        let _ = heal.await;
                    });
                    differ.push(name);
                }
                Some(_) => {}
                None => tracing::debug!(project = %project, node = %name, at, "not compared: that node is elsewhere in the log"),
            }
        }
        let _ = release.send(());
        let mut drifted = DRIFTED.lock().expect("drifted");
        if differ.is_empty() { drifted.remove(&project); } else { drifted.insert(project, differ); }
    }
}

// -------------------------------------------------------------- copies for nodes that join or fell out of step

/// This node's copy of a project found to differ from the leader's (changed behind the cluster's back): its pages
/// counted again, as the file has them, and the leader's copy taken.
pub async fn heal(project: String) {
    let replica = replica_for(&data_dir().join(format!("{project}.db")));
    let r = replica.clone();
    let counted = tokio::task::spawn_blocking(move || {
        let mut st = r.state.lock().expect("replica");
        let conn = st.conn.take();
        *st = State { conn, ..Default::default() };
        st.load(&r.db_path)
    })
    .await;
    if let Ok(Err(e)) = counted {
        tracing::warn!(project = %project, "counting a project's pages again: {e:#}");
    }
    let at = replica.state.lock().expect("replica").at.idx;
    begin_resync(&replica, at, None);
}

/// The projects this node keeps: what a joining node copies.
pub fn projects(data_dir: &Path) -> Vec<String> {
    let mut out: Vec<String> = std::fs::read_dir(data_dir)
        .map(|d| {
            d.filter_map(|e| e.ok())
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .filter_map(|e| e.file_name().to_str().map(str::to_string))
                .filter_map(|n| n.strip_suffix(".db").map(str::to_string))
                .filter(|n| !n.starts_with('_') && !n.is_empty())
                .collect()
        })
        .unwrap_or_default();
    out.sort();
    out
}

/// A whole copy of a project as an LTX snapshot, and the log position it is at. Writes are held off while it is made,
/// everything committed sent first, so the copy is exactly the project at that position.
pub fn snapshot(data_dir: &Path, project: &str) -> Result<(Vec<u8>, u64)> {
    if project.is_empty() || project.contains(['/', '\\', '.']) || project.starts_with('_') {
        return Err(anyhow!("not a project: {project}"));
    }
    let path = data_dir.join(format!("{project}.db"));
    if !path.exists() {
        return Err(anyhow!("no project {project} here"));
    }
    let replica = replica_for(&path);
    replica.still(|st| {
        let mut pages = BTreeMap::new();
        let page_size = st.pages(&path, |pgno, data| {
            pages.insert(pgno, data.to_vec());
        })?;
        let commit = pages.keys().last().copied().unwrap_or(0);
        let header = ltx::Header { page_size, commit, min_txid: 1, max_txid: st.at.txid.max(1), timestamp: now_ms(), ..Default::default() };
        let mut enc = ltx::Encoder::new(Vec::new(), header)?;
        let lock = ltx::lock_pgno(page_size);
        let mut sum = 0u64;
        for (pgno, data) in &pages {
            if *pgno != lock {
                enc.page(*pgno, data)?;
                sum = ltx::CHECKSUM_FLAG | (sum ^ ltx::checksum_page(*pgno, data));
            }
        }
        let (_, bytes) = enc.finish(sum)?;
        Ok((bytes, st.at.idx))
    })
}

/// A copy taken as a node joins, written before anything opens the project: its file, and where it is in the log.
pub fn install(data_dir: &Path, project: &str, bytes: &[u8], at: u64) -> Result<()> {
    let file = ltx::decode_bytes(bytes).context("the copy is not an LTX file")?;
    let path = data_dir.join(format!("{project}.db"));
    let part = data_dir.join(format!(".{project}.joining"));
    {
        let mut f = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&part)?;
        ltx::apply(&mut f, &file, 0, |f, len| f.set_len(len))?;
        f.sync_all()?;
    }
    for end in ["-wal", "-shm"] {
        let mut side = path.as_os_str().to_owned();
        side.push(end);
        let _ = std::fs::remove_file(PathBuf::from(side));
    }
    std::fs::rename(&part, &path)?;
    let mut st = State::default();
    st.at = Mark { idx: at, txid: file.header.max_txid, checksum: file.trailer.post_apply_checksum };
    st.save_mark(&path)?;
    Ok(())
}

/// Nothing to settle with one writer: kept for the admin's list, which is empty.
pub fn conflicts(_data_dir: &Path, _project: &str) -> Result<Vec<Value>> {
    Ok(Vec::new())
}

#[cfg(test)]
mod tests {
    use super::ddl_target;

    /// A log written before pages (an entry of rows) still reads: an entry with nothing to apply.
    #[test]
    fn an_entry_from_before_pages_reads_as_nothing_to_apply() {
        let old = r#"{"Data":{"project":"default","origin":1,"nonce":2,"ops":[{"kind":"upsert","tbl":"notes","rid":"a","data":{"id":"a"}}]}}"#;
        match serde_json::from_str::<crate::swarm::Request>(old).unwrap() {
            crate::swarm::Request::Data { ltx, changes, .. } => assert!(ltx.is_empty() && changes.is_empty()),
            other => panic!("{other:?}"),
        }
    }

    /// A leader's commits, read back from its WAL, applied to a follower's copy: the same pages, schema changes and
    /// a shrinking file included, while the follower has a reader open.
    #[test]
    fn a_followers_copy_takes_the_leaders_pages() {
        let dir = std::env::temp_dir().join(format!("sluurp-pages-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (leader, follower) = (dir.join("lead.db"), dir.join("follow.db"));
        let c = rusqlite::Connection::open(&leader).unwrap();
        c.execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; CREATE TABLE a (id TEXT PRIMARY KEY, v TEXT); INSERT INTO a VALUES ('1', 'x');").unwrap();
        c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
        std::fs::copy(&leader, &follower).unwrap();
        let reader = rusqlite::Connection::open(&follower).unwrap();
        reader.execute_batch("PRAGMA journal_mode = WAL;").unwrap();
        let _: i64 = reader.query_row("SELECT count(*) FROM a", [], |r| r.get(0)).unwrap();

        let (mut lead, mut follow) = (super::State::default(), super::State::default());
        lead.load(&leader).unwrap();
        follow.load(&follower).unwrap();
        assert_eq!(lead.checksum(), follow.checksum());
        let steps = [
            "CREATE TABLE b (id TEXT PRIMARY KEY, n INTEGER UNIQUE, big TEXT); CREATE INDEX b_n ON b (n);",
            "WITH RECURSIVE s(value) AS (SELECT 1 UNION ALL SELECT value + 1 FROM s WHERE value < 400) INSERT INTO b SELECT 'k' || value, value, hex(randomblob(500)) FROM s;",
            "ALTER TABLE a ADD COLUMN w TEXT; UPDATE a SET w = 'y';",
            "DROP TABLE b;",
            "VACUUM;",
        ];
        for sql in steps {
            c.execute_batch(sql).unwrap();
            let bytes = lead.capture(&leader).unwrap().expect("something committed");
            let file = crate::ltx::decode_bytes(&bytes).unwrap();
            follow.write(&follower, &file).unwrap_or_else(|e| panic!("after {sql}: {e:#}"));
            assert_eq!(follow.checksum(), lead.checksum(), "after {sql}");
            // The connection that wrote reads its tables as they are now, not as it decoded them before.
            let own = follow.conn.as_ref().unwrap();
            let ok: String = own.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap_or_else(|e| panic!("after {sql}: {e}"));
            assert_eq!(ok, "ok", "after {sql}, as the writer sees it");
            let ok: String = reader.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
            assert_eq!(ok, "ok", "after {sql}");
        }
        drop((c, reader, lead, follow));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_statement_that_makes_changes_or_drops_a_table_is_named() {
        assert_eq!(ddl_target("CREATE TABLE IF NOT EXISTS \"orders\" (id TEXT)").as_deref(), Some("orders"));
        assert_eq!(ddl_target("create table main.lines(x)").as_deref(), Some("lines"));
        assert_eq!(ddl_target("ALTER TABLE orders ADD COLUMN total REAL").as_deref(), Some("orders"));
        assert_eq!(ddl_target("CREATE UNIQUE INDEX IF NOT EXISTS orders_no ON orders(no)").as_deref(), Some("orders_no"));
        assert_eq!(ddl_target("CREATE VIRTUAL TABLE __fts_notes USING fts5(body)").as_deref(), Some("__fts_notes"));
        assert_eq!(ddl_target("DROP VIEW IF EXISTS totals").as_deref(), Some("totals"));
        assert_eq!(ddl_target("CREATE TABLE IF NOT EXISTS _node.__logs (x)"), None);
        assert_eq!(ddl_target("CREATE TEMP TABLE scratch (x)"), None);
        assert_eq!(ddl_target("INSERT INTO orders VALUES (1)"), None);
        assert_eq!(ddl_target("SELECT 1"), None);
    }
}
