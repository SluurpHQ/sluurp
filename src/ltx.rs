//! LTX, the Lite Transaction File (format version 3, as superfly/ltx writes it — Apache-2.0, ported): the SQLite
//! pages a range of transactions changed, LZ4-compressed, with the whole database's checksum before and after.
//!
//! A file is a 100-byte header, the page frames in ascending page order (each `pgno`, flags, compressed size, LZ4
//! block), a zero page header, a page index (`pgno`, offset, frame size as varints, a zero, the index size), and a
//! 16-byte trailer (the post-apply checksum, then the file checksum). Integers are big-endian.
//!
//! The database checksum is the XOR of a CRC-64 (Go's ISO table) of every page and its number, the lock page left
//! out, with the top bit set: a transaction moves it by its own pages only, and two databases with the same checksum
//! are byte for byte the same. The file checksum hashes the file as written, with each page's data decompressed.

use std::collections::BTreeMap;
use std::io::{Read, Seek, SeekFrom, Write};

use crc::{Crc, Digest, CRC_64_GO_ISO};

pub const MAGIC: &[u8; 4] = b"LTX1";
pub const HEADER_SIZE: usize = 100;
pub const PAGE_HEADER_SIZE: usize = 6;
pub const TRAILER_SIZE: usize = 16;
/// Set on every checksum: zero means none.
pub const CHECKSUM_FLAG: u64 = 1 << 63;
/// A file with no database checksums (pre- and post-apply both zero).
pub const HEADER_FLAG_NO_CHECKSUM: u32 = 1 << 1;
/// A page frame with a four-byte compressed size before its data (every frame this encoder writes).
pub const PAGE_HEADER_FLAG_SIZE: u16 = 1 << 0;
pub const MAX_PAGE_SIZE: u32 = 65536;
/// The byte SQLite locks at: the page holding it is never written.
const PENDING_BYTE: u64 = 0x4000_0000;

const CRC64: Crc<u64> = Crc::<u64>::new(&CRC_64_GO_ISO);

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Invalid(String),
    ChecksumMismatch,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        match self {
            Error::Io(e) => write!(f, "{e}"),
            Error::Invalid(m) => write!(f, "invalid LTX: {m}"),
            Error::ChecksumMismatch => write!(f, "LTX file checksum mismatch"),
        }
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Error::Io(e)
    }
}
pub type Result<T> = std::result::Result<T, Error>;
fn invalid<T>(m: impl Into<String>) -> Result<T> {
    Err(Error::Invalid(m.into()))
}

/// The page holding SQLite's lock byte, for a page size.
pub fn lock_pgno(page_size: u32) -> u32 {
    (PENDING_BYTE / page_size as u64) as u32 + 1
}

pub fn is_valid_page_size(size: u32) -> bool {
    (512..=MAX_PAGE_SIZE).contains(&size) && size.is_power_of_two()
}

/// One page's part of the database checksum.
pub fn checksum_page(pgno: u32, data: &[u8]) -> u64 {
    let mut d = CRC64.digest();
    d.update(&pgno.to_be_bytes());
    d.update(data);
    CHECKSUM_FLAG | d.finalize()
}

/// A whole database's checksum, from its pages in order (`data` a multiple of the page size).
pub fn checksum_database(data: &[u8], page_size: u32) -> u64 {
    let lock = lock_pgno(page_size);
    let mut sum = 0;
    for (i, page) in data.chunks_exact(page_size as usize).enumerate() {
        let pgno = i as u32 + 1;
        if pgno != lock {
            sum = CHECKSUM_FLAG | (sum ^ checksum_page(pgno, page));
        }
    }
    sum
}

/// A position in a database's history: the last transaction applied and the checksum after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Pos {
    pub txid: u64,
    pub checksum: u64,
}
impl std::fmt::Display for Pos {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{:016x}/{:016x}", self.txid, self.checksum)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Header {
    pub flags: u32,
    pub page_size: u32,
    /// The database's size after the file, in pages.
    pub commit: u32,
    pub min_txid: u64,
    pub max_txid: u64,
    /// Milliseconds since the Unix epoch.
    pub timestamp: i64,
    pub pre_apply_checksum: u64,
    pub wal_offset: i64,
    pub wal_size: i64,
    pub wal_salt1: u32,
    pub wal_salt2: u32,
    pub node_id: u64,
}

impl Header {
    /// A file holding the whole database (its first transaction on): every page, from 1.
    pub fn is_snapshot(&self) -> bool {
        self.min_txid == 1
    }
    pub fn no_checksum(&self) -> bool {
        self.flags & HEADER_FLAG_NO_CHECKSUM != 0
    }
    /// Where a database must be for the file to apply.
    pub fn pre_apply_pos(&self) -> Pos {
        Pos { txid: self.min_txid - 1, checksum: self.pre_apply_checksum }
    }

    pub fn validate(&self) -> Result<()> {
        if self.flags & !HEADER_FLAG_NO_CHECKSUM != 0 {
            return invalid(format!("flags 0x{:08x}", self.flags));
        }
        if !is_valid_page_size(self.page_size) {
            return invalid(format!("page size {}", self.page_size));
        }
        if self.min_txid == 0 || self.max_txid == 0 {
            return invalid("transaction ids required");
        }
        if self.min_txid > self.max_txid {
            return invalid(format!("transaction ids out of order: ({},{})", self.min_txid, self.max_txid));
        }
        if self.wal_offset < 0 || self.wal_size < 0 {
            return invalid("negative WAL offset or size");
        }
        if (self.wal_salt1 != 0 || self.wal_salt2 != 0) && self.wal_offset == 0 {
            return invalid("WAL offset required if salt exists");
        }
        if self.wal_offset == 0 && self.wal_size != 0 {
            return invalid("WAL offset required if WAL size exists");
        }
        if self.is_snapshot() || self.no_checksum() {
            if self.pre_apply_checksum != 0 {
                return invalid("pre-apply checksum must be zero on snapshots and unchecked files");
            }
        } else if self.pre_apply_checksum & CHECKSUM_FLAG == 0 {
            return invalid("pre-apply checksum required on non-snapshot files");
        }
        Ok(())
    }

    pub fn to_bytes(&self) -> [u8; HEADER_SIZE] {
        let mut b = [0u8; HEADER_SIZE];
        b[0..4].copy_from_slice(MAGIC);
        b[4..8].copy_from_slice(&self.flags.to_be_bytes());
        b[8..12].copy_from_slice(&self.page_size.to_be_bytes());
        b[12..16].copy_from_slice(&self.commit.to_be_bytes());
        b[16..24].copy_from_slice(&self.min_txid.to_be_bytes());
        b[24..32].copy_from_slice(&self.max_txid.to_be_bytes());
        b[32..40].copy_from_slice(&self.timestamp.to_be_bytes());
        b[40..48].copy_from_slice(&self.pre_apply_checksum.to_be_bytes());
        b[48..56].copy_from_slice(&self.wal_offset.to_be_bytes());
        b[56..64].copy_from_slice(&self.wal_size.to_be_bytes());
        b[64..68].copy_from_slice(&self.wal_salt1.to_be_bytes());
        b[68..72].copy_from_slice(&self.wal_salt2.to_be_bytes());
        b[72..80].copy_from_slice(&self.node_id.to_be_bytes());
        b
    }

    pub fn from_bytes(b: &[u8]) -> Result<Header> {
        if b.len() < HEADER_SIZE || &b[0..4] != MAGIC {
            return invalid("not an LTX file");
        }
        let u32_at = |i: usize| u32::from_be_bytes(b[i..i + 4].try_into().unwrap());
        let u64_at = |i: usize| u64::from_be_bytes(b[i..i + 8].try_into().unwrap());
        Ok(Header {
            flags: u32_at(4),
            page_size: u32_at(8),
            commit: u32_at(12),
            min_txid: u64_at(16),
            max_txid: u64_at(24),
            timestamp: u64_at(32) as i64,
            pre_apply_checksum: u64_at(40),
            wal_offset: u64_at(48) as i64,
            wal_size: u64_at(56) as i64,
            wal_salt1: u32_at(64),
            wal_salt2: u32_at(68),
            node_id: u64_at(72),
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Trailer {
    pub post_apply_checksum: u64,
    pub file_checksum: u64,
}

/// A position after a file: its last transaction, and the checksum it leaves.
pub fn post_apply_pos(h: &Header, t: &Trailer) -> Pos {
    Pos { txid: h.max_txid, checksum: t.post_apply_checksum }
}

fn put_uvarint(out: &mut Vec<u8>, mut v: u64) {
    while v >= 0x80 {
        out.push((v as u8) | 0x80);
        v >>= 7;
    }
    out.push(v as u8);
}

// ------------------------------------------------------------------------------------------------ encoding

/// Writes one LTX file: `header`, then pages in ascending order, then `finish` with the post-apply checksum.
pub struct Encoder<W: Write> {
    w: W,
    header: Header,
    hash: Digest<'static, u64>,
    index: Vec<(u32, u64, u64)>,
    n: u64,
    prev: u32,
}

impl<W: Write> Encoder<W> {
    pub fn new(mut w: W, header: Header) -> Result<Self> {
        header.validate()?;
        let mut hash = CRC64.digest();
        let b = header.to_bytes();
        w.write_all(&b)?;
        hash.update(&b);
        Ok(Encoder { w, header, hash, index: vec![], n: HEADER_SIZE as u64, prev: 0 })
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    fn write(&mut self, b: &[u8]) -> Result<()> {
        self.w.write_all(b)?;
        self.hash.update(b);
        self.n += b.len() as u64;
        Ok(())
    }

    pub fn page(&mut self, pgno: u32, data: &[u8]) -> Result<()> {
        let h = &self.header;
        if pgno == 0 || pgno > h.commit {
            return invalid(format!("page number {pgno} out of bounds for commit size {}", h.commit));
        }
        if data.len() != h.page_size as usize {
            return invalid(format!("page buffer of {} bytes, expecting {}", data.len(), h.page_size));
        }
        let lock = lock_pgno(h.page_size);
        if pgno == lock {
            return invalid(format!("cannot encode the lock page ({pgno})"));
        }
        if h.is_snapshot() {
            let next = if self.prev == lock - 1 { self.prev + 2 } else { self.prev + 1 };
            if pgno != next {
                return invalid(format!("snapshot pages not in sequence: {} then {pgno}", self.prev));
            }
        } else if self.prev >= pgno {
            return invalid(format!("pages out of order: {} then {pgno}", self.prev));
        }
        let offset = self.n;
        let compressed = lz4_flex::block::compress(data);
        let mut head = [0u8; PAGE_HEADER_SIZE + 4];
        head[0..4].copy_from_slice(&pgno.to_be_bytes());
        head[4..6].copy_from_slice(&PAGE_HEADER_FLAG_SIZE.to_be_bytes());
        head[6..10].copy_from_slice(&(compressed.len() as u32).to_be_bytes());
        self.write(&head)?;
        // (The compressed bytes are written, the page's own bytes hashed.)
        self.w.write_all(&compressed)?;
        self.hash.update(data);
        self.n += compressed.len() as u64;
        self.index.push((pgno, offset, self.n - offset));
        self.prev = pgno;
        Ok(())
    }

    /// The file ended: the page index and the trailer written. Answers the trailer and the writer.
    pub fn finish(mut self, post_apply_checksum: u64) -> Result<(Trailer, W)> {
        if self.header.no_checksum() {
            if post_apply_checksum != 0 {
                return invalid("post-apply checksum not allowed");
            }
        } else if post_apply_checksum & CHECKSUM_FLAG == 0 {
            return invalid("post-apply checksum required");
        }
        if self.header.commit == 0 && !self.header.no_checksum() && post_apply_checksum != CHECKSUM_FLAG {
            return invalid("post-apply checksum must be empty for a zero-length database");
        }
        self.write(&[0u8; PAGE_HEADER_SIZE])?;
        let mut index = Vec::with_capacity(self.index.len() * 6 + 9);
        for &(pgno, offset, size) in &self.index {
            put_uvarint(&mut index, pgno as u64);
            put_uvarint(&mut index, offset);
            put_uvarint(&mut index, size);
        }
        put_uvarint(&mut index, 0);
        let size = index.len() as u64;
        self.write(&index)?;
        self.write(&size.to_be_bytes())?;
        self.write(&post_apply_checksum.to_be_bytes())?;
        let file_checksum = CHECKSUM_FLAG | self.hash.clone().finalize();
        self.w.write_all(&file_checksum.to_be_bytes())?;
        self.w.flush()?;
        Ok((Trailer { post_apply_checksum, file_checksum }, self.w))
    }
}

// ------------------------------------------------------------------------------------------------ decoding

/// A whole LTX file read and checked: its header, its pages (number, data), its trailer.
#[derive(Debug, Clone)]
pub struct File {
    pub header: Header,
    pub pages: Vec<(u32, Vec<u8>)>,
    pub trailer: Trailer,
}

impl File {
    pub fn pos(&self) -> Pos {
        post_apply_pos(&self.header, &self.trailer)
    }
}

/// Reads an LTX file whole, checking its structure, its index and its file checksum (and, for a snapshot, that its
/// pages sum to its post-apply checksum).
pub fn decode<R: Read>(mut r: R) -> Result<File> {
    let mut all = vec![];
    r.read_to_end(&mut all)?;
    decode_bytes(&all)
}

pub fn decode_bytes(b: &[u8]) -> Result<File> {
    let mut hash = CRC64.digest();
    let header = Header::from_bytes(b)?;
    header.validate()?;
    hash.update(&b[..HEADER_SIZE]);
    let mut at = HEADER_SIZE;
    let take = |at: &mut usize, n: usize| -> Result<std::ops::Range<usize>> {
        if *at + n > b.len() {
            return invalid("file ends early");
        }
        let r = *at..*at + n;
        *at += n;
        Ok(r)
    };
    let mut pages = vec![];
    let mut frames: Vec<(u32, u64, u64)> = vec![];
    let mut sum = if header.no_checksum() { 0 } else { CHECKSUM_FLAG };
    let lock = lock_pgno(header.page_size);
    loop {
        let start = at;
        let ph = take(&mut at, PAGE_HEADER_SIZE)?;
        let ph = &b[ph];
        hash.update(ph);
        let pgno = u32::from_be_bytes(ph[0..4].try_into().unwrap());
        let flags = u16::from_be_bytes(ph[4..6].try_into().unwrap());
        if pgno == 0 && flags == 0 {
            break;
        }
        if pgno == 0 || flags & !PAGE_HEADER_FLAG_SIZE != 0 {
            return invalid(format!("page header (pgno {pgno}, flags 0x{flags:04x})"));
        }
        if flags & PAGE_HEADER_FLAG_SIZE == 0 {
            return invalid("page frame without a size (an older encoding, not read here)");
        }
        let sz = take(&mut at, 4)?;
        hash.update(&b[sz.clone()]);
        let size = u32::from_be_bytes(b[sz].try_into().unwrap()) as usize;
        let data = take(&mut at, size)?;
        let mut page = vec![0u8; header.page_size as usize];
        let n = lz4_flex::block::decompress_into(&b[data], &mut page).map_err(|e| Error::Invalid(format!("page {pgno}: {e}")))?;
        if n != page.len() {
            return invalid(format!("page {pgno} decompresses to {n} bytes"));
        }
        hash.update(&page);
        if header.is_snapshot() && !header.no_checksum() && pgno != lock {
            sum = CHECKSUM_FLAG | (sum ^ checksum_page(pgno, &page));
        }
        frames.push((pgno, start as u64, (at - start) as u64));
        pages.push((pgno, page));
    }
    // The index: one entry a frame, in the order and at the places they are.
    let index_start = at;
    let mut entries = vec![];
    loop {
        let pgno = read_uvarint(b, &mut at)?;
        if pgno == 0 {
            break;
        }
        let offset = read_uvarint(b, &mut at)?;
        let size = read_uvarint(b, &mut at)?;
        entries.push((pgno as u32, offset, size));
    }
    let consumed = (at - index_start) as u64;
    let sz = take(&mut at, 8)?;
    let declared = u64::from_be_bytes(b[sz].try_into().unwrap());
    hash.update(&b[index_start..at]);
    if declared != consumed {
        return invalid(format!("page index size {declared}, read {consumed}"));
    }
    if entries != frames {
        return invalid("page index does not match the page frames");
    }
    let tr = take(&mut at, TRAILER_SIZE)?;
    let tr = &b[tr];
    if at != b.len() {
        return invalid("data after the trailer");
    }
    hash.update(&tr[..8]);
    let trailer = Trailer {
        post_apply_checksum: u64::from_be_bytes(tr[0..8].try_into().unwrap()),
        file_checksum: u64::from_be_bytes(tr[8..16].try_into().unwrap()),
    };
    if CHECKSUM_FLAG | hash.finalize() != trailer.file_checksum {
        return Err(Error::ChecksumMismatch);
    }
    if header.is_snapshot() && !header.no_checksum() && trailer.post_apply_checksum != sum {
        return invalid(format!("snapshot pages sum to {sum:016x}, trailer says {:016x}", trailer.post_apply_checksum));
    }
    Ok(File { header, pages, trailer })
}

fn read_uvarint(b: &[u8], at: &mut usize) -> Result<u64> {
    let mut x = 0u64;
    for i in 0..10 {
        let Some(&byte) = b.get(*at) else { return invalid("page index ends early") };
        *at += 1;
        if byte < 0x80 {
            if i == 9 && byte > 1 {
                return invalid("varint overflows 64 bits");
            }
            return Ok(x | (byte as u64) << (7 * i));
        }
        x |= ((byte & 0x7f) as u64) << (7 * i);
    }
    invalid("varint overflows 64 bits")
}

// ------------------------------------------------------------------------------------------------ files of pages

/// One LTX file of `pages` (any order; one per page number) taking a database from `pre` to `txid`, its size after
/// `commit` pages. Answers the bytes and the position after.
pub fn encode(page_size: u32, commit: u32, pre: Pos, txid_max: u64, timestamp: i64, pages: &BTreeMap<u32, Vec<u8>>, post_apply_checksum: u64) -> Result<(Vec<u8>, Pos)> {
    let header = Header {
        page_size,
        commit,
        min_txid: pre.txid + 1,
        max_txid: txid_max,
        timestamp,
        pre_apply_checksum: if pre.txid == 0 { 0 } else { pre.checksum },
        ..Default::default()
    };
    let mut enc = Encoder::new(Vec::new(), header)?;
    for (&pgno, data) in pages {
        if pgno <= commit {
            enc.page(pgno, data)?;
        }
    }
    let (trailer, out) = enc.finish(post_apply_checksum)?;
    Ok((out, post_apply_pos(&header, &trailer)))
}

/// A snapshot: the whole database (`data`, page after page) as one file at `txid`.
pub fn snapshot(data: &[u8], page_size: u32, txid: u64, timestamp: i64) -> Result<Vec<u8>> {
    if data.len() % page_size as usize != 0 {
        return invalid("database size is not a multiple of its page size");
    }
    let commit = (data.len() / page_size as usize) as u32;
    let header = Header { page_size, commit, min_txid: 1, max_txid: txid.max(1), timestamp, ..Default::default() };
    let mut enc = Encoder::new(Vec::new(), header)?;
    let lock = lock_pgno(page_size);
    for (i, page) in data.chunks_exact(page_size as usize).enumerate() {
        let pgno = i as u32 + 1;
        if pgno != lock {
            enc.page(pgno, page)?;
        }
    }
    let sum = checksum_database(data, page_size);
    let (_, out) = enc.finish(if commit == 0 { CHECKSUM_FLAG } else { sum })?;
    Ok(out)
}

/// Several files after one another (each one's transactions following the last's) as one: each page as the latest
/// file has it, pages past the final size dropped.
pub fn compact(files: &[File]) -> Result<Vec<u8>> {
    let (Some(first), Some(last)) = (files.first(), files.last()) else { return invalid("nothing to compact") };
    for w in files.windows(2) {
        let (a, b) = (&w[0].header, &w[1].header);
        if a.page_size != b.page_size {
            return invalid(format!("page sizes differ: {} and {}", a.page_size, b.page_size));
        }
        if !(b.min_txid <= a.max_txid + 1 && b.max_txid > a.max_txid) {
            return invalid(format!("transactions not contiguous: ({},{}) then ({},{})", a.min_txid, a.max_txid, b.min_txid, b.max_txid));
        }
    }
    let header = Header {
        flags: first.header.flags & HEADER_FLAG_NO_CHECKSUM,
        page_size: first.header.page_size,
        commit: last.header.commit,
        min_txid: first.header.min_txid,
        max_txid: last.header.max_txid,
        timestamp: last.header.timestamp,
        pre_apply_checksum: first.header.pre_apply_checksum,
        ..Default::default()
    };
    let mut latest: BTreeMap<u32, &[u8]> = BTreeMap::new();
    for f in files {
        for (pgno, data) in &f.pages {
            latest.insert(*pgno, data);
        }
    }
    let mut enc = Encoder::new(Vec::new(), header)?;
    for (&pgno, data) in &latest {
        if pgno <= header.commit {
            enc.page(pgno, data)?;
        }
    }
    let (_, out) = enc.finish(last.trailer.post_apply_checksum)?;
    Ok(out)
}

// ------------------------------------------------------------------------------------------------ applying

/// A file applied to a database file (no WAL beside it): its pages written in place, the file cut to the size it
/// says. `checksum` is the database's checksum before; answers it after (checked against the file's, unless the file
/// keeps none), having first checked the database is where the file starts.
pub fn apply<F: Read + Write + Seek>(db: &mut F, file: &File, checksum: u64, set_len: impl FnOnce(&mut F, u64) -> std::io::Result<()>) -> Result<u64> {
    let h = &file.header;
    let ps = h.page_size as u64;
    if !h.is_snapshot() && !h.no_checksum() && checksum != h.pre_apply_checksum {
        return invalid(format!("database checksum {checksum:016x} is not where the file starts ({:016x})", h.pre_apply_checksum));
    }
    let size = db.seek(SeekFrom::End(0))?;
    let old_pages = (size / ps) as u32;
    let lock = lock_pgno(h.page_size);
    let mut sum = if h.is_snapshot() { 0 } else { checksum };
    let mut old = vec![0u8; ps as usize];
    let out_of_place = |sum: &mut u64, pgno: u32, db: &mut F, old: &mut Vec<u8>| -> Result<()> {
        if pgno <= old_pages && pgno != lock {
            db.seek(SeekFrom::Start((pgno as u64 - 1) * ps))?;
            db.read_exact(old)?;
            *sum = CHECKSUM_FLAG | (*sum ^ checksum_page(pgno, old));
        }
        Ok(())
    };
    for (pgno, data) in &file.pages {
        if !h.is_snapshot() {
            out_of_place(&mut sum, *pgno, db, &mut old)?;
        }
        db.seek(SeekFrom::Start((*pgno as u64 - 1) * ps))?;
        db.write_all(data)?;
        if *pgno != lock {
            sum = CHECKSUM_FLAG | (sum ^ checksum_page(*pgno, data));
        }
    }
    // Pages past the new end leave the checksum with the file.
    if !h.is_snapshot() {
        for pgno in h.commit + 1..=old_pages {
            out_of_place(&mut sum, pgno, db, &mut old)?;
        }
    }
    set_len(db, h.commit as u64 * ps)?;
    db.flush()?;
    if h.commit == 0 {
        sum = CHECKSUM_FLAG;
    }
    if !h.no_checksum() && sum != file.trailer.post_apply_checksum {
        return invalid(format!("database checksum after the file is {sum:016x}, the file says {:016x}", file.trailer.post_apply_checksum));
    }
    Ok(sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(fill: u8, size: u32) -> Vec<u8> {
        (0..size).map(|i| fill.wrapping_add(i as u8)).collect()
    }

    #[test]
    fn a_file_reads_back_as_written() {
        let mut pages = BTreeMap::new();
        pages.insert(1, page(1, 4096));
        pages.insert(3, page(3, 4096));
        let pre = Pos { txid: 4, checksum: CHECKSUM_FLAG | 7 };
        let (bytes, pos) = encode(4096, 3, pre, 5, 1700000000000, &pages, CHECKSUM_FLAG | 9).unwrap();
        let f = decode_bytes(&bytes).unwrap();
        assert_eq!(f.header.min_txid, 5);
        assert_eq!(f.header.pre_apply_pos(), pre);
        assert_eq!(f.pages.iter().map(|p| p.0).collect::<Vec<_>>(), vec![1, 3]);
        assert_eq!(f.pages[1].1, pages[&3]);
        assert_eq!(pos, Pos { txid: 5, checksum: CHECKSUM_FLAG | 9 });
        // A byte changed anywhere: refused.
        let mut bad = bytes.clone();
        let at = bad.len() - 20;
        bad[at] ^= 1;
        assert!(decode_bytes(&bad).is_err());
    }

    #[test]
    fn a_database_moves_by_its_files_and_its_checksum_follows() {
        let ps = 4096;
        let mut db: Vec<u8> = [page(10, ps), page(20, ps)].concat();
        let snap = decode_bytes(&snapshot(&db, ps, 1, 0).unwrap()).unwrap();
        assert_eq!(snap.trailer.post_apply_checksum, checksum_database(&db, ps));
        // A transaction: page 2 changed, page 3 added.
        let mut next = db.clone();
        next[ps as usize..].copy_from_slice(&page(21, ps));
        next.extend(page(30, ps));
        let mut pages = BTreeMap::new();
        pages.insert(2, page(21, ps));
        pages.insert(3, page(30, ps));
        let (bytes, _) = encode(ps, 3, snap.pos(), 2, 0, &pages, checksum_database(&next, ps)).unwrap();
        let tx = decode_bytes(&bytes).unwrap();
        let mut cur = std::io::Cursor::new(std::mem::take(&mut db));
        let sum = apply(&mut cur, &tx, snap.pos().checksum, |c, n| Ok(c.get_mut().truncate(n as usize))).unwrap();
        assert_eq!(cur.get_ref(), &next);
        assert_eq!(sum, checksum_database(&next, ps));
        // Applied where it does not start: refused.
        let mut other = std::io::Cursor::new(next.clone());
        assert!(apply(&mut other, &tx, CHECKSUM_FLAG | 1, |c, n| Ok(c.get_mut().truncate(n as usize))).is_err());
        // Shrunk back to one page: the checksum loses pages 2 and 3.
        let (bytes, _) = encode(ps, 1, tx.pos(), 3, 0, &BTreeMap::new(), checksum_database(&next[..ps as usize], ps)).unwrap();
        let shrink = decode_bytes(&bytes).unwrap();
        let sum = apply(&mut cur, &shrink, tx.pos().checksum, |c, n| Ok(c.get_mut().truncate(n as usize))).unwrap();
        assert_eq!(cur.get_ref().len(), ps as usize);
        assert_eq!(sum, checksum_database(cur.get_ref(), ps));
        // The three files compacted: one file from the start to the end.
        let all = decode_bytes(&compact(&[snap, tx, shrink]).unwrap()).unwrap();
        assert_eq!((all.header.min_txid, all.header.max_txid, all.header.commit), (1, 3, 1));
        assert_eq!(all.pages.len(), 1);
        assert_eq!(all.pages[0].1, page(10, ps));
    }

    /// Against the Go library (superfly/ltx): `LTX_CROSS=<dir>` — first run writes Rust's files there, the Go side
    /// verifies them and writes its own, a second run reads Go's.
    #[test]
    fn cross_check_with_the_go_library() {
        let Ok(dir) = std::env::var("LTX_CROSS") else { return };
        let dir = std::path::Path::new(&dir);
        let ps = 4096u32;
        // Six pages, then a transaction changing two and adding one.
        let db: Vec<u8> = (0..6).flat_map(|i| page(i * 17, ps)).collect();
        let mut next = db.clone();
        next[ps as usize * 2..ps as usize * 3].copy_from_slice(&page(200, ps));
        next[ps as usize * 5..].copy_from_slice(&page(201, ps));
        next.extend(page(202, ps));
        let go_snap = dir.join("go-snap.ltx");
        if !go_snap.exists() {
            std::fs::write(dir.join("db.bin"), &db).unwrap();
            std::fs::write(dir.join("next.bin"), &next).unwrap();
            std::fs::write(dir.join("rust-snap.ltx"), snapshot(&db, ps, 1, 1700000000000).unwrap()).unwrap();
            let mut pages = BTreeMap::new();
            for (i, (a, b)) in db.chunks(ps as usize).zip(next.chunks(ps as usize)).enumerate() {
                if a != b {
                    pages.insert(i as u32 + 1, b.to_vec());
                }
            }
            pages.insert(7, page(202, ps));
            let pre = Pos { txid: 1, checksum: checksum_database(&db, ps) };
            let (bytes, _) = encode(ps, 7, pre, 2, 1700000000001, &pages, checksum_database(&next, ps)).unwrap();
            std::fs::write(dir.join("rust-tx.ltx"), bytes).unwrap();
            return;
        }
        let snap = decode_bytes(&std::fs::read(go_snap).unwrap()).unwrap();
        assert_eq!(snap.trailer.post_apply_checksum, checksum_database(&db, ps), "Go's snapshot checksum is ours");
        let tx = decode_bytes(&std::fs::read(dir.join("go-tx.ltx")).unwrap()).unwrap();
        assert_eq!(tx.pages.iter().map(|p| p.0).collect::<Vec<_>>(), vec![3, 6, 7]);
        let mut cur = std::io::Cursor::new(db.clone());
        let sum = apply(&mut cur, &tx, snap.pos().checksum, |c, n| Ok(c.get_mut().truncate(n as usize))).unwrap();
        assert_eq!(cur.get_ref(), &next, "Go's transaction applies to the byte");
        assert_eq!(sum, checksum_database(&next, ps));
        let both = decode_bytes(&compact(&[snap, tx]).unwrap()).unwrap();
        let mut whole = vec![];
        for (_, p) in &both.pages {
            whole.extend_from_slice(p);
        }
        assert_eq!(whole, next, "Go's two files compacted: the database as it ends");
    }

    #[test]
    fn the_lock_page_is_never_in_a_file() {
        assert_eq!(lock_pgno(4096), 262145);
        assert_eq!(lock_pgno(65536), 16385);
    }
}
