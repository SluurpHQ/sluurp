//! An app's configuration, per environment, the twelve-factor way: the same code everywhere, its settings
//! from the environment it runs in.
//!
//! Which environment: `SLUURP_ENV` (or `serve --env NAME`), any name — `development`, `test`, `acc`,
//! `production`, `demo` — and without one, `development` while developing and `production` otherwise.
//!
//! Where the values come from, each over the one before:
//!
//! ```text
//! .env                    shared by every environment (committed)
//! .env.<environment>      that environment's (committed)
//! .env.local              this machine's (never committed)
//! .env.<environment>.local
//! the admin               set in Settings → Environment, per environment
//! the process             real environment variables always win
//! ```
//!
//! Secrets are kept encrypted, as Jasypt writes them: `ENC(…)` is a value encrypted with the server's
//! master key (AES-256-GCM), in any `.env` file or kept by the admin, decrypted only as it is read.
//! `DEC(…)` in a file marks a value to encrypt: `sluurp env encrypt .env.production` rewrites each into
//! `ENC(…)`. The key is `SLUURP_MASTER_KEY` in the process's environment, never beside what it protects;
//! without it, one is made in the data directory (`master.key`), fine while developing and said so in the
//! admin.
//!
//! `.env.example` says what the app expects: each name, with a comment for what it is and `required` or
//! `secret` in it. Server code reads values as `ctx.env.NAME`; the browser gets only `PUBLIC_` ones
//! (`import.meta.env`, see `env`). Secrets are never shown back whole, in the admin or the API.

use crate::error::{Error, Result};
use axum::Json;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::RwLock;

static ROOT: RwLock<Option<PathBuf>> = RwLock::new(None);
static KEY_DIR: RwLock<Option<PathBuf>> = RwLock::new(None);

/// The data directory, when the command has one.
pub fn key_dir() -> Option<PathBuf> {
    KEY_DIR.read().ok().and_then(|d| d.clone())
}

/// Where the master key is kept when `SLUURP_MASTER_KEY` does not give one: the data directory.
pub fn set_key_dir(dir: &Path) {
    *KEY_DIR.write().expect("key dir") = Some(dir.to_path_buf());
}

/// Where the key came from: the process's environment (as it should be in production), or a file.
pub fn key_source() -> &'static str {
    if std::env::var("SLUURP_MASTER_KEY").is_ok_and(|k| !k.trim().is_empty()) { "environment" } else { "file" }
}

fn key_of(passphrase: &str) -> [u8; 32] {
    use sha2::Digest;
    sha2::Sha256::digest(passphrase.trim().as_bytes()).into()
}

/// A key's id, as `ENC(…)` names it: the first 8 hex digits of the SHA-256 of the key, which says which key
/// made a value without saying anything about the key.
pub fn key_id(key: &[u8; 32]) -> String {
    use sha2::Digest;
    sha2::Sha256::digest(key).iter().take(4).map(|b| format!("{b:02x}")).collect()
}

/// The master key: `SLUURP_MASTER_KEY` (any passphrase, made 32 bytes with SHA-256), else `master.key` in
/// the data directory, made the first time it is needed.
fn master_key() -> Result<[u8; 32]> {
    if let Ok(k) = std::env::var("SLUURP_MASTER_KEY")
        && !k.trim().is_empty()
    {
        return Ok(key_of(&k));
    }
    let dir = KEY_DIR.read().expect("key dir").clone().ok_or_else(|| Error::bad("no master key: set SLUURP_MASTER_KEY"))?;
    let file = dir.join("master.key");
    let text = match std::fs::read_to_string(&file) {
        Ok(t) => t,
        Err(_) => {
            let bytes: [u8; 32] = std::array::from_fn(|_| rand::random::<u8>());
            let t = base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes);
            std::fs::create_dir_all(&dir).map_err(|e| Error::Other(e.into()))?;
            std::fs::write(&file, &t).map_err(|e| Error::Other(e.into()))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600));
            }
            t
        }
    };
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, text.trim()).map_err(|_| Error::bad("master.key is not a key"))?;
    bytes.try_into().map_err(|_| Error::bad("master.key is not 32 bytes"))
}

/// Every key a value may have been made with: the master key, then `SLUURP_MASTER_KEY_OLD` (the one being
/// rotated away from), so values keep opening while they are encrypted again.
fn keys() -> Result<Vec<[u8; 32]>> {
    let mut all = vec![master_key()?];
    if let Ok(k) = std::env::var("SLUURP_MASTER_KEY_OLD")
        && !k.trim().is_empty()
    {
        all.push(key_of(&k));
    }
    Ok(all)
}

/// `ENC(v1:<key id>:<base64>)`: a value encrypted with the master key, a fresh nonce each time. `v1` is
/// AES-256-GCM, fixed by the version rather than said by the value, so a value can never ask for a weaker one.
pub fn encrypt(plain: &str) -> Result<String> {
    use aes_gcm::aead::{Aead, KeyInit};
    let key = master_key()?;
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(&key).map_err(|_| Error::bad("bad key"))?;
    let nonce: [u8; 12] = std::array::from_fn(|_| rand::random::<u8>());
    let sealed = cipher.encrypt(&nonce.into(), plain.as_bytes()).map_err(|_| Error::bad("could not encrypt"))?;
    let mut all = nonce.to_vec();
    all.extend(sealed);
    Ok(format!("ENC(v1:{}:{})", key_id(&key), base64::Engine::encode(&base64::engine::general_purpose::STANDARD, all)))
}

/// The value inside `ENC(…)`, or the value itself when it is not one.
pub fn decrypt(value: &str) -> Result<String> {
    use aes_gcm::aead::{Aead, KeyInit};
    let Some(inner) = value.strip_prefix("ENC(").and_then(|v| v.strip_suffix(')')) else {
        return Ok(value.to_string());
    };
    let mut parts = inner.trim().splitn(3, ':');
    let (Some(version), Some(kid), Some(body)) = (parts.next(), parts.next(), parts.next()) else {
        return Err(Error::bad("ENC(…) is not v1:<key>:<value>"));
    };
    if version != "v1" {
        return Err(Error::bad(format!("ENC({version}:…) is a version this server does not know")));
    }
    let all = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, body).map_err(|_| Error::bad("ENC(…) is not base64"))?;
    if all.len() < 13 {
        return Err(Error::bad("ENC(…) is too short"));
    }
    let Some(key) = keys()?.into_iter().find(|k| key_id(k) == kid) else {
        return Err(Error::bad(format!("ENC(…) was made with key {kid}, which this server does not have (its key is {})", key_id(&master_key()?))));
    };
    let cipher = aes_gcm::Aes256Gcm::new_from_slice(&key).map_err(|_| Error::bad("bad key"))?;
    let nonce: [u8; 12] = all[..12].try_into().expect("12 bytes");
    let plain = cipher.decrypt(&nonce.into(), &all[12..]).map_err(|_| Error::bad(format!("ENC(…) with key {kid} does not open: changed or damaged")))?;
    String::from_utf8(plain).map_err(|_| Error::bad("ENC(…) is not text"))
}

/// Encrypted again with the master key, when it was made with another (rotation).
pub fn reencrypt(value: &str) -> Result<Option<String>> {
    if !value.starts_with("ENC(") || value.contains(&format!("v1:{}:", key_id(&master_key()?))) {
        return Ok(None);
    }
    Ok(Some(encrypt(&decrypt(value)?)?))
}

/// Every value the admin keeps, in every environment, made with an old key, encrypted again; how many.
pub async fn rotate_kept(db: &dyn crate::storage::Storage) -> Result<usize> {
    let mut n = 0;
    for env in kept_envs(db).await {
        let key = admin_key(&env);
        let Some(value) = db.setting(&key).await? else { continue };
        let mut values: BTreeMap<String, String> = serde_json::from_str(&value).unwrap_or_default();
        let mut changed = false;
        for v in values.values_mut() {
            if let Some(e) = reencrypt(v)? {
                *v = e;
                changed = true;
                n += 1;
            }
        }
        if changed {
            db.put_setting(&key, &serde_json::to_string(&values).unwrap_or_default()).await?;
        }
    }
    Ok(n)
}

/// A `.env` file with each `DEC(…)` value made `ENC(…)`, everything else as it was; and how many.
pub fn encrypt_file(text: &str) -> Result<(String, usize)> {
    let re = regex::Regex::new(r"DEC\(([^)\n]*)\)").expect("pattern");
    let mut n = 0;
    let mut err = None;
    let out = re.replace_all(text, |c: &regex::Captures| match encrypt(&c[1]) {
        Ok(e) => {
            n += 1;
            e
        }
        Err(e) => {
            err = Some(e);
            c[0].to_string()
        }
    });
    match err {
        Some(e) => Err(e),
        None => Ok((out.into_owned(), n)),
    }
}
static NAME: RwLock<Option<String>> = RwLock::new(None);

/// The app whose files are read: the one served at `/`.
pub fn set_root(root: &Path) {
    *ROOT.write().expect("root") = Some(root.to_path_buf());
}

/// The environment chosen on the command line (`--env`), over `SLUURP_ENV`.
pub fn set_name(name: &str) {
    *NAME.write().expect("name") = Some(name.trim().to_lowercase());
}

/// The environment as chosen (`--env`, `SLUURP_ENV`), if it was.
pub fn chosen() -> Option<String> {
    NAME.read().expect("name").clone().filter(|n| !n.is_empty()).or_else(|| std::env::var("SLUURP_ENV").ok().map(|n| n.trim().to_lowercase()).filter(|n| !n.is_empty()))
}

/// The environment this server runs as.
pub fn environment() -> String {
    if let Some(n) = NAME.read().expect("name").clone().filter(|n| !n.is_empty()) {
        return n;
    }
    match std::env::var("SLUURP_ENV") {
        Ok(n) if !n.trim().is_empty() => n.trim().to_lowercase(),
        _ if crate::transpile::minifying() => "production".into(),
        _ => "development".into(),
    }
}

fn admin_key(env: &str) -> String {
    format!("config.values.{env}")
}

/// The environments the admin keeps values for.
const ENVS_SETTING: &str = "config.envs";

/// A value kept for an environment as Settings → Environment keeps it: encrypted when `secret`. For the CLI.
pub async fn keep(db: &dyn crate::storage::Storage, env: &str, name: &str, value: &str, secret: bool) -> Result<()> {
    let key = admin_key(env);
    let mut values: BTreeMap<String, String> = db.setting(&key).await.ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    values.insert(name.to_string(), if secret { encrypt(value)? } else { value.to_string() });
    db.put_setting(&key, &serde_json::to_string(&values).unwrap_or_default()).await?;
    let mut envs = kept_envs(db).await;
    if !envs.iter().any(|e| e == env) {
        envs.push(env.to_string());
        db.put_setting(ENVS_SETTING, &serde_json::to_string(&envs).unwrap_or_default()).await?;
    }
    Ok(())
}

async fn kept_envs(db: &dyn crate::storage::Storage) -> Vec<String> {
    db.setting(ENVS_SETTING).await.ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
}

/// `KEY=value` lines, as `.env` files have them: comments, `export`, quotes.
pub fn parse(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else { continue };
        let key = key.trim();
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        let value = value.trim();
        let value = if value.len() >= 2 && (value.starts_with('"') && value.ends_with('"') || value.starts_with('\'') && value.ends_with('\'')) {
            let inner = &value[1..value.len() - 1];
            if value.starts_with('"') { inner.replace("\\n", "\n") } else { inner.to_string() }
        } else {
            value.split(" #").next().unwrap_or(value).trim().to_string()
        };
        out.insert(key.to_string(), value);
    }
    out
}

/// What `.env.example` says the app expects: each name, what it is, and whether it is required or secret.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct Expected {
    pub name: String,
    pub about: String,
    pub required: bool,
    pub secret: bool,
    pub example: String,
}

pub fn expected(root: &Path) -> Vec<Expected> {
    let Ok(text) = std::fs::read_to_string(root.join(".env.example")) else { return Vec::new() };
    let mut out = Vec::new();
    let mut about = Vec::new();
    for line in text.lines() {
        let t = line.trim();
        if let Some(c) = t.strip_prefix('#') {
            about.push(c.trim().to_string());
            continue;
        }
        if t.is_empty() {
            about.clear();
            continue;
        }
        let t = t.strip_prefix("export ").unwrap_or(t);
        let Some((name, example)) = t.split_once('=') else { continue };
        let words = about.join(" ");
        let lower = words.to_lowercase();
        out.push(Expected {
            name: name.trim().to_string(),
            required: lower.contains("required"),
            secret: lower.contains("secret") || looks_secret(name.trim()),
            about: words,
            example: example.trim().to_string(),
        });
        about.clear();
    }
    out
}

/// A name that says it holds something to keep: a key, a token, a password.
pub fn looks_secret(name: &str) -> bool {
    let n = name.to_uppercase();
    ["SECRET", "TOKEN", "PASSWORD", "PASSWD", "PRIVATE", "API_KEY", "_KEY", "CREDENTIAL", "DSN", "AUTH"].iter().any(|w| n.contains(w)) && !n.starts_with("PUBLIC_")
}

/// One value and where it came from.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Entry {
    pub value: String,
    /// Kept encrypted (`ENC(…)`) where it comes from.
    pub encrypted: bool,
    /// Why it could not be read, when it could not (the wrong key, a damaged value).
    pub broken: Option<String>,
    pub from: String,
    /// Sources it was also set in, overridden by `from`.
    pub over: Vec<String>,
}

/// The folder of the app served at `/`, if it has one.
pub fn root() -> Option<PathBuf> {
    ROOT.read().expect("root").clone()
}

/// Every value the app sees in `env`, with its source, the process environment only for names the app
/// mentions somewhere (its files, `.env.example`, the admin), not the whole of the server's.
pub async fn resolve(db: &dyn crate::storage::Storage, env: &str) -> BTreeMap<String, Entry> {
    let root = ROOT.read().expect("root").clone();
    resolve_in(db, env, root.as_deref()).await
}

/// The same, for an app with a folder of its own: its `.env` files rather than the root app's.
pub async fn resolve_in(db: &dyn crate::storage::Storage, env: &str, root: Option<&Path>) -> BTreeMap<String, Entry> {
    let root = root.map(Path::to_path_buf).or_else(|| ROOT.read().expect("root").clone());
    let mut out: BTreeMap<String, Entry> = BTreeMap::new();
    let mut put = |name: String, raw: String, from: String| {
        let encrypted = raw.starts_with("ENC(");
        let (value, broken) = match decrypt(&raw) {
            Ok(v) => (v, None),
            Err(e) => (String::new(), Some(e.to_string())),
        };
        match out.get_mut(&name) {
            Some(e) => {
                e.over.push(std::mem::replace(&mut e.from, from));
                e.value = value;
                e.encrypted = encrypted;
                e.broken = broken;
            }
            None => {
                out.insert(name, Entry { value, encrypted, broken, from, over: Vec::new() });
            }
        }
    };
    let mut named: Vec<String> = Vec::new();
    if let Some(root) = &root {
        for file in [".env".to_string(), format!(".env.{env}"), ".env.local".into(), format!(".env.{env}.local")] {
            if let Ok(text) = std::fs::read_to_string(root.join(&file)) {
                for (k, v) in parse(&text) {
                    named.push(k.clone());
                    put(k, v, file.clone());
                }
            }
        }
        named.extend(expected(root).into_iter().map(|e| e.name));
    }
    let admin: BTreeMap<String, String> = db.setting(&admin_key(env)).await.ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    for (k, v) in admin {
        named.push(k.clone());
        put(k, v, "admin".into());
    }
    for name in named {
        if let Ok(v) = std::env::var(&name) {
            put(name, v, "process".into());
        }
    }
    for (k, v) in std::env::vars().filter(|(k, _)| k.starts_with("PUBLIC_")) {
        put(k, v, "process".into());
    }
    out
}

/// One value, for `ctx.env.NAME` in server code: `None` when it is not set anywhere.
pub async fn value(db: &dyn crate::storage::Storage, name: &str) -> Option<String> {
    value_in(db, None, name).await
}

/// One value, as an app with its own folder sees it.
pub async fn value_in(db: &dyn crate::storage::Storage, root: Option<&Path>, name: &str) -> Option<String> {
    let env = environment();
    resolve_in(db, &env, root).await.remove(name).map(|e| e.value)
}

/// A secret shown as much as can be without giving it away: its length and its last few characters.
pub fn masked(v: &str) -> String {
    let n = v.chars().count();
    if n <= 8 {
        "•".repeat(n.max(4))
    } else {
        format!("{}{}", "•".repeat(8), v.chars().skip(n - 4).collect::<String>())
    }
}

/// `GET /api/admin/environment?env=`: the environment, every value with its source (secrets masked), what
/// `.env.example` expects, and what is wrong.
pub async fn show(ctx: crate::api::Ctx, axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>) -> Result<Json<Value>> {
    ctx.require_superuser("reading the environment")?;
    let running = environment();
    let env = q.get("env").filter(|e| !e.is_empty()).cloned().unwrap_or_else(|| running.clone());
    let root = ROOT.read().expect("root").clone();
    let expect = root.as_deref().map(expected).unwrap_or_default();
    let values = resolve(ctx.db.as_ref(), &env).await;
    let secret = |name: &str| expect.iter().any(|e| e.name == name && e.secret) || looks_secret(name);
    let mut rows = Vec::new();
    for (name, e) in &values {
        let s = secret(name);
        rows.push(json!({ "name": name, "value": if s { masked(&e.value) } else { e.value.clone() }, "secret": s, "encrypted": e.encrypted, "broken": e.broken, "from": e.from, "over": e.over, "public": name.starts_with("PUBLIC_"), "expected": expect.iter().any(|x| &x.name == name) }));
    }
    // What is wrong, in plain words: required and missing; a secret that would reach every browser; a
    // value left as the example's; set but expected by nothing.
    let mut problems = Vec::new();
    for x in &expect {
        match values.get(&x.name) {
            None if x.required => problems.push(json!({ "name": x.name, "level": "error", "says": format!("{} is required{} and is not set in {env}", x.name, if x.about.is_empty() { String::new() } else { format!(" ({})", x.about) }) })),
            Some(v) if !x.example.is_empty() && v.value == x.example && x.secret => problems.push(json!({ "name": x.name, "level": "warning", "says": format!("{} is still the example's value", x.name) })),
            _ => {}
        }
    }
    for (name, e) in &values {
        if let Some(why) = &e.broken {
            problems.push(json!({ "name": name, "level": "error", "says": format!("{name} ({}) cannot be read: {why}", e.from) }));
        }
        if secret(name) && !e.encrypted && e.from.starts_with(".env") {
            problems.push(json!({ "name": name, "level": "warning", "says": format!("{name} is a secret in plain text in {}: write it as DEC(…) and run sluurp env encrypt {}", e.from, e.from) }));
        }
        if name.starts_with("PUBLIC_") && (looks_secret(&name["PUBLIC_".len()..]) || e.value.starts_with("sk_") || e.value.starts_with("-----BEGIN")) {
            problems.push(json!({ "name": name, "level": "error", "says": format!("{name} looks like a secret, and every PUBLIC_ value is sent to every browser") }));
        }
        if !expect.is_empty() && !expect.iter().any(|x| &x.name == name) && !name.starts_with("PUBLIC_") {
            problems.push(json!({ "name": name, "level": "info", "says": format!("{name} is set ({}) but not in .env.example", e.from) }));
        }
    }
    // Every environment there is a file or admin values for, and the running one.
    let mut envs = vec![running.clone()];
    if let Some(root) = &root
        && let Ok(dir) = std::fs::read_dir(root)
    {
        for f in dir.flatten() {
            let n = f.file_name().to_string_lossy().to_string();
            if let Some(e) = n.strip_prefix(".env.").map(|e| e.trim_end_matches(".local").to_string())
                && !e.is_empty() && e != "local" && e != "example" && !envs.contains(&e)
            {
                envs.push(e);
            }
        }
    }
    for e in ["development", "test", "production"] {
        if !envs.iter().any(|x| x == e) {
            envs.push(e.into());
        }
    }
    if key_source() == "file" && running != "development" {
        problems.push(json!({ "name": "SLUURP_MASTER_KEY", "level": "warning", "says": "The master key is a file in the data directory, beside the database it protects: give it as SLUURP_MASTER_KEY in the server's environment instead" }));
    }
    Ok(Json(json!({ "running": running, "env": env, "envs": envs, "values": rows, "expected": expect, "problems": problems, "key": key_source() })))
}

/// `PUT /api/admin/environment` with `{ env, name, value }` (a null value unsets it): a value kept by the
/// admin for that environment. Real environment variables still win over it.
pub async fn set(ctx: crate::api::Ctx, Json(body): Json<Value>) -> Result<Json<Value>> {
    ctx.require_superuser("changing the environment")?;
    let env = body["env"].as_str().filter(|e| !e.is_empty()).map(str::to_lowercase).unwrap_or_else(environment);
    let name = body["name"].as_str().unwrap_or("").trim().to_string();
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') || name.starts_with(|c: char| c.is_ascii_digit()) {
        return Err(Error::bad("a name is letters, digits and _, not starting with a digit: STRIPE_KEY"));
    }
    if !env.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return Err(Error::bad("an environment's name is letters, digits, - and _"));
    }
    let key = admin_key(&env);
    let mut values: BTreeMap<String, String> = ctx.db.setting(&key).await.ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    match body["value"].as_str() {
        // A secret (named so, or said so) kept encrypted: the database holds ENC(…), never the value.
        Some(v) if body["secret"].as_bool().unwrap_or_else(|| looks_secret(&name)) => {
            values.insert(name.clone(), encrypt(v)?);
        }
        Some(v) => {
            values.insert(name.clone(), v.to_string());
        }
        None => {
            values.remove(&name);
        }
    }
    ctx.db.put_setting(&key, &serde_json::to_string(&values).unwrap_or_default()).await?;
    let mut envs = kept_envs(ctx.db.as_ref()).await;
    if !envs.contains(&env) {
        envs.push(env.clone());
        ctx.db.put_setting(ENVS_SETTING, &serde_json::to_string(&envs).unwrap_or_default()).await?;
    }
    let from_process = std::env::var(&name).is_ok();
    Ok(Json(json!({ "env": env, "name": name, "overriddenByProcess": from_process })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dotenv_lines() {
        let v = parse("# c\nA=1\nexport B=\"two words\"\nC='x'\nD=raw # note\nbad key=1\nE=\"line\\nnext\"");
        assert_eq!(v["A"], "1");
        assert_eq!(v["B"], "two words");
        assert_eq!(v["C"], "x");
        assert_eq!(v["D"], "raw");
        assert_eq!(v["E"], "line\nnext");
        assert!(!v.contains_key("bad key"));
    }

    #[test]
    fn enc_and_dec() {
        let dir = std::env::temp_dir().join(format!("sluurp-key-{}", rand::random::<u32>()));
        set_key_dir(&dir);
        let e = encrypt("sk_live_123").unwrap();
        assert!(e.starts_with("ENC(") && !e.contains("sk_live"));
        assert_eq!(decrypt(&e).unwrap(), "sk_live_123");
        assert_ne!(encrypt("sk_live_123").unwrap(), e);
        assert_eq!(decrypt("plain").unwrap(), "plain");
        let (file, n) = encrypt_file("A=1\nB=DEC(secret value)\nC=DEC(x)").unwrap();
        assert_eq!(n, 2);
        assert!(file.starts_with("A=1\nB=ENC("));
        let v = parse(&file);
        assert_eq!(decrypt(&v["B"]).unwrap(), "secret value");
        let mut tampered = e.clone();
        let at = tampered.len() - 6;
        tampered.replace_range(at..at + 2, if &tampered[at..at + 2] == "AA" { "BB" } else { "AA" });
        assert!(decrypt(&tampered).is_err());
        assert!(e.starts_with(&format!("ENC(v1:{}:", key_id(&master_key().unwrap()))));
        assert!(decrypt("ENC(v1:00000000:AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA)").unwrap_err().to_string().contains("00000000"));
        assert!(decrypt("ENC(v9:00000000:AAAA)").is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn secrets_are_named_so_and_masked() {
        assert!(looks_secret("STRIPE_SECRET_KEY"));
        assert!(looks_secret("GITHUB_TOKEN"));
        assert!(!looks_secret("PUBLIC_SITE_NAME"));
        assert!(!looks_secret("PORT"));
        assert_eq!(masked("sk_live_abcdef123456"), "••••••••3456");
        assert_eq!(masked("abc"), "••••");
    }
}
