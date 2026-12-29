//! An app's plugins, in memory: their files kept in the database (`_plugin_files`), read from memory.
//!
//! An app says which plugins it wants in its package.json; the server keeps what it installed (`_plugins.json`, the store's own) and their files, not the app's
//! folder. They are rows of `_plugin_files` (the app, the file's path from the app, its bytes), so a swarm has them on
//! every node as it has any data, and they are read from memory here, loaded whole when an app is served and again
//! when they change (`changed`). A sealed plugin is kept as it was released: its encrypted bundle and what describes
//! it, never its code (opened in memory with the server's key, see `sealed`).
//!
//! A plugin being made (its folder linked into the app's `plugins/`, a junction or a symlink) is read where it really
//! is, so an edit is seen at once. A plugin folder of an app from before this store, a real folder, is taken into
//! the store when the app is first served (`adopt`), and read from the store after.
//!
//! Every reader of a plugin's files goes through `read`, `is_file`, `is_dir` and `read_dir`: the same answers the
//! file system gave when the files were there.

use crate::storage::Storage;
use base64::Engine;
use serde_json::json;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, RwLock};

/// The table the files are kept in: a swarm has it on every node.
pub const TABLE: &str = "_plugin_files";
/// A dev tool's files (`"dev": true`: the Storyboard, Hawkeye), kept on the server it was installed on only, in the
/// node's own file (see `storage::node`): a swarm is production, and does not take them.
pub const LOCAL_TABLE: &str = "__plugin_files_local";
/// Made as a project opens.
pub const SCHEMA: &str = "CREATE TABLE IF NOT EXISTS _plugin_files (app TEXT NOT NULL, path TEXT NOT NULL, data TEXT NOT NULL, PRIMARY KEY (app, path));
UPDATE OR IGNORE _plugin_files SET path = '_plugins.json' WHERE path = 'sluurp-plugins.json';";
/// What is installed: each plugin's version, where from, its files' checksums. Kept in the store with their files, never in the app.
pub const LOCK: &str = "_plugins.json";

/// An app's plugin files: each path from the app's folder (`plugins/blocks/client/index.ts`) and its bytes.
type Files = BTreeMap<String, Arc<[u8]>>;

struct App {
    /// Counted up each time its files are read again from the store: what `modified` says of them.
    generation: u64,
    db: Arc<dyn Storage>,
    /// The app as the store names it: its folder, the same on every node of a swarm only by name, so the mount.
    key: String,
    files: Files,
}

/// Whether the served apps' plugins have been read, once, at start: what reads them before (Bun's admin) waits.
static LOADED: LazyLock<tokio::sync::watch::Sender<bool>> = LazyLock::new(|| tokio::sync::watch::channel(false).0);

/// The served apps' plugins read: said once, at start.
pub fn loaded() {
    LOADED.send_replace(true);
}

/// Until the served apps' plugins have been read.
pub async fn wait_loaded() {
    let mut seen = LOADED.subscribe();
    let _ = seen.wait_for(|v| *v).await;
}

/// The apps served here, by their folder.
static APPS: LazyLock<RwLock<HashMap<PathBuf, App>>> = LazyLock::new(Default::default);

fn b64() -> base64::engine::GeneralPurpose {
    base64::engine::general_purpose::STANDARD
}

/// The app folder `path` is in, when it is a served app's, and the path from it (`plugins/…`).
fn within(path: &Path) -> Option<(PathBuf, String)> {
    let apps = APPS.read().expect("vfs");
    let path = clean(path);
    apps.keys().find_map(|root| {
        let rel = path.strip_prefix(root).ok()?.to_string_lossy().replace('\\', "/");
        (rel == "plugins" || rel.starts_with("plugins/") || rel == LOCK).then(|| (root.clone(), rel))
    })
}

fn clean(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Whether a plugin of the app is read from the disk: linked in (a junction or a symlink to its own folder), or one
/// of the app's own one-file plugins (`plugins/yaml.ts`), which are its source as any other file of it is.
fn linked(root: &Path, rel: &str) -> bool {
    let Some(name) = rel.strip_prefix("plugins/").and_then(|r| r.split('/').next()).filter(|n| !n.is_empty()) else { return false };
    let dir = root.join("plugins").join(name);
    std::fs::symlink_metadata(&dir).is_ok_and(|m| m.file_type().is_symlink() || is_junction(&dir) || m.is_file())
}

#[cfg(windows)]
fn is_junction(dir: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    // A junction is a reparse point that is not a symlink.
    std::fs::symlink_metadata(dir).is_ok_and(|m| m.file_attributes() & 0x400 != 0)
}
#[cfg(not(windows))]
fn is_junction(_: &Path) -> bool {
    false
}

/// A plugin's file: from memory, or the disk for a linked plugin and anything outside an app's plugins.
pub fn read(path: &Path) -> std::io::Result<Vec<u8>> {
    match within(path) {
        Some((root, rel)) if !linked(&root, &rel) => {
            let stored = APPS.read().expect("vfs").get(&root).and_then(|a| a.files.get(&rel).map(|b| b.to_vec()));
            stored.ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, format!("{rel} is not installed")))
        }
        _ => std::fs::read(path),
    }
}

/// The same, as text.
pub fn read_to_string(path: &Path) -> std::io::Result<String> {
    String::from_utf8(read(path)?).map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))
}

pub fn is_file(path: &Path) -> bool {
    match within(path) {
        Some((root, rel)) if !linked(&root, &rel) => {
            APPS.read().expect("vfs").get(&root).is_some_and(|a| a.files.contains_key(&rel))
        }
        _ => path.is_file(),
    }
}

pub fn is_dir(path: &Path) -> bool {
    match within(path) {
        Some((root, rel)) if !linked(&root, &rel) => {
            let prefix = format!("{rel}/");
            let stored = APPS.read().expect("vfs").get(&root).is_some_and(|a| a.files.keys().any(|k| k.starts_with(&prefix)));
            stored || (rel == "plugins" && root.join("plugins").is_dir())
        }
        _ => path.is_dir(),
    }
}

/// When a file last changed, as a number to compare: for one from the store, its app's files' generation (they are
/// read again whole); otherwise the disk's time.
pub fn modified(path: &Path) -> Option<u64> {
    match within(path) {
        Some((root, rel)) if !linked(&root, &rel) => {
            let apps = APPS.read().expect("vfs");
            let app = apps.get(&root)?;
            let generation = app.generation;
            let stored = app.files.contains_key(&rel) || rel == "plugins";
            stored.then_some(generation)
        }
        _ => {
            let at = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
            Some(at.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as u64).unwrap_or(0))
        }
    }
}

pub fn exists(path: &Path) -> bool {
    is_file(path) || is_dir(path)
}

/// One thing a folder holds, as `std::fs::DirEntry` says it.
#[derive(Debug, Clone)]
pub struct Entry {
    path: PathBuf,
    dir: bool,
}

impl Entry {
    pub fn path(&self) -> PathBuf {
        self.path.clone()
    }
    pub fn file_name(&self) -> std::ffi::OsString {
        self.path.file_name().map(|n| n.to_os_string()).unwrap_or_default()
    }
    pub fn is_dir(&self) -> bool {
        self.dir
    }
}

/// What a folder holds. A plugin's folder, from memory (and the linked ones beside them in `plugins/`); anything else
/// from the disk.
pub fn read_dir(path: &Path) -> Vec<Entry> {
    let from_disk = || {
        std::fs::read_dir(path)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| Entry { path: e.path(), dir: e.path().is_dir() })
            .collect::<Vec<_>>()
    };
    let Some((root, rel)) = within(path) else { return from_disk() };
    if linked(&root, &rel) {
        return from_disk();
    }
    let prefix = format!("{rel}/");
    let mut seen = BTreeMap::new();
    if let Some(app) = APPS.read().expect("vfs").get(&root) {
        for key in app.files.keys().filter(|k| k.starts_with(&prefix)) {
            let rest = &key[prefix.len()..];
            let (first, deeper) = match rest.split_once('/') {
                Some((first, _)) => (first, true),
                None => (rest, false),
            };
            seen.entry(first.to_string()).and_modify(|d: &mut bool| *d |= deeper).or_insert(deeper);
        }
    }
    // The linked plugins, beside the stored ones.
    if rel == "plugins" {
        for entry in from_disk() {
            let name = entry.file_name().to_string_lossy().to_string();
            if linked(&root, &format!("plugins/{name}")) {
                seen.insert(name, entry.dir);
            }
        }
    }
    seen.into_iter().map(|(name, dir)| Entry { path: path.join(name), dir }).collect()
}

/// Every file of the app's stored plugins: its path from the app's folder, and its bytes.
pub fn files(root: &Path) -> Vec<(String, Arc<[u8]>)> {
    APPS.read().expect("vfs").get(&clean(root)).map(|a| a.files.iter().map(|(k, v)| (k.clone(), v.clone())).collect()).unwrap_or_default()
}

/// A stored plugin's file asked for by its address (`/plugins/blocks/client/x.css`, or under a mount's prefix): answered
/// from memory, before the file service that reads the disk. `(root, prefix)` is the app's folder and where it is
/// served ("" at `/`, `/<name>` for a mount).
pub async fn serve_files(
    axum::extract::State((root, prefix)): axum::extract::State<(PathBuf, String)>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let path = request.uri().path().to_string();
    if let Some(rel) = path.strip_prefix(&prefix).and_then(|p| p.strip_prefix('/')).filter(|r| r.starts_with("plugins/"))
        && !rel.split('/').any(|p| p == ".." || p == "." || p.is_empty())
    {
        let file = root.join(rel);
        if !linked(&clean(&root), rel)
            && let Ok(bytes) = read(&file)
        {
            let kind = mime_guess::from_path(&file).first_or_octet_stream();
            return ([(axum::http::header::CONTENT_TYPE, kind.as_ref().to_string())], bytes).into_response();
        }
    }
    next.run(request).await
}

/// A plugin's folder where a program can be started from it (a native plugin: see `native_plugins`): itself when it
/// is on the disk (linked, or not an app's), else its stored files written once to a folder of their own under the
/// temp folder, named by what they hold, so a new version is a new folder and two servers share one.
pub fn on_disk(dir: &Path) -> std::io::Result<PathBuf> {
    let Some((root, rel)) = within(dir) else { return Ok(dir.to_path_buf()) };
    if linked(&root, &rel) {
        return Ok(dir.to_path_buf());
    }
    let prefix = format!("{rel}/");
    let files: Vec<(String, Arc<[u8]>)> =
        APPS.read().expect("vfs").get(&root).map(|a| a.files.iter().filter(|(k, _)| k.starts_with(&prefix)).map(|(k, v)| (k[prefix.len()..].to_string(), v.clone())).collect()).unwrap_or_default();
    if files.is_empty() {
        return Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("{rel} is not installed")));
    }
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for (path, bytes) in &files {
        path.hash(&mut h);
        bytes.hash(&mut h);
    }
    let name = rel.rsplit('/').next().unwrap_or("plugin");
    let out = std::env::temp_dir().join(format!("sluurp-plugin-{name}-{:016x}", h.finish()));
    if !out.join(".complete").is_file() {
        let part = out.with_extension(format!("part{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&part);
        for (path, bytes) in &files {
            let to = part.join(path);
            std::fs::create_dir_all(to.parent().unwrap_or(&part))?;
            std::fs::write(&to, bytes)?;
            #[cfg(unix)]
            if path.starts_with("bin/") {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(&to, std::fs::Permissions::from_mode(0o755))?;
            }
        }
        std::fs::write(part.join(".complete"), b"")?;
        // Another server may have put it there first: theirs is the same.
        if std::fs::rename(&part, &out).is_err() {
            let _ = std::fs::remove_dir_all(&part);
        }
    }
    Ok(out)
}

/// The table, made where it is missing.
async fn ensure(db: &dyn Storage) -> crate::error::Result<()> {
    db.sql_script(SCHEMA).await
}

async fn load(db: &dyn Storage, key: &str) -> crate::error::Result<Files> {
    let rows = db
        .sql_rows(&format!("SELECT path, data FROM \"{TABLE}\" WHERE app = ?1 UNION ALL SELECT path, data FROM \"{LOCAL_TABLE}\" WHERE app = ?1"), vec![json!(key)])
        .await?;
    Ok(rows
        .into_iter()
        .filter_map(|r| {
            let path = r.get("path")?.as_str()?.to_string();
            let bytes = b64().decode(r.get("data")?.as_str()?).ok()?;
            Some((path, Arc::from(bytes)))
        })
        .collect())
}

/// Serve an app's plugins from the store: the table made, an old folder's plugins taken in (`adopt`), all loaded.
/// `key` names the app the same on every node ("" the app at `/`, else its mount).
pub async fn serve(root: &Path, key: &str, db: Arc<dyn Storage>) -> crate::error::Result<()> {
    let root = clean(root);
    APPS.write().expect("vfs").insert(root.clone(), App { generation: 0, db: db.clone(), key: key.to_string(), files: Files::new() });
    // A swarm's node that does not lead writes nothing: the table, and what the leader took in, come from the leader
    // (until they do, it serves none; each entry applied reads them again, see `changed_all`).
    if crate::swarm::data::follows() {
        let _ = changed(&root).await;
        return Ok(());
    }
    ensure(db.as_ref()).await?;
    adopt(&root).await?;
    changed(&root).await
}

/// An app's plugins no longer served from here: its database let go, for a command done with it before a server
/// of its own takes the data folder.
pub fn forget(root: &Path) {
    APPS.write().expect("vfs").remove(&clean(root));
}

/// Read the app's plugins again from the store: after an install, an update, a removal, or a swarm's change applied.
pub async fn changed(root: &Path) -> crate::error::Result<()> {
    let root = clean(root);
    let Some((db, key)) = APPS.read().expect("vfs").get(&root).map(|a| (a.db.clone(), a.key.clone())) else { return Ok(()) };
    let files = load(db.as_ref(), &key).await?;
    if let Some(app) = APPS.write().expect("vfs").get_mut(&root) {
        app.files = files;
        app.generation += 1;
    }
    Ok(())
}

/// Every served app's plugins read again (a swarm's entry touching `_plugin_files` applied).
pub async fn changed_all() {
    let roots: Vec<PathBuf> = APPS.read().expect("vfs").keys().cloned().collect();
    for root in roots {
        let _ = changed(&root).await;
    }
}

/// One plugin's files, as installed: what was there before is replaced whole. Each `(path from the plugin's folder,
/// bytes)`.
pub async fn put_plugin(root: &Path, name: &str, files: Vec<(String, Vec<u8>)>) -> crate::error::Result<()> {
    let root = clean(root);
    let Some((db, key)) = APPS.read().expect("vfs").get(&root).map(|a| (a.db.clone(), a.key.clone())) else {
        return Err(crate::error::Error::bad("this app's plugins are not served here"));
    };
    // A dev tool stays on this server; anything else goes to every node of a swarm.
    let dev = files
        .iter()
        .find(|(p, _)| p == "plugin.json")
        .and_then(|(_, b)| serde_json::from_slice::<serde_json::Value>(b).ok())
        .is_some_and(|m| m["dev"].as_bool() == Some(true));
    let table = if dev { LOCAL_TABLE } else { TABLE };
    let like = json!(format!("plugins/{name}/%"));
    let mut steps = vec![
        (format!("DELETE FROM \"{TABLE}\" WHERE app = ?1 AND path LIKE ?2"), vec![json!(key), like.clone()]),
        (format!("DELETE FROM \"{LOCAL_TABLE}\" WHERE app = ?1 AND path LIKE ?2"), vec![json!(key), like]),
    ];
    for (path, bytes) in files {
        steps.push((
            format!("INSERT OR REPLACE INTO \"{table}\" (app, path, data) VALUES (?1, ?2, ?3)"),
            vec![json!(key), json!(format!("plugins/{name}/{path}")), json!(b64().encode(bytes))],
        ));
    }
    db.sql_batch(steps).await?;
    changed(&root).await
}

/// A plugin taken out of the store.
pub async fn remove_plugin(root: &Path, name: &str) -> crate::error::Result<()> {
    put_plugin(root, name, Vec::new()).await
}

/// One file of the app's in the store, outside a plugin's folder: its lock.
pub async fn put_file(root: &Path, rel: &str, bytes: &[u8]) -> crate::error::Result<()> {
    let root = clean(root);
    let Some((db, key)) = APPS.read().expect("vfs").get(&root).map(|a| (a.db.clone(), a.key.clone())) else {
        return Err(crate::error::Error::bad("this app's plugins are not served here"));
    };
    db.sql_batch(vec![(format!("INSERT OR REPLACE INTO \"{TABLE}\" (app, path, data) VALUES (?1, ?2, ?3)"), vec![json!(key), json!(rel), json!(b64().encode(bytes))])]).await?;
    changed(&root).await
}

/// A plugin's folder's files, read from the disk: each path from it and its bytes; dot files and `node_modules` left.
pub fn folder_files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    fn walk(base: &Path, dir: &Path, out: &mut Vec<(String, Vec<u8>)>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = e.path();
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "node_modules" {
                continue;
            }
            if path.is_dir() {
                walk(base, &path, out);
            } else if let (Ok(bytes), Ok(rel)) = (std::fs::read(&path), path.strip_prefix(base)) {
                out.push((rel.to_string_lossy().replace('\\', "/"), bytes));
            }
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, &mut out);
    out
}

/// An app's plugin folders from before the store (real folders, not links) taken into it, then left alone: the store
/// answers for them from now on.
async fn adopt(root: &Path) -> crate::error::Result<()> {
    let plugins = root.join("plugins");
    for entry in std::fs::read_dir(&plugins).into_iter().flatten().flatten() {
        let dir = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        let rel = format!("plugins/{name}");
        // Any plugin's folder: one installed from the lock alone has no `plugin.json` of its own.
        if !dir.is_dir() || linked(root, &rel) {
            continue;
        }
        let stored = APPS.read().expect("vfs").get(root).map(|a| a.key.clone());
        let Some(key) = stored else { continue };
        let db = APPS.read().expect("vfs").get(root).map(|a| a.db.clone()).expect("served");
        let has = db
            .sql_rows(
                &format!("SELECT 1 FROM \"{TABLE}\" WHERE app = ?1 AND path LIKE ?2 UNION ALL SELECT 1 FROM \"{LOCAL_TABLE}\" WHERE app = ?1 AND path LIKE ?2 LIMIT 1"),
                vec![json!(key), json!(format!("{rel}/%"))],
            )
            .await?;
        if has.is_empty() {
            put_plugin(root, &name, folder_files(&dir)).await?;
            tracing::info!(plugin = %name, "taken into the plugin store");
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory_db() -> Arc<dyn Storage> {
        let db: Arc<dyn Storage> = Arc::new(crate::storage::sqlite::SqliteStore::open_in_memory(crate::sys::Sys::production()).unwrap());
        db
    }

    #[tokio::test]
    async fn a_plugin_is_read_from_memory_and_its_folder_listed() {
        let root = std::env::temp_dir().join(format!("sluurp-vfs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("plugins/old/admin")).unwrap();
        std::fs::write(root.join("plugins/old/plugin.json"), "{}").unwrap();
        std::fs::write(root.join("plugins/old/admin/x.tsx"), "x").unwrap();
        let db = memory_db();
        db.sql_script("CREATE TABLE IF NOT EXISTS _settings (key TEXT PRIMARY KEY, value TEXT)").await.ok();
        serve(&root, "", db).await.unwrap();
        // An old folder taken in.
        assert!(is_file(&root.join("plugins/old/admin/x.tsx")));
        put_plugin(&root, "blocks", vec![("plugin.json".into(), b"{}".to_vec()), ("client/index.ts".into(), b"export {}".to_vec())]).await.unwrap();
        assert_eq!(read_to_string(&root.join("plugins/blocks/client/index.ts")).unwrap(), "export {}");
        assert!(is_dir(&root.join("plugins/blocks/client")));
        assert!(!root.join("plugins/blocks").exists(), "nothing written to the app");
        let names: Vec<String> = read_dir(&root.join("plugins")).into_iter().map(|e| e.file_name().to_string_lossy().to_string()).collect();
        assert_eq!(names, ["blocks", "old"]);
        remove_plugin(&root, "blocks").await.unwrap();
        assert!(!is_file(&root.join("plugins/blocks/plugin.json")));
        let _ = std::fs::remove_dir_all(&root);
    }
}
