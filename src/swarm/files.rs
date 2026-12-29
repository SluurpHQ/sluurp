//! Files kept on several nodes: by their content's SHA-256, each on as many nodes as the cluster keeps
//! copies (3 by default), different zones first.
//!
//! - **Writing** stores the file here, sends it to the nodes placement picks, and returns once a
//!   quorum holds it (2 of 3); the rest follow. Then the cluster agrees on the file's key and hash.
//! - **Reading** is from this node's disk, else from a node that holds it, kept here after.
//! - **Repair** is each node making sure it holds what placement gives it: a node gone longer than the
//!   grace period is taken out of the cluster, placement moves its files to others, and they fetch
//!   them. Nothing has to notice a loss but the node that should now hold the file.
//! - **Scrubbing** re-reads every file here over time; one that no longer matches its hash is
//!   fetched again from another node.
//! - **Deleting** forgets the key; a content no key refers to is removed after the grace period.

use super::{Member, Node, Request};
use anyhow::{Result, anyhow, bail};
use sha2::{Digest, Sha256};
use std::collections::{BTreeSet, HashMap};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// How many nodes keep each file, unless the cluster's config says `copies`.
pub const COPIES: usize = 3;

/// The size of a file's pieces: regions of the one file, each with its own hash, sent and fetched on
/// their own; the file itself is never split.
pub const CHUNK: usize = 4 << 20;

/// How many pieces go to one node at a time.
const PARALLEL: usize = 4;

/// The hashes of a file's pieces, in order.
pub fn pieces(bytes: &[u8]) -> Vec<String> {
    if bytes.is_empty() { vec![hash(bytes)] } else { bytes.chunks(CHUNK).map(hash).collect() }
}

fn pieces_of(entry: &super::FileEntry) -> Vec<String> {
    if entry.chunks.is_empty() { vec![entry.hash.clone()] } else { entry.chunks.clone() }
}

pub fn hash(bytes: &[u8]) -> String {
    Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

fn valid(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

impl Node {
    fn blob_path(&self, hash: &str) -> PathBuf {
        self.dir.join("blobs").join(&hash[..2]).join(&hash[2..])
    }

    pub fn has_blob(&self, hash: &str) -> bool {
        valid(hash) && self.blob_path(hash).exists()
    }

    pub fn read_blob(&self, hash: &str) -> Option<Vec<u8>> {
        if !valid(hash) {
            return None;
        }
        std::fs::read(self.blob_path(hash)).ok()
    }

    /// Keep a content here, if it is what its hash says.
    pub fn write_blob(&self, hash_said: &str, bytes: &[u8]) -> Result<()> {
        if !valid(hash_said) || hash(bytes) != hash_said {
            bail!("the content is not what its hash says");
        }
        let path = self.blob_path(hash_said);
        if path.exists() {
            return Ok(());
        }
        std::fs::create_dir_all(path.parent().expect("a parent"))?;
        let tmp = path.with_extension("part");
        {
            use std::io::Write;
            let mut f = std::fs::File::create(&tmp)?;
            f.write_all(bytes)?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }

    fn copies(&self) -> usize {
        self.store.machine().config.get("copies").and_then(|v| v.as_u64()).map(|n| n as usize).unwrap_or(COPIES)
    }

    /// The nodes that keep `hash`, in order: rendezvous hashing over the members, one per zone first.
    pub fn placement(&self, hash: &str) -> Vec<(u64, Member)> {
        let members: Vec<(u64, Member)> = self.raft.metrics().borrow().membership_config.membership().nodes().map(|(id, m)| (*id, m.clone())).collect();
        let mut ranked: Vec<(String, u64, Member)> = members.into_iter().map(|(id, m)| (super::sha(&format!("{hash}:{id}")), id, m)).collect();
        ranked.sort_by(|a, b| b.0.cmp(&a.0));
        let want = self.copies().min(ranked.len());
        let mut picked: Vec<(u64, Member)> = Vec::new();
        let mut zones = BTreeSet::new();
        for (_, id, m) in &ranked {
            if picked.len() < want && zones.insert(m.zone.clone()) {
                picked.push((*id, m.clone()));
            }
        }
        for (_, id, m) in ranked {
            if picked.len() < want && !picked.iter().any(|(p, _)| *p == id) {
                picked.push((id, m));
            }
        }
        picked
    }

    fn part_path(&self, hash: &str) -> PathBuf {
        self.blob_path(hash).with_extension("part")
    }

    /// `len` bytes of a kept file from `offset`: what another node asks for, piece by piece.
    pub fn read_range(&self, hash: &str, offset: u64, len: u64) -> Option<Vec<u8>> {
        use std::io::{Read, Seek, SeekFrom};
        if !valid(hash) {
            return None;
        }
        let mut f = std::fs::File::open(self.blob_path(hash)).ok()?;
        f.seek(SeekFrom::Start(offset)).ok()?;
        let mut out = Vec::new();
        f.take(len).read_to_end(&mut out).ok()?;
        Some(out)
    }

    /// One piece of a file on its way here, written where it belongs once it is what its hash says.
    pub fn write_piece(&self, hash: &str, size: u64, offset: u64, piece: &str, bytes: &[u8]) -> Result<()> {
        use std::io::{Seek, SeekFrom, Write};
        if !valid(hash) || !valid(piece) || self::hash(bytes) != piece || offset + bytes.len() as u64 > size {
            bail!("the piece is not what its hash says");
        }
        if self.blob_path(hash).exists() {
            return Ok(());
        }
        let path = self.part_path(hash);
        std::fs::create_dir_all(path.parent().expect("a parent"))?;
        let mut f = std::fs::OpenOptions::new().create(true).write(true).truncate(false).open(&path)?;
        if f.metadata()?.len() != size {
            f.set_len(size)?;
        }
        f.seek(SeekFrom::Start(offset))?;
        f.write_all(bytes)?;
        Ok(())
    }

    /// Every piece is here: the whole checked against its hash, then kept.
    pub fn finish(&self, hash: &str) -> Result<()> {
        if self.blob_path(hash).exists() {
            return Ok(());
        }
        let part = self.part_path(hash);
        let bytes = std::fs::read(&part)?;
        if self::hash(&bytes) != hash {
            let _ = std::fs::remove_file(&part);
            bail!("{hash} came together wrong");
        }
        std::fs::OpenOptions::new().write(true).open(&part)?.sync_all()?;
        std::fs::rename(&part, self.blob_path(hash))?;
        Ok(())
    }

    async fn push_piece(&self, addr: &str, hash: &str, size: u64, offset: u64, piece: &str, bytes: Vec<u8>) -> Result<()> {
        let res = self.client.put(format!("https://{addr}/swarm/piece/{hash}?size={size}&offset={offset}&piece={piece}")).body(bytes).send().await?;
        if !res.status().is_success() {
            bail!("{addr} answered {}", res.status());
        }
        Ok(())
    }

    async fn fetch_range(&self, addr: &str, hash: &str, offset: u64, len: u64) -> Result<Vec<u8>> {
        let res = self.client.get(format!("https://{addr}/swarm/blob/{hash}?offset={offset}&len={len}")).send().await?;
        if !res.status().is_success() {
            bail!("{addr} answered {}", res.status());
        }
        Ok(res.bytes().await?.to_vec())
    }

    /// Keep `bytes` as the file `key`: here, and on a quorum of the nodes that should hold it, before
    /// returning. Each node is sent its pieces several at a time, read from the file as they go.
    pub async fn put_file(self: &Arc<Self>, key: &str, bytes: &[u8]) -> Result<()> {
        let h = hash(bytes);
        self.write_blob(&h, bytes)?;
        let pieces = pieces(bytes);
        let size = bytes.len() as u64;
        let targets: Vec<(u64, Member)> = self.placement(&h).into_iter().filter(|(id, _)| *id != self.identity.id).collect();
        let quorum = self.copies().min(targets.len() + 1) / 2 + 1;
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        for (_, m) in targets.iter().cloned() {
            let (node, pieces, tx, h) = (self.clone(), pieces.clone(), tx.clone(), h.clone());
            tokio::spawn(async move {
                use futures::StreamExt;
                let results: Vec<Result<()>> = futures::stream::iter(pieces.into_iter().enumerate())
                    .map(|(i, piece)| {
                        let (node, addr, h) = (node.clone(), m.addr.clone(), h.clone());
                        async move {
                            let offset = (i * CHUNK) as u64;
                            let part = node.read_range(&h, offset, CHUNK as u64).ok_or_else(|| anyhow!("{h} is not here"))?;
                            node.push_piece(&addr, &h, size, offset, &piece, part).await
                        }
                    })
                    .buffer_unordered(PARALLEL)
                    .collect()
                    .await;
                let mut ok = results.iter().all(Result::is_ok);
                if ok {
                    ok = node.client.post(format!("https://{}/swarm/piece/{h}/done", m.addr)).send().await.is_ok_and(|r| r.status().is_success());
                }
                if !ok {
                    tracing::debug!("{} has no full copy of {h} yet (repair will bring it)", m.name);
                }
                let _ = tx.send(ok);
            });
        }
        drop(tx);
        let mut held = 1;
        while held < quorum {
            match tokio::time::timeout(Duration::from_secs(60), rx.recv()).await {
                Ok(Some(true)) => held += 1,
                Ok(Some(false)) => {}
                _ => bail!("only {held} of the {quorum} copies needed could be made"),
            }
        }
        let chunks = if pieces.len() == 1 { Vec::new() } else { pieces };
        self.write(Request::File { key: key.to_string(), hash: h, size, chunks }).await
    }

    /// The file `key`, from here or, piece by piece, from the nodes that hold it.
    pub async fn get_file(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let Some(entry) = self.store.machine().files.get(key).cloned() else { return Ok(None) };
        self.gather(&entry).await?;
        self.read_blob(&entry.hash).map(Some).ok_or_else(|| anyhow!("{} went missing", entry.hash))
    }

    /// Every node that may hold a file: the ones placement gives it first, then the others (a node
    /// that read the file keeps it, and passes it on, as in BitTorrent).
    fn sources(&self, file_hash: &str) -> Vec<String> {
        let mut order: Vec<(u64, Member)> = self.placement(file_hash);
        for (id, m) in self.raft.metrics().borrow().membership_config.membership().nodes() {
            if !order.iter().any(|(o, _)| o == id) {
                order.push((*id, m.clone()));
            }
        }
        order.into_iter().filter(|(id, _)| *id != self.identity.id).map(|(_, m)| m.addr).collect()
    }

    /// A file this node lacks, fetched in pieces several at a time, each from a different node (piece i
    /// from source i, round the list), falling back to the others, written into place, then checked whole.
    async fn gather(&self, entry: &super::FileEntry) -> Result<()> {
        use futures::StreamExt;
        if self.has_blob(&entry.hash) {
            return Ok(());
        }
        let sources = self.sources(&entry.hash);
        if sources.is_empty() {
            bail!("no other node to fetch {} from", entry.hash);
        }
        let pieces = pieces_of(entry);
        let results: Vec<Result<()>> = futures::stream::iter(pieces.into_iter().enumerate())
            .map(|(i, piece)| {
                let sources = &sources;
                async move {
                    let offset = (i * CHUNK) as u64;
                    let len = (entry.size - offset.min(entry.size)).min(CHUNK as u64);
                    let mut last = anyhow!("no node holds piece {i} of {}", entry.hash);
                    for k in 0..sources.len() {
                        match self.fetch_range(&sources[(i + k) % sources.len()], &entry.hash, offset, len).await {
                            Ok(bytes) => match self.write_piece(&entry.hash, entry.size, offset, &piece, &bytes) {
                                Ok(()) => return Ok(()),
                                Err(e) => last = e,
                            },
                            Err(e) => last = e,
                        }
                    }
                    Err(last)
                }
            })
            .buffer_unordered(PARALLEL * 2)
            .collect()
            .await;
        results.into_iter().collect::<Result<()>>()?;
        self.finish(&entry.hash)
    }

    pub async fn forget_file(&self, key: &str) -> Result<()> {
        if self.store.machine().files.contains_key(key) {
            self.write(Request::Forget { key: key.to_string() }).await?;
        }
        Ok(())
    }

    /// Every minute: fetch what this node should hold and doesn't, re-check some of what it holds, and
    /// remove contents no file has referred to for the grace period.
    pub(super) async fn keep_files(self: Arc<Self>) {
        let mut orphans: HashMap<String, Instant> = HashMap::new();
        let mut scrubbed = 0usize;
        loop {
            tokio::time::sleep(Duration::from_secs(super::tick_seconds())).await;
            let machine = self.store.machine();
            let wanted: BTreeSet<String> = machine.files.values().map(|f| f.hash.clone()).collect();
            for entry in machine.files.values() {
                if !self.has_blob(&entry.hash) && self.placement(&entry.hash).iter().any(|(id, _)| *id == self.identity.id) {
                    match self.gather(entry).await {
                        Ok(()) => tracing::info!("repaired: {} is kept here again", entry.hash),
                        Err(e) => tracing::warn!("{} should be kept here and could not be fetched: {e:#}", entry.hash),
                    }
                }
            }
            let held = self.held();
            // A slice of what is held, re-hashed each round: all of it over time.
            let slice = (held.len() / 60).max(16);
            for h in held.iter().cycle().skip(scrubbed).take(slice.min(held.len())) {
                if let Ok(bytes) = std::fs::read(self.blob_path(h))
                    && hash(&bytes) != *h
                {
                    tracing::warn!("{h} is damaged here; fetching a good copy");
                    let _ = std::fs::remove_file(self.blob_path(h));
                    if let Some(entry) = machine.files.values().find(|f| f.hash == *h) {
                        let _ = self.gather(entry).await;
                    }
                }
            }
            scrubbed = scrubbed.wrapping_add(slice);
            let grace = super::grace();
            for h in held {
                if wanted.contains(&h) {
                    orphans.remove(&h);
                } else if orphans.entry(h.clone()).or_insert_with(Instant::now).elapsed() > grace {
                    let _ = std::fs::remove_file(self.blob_path(&h));
                    orphans.remove(&h);
                }
            }
        }
    }

    /// The contents held here, by hash.
    fn held(&self) -> Vec<String> {
        let mut out = Vec::new();
        let Ok(dirs) = std::fs::read_dir(self.dir.join("blobs")) else { return out };
        for d in dirs.flatten() {
            let prefix = d.file_name().to_string_lossy().to_string();
            for f in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
                let name = f.file_name().to_string_lossy().to_string();
                let h = format!("{prefix}{name}");
                if valid(&h) {
                    out.push(h);
                }
            }
        }
        out
    }
}

/// This process's node, if it is in a swarm.
pub fn node() -> Option<Arc<Node>> {
    super::NODE.get().cloned()
}

/// `files/<project>/…` as the cluster keys it.
pub fn key(project: &str, rest: &str) -> String {
    format!("{project}/{rest}")
}
