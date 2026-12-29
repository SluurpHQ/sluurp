//! Core asking an app's plugins: their files by convention, each run as the system.
//!
//! ```text
//! plugins/<p>/site/head.ts      { origin, path }  →  { title?, tags } for a page at that address, or null
//! plugins/<p>/site/sitemap.ts   { origin }        →  <url> entries for /sitemap.xml
//! plugins/<p>/site/feed.ts      { origin, dir }   →  an Atom feed for <dir>feed.xml, or null
//! plugins/<p>/mcp.ts            LIST → [tools]; CALL { name, args } → { text, undo? } or null when not its tool
//! plugins/<p>/hooks/_all.ts     record hooks, run before the app's own (and hooks/<collection>.ts)
//! plugins/<p>/rooms/<x>.ts      JOIN { topic } as the joiner, for the live rooms `<x>:…`; under 400 lets them in
//! plugins/<p>/pins.ts           as the caller: { kind, readable: [ids], kept: [ids] }, what they may pin of it
//! plugins/<p>/migrate.ts        a migration's section named for the plugin ({ "content": … }), applied
//! ```
//!
//! A plugin without the file is simply not asked.

use crate::api::Ctx;
use crate::storage::Storage;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// Whether a plugin runs here: any plugin, except a dev tool (`"dev": true` in its `plugin.json`: the Storyboard,
/// Hawkeye) in production, where it stays in the folder and does nothing.
///
/// Whether a plugin is active in this environment (dev-only plugins stay off in production).
pub fn active(root: &Path, plugin: &str) -> bool {
    !(manifest(root, plugin)["dev"].as_bool() == Some(true) && crate::config::environment() == "production")
}

/// Whether a plugin is a dev tool (`"dev": true`), which a swarm, being production, never takes.
pub fn dev_tool(root: &Path, plugin: &str) -> bool {
    manifest(root, plugin)["dev"].as_bool() == Some(true)
}

/// The plugins installed in the app at `root` that run here (see `active`): their folder names.
pub fn installed(root: &Path) -> Vec<String> {
    let mut out: Vec<String> = crate::vfs::read_dir(&root.join("plugins"))
        .into_iter()
        .filter(|e| e.is_dir())
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .filter(|name| active(root, name))
        .collect();
    out.sort();
    out
}

/// Every plugin folder of the app, running or not.
pub fn installed_all(root: &Path) -> Vec<String> {
    let mut out: Vec<String> = crate::vfs::read_dir(&root.join("plugins"))
        .into_iter()
        .filter(|e| e.is_dir())
        .filter_map(|e| e.file_name().to_str().map(str::to_string))
        .collect();
    out.sort();
    out
}

/// Where a request under `/api` goes when Sluurp has no route of its own for it: the plugin whose `plugin.json`
/// claims it, as `(plugin, function, rest, largest body)`.
///
/// ```json
/// "routes": [
///   { "base": "/api/pages" },
///   { "base": "/api", "paths": ["shared/*", "shared/*/cover"], "fn": "api", "maxBody": 10 }
/// ]
/// ```
///
/// Under `base`, what matches one of `paths` (default `**`; `*` a segment, `**` any number) goes to
/// `functions/<fn>.ts` (default `api`), the address after `base` its router's; `maxBody` in MB, 2 when left out.
/// The longest base wins, then the plugin's name, so the answer never depends on the order folders are read in.
pub fn route(root: &Path, path: &str) -> Option<(String, String, String, usize)> {
    let mut best: Option<(usize, String, String, String, usize)> = None;
    for plugin in installed(root) {
        let manifest = manifest(root, &plugin);
        for r in manifest["routes"].as_array().into_iter().flatten() {
            let Some(base) = r["base"].as_str().map(|b| b.trim_end_matches('/')) else { continue };
            let Some(rest) = path.strip_prefix(base).filter(|r| r.is_empty() || r.starts_with('/')) else { continue };
            let rest = rest.trim_start_matches('/');
            let paths: Vec<&str> = r["paths"].as_array().map(|p| p.iter().filter_map(Value::as_str).collect()).unwrap_or_else(|| vec!["**"]);
            if !paths.iter().any(|p| matches(p, rest)) {
                continue;
            }
            let better = best.as_ref().is_none_or(|(len, name, ..)| base.len() > *len || (base.len() == *len && plugin < *name));
            if better {
                let function = r["fn"].as_str().unwrap_or("api").to_string();
                let max = r["maxBody"].as_u64().unwrap_or(2) as usize * 1024 * 1024;
                best = Some((base.len(), plugin.clone(), function, rest.to_string(), max));
            }
        }
    }
    best.map(|(_, p, f, r, m)| (p, f, r, m))
}

/// A route's pattern against an address: `*` one segment, `**` any number of them (none too).
fn matches(pattern: &str, path: &str) -> bool {
    fn go(p: &[&str], s: &[&str]) -> bool {
        match (p.first(), s.first()) {
            (None, None) => true,
            (Some(&"**"), _) => go(&p[1..], s) || (!s.is_empty() && go(p, &s[1..])),
            (Some(&"*"), Some(_)) => go(&p[1..], &s[1..]),
            (Some(a), Some(b)) => a == b && go(&p[1..], &s[1..]),
            _ => false,
        }
    }
    let split = |x: &str| x.split('/').filter(|s| !s.is_empty()).map(str::to_string).collect::<Vec<_>>();
    let (p, s) = (split(pattern), split(path));
    go(&p.iter().map(String::as_str).collect::<Vec<_>>(), &s.iter().map(String::as_str).collect::<Vec<_>>())
}

/// The hosts a plugin's `plugin.json` says its code may fetch, private ones too (`"fetch": ["localhost", "127.0.0.1"]`):
/// the AI plugin's local models (Ollama, LM Studio). Installing the plugin is saying yes to them.
pub fn fetch_hosts(root: &Path, plugin: &str) -> Vec<String> {
    manifest(root, plugin)["fetch"].as_array().into_iter().flatten().filter_map(|h| h.as_str().map(str::to_string)).collect()
}

/// A plugin's `plugin.json`, read again only when it changed.
pub(crate) fn manifest(root: &Path, plugin: &str) -> Value {
    use std::sync::{LazyLock, Mutex};
    static READ: LazyLock<Mutex<std::collections::HashMap<PathBuf, (Vec<u8>, Value)>>> = LazyLock::new(Default::default);
    let file = root.join("plugins").join(plugin).join("plugin.json");
    // Parsed again only when its bytes changed (from the store, or a linked plugin's folder; see `vfs`).
    let Ok(bytes) = crate::vfs::read(&file) else { return Value::Null };
    if let Some((was, v)) = READ.lock().ok().and_then(|m| m.get(&file).cloned())
        && was == bytes
    {
        return v;
    }
    let v: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if let Ok(mut m) = READ.lock() {
        m.insert(file, (bytes, v.clone()));
    }
    v
}

/// A plugin's file, linked with what it imports, read from the app's folder; none when it has no such file.
async fn source(root: &Path, plugin: &str, file: &str) -> Option<String> {
    for ext in ["ts", "js"] {
        let label = format!("plugins/{plugin}/{file}.{ext}");
        let Ok(text) = crate::vfs::read_to_string(&root.join(&label)) else { continue };
        let reader = |p: String| -> futures::future::BoxFuture<'_, Option<String>> {
            let at = root.join(&p);
            Box::pin(async move { crate::vfs::read_to_string(&at).ok() })
        };
        return Some(crate::server_link::link(&label, text, &reader).await);
    }
    None
}

/// Run a plugin's file as the system: what it answered, when it answered without an error.
pub async fn call(db: Arc<dyn Storage>, root: &Path, project: &str, plugin: &str, file: &str, method: &str, body: Value) -> Option<Value> {
    call_asking(db, root, project, plugin, file, method, Value::Null, body).await
}

/// `call`, with a query (`ctx.query`).
#[allow(clippy::too_many_arguments)]
async fn call_asking(db: Arc<dyn Storage>, root: &Path, project: &str, plugin: &str, file: &str, method: &str, query: Value, body: Value) -> Option<Value> {
    let source = source(root, plugin, file).await?;
    let outcome = Box::pin(crate::functions::invoke(
        db,
        source,
        crate::functions::Invocation {
            params: None,
            path: None,
            ip: None,
            app_root: Some(root.to_path_buf()),
            http: None,
            headers: None,
            name: format!("{plugin}/{file}"),
            method: method.into(),
            query,
            body,
            auth: crate::auth::Auth::superuser(),
            project: project.to_string(),
            mail: None,
        },
    ))
    .await;
    match outcome {
        Ok(o) if o.status < 400 => Some(o.body),
        Ok(o) => {
            tracing::warn!(plugin, file, status = o.status, body = %o.body, "a plugin's answer was refused");
            None
        }
        Err(e) => {
            tracing::warn!(plugin, file, error = %e, "a plugin could not be asked");
            None
        }
    }
}

/// Run a plugin's file as the system, its answer or what it said was wrong: for a caller that says why it failed.
pub async fn answer(db: Arc<dyn Storage>, root: &Path, project: &str, plugin: &str, file: &str, method: &str, body: Value) -> crate::error::Result<Value> {
    use crate::error::Error;
    let source = source(root, plugin, file).await.ok_or_else(|| Error::NotFound(format!("plugins/{plugin}/{file}")))?;
    let o = Box::pin(crate::functions::invoke(
        db,
        source,
        crate::functions::Invocation {
            params: None,
            path: None,
            ip: None,
            app_root: Some(root.to_path_buf()),
            http: None,
            headers: None,
            name: format!("{plugin}/{file}"),
            method: method.into(),
            query: Value::Null,
            body,
            auth: crate::auth::Auth::superuser(),
            project: project.to_string(),
            mail: None,
        },
    ))
    .await?;
    if o.status < 400 {
        return Ok(o.body);
    }
    let said = o.body["message"].as_str().or(o.body["error"].as_str()).or(o.body.as_str()).map(str::to_string).unwrap_or_else(|| o.body.to_string());
    Err(match o.status {
        400 => Error::BadRequest(said),
        404 => Error::NotFound(said),
        409 => Error::Conflict(said),
        429 | 503 => Error::Busy(said),
        _ => Error::Other(anyhow::anyhow!(said)),
    })
}

/// The plugins' hooks on a write to `collection`: each plugin's `hooks/_all` then `hooks/<collection>`, in their order.
pub async fn hooks(root: &Path, collection: &str) -> Vec<String> {
    let Some(_) = crate::hooks::bundle_path(collection) else { return Vec::new() };
    let mut out = Vec::new();
    for plugin in installed(root) {
        for file in ["hooks/_all".to_string(), format!("hooks/{collection}")] {
            if let Some(s) = source(root, &plugin, &file).await {
                out.push(s);
            }
        }
    }
    out
}

/// The plugin keeping a live room: the one with `rooms/<prefix>.ts` for the topic's `<prefix>:`.
pub fn room_of(root: &Path, topic: &str) -> Option<String> {
    let (prefix, rest) = topic.split_once(':')?;
    let fine = !prefix.is_empty() && !rest.is_empty() && prefix.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if !fine {
        return None;
    }
    installed(root)
        .into_iter()
        .find(|p| ["ts", "js"].iter().any(|ext| crate::vfs::is_file(&root.join(format!("plugins/{p}/rooms/{prefix}.{ext}")))))
}

/// Whether the caller may be in a plugin's live room: its `rooms/<prefix>.ts` asked `JOIN { topic }` as them, an
/// answer under 400 letting them in. None when no plugin keeps the room.
pub async fn may_join(ctx: &Ctx, topic: &str) -> Option<crate::error::Result<()>> {
    let root = root_of(ctx)?;
    let plugin = room_of(&root, topic)?;
    let prefix = topic.split_once(':')?.0;
    Some(ask_as(ctx, &root, &plugin, &format!("rooms/{prefix}"), "JOIN", json!({ "topic": topic })).await?.map(|_| ()))
}

/// Who is in a plugin's room (`rooms/<prefix>.ts` asked `MEMBERS { topic }` as the caller): what end-to-end keys
/// are sealed to. None when no plugin keeps the room; a refusal when the caller is not in it.
pub async fn members(ctx: &Ctx, topic: &str) -> Option<crate::error::Result<Vec<String>>> {
    let root = root_of(ctx)?;
    let plugin = room_of(&root, topic)?;
    let prefix = topic.split_once(':')?.0;
    let answer = ask_as(ctx, &root, &plugin, &format!("rooms/{prefix}"), "MEMBERS", json!({ "topic": topic })).await?;
    Some(answer.map(|v| v.as_array().into_iter().flatten().filter_map(|m| m.as_str().map(str::to_string)).collect()))
}

/// Run a plugin's file as the caller: its answer, an answer of 400 or more refused (as a 403); none without the file.
async fn ask_as(ctx: &Ctx, root: &Path, plugin: &str, file: &str, method: &str, body: Value) -> Option<crate::error::Result<Value>> {
    let source = source(root, plugin, file).await?;
    let outcome = Box::pin(crate::functions::invoke(
        ctx.db.clone(),
        source,
        crate::functions::Invocation {
            params: None,
            path: None,
            ip: None,
            app_root: Some(root.to_path_buf()),
            http: Some(ctx.clone()),
            headers: None,
            name: format!("{plugin}/{file}"),
            method: method.into(),
            query: Value::Null,
            body,
            auth: ctx.auth.clone(),
            project: ctx.project.clone(),
            mail: None,
        },
    ))
    .await;
    Some(match outcome {
        Ok(o) if o.status < 400 => Ok(o.body),
        Ok(o) => Err(crate::error::Error::Forbidden(o.body["message"].as_str().or(o.body.as_str()).unwrap_or("not allowed").to_string())),
        Err(e) => Err(e),
    })
}

/// One plugin calling another (`ctx.plugins.call(plugin, name, body)`): the other's `calls/<name>.ts`, run as the
/// caller under that plugin's own name (its settings, its collections), told who asked in `ctx.query.from` (the
/// calling plugin, or "" for the app's own code). Its answer, or what it said was wrong with its status.
pub async fn call_plugin(ctx: &Ctx, from: &str, plugin: &str, name: &str, body: Value) -> crate::error::Result<Value> {
    use crate::error::Error;
    let plain = |s: &str| !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'));
    if !plain(plugin) || !plain(name) {
        return Err(Error::bad(format!("{plugin}/{name} is not a plugin's call")));
    }
    let root = root_of(ctx).ok_or_else(|| Error::NotFound(format!("{plugin} is not installed")))?;
    if !installed(&root).iter().any(|p| p == plugin) {
        return Err(Error::NotFound(format!("{plugin} is not installed (sluurp plugin add {plugin})")));
    }
    let file = format!("calls/{name}");
    let source = source(&root, plugin, &file).await.ok_or_else(|| Error::NotFound(format!("{plugin} has no call {name}")))?;
    let o = Box::pin(crate::functions::invoke(
        ctx.db.clone(),
        source,
        crate::functions::Invocation {
            params: None,
            path: None,
            ip: None,
            app_root: Some(root.clone()),
            http: Some(ctx.clone()),
            headers: None,
            name: format!("{plugin}/{file}"),
            method: "POST".into(),
            query: json!({ "from": from }),
            body,
            auth: ctx.auth.clone(),
            project: ctx.project.clone(),
            mail: None,
        },
    ))
    .await?;
    if o.status < 400 {
        return Ok(o.body);
    }
    let said = o.body["message"].as_str().or(o.body["error"].as_str()).or(o.body.as_str()).map(str::to_string).unwrap_or_else(|| o.body.to_string());
    Err(match o.status {
        400 => Error::BadRequest(said),
        401 => Error::Unauthorized(said),
        403 => Error::Forbidden(said),
        404 => Error::NotFound(said),
        409 => Error::Conflict(said),
        429 | 503 => Error::Busy(said),
        _ => Error::Other(anyhow::anyhow!(said)),
    })
}

/// Each installed plugin's answer from `file`, run as the caller: a refusal stops the asking.
pub async fn each_as(ctx: &Ctx, file: &str, method: &str, body: Value) -> crate::error::Result<Vec<(String, Value)>> {
    let Some(root) = root_of(ctx) else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for plugin in installed(&root) {
        if let Some(answer) = ask_as(ctx, &root, &plugin, file, method, body.clone()).await {
            out.push((plugin, answer?));
        }
    }
    Ok(out)
}

/// The folder of the app a request is for, when it is served from one.
fn root_of(ctx: &Ctx) -> Option<PathBuf> {
    ctx.public_dir.clone()
}

/// Each installed plugin's answer from `file`, in their order: the non-null ones.
pub async fn each(ctx: &Ctx, file: &str, method: &str, body: Value) -> Vec<(String, Value)> {
    let Some(root) = root_of(ctx) else { return Vec::new() };
    let mut out = Vec::new();
    for plugin in installed(&root) {
        if let Some(v) = call(ctx.db.clone(), &root, &ctx.project, &plugin, file, method, body.clone()).await
            && !v.is_null()
        {
            out.push((plugin, v));
        }
    }
    out
}

/// What a page at `path` says in its head, from the first plugin that has something: its title and its tags.
pub async fn head(ctx: &Ctx, origin: &str, path: &str) -> Option<(Option<String>, String)> {
    let (_, v) = each(ctx, "site/head", "GET", json!({ "origin": origin, "path": path })).await.into_iter().next()?;
    let tags = v["tags"].as_str()?.to_string();
    Some((v["title"].as_str().map(str::to_string), tags))
}

/// A page's HTML with what its head says put in: the tags before `</head>`, and the title, when there is one.
pub fn with_head(html: String, title: Option<String>, tags: &str) -> String {
    let esc = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let mut html = html;
    if let Some(t) = title
        && let (Some(a), Some(b)) = (html.find("<title>"), html.find("</title>"))
        && a < b
    {
        html = format!("{}<title>{}{}", &html[..a], esc(&t), &html[b..]);
    }
    match html.find("</head>") {
        Some(at) => format!("{}{tags}{}", &html[..at], &html[at..]),
        None => html,
    }
}

/// The plugins' entries for `/sitemap.xml`.
pub async fn sitemap(ctx: &Ctx, origin: &str) -> String {
    each(ctx, "site/sitemap", "GET", json!({ "origin": origin })).await.into_iter().filter_map(|(_, v)| v.as_str().map(str::to_string)).collect()
}

/// `<dir>feed.xml`, from the first plugin that has a feed there.
pub async fn feed(ctx: &Ctx, origin: &str, dir: &str) -> Option<String> {
    each(ctx, "site/feed", "GET", json!({ "origin": origin, "dir": dir })).await.into_iter().find_map(|(_, v)| v.as_str().map(str::to_string))
}

/// The tools the app's plugins give an agent (`mcp.ts`), each marked with its plugin.
pub async fn mcp_tools(db: Arc<dyn Storage>, root: &Path, project: &str) -> Vec<Value> {
    let mut out = Vec::new();
    for plugin in installed(root) {
        if let Some(Value::Array(tools)) = call(db.clone(), root, project, &plugin, "mcp", "LIST", Value::Null).await {
            out.extend(tools);
        }
    }
    out
}

/// An agent's call of a plugin's tool: its answer (`{ text, undo? }`), from the plugin whose tool it is.
pub async fn mcp_call(db: Arc<dyn Storage>, root: &Path, project: &str, name: &str, args: &Value) -> Option<Value> {
    for plugin in installed(root) {
        if let Some(v) = call(db.clone(), root, project, &plugin, "mcp", "CALL", json!({ "name": name, "args": args })).await
            && !v.is_null()
        {
            return Some(v);
        }
    }
    None
}

/// The sections of an import or migration each installed plugin takes: the one named for it, and those its
/// `plugin.json` claims (`"takes": ["feeds", "posts"]`), as `(section, plugin)`.
pub fn sections(root: &Path) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for plugin in installed(root) {
        out.push((plugin.clone(), plugin.clone()));
        let manifest = manifest(root, &plugin);
        for key in manifest["takes"].as_array().into_iter().flatten().filter_map(Value::as_str) {
            out.push((key.to_string(), plugin.clone()));
        }
    }
    out
}

/// A migration's section named for a plugin (`{ "content": { … } }`), given to its `migrate.ts`; false when the
/// app has no such plugin, or it has no `migrate.ts`.
pub async fn migrate(db: Arc<dyn Storage>, root: &Path, plugin: &str, section: Value) -> crate::error::Result<bool> {
    migrate_section(db, root, plugin, plugin, section).await
}

/// A section an import or a migration carries (`feeds`), given to the plugin that takes it: its `migrate.ts` is
/// told which (`ctx.query.section`).
pub async fn migrate_section(db: Arc<dyn Storage>, root: &Path, plugin: &str, key: &str, section: Value) -> crate::error::Result<bool> {
    if !installed(root).iter().any(|p| p == plugin) || source(root, plugin, "migrate").await.is_none() {
        return Ok(false);
    }
    match call_asking(db, root, crate::projects::DEFAULT_PROJECT, plugin, "migrate", "MIGRATE", json!({ "section": key }), section).await {
        Some(_) => Ok(true),
        None => Err(crate::error::Error::bad(format!("the {plugin} plugin refused its part of the migration (see the log)"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_match_by_segment() {
        assert!(matches("**", ""));
        assert!(matches("**", "invoices/1/cancel"));
        assert!(matches("shared/*", "shared/abc"));
        assert!(!matches("shared/*", "shared/abc/cover"));
        assert!(matches("collections/*/records/*/draft", "collections/posts/records/x1/draft"));
        assert!(!matches("content", "contents"));
        assert!(matches("content/**", "content/posts/hello"));
    }

    #[test]
    fn the_longest_base_wins() {
        let root = std::env::temp_dir().join(format!("routes-{}", std::process::id()));
        for (name, routes) in [("wide", r#"[{"base": "/api", "paths": ["**"]}]"#), ("narrow", r#"[{"base": "/api/billing", "maxBody": 5}]"#)] {
            std::fs::create_dir_all(root.join("plugins").join(name)).unwrap();
            std::fs::write(root.join("plugins").join(name).join("plugin.json"), format!(r#"{{"routes": {routes}}}"#)).unwrap();
        }
        assert_eq!(route(&root, "/api/billing/invoices"), Some(("narrow".into(), "api".into(), "invoices".into(), 5 * 1024 * 1024)));
        assert_eq!(route(&root, "/api/other").map(|r| r.0), Some("wide".into()));
        let _ = std::fs::remove_dir_all(&root);
    }
}
