//! Build plugins: an app's `plugins/` folder, teaching Sluurp file types it
//! doesn't know.
//!
//! ```ts
//! // plugins/yaml.ts
//! export const extensions = [".yaml", ".yml"];
//! export function transform(source: string, path: string) {
//!   return `export default ${JSON.stringify(Sluurp.YAML.parse(source))};`;
//! }
//! ```
//!
//! A module whose extension a plugin claims is handed to its `transform`,
//! and what that gives back is served as the module: JavaScript, or
//! TypeScript and JSX, which are compiled as any other module is. The same
//! happens when the app is bundled for production, since the bundler loads
//! modules through the server. What a plugin made is kept until the file or
//! the plugin changes.
//!
//! A plugin runs in a Bun worker, as server code does, with its limits: the
//! web's globals, `fetch` and `Sluurp`, but none of the app's data (its host
//! calls are held to `host_for_plugins`). It is one file; what it needs, it
//! carries.
//!
//! Or it is written in any language that compiles to WebAssembly (Rust, Go,
//! Zig, C): a plugin imports its own `./engine.wasm` as any of its files, and
//! gets the module compiled by `Sluurp.wasm` (on Wasmtime, as machine code),
//! to `call(name, …numbers)` or to `run({ stdin })` as a WASI program that
//! reads its input and writes its answer. The module is as sandboxed as the
//! rest: its own memory and what it is handed, for as long as it needs.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};

struct Plugin {
    file: PathBuf,
    source: String,
    extensions: Vec<String>,
}

/// The plugins of an app, by its folder: read again when a file there changes.
static KNOWN: LazyLock<Mutex<HashMap<PathBuf, (u64, Vec<std::sync::Arc<Plugin>>)>>> = LazyLock::new(Default::default);
/// What a plugin made, by the plugin, the file and its text.
static MADE: LazyLock<Mutex<HashMap<u64, Result<String, String>>>> = LazyLock::new(Default::default);

fn hash(parts: &[&str]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    parts.hash(&mut h);
    h.finish()
}

/// A folder's plugin files and when each last changed, as one number.
fn stamp(dir: &Path) -> Option<(u64, Vec<PathBuf>)> {
    if !crate::vfs::is_dir(dir) {
        return None;
    }
    let mut files: Vec<PathBuf> = crate::vfs::read_dir(dir)
        .into_iter()
        .filter(|e| !e.is_dir())
        .map(|e| e.path())
        .filter(|p| matches!(p.extension().and_then(|e| e.to_str()), Some("js" | "ts" | "mjs")))
        .collect();
    files.sort();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for f in &files {
        f.hash(&mut h);
        crate::vfs::modified(f).hash(&mut h);
    }
    Some((h.finish(), files))
}

/// An app's installed plugins (see `plugin_registry`): each one's main file, in its own folder.
fn installed(root: &Path) -> Vec<PathBuf> {
    let lock: serde_json::Value = crate::vfs::read_to_string(&root.join(crate::vfs::LOCK)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let mut out: Vec<PathBuf> = lock["plugins"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(name, v)| v["main"].as_str().map(|m| root.join("plugins").join(name).join(m)))
        .filter(|p| crate::vfs::is_file(p))
        .collect();
    // A plugin's folder put there without being installed (copied, or from a plugins' repository beside it): its own
    // `plugin.json` says which file is its main one.
    for entry in crate::vfs::read_dir(&root.join("plugins")) {
        let manifest: serde_json::Value = crate::vfs::read_to_string(&entry.path().join("plugin.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        if let Some(main) = manifest["main"].as_str().filter(|_| crate::plugin_calls::active(root, &entry.file_name().to_string_lossy())) {
            let file = entry.path().join(main);
            if crate::vfs::is_file(&file) && !out.contains(&file) {
                out.push(file);
            }
        }
    }
    out
}

fn plugins(root: &Path) -> Vec<std::sync::Arc<Plugin>> {
    let dir = root.join("plugins");
    let Some((now, mut files)) = stamp(&dir) else { return Vec::new() };
    // The app's own one-file plugins, then those installed, each in its folder.
    let installed = installed(root);
    let now = {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        now.hash(&mut h);
        for f in &installed {
            f.hash(&mut h);
            crate::vfs::modified(f).hash(&mut h);
        }
        crate::vfs::modified(&root.join(crate::vfs::LOCK)).hash(&mut h);
        h.finish()
    };
    files.extend(installed);
    if let Some((was, list)) = KNOWN.lock().expect("plugins").get(root)
        && *was == now
    {
        return list.clone();
    }
    let list: Vec<std::sync::Arc<Plugin>> = files
        .into_iter()
        .filter_map(|file| {
            let raw = crate::vfs::read_to_string(&file).ok()?;
            // As written: the host imports the file itself, and Bun compiles it.
            let source = raw;
            let extensions = match call_file(Some(&file), &source, "extensions", None, None) {
                Ok(serde_json::Value::Array(list)) => list.iter().filter_map(|e| e.as_str().map(|s| s.to_ascii_lowercase())).collect(),
                Ok(_) => Vec::new(),
                Err(e) => {
                    tracing::warn!(plugin = %file.display(), "plugin not loaded: {e}");
                    Vec::new()
                }
            };
            Some(std::sync::Arc::new(Plugin { file, source, extensions }))
        })
        .collect();
    KNOWN.lock().expect("plugins").insert(root.to_path_buf(), (now, list.clone()));
    list
}

/// Whether some plugin of the app claims `path`'s extension.
pub fn claims(root: &Path, path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    plugins(root).iter().any(|p| p.extensions.iter().any(|e| lower.ends_with(e.as_str())))
}

/// The module a plugin makes of `path`, or why it could not.
pub fn transform(root: &Path, path: &str, source: &str) -> Option<Result<String, String>> {
    let lower = path.to_ascii_lowercase();
    let plugin = plugins(root).into_iter().find(|p| p.extensions.iter().any(|e| lower.ends_with(e.as_str())))?;
    let key = hash(&[&plugin.source, path, source]);
    if let Some(made) = MADE.lock().expect("made").get(&key) {
        return Some(made.clone());
    }
    let made = match call_file(Some(&plugin.file), &plugin.source, "transform", None, Some(serde_json::json!([source, path]))) {
        Ok(serde_json::Value::String(code)) => Ok(code),
        Ok(serde_json::Value::Object(o)) if o.get("code").is_some_and(|c| c.is_string()) => Ok(o["code"].as_str().unwrap_or("").to_string()),
        Ok(other) => Err(format!("{}: transform gave {other}, not code", plugin.file.display())),
        Err(e) => Err(format!("{}: {e}", plugin.file.display())),
    };
    MADE.lock().expect("made").insert(key, made.clone());
    Some(made)
}

/// The source of every plugin of an app that exports `name` (`invoiceFormat`, say), by its file.
pub fn exporting(root: &Path, name: &str) -> Vec<(PathBuf, String)> {
    plugins(root)
        .into_iter()
        .filter(|p| p.source.contains(name))
        .map(|p| (p.file.clone(), p.source.clone()))
        .collect()
}

/// Run a plugin and read one of its exports: as it is (`extensions`), a function of it called with `args`
/// (`transform`), or a method of an exported object (`invoiceFormat.build`). Plain data in, plain data out.
pub fn call(source: &str, export: &str, method: Option<&str>, args: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
    call_file(None, source, export, method, args)
}

/// The same, for a plugin's file: its imports resolved (`plugin:name`, `plugin:name@^1/util.ts`, its own
/// `./files`), each from the version installed.
pub fn call_file(file: Option<&Path>, source: &str, export: &str, method: Option<&str>, args: Option<serde_json::Value>) -> Result<serde_json::Value, String> {
    if !crate::functions::bun::active() {
        return Err(crate::functions::bun::absent().to_string());
    }
    // On Bun: the call in a worker, its host calls held to what a build plugin may do.
    let bridge: crate::functions::bun::Bridge = std::sync::Arc::new(host_for_plugins);
    let job = serde_json::json!({
        "kind": "plugin",
        "name": file.map(|f| f.to_string_lossy().replace('\\', "/")).unwrap_or_else(|| "plugin".into()),
        "file": file.map(|f| f.to_string_lossy().replace('\\', "/")),
        "appRoot": file.and_then(plugins_dir_of).and_then(|d| d.parent().map(|p| p.to_string_lossy().to_string())),
        "source": source,
        "export": export,
        "method": method,
        "args": args,
    });
    let said = crate::functions::bun::job_blocking(job, bridge)?;
    let said: serde_json::Value = serde_json::from_str(&said).map_err(|e| e.to_string())?;
    match said.get("thrown").and_then(|t| t.as_str()) {
        Some(why) => Err(why.to_string()),
        None => Ok(said.get("value").cloned().unwrap_or(serde_json::Value::Null)),
    }
}

/// What a build plugin may ask of the host: hashes, randomness, the formats and WebAssembly, nothing of the data.
fn host_for_plugins(request: String) -> String {
    let call: serde_json::Value = serde_json::from_str(&request).unwrap_or_default();
    let op = call["op"].as_str().unwrap_or("");
    let allowed = matches!(op, "random" | "digest" | "hmac" | "log" | "fetchCheck") || op.starts_with("yaml.") || op.starts_with("toml.") || op.starts_with("json5.") || op.starts_with("xml.") || op.starts_with("wasm.");
    if !allowed {
        return serde_json::json!({ "ok": false, "error": format!("a build plugin can't use {op}") }).to_string();
    }
    let db: std::sync::Arc<dyn crate::storage::Storage> = NOBODY.clone();
    crate::webapi::handle(&db, &tokio::runtime::Handle::try_current().unwrap_or_else(|_| RUNTIME.handle().clone()), None, &request)
        .unwrap_or_else(|| serde_json::json!({ "ok": false, "error": "unknown" }))
        .to_string()
}

/// The app's `plugins/` folder a plugin file is in.
fn plugins_dir_of(file: &Path) -> Option<PathBuf> {
    file.ancestors().find(|a| a.file_name().is_some_and(|n| n == "plugins")).map(Path::to_path_buf)
}

/// A database for plugins' host calls, which use none of it.
static NOBODY: LazyLock<std::sync::Arc<dyn crate::storage::Storage>> = LazyLock::new(|| {
    std::sync::Arc::new(crate::storage::sqlite::SqliteStore::open_in_memory(crate::sys::Sys::production()).expect("an in-memory database"))
});
static RUNTIME: LazyLock<tokio::runtime::Runtime> = LazyLock::new(|| tokio::runtime::Builder::new_current_thread().build().expect("a runtime"));
