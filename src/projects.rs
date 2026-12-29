//! Projects are the unit of tenancy — and, later, of sharding.
//!
//! Each project is a separate database file with its own collections. Nothing
//! in the query path can span two of them, which is what keeps the eventual
//! multi-node story a routing problem instead of a distributed-join problem:
//! moving a project between nodes is moving a file and updating a map.

use crate::error::{Error, Result};
use crate::schema::validate_ident;
use crate::storage::{Storage, sqlite::SqliteStore};
use crate::sys::Sys;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use tokio::sync::RwLock;

pub const DEFAULT_PROJECT: &str = "default";

enum Backing {
    Dir(PathBuf),
    Memory,
}

pub struct Projects {
    backing: Backing,
    sys: Sys,
    open: RwLock<HashMap<String, Arc<dyn Storage>>>,
    /// Root for uploaded files, alongside the databases.
    files_root: PathBuf,
    /// Projects deleted whose files are still to be moved: gone for everyone
    /// meanwhile. Kept on disk too (`deleting.txt`), so a restart finishes it.
    deleting: Arc<std::sync::Mutex<std::collections::HashSet<String>>>,
}

/// Where deleted projects are kept, whose files are still to be moved.
const DELETING: &str = "deleting.txt";

impl Projects {
    pub fn on_disk(dir: PathBuf, sys: Sys) -> Self {
        // `SLUURP_FILES` puts uploads elsewhere: a bigger disk, or a volume
        // of their own.
        crate::webapi::set_disk_root(
            std::env::var_os("SLUURP_DISK").filter(|v| !v.is_empty()).map(PathBuf::from).unwrap_or_else(|| dir.join("disk")),
        );
        let files_root = std::env::var_os("SLUURP_FILES")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| dir.join("storage"));
        let projects = Projects {
            backing: Backing::Dir(dir.clone()),
            sys,
            open: RwLock::new(HashMap::new()),
            files_root,
            deleting: Default::default(),
        };
        // Deletions a stopped server left unfinished: nothing has them open yet.
        let left: Vec<String> = std::fs::read_to_string(dir.join(DELETING))
            .unwrap_or_default()
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .map(str::to_string)
            .collect();
        for id in left {
            projects.deleting.lock().expect("deleting").insert(id.clone());
            let _ = projects.put_away(&id);
        }
        projects
    }

    pub fn in_memory(sys: Sys) -> Self {
        // In-memory projects still need somewhere for uploads to live.
        //
        // This must NOT come from `sys.ids`: a deterministic id generator
        // hands every instance the same value, so parallel tests would end up
        // sharing one upload directory and overwriting each other.
        static INSTANCE: AtomicU64 = AtomicU64::new(0);
        let unique = format!(
            "{}-{}",
            std::process::id(),
            INSTANCE.fetch_add(1, Ordering::Relaxed)
        );
        let files_root = std::env::temp_dir().join("sluurp-files").join(unique);
        Projects {
            backing: Backing::Memory,
            sys,
            open: RwLock::new(HashMap::new()),
            files_root,
            deleting: Default::default(),
        }
    }

    /// Where production bundles are kept (see `bundle`); none in memory.
    pub fn bundles_dir(&self) -> Option<PathBuf> {
        match &self.backing {
            Backing::Dir(dir) => Some(dir.join("bundles")),
            Backing::Memory => None,
        }
    }

    /// Where snapshots are written.
    /// Where request logs past the database's week are kept, a gzipped
    /// file a day (see `log_archive`).
    pub fn logs_dir(&self) -> PathBuf {
        match &self.backing {
            Backing::Dir(dir) => dir.join("logs"),
            Backing::Memory => self.files_root.join("logs"),
        }
    }

    pub fn snapshots_dir(&self) -> PathBuf {
        match &self.backing {
            Backing::Dir(dir) => dir.join("snapshots"),
            Backing::Memory => self.files_root.join("snapshots"),
        }
    }

    /// Where uploads for one project live. Project ids are validated before
    /// they reach here, so this cannot escape the root.
    pub fn files_dir(&self, project: &str) -> PathBuf {
        self.files_root.join(project)
    }

    /// Where every project's uploads live.
    pub fn files_root(&self) -> &std::path::Path {
        &self.files_root
    }

    pub fn validate_id(id: &str) -> Result<()> {
        validate_ident("project", id)
    }

    /// The control-plane project: bundles, channels and deployment history.
    ///
    /// Its name is reserved rather than validated, which is what keeps a user
    /// project from ever colliding with it.
    pub async fn control(&self) -> Result<Arc<dyn Storage>> {
        self.open_unchecked(crate::bundles::CONTROL_PROJECT).await
    }

    /// Each project open now migrated: what a swarm's node does as it starts writing, its followers' copies being its.
    pub async fn migrate_open(&self) {
        let open: Vec<(String, Arc<dyn Storage>)> = self.open.read().await.iter().map(|(id, s)| (id.clone(), s.clone())).collect();
        for (id, store) in open {
            if let Err(e) = store.migrate().await {
                tracing::error!(project = %id, "migrating: {e}");
            }
        }
    }

    /// Open a project, creating and migrating it on first touch.
    pub async fn get(&self, id: &str) -> Result<Arc<dyn Storage>> {
        Self::validate_id(id)?;
        if self.deleting.lock().expect("deleting").contains(id) {
            return Err(Error::NotFound(format!("project {id:?}: it was deleted")));
        }
        self.open_unchecked(id).await
    }

    async fn open_unchecked(&self, id: &str) -> Result<Arc<dyn Storage>> {
        if let Some(store) = self.open.read().await.get(id) {
            return Ok(store.clone());
        }

        let mut open = self.open.write().await;
        // Re-check: another task may have opened it while we waited.
        if let Some(store) = open.get(id) {
            return Ok(store.clone());
        }

        let store: Arc<dyn Storage> = match &self.backing {
            Backing::Dir(dir) => {
                std::fs::create_dir_all(dir).map_err(|e| {
                    Error::Other(anyhow::anyhow!("creating {}: {e}", dir.display()))
                })?;
                let path = dir.join(format!("{id}.db"));
                tracing::info!(project = id, path = %path.display(), "opening project");
                Arc::new(SqliteStore::open(&path, self.sys.clone())?)
            }
            Backing::Memory => Arc::new(SqliteStore::open_in_memory(self.sys.clone())?),
        };
        store.migrate().await?;
        open.insert(id.to_string(), store.clone());
        Ok(store)
    }

    /// Take a project away. It's gone at once: no longer listed, and it
    /// can't be opened. Its database and uploaded files are moved to
    /// `snapshots/deleted/<id>-<when>/`, where they can be put back by hand:
    /// now if nothing holds them open, or as soon as nothing does (Windows
    /// won't move an open file, and a project's jobs and agents keep theirs),
    /// and at the latest when the server next starts. The default project
    /// stays. Answers where they go, and whether they're there yet.
    pub async fn remove(&self, id: &str) -> Result<(PathBuf, bool)> {
        Self::validate_id(id)?;
        if id == DEFAULT_PROJECT || id.starts_with('_') {
            return Err(Error::bad(format!("the {id} project can't be deleted")));
        }
        let Backing::Dir(dir) = &self.backing else {
            self.open.write().await.remove(id);
            return Ok((PathBuf::new(), true));
        };
        if !dir.join(format!("{id}.db")).exists() && !self.open.read().await.contains_key(id) {
            return Err(Error::NotFound(format!("project {id:?}")));
        }
        self.deleting.lock().expect("deleting").insert(id.to_string());
        self.remember_deleting(dir);
        // Closed here; other holders let go as they finish.
        drop(self.open.write().await.remove(id));
        if let Ok(to) = self.put_away(id) {
            return Ok((to, true));
        }
        // Tried again for a minute, as what held it lets go.
        let (dir, id_owned, deleting) = (dir.clone(), id.to_string(), self.deleting.clone());
        let files = self.files_dir(id);
        let snapshots = self.snapshots_dir();
        let stamp = self.sys.clock.now();
        tokio::spawn(async move {
            for _ in 0..30 {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                if put_away_at(&dir, &snapshots, &files, &id_owned, &stamp).is_ok() {
                    deleting.lock().expect("deleting").remove(&id_owned);
                    let left: Vec<String> = deleting.lock().expect("deleting").iter().cloned().collect();
                    let _ = std::fs::write(dir.join(DELETING), left.join("\n"));
                    return;
                }
            }
            tracing::info!(project = %id_owned, "deleted project still in use; its files move when the server next starts");
        });
        Ok((self.snapshots_dir().join("deleted"), false))
    }

    fn remember_deleting(&self, dir: &std::path::Path) {
        let all: Vec<String> = self.deleting.lock().expect("deleting").iter().cloned().collect();
        let _ = std::fs::write(dir.join(DELETING), all.join("\n"));
    }

    /// Move a deleted project's files, if nothing holds them.
    fn put_away(&self, id: &str) -> Result<PathBuf> {
        let Backing::Dir(dir) = &self.backing else { return Ok(PathBuf::new()) };
        let to = put_away_at(dir, &self.snapshots_dir(), &self.files_dir(id), id, &self.sys.clock.now())?;
        self.deleting.lock().expect("deleting").remove(id);
        self.remember_deleting(dir);
        Ok(to)
    }

    /// Projects that exist on disk, plus any currently open in memory.
    pub async fn list(&self) -> Vec<String> {
        let mut names: Vec<String> = match &self.backing {
            Backing::Dir(dir) => std::fs::read_dir(dir)
                .map(|entries| {
                    entries
                        .filter_map(|e| e.ok())
                        .filter_map(|e| {
                            let name = e.file_name().to_string_lossy().into_owned();
                            name.strip_suffix(".db").map(|s| s.to_string())
                        })
                        .collect()
                })
                .unwrap_or_default(),
            Backing::Memory => Vec::new(),
        };
        // The control-plane project is infrastructure, not a tenant; a deleted one is gone.
        let deleting = self.deleting.lock().expect("deleting").clone();
        names.retain(|n| !n.starts_with('_') && !deleting.contains(n));
        for key in self.open.read().await.keys() {
            if !key.starts_with('_') && !names.contains(key) {
                names.push(key.clone());
            }
        }
        if !names.iter().any(|n| n == DEFAULT_PROJECT) {
            names.push(DEFAULT_PROJECT.to_string());
        }
        names.sort();
        names
    }
}

/// Move project `id`'s database and files from `dir` to `snapshots/deleted/<id>-<when>/`.
fn put_away_at(dir: &std::path::Path, snapshots: &std::path::Path, files: &std::path::Path, id: &str, now: &str) -> Result<PathBuf> {
    let to = snapshots.join("deleted").join(format!("{id}-{}", now.replace([':', '.'], "-")));
    std::fs::create_dir_all(&to).map_err(|e| Error::Other(e.into()))?;
    for suffix in ["", "-wal", "-shm"] {
        let from = dir.join(format!("{id}.db{suffix}"));
        if from.exists() {
            std::fs::rename(&from, to.join(format!("{id}.db{suffix}"))).map_err(|e| Error::bad(format!("still in use: {e}")))?;
        }
    }
    if files.exists() {
        let _ = std::fs::rename(files, to.join("storage"));
    }
    tracing::info!(project = id, to = %to.display(), "deleted project put away");
    Ok(to)
}
