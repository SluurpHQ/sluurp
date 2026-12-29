//! Raft's log, vote and state machine, kept in `swarm/raft.db`: a SQLite file of the node's own, never
//! one of the projects', and never opened by anything else. The log is read from the file as it is
//! asked for: it holds every write, so it is not kept in memory.

use super::{Machine, Member, Request, Response, TypeConfig};
use openraft::storage::{LogState, RaftLogReader, RaftSnapshotBuilder, RaftStorage, Snapshot};
use openraft::{Entry, EntryPayload, LogId, OptionalSend, SnapshotMeta, StorageError, StorageIOError, StoredMembership, Vote};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::fmt::Debug;
use std::io::Cursor;
use std::ops::RangeBounds;
use std::path::Path;
use std::sync::{Arc, Mutex};

type NodeId = u64;

#[derive(Default, Serialize, Deserialize, Clone)]
struct Applied {
    machine: Machine,
    last: Option<LogId<NodeId>>,
    membership: StoredMembership<NodeId, Member>,
}

struct Inner {
    db: Connection,
    vote: Option<Vote<NodeId>>,
    committed: Option<LogId<NodeId>>,
    purged: Option<LogId<NodeId>>,
    applied: Applied,
    snapshot: Option<(SnapshotMeta<NodeId, Member>, Vec<u8>)>,
}

/// The node's Raft storage. Cheap to clone: the log reader is the same store.
#[derive(Clone)]
pub struct Store(Arc<Mutex<Inner>>);

fn io<E: std::error::Error + 'static>(e: E) -> StorageError<NodeId> {
    StorageIOError::write(&e).into()
}

impl Store {
    pub fn open(path: &Path) -> anyhow::Result<Store> {
        let db = Connection::open(path)?;
        db.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL;
             CREATE TABLE IF NOT EXISTS log (idx INTEGER PRIMARY KEY, entry TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS kv (k TEXT PRIMARY KEY, v TEXT NOT NULL);",
        )?;
        let get = |k: &str| -> anyhow::Result<Option<String>> { Ok(db.query_row("SELECT v FROM kv WHERE k = ?1", [k], |r| r.get(0)).optional()?) };
        let vote = get("vote")?.map(|v| serde_json::from_str(&v)).transpose()?;
        let committed = get("committed")?.map(|v| serde_json::from_str(&v)).transpose()?.flatten();
        let purged = get("purged")?.map(|v| serde_json::from_str(&v)).transpose()?.flatten();
        let applied = get("applied")?.map(|v| serde_json::from_str(&v)).transpose()?.unwrap_or_default();
        let snapshot = get("snapshot")?.map(|v| serde_json::from_str(&v)).transpose()?;
        Ok(Store(Arc::new(Mutex::new(Inner { db, vote, committed, purged, applied, snapshot }))))
    }

    /// The writes this node has applied, from the log, oldest first, as their pages: what a project that lacks some is
    /// brought up to at start.
    pub fn data_entries(&self) -> anyhow::Result<Vec<(u64, String, Vec<u8>)>> {
        let inner = self.0.lock().expect("store");
        let last = inner.applied.last.map(|l| l.index).unwrap_or(0);
        let mut stmt = inner.db.prepare("SELECT idx, entry FROM log WHERE idx <= ?1 ORDER BY idx")?;
        let rows = stmt.query_map([last as i64], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        let mut out = Vec::new();
        for row in rows {
            let (i, e) = row?;
            let entry: Entry<TypeConfig> = serde_json::from_str(&e)?;
            if let EntryPayload::Normal(Request::Data { project, ltx, .. }) = entry.payload {
                out.push((i as u64, project, ltx));
            }
        }
        Ok(out)
    }

    /// What the cluster has agreed, as this node has applied it.
    pub fn machine(&self) -> Machine {
        self.0.lock().expect("store").applied.machine.clone()
    }
}

impl Inner {
    fn put(&self, k: &str, v: &impl Serialize) -> Result<(), StorageError<NodeId>> {
        let v = serde_json::to_string(v).map_err(io)?;
        self.db.execute("INSERT INTO kv (k, v) VALUES (?1, ?2) ON CONFLICT (k) DO UPDATE SET v = excluded.v", params![k, v]).map_err(io)?;
        Ok(())
    }
}

impl RaftLogReader<TypeConfig> for Store {
    async fn try_get_log_entries<RB: RangeBounds<u64> + Clone + Debug + OptionalSend>(&mut self, range: RB) -> Result<Vec<Entry<TypeConfig>>, StorageError<NodeId>> {
        use std::ops::Bound;
        let from = match range.start_bound() {
            Bound::Included(i) => *i as i64,
            Bound::Excluded(i) => *i as i64 + 1,
            Bound::Unbounded => 0,
        };
        let to = match range.end_bound() {
            Bound::Included(i) => *i as i64,
            Bound::Excluded(i) => *i as i64 - 1,
            Bound::Unbounded => i64::MAX,
        };
        let inner = self.0.lock().expect("store");
        let mut stmt = inner.db.prepare_cached("SELECT entry FROM log WHERE idx >= ?1 AND idx <= ?2 ORDER BY idx").map_err(io)?;
        let rows = stmt.query_map(params![from, to], |r| r.get::<_, String>(0)).map_err(io)?;
        let mut out = Vec::new();
        for row in rows {
            out.push(serde_json::from_str(&row.map_err(io)?).map_err(io)?);
        }
        Ok(out)
    }
}

impl RaftSnapshotBuilder<TypeConfig> for Store {
    async fn build_snapshot(&mut self) -> Result<Snapshot<TypeConfig>, StorageError<NodeId>> {
        let mut inner = self.0.lock().expect("store");
        let data = serde_json::to_vec(&inner.applied).map_err(io)?;
        let last = inner.applied.last;
        let meta = SnapshotMeta {
            last_log_id: last,
            last_membership: inner.applied.membership.clone(),
            snapshot_id: format!("{}-{}", last.map(|l| l.index).unwrap_or(0), rand::random::<u32>()),
        };
        inner.put("snapshot", &(meta.clone(), data.clone()))?;
        inner.snapshot = Some((meta.clone(), data.clone()));
        Ok(Snapshot { meta, snapshot: Box::new(Cursor::new(data)) })
    }
}

impl RaftStorage<TypeConfig> for Store {
    type LogReader = Store;
    type SnapshotBuilder = Store;

    async fn save_vote(&mut self, vote: &Vote<NodeId>) -> Result<(), StorageError<NodeId>> {
        let mut inner = self.0.lock().expect("store");
        inner.put("vote", vote)?;
        inner.vote = Some(*vote);
        Ok(())
    }

    async fn read_vote(&mut self) -> Result<Option<Vote<NodeId>>, StorageError<NodeId>> {
        Ok(self.0.lock().expect("store").vote)
    }

    async fn save_committed(&mut self, committed: Option<LogId<NodeId>>) -> Result<(), StorageError<NodeId>> {
        let mut inner = self.0.lock().expect("store");
        inner.put("committed", &committed)?;
        inner.committed = committed;
        Ok(())
    }

    async fn read_committed(&mut self) -> Result<Option<LogId<NodeId>>, StorageError<NodeId>> {
        Ok(self.0.lock().expect("store").committed)
    }

    async fn get_log_state(&mut self) -> Result<LogState<TypeConfig>, StorageError<NodeId>> {
        let inner = self.0.lock().expect("store");
        let newest: Option<String> = inner.db.query_row("SELECT entry FROM log ORDER BY idx DESC LIMIT 1", [], |r| r.get(0)).optional().map_err(io)?;
        let last = match newest {
            Some(e) => Some(serde_json::from_str::<Entry<TypeConfig>>(&e).map_err(io)?.log_id),
            None => inner.purged,
        };
        Ok(LogState { last_purged_log_id: inner.purged, last_log_id: last })
    }

    async fn get_log_reader(&mut self) -> Self::LogReader {
        self.clone()
    }

    async fn append_to_log<I>(&mut self, entries: I) -> Result<(), StorageError<NodeId>>
    where
        I: IntoIterator<Item = Entry<TypeConfig>> + OptionalSend,
    {
        let inner = self.0.lock().expect("store");
        let tx = inner.db.unchecked_transaction().map_err(io)?;
        for e in entries {
            tx.execute("INSERT OR REPLACE INTO log (idx, entry) VALUES (?1, ?2)", params![e.log_id.index as i64, serde_json::to_string(&e).map_err(io)?]).map_err(io)?;
        }
        tx.commit().map_err(io)?;
        Ok(())
    }

    async fn delete_conflict_logs_since(&mut self, log_id: LogId<NodeId>) -> Result<(), StorageError<NodeId>> {
        let inner = self.0.lock().expect("store");
        inner.db.execute("DELETE FROM log WHERE idx >= ?1", [log_id.index as i64]).map_err(io)?;
        Ok(())
    }

    async fn purge_logs_upto(&mut self, log_id: LogId<NodeId>) -> Result<(), StorageError<NodeId>> {
        let mut inner = self.0.lock().expect("store");
        inner.db.execute("DELETE FROM log WHERE idx <= ?1", [log_id.index as i64]).map_err(io)?;
        inner.put("purged", &Some(log_id))?;
        inner.purged = Some(log_id);
        Ok(())
    }

    async fn last_applied_state(&mut self) -> Result<(Option<LogId<NodeId>>, StoredMembership<NodeId, Member>), StorageError<NodeId>> {
        let inner = self.0.lock().expect("store");
        Ok((inner.applied.last, inner.applied.membership.clone()))
    }

    async fn apply_to_state_machine(&mut self, entries: &[Entry<TypeConfig>]) -> Result<Vec<Response>, StorageError<NodeId>> {
        let mut out = Vec::new();
        for e in entries {
            // A write goes to its project's file first, the store's lock not held meanwhile; only then is it counted
            // as applied here. Stopped between the two, it is applied again, which the file's own position and
            // checksum turn into nothing.
            if let EntryPayload::Normal(Request::Data { project, origin, nonce, ltx, changes }) = &e.payload {
                super::data::apply(e.log_id.index, project, *origin, *nonce, ltx, changes).await;
            }
            let mut inner = self.0.lock().expect("store");
            inner.applied.last = Some(e.log_id);
            match &e.payload {
                EntryPayload::Blank => out.push(Response::default()),
                EntryPayload::Normal(request) => out.push(inner.applied.machine.apply(request)),
                EntryPayload::Membership(m) => {
                    inner.applied.membership = StoredMembership::new(Some(e.log_id), m.clone());
                    out.push(Response::default());
                }
            }
            let applied = inner.applied.clone();
            inner.put("applied", &applied)?;
        }
        Ok(out)
    }

    async fn get_snapshot_builder(&mut self) -> Self::SnapshotBuilder {
        self.clone()
    }

    async fn begin_receiving_snapshot(&mut self) -> Result<Box<Cursor<Vec<u8>>>, StorageError<NodeId>> {
        Ok(Box::new(Cursor::new(Vec::new())))
    }

    async fn install_snapshot(&mut self, meta: &SnapshotMeta<NodeId, Member>, snapshot: Box<Cursor<Vec<u8>>>) -> Result<(), StorageError<NodeId>> {
        let data = snapshot.into_inner();
        let applied: Applied = serde_json::from_slice(&data).map_err(io)?;
        let mut inner = self.0.lock().expect("store");
        inner.applied = applied.clone();
        inner.put("applied", &applied)?;
        inner.put("snapshot", &(meta.clone(), data.clone()))?;
        inner.snapshot = Some((meta.clone(), data));
        Ok(())
    }

    async fn get_current_snapshot(&mut self) -> Result<Option<Snapshot<TypeConfig>>, StorageError<NodeId>> {
        let inner = self.0.lock().expect("store");
        Ok(inner.snapshot.clone().map(|(meta, data)| Snapshot { meta, snapshot: Box::new(Cursor::new(data)) }))
    }
}

// Requests and responses are plain data.
const _: fn() = || {
    fn plain<T: Serialize + for<'de> Deserialize<'de>>() {}
    plain::<Request>();
    plain::<Response>();
};
