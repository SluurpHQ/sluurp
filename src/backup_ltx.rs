//! Backups that keep only what changed, as LTX files (`ltx`): one per project per backup, each the pages that changed
//! since the project's backup before it, with the database's checksum before and after.
//!
//! Each backup of a project writes:
//!
//! - `<backup>/<project>.ltx`: the first backup's is a snapshot (every page); later ones hold the pages that differ from
//!   the backup before, and start where it ended (its checksum), so a chain that does not hold together is said.
//! - `<backup>/<project>.sums`: each page's checksum, what the next backup is compared to without reading the chain.
//!
//! A backup restores by its chain: the snapshot it goes back to and every file since, compacted (each page as the last
//! file has it) and checked against the checksum the last one says. Deleting a backup compacts it into the next one of
//! the same project first, so the chain still holds; squashing backups is deleting the older ones.

use crate::error::{Error, Result};
use crate::ltx;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

fn io(what: &str, path: &Path, e: impl std::fmt::Display) -> Error {
    Error::Other(anyhow::anyhow!("{what} {}: {e}", path.display()))
}

pub fn ltx_path(root: &Path, backup: &str, project: &str) -> PathBuf {
    root.join(backup).join(format!("{project}.ltx"))
}

pub fn sums_path(root: &Path, backup: &str, project: &str) -> PathBuf {
    root.join(backup).join(format!("{project}.sums"))
}

/// A file's name made durable: after a rename, the folder holding it is flushed too, or a power cut can
/// leave the old name (or none). Windows has no folder to flush; its renames are durable already.
pub fn sync_dir(path: &Path) {
    #[cfg(unix)]
    if let Some(dir) = path.parent()
        && let Ok(d) = std::fs::File::open(dir)
    {
        let _ = d.sync_all();
    }
    #[cfg(not(unix))]
    let _ = path;
}

/// Written aside, flushed to disk, then named: a file is whole or not there, power cut or not.
pub fn write_whole(path: &Path, bytes: &[u8]) -> Result<()> {
    let mut part = path.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    {
        let mut f = std::fs::File::create(&part).map_err(|e| io("writing", &part, e))?;
        f.write_all(bytes).and_then(|_| f.sync_all()).map_err(|e| io("writing", &part, e))?;
    }
    std::fs::rename(&part, path).map_err(|e| io("writing", path, e))?;
    sync_dir(path);
    Ok(())
}

// ------------------------------------------------------------------ page checksums

/// Each page's checksum in one backup (0 for the lock page): the database as it was, page by page.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Sums {
    pub page_size: u32,
    pub pages: Vec<u64>,
}

const SUMS_MAGIC: &[u8; 8] = b"SLSUMS01";

impl Sums {
    /// The database's size, as restoring it makes it.
    pub fn bytes(&self) -> u64 {
        self.pages.len() as u64 * self.page_size as u64
    }

    /// The whole database's checksum, as LTX has it.
    pub fn checksum(&self) -> u64 {
        let mut sum = 0;
        for &p in self.pages.iter().filter(|&&p| p != 0) {
            sum = ltx::CHECKSUM_FLAG | (sum ^ p);
        }
        sum
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut raw = Vec::with_capacity(16 + self.pages.len() * 8);
        raw.extend_from_slice(SUMS_MAGIC);
        raw.extend_from_slice(&self.page_size.to_le_bytes());
        raw.extend_from_slice(&(self.pages.len() as u32).to_le_bytes());
        for p in &self.pages {
            raw.extend_from_slice(&p.to_le_bytes());
        }
        let mut z = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
        z.write_all(&raw).expect("in memory");
        z.finish().expect("in memory")
    }

    /// From a `.sums` file's bytes; `what` names it in an error.
    pub fn parse(packed: &[u8], what: &str) -> Result<Sums> {
        let bad = || Error::Other(anyhow::anyhow!("{what} is not a backup's page checksums (damaged?)"));
        let mut raw = Vec::new();
        flate2::read::DeflateDecoder::new(packed).read_to_end(&mut raw).map_err(|_| bad())?;
        if raw.len() < 16 || &raw[..8] != SUMS_MAGIC {
            return Err(bad());
        }
        let page_size = u32::from_le_bytes(raw[8..12].try_into().unwrap());
        let n = u32::from_le_bytes(raw[12..16].try_into().unwrap()) as usize;
        if raw.len() != 16 + n * 8 {
            return Err(bad());
        }
        let pages = raw[16..].chunks_exact(8).map(|c| u64::from_le_bytes(c.try_into().unwrap())).collect();
        Ok(Sums { page_size, pages })
    }

    pub fn read(path: &Path) -> Result<Sums> {
        let packed = std::fs::read(path).map_err(|e| io("reading", path, e))?;
        Sums::parse(&packed, &path.display().to_string())
    }
}

// ------------------------------------------------------------------ backups in time

/// Where a backup's name puts it in time: when (up to the `Z`), then the number a second backup of
/// the same instant was given (`…Z-2-manual`), which sorting the names alone would put first.
pub fn order(name: &str) -> (&str, u32) {
    match name.find('Z') {
        Some(z) => {
            let n = name[z + 1..].trim_start_matches('-').split_once('-').and_then(|(n, _)| n.parse().ok()).unwrap_or(1);
            (&name[..=z], n)
        }
        None => (name, 1),
    }
}

/// The backups under `root`, oldest first.
pub fn backups(root: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| e.file_name().to_str().map(String::from))
        .filter(|n| !n.starts_with('_'))
        .collect();
    names.sort_by(|a, b| order(a).cmp(&order(b)));
    names
}

/// An LTX file's header and trailer only: where it starts and ends.
pub fn ends(path: &Path) -> Result<(ltx::Header, ltx::Trailer)> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::fs::File::open(path).map_err(|e| io("reading", path, e))?;
    let mut head = [0u8; ltx::HEADER_SIZE];
    f.read_exact(&mut head).map_err(|e| io("reading", path, e))?;
    let header = ltx::Header::from_bytes(&head).map_err(|e| io("reading", path, e))?;
    let mut tail = [0u8; ltx::TRAILER_SIZE];
    f.seek(SeekFrom::End(-(ltx::TRAILER_SIZE as i64))).and_then(|_| f.read_exact(&mut tail)).map_err(|e| io("reading", path, e))?;
    let trailer = ltx::Trailer { post_apply_checksum: u64::from_be_bytes(tail[0..8].try_into().unwrap()), file_checksum: u64::from_be_bytes(tail[8..16].try_into().unwrap()) };
    Ok((header, trailer))
}

/// The newest backup before `backup` that has `project`: its name.
fn before(root: &Path, backup: &str, project: &str) -> Option<String> {
    backups(root).into_iter().filter(|n| order(n) < order(backup)).rev().find(|n| ltx_path(root, n, project).is_file())
}

/// The oldest backup after `backup` that has `project`: its name.
fn after(root: &Path, backup: &str, project: &str) -> Option<String> {
    backups(root).into_iter().filter(|n| order(n) > order(backup)).find(|n| ltx_path(root, n, project).is_file())
}

// ------------------------------------------------------------------ taking

/// One project's backup being written: pages given in order, the changed ones kept for the file.
pub struct Writer {
    root: PathBuf,
    backup: String,
    project: String,
    /// The backup before: its pages' checksums, and where its file ended.
    previous: Option<(Sums, ltx::Pos)>,
    sums: Sums,
    pages: std::collections::BTreeMap<u32, Vec<u8>>,
}

/// What one backup of a project took.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Written {
    pub pages: usize,
    pub new_pages: usize,
    /// The database's size.
    pub bytes: u64,
    /// What this backup's file takes on disk: only what changed.
    pub stored: u64,
}

impl Writer {
    pub fn new(root: &Path, backup: &str, project: &str) -> Result<Self> {
        let dir = root.join(backup);
        std::fs::create_dir_all(&dir).map_err(|e| io("creating", &dir, e))?;
        let previous = before(root, backup, project).and_then(|name| {
            let sums = Sums::read(&sums_path(root, &name, project)).ok()?;
            let (h, t) = ends(&ltx_path(root, &name, project)).ok()?;
            Some((sums, ltx::post_apply_pos(&h, &t)))
        });
        Ok(Writer { root: root.to_path_buf(), backup: backup.to_string(), project: project.to_string(), previous, sums: Sums::default(), pages: Default::default() })
    }

    /// Page `number` (from 1, in order) of the database.
    pub fn page(&mut self, number: u32, data: &[u8]) -> Result<()> {
        if number as usize != self.sums.pages.len() + 1 {
            return Err(Error::Other(anyhow::anyhow!("page {number} came where {} was due", self.sums.pages.len() + 1)));
        }
        if number == 1 {
            self.sums.page_size = data.len() as u32;
            // Another page size: nothing to compare with, the whole database is written.
            if self.previous.as_ref().is_some_and(|(s, _)| s.page_size != self.sums.page_size) {
                self.previous = None;
            }
        }
        let lock = ltx::lock_pgno(self.sums.page_size);
        let sum = if number == lock { 0 } else { ltx::checksum_page(number, data) };
        self.sums.pages.push(sum);
        let same = self.previous.as_ref().and_then(|(s, _)| s.pages.get(number as usize - 1)).is_some_and(|&p| p == sum);
        if number != lock && !same {
            self.pages.insert(number, data.to_vec());
        }
        Ok(())
    }

    /// The file written whole first, then the checksums that say the backup has the project.
    pub fn finish(self, page_size: u32) -> Result<Written> {
        if !self.sums.pages.is_empty() && self.sums.page_size != page_size {
            return Err(Error::Other(anyhow::anyhow!("pages of {} bytes where the database has {page_size}", self.sums.page_size)));
        }
        let sums = Sums { page_size, pages: self.sums.pages };
        let commit = sums.pages.len() as u32;
        let post = sums.checksum();
        let bytes = match &self.previous {
            Some((_, pos)) => ltx::encode(page_size, commit, *pos, pos.txid + 1, now_ms(), &self.pages, post).map_err(|e| Error::Other(anyhow::anyhow!("{e}")))?.0,
            None => {
                let header = ltx::Header { page_size, commit, min_txid: 1, max_txid: 1, timestamp: now_ms(), ..Default::default() };
                let mut enc = ltx::Encoder::new(Vec::new(), header).map_err(|e| Error::Other(anyhow::anyhow!("{e}")))?;
                for (pgno, data) in &self.pages {
                    enc.page(*pgno, data).map_err(|e| Error::Other(anyhow::anyhow!("{e}")))?;
                }
                enc.finish(post).map_err(|e| Error::Other(anyhow::anyhow!("{e}")))?.1
            }
        };
        write_whole(&ltx_path(&self.root, &self.backup, &self.project), &bytes)?;
        write_whole(&sums_path(&self.root, &self.backup, &self.project), &sums.to_bytes())?;
        Ok(Written { pages: sums.pages.len(), new_pages: self.pages.len(), bytes: sums.bytes(), stored: bytes.len() as u64 })
    }
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

// ------------------------------------------------------------------ reading back

/// A project's files from the snapshot backup `backup` goes back to, up to it, oldest first, read and checked: each
/// one the newest earlier file ends where it starts.
pub fn chain(root: &Path, backup: &str, project: &str) -> Result<Vec<ltx::File>> {
    let read = |name: &str| -> Result<ltx::File> {
        let path = ltx_path(root, name, project);
        let bytes = std::fs::read(&path).map_err(|e| io("reading", &path, e))?;
        ltx::decode_bytes(&bytes).map_err(|e| io("reading", &path, format!("{e} (damaged?)")))
    };
    if !ltx_path(root, backup, project).is_file() {
        return Err(Error::NotFound(format!("{project} in backup {backup}")));
    }
    let mut earlier: Vec<String> = backups(root).into_iter().filter(|n| order(n) < order(backup) && ltx_path(root, n, project).is_file()).collect();
    let mut files = vec![read(backup)?];
    while !files.last().expect("one at least").header.is_snapshot() {
        let wanted = files.last().expect("one at least").header.pre_apply_checksum;
        let mut found = None;
        while let Some(name) = earlier.pop() {
            let (_, t) = ends(&ltx_path(root, &name, project))?;
            if t.post_apply_checksum == wanted {
                found = Some(name);
                break;
            }
        }
        let Some(name) = found else {
            return Err(Error::Other(anyhow::anyhow!("{project} in backup {backup} goes back to a backup that is gone or damaged")));
        };
        files.push(read(&name)?);
    }
    files.reverse();
    Ok(files)
}

/// Every page of a project as backup `backup` has it, from its files or a whole database kept from before them, and
/// each page's checksum.
pub fn whole(root: &Path, backup: &str, project: &str) -> Result<(Sums, std::collections::BTreeMap<u32, Vec<u8>>)> {
    let db = root.join(backup).join(format!("{project}.db"));
    if db.is_file() {
        let bytes = std::fs::read(&db).map_err(|e| io("reading", &db, e))?;
        let page_size = match bytes.get(16..18).map(|b| u16::from_be_bytes([b[0], b[1]])) {
            Some(1) => 65_536,
            Some(n) if n >= 512 => n as u32,
            _ => return Err(Error::Other(anyhow::anyhow!("{} is not a database", db.display()))),
        };
        let lock = ltx::lock_pgno(page_size);
        let mut sums = Sums { page_size, pages: Vec::new() };
        let mut pages = std::collections::BTreeMap::new();
        for (i, page) in bytes.chunks_exact(page_size as usize).enumerate() {
            let pgno = i as u32 + 1;
            if pgno == lock {
                sums.pages.push(0);
            } else {
                sums.pages.push(ltx::checksum_page(pgno, page));
                pages.insert(pgno, page.to_vec());
            }
        }
        return Ok((sums, pages));
    }
    let file = state(root, backup, project)?;
    let lock = ltx::lock_pgno(file.header.page_size);
    let mut sums = Sums { page_size: file.header.page_size, pages: vec![0; file.header.commit as usize] };
    let mut pages = std::collections::BTreeMap::new();
    for (pgno, data) in file.pages {
        if pgno <= file.header.commit && pgno != lock {
            sums.pages[pgno as usize - 1] = ltx::checksum_page(pgno, &data);
            pages.insert(pgno, data);
        }
    }
    Ok((sums, pages))
}

/// A project as backup `backup` has it: one snapshot file, its chain compacted.
pub fn state(root: &Path, backup: &str, project: &str) -> Result<ltx::File> {
    let mut files = chain(root, backup, project)?;
    if files.len() == 1 {
        return Ok(files.remove(0));
    }
    let bytes = ltx::compact(&files).map_err(|e| Error::Other(anyhow::anyhow!("{project} in backup {backup}: {e}")))?;
    ltx::decode_bytes(&bytes).map_err(|e| Error::Other(anyhow::anyhow!("{project} in backup {backup}: {e}")))
}

/// A project's database as backup `backup` has it, written whole to `out`, its checksum checked.
pub fn assemble(root: &Path, backup: &str, project: &str, out: &Path) -> Result<u64> {
    let file = state(root, backup, project)?;
    let mut part = out.as_os_str().to_owned();
    part.push(".part");
    let part = PathBuf::from(part);
    let written = (|| -> Result<()> {
        let mut f = std::fs::OpenOptions::new().read(true).write(true).create(true).truncate(true).open(&part).map_err(|e| io("creating", &part, e))?;
        ltx::apply(&mut f, &file, 0, |f, len| f.set_len(len)).map_err(|e| io("restoring", &part, format!("{e} (damaged?)")))?;
        f.sync_all().map_err(|e| io("writing", &part, e))
    })();
    if let Err(e) = written {
        let _ = std::fs::remove_file(&part);
        return Err(e);
    }
    std::fs::rename(&part, out).map_err(|e| io("writing", out, e))?;
    sync_dir(out);
    Ok(file.header.commit as u64 * file.header.page_size as u64)
}

/// A backup just taken read back: its file whole, following on from the one before, and ending where its page
/// checksums say. A backup that did not reach the disk whole is known then, not on the day it is needed.
pub fn verify(root: &Path, backup: &str, project: &str) -> Result<()> {
    let path = ltx_path(root, backup, project);
    let bytes = std::fs::read(&path).map_err(|e| io("reading", &path, e))?;
    let file = ltx::decode_bytes(&bytes).map_err(|e| io("reading", &path, format!("{e} (did not read back as written)")))?;
    let sums = Sums::read(&sums_path(root, backup, project))?;
    if sums.checksum() != file.trailer.post_apply_checksum {
        return Err(Error::Other(anyhow::anyhow!("{project} in backup {backup}: its pages and its checksums disagree")));
    }
    if !file.header.is_snapshot() {
        let name = before(root, backup, project).ok_or_else(|| Error::Other(anyhow::anyhow!("{project} in backup {backup} follows on from a backup that is gone")))?;
        let (_, t) = ends(&ltx_path(root, &name, project))?;
        if t.post_apply_checksum != file.header.pre_apply_checksum {
            return Err(Error::Other(anyhow::anyhow!("{project} in backup {backup} does not follow on from {name}")));
        }
    }
    Ok(())
}

// ------------------------------------------------------------------ deleting

/// Backup `backup` removed. Where a later backup of a project follows on from it, the two files are compacted into
/// the later one first (each page as the later has it), so it follows on from what this one did. Answers the files
/// changed (to send to a swarm) and the ones removed.
pub fn delete(root: &Path, backup: &str) -> Result<(Vec<PathBuf>, Vec<PathBuf>)> {
    let dir = root.join(backup);
    let mut changed = Vec::new();
    let projects: Vec<String> = std::fs::read_dir(&dir)
        .map_err(|e| io("reading", &dir, e))?
        .flatten()
        .filter_map(|e| e.file_name().to_str().and_then(|f| f.strip_suffix(".ltx")).map(String::from))
        .collect();
    for project in projects {
        let Some(next) = after(root, backup, &project) else { continue };
        let to = ltx_path(root, &next, &project);
        let from = ltx_path(root, backup, &project);
        let (h, _) = ends(&to)?;
        let (_, t) = ends(&from)?;
        if h.is_snapshot() || h.pre_apply_checksum != t.post_apply_checksum {
            continue;
        }
        let read = |p: &Path| -> Result<ltx::File> {
            let bytes = std::fs::read(p).map_err(|e| io("reading", p, e))?;
            ltx::decode_bytes(&bytes).map_err(|e| io("reading", p, e))
        };
        let merged = ltx::compact(&[read(&from)?, read(&to)?]).map_err(|e| Error::Other(anyhow::anyhow!("folding {backup} into {next}: {e}")))?;
        write_whole(&to, &merged)?;
        changed.push(to);
    }
    let removed: Vec<PathBuf> = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    std::fs::remove_dir_all(&dir).map_err(|e| io("removing", &dir, e))?;
    Ok((changed, removed))
}

/// Files of the backups kept as page packs before LTX (`.index`, `.pack`): removed, and a backup left with nothing
/// with them. Answers whether anything was.
pub fn forget_packs(dir: &Path) -> bool {
    let mut any = false;
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let p = e.path();
        if matches!(p.extension().and_then(|x| x.to_str()), Some("index" | "pack")) {
            any |= std::fs::remove_file(&p).is_ok();
        }
    }
    if any && std::fs::read_dir(dir).map(|mut d| d.next().is_none()).unwrap_or(false) {
        let _ = std::fs::remove_dir(dir);
    }
    any
}

/// Taking a backup and deleting one never overlap: a delete rewrites files a backup being taken may follow on from.
/// Several backups at once are fine; a delete waits for them, and they for it.
static GATE: std::sync::Mutex<(usize, bool)> = std::sync::Mutex::new((0, false));

/// Held while a backup is taken.
pub struct Taking;

impl Taking {
    pub async fn begin() -> Taking {
        loop {
            {
                let mut gate = GATE.lock().expect("backup gate");
                if !gate.1 {
                    gate.0 += 1;
                    return Taking;
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(20)).await;
        }
    }
}

impl Drop for Taking {
    fn drop(&mut self) {
        GATE.lock().expect("backup gate").0 -= 1;
    }
}

/// Held while a backup is deleted.
pub struct Deleting;

impl Deleting {
    pub fn begin() -> Deleting {
        loop {
            {
                let mut gate = GATE.lock().expect("backup gate");
                if gate.0 == 0 && !gate.1 {
                    gate.1 = true;
                    return Deleting;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}

impl Drop for Deleting {
    fn drop(&mut self) {
        GATE.lock().expect("backup gate").1 = false;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn db(pages: &[u8]) -> Vec<Vec<u8>> {
        pages.iter().map(|&b| vec![b; 4096]).collect()
    }

    fn take(root: &Path, name: &str, pages: &[Vec<u8>]) -> Written {
        let mut w = Writer::new(root, name, "p").unwrap();
        for (i, p) in pages.iter().enumerate() {
            w.page(i as u32 + 1, p).unwrap();
        }
        let done = w.finish(4096).unwrap();
        verify(root, name, "p").unwrap();
        done
    }

    fn restored(root: &Path, name: &str) -> Vec<u8> {
        let out = root.join(format!("{name}.out"));
        assemble(root, name, "p", &out).unwrap();
        std::fs::read(out).unwrap()
    }

    #[test]
    fn backups_keep_what_changed_restore_whole_and_fold_into_the_next_when_deleted() {
        let root = std::env::temp_dir().join(format!("sluurp-backup-ltx-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (a, b, c) = (db(&[1, 2, 3]), db(&[1, 9, 3, 4]), db(&[1, 9]));
        let first = take(&root, "2026-10-01T00-00-00Z-manual", &a);
        assert_eq!((first.pages, first.new_pages), (3, 3));
        let second = take(&root, "2026-10-02T00-00-00Z-manual", &b);
        assert_eq!((second.pages, second.new_pages), (4, 2), "page 2 changed, page 4 new");
        let third = take(&root, "2026-10-03T00-00-00Z-manual", &c);
        assert_eq!((third.pages, third.new_pages), (2, 0), "only shorter");

        assert_eq!(restored(&root, "2026-10-01T00-00-00Z-manual"), a.concat());
        assert_eq!(restored(&root, "2026-10-02T00-00-00Z-manual"), b.concat());
        assert_eq!(restored(&root, "2026-10-03T00-00-00Z-manual"), c.concat());

        // The first goes: the second takes its pages and becomes the snapshot; every later one restores as before.
        delete(&root, "2026-10-01T00-00-00Z-manual").unwrap();
        assert!(ends(&ltx_path(&root, "2026-10-02T00-00-00Z-manual", "p")).unwrap().0.is_snapshot());
        assert_eq!(restored(&root, "2026-10-02T00-00-00Z-manual"), b.concat());
        assert_eq!(restored(&root, "2026-10-03T00-00-00Z-manual"), c.concat());
        // One in the middle: the next follows on from what it did.
        delete(&root, "2026-10-02T00-00-00Z-manual").unwrap();
        assert_eq!(restored(&root, "2026-10-03T00-00-00Z-manual"), c.concat());
        // The next backup still compares with the newest.
        let fourth = take(&root, "2026-10-04T00-00-00Z-manual", &db(&[1, 9, 7]));
        assert_eq!(fourth.new_pages, 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_damaged_file_is_said() {
        let root = std::env::temp_dir().join(format!("sluurp-backup-ltx-bad-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        take(&root, "2026-10-01T00-00-00Z-manual", &db(&[1, 2]));
        let path = ltx_path(&root, "2026-10-01T00-00-00Z-manual", "p");
        let mut bytes = std::fs::read(&path).unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xff;
        std::fs::write(&path, bytes).unwrap();
        assert!(verify(&root, "2026-10-01T00-00-00Z-manual", "p").is_err());
        assert!(assemble(&root, "2026-10-01T00-00-00Z-manual", "p", &root.join("out")).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}
