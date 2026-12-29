//! Offsite backups: the backups `sluurp backup` takes, copied encrypted to S3-compatible object storage
//! (Cloudflare R2, AWS, MinIO, Backblaze…), so losing the machine loses no data.
//!
//! Nothing offsite is ever deleted or changed from here: each backup is copied once, after which a backup
//! deleted or damaged on this machine stays as it was offsite. Copies are incremental as the backups are:
//! each project is an LTX file of the pages that changed since the newest offsite backup before it (all of
//! them in the first), starting where that one ended, so a nightly copy sends what changed that day.
//! Offsite backups are a chain of their own, so pruning backups here never touches them.
//!
//! # In the bucket
//!
//! ```text
//! <prefix>/sluurp-offsite.json        the key's salt, and how the key is made from the passphrase
//! <prefix>/<backup>/manifest          what the backup holds, written last: until then it is not offsite
//! <prefix>/<backup>/<24 hex digits>   each project's LTX file and page checksums, under names that say nothing
//! ```
//!
//! # Encryption
//!
//! The key is Argon2id of the passphrase and a random salt kept in the bucket. Each object gets a key of its
//! own (an HMAC of the key and a random salt in its header) and is sealed with AES-256-GCM a MiB at a time,
//! each chunk numbered, the last one marked, and the object's name bound in: a chunk moved, dropped, cut
//! short, or put under another name does not open. The passphrase never leaves the server: without it
//! nothing in the bucket can be read, and with it a new machine restores everything
//! (`sluurp restore latest --from-offsite`).
//!
//! # Settings
//!
//! Kept by the admin (Backups → Offsite), the secret and the passphrase encrypted with the master key and
//! never sent back out; or from the environment, which wins, and is what a machine with no data yet restores
//! with:
//!
//! ```text
//! SLUURP_OFFSITE_ENDPOINT=https://<account>.r2.cloudflarestorage.com
//! SLUURP_OFFSITE_BUCKET=backups
//! SLUURP_OFFSITE_PREFIX=school            # a folder in the bucket; optional
//! SLUURP_OFFSITE_REGION=auto              # optional: auto, or us-east-1 on AWS
//! SLUURP_OFFSITE_ACCESS_KEY_ID=...
//! SLUURP_OFFSITE_SECRET_ACCESS_KEY=...
//! SLUURP_OFFSITE_PASSPHRASE=...
//! ```

use crate::error::{Error, Result};
use crate::backup_ltx::{self, Sums};
use crate::ltx;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashMap;

use std::path::Path;
use std::sync::Mutex;

pub const SETTING: &str = "offsite";
pub const STATUS: &str = "offsite_status";

fn err(e: impl std::fmt::Display) -> Error {
    Error::Other(anyhow::anyhow!("{e}"))
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

fn hex(bytes: &[u8]) -> String {
    data_encoding::HEXLOWER.encode(bytes)
}

// ------------------------------------------------------------------ settings

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Each scheduled backup copied offsite once it is taken.
    pub enabled: bool,
    /// `https://<account>.r2.cloudflarestorage.com`; empty, AWS.
    pub endpoint: String,
    pub region: String,
    pub bucket: String,
    /// A folder in the bucket, for several servers sharing one.
    pub prefix: String,
    pub access_key_id: String,
    /// Kept encrypted with the master key, and never sent back out.
    pub secret_access_key: String,
    /// What the backups are encrypted with: kept encrypted with the master key, never sent back out, never
    /// sent to the bucket.
    pub passphrase: String,
}

/// Each setting the environment can give: its name after `SLUURP_OFFSITE_`, and the API's name for it.
const FROM_ENVIRONMENT: [(&str, &str); 7] = [
    ("ENDPOINT", "endpoint"),
    ("REGION", "region"),
    ("BUCKET", "bucket"),
    ("PREFIX", "prefix"),
    ("ACCESS_KEY_ID", "accessKeyId"),
    ("SECRET_ACCESS_KEY", "secretAccessKey"),
    ("PASSPHRASE", "passphrase"),
];

fn environment(name: &str) -> Option<String> {
    std::env::var(format!("SLUURP_OFFSITE_{name}")).ok().filter(|v| !v.trim().is_empty())
}

impl Settings {
    fn field(&mut self, name: &str) -> &mut String {
        match name {
            "ENDPOINT" => &mut self.endpoint,
            "REGION" => &mut self.region,
            "BUCKET" => &mut self.bucket,
            "PREFIX" => &mut self.prefix,
            "ACCESS_KEY_ID" => &mut self.access_key_id,
            "SECRET_ACCESS_KEY" => &mut self.secret_access_key,
            _ => &mut self.passphrase,
        }
    }

    /// What the environment sets, over what the admin kept.
    pub fn with_environment(mut self) -> Self {
        for (name, _) in FROM_ENVIRONMENT {
            if let Some(v) = environment(name) {
                *self.field(name) = v;
            }
        }
        self
    }

    /// Enough to copy anything: a bucket, keys to it, and a passphrase.
    pub fn usable(&self) -> bool {
        [&self.bucket, &self.access_key_id, &self.secret_access_key, &self.passphrase].iter().all(|v| !v.trim().is_empty())
    }

    /// What the admin may see: no secret, no passphrase, only whether each is set; and which settings the
    /// environment gives (the admin cannot change those).
    pub fn public(&self) -> Value {
        json!({
            "enabled": self.enabled,
            "endpoint": self.endpoint,
            "region": self.region,
            "bucket": self.bucket,
            "prefix": self.prefix,
            "accessKeyId": self.access_key_id,
            "hasSecret": !self.secret_access_key.is_empty(),
            "hasPassphrase": !self.passphrase.is_empty(),
            "usable": self.usable(),
            "environment": FROM_ENVIRONMENT.iter().filter(|(name, _)| environment(name).is_some()).map(|(_, key)| *key).collect::<Vec<_>>(),
        })
    }

    /// As kept: the secret and the passphrase encrypted with the master key.
    pub fn sealed(mut self) -> Result<Self> {
        for value in [&mut self.secret_access_key, &mut self.passphrase] {
            if !value.is_empty() && !value.starts_with("ENC(") {
                *value = crate::config::encrypt(value)?;
            }
        }
        Ok(self)
    }

    /// As kept, opened. A secret kept with a master key this server no longer has reads as unset, for the
    /// admin to enter again, rather than as an error that hides the screen.
    fn opened(mut self) -> Self {
        for value in [&mut self.secret_access_key, &mut self.passphrase] {
            *value = crate::config::decrypt(value).unwrap_or_default();
        }
        self
    }

    pub fn from_kept(raw: Option<&str>) -> Self {
        raw.and_then(|r| serde_json::from_str::<Settings>(r).ok()).unwrap_or_default().opened()
    }

    fn bucket(&self) -> crate::s3::Bucket {
        let endpoint = self.endpoint.trim().trim_end_matches('/');
        let region = match self.region.trim() {
            "" if endpoint.is_empty() || endpoint.contains("amazonaws.com") => "us-east-1".to_string(),
            "" => "auto".to_string(),
            r => r.to_string(),
        };
        crate::s3::Bucket {
            endpoint: if endpoint.is_empty() { format!("https://s3.{region}.amazonaws.com") } else { endpoint.to_string() },
            bucket: self.bucket.trim().to_string(),
            region,
            access_key: self.access_key_id.trim().to_string(),
            secret_key: self.secret_access_key.trim().to_string(),
            virtual_hosted: false,
        }
    }

    /// Where in the bucket: the prefix as a folder, `school/`, or nothing.
    fn root(&self) -> String {
        let prefix = self.prefix.trim().trim_matches('/');
        if prefix.is_empty() { String::new() } else { format!("{prefix}/") }
    }
}

/// The admin's settings as kept, opened, without the environment's.
pub async fn kept(projects: &crate::projects::Projects) -> Result<Settings> {
    let raw = projects.control().await?.setting(SETTING).await?;
    Ok(Settings::from_kept(raw.as_deref()))
}

/// The settings to use: the admin's, and the environment's over them.
pub async fn settings(projects: &crate::projects::Projects) -> Result<Settings> {
    Ok(kept(projects).await?.with_environment())
}

/// The settings read straight from a data directory's files, opened and closed at once, for a command run
/// with the server stopped (`sluurp restore --from-offsite`); only the environment's on a machine with no
/// data yet.
pub fn settings_on_disk(data: &Path) -> Settings {
    let file = data.join(format!("{}.db", crate::bundles::CONTROL_PROJECT));
    let raw: Option<String> = file
        .is_file()
        .then(|| rusqlite::Connection::open_with_flags(&file, rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE).ok())
        .flatten()
        .and_then(|conn| conn.query_row("SELECT value FROM __settings WHERE key = ?1", [SETTING], |r| r.get(0)).ok());
    Settings::from_kept(raw.as_deref()).with_environment()
}

// ------------------------------------------------------------------ the key

/// How the key is made from the passphrase, kept in the bucket: nothing in it opens anything.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct KeyFile {
    version: u32,
    kdf: String,
    memory_kib: u32,
    passes: u32,
    lanes: u32,
    salt: String,
    /// An HMAC of a fixed text with the key: a wrong passphrase is said as such, not as a damaged backup.
    check: String,
}

const KEY_FILE: &str = "sluurp-offsite.json";

fn check_of(key: &[u8; 32]) -> String {
    b64(&crate::webapi::hmac_sha256(key, b"sluurp offsite check"))
}

/// Argon2id of the passphrase, once per passphrase and salt: it takes a moment and 64 MiB on purpose.
async fn derive(passphrase: &str, file: &KeyFile) -> Result<[u8; 32]> {
    static KEYS: Mutex<Vec<([u8; 32], [u8; 32])>> = Mutex::new(Vec::new());
    if file.kdf != "argon2id" || file.memory_kib > 1 << 20 || file.passes > 16 || file.lanes > 16 {
        return Err(Error::bad(format!("{KEY_FILE} asks for a key this server does not make ({})", file.kdf)));
    }
    let salt = base64::engine::general_purpose::STANDARD.decode(&file.salt).map_err(|_| Error::bad(format!("{KEY_FILE} is damaged")))?;
    let id: [u8; 32] = Sha256::digest([passphrase.as_bytes(), b"\0", &salt, format!("{}/{}/{}", file.memory_kib, file.passes, file.lanes).as_bytes()].concat()).into();
    if let Some((_, key)) = KEYS.lock().expect("offsite keys").iter().find(|(k, _)| *k == id) {
        return Ok(*key);
    }
    let (passphrase, (m, t, p)) = (passphrase.to_string(), (file.memory_kib, file.passes, file.lanes));
    let key = tokio::task::spawn_blocking(move || -> Result<[u8; 32]> {
        let params = argon2::Params::new(m, t, p, Some(32)).map_err(err)?;
        let mut key = [0u8; 32];
        argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, params)
            .hash_password_into(passphrase.as_bytes(), &salt, &mut key)
            .map_err(err)?;
        Ok(key)
    })
    .await
    .map_err(err)??;
    KEYS.lock().expect("offsite keys").push((id, key));
    Ok(key)
}

// ------------------------------------------------------------------ sealing

const MAGIC: &[u8; 8] = b"SLOFFST1";
const SALT: usize = 32;
const HEADER: usize = MAGIC.len() + SALT;
const CHUNK: usize = 1 << 20;
const TAG: usize = 16;

/// An object's own cipher, from the key and the salt in its header.
fn object_cipher(key: &[u8; 32], salt: &[u8]) -> aes_gcm::Aes256Gcm {
    let own = crate::webapi::hmac_sha256(key, &[b"object\0".as_slice(), salt].concat());
    aes_gcm::Aes256Gcm::new_from_slice(&own).expect("a 32-byte key")
}

/// Chunk `n`, and whether it is the last: a chunk cannot move, and an object cannot be cut short.
fn nonce(n: u64, last: bool) -> [u8; 12] {
    let mut nonce = [0u8; 12];
    nonce[..8].copy_from_slice(&n.to_be_bytes());
    nonce[11] = last as u8;
    nonce
}

/// An object sealed as it is written: its header, then each MiB sealed.
pub struct Sealer {
    cipher: aes_gcm::Aes256Gcm,
    aad: Vec<u8>,
    n: u64,
    pending: Vec<u8>,
}

impl Sealer {
    /// One for the object named `name`, and its header, which goes first.
    pub fn new(key: &[u8; 32], name: &str) -> (Sealer, Vec<u8>) {
        let salt: [u8; SALT] = std::array::from_fn(|_| rand::random::<u8>());
        let mut header = MAGIC.to_vec();
        header.extend(salt);
        let aad = [header.as_slice(), name.as_bytes()].concat();
        (Sealer { cipher: object_cipher(key, &salt), aad, n: 0, pending: Vec::new() }, header)
    }

    fn seal(&mut self, last: bool, out: &mut Vec<u8>) {
        let take = self.pending.len().min(CHUNK);
        let plain: Vec<u8> = self.pending.drain(..take).collect();
        let sealed = self.cipher.encrypt(&nonce(self.n, last).into(), Payload { msg: &plain, aad: &self.aad }).expect("sealed");
        out.extend(sealed);
        self.n += 1;
    }

    pub fn push(&mut self, data: &[u8], out: &mut Vec<u8>) {
        self.pending.extend_from_slice(data);
        // A whole chunk is kept back: only the last one is marked so, and which one that is is not known yet.
        while self.pending.len() > CHUNK {
            self.seal(false, out);
        }
    }

    pub fn finish(mut self, out: &mut Vec<u8>) {
        self.seal(true, out);
    }
}

/// An object opened as it arrives.
pub struct Opener {
    key: [u8; 32],
    name: String,
    cipher: Option<(aes_gcm::Aes256Gcm, Vec<u8>)>,
    n: u64,
    buf: Vec<u8>,
}

impl Opener {
    pub fn new(key: &[u8; 32], name: &str) -> Opener {
        Opener { key: *key, name: name.to_string(), cipher: None, n: 0, buf: Vec::new() }
    }

    fn refused(&self) -> Error {
        Error::Other(anyhow::anyhow!("{} does not open: damaged, changed, or made with another passphrase", self.name))
    }

    fn open(&mut self, len: usize, last: bool, out: &mut Vec<u8>) -> Result<()> {
        let sealed: Vec<u8> = self.buf.drain(..len).collect();
        let (cipher, aad) = self.cipher.as_ref().expect("a header first");
        let plain = cipher.decrypt(&nonce(self.n, last).into(), Payload { msg: &sealed, aad }).map_err(|_| self.refused())?;
        out.extend(plain);
        self.n += 1;
        Ok(())
    }

    pub fn push(&mut self, data: &[u8], out: &mut Vec<u8>) -> Result<()> {
        self.buf.extend_from_slice(data);
        if self.cipher.is_none() {
            if self.buf.len() < HEADER {
                return Ok(());
            }
            if &self.buf[..MAGIC.len()] != MAGIC {
                return Err(self.refused());
            }
            let header: Vec<u8> = self.buf.drain(..HEADER).collect();
            let aad = [header.as_slice(), self.name.as_bytes()].concat();
            self.cipher = Some((object_cipher(&self.key, &header[MAGIC.len()..]), aad));
        }
        while self.buf.len() > CHUNK + TAG {
            self.open(CHUNK + TAG, false, out)?;
        }
        Ok(())
    }

    pub fn finish(mut self, out: &mut Vec<u8>) -> Result<()> {
        if self.cipher.is_none() || self.buf.len() < TAG {
            return Err(self.refused());
        }
        let len = self.buf.len();
        self.open(len, true, out)
    }
}

// ------------------------------------------------------------------ the bucket

/// One object as a manifest names it: where, and its size and SHA-256 before it was sealed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Object {
    pub key: String,
    pub size: u64,
    pub sha256: String,
}

/// One project in an offsite backup.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectCopy {
    pub name: String,
    /// The database's size, as restoring it makes it.
    pub bytes: u64,
    /// The pages that changed since the offsite backup before it with this project (every page in the first), as
    /// an LTX file.
    pub ltx: Object,
    /// Each page's checksum: what the next copy is compared to.
    pub sums: Object,
    /// Where its file ends: the transaction, and the database's checksum.
    pub txid: u64,
    pub checksum: String,
}

impl ProjectCopy {
    fn pos(&self) -> ltx::Pos {
        ltx::Pos { txid: self.txid, checksum: u64::from_str_radix(&self.checksum, 16).unwrap_or(0) }
    }
}

/// The manifests this build writes and reads. Older ones (page packs) are left in the bucket, unread.
const VERSION: u32 = 2;

/// What an offsite backup holds. Written last, and never again.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Manifest {
    pub version: u32,
    pub backup: String,
    pub reason: String,
    pub created_at: String,
    pub copied_at: String,
    pub projects: Vec<ProjectCopy>,
}

impl Manifest {
    /// What it takes in the bucket.
    pub fn stored(&self) -> u64 {
        self.projects.iter().map(|p| p.ltx.size + p.sums.size).sum()
    }

    fn project(&self, name: &str) -> Option<&ProjectCopy> {
        self.projects.iter().find(|p| p.name == name)
    }

    /// As the API and `sluurp backup list --offsite` show it.
    pub fn public(&self) -> Value {
        json!({
            "name": self.backup,
            "reason": self.reason,
            "created_at": self.created_at,
            "copied_at": self.copied_at,
            "bytes": self.projects.iter().map(|p| p.bytes).sum::<u64>(),
            "stored": self.stored(),
            "projects": self.projects.iter().map(|p| p.name.clone()).collect::<Vec<_>>(),
        })
    }
}

/// A bucket opened with the passphrase.
pub struct Remote {
    bucket: crate::s3::Bucket,
    root: String,
    key: [u8; 32],
    /// Which bucket, folder and key, for what is kept in memory about it.
    id: String,
}

/// The parts of an upload: S3 asks that every one but the last be the same size, at least 5 MiB.
const PART: usize = 16 << 20;

impl Remote {
    /// The bucket in `settings`, its key made from the passphrase. `create` makes the key the first time
    /// (copying); otherwise a bucket with nothing of Sluurp's is said to have no backups.
    pub async fn open(settings: &Settings, create: bool) -> Result<Remote> {
        if !settings.usable() {
            return Err(Error::bad("offsite backups are not set up: a bucket, its access keys and a passphrase are needed"));
        }
        let bucket = settings.bucket();
        let root = settings.root();
        let place = format!("{}/{root}", bucket.bucket);
        let at = format!("{root}{KEY_FILE}");
        let file = match bucket.get(&at).await? {
            Some(bytes) => serde_json::from_slice::<KeyFile>(&bytes).map_err(|_| Error::bad(format!("{place}{KEY_FILE} is not Sluurp's")))?,
            None if create => {
                let salt: [u8; 32] = std::array::from_fn(|_| rand::random::<u8>());
                let mut file = KeyFile { version: 1, kdf: "argon2id".into(), memory_kib: 65_536, passes: 3, lanes: 1, salt: b64(&salt), check: String::new() };
                file.check = check_of(&derive(&settings.passphrase, &file).await?);
                bucket.put(&at, serde_json::to_vec_pretty(&file).map_err(err)?, Some("application/json")).await?;
                file
            }
            None => return Err(Error::NotFound(format!("offsite backups in {place}: there are none"))),
        };
        let key = derive(&settings.passphrase, &file).await?;
        if check_of(&key) != file.check {
            return Err(Error::bad(format!("the passphrase does not open the backups in {place}: they were made with another one")));
        }
        let id = hex(&Sha256::digest(format!("{}\0{}\0{root}\0{}", bucket.endpoint, bucket.bucket, hex(&key)).as_bytes()));
        Ok(Remote { bucket, root, key, id })
    }

    fn full(&self, rel: &str) -> String {
        format!("{}{rel}", self.root)
    }

    /// Where a backup's file goes: under the backup, by a name that says nothing about the file.
    fn name_of(&self, backup: &str, file: &str) -> String {
        let mac = crate::webapi::hmac_sha256(&self.key, format!("name\0{backup}/{file}").as_bytes());
        format!("{backup}/{}", &hex(&mac)[..24])
    }

    /// A small object sealed and put whole.
    async fn put_whole(&self, rel: &str, plain: &[u8]) -> Result<Object> {
        let mut upload = Upload::new(self, rel);
        if let Err(e) = upload.write(plain).await {
            upload.abort().await;
            return Err(e);
        }
        upload.finish().await
    }

    /// An object opened as it arrives, each piece given to `sink`: its size and SHA-256, opened.
    async fn read(&self, rel: &str, mut sink: impl FnMut(&[u8]) -> Result<()>) -> Result<(u64, String)> {
        let Some(mut response) = self.bucket.get_stream(&self.full(rel)).await? else {
            return Err(Error::NotFound(format!("{} offsite", self.full(rel))));
        };
        let mut opener = Opener::new(&self.key, rel);
        let (mut plain, mut hash, mut size) = (Vec::new(), Sha256::new(), 0u64);
        while let Some(piece) = response.chunk().await.map_err(|e| err(format!("reading {}: {e}", self.full(rel))))? {
            plain.clear();
            opener.push(&piece, &mut plain)?;
            hash.update(&plain);
            size += plain.len() as u64;
            sink(&plain)?;
        }
        plain.clear();
        opener.finish(&mut plain)?;
        hash.update(&plain);
        size += plain.len() as u64;
        sink(&plain)?;
        Ok((size, hex(&hash.finalize())))
    }

    /// An object read whole, and checked against what its manifest says it is.
    async fn read_whole(&self, object: &Object) -> Result<Vec<u8>> {
        let mut out = Vec::new();
        let got = self.read(&object.key, |piece| {
            out.extend_from_slice(piece);
            Ok(())
        })
        .await?;
        expect(object, got)?;
        Ok(out)
    }

    /// Every offsite backup, oldest first.
    pub async fn manifests(&self) -> Result<Vec<Manifest>> {
        static KNOWN: Mutex<Option<HashMap<String, Option<Manifest>>>> = Mutex::new(None);
        let mut names: Vec<String> = self
            .bucket
            .list(&self.root)
            .await?
            .into_iter()
            .filter_map(|(key, _)| key.strip_prefix(&self.root)?.strip_suffix("/manifest").map(str::to_string))
            .filter(|name| crate::backups::checked(name).is_ok())
            .collect();
        names.sort_by(|a, b| backup_ltx::order(a).cmp(&backup_ltx::order(b)));
        let mut out = Vec::with_capacity(names.len());
        for name in names {
            // A manifest is never written again: once read, it is known.
            let known = format!("{}\0{name}", self.id);
            if let Some(m) = KNOWN.lock().expect("manifests").get_or_insert_with(HashMap::new).get(&known) {
                out.extend(m.clone());
                continue;
            }
            let rel = format!("{name}/manifest");
            let mut raw = Vec::new();
            self.read(&rel, |piece| {
                raw.extend_from_slice(piece);
                Ok(())
            })
            .await?;
            let value: Value = serde_json::from_slice(&raw).map_err(|e| err(format!("{}: {e}", self.full(&rel))))?;
            let manifest = if value["version"].as_u64() == Some(VERSION as u64) {
                Some(serde_json::from_value::<Manifest>(value).map_err(|e| err(format!("{}: {e}", self.full(&rel))))?)
            } else {
                None
            };
            KNOWN.lock().expect("manifests").get_or_insert_with(HashMap::new).insert(known, manifest.clone());
            out.extend(manifest);
        }
        Ok(out)
    }
}

fn expect(object: &Object, (size, sha256): (u64, String)) -> Result<()> {
    if size != object.size || sha256 != object.sha256 {
        return Err(err(format!("{} is not what its manifest says it is ({size} bytes, expected {})", object.key, object.size)));
    }
    Ok(())
}

/// An object sealed and sent as it is written: put whole when small, in parts when not, so a backup of any
/// size is never all in memory.
struct Upload<'a> {
    remote: &'a Remote,
    rel: String,
    sealer: Option<Sealer>,
    sealed: Vec<u8>,
    multipart: Option<(String, Vec<String>)>,
    size: u64,
    hash: Sha256,
}

impl<'a> Upload<'a> {
    fn new(remote: &'a Remote, rel: &str) -> Upload<'a> {
        let (sealer, header) = Sealer::new(&remote.key, rel);
        Upload { remote, rel: rel.to_string(), sealer: Some(sealer), sealed: header, multipart: None, size: 0, hash: Sha256::new() }
    }

    async fn write(&mut self, plain: &[u8]) -> Result<()> {
        self.size += plain.len() as u64;
        self.hash.update(plain);
        self.sealer.as_mut().expect("still open").push(plain, &mut self.sealed);
        while self.sealed.len() >= PART {
            let part: Vec<u8> = self.sealed.drain(..PART).collect();
            self.send(part).await?;
        }
        Ok(())
    }

    async fn send(&mut self, part: Vec<u8>) -> Result<()> {
        let key = self.remote.full(&self.rel);
        if self.multipart.is_none() {
            self.multipart = Some((self.remote.bucket.start_multipart(&key).await?, Vec::new()));
        }
        let (id, etags) = self.multipart.as_mut().expect("begun");
        let etag = self.remote.bucket.upload_part(&key, id, etags.len() as u32 + 1, part).await?;
        etags.push(etag);
        Ok(())
    }

    async fn finish(mut self) -> Result<Object> {
        self.sealer.take().expect("still open").finish(&mut self.sealed);
        let key = self.remote.full(&self.rel);
        let done = match self.multipart.take() {
            None => self.remote.bucket.put(&key, std::mem::take(&mut self.sealed), Some("application/octet-stream")).await,
            Some((id, mut etags)) => {
                let last = std::mem::take(&mut self.sealed);
                let sent = match self.remote.bucket.upload_part(&key, &id, etags.len() as u32 + 1, last).await {
                    Ok(etag) => {
                        etags.push(etag);
                        self.remote.bucket.complete_multipart(&key, &id, &etags).await
                    }
                    Err(e) => Err(e),
                };
                if sent.is_err() {
                    let _ = self.remote.bucket.abort_multipart(&key, &id).await;
                }
                sent
            }
        };
        done?;
        Ok(Object { key: self.rel, size: self.size, sha256: hex(&self.hash.finalize()) })
    }

    /// Given up: parts already sent are not kept.
    async fn abort(self) {
        if let Some((id, _)) = &self.multipart {
            let _ = self.remote.bucket.abort_multipart(&self.remote.full(&self.rel), id).await;
        }
    }
}

// ------------------------------------------------------------------ copying

/// What a copy did.
#[derive(Debug, Default, Clone, Serialize)]
pub struct Copied {
    pub backups: Vec<String>,
    /// What was sent: only what the bucket did not have.
    pub sent: u64,
}

impl Copied {
    pub fn summary(&self) -> String {
        match self.backups.len() {
            0 => "nothing new to copy".to_string(),
            1 => format!("copied {} ({})", self.backups[0], crate::cli::human_bytes(self.sent)),
            n => format!("copied {n} backups ({})", crate::cli::human_bytes(self.sent)),
        }
    }
}

/// Every backup in `root` the bucket does not have yet, oldest first. Nothing in the bucket is replaced
/// or removed.
pub async fn copy(remote: &Remote, root: &Path, now: &str) -> Result<Copied> {
    let mut offsite = remote.manifests().await?;
    let mut sums: HashMap<String, Sums> = HashMap::new();
    let mut copied = Copied::default();
    for name in backup_ltx::backups(root) {
        if offsite.iter().any(|m| m.backup == name) || crate::backups::being_taken(root, &name) {
            continue;
        }
        // One kept as page packs, from before LTX, is let go as it is read: none to copy, and the rest still go.
        if crate::backups::describe_in(root, &name).ok().flatten().is_none() {
            continue;
        }
        // Nothing here is deleted (which rewrites the backup after it) while it is read.
        let _reading = backup_ltx::Taking::begin().await;
        let manifest = copy_one(remote, root, &name, &offsite, now, &mut sums).await.map_err(|e| err(format!("copying {name}: {e}")))?;
        copied.sent += manifest.stored();
        copied.backups.push(name);
        offsite.push(manifest);
        offsite.sort_by(|a, b| backup_ltx::order(&a.backup).cmp(&backup_ltx::order(&b.backup)));
    }
    Ok(copied)
}

async fn copy_one(remote: &Remote, root: &Path, name: &str, offsite: &[Manifest], now: &str, known: &mut HashMap<String, Sums>) -> Result<Manifest> {
    let local = crate::backups::describe_in(root, name)?.ok_or_else(|| Error::NotFound(format!("backup {name}")))?;
    let mut projects = Vec::new();
    for project in &local.projects {
        // What it is compared to: the newest offsite backup before it with this project.
        let before = offsite.iter().rev().filter(|m| backup_ltx::order(&m.backup) < backup_ltx::order(name)).find_map(|m| m.project(project));
        let previous = match before {
            Some(p) => {
                if !known.contains_key(&p.sums.key) {
                    let raw = remote.read_whole(&p.sums).await?;
                    known.insert(p.sums.key.clone(), Sums::parse(&raw, &p.sums.key)?);
                }
                known.get(&p.sums.key).map(|s| (s.clone(), p.pos()))
            }
            None => None,
        };
        let (sums, mut pages) = backup_ltx::whole(root, name, project)?;
        let previous = previous.filter(|(s, _)| s.page_size == sums.page_size);
        if let Some((prev, _)) = &previous {
            pages.retain(|pgno, _| prev.pages.get(*pgno as usize - 1) != sums.pages.get(*pgno as usize - 1));
        }
        let commit = sums.pages.len() as u32;
        let post = sums.checksum();
        let txid = previous.as_ref().map_or(1, |(_, pos)| pos.txid + 1);
        let bytes = match &previous {
            Some((_, pos)) => ltx::encode(sums.page_size, commit, *pos, txid, now_ms(), &pages, post).map_err(err)?.0,
            None => {
                let header = ltx::Header { page_size: sums.page_size, commit, min_txid: 1, max_txid: 1, timestamp: now_ms(), ..Default::default() };
                let mut enc = ltx::Encoder::new(Vec::new(), header).map_err(err)?;
                for (pgno, data) in &pages {
                    enc.page(*pgno, data).map_err(err)?;
                }
                enc.finish(post).map_err(err)?.1
            }
        };
        let file = remote.put_whole(&remote.name_of(name, &format!("{project}.ltx")), &bytes).await?;
        let sums_object = remote.put_whole(&remote.name_of(name, &format!("{project}.sums")), &sums.to_bytes()).await?;
        known.insert(sums_object.key.clone(), sums.clone());
        projects.push(ProjectCopy { name: project.clone(), bytes: sums.bytes(), ltx: file, sums: sums_object, txid, checksum: format!("{post:016x}") });
    }
    let manifest = Manifest {
        version: VERSION,
        backup: name.to_string(),
        reason: local.reason,
        created_at: local.created_at,
        copied_at: now.to_string(),
        projects,
    };
    remote.put_whole(&format!("{name}/manifest"), &serde_json::to_vec(&manifest).map_err(err)?).await?;
    Ok(manifest)
}

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// A project's offsite files from the snapshot `manifest`'s goes back to, up to it, oldest first: each one the newest
/// earlier copy ends where it starts.
async fn chain_offsite(remote: &Remote, offsite: &[Manifest], manifest: &Manifest, project: &str) -> Result<Vec<ltx::File>> {
    let read = |c: &ProjectCopy| {
        let c = c.clone();
        async move {
            let raw = remote.read_whole(&c.ltx).await?;
            ltx::decode_bytes(&raw).map_err(|e| err(format!("{}: {e} (damaged?)", c.ltx.key)))
        }
    };
    let first = manifest.project(project).ok_or_else(|| Error::NotFound(format!("{project} in backup {} offsite", manifest.backup)))?;
    let mut files = vec![read(first).await?];
    let mut earlier: Vec<&Manifest> = offsite.iter().filter(|m| backup_ltx::order(&m.backup) < backup_ltx::order(&manifest.backup)).collect();
    while !files.last().expect("one at least").header.is_snapshot() {
        let wanted = files.last().expect("one at least").header.pre_apply_checksum;
        let found = loop {
            let Some(m) = earlier.pop() else { break None };
            if let Some(c) = m.project(project)
                && c.pos().checksum == wanted
            {
                break Some(c);
            }
        };
        let Some(c) = found else {
            return Err(err(format!("{project} in backup {} offsite goes back to a copy that is not there", manifest.backup)));
        };
        files.push(read(c).await?);
    }
    files.reverse();
    Ok(files)
}

// ------------------------------------------------------------------ fetching

/// An offsite backup brought here, into `root` (`snapshots/`), as whole databases: it lists, downloads and
/// restores (`sluurp restore NAME`) as any other. `latest` is the newest offsite. Its name, and its projects.
pub async fn fetch(remote: &Remote, root: &Path, name: &str) -> Result<(String, Vec<String>)> {
    let offsite = remote.manifests().await?;
    let manifest = (if name == "latest" { offsite.last() } else { offsite.iter().find(|m| m.backup == name) })
        .ok_or_else(|| Error::NotFound(format!("backup {name} offsite")))?;
    let name = manifest.backup.clone();
    let target = root.join(crate::backups::checked(&name)?);
    if target.exists() {
        return Err(Error::Conflict(format!("a backup {name} is here already: restore it as it is, or delete it to fetch the offsite copy")));
    }
    let done = root.join(format!("_offsite-{name}"));
    let _ = std::fs::remove_dir_all(&done);
    let fetched = async {
        std::fs::create_dir_all(&done).map_err(err)?;
        for p in &manifest.projects {
            // The chain compacted into one snapshot, checked, kept as this backup's own file.
            let files = chain_offsite(remote, &offsite, manifest, &p.name).await?;
            let whole = if files.len() == 1 { remote.read_whole(&p.ltx).await? } else { ltx::compact(&files).map_err(err)? };
            let file = ltx::decode_bytes(&whole).map_err(err)?;
            if file.trailer.post_apply_checksum != p.pos().checksum {
                return Err(err(format!("{} in backup {name} offsite does not end where its manifest says", p.name)));
            }
            let sums = remote.read_whole(&p.sums).await?;
            backup_ltx::write_whole(&done.join(format!("{}.ltx", p.name)), &whole)?;
            backup_ltx::write_whole(&done.join(format!("{}.sums", p.name)), &sums)?;
        }
        std::fs::rename(&done, &target).map_err(err)
    }
    .await;
    let _ = std::fs::remove_dir_all(&done);
    fetched?;
    Ok((name, manifest.projects.iter().map(|p| p.name.clone()).collect()))
}

// ------------------------------------------------------------------ verifying

/// What a check found.
#[derive(Debug, Default, Clone, Serialize)]
pub struct Checked {
    pub backups: usize,
    pub objects: usize,
    pub bytes: u64,
    pub problems: Vec<String>,
}

impl Checked {
    pub fn summary(&self) -> String {
        let n = |count: usize, one: &str| format!("{count} {one}{}", if count == 1 { "" } else { "s" });
        let read = format!("{}, {}, {} read back", n(self.backups, "backup"), n(self.objects, "object"), crate::cli::human_bytes(self.bytes));
        match self.problems.len() {
            0 => format!("{read}: all whole"),
            n => format!("{read}: {n} problem{}: {}", if n == 1 { "" } else { "s" }, self.problems.join("; ")),
        }
    }
}

/// Every offsite backup (or `only`, and the ones it follows on from) read back and opened, each object checked
/// against its manifest, each file whole, ending where its page checksums say, and starting where the copy before it
/// ended. Nothing is written.
pub async fn verify(remote: &Remote, only: Option<&str>) -> Result<Checked> {
    let offsite = remote.manifests().await?;
    let mut checked = Checked::default();
    let wanted: Vec<&Manifest> = match only {
        Some("latest") => offsite.last().into_iter().collect(),
        Some(name) => vec![offsite.iter().find(|m| m.backup == name).ok_or_else(|| Error::NotFound(format!("backup {name} offsite")))?],
        None => offsite.iter().collect(),
    };
    // With one asked for, the copies it goes back to are read too.
    let mut todo: Vec<(&Manifest, &ProjectCopy)> = Vec::new();
    for m in &wanted {
        for p in &m.projects {
            todo.push((m, p));
        }
    }
    let mut seen = std::collections::HashSet::new();
    while let Some((m, p)) = todo.pop() {
        if !seen.insert((m.backup.clone(), p.name.clone())) {
            continue;
        }
        let file = match remote.read_whole(&p.ltx).await.and_then(|raw| ltx::decode_bytes(&raw).map_err(|e| err(format!("{e} (damaged?)")))) {
            Ok(f) => f,
            Err(e) => {
                checked.problems.push(format!("{} {}: {e}", m.backup, p.name));
                continue;
            }
        };
        checked.objects += 1;
        checked.bytes += p.ltx.size;
        match remote.read_whole(&p.sums).await.and_then(|raw| Sums::parse(&raw, &p.sums.key)) {
            Ok(sums) if sums.checksum() == file.trailer.post_apply_checksum && file.trailer.post_apply_checksum == p.pos().checksum => {
                checked.objects += 1;
                checked.bytes += p.sums.size;
            }
            Ok(_) => checked.problems.push(format!("{} {}: its pages, its checksums and its manifest disagree", m.backup, p.name)),
            Err(e) => checked.problems.push(format!("{} {}: {e}", m.backup, p.name)),
        }
        if !file.header.is_snapshot() {
            let before = offsite
                .iter()
                .rev()
                .filter(|o| backup_ltx::order(&o.backup) < backup_ltx::order(&m.backup))
                .find_map(|o| o.project(&p.name).filter(|c| c.pos().checksum == file.header.pre_apply_checksum).map(|c| (o, c)));
            match before {
                Some(pair) => todo.push(pair),
                None => checked.problems.push(format!("{} {}: follows on from a copy that is not offsite", m.backup, p.name)),
            }
        }
    }
    checked.backups = seen.iter().map(|(b, _)| b.clone()).collect::<std::collections::HashSet<_>>().len();
    Ok(checked)
}

// ------------------------------------------------------------------ status

/// One offsite job at a time: copying, checking or fetching.
static BUSY: Mutex<Option<&'static str>> = Mutex::new(None);

/// Held while one runs.
pub struct Busy;

impl Busy {
    pub fn begin(what: &'static str) -> Result<Busy> {
        let mut busy = BUSY.lock().expect("offsite busy");
        if let Some(other) = *busy {
            return Err(Error::Conflict(format!("offsite backups are busy {other}")));
        }
        *busy = Some(what);
        Ok(Busy)
    }
}

impl Drop for Busy {
    fn drop(&mut self) {
        *BUSY.lock().expect("offsite busy") = None;
    }
}

/// What is running now: `copying`, `checking` or `fetching`.
pub fn running() -> Option<&'static str> {
    *BUSY.lock().expect("offsite busy")
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct LastRun {
    pub at: String,
    pub ok: bool,
    pub message: String,
}

/// The last copy, check and fetch, and when a copy last worked: kept, so a restart does not forget them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Status {
    pub copy: Option<LastRun>,
    pub last_copied: Option<String>,
    pub verify: Option<LastRun>,
    pub fetch: Option<LastRun>,
}

pub async fn status(projects: &crate::projects::Projects) -> Result<Status> {
    let raw = projects.control().await?.setting(STATUS).await?;
    Ok(raw.and_then(|r| serde_json::from_str(&r).ok()).unwrap_or_default())
}

/// How a job ended, kept.
pub async fn record(projects: &crate::projects::Projects, at: &str, what: &str, outcome: std::result::Result<&str, &str>) -> Result<()> {
    let mut status = status(projects).await?;
    let run = Some(LastRun { at: at.to_string(), ok: outcome.is_ok(), message: outcome.unwrap_or_else(|e| e).to_string() });
    match what {
        "copy" => {
            if outcome.is_ok() {
                status.last_copied = Some(at.to_string());
            }
            status.copy = run;
        }
        "verify" => status.verify = run,
        _ => status.fetch = run,
    }
    projects.control().await?.put_setting(STATUS, &serde_json::to_string(&status).map_err(err)?).await
}

/// Copy now, as the schedule does after each backup: every backup not offsite yet, the outcome kept.
pub async fn copy_now(projects: &crate::projects::Projects, sys: &crate::sys::Sys) -> Result<Copied> {
    let _busy = Busy::begin("copying")?;
    copy_kept(projects, sys).await
}

/// `copy_now` for a caller already holding `Busy`.
pub async fn copy_kept(projects: &crate::projects::Projects, sys: &crate::sys::Sys) -> Result<Copied> {
    let outcome = async {
        let remote = Remote::open(&settings(projects).await?, true).await?;
        copy(&remote, &projects.snapshots_dir(), &sys.clock.now()).await
    }
    .await;
    let message = match &outcome {
        Ok(c) => Ok(c.summary()),
        Err(e) => Err(e.to_string()),
    };
    record(projects, &sys.clock.now(), "copy", message.as_deref().map_err(|e| e.as_str())).await?;
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seal(key: &[u8; 32], name: &str, data: &[u8], piece: usize) -> Vec<u8> {
        let (mut sealer, mut out) = Sealer::new(key, name);
        for p in data.chunks(piece.max(1)) {
            sealer.push(p, &mut out);
        }
        sealer.finish(&mut out);
        out
    }

    fn open(key: &[u8; 32], name: &str, sealed: &[u8], piece: usize) -> Result<Vec<u8>> {
        let mut opener = Opener::new(key, name);
        let mut out = Vec::new();
        for p in sealed.chunks(piece.max(1)) {
            opener.push(p, &mut out)?;
        }
        opener.finish(&mut out)?;
        Ok(out)
    }

    #[test]
    fn what_is_sealed_opens_whatever_the_pieces() {
        let key = [7u8; 32];
        for len in [0, 1, CHUNK - 1, CHUNK, CHUNK + 1, 2 * CHUNK, 2 * CHUNK + 5] {
            let data: Vec<u8> = (0..len).map(|i| (i * 31 % 251) as u8).collect();
            for piece in [1000, 65_536, CHUNK + 3] {
                let sealed = seal(&key, "b/x", &data, piece);
                assert_eq!(open(&key, "b/x", &sealed, piece / 2 + 7).unwrap(), data, "{len} in pieces of {piece}");
            }
        }
    }

    #[test]
    fn a_sealed_object_changed_cut_renamed_or_with_another_key_does_not_open() {
        let key = [7u8; 32];
        let data: Vec<u8> = (0..(2 * CHUNK + 100)).map(|i| i as u8).collect();
        let sealed = seal(&key, "b/x", &data, 4096);
        let mut flipped = sealed.clone();
        flipped[HEADER + 10] ^= 1;
        assert!(open(&key, "b/x", &flipped, 4096).is_err(), "a byte changed");
        // Cut after a whole chunk: what is left is whole chunks, none marked last.
        assert!(open(&key, "b/x", &sealed[..HEADER + CHUNK + TAG], 4096).is_err(), "cut short");
        assert!(open(&key, "b/y", &sealed, 4096).is_err(), "under another name");
        assert!(open(&[8u8; 32], "b/x", &sealed, 4096).is_err(), "another key");
        assert_ne!(&seal(&key, "b/x", &data, 4096)[HEADER..HEADER + 64], &sealed[HEADER..HEADER + 64], "a fresh salt each time");
    }

    #[test]
    fn a_secret_never_comes_back_out() {
        let settings = Settings { bucket: "b".into(), access_key_id: "id".into(), secret_access_key: "s3cret".into(), passphrase: "words".into(), ..Default::default() };
        let public = settings.public().to_string();
        assert!(!public.contains("s3cret") && !public.contains("words"), "{public}");
        assert!(settings.public()["hasSecret"].as_bool().unwrap());
    }

    #[test]
    fn r2_is_addressed_by_path_in_its_auto_region() {
        let settings = Settings { endpoint: "https://acc.r2.cloudflarestorage.com/".into(), bucket: "b".into(), prefix: "/glidedeck/".into(), ..Default::default() };
        let bucket = settings.bucket();
        assert_eq!((bucket.endpoint.as_str(), bucket.region.as_str(), bucket.virtual_hosted), ("https://acc.r2.cloudflarestorage.com", "auto", false));
        assert_eq!(settings.root(), "glidedeck/");
        assert_eq!(Settings::default().bucket().region, "us-east-1");
    }
}
