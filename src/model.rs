//! A language model, given by a plugin of the app: Sluurp calls no provider itself.
//!
//! ```text
//! plugins/<p>/model.ts   READY → whether a model is set up
//!                        JSON { system, prompt, schema } → JSON shaped by the schema
//!                        STEP { system, messages, prompt?, results, tools } → { messages, text, calls }
//!                        EMBED { texts, query } → { kind, vectors }, or null when it has no embeddings model
//! ```
//!
//! Sluurp's `ai` plugin is one. With none installed, or none set up, there is no model: `ctx.ai` answers null,
//! search by meaning compares words, and an agent says there is no model.

use crate::error::{Error, Result};
use crate::storage::Storage;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, Weak};

type Known = (Weak<dyn Storage>, PathBuf, String);
/// Each project's database, with the folder of the app it serves and its name: what a plugin is asked from.
static APPS: LazyLock<Mutex<std::collections::HashMap<usize, Known>>> = LazyLock::new(Default::default);

fn key(db: &dyn Storage) -> usize {
    db as *const dyn Storage as *const () as usize
}

/// Say which app `db` serves, so its plugin's model can be asked from anywhere holding the database.
pub fn serve(db: &Arc<dyn Storage>, root: Option<PathBuf>, project: &str) {
    let Some(root) = root else { return };
    if let Ok(mut all) = APPS.lock() {
        all.entry(key(db.as_ref())).or_insert_with(|| (Arc::downgrade(db), root, project.to_string()));
    }
}

/// The plugin with a `model.ts`, and where to ask it.
fn provider(db: &dyn Storage) -> Option<(Arc<dyn Storage>, PathBuf, String, String)> {
    let (weak, root, project) = APPS.lock().ok()?.get(&key(db)).cloned()?;
    let db = weak.upgrade()?;
    let plugin = crate::plugin_calls::installed(&root).into_iter().find(|p| ["ts", "js"].iter().any(|e| crate::vfs::is_file(&root.join("plugins").join(p).join(format!("model.{e}")))))?;
    Some((db, root, project, plugin))
}

async fn ask(db: &dyn Storage, method: &str, body: Value) -> Result<Option<Value>> {
    let Some((db, root, project, plugin)) = provider(db) else { return Ok(None) };
    crate::plugin_calls::answer(db, &root, &project, &plugin, "model", method, body).await.map(Some)
}

/// Whether a model is set up.
pub async fn ready(db: &dyn Storage) -> bool {
    matches!(ask(db, "READY", Value::Null).await, Ok(Some(Value::Bool(true))))
}

/// JSON shaped by `schema`, or `None` when there is no model.
pub async fn json(db: &dyn Storage, system: &str, prompt: &str, schema: &Value) -> Result<Option<Value>> {
    if !ready(db).await {
        return Ok(None);
    }
    ask(db, "JSON", json!({ "system": system, "prompt": prompt, "schema": schema })).await
}

/// One turn of an agent whose tools are the caller's: `{ messages, text, calls }`.
pub async fn step(db: &dyn Storage, asked: Value) -> Result<Value> {
    ask(db, "STEP", asked).await?.ok_or_else(|| Error::Conflict("no model: install the ai plugin and set it up".into()))
}

/// Vectors for texts and what made them, or `None` when no embeddings model is set up.
pub async fn embed(db: &dyn Storage, texts: &[String], query: bool) -> Result<Option<(String, Vec<Vec<f32>>)>> {
    let Some(got) = ask(db, "EMBED", json!({ "texts": texts, "query": query })).await? else { return Ok(None) };
    if got.is_null() {
        return Ok(None);
    }
    let kind = got["kind"].as_str().unwrap_or("").to_string();
    let vectors: Vec<Vec<f32>> = got["vectors"].as_array().into_iter().flatten()
        .map(|v| v.as_array().into_iter().flatten().filter_map(Value::as_f64).map(|x| x as f32).collect())
        .collect();
    if kind.is_empty() || vectors.len() != texts.len() {
        return Err(Error::Other(anyhow::anyhow!("embeddings: {} vectors for {} texts", vectors.len(), texts.len())));
    }
    Ok(Some((kind, vectors)))
}

/// The models on this machine a plugin cannot look for itself (`ctx.models.files()`): GGUF embeddings files
/// (LM Studio's and Hugging Face's folders), which a plugin can run itself (`Sluurp.wasm.keep`), and what is downloaded but needs a server started.
pub fn files() -> Value {
    let embedding = |name: &str| {
        let n = name.to_lowercase();
        ["embed", "bge", "e5-", "minilm", "gte-", "nomic"].iter().any(|k| n.contains(k))
    };
    let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME")).map(PathBuf::from) else { return json!([]) };
    let mut found: Vec<Value> = Vec::new();
    let mut ggufs = Vec::new();
    let mut walk = vec![(home.join(".lmstudio"), 0usize), (home.join(".cache").join("huggingface").join("hub"), 0)];
    while let Some((dir, depth)) = walk.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let path = e.path();
            if path.is_dir() && depth < 6 {
                walk.push((path, depth + 1));
            } else if path.extension().is_some_and(|x| x.eq_ignore_ascii_case("gguf")) && embedding(&path.to_string_lossy()) {
                ggufs.push(path);
            }
        }
    }
    ggufs.sort();
    ggufs.dedup_by(|a, b| a.file_name() == b.file_name());
    for path in ggufs {
        let name = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        found.push(json!({ "source": "Sluurp", "base_url": "", "id": path.to_string_lossy(), "name": name, "kind": "embeddings", "served": true, "here": true }));
    }
    let listed = |dir: PathBuf, depth: usize| -> Vec<String> {
        let mut out = Vec::new();
        let Ok(owners) = std::fs::read_dir(&dir) else { return out };
        for owner in owners.flatten().filter(|e| e.path().is_dir()) {
            let owner_name = owner.file_name().to_string_lossy().to_string();
            if depth == 1 {
                out.push(owner_name);
                continue;
            }
            for model in std::fs::read_dir(owner.path()).into_iter().flatten().flatten().filter(|e| e.path().is_dir()) {
                out.push(format!("{owner_name}/{}", model.file_name().to_string_lossy()));
            }
        }
        out
    };
    // Where LM Studio keeps its downloads, which may have been moved.
    let studio = std::fs::read_to_string(home.join(".lmstudio").join("settings.json"))
        .ok()
        .and_then(|t| serde_json::from_str::<Value>(&t).ok())
        .and_then(|v| v["downloadsFolder"].as_str().map(PathBuf::from))
        .unwrap_or_else(|| home.join(".lmstudio").join("models"));
    for id in listed(studio, 2) {
        found.push(json!({ "source": "LM Studio", "base_url": "http://localhost:1234/v1", "id": id, "kind": if embedding(&id) { "embeddings" } else { "chat" }, "served": false }));
    }
    for dir in listed(home.join(".cache").join("huggingface").join("hub"), 1) {
        let Some(id) = dir.strip_prefix("models--").map(|d| d.replacen("--", "/", 1)) else { continue };
        found.push(json!({ "source": "Hugging Face", "base_url": "", "id": id, "kind": if embedding(&id) { "embeddings" } else { "chat" }, "served": false }));
    }
    Value::Array(found)
}
