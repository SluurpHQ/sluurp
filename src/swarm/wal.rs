//! SQLite's WAL file, read: the transactions committed after a place in it, each page as the last of them wrote it.
//!
//! The format is SQLite's (sqlite.org/fileformat2.html#walformat): a 32-byte header, then frames of a 24-byte header
//! and a page. A frame that ends a transaction says the database's size after it. Each frame carries a checksum running
//! on from the one before, and the header's salts: a frame whose salts or checksum do not follow is not part of the
//! log (an old one, from before the WAL started over, or one half written).

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const HEADER: usize = 32;
const FRAME_HEADER: usize = 24;

/// A place in the WAL: after a transaction, with what the next frame must follow.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Place {
    pub salt: (u32, u32),
    /// Bytes from the file's start; 0 for "the start of whatever WAL is there".
    pub offset: u64,
    pub sum: (u32, u32),
}

/// What was committed after a place: each page written, as the last transaction left it, the database's size after
/// them, and the place after the last.
#[derive(Debug, Default)]
pub struct Committed {
    pub page_size: u32,
    pub pages: BTreeMap<u32, Vec<u8>>,
    pub size: u32,
    pub transactions: usize,
    pub place: Place,
}

fn sum(big: bool, data: &[u8], mut s: (u32, u32)) -> (u32, u32) {
    let word = |b: &[u8]| if big { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) };
    for pair in data.chunks_exact(8) {
        s.0 = s.0.wrapping_add(word(&pair[0..4]).wrapping_add(s.1));
        s.1 = s.1.wrapping_add(word(&pair[4..8]).wrapping_add(s.0));
    }
    s
}

fn be(b: &[u8], at: usize) -> u32 {
    u32::from_be_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

/// The transactions committed in `wal` after `from`. A WAL that started over since (other salts) is read from its
/// start. None when there is no WAL, or nothing committed after `from`.
pub fn read_after(wal: &Path, from: Place) -> std::io::Result<Option<Committed>> {
    let Ok(mut f) = std::fs::File::open(wal) else { return Ok(None) };
    let mut head = [0u8; HEADER];
    if f.read_exact(&mut head).is_err() {
        return Ok(None);
    }
    let magic = be(&head, 0);
    if magic & !1 != 0x377f0682 {
        return Ok(None);
    }
    let big = magic & 1 == 1;
    let page_size = match be(&head, 8) {
        1 => 65536,
        n => n,
    };
    let salt = (be(&head, 16), be(&head, 20));
    if sum(big, &head[..24], (0, 0)) != (be(&head, 24), be(&head, 28)) {
        return Ok(None);
    }
    let (offset, mut running) = if from.offset > 0 && from.salt == salt { (from.offset, from.sum) } else { (HEADER as u64, (be(&head, 24), be(&head, 28))) };
    f.seek(SeekFrom::Start(offset))?;
    let mut rest = Vec::new();
    f.read_to_end(&mut rest)?;
    let frame = FRAME_HEADER + page_size as usize;
    let mut out = Committed { page_size, place: from, ..Default::default() };
    let mut open: Vec<(u32, &[u8])> = Vec::new();
    for at in (0..rest.len()).step_by(frame) {
        let Some(fr) = rest.get(at..at + frame) else { break };
        if (be(fr, 8), be(fr, 12)) != salt {
            break;
        }
        let s = sum(big, &fr[FRAME_HEADER..], sum(big, &fr[..8], running));
        if s != (be(fr, 16), be(fr, 20)) {
            break;
        }
        running = s;
        open.push((be(fr, 0), &fr[FRAME_HEADER..]));
        let size = be(fr, 4);
        if size > 0 {
            for (pgno, data) in open.drain(..) {
                out.pages.insert(pgno, data.to_vec());
            }
            out.size = size;
            out.transactions += 1;
            out.place = Place { salt, offset: offset + (at + frame) as u64, sum: running };
        }
    }
    Ok((out.transactions > 0).then_some(out))
}

/// The place at the end of what `wal` holds committed now: where reading starts once what is there is had already.
pub fn end(wal: &Path) -> std::io::Result<Place> {
    Ok(read_after(wal, Place::default())?.map(|c| c.place).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_transactions_after_a_place_are_read_with_their_last_pages() {
        let dir = std::env::temp_dir().join(format!("sluurp-wal-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("t.db");
        let wal = dir.join("t.db-wal");
        let _ = std::fs::remove_file(&db);
        let _ = std::fs::remove_file(&wal);
        let c = rusqlite::Connection::open(&db).unwrap();
        c.execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; CREATE TABLE t (x TEXT);").unwrap();
        let first = read_after(&wal, Place::default()).unwrap().unwrap();
        assert_eq!(first.transactions, 1);
        assert_eq!(first.page_size, 4096);
        assert!(first.pages.contains_key(&1));

        c.execute("INSERT INTO t VALUES ('a')", []).unwrap();
        c.execute("INSERT INTO t VALUES ('b')", []).unwrap();
        let next = read_after(&wal, first.place).unwrap().unwrap();
        assert_eq!(next.transactions, 2);
        assert_eq!(next.size, 2);
        // Page 2 as the second insert left it: both rows.
        let page = &next.pages[&2];
        assert!(page.windows(1).any(|w| w == b"a") && page.windows(1).any(|w| w == b"b"));
        assert!(read_after(&wal, next.place).unwrap().is_none());
        assert_eq!(end(&wal).unwrap(), next.place);

        // Started over after a checkpoint: read from its new start.
        c.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);").unwrap();
        c.execute("INSERT INTO t VALUES ('c')", []).unwrap();
        let after = read_after(&wal, next.place).unwrap().unwrap();
        assert_eq!(after.transactions, 1);
        assert_ne!(after.place.salt, next.place.salt);
        drop(c);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
