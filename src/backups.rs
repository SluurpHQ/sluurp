//! Backups: a consistent copy of every project, in a directory of its own.
//!
//! A backup is a directory under `snapshots/` named by when it was taken and why:
//! `2026-09-21T11-30-00Z-manual`. Each project in it is an LTX file of the pages that changed since
//! its backup before (see `backup_ltx`): the first holds the whole database, the next ones what
//! changed, each starting where the one before ended. Pages are read inside one read transaction, so
//! writers go on meanwhile. A whole `<project>.db` (a restore keeps what it replaces so) works too.
//!
//! # Restoring
//!
//! Not from inside a running server: that means swapping a database out
//! from under connections using it, which works in the demo and corrupts
//! something in production. `sluurp restore <backup>` does it with the
//! server stopped (see `restore`), and refuses while one has the file open.

use crate::error::{Error, Result};
use crate::backup_ltx;
use crate::projects::Projects;
use crate::sys::Sys;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Backup {
    pub name: String,
    /// Why it was taken: `manual`, `scheduled`, or the channel a deploy was
    /// about to change.
    pub reason: String,
    /// When, from the name rather than the file system: a copied backup
    /// keeps its name and loses its times.
    pub created_at: String,
    /// The databases' size, as restoring the backup makes them.
    pub bytes: u64,
    /// What this backup takes on disk: what changed since the one before it.
    pub stored: u64,
    pub projects: Vec<String>,
}

/// A backup's name as the caller gave it, checked before it becomes a path.
pub fn checked(name: &str) -> Result<&str> {
    let fine = !name.is_empty()
        && name.len() <= 100
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | 'T' | 'Z'));
    if fine {
        Ok(name)
    } else {
        Err(Error::NotFound(format!("backup {name}")))
    }
}

/// Take one now.
pub async fn take(projects: &Projects, sys: &Sys, reason: &str) -> Result<Backup> {
    let _taking = backup_ltx::Taking::begin().await;
    let (name, dir) = new_dir(projects, sys, reason);
    let _unfinished = BeingTaken::begin(&dir);
    let root = projects.snapshots_dir();
    let mut names = projects.list().await;
    names.push(crate::bundles::CONTROL_PROJECT.to_string());
    for project in &names {
        let db = if project == crate::bundles::CONTROL_PROJECT {
            projects.control().await?
        } else {
            projects.get(project).await?
        };
        let writer = std::sync::Arc::new(std::sync::Mutex::new(Some(backup_ltx::Writer::new(&root, &name, project)?)));
        let pages = writer.clone();
        let page_size = db
            .read_pages(Box::new(move |number, data| pages.lock().expect("writer").as_mut().expect("writer").page(number, data)))
            .await?;
        let writer = writer.lock().expect("writer").take().expect("writer");
        writer.finish(page_size)?;
        // Read back before it counts: a backup that did not reach the disk whole is removed, and said.
        if let Err(e) = backup_ltx::verify(&root, &name, project) {
            let _ = std::fs::remove_dir_all(&dir);
            return Err(e);
        }
    }
    // In a swarm, kept on as many nodes as files are: losing this node loses no backup.
    if let Some(node) = crate::swarm::files::node() {
        for entry in std::fs::read_dir(&dir).map_err(|e| Error::Other(anyhow::anyhow!("reading {}: {e}", dir.display())))?.flatten() {
            let file = entry.file_name().to_string_lossy().into_owned();
            let bytes = std::fs::read(entry.path()).map_err(|e| Error::Other(anyhow::anyhow!("reading {}: {e}", entry.path().display())))?;
            node.put_file(&swarm_key(&name, &file), &bytes).await.map_err(|e| Error::Other(anyhow::anyhow!("{e:#}")))?;
        }
    }
    describe(projects, &name)?.ok_or_else(|| Error::Other(anyhow::anyhow!("the backup vanished")))
}

/// The backups being written now, by folder: not whole yet, so not copied offsite yet.
static BEING_TAKEN: std::sync::Mutex<Vec<PathBuf>> = std::sync::Mutex::new(Vec::new());

struct BeingTaken(PathBuf);

impl BeingTaken {
    fn begin(dir: &Path) -> BeingTaken {
        BEING_TAKEN.lock().expect("being taken").push(dir.to_path_buf());
        BeingTaken(dir.to_path_buf())
    }
}

impl Drop for BeingTaken {
    fn drop(&mut self) {
        BEING_TAKEN.lock().expect("being taken").retain(|d| *d != self.0);
    }
}

/// Whether backup `name` in `root` is still being written.
pub fn being_taken(root: &Path, name: &str) -> bool {
    let dir = root.join(name);
    BEING_TAKEN.lock().expect("being taken").iter().any(|d| *d == dir)
}

/// Where a new backup goes, and its name: when, then why. Nothing is made
/// yet; a backup of one project (before its migrations) writes just that
/// one's file there, and is listed as any other.
pub fn new_dir(projects: &Projects, sys: &Sys, reason: &str) -> (String, PathBuf) {
    let reason: String = reason
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(40)
        .collect();
    let stamp = sys.clock.now().replace([':', '.'], "-");
    // Two in the same instant (a double click, a test's frozen clock) get a
    // number between the time and the reason, so neither overwrites the
    // other and the reason still reads last.
    // Numbered after the last one of that instant, never in a gap one deleted left: a backup follows on from the one
    // before it in time, so a new one must come last.
    let taken = std::fs::read_dir(projects.snapshots_dir())
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().to_str().map(String::from))
        .filter(|n| n.starts_with(&stamp))
        .map(|n| sequence(&n))
        .max();
    let name = match taken {
        None => format!("{stamp}-{reason}"),
        Some(n) => format!("{stamp}-{}-{reason}", n + 1),
    };
    let dir = projects.snapshots_dir().join(&name);
    (name, dir)
}

/// Every backup, newest first.
pub fn list(projects: &Projects) -> Result<Vec<Backup>> {
    let root = projects.snapshots_dir();
    let Ok(entries) = std::fs::read_dir(&root) else {
        return Ok(Vec::new());
    };
    let mut out = Vec::new();
    for entry in entries.flatten() {
        if let Some(name) = entry.file_name().to_str()
            && !name.starts_with('_')
            && let Some(backup) = describe(projects, name)?
        {
            out.push(backup);
        }
    }
    // Newest first: by when, then by the number a second backup in the same
    // instant was given, which the name alone would sort the wrong way.
    out.sort_by_key(|b| std::cmp::Reverse((b.created_at.clone(), sequence(&b.name))));
    Ok(out)
}

/// 1 for the first backup of an instant, then the number it was given.
fn sequence(name: &str) -> u32 {
    name.find('Z')
        .and_then(|z| name[z + 1..].trim_start_matches('-').split_once('-'))
        .and_then(|(n, _)| n.parse().ok())
        .unwrap_or(1)
}

fn describe(projects: &Projects, name: &str) -> Result<Option<Backup>> {
    describe_in(&projects.snapshots_dir(), name)
}

/// A backup in `root` (`snapshots/`), as `list` shows it.
pub fn describe_in(root: &Path, name: &str) -> Result<Option<Backup>> {
    let dir = root.join(checked(name)?);
    // Kept as page packs, before LTX: gone.
    if backup_ltx::forget_packs(&dir) && !dir.is_dir() {
        return Ok(None);
    }
    let Ok(files) = std::fs::read_dir(&dir) else {
        return Ok(None);
    };
    let (mut bytes, mut stored) = (0, 0);
    let mut names = Vec::new();
    for file in files.flatten() {
        let path = file.path();
        let size = file.metadata().map(|m| m.len()).unwrap_or(0);
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()).map(String::from) else { continue };
        match path.extension().and_then(|e| e.to_str()) {
            Some("db") => {
                bytes += size;
                stored += size;
                names.push(stem);
            }
            Some("sums") => {
                bytes += backup_ltx::Sums::read(&path).map(|s| s.bytes()).unwrap_or(0);
                stored += size;
                names.push(stem);
            }
            Some("ltx") => stored += size,
            _ => {}
        }
    }
    names.sort();
    names.dedup();
    // `2026-09-21T11-30-00Z-manual` -> `2026-09-21T11:30:00Z`, `manual`
    let (created, reason) = match name.find('Z') {
        Some(z) => {
            let (date, time) = name[..z].split_once('T').unwrap_or((&name[..z], ""));
            let time = time.replacen('-', ":", 2);
            let time = match time.find('-') {
                Some(i) => format!("{}.{}", &time[..i], &time[i + 1..]),
                None => time,
            };
            let reason = name[z + 1..].trim_start_matches('-');
            // Past the number a second one in the same instant was given.
            let reason = match reason.split_once('-') {
                Some((n, rest)) if n.chars().all(|c| c.is_ascii_digit()) => rest,
                _ => reason,
            };
            (format!("{date}T{time}Z"), reason.to_string())
        }
        None => (String::new(), name.to_string()),
    };
    Ok(Some(Backup {
        name: name.to_string(),
        reason,
        created_at: created,
        bytes,
        stored,
        projects: names,
    }))
}

/// A file of a backup, as the swarm keys it.
fn swarm_key(name: &str, file: &str) -> String {
    format!("_backups/{name}/{file}")
}

/// The backups the swarm keeps that this node has no copy of, fetched here, so they list and restore as
/// any other.
pub async fn fetch_from_swarm(projects: &Projects) -> Result<usize> {
    let Some(node) = crate::swarm::files::node() else { return Ok(0) };
    let mut fetched = 0;
    for key in node.store.machine().files.keys().filter(|k| k.starts_with("_backups/")) {
        let Some((name, file)) = key["_backups/".len()..].split_once('/') else { continue };
        // Kept as page packs, before LTX: gone.
        if file.ends_with(".index") || file.ends_with(".pack") {
            let _ = node.forget_file(key).await;
            continue;
        }
        let path = projects.snapshots_dir().join(checked(name)?).join(file);
        if path.exists() {
            continue;
        }
        if let Some(bytes) = node.get_file(key).await.map_err(|e| Error::Other(anyhow::anyhow!("{e:#}")))? {
            std::fs::create_dir_all(path.parent().expect("a backup's folder")).and_then(|_| std::fs::write(&path, bytes)).map_err(|e| Error::Other(anyhow::anyhow!("{e}")))?;
            fetched += 1;
        }
    }
    Ok(fetched)
}

/// One project's database as a backup has it, as a file to download: the backup's own `.db`, or,
/// put together from its pages, a file of its own outside the backups.
pub fn file(projects: &Projects, name: &str, project: &str) -> Result<PathBuf> {
    let project = checked(project)?;
    let root = projects.snapshots_dir();
    let dir = root.join(checked(name)?);
    let whole = dir.join(format!("{project}.db"));
    if whole.is_file() {
        return Ok(whole);
    }
    if !backup_ltx::ltx_path(&root, name, project).is_file() {
        return Err(Error::NotFound(format!("{project} in backup {name}")));
    }
    // A file of its own each time: two downloads of the same backup at once must not share one.
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let out = std::env::temp_dir().join(format!("sluurp-backup-{}-{n}-{name}-{project}.db", std::process::id()));
    backup_ltx::assemble(&root, name, project, &out)?;
    Ok(out)
}

pub fn delete(projects: &Projects, name: &str) -> Result<()> {
    let root = projects.snapshots_dir();
    if !root.join(checked(name)?).is_dir() {
        return Err(Error::NotFound(format!("backup {name}")));
    }
    let _deleting = backup_ltx::Deleting::begin();
    // A later backup that follows on from it takes its pages first.
    let (changed, removed) = backup_ltx::delete(&root, name)?;
    if let Some(node) = crate::swarm::files::node() {
        let key = |path: &Path| -> Option<String> {
            let file = path.file_name()?.to_str()?;
            let backup = path.parent()?.file_name()?.to_str()?;
            Some(swarm_key(backup, file))
        };
        let changed: Vec<(String, PathBuf)> = changed.iter().filter_map(|p| key(p).map(|k| (k, p.clone()))).collect();
        let removed: Vec<String> = removed.iter().filter_map(|p| key(p)).collect();
        tokio::spawn(async move {
            for (key, path) in changed {
                if let Ok(bytes) = std::fs::read(&path) {
                    let _ = node.put_file(&key, &bytes).await;
                }
            }
            // The swarm's copies go too, after the grace period, when nothing refers to them.
            for key in removed {
                let _ = node.forget_file(&key).await;
            }
        });
    }
    Ok(())
}

/// Backups `older` folded into `keep`, as squashed commits are: each removed, oldest first, its pages
/// compacted into the next. `keep` then stands alone, and restores as it did.
pub fn squash(projects: &Projects, keep: &str, older: &[String]) -> Result<Vec<String>> {
    let mut older: Vec<String> = older.iter().filter(|n| backup_ltx::order(n) < backup_ltx::order(keep)).cloned().collect();
    older.sort_by(|a, b| backup_ltx::order(a).cmp(&backup_ltx::order(b)));
    older.dedup();
    for name in older.iter() {
        delete(projects, name)?;
    }
    Ok(older)
}

/// Put a backup's projects back in `data` (one of them, with `only`), for
/// `sluurp restore`: each copied over the project's own file, and its `-wal`
/// and `-shm` taken away, so nothing older is replayed over it. `latest` is
/// the newest backup.
///
/// Refused while a server has any of the files open. In WAL mode the
/// `-shm` file lasts as long as a connection does, and the last one to close
/// removes it; so the file is opened, checkpointed and closed here, and a
/// `-shm` still there afterwards is somebody else's. What was there is kept
/// first, as a backup of its own (`…-before-restore`), so a restore can be
/// undone the same way.
pub fn restore(data: &std::path::Path, name: &str, only: Option<&str>) -> Result<Vec<String>> {
    // One node of a swarm put back alone would hold other data than the rest, and the log would go on
    // from where it believes it is.
    if crate::swarm::configured(data) {
        return Err(Error::bad(
            "this node is in a swarm: restoring it alone would make it differ from the others. Stop every node, restore one, start it on its own (sluurp cluster init), and have the others join it",
        ));
    }
    let root = data.join("snapshots");
    let name = if name == "latest" {
        let mut names: Vec<String> = std::fs::read_dir(&root)
            .map_err(|_| Error::NotFound("no backups".into()))?
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter_map(|e| e.file_name().to_str().map(String::from))
            .filter(|n| !n.ends_with("-before-restore") && !n.starts_with('_'))
            .collect();
        names.sort();
        names
            .pop()
            .ok_or_else(|| Error::NotFound("no backups".into()))?
    } else {
        checked(name)?.to_string()
    };
    let dir = root.join(&name);
    let mut projects: Vec<String> = std::fs::read_dir(&dir)
        .map_err(|_| Error::NotFound(format!("backup {name}")))?
        .flatten()
        .filter_map(|e| {
            let f = e.file_name().to_str()?.to_string();
            f.strip_suffix(".db").or_else(|| f.strip_suffix(".ltx")).map(String::from)
        })
        .filter(|p| only.is_none_or(|o| o == p))
        .collect();
    projects.sort();
    projects.dedup();
    if projects.is_empty() {
        return Err(Error::NotFound(match only {
            Some(p) => format!("{p} in backup {name}"),
            None => format!("anything in backup {name}"),
        }));
    }
    let side = |db: &std::path::Path, end: &str| {
        std::path::PathBuf::from(format!("{}{end}", db.display()))
    };
    for project in &projects {
        let target = data.join(format!("{project}.db"));
        // Writes still in the WAL (a server that stopped without checkpointing) go into the database
        // first: the copy kept before restoring has them, and nothing committed is thrown away with
        // the WAL below.
        if side(&target, "-shm").exists() || side(&target, "-wal").exists() {
            if let Ok(conn) = rusqlite::Connection::open(&target) {
                let done: rusqlite::Result<(i64, i64, i64)> = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)));
                if !matches!(done, Ok((0, _, _))) {
                    return Err(Error::bad(format!("{project}'s recent writes could not be moved out of its WAL: is a server still running?")));
                }
            }
            if side(&target, "-shm").exists() {
                return Err(Error::bad(format!(
                    "{project} is open: stop the server first"
                )));
            }
        }
    }
    let before = root.join(format!(
        "{}-before-restore",
        name.trim_end_matches("-before-restore")
    ));
    std::fs::create_dir_all(&before)
        .map_err(|e| Error::Other(anyhow::anyhow!("{}: {e}", before.display())))?;
    for project in &projects {
        let target = data.join(format!("{project}.db"));
        if target.exists() {
            std::fs::copy(&target, before.join(format!("{project}.db")))
                .map_err(|e| Error::Other(anyhow::anyhow!("keeping {}: {e}", target.display())))?;
        }
        let whole = dir.join(format!("{project}.db"));
        if whole.is_file() {
            std::fs::copy(&whole, &target)
                .map_err(|e| Error::Other(anyhow::anyhow!("restoring {}: {e}", target.display())))?;
        } else {
            backup_ltx::assemble(&root, &name, project, &target)?;
        }
        for end in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(side(&target, end));
        }
    }
    Ok(projects)
}

/// Keep the newest `keep` backups taken for `reason`, and remove the rest.
/// Backups taken for any other reason are never touched by this.
pub fn prune(projects: &Projects, reason: &str, keep: usize) -> Result<usize> {
    let mut removed = 0;
    for old in list(projects)?
        .into_iter()
        .filter(|b| b.reason == reason)
        .skip(keep)
    {
        delete(projects, &old.name)?;
        removed += 1;
    }
    Ok(removed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_second_backup_in_the_same_instant_counts_after_the_first() {
        assert_eq!(sequence("2026-09-21T11-30-00Z-scheduled"), 1);
        assert_eq!(sequence("2026-09-21T11-30-00Z-3-scheduled"), 3);
    }

    #[test]
    fn a_name_that_could_leave_the_directory_is_not_a_name() {
        assert!(checked("2026-09-21T11-30-00Z-manual").is_ok());
        for bad in ["..", "../x", "a/b", "a\\b", "", "x y", "C:"] {
            assert!(checked(bad).is_err(), "{bad}");
        }
    }
}
