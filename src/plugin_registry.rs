//! Plugins installed into an app from a registry: `sluurp plugin add peppol`.
//!
//! The registry is Sluurp's own on the web (`https://sluurp.org/registry`), a GitHub repository (`SLUURP_PLUGINS=owner/repo`), or a local folder
//! with the same layout): a folder per plugin, each release a git tag `name@version`, and an `index.json` on
//! the default branch listing every plugin's versions with, for each, the Sluurp versions it runs on, the
//! plugins it requires and the SHA-256 of each of its files:
//!
//! ```json
//! { "plugins": { "peppol": { "description": "…", "versions": {
//!     "1.0.0": { "sluurp": ">=0.2.0", "requires": {}, "files": { "peppol.ts": "9f2c…" } } } } } }
//! ```
//!
//! Installing resolves what is asked for and what it requires, as npm does (the highest version that every
//! range allows; two ranges no version meets are refused, naming both), downloads each file at its tag,
//! checks it against its checksum, and puts it in the server's store (see `vfs`). The store keeps what is
//! installed (`_plugins.json`, its own; the app has no lock file): each plugin's version, its files and their checksums, what it requires, and whether it was
//! asked for or came as a requirement, so removing one also takes away what nothing needs any more, and a
//! plugin another needs is not removed.
//!
//! What the app asks for is in its package.json: a release of Sluurp's registry is a package
//! (`"@sluurp-plugins/pages": "https://sluurp.org/registry/pages-1.2.0.tgz"`), and the rest under `"sluurp"`: the
//! other registries it takes plugins from, and the plugins from those or from a folder:
//!
//! ```json
//! { "sluurp": { "registries": ["acme/plugins"], "plugins": { "acme/plugins:invoices": "^1.2", "store": "file:../plugins-pro/store" } } }
//! ```
//!
//! Other registries: your own repositories, laid out the same way (`sluurp plugin new` and `sluurp plugin
//! release` make one). An app names those it takes plugins from (`sluurp plugin registry add owner/repo`), and
//! the server may narrow which are allowed at all: `SLUURP_PLUGIN_REGISTRIES=owner/repo,other/repo`. A plugin
//! from one is asked for as `owner/repo:name@range`; what it requires comes from its own registry first.
//! A private one is read with a token (see `token_for`).

use anyhow::{Context, Result, anyhow, bail};
use semver::{Version, VersionReq};
use serde_json::{Map, Value, json};
use sha2::Digest;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

const DEFAULT: &str = "https://sluurp.org/registry";
/// What a plugin's listing carries, from its plugin.json to the index and the Marketplace.
const LISTING: [&str; 18] = [
    "description", "license", "commercial", "kind", "category", "keywords", "homepage", "author", "icon", "fetch", "dev",
    // A sold plugin: who publishes it, its price, and whether it is sealed; and its artwork and one line.
    "title", "publisher", "price", "sealed", "cover", "pitch", "editions",
];
use crate::vfs::LOCK;

/// Where plugins come from: a GitHub repository, or a folder laid out the same way.
enum Source {
    /// A registry on the web (Sluurp's own, `https://sluurp.org/registry`): its `index.json`, and each release as a
    /// package, `<name>-<version>.tgz`, which Bun installs into the app's node_modules (see `sync_packages`).
    Http(String),
    GitHub(String),
    /// Any git repository (`git@host:org/plugins.git`, `ssh://…`, `https://….git`), read with this machine's
    /// `git`, and so with whatever access it has: SSH keys, a credential manager, `gh auth`.
    Git(String),
    Folder(PathBuf),
}

/// Sluurp's own registry: `https://sluurp.org/registry`, or `SLUURP_PLUGINS` instead (a repository or a folder).
fn default_registry() -> String {
    std::env::var("SLUURP_PLUGINS").ok().map(|s| normal(&s)).filter(|s| !s.is_empty()).unwrap_or_else(|| DEFAULT.into())
}

fn source_of(registry: &str) -> Source {
    if Path::new(registry).is_dir() {
        Source::Folder(PathBuf::from(registry))
    } else if (registry.starts_with("https://") || registry.starts_with("http://")) && !registry.ends_with(".git") && !registry.starts_with("https://github.com/") {
        Source::Http(registry.to_string())
    } else if registry.contains("://") || registry.starts_with("git@") || registry.ends_with(".git") {
        Source::Git(registry.to_string())
    } else {
        Source::GitHub(registry.to_string())
    }
}

/// A registry read with git: a bare copy kept in the system's cache folder, fetched again (with its tags)
/// once per command, and files read from it at a commit or tag.
fn git_copy(url: &str) -> Result<PathBuf> {
    static FETCHED: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
    let dir = std::env::temp_dir().join("sluurp-registries").join(sha(url.as_bytes())[..16].to_string());
    let run = |args: &[&str]| -> Result<()> {
        let out = std::process::Command::new("git").args(args).output().context("git is not installed (a private registry is read with git)")?;
        if !out.status.success() {
            bail!("git {}: {}", args.join(" "), String::from_utf8_lossy(&out.stderr).trim());
        }
        Ok(())
    };
    let d = dir.to_string_lossy().to_string();
    if !dir.join("HEAD").exists() {
        std::fs::create_dir_all(dir.parent().unwrap_or(&dir))?;
        run(&["clone", "--bare", "--quiet", url, &d])?;
    } else if !FETCHED.lock().expect("fetched").contains(&url.to_string()) {
        run(&["-C", &d, "fetch", "--quiet", "--force", "--tags", "origin", "+refs/heads/*:refs/heads/*"])?;
    }
    FETCHED.lock().expect("fetched").push(url.to_string());
    Ok(dir)
}

fn git_show(url: &str, what: &str) -> Result<Vec<u8>> {
    let dir = git_copy(url)?;
    let out = std::process::Command::new("git").arg("-C").arg(&dir).args(["show", what]).output()?;
    if !out.status.success() {
        bail!("{url}: no {what}");
    }
    Ok(out.stdout)
}

/// A registry as it is compared and kept: a folder with forward slashes and no trailing one, however it was
/// written (`C:\\plugins\\` and `C:/plugins` are one registry); anything else as it is.
fn normal(registry: &str) -> String {
    let r = registry.trim();
    if Path::new(r).is_dir() { r.replace('\\', "/").trim_end_matches('/').to_string() } else { r.trim_end_matches('/').to_string() }
}

/// The registries an app takes plugins from, besides Sluurp's own.
fn app_registries(app: &Path) -> Vec<String> {
    package_json(app)["sluurp"]["registries"].as_array().cloned().unwrap_or_default().iter().filter_map(|r| r.as_str().map(normal)).collect()
}

/** The app's package.json, or an empty one. */
fn package_json(app: &Path) -> Value {
    std::fs::read(app.join("package.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_else(|| json!({}))
}

/// The app's package.json with its `"sluurp"` part changed as `change` does; written only when it changed, the rest as it was.
fn change_sluurp(app: &Path, change: impl FnOnce(&mut Map<String, Value>)) -> Result<()> {
    let file = app.join("package.json");
    let had = std::fs::read_to_string(&file).ok();
    let mut json: Value = had.as_deref().map(serde_json::from_str).transpose().context("package.json is not JSON")?.unwrap_or_else(|| json!({ "private": true }));
    let root = json.as_object_mut().context("package.json is not an object")?;
    let mut part = root.get("sluurp").and_then(Value::as_object).cloned().unwrap_or_default();
    let before = part.clone();
    change(&mut part);
    // Nothing said is nothing written: an empty list is no change, and the file is not touched (a newer package.json
    // has the server bundle the app again).
    part.retain(|_, v| !(v.is_null() || v.as_object().is_some_and(Map::is_empty) || v.as_array().is_some_and(Vec::is_empty)));
    if part == before {
        return Ok(());
    }
    if part.is_empty() {
        root.remove("sluurp");
    } else {
        root.insert("sluurp".into(), Value::Object(part));
    }
    std::fs::write(&file, serde_json::to_string_pretty(&json)? + "\n")?;
    Ok(())
}

/// Whether plugins may come from a registry: Sluurp's own always; another when the app names it and the
/// server's `SLUURP_PLUGIN_REGISTRIES`, if set, lists it too.
fn allowed(app: &Path, registry: &str) -> Result<()> {
    if registry == default_registry() {
        return Ok(());
    }
    if !app_registries(app).iter().any(|r| r == registry) {
        bail!("{registry} is not one of this app's registries: sluurp plugin registry add {registry}");
    }
    if let Ok(list) = std::env::var("SLUURP_PLUGIN_REGISTRIES")
        && !list.split(',').map(str::trim).any(|r| r == registry)
    {
        bail!("{registry} is not among the registries this server allows (SLUURP_PLUGIN_REGISTRIES)");
    }
    Ok(())
}

/// Every registry's index the app may use, as one: each plugin with the registry it comes from. A name in
/// two registries is Sluurp's own, unless asked for from the other by `owner/repo:name`.
async fn combined(app: &Path, qualified: &BTreeMap<String, String>) -> Result<Value> {
    let mut regs = vec![default_registry()];
    for r in app_registries(app).into_iter().chain(qualified.values().cloned()) {
        if !regs.contains(&r) {
            regs.push(r);
        }
    }
    let mut all = Map::new();
    for reg in &regs {
        allowed(app, reg)?;
        let idx = index(&source_of(reg)).await.with_context(|| format!("the registry {reg}"))?;
        for (name, entry) in idx["plugins"].as_object().into_iter().flatten() {
            let wanted_here = qualified.get(name).is_some_and(|q| q == reg);
            if !all.contains_key(name) || wanted_here {
                let mut e = entry.clone();
                e["registry"] = json!(reg);
                all.insert(name.clone(), e);
            }
        }
    }
    Ok(json!({ "plugins": all }))
}

/// `sluurp plugin registry add|remove owner/repo`: the registries an app takes plugins from.
pub async fn registry(app: &Path, add: Option<&str>, remove: Option<&str>) -> Result<()> {
    let mut regs = app_registries(app);
    if let Some(r) = add {
        let r = normal(r);
        let git_url = r.contains("://") || r.starts_with("git@") || r.ends_with(".git");
        if !Path::new(&r).is_dir() && !git_url && (r.split('/').count() != 2 || r.contains(' ')) {
            bail!("{r:?} is not owner/repo, a git address or a folder");
        }
        if !regs.contains(&r) {
            regs.push(r);
        }
    }
    if let Some(r) = remove {
        let r = normal(r);
        regs.retain(|x| *x != r);
    }
    change_sluurp(app, |s| {
        s.insert("registries".into(), json!(regs));
    })?;
    println!("Registries: {} (always), {}", default_registry(), if regs.is_empty() { "no others".into() } else { regs.join(", ") });
    Ok(())
}

/// A token for a private registry on GitHub: `SLUURP_PLUGIN_TOKENS` (`owner/repo=TOKEN`, or `owner=TOKEN` for
/// all of an owner's, comma separated; a token may be written `ENC(…)`), else `GITHUB_TOKEN`, else the GitHub
/// command line's own (`gh auth token`). None for a public registry that needs none.
fn token_for(repo: &str) -> Option<String> {
    let owner = repo.split('/').next().unwrap_or("");
    if let Ok(list) = std::env::var("SLUURP_PLUGIN_TOKENS") {
        let pairs: Vec<(&str, &str)> = list.split(',').filter_map(|p| p.trim().split_once('=')).collect();
        let found = pairs.iter().find(|(k, _)| *k == repo).or_else(|| pairs.iter().find(|(k, _)| *k == owner));
        if let Some((_, t)) = found {
            return crate::config::decrypt(t.trim()).ok().filter(|t| !t.is_empty());
        }
    }
    if let Ok(t) = std::env::var("GITHUB_TOKEN")
        && !t.trim().is_empty()
    {
        return crate::config::decrypt(t.trim()).ok();
    }
    let out = std::process::Command::new("gh").args(["auth", "token"]).output().ok()?;
    let t = String::from_utf8(out.stdout).ok()?.trim().to_string();
    (out.status.success() && !t.is_empty()).then_some(t)
}

/// A registry's file on GitHub: anonymous first; refused (a private repository answers 404), again with
/// the registry's token, which goes to GitHub only and only for its own registry.
async fn fetch(repo: &str, url: &str) -> Result<Vec<u8>> {
    let client = reqwest::Client::new();
    let res = client.get(url).header("User-Agent", "sluurp").send().await.with_context(|| format!("fetching {url}"))?;
    let res = if matches!(res.status().as_u16(), 401 | 403 | 404) && url.starts_with("https://raw.githubusercontent.com/") {
        match token_for(repo) {
            Some(token) => client.get(url).header("User-Agent", "sluurp").header("Authorization", format!("Bearer {token}")).send().await.with_context(|| format!("fetching {url}"))?,
            None => bail!("{url}: {} (a private registry? give a token: SLUURP_PLUGIN_TOKENS={repo}=…, GITHUB_TOKEN, or gh auth login)", res.status()),
        }
    } else {
        res
    };
    if !res.status().is_success() {
        bail!("{url}: {}", res.status());
    }
    Ok(res.bytes().await?.to_vec())
}

/// Registries' indexes as last read, for a screen that asks often: kept five minutes, unless asked fresh.
static INDEXES: std::sync::LazyLock<std::sync::Mutex<std::collections::HashMap<String, (std::time::Instant, Value)>>> =
    std::sync::LazyLock::new(Default::default);

async fn index_cached(registry: &str, fresh: bool) -> Result<Value> {
    if !fresh
        && let Some((at, v)) = INDEXES.lock().ok().and_then(|m| m.get(registry).cloned())
        && at.elapsed() < std::time::Duration::from_secs(300)
    {
        return Ok(v);
    }
    let v = index(&source_of(registry)).await?;
    if let Ok(mut m) = INDEXES.lock() {
        m.insert(registry.to_string(), (std::time::Instant::now(), v.clone()));
    }
    Ok(v)
}

async fn index(src: &Source) -> Result<Value> {
    let bytes = match src {
        Source::Folder(dir) => std::fs::read(dir.join("index.json")).with_context(|| format!("{}/index.json", dir.display()))?,
        Source::Http(base) => fetch(base, &format!("{base}/index.json")).await?,
        Source::GitHub(repo) => match fetch(repo, &format!("https://raw.githubusercontent.com/{repo}/HEAD/index.json")).await {
            Ok(b) => b,
            // Private, and no token: as git reaches it, with the machine's own access.
            Err(e) => git_show(&format!("https://github.com/{repo}.git"), "HEAD:index.json").map_err(|g| anyhow!("{e}; with git: {g}"))?,
        },
        Source::Git(url) => git_show(url, "HEAD:index.json")?,
    };
    serde_json::from_slice(&bytes).context("the registry's index.json is not JSON")
}

/// One file of a plugin, at its release's tag.
async fn file(src: &Source, name: &str, version: &str, path: &str) -> Result<Vec<u8>> {
    match src {
        // A checkout: at the release's tag, as the files were released (they may have changed since); a plain
        // folder, or one without the tag, as it is.
        Source::Folder(dir) => {
            let tagged = std::process::Command::new("git").arg("-C").arg(dir).args(["show", &format!("{name}@{version}:{name}/{path}")]).output();
            match tagged {
                Ok(out) if out.status.success() => Ok(out.stdout),
                _ => std::fs::read(dir.join(name).join(path)).with_context(|| format!("{name}/{path}")),
            }
        }
        // Read from the release's package (an install has Bun put it in node_modules instead: see `sync_packages`).
        Source::Http(base) => {
            let tgz = fetch(base, &format!("{base}/{name}-{version}.tgz")).await?;
            let mut archive = tar::Archive::new(flate2::read::GzDecoder::new(&tgz[..]));
            for entry in archive.entries()? {
                let mut entry = entry?;
                if entry.path()?.to_string_lossy().replace('\\', "/") == format!("package/{path}") {
                    let mut bytes = Vec::new();
                    std::io::Read::read_to_end(&mut entry, &mut bytes)?;
                    return Ok(bytes);
                }
            }
            bail!("{name}@{version}: no {path} in its package")
        }
        Source::GitHub(repo) => match fetch(repo, &format!("https://raw.githubusercontent.com/{repo}/{name}@{version}/{name}/{path}")).await {
            Ok(b) => Ok(b),
            Err(e) => git_show(&format!("https://github.com/{repo}.git"), &format!("{name}@{version}:{name}/{path}")).map_err(|g| anyhow!("{e}; with git: {g}")),
        },
        Source::Git(url) => git_show(url, &format!("{name}@{version}:{name}/{path}")),
    }
}

pub fn read_lock(app: &Path) -> Map<String, Value> {
    crate::vfs::read_to_string(&app.join(LOCK)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).and_then(|v| v["plugins"].as_object().cloned()).unwrap_or_default()
}

/// The npm name a plugin of a registry on the web is installed under.
fn package_name(plugin: &str) -> String {
    format!("@sluurp-plugins/{plugin}")
}

/// The lock's plugins Bun installed, each with its release's package (`package` in the lock): only those. A plugin
/// installed before, or from a folder or a git registry, is the store's alone, and the app's package.json is left.
fn packages_of(lock: &Map<String, Value>) -> BTreeMap<String, String> {
    lock.iter().filter_map(|(n, v)| Some((n.clone(), v["package"].as_str()?.to_string()))).collect()
}

/// The plugin packages the app's package.json names, by plugin: `@sluurp-plugins/pages` is `pages`.
fn declared_packages(app: &Path) -> BTreeMap<String, String> {
    let json: Value = std::fs::read(app.join("package.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    json["dependencies"].as_object().into_iter().flatten().filter_map(|(k, v)| Some((k.strip_prefix("@sluurp-plugins/")?.to_string(), v.as_str()?.to_string()))).collect()
}

/// A file of a plugin as Bun installed it.
fn installed_file(app: &Path, name: &str, path: &str) -> Result<Vec<u8>> {
    let at = app.join("node_modules").join(package_name(name)).join(path);
    std::fs::read(&at).with_context(|| format!("{name}: {} (not installed: sluurp plugin install)", at.display()))
}

/// What each plugin in node_modules was installed from, and its version then (written after each install): an installed
/// copy of another URL (an older version left from an earlier install) is installed again. One of another version than
/// node_modules holds now was installed by Bun alone since, and bun.lock says from where.
const INSTALLED: &str = "node_modules/.sluurp-plugins.json";

/// The app's package.json naming exactly these plugin packages (others of its own left as they are, each kept in its
/// place), and Bun's install run when that changed or one is not installed from the URL named: `frozen`, as bun.lock has
/// them (`npm ci`).
fn sync_packages(app: &Path, packages: &BTreeMap<String, String>, frozen: bool) -> Result<()> {
    let file = app.join("package.json");
    let had = std::fs::read_to_string(&file).ok();
    if packages.is_empty() && had.is_none() {
        return Ok(());
    }
    // One at a time in an app: servers started on one folder at once (a test run's) each ran Bun's install there, and
    // tore each other's node_modules. The next one waits, then finds it installed.
    std::fs::create_dir_all(app.join("node_modules"))?;
    let lock = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(app.join("node_modules/.sluurp-install.lock"))?;
    lock.lock()?;
    let had = std::fs::read_to_string(&file).ok();
    let mut json: Value = had.as_deref().map(serde_json::from_str).transpose().context("package.json is not JSON")?.unwrap_or_else(|| json!({ "private": true }));
    let deps = json.as_object_mut().context("package.json is not an object")?.entry("dependencies").or_insert_with(|| json!({}));
    let deps = deps.as_object_mut().context("package.json: dependencies is not an object")?;
    let before = deps.clone();
    deps.retain(|k, _| k.strip_prefix("@sluurp-plugins/").is_none_or(|n| packages.contains_key(n)));
    for (name, url) in packages {
        deps.insert(package_name(name), json!(url));
    }
    let changed = *deps != before;
    if changed {
        std::fs::write(&file, serde_json::to_string_pretty(&json)? + "\n")?;
    }
    let installed: Map<String, Value> = std::fs::read(app.join(INSTALLED)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    // With no record, or one of another version than node_modules has, it was installed by Bun alone since (a
    // deploy's `bun install`): bun.lock says from where.
    let lock = std::fs::read_to_string(app.join("bun.lock")).unwrap_or_default();
    let stale = packages.iter().any(|(n, url)| {
        let Some(version) = installed_version(app, n) else { return true };
        match installed.get(n) {
            Some(r) if r["version"].as_str() == Some(version.as_str()) => r["from"].as_str() != Some(url.as_str()),
            _ => !locked_from(&lock, app, n, url),
        }
    });
    if !changed && !stale {
        if Value::Object(installed) != installed_record(app, packages) {
            std::fs::write(app.join(INSTALLED), serde_json::to_string_pretty(&installed_record(app, packages))? + "\n")?;
        }
        return Ok(());
    }
    // Bun's own install: this executable is Bun too (`sluurp bun …`).
    let mut args = vec!["bun", "install"];
    if frozen && !changed && app.join("bun.lock").is_file() {
        args.push("--frozen-lockfile");
    }
    run_bun(app, &args)?;
    std::fs::write(app.join(INSTALLED), serde_json::to_string_pretty(&installed_record(app, packages))? + "\n")?;
    Ok(())
}

/// The version of plugin `name` in node_modules, if it is there.
fn installed_version(app: &Path, name: &str) -> Option<String> {
    let meta: Value = serde_json::from_slice(&std::fs::read(app.join("node_modules").join(package_name(name)).join("plugin.json")).ok()?).ok()?;
    Some(meta["version"].as_str().unwrap_or_default().to_string())
}

/// What each plugin in node_modules was installed from, and the version found there then.
fn installed_record(app: &Path, packages: &BTreeMap<String, String>) -> Value {
    Value::Object(packages.iter().map(|(n, url)| (n.clone(), json!({ "from": url, "version": installed_version(app, n) }))).collect())
}

/// Whether bun.lock has plugin `name` from `url`. A `file:` one is kept relative to the app there (`file:../hello`),
/// so both are compared as the folders they name.
fn locked_from(lock: &str, app: &Path, name: &str, url: &str) -> bool {
    let at = format!("\"{}@", package_name(name));
    let Some(spec) = lock.split(&at).nth(1).and_then(|rest| rest.split('"').next()) else { return false };
    match (spec.strip_prefix("file:"), url.strip_prefix("file:")) {
        (Some(a), Some(b)) => {
            let folder = |p: &str| std::fs::canonicalize(app.join(p)).ok();
            folder(a).is_some_and(|a| Some(a) == folder(b))
        }
        _ => spec == url,
    }
}

/// `sluurp bun …` in `app`: this executable is Bun too.
fn run_bun(app: &Path, args: &[&str]) -> Result<()> {
    #[cfg(test)]
    if let Some(done) = tests::FAKE_BUN.with(|f| f.borrow().as_ref().map(|run| run(app))) {
        return Ok(done);
    }
    let exe = std::env::current_exe().context("this executable's path")?;
    let out = std::process::Command::new(&exe).args(args).current_dir(app).output().with_context(|| format!("{} {}", exe.display(), args.join(" ")))?;
    if !out.status.success() {
        bail!("bun install in {}: {}{}", app.display(), String::from_utf8_lossy(&out.stdout).trim(), String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

async fn write_lock(app: &Path, plugins: &Map<String, Value>) -> Result<()> {
    sync_packages(app, &packages_of(plugins), false)?;
    // What the app asks for and is not a package: a plugin of another registry at its range, one from a folder.
    let asked: Map<String, Value> = plugins
        .iter()
        .filter(|(_, v)| v["explicit"].as_bool().unwrap_or(false) && v["package"].is_null())
        .filter_map(|(n, v)| {
            if v["local"].as_bool().unwrap_or(false) {
                return v["from"].as_str().map(|f| (n.clone(), json!(format!("file:{f}"))));
            }
            let reg = v["registry"].as_str().filter(|r| *r != default_registry()).map(|r| format!("{r}:")).unwrap_or_default();
            Some((format!("{reg}{n}"), json!(v["range"].as_str().unwrap_or("*"))))
        })
        .collect();
    change_sluurp(app, |s| {
        s.insert("plugins".into(), Value::Object(asked));
    })?;
    let mut whole: Value = crate::vfs::read_to_string(&app.join(LOCK)).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({}));
    whole["plugins"] = Value::Object(plugins.clone());
    crate::vfs::put_file(app, LOCK, (serde_json::to_string_pretty(&whole)? + "\n").as_bytes()).await?;
    Ok(())
}

fn sha(bytes: &[u8]) -> String {
    sha2::Sha256::digest(bytes).iter().map(|b| format!("{b:02x}")).collect()
}

/// `name`, `name@range`, or `owner/repo:name@range` from another registry: the name and range, and the registry.
fn parse_full(spec: &str) -> Result<(String, VersionReq, Option<String>)> {
    let (registry, rest) = match spec.rsplit_once(':') {
        Some((r, rest)) if (r.contains('/') || Path::new(r).is_dir()) && !rest.contains('/') => (Some(normal(r)), rest),
        _ => (None, spec),
    };
    let (n, r) = parse_spec(rest)?;
    Ok((n, r, registry))
}

/// `name` or `name@range`.
fn parse_spec(spec: &str) -> Result<(String, VersionReq)> {
    let (name, range) = spec.split_once('@').unwrap_or((spec, "*"));
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        bail!("{spec:?} is not a plugin's name");
    }
    let range = VersionReq::parse(if range.chars().next().is_some_and(|c| c.is_ascii_digit()) { format!("={range}") } else { range.to_string() }.as_str()).with_context(|| format!("{spec}: not a version range"))?;
    Ok((name.to_string(), range))
}

/// Which version of each plugin to install: what is asked for, and what each requires, the highest version
/// every range on it allows, and a Sluurp this one is.
fn resolve(index: &Value, wanted: &[(String, VersionReq)]) -> Result<BTreeMap<String, (Version, Value)>> {
    let running = Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version::new(0, 0, 0));
    let mut ranges: BTreeMap<String, Vec<(VersionReq, String)>> = BTreeMap::new();
    for (n, r) in wanted {
        ranges.entry(n.clone()).or_default().push((r.clone(), "you".into()));
    }
    // Settled again until nothing changes: a version chosen may require more, or narrow another's choice.
    for _ in 0..64 {
        let mut chosen: BTreeMap<String, (Version, Value)> = BTreeMap::new();
        for (name, rs) in &ranges {
            let versions = index["plugins"][name]["versions"].as_object().ok_or_else(|| anyhow!("no plugin {name} in the registry"))?;
            let mut fit: Vec<(Version, &Value)> = versions
                .iter()
                .filter_map(|(v, meta)| Version::parse(v).ok().map(|v| (v, meta)))
                .filter(|(v, meta)| rs.iter().all(|(r, _)| r.matches(v)) && meta["sluurp"].as_str().and_then(|s| VersionReq::parse(s).ok()).is_none_or(|r| r.matches(&running)))
                .collect();
            fit.sort_by(|a, b| b.0.cmp(&a.0));
            let Some((v, meta)) = fit.into_iter().next() else {
                let said = rs.iter().map(|(r, by)| format!("{r} (by {by})")).collect::<Vec<_>>().join(", ");
                bail!("no version of {name} meets {said} on Sluurp {running}");
            };
            chosen.insert(name.clone(), (v, meta.clone()));
        }
        let mut grew = false;
        for (name, (version, meta)) in &chosen {
            for (key, range) in meta["requires"].as_object().into_iter().flatten() {
                let (dep, from) = dep_name(key);
                if let Some(from) = from
                    && index["plugins"][dep]["registry"].as_str() != Some(from)
                {
                    return Err(NeedRegistry { plugin: dep.to_string(), registry: from.to_string(), by: format!("{name}@{version}") }.into());
                }
                let dep = &dep.to_string();
                let req = VersionReq::parse(range.as_str().unwrap_or("*")).with_context(|| format!("{name}@{version} requires {dep} {range}"))?;
                let by = format!("{name}@{version}");
                let list = ranges.entry(dep.clone()).or_default();
                if !list.iter().any(|(r, b)| r == &req && b == &by) {
                    list.push((req, by));
                    grew = true;
                }
            }
        }
        if !grew {
            return Ok(chosen);
        }
    }
    bail!("the plugins' requirements go round in a circle")
}

/// `sluurp plugin add peppol other@^1.2`: resolved, downloaded, checked, put in the app's `plugins/`.
/// What the app's package.json names and the store does not have yet (a checkout, a new server), put in: packages as
/// bun.lock has them (`npm ci`), the others at their ranges; and what the store's record names and lacks, at its
/// version, each file checked against its checksum. The names installed.
/// An app's plugins made ready, as the server does before anything reads them: the store's read, and what the app
/// names and the store lacks (a fresh data folder) installed. For every command that acts on an app's data.
pub async fn take_in(app: &Path, name: &str, db: std::sync::Arc<dyn crate::storage::Storage>) -> Result<()> {
    crate::vfs::serve(app, name, db).await.context("the app's plugins could not be read")?;
    install_locked(app).await.context("the plugins it names could not be installed")?;
    Ok(())
}

pub async fn install_locked(app: &Path) -> Result<Vec<String>> {
    let mut lock = read_lock(app);
    let mut done = Vec::new();
    // The app's plugins that are not packages, as its package.json names them: read before anything here writes it
    // (a lock written from a store that lacks them yet would leave them out).
    let asked = package_json(app)["sluurp"]["plugins"].as_object().cloned().unwrap_or_default();
    // The plugins the app's package.json names (a checkout: package.json and bun.lock, nothing in the store yet),
    // installed by Bun exactly as bun.lock has them, and each taken into the store from node_modules.
    let declared: BTreeMap<String, String> = declared_packages(app);
    let mut wanted = packages_of(&lock);
    // (Not one the app now names otherwise, as a folder or of another registry: a store's older entry for it.)
    wanted.retain(|n, _| !asked.keys().any(|k| dep_name(k).0 == n.as_str()));
    wanted.extend(declared.clone());
    sync_packages(app, &wanted, true)?;
    let mut took = false;
    for (name, url) in &declared {
        let dir = app.join("node_modules").join(package_name(name));
        let meta: Value = serde_json::from_slice(&std::fs::read(dir.join("plugin.json")).with_context(|| format!("{name}: no plugin.json in its package"))?)?;
        // In the store already, at the package's version: kept. Another version (a deploy bringing a newer package)
        // is replaced by the package's.
        let stored: Option<Value> = crate::vfs::read_to_string(&app.join("plugins").join(name).join("plugin.json")).ok().and_then(|t| serde_json::from_str(&t).ok());
        // (Of the URL named: a store's entry for another, an older data folder's, is replaced.)
        if lock.get(name).is_some_and(|e| e["package"].as_str() == Some(url.as_str())) && stored.is_some_and(|s| s["version"] == meta["version"]) {
            continue;
        }
        let files: Vec<(String, Vec<u8>)> = crate::vfs::folder_files(&dir).into_iter().filter(|(p, _)| p != "package.json").collect();
        let version = meta["version"].as_str().with_context(|| format!("{name}: no version in its plugin.json"))?.to_string();
        let base = url.rsplit_once('/').map(|(b, _)| b.to_string()).unwrap_or_default();
        lock.insert(name.clone(), json!({
            "version": version,
            "registry": if base == default_registry() { Value::Null } else { json!(base) },
            "range": format!("={version}"),
            "explicit": true,
            "requires": meta["requires"].clone(),
            "main": meta.get("main").cloned().unwrap_or_else(|| json!(files.iter().map(|(p, _)| p).find(|p| p.ends_with(".ts") || p.ends_with(".js")).cloned().unwrap_or_else(|| "index.ts".into()))),
            "run": meta["run"].clone(),
            "deps": meta["deps"].clone(),
            "files": files.iter().map(|(p, b)| (p.clone(), json!(sha(b)))).collect::<Map<String, Value>>(),
            "package": url,
        }));
        crate::vfs::put_plugin(app, name, files).await?;
        println!("installed {name}@{version}");
        done.push(name.clone());
        took = true;
    }
    // The app's plugins that are not packages (another registry's, a folder's), not in the store yet: a folder's
    // copied in, the rest resolved at their ranges.
    let mut specs = Vec::new();
    for (key, range) in &asked {
        let name = dep_name(key).0;
        let range = range.as_str().unwrap_or("*");
        if lock.contains_key(name) && crate::vfs::is_dir(&app.join("plugins").join(name)) {
            // A folder the app ships is taken again when its files are not the store's (a deploy bringing a changed
            // one), as a package at another version is; anything else in the store is kept.
            let Some(folder) = range.strip_prefix("file:") else { continue };
            let at = app.join(folder);
            let local = lock[name]["local"].as_bool().unwrap_or(false);
            if !at.is_dir() || (local && folder_checksums(&at).ok().is_some_and(|f| Value::Object(f) == lock[name]["files"])) {
                continue;
            }
        }
        if let Some(folder) = range.strip_prefix("file:") {
            let at = app.join(folder);
            add_folder(app, &at, &mut lock).await.with_context(|| format!("{name}: {}", at.display()))?;
            done.push(name.to_string());
        } else {
            specs.push(if range == "*" { key.clone() } else { format!("{key}@{range}") });
        }
    }
    // Written once, with both: packages and what the app names besides.
    if took || !asked.is_empty() {
        write_lock(app, &lock).await?;
    }
    if !specs.is_empty() {
        add(app, &specs).await?;
        lock = read_lock(app);
        done.extend(specs.iter().map(|s| dep_name(s.split('@').next().unwrap_or(s)).0.to_string()));
    }
    // A folder taken in needs what it requires: one not here yet, or here older than its range (raised since), is
    // resolved as adding the folder would. What the app ships as a folder of its own, or has newer, stays its choice.
    let short: Vec<String> = lock
        .iter()
        .filter(|(n, v)| v["local"].as_bool().unwrap_or(false) && done.contains(n))
        .flat_map(|(_, v)| v["requires"].as_object().cloned().into_iter().flatten())
        .filter(|(key, range)| {
            let Some(have) = lock.get(dep_name(key).0) else { return true };
            if have["local"].as_bool().unwrap_or(false) {
                return false;
            }
            let req = VersionReq::parse(range.as_str().unwrap_or("*")).unwrap_or(VersionReq::STAR);
            have["version"].as_str().and_then(|v| Version::parse(v).ok()).is_some_and(|v| older_than(&req, &v))
        })
        .map(|(key, range)| match range.as_str().unwrap_or("*") {
            "*" => key,
            range => format!("{key}@{range}"),
        })
        .collect();
    if !short.is_empty() {
        add_required(app, &short).await?;
        lock = read_lock(app);
        done.extend(short.iter().map(|s| dep_name(s.split('@').next().unwrap_or(s)).0.to_string()));
    }
    for (name, entry) in &lock {
        if crate::vfs::is_dir(&app.join("plugins").join(name)) {
            continue;
        }
        if entry["local"].as_bool().unwrap_or(false) {
            bail!("{name} was put in from a folder its package.json does not name: sluurp plugin add <folder>");
        }
        let version = entry["version"].as_str().with_context(|| format!("{name}: no version in the lock"))?;
        let registry = entry["registry"].as_str().map(str::to_string).unwrap_or_else(default_registry);
        allowed(app, &registry)?;
        let src = &source_of(&registry);
        let mut files = Vec::new();
        for (path, want) in entry["files"].as_object().into_iter().flatten() {
            if path.contains("..") || path.starts_with('/') || path.contains('\\') {
                bail!("{name}: {path:?} is not a file's name");
            }
            if let Some(rest) = path.strip_prefix("bin/")
                && rest.split('/').next() != Some(crate::native_plugins::platform().as_str())
            {
                continue;
            }
            let bytes = match src {
                Source::Http(_) => installed_file(app, name, path)?,
                _ => file(src, name, version, path).await?,
            };
            if Some(sha(&bytes).as_str()) != want.as_str() {
                bail!("{name}@{version}: {path} is not the file the lock lists (its checksum differs); nothing of it was installed");
            }
            files.push((path.clone(), bytes));
        }
        crate::vfs::put_plugin(app, name, files).await?;
        println!("installed {name}@{version}");
        done.push(name.clone());
    }
    Ok(done)
}

pub async fn add(app: &Path, specs: &[String]) -> Result<()> {
    settle(app, specs, Some(&[]), false).await
}

/// As `add`, for what another plugin requires (`sluurp test`'s app, its plugin under test put in as a folder):
/// a library among them is added too, as the plugin needing it would bring it.
pub async fn add_required(app: &Path, specs: &[String]) -> Result<()> {
    settle(app, specs, Some(&[]), true).await
}

/// What `add` and `update` share: the plugins asked for installed; the others kept at their versions, except
/// those `free` names (all of them, when it is None), which move to the newest their ranges allow.
/// `required`: the specs are another plugin's requirements, libraries included.
async fn settle(app: &Path, specs: &[String], free: Option<&[String]>, required: bool) -> Result<()> {
    let mut lock = read_lock(app);
    // A plugin's folder (`sluurp plugin add ../plugins-pro/store`): copied in as it is, kept, never re-resolved.
    let (folders, specs): (Vec<&String>, Vec<&String>) = specs.iter().partition(|s| Path::new(s.as_str()).join("plugin.json").is_file());
    for dir in &folders {
        add_folder(app, Path::new(dir.as_str()), &mut lock).await?;
    }
    let specs: Vec<String> = specs.into_iter().cloned().collect();
    let full: Vec<(String, VersionReq, Option<String>)> = specs.iter().map(|s| parse_full(s)).collect::<Result<_>>()?;
    // Where each plugin asked for, or installed, comes from.
    let mut qualified: BTreeMap<String, String> = lock.iter().filter_map(|(n, v)| v["registry"].as_str().filter(|r| *r != default_registry()).map(|r| (n.clone(), r.to_string()))).collect();
    for (n, _, r) in &full {
        match r {
            Some(r) => {
                qualified.insert(n.clone(), r.clone());
            }
            None => {
                qualified.remove(n);
            }
        }
    }
    let idx = combined(app, &qualified).await?;
    // A library (`"kind": "library"`: pins, link previews) comes with the plugins that need it, never on its own.
    for (n, _, _) in full.iter().filter(|_| !required) {
        if idx["plugins"][n]["kind"].as_str() == Some("library") && !lock.contains_key(n) {
            bail!("{n} is a library: it comes with the plugins that need it, and is not added on its own");
        }
    }
    // What is installed and was asked for stays asked for, at its range, beside the new ones.
    // One put in from a folder (`"local": true`, a Pro plugin's sealed build) stays as it is; what it requires is asked for.
    let range = |r: &Value| VersionReq::parse(r.as_str().unwrap_or("*")).unwrap_or(VersionReq::STAR);
    let mut wanted: Vec<(String, VersionReq)> = lock
        .iter()
        .filter(|(_, v)| v["explicit"].as_bool().unwrap_or(false) && !v["local"].as_bool().unwrap_or(false))
        .map(|(n, v)| (n.clone(), range(&v["range"])))
        .collect();
    // Kept where they are: what is installed and not asked for stays at its version.
    if let Some(free) = free {
        let asked: Vec<&String> = full.iter().map(|(n, _, _)| n).collect();
        for (n, v) in lock.iter().filter(|(n, v)| !asked.contains(n) && !free.contains(n) && !v["local"].as_bool().unwrap_or(false)) {
            let Some(pin) = v["version"].as_str().and_then(|x| VersionReq::parse(&format!("={x}")).ok()) else { continue };
            wanted.retain(|(w, _)| w != n);
            wanted.push((n.clone(), pin));
        }
    }
    for v in lock.values().filter(|v| v["local"].as_bool().unwrap_or(false)) {
        for (k, r) in v["requires"].as_object().into_iter().flatten() {
            let n = dep_name(k).0.to_string();
            if !lock.get(&n).is_some_and(|d| d["local"].as_bool().unwrap_or(false)) && !wanted.iter().any(|(w, _)| *w == n) {
                wanted.push((n, range(r)));
            }
        }
    }
    let asked: Vec<(String, VersionReq)> = full.iter().map(|(n, r, _)| (n.clone(), r.clone())).collect();
    for (n, r) in &asked {
        wanted.retain(|(w, _)| w != n);
        wanted.push((n.clone(), r.clone()));
    }
    // Registries the plugins' own deps name (`acme/plugins:invoices`) are read too, as the app allows them.
    let mut idx = idx;
    let plan = loop {
        match resolve(&idx, &wanted) {
            Ok(plan) => break plan,
            Err(e) => {
                let Some(need) = e.downcast_ref::<NeedRegistry>() else { return Err(e) };
                match qualified.get(&need.plugin) {
                    Some(r) if *r == need.registry => bail!("{} needs {}, which {} does not have", need.by, need.plugin, need.registry),
                    Some(r) => bail!("{} is asked for from {r} and, by {}, from {}", need.plugin, need.by, need.registry),
                    None => {}
                }
                qualified.insert(need.plugin.clone(), need.registry.clone());
                idx = combined(app, &qualified).await.with_context(|| format!("{} needs {} from {}", need.by, need.plugin, need.registry))?;
            }
        }
    };
    // The packages of the whole graph, added by Bun before a file is written; then the plugins.
    let packages: Vec<(String, Value)> = plan.iter().map(|(n, (v, meta))| (format!("{n}@{v}"), meta["deps"].clone())).collect();
    add_packages(app, &missing_packages(app, &packages)?)?;
    install(app, &idx, &mut lock, &plan, &asked.iter().map(|(n, r)| (n.clone(), r.to_string())).collect()).await?;
    prune(app, &mut lock).await?;
    write_lock(app, &lock).await
}

async fn install(app: &Path, idx: &Value, lock: &mut Map<String, Value>, plan: &BTreeMap<String, (Version, Value)>, asked: &BTreeMap<String, String>) -> Result<()> {
    // The releases of a registry on the web, as packages: those planned, beside those kept, in package.json, and
    // installed by Bun before their files are read.
    let mut packages = packages_of(lock);
    for (name, (version, _)) in plan {
        // Kept as it is, and not Bun's: left to the store.
        let was = lock.get(name);
        if was.is_some_and(|w| w["version"].as_str() == Some(&version.to_string()) && w["package"].is_null()) {
            continue;
        }
        let registry = idx["plugins"][name]["registry"].as_str().map(str::to_string).unwrap_or_else(default_registry);
        if let Source::Http(base) = source_of(&registry) {
            packages.insert(name.clone(), format!("{base}/{name}-{version}.tgz"));
        } else {
            packages.remove(name);
        }
    }
    sync_packages(app, &packages, false)?;
    for (name, (version, meta)) in plan {
        let registry = idx["plugins"][name]["registry"].as_str().map(str::to_string).unwrap_or_else(default_registry);
        let src = &source_of(&registry);
        let was = lock.get(name).cloned();
        let same = was.as_ref().is_some_and(|w| w["version"].as_str() == Some(&version.to_string()));
        let explicit = asked.contains_key(name) || was.as_ref().and_then(|w| w["explicit"].as_bool()).unwrap_or(false);
        let range = asked.get(name).cloned().or_else(|| was.as_ref().and_then(|w| w["range"].as_str().map(str::to_string))).unwrap_or_else(|| "*".into());
        if !same {
            // Into the store (see `vfs`), whole: what the old version had and this one has not is gone with it.
            let mut files = Vec::new();
            for (path, want) in meta["files"].as_object().into_iter().flatten() {
                if path.contains("..") || path.starts_with('/') || path.contains('\\') {
                    bail!("{name}: {path:?} is not a file's name");
                }
                // A program's builds for other machines stay in the registry.
                if let Some(rest) = path.strip_prefix("bin/")
                    && rest.split('/').next() != Some(crate::native_plugins::platform().as_str())
                {
                    continue;
                }
                let bytes = match src {
                    Source::Http(_) => installed_file(app, name, path)?,
                    _ => file(src, name, &version.to_string(), path).await?,
                };
                let got = sha(&bytes);
                if Some(got.as_str()) != want.as_str() {
                    bail!("{name}@{version}: {path} is not the file the registry lists (its checksum differs); nothing of it was installed");
                }
                files.push((path.clone(), bytes));
            }
            crate::vfs::put_plugin(app, name, files).await?;
            println!("{} {name}@{version}", if was.is_some() { "updated" } else { "installed" });
        }
        lock.insert(name.clone(), json!({
            "version": version.to_string(),
            // Sluurp's own registry is not written: the lock reads the same wherever it was installed from.
            "registry": if registry == default_registry() { Value::Null } else { json!(registry) },
            "range": range,
            "explicit": explicit,
            "requires": meta["requires"].clone(),
            // Its main module; an index of before that said none means its first script.
            "main": match meta.get("main") {
                Some(m) => m.clone(),
                None => json!(meta["files"].as_object().and_then(|f| f.keys().find(|k| k.ends_with(".ts") || k.ends_with(".js")).cloned()).unwrap_or_else(|| "index.ts".into())),
            },
            "run": meta["run"].clone(),
            "deps": meta["deps"].clone(),
            "files": meta["files"].clone(),
            // The package Bun installed it from; none for one kept as it was before Bun installed plugins.
            "package": match src {
                Source::Http(_) if same && was.as_ref().is_some_and(|w| w["package"].is_null()) => Value::Null,
                Source::Http(base) => json!(format!("{base}/{name}-{version}.tgz")),
                _ => Value::Null,
            },
        }));
    }
    Ok(())
}

/// A dependency on a plugin of a registry not read yet: the caller reads it, if the app allows it, and resolves again.
#[derive(Debug)]
struct NeedRegistry {
    plugin: String,
    registry: String,
    by: String,
}

impl std::fmt::Display for NeedRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} needs {} from {}", self.by, self.plugin, self.registry)
    }
}

impl std::error::Error for NeedRegistry {}

/// Whether `have` is below what `req` asks for (`0.1.3` for `^0.2.3`): a version too new for it is not.
fn older_than(req: &VersionReq, have: &Version) -> bool {
    use semver::Op;
    !req.matches(have)
        && req.comparators.iter().any(|c| {
            matches!(c.op, Op::Exact | Op::Greater | Op::GreaterEq | Op::Tilde | Op::Caret | Op::Wildcard)
                && *have < Version::new(c.major, c.minor.unwrap_or(0), c.patch.unwrap_or(0))
        })
}

/// A plugin dependency's name, and the registry it is from when it names one (`acme/plugins:invoices`).
pub fn dep_name(key: &str) -> (&str, Option<&str>) {
    match key.rsplit_once(':') {
        Some((registry, name)) if registry.contains('/') && !name.contains('/') => (name, Some(registry)),
        _ => (key, None),
    }
}

/// A plugin.json's `deps` (and the older `requires`), split: bare names are Sluurp plugins
/// (`"billing": "^1.0"`), the rest npm packages (`"npm:pdfmake": "^0.2.20"`), installed by Bun into the app.
pub fn split_deps(meta: &Value) -> (Map<String, Value>, Map<String, Value>) {
    let (mut plugins, mut packages) = (Map::new(), Map::new());
    for (k, v) in meta["requires"].as_object().into_iter().flatten().chain(meta["deps"].as_object().into_iter().flatten()) {
        let (name, from) = dep_name(k);
        let plugin = name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') && from.is_none_or(|r| r.contains('/'));
        (if plugin { &mut plugins } else { &mut packages }).insert(k.clone(), json!(v.as_str().unwrap_or("*")));
    }
    (plugins, packages)
}

/// The npm packages the plugins in `by` name and the app's package.json does not, as `bun add` takes them
/// (`pdfmake@^0.2.20`); the first range asked for a name is the one taken. Anything but `npm:` is refused.
pub fn missing_packages(app: &Path, by: &[(String, Value)]) -> Result<Vec<String>> {
    let pkg: Value = std::fs::read(app.join("package.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    let has = |name: &str| ["dependencies", "devDependencies"].iter().any(|k| pkg[k].get(name).is_some());
    let mut out: BTreeMap<String, String> = BTreeMap::new();
    for (who, packages) in by {
        for (k, v) in packages.as_object().into_iter().flatten() {
            let Some(name) = k.strip_prefix("npm:") else {
                bail!("{who} needs {k}: a plugin's packages are npm's (\"npm:<name>\")");
            };
            if !has(name) {
                let range = v.as_str().filter(|r| !r.is_empty() && *r != "*");
                out.entry(name.to_string()).or_insert_with(|| range.map_or_else(|| name.to_string(), |r| format!("{name}@{r}")));
            }
        }
    }
    Ok(out.into_values().collect())
}

/// Those packages added to the app by Bun (`bun add`): in its package.json and node_modules, as its own are.
pub fn add_packages(app: &Path, specs: &[String]) -> Result<()> {
    if specs.is_empty() {
        return Ok(());
    }
    let exe = std::env::current_exe().context("this executable's path")?;
    let out = std::process::Command::new(&exe).args(["bun", "add"]).args(specs).current_dir(app).output().with_context(|| format!("{} bun add", exe.display()))?;
    if !out.status.success() {
        bail!("bun add {} in {}: {}{}", specs.join(" "), app.display(), String::from_utf8_lossy(&out.stdout).trim(), String::from_utf8_lossy(&out.stderr).trim());
    }
    for spec in specs {
        println!("added {spec}");
    }
    Ok(())
}

/// The plugins in an app's `plugins/` folder, each with the packages its plugin.json names.
pub fn deps_of(app: &Path) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    for entry in crate::vfs::read_dir(&app.join("plugins")) {
        let meta: Value = crate::vfs::read_to_string(&entry.path().join("plugin.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let (_, packages) = split_deps(&meta);
        if !packages.is_empty() {
            out.push((entry.file_name().to_string_lossy().to_string(), Value::Object(packages)));
        }
    }
    out
}

/// What no plugin asked for needs any more, taken away.
/// A plugin from a folder: its files (not its tests or a test run's data) copied, and locked as local.
/// What of a plugin's folder goes into the store: each file's path from it and its bytes (its tests, data and
/// packages left out).
fn folder_contents(from: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    let mut stored = Vec::new();
    let mut stack = vec![from.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d)?.flatten() {
            let path = e.path();
            let rel = path.strip_prefix(from)?.to_string_lossy().replace('\\', "/");
            let top = rel.split('/').next().unwrap_or("");
            if matches!(top, "tests" | "sluurp_data" | ".sluurp" | ".git" | "node_modules") || rel == "README.md" {
                continue;
            }
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            let bytes = std::fs::read(&path)?;
            stored.push((rel, bytes));
        }
    }
    Ok(stored)
}

/// Each file of a plugin's folder by its checksum, as the lock lists a plugin's files.
fn folder_checksums(from: &Path) -> Result<Map<String, Value>> {
    Ok(folder_contents(from)?.iter().map(|(p, b)| (p.clone(), json!(sha(b)))).collect())
}

async fn add_folder(app: &Path, from: &Path, lock: &mut Map<String, Value>) -> Result<()> {
    let meta: Value = serde_json::from_str(&std::fs::read_to_string(from.join("plugin.json"))?).with_context(|| format!("{}/plugin.json", from.display()))?;
    let name = meta["name"].as_str().filter(|n| !n.is_empty()).ok_or_else(|| anyhow!("{}/plugin.json names no plugin", from.display()))?.to_string();
    let stored = folder_contents(from)?;
    let files: Map<String, Value> = stored.iter().map(|(p, b)| (p.clone(), json!(sha(b)))).collect();
    crate::vfs::put_plugin(app, &name, stored).await?;
    let (requires, _) = split_deps(&meta);
    lock.insert(name.clone(), json!({
        "version": meta["version"], "registry": null, "range": "*", "explicit": true, "local": true,
        "from": pathdiff(from, app),
        "requires": requires, "main": meta["main"], "run": meta["run"], "deps": split_deps(&meta).1, "files": files,
    }));
    println!("added {name}@{} from {}", meta["version"].as_str().unwrap_or("?"), from.display());
    Ok(())
}

/// `to` from `base`, with forward slashes (`../plugins-pro/store`); `to` as it is when they share no root.
fn pathdiff(to: &Path, base: &Path) -> String {
    let (to, base) = (to.canonicalize().unwrap_or_else(|_| to.to_path_buf()), base.canonicalize().unwrap_or_else(|_| base.to_path_buf()));
    let (a, b): (Vec<_>, Vec<_>) = (to.components().collect(), base.components().collect());
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    if same == 0 {
        return to.to_string_lossy().replace('\\', "/");
    }
    let mut out: Vec<String> = std::iter::repeat_n("..".to_string(), b.len() - same).collect();
    out.extend(a[same..].iter().map(|c| c.as_os_str().to_string_lossy().to_string()));
    out.join("/")
}

async fn prune(app: &Path, lock: &mut Map<String, Value>) -> Result<()> {
    loop {
        let needed: std::collections::BTreeSet<String> = lock.values().flat_map(|v| v["requires"].as_object().into_iter().flatten().map(|(k, _)| dep_name(k).0.to_string())).collect();
        let orphan = lock.iter().find(|(n, v)| !v["explicit"].as_bool().unwrap_or(false) && !needed.contains(*n)).map(|(n, _)| n.clone());
        let Some(name) = orphan else { return Ok(()) };
        crate::vfs::remove_plugin(app, &name).await?;
        println!("removed {name} (nothing needs it now)");
        lock.remove(&name);
    }
}

/// `sluurp plugin remove peppol`: its files gone, and what only it needed; refused while another needs it.
pub async fn remove(app: &Path, names: &[String], force: bool) -> Result<()> {
    let mut lock = read_lock(app);
    for name in names {
        if !lock.contains_key(name) {
            bail!("{name} is not installed");
        }
        let needed_by: Vec<String> = lock.iter().filter(|(n, v)| *n != name && v["requires"].as_object().into_iter().flatten().any(|(k, _)| dep_name(k).0 == name)).map(|(n, _)| n.clone()).collect();
        if !needed_by.is_empty() && !force {
            bail!("{name} is needed by {}: remove those first", needed_by.join(", "));
        }
        crate::vfs::remove_plugin(app, name).await?;
        lock.remove(name);
        println!("removed {name}");
    }
    prune(app, &mut lock).await?;
    write_lock(app, &lock).await
}

/// `sluurp plugin update [name…]`: each (or every) plugin asked for, to the newest its range allows.
pub async fn update(app: &Path, names: &[String]) -> Result<()> {
    let lock = read_lock(app);
    let explicit = |v: &Value| v["explicit"].as_bool().unwrap_or(false) && !v["local"].as_bool().unwrap_or(false);
    let specs: Vec<String> = lock
        .iter()
        .filter(|(n, v)| explicit(v) && (names.is_empty() || names.contains(n)))
        .map(|(n, v)| {
            let reg = v["registry"].as_str().filter(|r| *r != default_registry()).map(|r| format!("{r}:")).unwrap_or_default();
            format!("{reg}{n}@{}", v["range"].as_str().unwrap_or("*"))
        })
        .collect();
    // One another plugin brought in (blocks, for pages) is named but not asked for: it moves, the rest stay.
    if specs.is_empty() && !names.iter().any(|n| lock.contains_key(n)) {
        println!("nothing to update");
        return Ok(());
    }
    settle(app, &specs, if names.is_empty() { None } else { Some(names) }, false).await
}

/// The name people see: a plugin's `title`, else its name with dashes as spaces and its first letter a capital
/// (`billing-be` is "Billing be"). The name stays its id.
pub fn title_of(name: &str, meta: &Value) -> String {
    if let Some(t) = meta["title"].as_str().filter(|t| !t.trim().is_empty()) {
        return t.trim().to_string();
    }
    let spaced = name.replace(['-', '_'], " ");
    let mut c = spaced.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// `sluurp plugin list`: what is installed, and what the registry has.
pub async fn list(app: &Path) -> Result<()> {
    let lock = read_lock(app);
    println!("Installed in {}:", app.display());
    if lock.is_empty() {
        println!("  none");
    }
    for (n, v) in &lock {
        let meta: Value = crate::vfs::read_to_string(&app.join("plugins").join(n).join("plugin.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        println!("  {} ({n}@{}){}", title_of(n, &meta), v["version"].as_str().unwrap_or("?"), if v["explicit"].as_bool().unwrap_or(false) { "" } else { ", required by another" });
    }
    match combined(app, &BTreeMap::new()).await {
        Ok(idx) => {
            println!("In the registries:");
            for (n, p) in idx["plugins"].as_object().into_iter().flatten() {
                let latest = p["versions"].as_object().into_iter().flatten().filter_map(|(v, _)| Version::parse(v).ok()).max();
                let reg = p["registry"].as_str().filter(|r| *r != default_registry()).map(|r| format!("{r}:")).unwrap_or_default();
                println!("  {} ({reg}{n}@{})  {}", title_of(n, p), latest.map(|v| v.to_string()).unwrap_or_default(), p["description"].as_str().unwrap_or(""));
            }
        }
        Err(e) => println!("The registry could not be read: {e}"),
    }
    Ok(())
}

// ---------------------------------------------------------------- the Marketplace

/// What the Marketplace shows: the registries (each read, or why not), and every plugin in them and in the app,
/// with its listing, its versions newest first (each with its changelog and whether it runs on this Sluurp), the
/// newest that does, the version installed, and whether there is an update. A plugin in the app's `plugins/` that
/// no registry lists is shown as the app's own.
pub async fn catalog(app: &Path, fresh: bool) -> Value {
    let running = Version::parse(env!("CARGO_PKG_VERSION")).unwrap_or(Version::new(0, 0, 0));
    let lock = read_lock(app);
    let owned: BTreeMap<String, String> = BTreeMap::new();
    let mut regs = vec![default_registry()];
    for r in app_registries(app) {
        if !regs.contains(&r) {
            regs.push(r);
        }
    }
    let mut registries = Vec::new();
    let mut plugins: BTreeMap<String, Value> = BTreeMap::new();
    // A sale across Sluurp's own registry (`"discount": { "percent": 30, "label": "Early adopter" }`), as its store charges.
    let mut discount = Value::Null;
    for reg in &regs {
        let read = match allowed(app, reg) {
            Ok(()) => index_cached(reg, fresh).await,
            Err(e) => Err(e),
        };
        match read {
            Ok(idx) => {
                registries.push(json!({ "name": reg, "own": *reg == default_registry() }));
                if *reg == default_registry() && idx["discount"]["percent"].as_f64().is_some_and(|p| p > 0.0 && p < 100.0) {
                    discount = idx["discount"].clone();
                }
                for (name, entry) in idx["plugins"].as_object().into_iter().flatten() {
                    // A name in two registries is Sluurp's own, as installing has it.
                    if plugins.contains_key(name) {
                        continue;
                    }
                    let mut versions: Vec<(Version, Value)> = entry["versions"].as_object().into_iter().flatten().filter_map(|(v, m)| Version::parse(v).ok().map(|v| (v, m.clone()))).collect();
                    versions.sort_by(|a, b| b.0.cmp(&a.0));
                    let fits = |m: &Value| m["sluurp"].as_str().and_then(|s| VersionReq::parse(s).ok()).is_none_or(|r| r.matches(&running));
                    let latest = versions.iter().find(|(_, m)| fits(m)).map(|(v, m)| (v.clone(), m.clone()));
                    let mut item = json!({
                        "name": name, "registry": reg,
                        "versions": versions.iter().map(|(v, m)| json!({
                            "version": v.to_string(), "released": m["released"], "changelog": m["changelog"], "sluurp": m["sluurp"], "fits": fits(m),
                            "requires": m["requires"], "deps": m["deps"],
                        })).collect::<Vec<_>>(),
                        "latest": latest.as_ref().map(|(v, _)| v.to_string()),
                    });
                    for key in LISTING {
                        if !entry[key].is_null() {
                            item[key] = entry[key].clone();
                        }
                    }
                    if let Some((_, m)) = &latest {
                        item["readme"] = json!(m["files"].get("README.md").is_some());
                        item["media"] = json!(m["listing"].as_object().map(|l| l.keys().cloned().collect::<Vec<_>>()).unwrap_or_default());
                        // Its docs (`docs/*.md`), shown on its page.
                        item["docs"] = json!(m["files"].as_object().map(|f| f.keys().filter(|k| k.starts_with("docs/") && k.ends_with(".md")).cloned().collect::<Vec<_>>()).unwrap_or_default());
                    }
                    plugins.insert(name.clone(), item);
                }
            }
            Err(e) => registries.push(json!({ "name": reg, "own": *reg == default_registry(), "error": e.to_string() })),
        }
    }
    // What the app has: installed from a registry (the lock), or put there by hand (a folder with a plugin.json).
    let mut here: Vec<String> = crate::vfs::read_dir(&app.join("plugins")).into_iter().filter(|e| crate::vfs::is_file(&e.path().join("plugin.json"))).filter_map(|e| e.file_name().to_str().map(str::to_string)).collect();
    for name in lock.keys() {
        if !here.contains(name) {
            here.push(name.clone());
        }
    }
    for name in here {
        let meta: Value = crate::vfs::read_to_string(&app.join("plugins").join(&name).join("plugin.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        let item = plugins.entry(name.clone()).or_insert_with(|| {
            let mut own = json!({ "name": name, "registry": null, "versions": [], "latest": null, "own": true });
            for key in LISTING {
                if !meta[key].is_null() {
                    own[key] = meta[key].clone();
                }
            }
            own
        });
        let installed = lock.get(&name).and_then(|l| l["version"].as_str().map(str::to_string)).or_else(|| meta["version"].as_str().map(str::to_string));
        item["installed"] = json!(installed);
        item["locked"] = json!(lock.contains_key(&name));
        item["explicit"] = json!(lock.get(&name).map(|l| l["explicit"].as_bool().unwrap_or(false)).unwrap_or(true));
        let needed_by: Vec<String> = lock.iter().filter(|(n, l)| **n != name && l["requires"].as_object().into_iter().flatten().any(|(k, _)| dep_name(k).0 == name)).map(|(n, _)| n.clone()).collect();
        item["required_by"] = json!(needed_by);
        if let (Some(i), Some(l)) = (installed.as_deref().and_then(|v| Version::parse(v).ok()), item["latest"].as_str().and_then(|v| Version::parse(v).ok())) {
            item["update"] = json!(l > i && lock.contains_key(&name));
        }
    }
    for (name, item) in plugins.iter_mut() {
        if let Some(how) = owned.get(name) {
            item["owned"] = json!(how);
        }
        // The name people see: the release's title, else the installed plugin.json's, else the name in words.
        if item["title"].as_str().is_none_or(|t| t.is_empty()) {
            let meta: Value = crate::vfs::read_to_string(&app.join("plugins").join(name).join("plugin.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
            item["title"] = json!(title_of(name, &meta));
        }
    }
    json!({
        "registries": registries,
        "discount": discount,
        "plugins": plugins.into_values().collect::<Vec<_>>(),
        "sluurp": running.to_string(),
    })
}

/// A plugin's docs (`docs/*.md` of a release), as safe HTML for its page in the Marketplace: each page without its
/// front matter, its pictures inlined, nothing that could run (see `markdown_pages::to_safe_html`). Every file is
/// checked against the registry's index.
pub async fn docs_html(app: &Path, name: &str, version: &str) -> Result<String> {
    let catalog = catalog(app, false).await;
    let item = catalog["plugins"].as_array().into_iter().flatten().find(|p| p["name"] == name).cloned().ok_or_else(|| anyhow!("no plugin {name}"))?;
    let registry = item["registry"].as_str().ok_or_else(|| anyhow!("{name} is the app's own"))?.to_string();
    allowed(app, &registry)?;
    let idx = index_cached(&registry, false).await?;
    let files = idx["plugins"][name]["versions"][version]["files"].as_object().cloned().unwrap_or_default();
    let src = source_of(&registry);
    let checked = |path: String| {
        let want = files.get(&path).and_then(Value::as_str).map(str::to_string);
        let src = &src;
        async move {
            let want = want.ok_or_else(|| anyhow!("{path} is not in the release"))?;
            let bytes = file(src, name, version, &path).await?;
            if sha(&bytes) != want {
                bail!("{name}@{version}: {path} is not the file the registry lists");
            }
            Ok::<Vec<u8>, anyhow::Error>(bytes)
        }
    };
    let mut pages: Vec<&String> = files.keys().filter(|k| k.starts_with("docs/") && k.ends_with(".md") && !k[5..].contains('/')).collect();
    pages.sort();
    let mut out = String::new();
    for page in pages {
        let text = String::from_utf8_lossy(&checked(page.clone()).await?).replace("\r\n", "\n");
        let (_, body) = crate::markdown_pages::split(&text);
        // Its pictures, beside it in docs/, as data: addresses (they are shown in the admin, signed in).
        let mut pictures = std::collections::HashMap::new();
        for (rel, kind) in crate::markdown_pages::local_pictures(body) {
            if let Ok(bytes) = checked(format!("docs/{rel}")).await {
                pictures.insert(rel, format!("data:{kind};base64,{}", base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes)));
            }
        }
        out.push_str(&crate::markdown_pages::to_safe_html(body, &|src| pictures.get(src).cloned()));
    }
    Ok(out)
}

/// A file of a plugin's release, for the Marketplace to show (its README, a picture, a short video): one the
/// release lists, checked against its checksum, with its type.
pub async fn listing_file(app: &Path, name: &str, version: &str, path: &str) -> Result<(Vec<u8>, &'static str)> {
    if path.contains("..") || path.starts_with('/') || path.contains('\\') {
        bail!("{path:?} is not a file's name");
    }
    let catalog = catalog(app, false).await;
    let item = catalog["plugins"].as_array().into_iter().flatten().find(|p| p["name"] == name).cloned().ok_or_else(|| anyhow!("no plugin {name}"))?;
    let registry = item["registry"].as_str().ok_or_else(|| anyhow!("{name} is the app's own"))?.to_string();
    allowed(app, &registry)?;
    let idx = index_cached(&registry, false).await?;
    let meta = &idx["plugins"][name]["versions"][version];
    let want = meta["files"].get(path).or_else(|| meta["listing"].get(path)).and_then(Value::as_str).ok_or_else(|| anyhow!("{name}@{version} has no {path}"))?;
    let bytes = file(&source_of(&registry), name, version, path).await?;
    if sha(&bytes) != want {
        bail!("{name}@{version}: {path} is not the file the registry lists");
    }
    let kind = match path.rsplit('.').next().unwrap_or("").to_ascii_lowercase().as_str() {
        "md" => "text/markdown; charset=utf-8",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "avif" => "image/avif",
        "mp4" => "video/mp4",
        "webm" => "video/webm",
        _ => bail!("{path}: the Marketplace shows Markdown, pictures and short videos"),
    };
    Ok((bytes, kind))
}

// ---------------------------------------------------------------- making plugins

/// `sluurp plugin new NAME --registry DIR`: a plugin's folder in a registry checkout, to write.
pub fn new(registry: &Path, name: &str) -> Result<()> {
    parse_spec(name)?;
    let dir = registry.join(name);
    if dir.exists() {
        bail!("{} is there already", dir.display());
    }
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("plugin.json"), serde_json::to_string_pretty(&json!({
        "name": name,
        "version": "0.1.0",
        "description": "What it does, in a sentence.",
        "main": format!("{name}.ts"),
        "sluurp": format!(">={}", env!("CARGO_PKG_VERSION")),
        "deps": {},
    }))? + "\n")?;
    // A release needs its version's section here (`release` refuses one without).
    std::fs::write(dir.join("CHANGELOG.md"), "# Changelog\n\n## 0.1.0\n\n- First release.\n")?;
    std::fs::write(dir.join(format!("{name}.ts")), format!("// {name}: a Sluurp plugin. Import other plugins as `plugin:name`, and its own files as `./file.ts`.\n\nexport const extensions: string[] = [];\n"))?;
    // Files kept byte for byte: a checkout that changed line endings would change their checksums.
    if !registry.join(".gitattributes").exists() {
        std::fs::write(registry.join(".gitattributes"), "* -text\n")?;
    }
    if !registry.join("index.json").exists() {
        std::fs::write(registry.join("index.json"), "{ \"plugins\": {} }\n")?;
    }
    // Editors see Sluurp's types, opened on the repository or on the plugin alone: `.sluurp/` (not committed).
    crate::app_types::write(registry);
    let ignore = std::fs::read_to_string(registry.join(".gitignore")).unwrap_or_default();
    if !ignore.lines().any(|l| l.trim() == ".sluurp/") {
        std::fs::write(registry.join(".gitignore"), format!("{ignore}.sluurp/\n"))?;
    }
    std::fs::write(dir.join("tsconfig.json"), serde_json::to_string_pretty(&json!({
        "extends": "../.sluurp/tsconfig.json",
        "include": ["**/*.ts", "**/*.tsx", "../.sluurp/types/sluurp-global.d.ts", "../.sluurp/types/sluurp-server.d.ts", "../.sluurp/types/vendored.d.ts"],
    }))? + "\n")?;
    println!("made {}: write it, then sluurp plugin release {name} --registry {}", dir.display(), registry.display());
    Ok(())
}

/// `sluurp plugin release NAME --registry DIR`: its version, files and their checksums put in the registry's
/// `index.json`, committed and tagged `name@version` in the registry's git repository; pushing is yours.
pub fn release(registry: &Path, name: &str) -> Result<()> {
    let dir = registry.join(name);
    let meta: Value = serde_json::from_str(&std::fs::read_to_string(dir.join("plugin.json")).with_context(|| format!("{}/plugin.json", dir.display()))?)?;
    let version = Version::parse(meta["version"].as_str().unwrap_or("")).context("plugin.json's version is not a version (1.2.3)")?;
    let (plugins, packages) = split_deps(&meta);
    for (dep, range) in &plugins {
        VersionReq::parse(range.as_str().unwrap_or("")).with_context(|| format!("requires {dep}: not a range"))?;
    }
    // Every file of the folder but its tsconfig.json (an editor's, here), by its path in the folder.
    let mut files = Map::new();
    let mut listing = Map::new();
    // In a git repository, what the release commits: the files git keeps or would add, never what it ignores
    // (an editor's `.sluurp/`), as the tag holds nothing else to install from.
    let kept: Option<std::collections::HashSet<String>> = registry.join(".git").exists().then(|| {
        let out = std::process::Command::new("git").arg("-C").arg(registry).args(["ls-files", "-co", "--exclude-standard", "--", name]).output();
        out.map(|o| String::from_utf8_lossy(&o.stdout).lines().filter_map(|l| l.strip_prefix(&format!("{name}/")).map(str::to_string)).collect()).unwrap_or_default()
    });
    let mut stack = vec![dir.clone()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d)?.flatten() {
            let p = e.path();
            if p.is_dir() {
                // A program's sources stay in the repository, as do the plugin's tests; its builds, in
                // bin/<platform>/, are released.
                if !(d == dir && p.file_name().is_some_and(|n| n == "src" || n == "tests")) {
                    stack.push(p);
                }
            // Its plugin.json goes too: what it says at run time (routes, deps, takes) is the server's to read.
            } else if p.file_name().is_some_and(|n| n != "tsconfig.json") {
                let rel = p.strip_prefix(&dir)?.to_string_lossy().replace('\\', "/");
                if kept.as_ref().is_some_and(|k| !k.contains(&rel)) {
                    continue;
                }
                // What the Marketplace shows (media/: images, short videos) is listed, not installed.
                let into = if rel.starts_with("media/") { &mut listing } else { &mut files };
                into.insert(rel, json!(sha(&std::fs::read(&p)?)));
            }
        }
    }
    let run = meta["run"].clone();
    // A main module where the plugin names one, or has an index.ts; a plugin of functions, migrations and admin
    // screens alone has none.
    let main = meta["main"].as_str().or(files.contains_key("index.ts").then_some("index.ts"));
    if let Some(m) = main
        && run.is_null()
        && !files.contains_key(m)
    {
        bail!("its main file {m} is not in {}", dir.display());
    }
    let index_file = registry.join("index.json");
    let mut idx: Value = std::fs::read_to_string(&index_file).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_else(|| json!({ "plugins": {} }));
    let mut entry = json!({ "sluurp": meta["sluurp"], "requires": plugins, "main": main, "files": files });
    if !packages.is_empty() {
        entry["deps"] = Value::Object(packages);
    }
    if !run.is_null() {
        entry["run"] = run;
    }
    if !listing.is_empty() {
        entry["listing"] = Value::Object(listing);
    }
    // Every release says what changed: its section of CHANGELOG.md (`## 1.2.0`, a date after it allowed).
    let changes = std::fs::read_to_string(dir.join("CHANGELOG.md")).unwrap_or_default();
    let Some(said) = changelog_section(&changes, &version.to_string()) else {
        bail!("{name}/CHANGELOG.md has no section for {version}: add `## {version}` and what changed");
    };
    entry["changelog"] = json!(said);
    if let Some(was) = idx["plugins"][name]["versions"].get(version.to_string()) {
        let mut same = was.clone();
        same.as_object_mut().map(|m| m.remove("released"));
        if same != entry {
            bail!("{name}@{version} is released already, with other files: raise the version in plugin.json");
        }
        entry["released"] = was["released"].clone();
    } else {
        entry["released"] = json!(time::OffsetDateTime::now_utc().date().to_string());
    }
    // How the Marketplace shows it, from its newest release.
    for key in LISTING {
        match meta.get(key) {
            Some(v) if !v.is_null() => idx["plugins"][name][key] = v.clone(),
            _ => {
                idx["plugins"][name].as_object_mut().map(|m| m.remove(key));
            }
        }
    }
    idx["plugins"][name]["versions"][version.to_string()] = entry;
    std::fs::write(&index_file, serde_json::to_string_pretty(&idx)? + "\n")?;
    let tag = format!("{name}@{version}");
    let git = |args: &[&str]| std::process::Command::new("git").arg("-C").arg(registry).args(args).status().map(|s| s.success()).unwrap_or(false);
    if registry.join(".git").exists() {
        if !(git(&["add", name, "index.json"]) && git(&["commit", "-m", &tag]) && git(&["tag", "-a", &tag, "-m", &tag])) {
            bail!("index.json is updated, but committing and tagging {tag} failed: do it by hand");
        }
        println!("released {tag}: git -C {} push --follow-tags", registry.display());
    } else {
        println!("index.json updated for {tag}; commit it and tag the commit {tag}");
    }
    Ok(())
}

/// The text under `## <version>` in a changelog, up to the next `## `; None when there is none or it is empty.
pub fn changelog_section(changelog: &str, version: &str) -> Option<String> {
    let mut lines = changelog.lines();
    lines.by_ref().find(|l| {
        let head = l.trim_start_matches("## ").trim_start_matches('[').trim_start_matches('v');
        l.starts_with("## ") && (head.starts_with(&format!("{version} ")) || head.starts_with(&format!("{version}]")) || head.trim() == version)
    })?;
    let body: Vec<&str> = lines.take_while(|l| !l.starts_with("## ")).collect();
    let text = body.join("\n").trim().to_string();
    (!text.is_empty()).then_some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_requirement_is_short_only_when_what_is_here_is_older_than_its_range() {
        let older = |req: &str, have: &str| older_than(&VersionReq::parse(req).unwrap(), &Version::parse(have).unwrap());
        assert!(older("^0.2.3", "0.1.3"), "Storefront 0.1.3 for ^0.2.3: upgraded");
        assert!(!older("^0.2.3", "0.3.0"), "Blocks 0.3.0 for ^0.2.3: newer, kept");
        assert!(!older("^0.1.0", "0.2.1"), "Billing 0.2.1 for ^0.1.0: newer, kept");
        assert!(!older("^1.0.0", "1.4.0"), "within the range");
        assert!(older(">=2", "1.9.0"));
    }

    #[test]
    fn a_plugins_docs_carry_nothing_that_runs() {
        let md = "# Hi\n\n<p class=\"lead\">Lead <script>alert(1)</script></p>\n\n[ok](https://x.test) [bad](javascript:alert(1)) <img src=x onerror=alert(1)>\n\n![shot](shot.png) ![gone](other.png)\n";
        let html = crate::markdown_pages::to_safe_html(md, &|src| (src == "shot.png").then(|| "data:image/png;base64,AA==".to_string()));
        assert!(!html.contains("<script") && !html.contains("onerror") && !html.contains("javascript:"), "{html}");
        // Raw HTML down to its words; a link to anything but http(s) or mailto down to its text.
        assert!(html.contains("Lead") && html.contains("href=\"https://x.test\"") && html.contains("bad") && html.matches("<a ").count() == 1, "{html}");
        assert!(html.contains("src=\"data:image/png;base64,AA==\"") && html.contains("src=\"\""), "{html}");
    }

    #[test]
    fn a_plugin_is_shown_by_its_title_else_its_name_in_words() {
        assert_eq!(title_of("billing-be", &json!({ "title": "Billing BE" })), "Billing BE");
        assert_eq!(title_of("billing-be", &json!({})), "Billing be");
        assert_eq!(title_of("kv", &Value::Null), "Kv");
    }

    #[test]
    fn a_releases_changelog_section() {
        let log = "# Changes\n\n## 1.1.0 - 2026-10-04\n\n- Faster.\n\n## [1.0.0]\n\nFirst.\n";
        assert_eq!(changelog_section(log, "1.1.0").as_deref(), Some("- Faster."));
        assert_eq!(changelog_section(log, "1.0.0").as_deref(), Some("First."));
        assert_eq!(changelog_section(log, "2.0.0"), None);
    }

    fn idx() -> Value {
        json!({ "plugins": {
            "base": { "versions": { "1.0.0": { "requires": {} }, "1.4.0": { "requires": {} }, "2.0.0": { "requires": {} } } },
            "mid": { "versions": { "1.0.0": { "requires": { "base": "^1.2" } } } },
            "other": { "versions": { "1.0.0": { "requires": { "base": "^2" } } } },
            "future": { "versions": { "1.0.0": { "sluurp": ">=99.0.0", "requires": {} } } },
        } })
    }

    #[test]
    fn requirements_are_resolved_to_the_highest_allowed() {
        let plan = resolve(&idx(), &[parse_spec("mid").unwrap()]).unwrap();
        assert_eq!(plan["base"].0.to_string(), "1.4.0");
        assert_eq!(plan["mid"].0.to_string(), "1.0.0");
    }

    #[test]
    fn ranges_no_version_meets_are_refused_naming_both() {
        let err = resolve(&idx(), &[parse_spec("mid").unwrap(), parse_spec("other").unwrap()]).unwrap_err().to_string();
        assert!(err.contains("base") && err.contains("mid@1.0.0") && err.contains("other@1.0.0"), "{err}");
    }

    #[test]
    fn a_plugin_for_a_later_sluurp_is_not_chosen() {
        assert!(resolve(&idx(), &[parse_spec("future").unwrap()]).is_err());
    }

    #[test]
    fn deps_split_into_plugins_of_any_registry_and_packages() {
        let (plugins, packages) = split_deps(&json!({ "deps": {
            "billing": "^1", "acme/plugins:invoices": "^2", "npm:ms": "^2", "jsr:@std/path": "^1", "https://esm.sh/d3@7": "", "font:Inter": ""
        } }));
        assert_eq!(plugins.keys().collect::<Vec<_>>(), ["billing", "acme/plugins:invoices"]);
        assert_eq!(packages.len(), 4);
        assert_eq!(dep_name("acme/plugins:invoices"), ("invoices", Some("acme/plugins")));
        assert_eq!(dep_name("billing"), ("billing", None));
    }

    #[test]
    fn a_plugin_of_a_registry_not_read_asks_for_it() {
        let mut i = idx();
        i["plugins"]["uses"] = json!({ "versions": { "1.0.0": { "requires": { "acme/plugins:base": "^1" } } } });
        let err = resolve(&i, &[parse_spec("uses").unwrap()]).unwrap_err();
        let need = err.downcast_ref::<NeedRegistry>().expect("asks for the registry");
        assert_eq!((need.plugin.as_str(), need.registry.as_str()), ("base", "acme/plugins"));
    }

    #[test]
    fn nothing_to_say_leaves_package_json_untouched() {
        let app = std::env::temp_dir().join(format!("sluurp-pkg-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&app);
        std::fs::create_dir_all(&app).unwrap();
        let text = "{\n  \"name\": \"a\",\n  \"dependencies\": { \"react\": \"^19\" }\n}\n";
        std::fs::write(app.join("package.json"), text).unwrap();
        let before = std::fs::metadata(app.join("package.json")).unwrap().modified().unwrap();
        change_sluurp(&app, |s| {
            s.insert("plugins".into(), json!({}));
        })
        .unwrap();
        assert_eq!(std::fs::read_to_string(app.join("package.json")).unwrap(), text);
        assert_eq!(std::fs::metadata(app.join("package.json")).unwrap().modified().unwrap(), before);
        change_sluurp(&app, |s| {
            s.insert("registries".into(), json!(["acme/plugins"]));
        })
        .unwrap();
        assert!(std::fs::read_to_string(app.join("package.json")).unwrap().contains("acme/plugins"));
        let _ = std::fs::remove_dir_all(&app);
    }

    #[test]
    fn a_pinned_version() {
        let plan = resolve(&idx(), &[parse_spec("base@1.0.0").unwrap()]).unwrap();
        assert_eq!(plan["base"].0.to_string(), "1.0.0");
    }

    #[tokio::test]
    async fn a_folder_the_app_ships_is_taken_again_once_it_changed() {
        let app = std::env::temp_dir().join(format!("sluurp-folder-plugin-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&app);
        std::fs::create_dir_all(app.join("plugins/notes")).unwrap();
        std::fs::write(app.join("package.json"), r#"{ "sluurp": { "plugins": { "notes": "file:plugins/notes" } } }"#).unwrap();
        std::fs::write(app.join("plugins/notes/plugin.json"), r#"{ "name": "notes", "version": "1.0.0" }"#).unwrap();
        std::fs::write(app.join("plugins/notes/index.ts"), "export const said = 1;").unwrap();
        let db: std::sync::Arc<dyn crate::storage::Storage> = std::sync::Arc::new(crate::storage::sqlite::SqliteStore::open_in_memory(crate::sys::Sys::production()).unwrap());
        db.sql_script("CREATE TABLE IF NOT EXISTS _settings (key TEXT PRIMARY KEY, value TEXT)").await.ok();
        crate::vfs::serve(&app, "", db).await.unwrap();
        install_locked(&app).await.unwrap();
        let stored = || crate::vfs::read_to_string(&app.join("plugins/notes/index.ts")).unwrap();
        assert_eq!(stored(), "export const said = 1;");
        // Deployed again with a change: the store follows the folder, as it follows a package's new version.
        std::fs::write(app.join("plugins/notes/index.ts"), "export const said = 2;").unwrap();
        install_locked(&app).await.unwrap();
        assert_eq!(stored(), "export const said = 2;");
        assert_eq!(read_lock(&app)["notes"]["local"], json!(true));
        // What the app names stays named.
        assert_eq!(package_json(&app)["sluurp"]["plugins"]["notes"], json!("file:plugins/notes"));
        let _ = std::fs::remove_dir_all(&app);
    }

    thread_local! {
        /// Bun's install, stood in for in a test: what it puts in node_modules.
        pub(super) static FAKE_BUN: std::cell::RefCell<Option<Box<dyn Fn(&Path)>>> = const { std::cell::RefCell::new(None) };
    }

    /// A data folder whose store has older plugins than the app names (a checkout started on old local data): the app's
    /// package.json wins. Its packages are installed at the versions it names, a plugin it now ships as a folder is
    /// taken from the folder, and its package.json is left as it was.
    #[tokio::test]
    async fn the_apps_package_json_wins_over_an_older_store() {
        let app = std::env::temp_dir().join(format!("sluurp-older-store-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&app);
        let new_url = "https://example.test/registry/notes-2.0.0.tgz";
        let old_url = "https://example.test/registry/notes-1.0.0.tgz";
        let package = format!(
            "{{\n  \"dependencies\": {{\n    \"@sluurp-plugins/notes\": \"{new_url}\",\n    \"react\": \"^19\"\n  }},\n  \"sluurp\": {{\n    \"plugins\": {{\n      \"billing\": \"file:plugins/billing\"\n    }}\n  }}\n}}\n"
        );
        std::fs::create_dir_all(app.join("plugins/billing")).unwrap();
        std::fs::write(app.join("package.json"), &package).unwrap();
        std::fs::write(app.join("plugins/billing/plugin.json"), r#"{ "name": "billing", "version": "0.2.0" }"#).unwrap();
        std::fs::write(app.join("plugins/billing/index.ts"), "export const from = 'folder';").unwrap();
        // node_modules as an older install left it: notes at 1.0.0, what the store has too.
        let installed = |app: &Path, version: &str| {
            let dir = app.join("node_modules/@sluurp-plugins/notes");
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join("plugin.json"), format!(r#"{{ "name": "notes", "version": "{version}" }}"#)).unwrap();
            std::fs::write(dir.join("index.ts"), format!("export const v = '{version}';")).unwrap();
        };
        installed(&app, "1.0.0");
        let db: std::sync::Arc<dyn crate::storage::Storage> = std::sync::Arc::new(crate::storage::sqlite::SqliteStore::open_in_memory(crate::sys::Sys::production()).unwrap());
        db.sql_script("CREATE TABLE IF NOT EXISTS _settings (key TEXT PRIMARY KEY, value TEXT)").await.ok();
        crate::vfs::serve(&app, "", db).await.unwrap();
        // The store: notes 1.0.0 from its package, billing from the registry (before the app shipped it as a folder).
        crate::vfs::put_plugin(&app, "notes", vec![("plugin.json".into(), br#"{ "name": "notes", "version": "1.0.0" }"#.to_vec())]).await.unwrap();
        crate::vfs::put_plugin(&app, "billing", vec![("plugin.json".into(), br#"{ "name": "billing", "version": "0.1.0" }"#.to_vec())]).await.unwrap();
        let billing_files = folder_checksums(&app.join("plugins/billing")).unwrap();
        let lock = json!({ "plugins": {
            "notes": { "version": "1.0.0", "range": "=1.0.0", "explicit": true, "package": old_url, "files": {} },
            "billing": { "version": "0.1.0", "range": "*", "explicit": true, "package": "https://example.test/registry/billing-0.1.0.tgz", "files": billing_files },
        }});
        crate::vfs::put_file(&app, LOCK, lock.to_string().as_bytes()).await.unwrap();
        // Bun's install, stood in for: what package.json names, put in node_modules.
        let runs = std::rc::Rc::new(std::cell::Cell::new(0));
        let counted = runs.clone();
        FAKE_BUN.with(|f| {
            *f.borrow_mut() = Some(Box::new(move |at: &Path| {
                counted.set(counted.get() + 1);
                installed(at, "2.0.0");
            }))
        });
        install_locked(&app).await.unwrap();
        assert_eq!(runs.get(), 1, "Bun's install runs once, for the package whose installed copy is not the one named");
        assert_eq!(std::fs::read_to_string(app.join("package.json")).unwrap(), package, "package.json is the app's: not rewritten");
        let lock = read_lock(&app);
        assert_eq!((lock["notes"]["version"].clone(), lock["notes"]["package"].clone()), (json!("2.0.0"), json!(new_url)));
        assert_eq!(lock["billing"]["local"], json!(true));
        assert_eq!(crate::vfs::read_to_string(&app.join("plugins/billing/index.ts")).unwrap(), "export const from = 'folder';");
        // Started again: nothing to do.
        install_locked(&app).await.unwrap();
        assert_eq!(runs.get(), 1);
        FAKE_BUN.with(|f| *f.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&app);
    }

    /// Two servers started on one app folder at once: one installs, the other waits for it and finds nothing to do.
    #[test]
    fn two_starts_on_one_folder_install_once() {
        let app = std::env::temp_dir().join(format!("sluurp-two-starts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&app);
        let url = "https://example.test/registry/notes-2.0.0.tgz";
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("package.json"), format!("{{\n  \"dependencies\": {{\n    \"@sluurp-plugins/notes\": \"{url}\"\n  }}\n}}\n")).unwrap();
        let runs = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let start = |app: std::path::PathBuf, runs: std::sync::Arc<std::sync::atomic::AtomicUsize>| {
            std::thread::spawn(move || {
                FAKE_BUN.with(|f| {
                    *f.borrow_mut() = Some(Box::new(move |at: &Path| {
                        runs.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        // Slow enough for the other start to arrive meanwhile.
                        std::thread::sleep(std::time::Duration::from_millis(200));
                        let dir = at.join("node_modules/@sluurp-plugins/notes");
                        std::fs::create_dir_all(&dir).unwrap();
                        std::fs::write(dir.join("plugin.json"), r#"{ "name": "notes", "version": "2.0.0" }"#).unwrap();
                    }))
                });
                sync_packages(&app, &BTreeMap::from([("notes".to_string(), url.to_string())]), false).unwrap();
            })
        };
        let a = start(app.clone(), runs.clone());
        let b = start(app.clone(), runs.clone());
        a.join().unwrap();
        b.join().unwrap();
        assert_eq!(runs.load(std::sync::atomic::Ordering::SeqCst), 1, "installed once");
        let _ = std::fs::remove_dir_all(&app);
    }

    /// Installed by a deploy's own `bun install` (no record of ours), as bun.lock has it: nothing to install when the
    /// server starts — the website's registry is the website, which is not up yet then — and the record is written.
    #[test]
    fn a_package_bun_installed_as_locked_is_not_installed_again() {
        let app = std::env::temp_dir().join(format!("sluurp-bun-installed-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&app);
        let url = "https://example.test/registry/notes-2.0.0.tgz";
        std::fs::create_dir_all(app.join("node_modules/@sluurp-plugins/notes")).unwrap();
        std::fs::write(app.join("node_modules/@sluurp-plugins/notes/plugin.json"), r#"{ "name": "notes", "version": "2.0.0" }"#).unwrap();
        std::fs::write(app.join("package.json"), format!("{{\n  \"dependencies\": {{\n    \"@sluurp-plugins/notes\": \"{url}\"\n  }}\n}}\n")).unwrap();
        std::fs::write(app.join("bun.lock"), format!("{{\n  \"packages\": {{\n    \"@sluurp-plugins/notes\": [\"@sluurp-plugins/notes@{url}\", {{}}, \"sha512-x\"],\n  }}\n}}\n")).unwrap();
        let runs = std::rc::Rc::new(std::cell::Cell::new(0));
        let counted = runs.clone();
        FAKE_BUN.with(|f| *f.borrow_mut() = Some(Box::new(move |_: &Path| counted.set(counted.get() + 1))));
        sync_packages(&app, &BTreeMap::from([("notes".to_string(), url.to_string())]), true).unwrap();
        assert_eq!(runs.get(), 0, "no install: bun.lock has it, node_modules holds it");
        let record: Value = serde_json::from_slice(&std::fs::read(app.join(INSTALLED)).unwrap()).unwrap();
        assert_eq!(record["notes"], json!({ "from": url, "version": "2.0.0" }));
        // Locked to another URL: installed again.
        std::fs::remove_file(app.join(INSTALLED)).unwrap();
        std::fs::write(app.join("bun.lock"), "\"@sluurp-plugins/notes@https://example.test/registry/notes-1.0.0.tgz\"").unwrap();
        sync_packages(&app, &BTreeMap::from([("notes".to_string(), url.to_string())]), true).unwrap();
        assert_eq!(runs.get(), 1);
        FAKE_BUN.with(|f| *f.borrow_mut() = None);
        let _ = std::fs::remove_dir_all(&app);
    }
}
