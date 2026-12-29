//! Translations: a table in the database, kept in step with `i18n.json`.
//!
//! An app's strings start life in `i18n.json` — `{"key": {"en": "…"}}` — which
//! its pages import and its server code imports the same way. That file is
//! where a developer adds a key. It is not where a translator should work: a
//! translator needs to see the string in the page it belongs to, change it
//! without a deploy, and work beside other translators without either of
//! them overwriting the other.
//!
//! So the strings also live in `_translations`, an ordinary collection, and
//! the two are kept in step:
//!
//! * **Served merged.** A request for `/i18n.json` gets the file with the
//!   published rows laid over it, and so does server code importing it. Every
//!   existing `import table from "./i18n.json"` sees translations made in the
//!   database, without changing a line.
//! * **Synced both ways.** While a directory is being served, a change on
//!   either side reaches the other: edit the file and the table follows, apply
//!   a session and the file is rewritten, keys in their order. Each entry is
//!   compared with what the two last agreed on, so a change is told apart from
//!   a stale copy; when both sides changed one entry, the database wins, since
//!   that is a translator's deliberate work, and the server says so.
//!   A published bundle cannot be written to, so there the table is the
//!   source, and `GET /api/i18n/export` hands it back as a file.
//!
//! # Sessions
//!
//! Translators never write to what users see. They open a session, and every
//! change they make is a draft inside it: `_translations` rows carrying the
//! session's id. Within the session the page shows the drafts over the
//! published text — live, as they are typed, to everyone in the session — and
//! outside it nothing has changed. Applying the session publishes all of its
//! drafts in one transaction; discarding it throws them away. Either is final.
//!
//! Who may: anyone with the `translator` role, and superusers. Published rows
//! are readable by everyone, since they are what the page shows; drafts only
//! by translators.
//!
//! # One table per app
//!
//! A project can serve several frontends — the one at `/` and any mounted at
//! `/<name>/` — and each has its own `i18n.json`. Their rows share the
//! project's `_translations`, a mounted app's keys stored as `<name>::key`,
//! so `title` in `/reports/` and `title` at `/` are two entries. Everything
//! here takes the app from the request (`X-Sluurp-App`, or `?app=`) and
//! reads and writes only its rows, the prefix never seen outside.
//!
//! The dashboard is translated the same way, as the app `_admin`: its rows
//! are in the server's own `_system` project, apart from every project, and
//! its file is the dashboard's `i18n.json`.
//!
//! # A session's link
//!
//! A translator can hand a session to anybody with its link, which is the
//! session's id and a signature: `?translation=<id>.<signature>` on the app.
//! Whoever opens it sees the session's drafts over the live app, can switch
//! on translate mode and edit what the page says, and sees who else is doing
//! the same — without an account. What the link cannot do is apply or
//! discard: publishing stays with translators. The signature is made with a
//! secret kept in the project's settings, so a link cannot be made from an
//! id, and it stops working when the session is closed.

use crate::api::Ctx;
use crate::error::{Error, Result};
use crate::realtime::Action;
use crate::storage::{Storage, TranslationRow};
use axum::Json;
use axum::extract::{Path, Query};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;

/// The collection holding every entry, published and drafted.
pub const TRANSLATIONS: &str = "_translations";
/// The collection holding translation sessions.
pub const SESSIONS: &str = "_translation_sessions";
/// The role that may open sessions, draft in them, and apply or discard them.
pub const TRANSLATOR: &str = "translator";
/// The file, at the root of the app.
pub const FILE: &str = "i18n.json";
/// Where the last agreed state of file and table is kept, in `_settings`.
const BASE_SETTING: &str = "i18n.base";

type Entries = BTreeMap<(String, String), String>;

// ------------------------------------------------------------ merging

/// The table as served: the file, the published rows over it, and a
/// session's drafts over those.
pub fn merged(file: Option<&str>, rows: &[TranslationRow], session: Option<&str>) -> Value {
    let mut table: Map<String, Value> = file
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    let mut locales: Vec<String> = table
        .get("locales")
        .and_then(|l| l.as_array())
        .map(|l| {
            l.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    let published = rows.iter().filter(|r| r.session.is_empty());
    let drafts = rows
        .iter()
        .filter(|r| session.is_some_and(|s| !s.is_empty() && r.session == s));
    for row in published.chain(drafts) {
        if !locales.contains(&row.locale) {
            locales.push(row.locale.clone());
        }
        let entry = table
            .entry(row.key.clone())
            .or_insert_with(|| Value::Object(Map::new()));
        if let Some(entry) = entry.as_object_mut() {
            if row.text.is_empty() && !row.session.is_empty() {
                entry.remove(&row.locale);
            } else {
                entry.insert(row.locale.clone(), Value::String(row.text.clone()));
            }
        }
    }
    table.insert(
        "locales".into(),
        Value::Array(locales.into_iter().map(Value::String).collect()),
    );
    Value::Object(table)
}

/// `{key: {locale: text}}` as flat entries, `locales` aside.
fn entries_of(table: &Value) -> Entries {
    let mut out = Entries::new();
    if let Some(map) = table.as_object() {
        for (key, entry) in map {
            if key == "locales" {
                continue;
            }
            if let Some(entry) = entry.as_object() {
                for (locale, text) in entry {
                    if let Some(text) = text.as_str() {
                        out.insert((key.clone(), locale.clone()), text.to_string());
                    }
                }
            }
        }
    }
    out
}

/// The app a request is about, as its rows are stored: `""` for the app at
/// `/` (and for the dashboard, whose rows are a project of their own), the
/// mount's name for one mounted at `/<name>/`.
pub fn scope_of(ctx: &Ctx) -> String {
    match ctx.mount.as_deref() {
        None | Some(ADMIN) => String::new(),
        Some(name) => name.to_string(),
    }
}

/// The dashboard, as an app to translate.
pub const ADMIN: &str = "_admin";

/// The dashboard's own table, compiled in.
const ADMIN_TABLE: &str = include_str!("../admin/i18n.json");

/// The directory whose `i18n.json` a request's app is kept in step with:
/// the served app's, or — in a debug build run from its own tree — the
/// dashboard's `admin/`.
pub fn dir_of(ctx: &Ctx) -> Option<std::path::PathBuf> {
    if ctx.mount.as_deref() == Some(ADMIN) {
        let admin = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("admin");
        return (cfg!(debug_assertions) && admin.join(FILE).is_file()).then_some(admin);
    }
    ctx.public_dir.clone()
}

/// A key as stored for an app.
pub fn stored_key(scope: &str, key: &str) -> String {
    if scope.is_empty() {
        key.to_string()
    } else {
        format!("{scope}::{key}")
    }
}

/// An app's rows, its prefix taken off: the root app's are the keys with no
/// prefix at all.
pub fn rows_of(rows: Vec<TranslationRow>, scope: &str) -> Vec<TranslationRow> {
    rows.into_iter()
        .filter_map(|mut r| {
            if scope.is_empty() {
                (!r.key.contains("::")).then_some(r)
            } else {
                let key = r.key.strip_prefix(&format!("{scope}::"))?.to_string();
                r.key = key;
                Some(r)
            }
        })
        .collect()
}

/// The app's file and its rows, as served.
pub async fn served(
    db: &dyn Storage,
    scope: &str,
    file: Option<&str>,
    session: Option<&str>,
) -> Result<Value> {
    let rows = rows_of(db.translation_rows(session).await?, scope);
    Ok(merged(file, &rows, session))
}

// ------------------------------------------------------------ the file

/// Rewrite `i18n.json` with `table`, keeping the file's own order and the
/// formatting of every entry that did not change. New keys go at the end.
fn render_file(
    original: &str,
    table: &Value,
    changed: &std::collections::BTreeSet<String>,
) -> Result<String> {
    struct Ordered(Vec<(String, Box<serde_json::value::RawValue>)>);
    impl<'de> Deserialize<'de> for Ordered {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
            struct V;
            impl<'de> serde::de::Visitor<'de> for V {
                type Value = Ordered;
                fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                    f.write_str("an object")
                }
                fn visit_map<M: serde::de::MapAccess<'de>>(
                    self,
                    mut m: M,
                ) -> std::result::Result<Ordered, M::Error> {
                    let mut out = Vec::new();
                    while let Some(e) = m.next_entry()? {
                        out.push(e);
                    }
                    Ok(Ordered(out))
                }
            }
            d.deserialize_map(V)
        }
    }
    let Ordered(original) =
        serde_json::from_str(original).map_err(|e| Error::bad(format!("{FILE}: {e}")))?;
    let map = table.as_object().cloned().unwrap_or_default();
    let locales: Vec<String> = map
        .get("locales")
        .and_then(|l| l.as_array())
        .map(|l| {
            l.iter()
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();

    // An entry written the way the file writes them: one locale a line, in
    // the order `locales` gives, anything else after.
    let render = |value: &Value| -> String {
        let Some(entry) = value.as_object() else {
            return serde_json::to_string_pretty(value)
                .unwrap_or_default()
                .replace('\n', "\n  ");
        };
        let mut names: Vec<&String> = locales.iter().filter(|l| entry.contains_key(*l)).collect();
        names.extend(entry.keys().filter(|k| !locales.contains(k)));
        if names.is_empty() {
            return "{}".into();
        }
        let lines: Vec<String> = names
            .iter()
            .map(|l| format!("    {}: {}", json!(l), json!(entry[*l])))
            .collect();
        format!("{{\n{}\n  }}", lines.join(",\n"))
    };

    let mut out: Vec<String> = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for (key, raw) in &original {
        seen.insert(key.clone());
        let Some(value) = map.get(key) else {
            continue;
        };
        let text = if changed.contains(key) || key == "locales" && changed.contains("locales") {
            render(value)
        } else {
            raw.get().to_string()
        };
        out.push(format!("  {}: {text}", json!(key)));
    }
    for (key, value) in &map {
        if !seen.contains(key) {
            out.push(format!("  {}: {}", json!(key), render(value)));
        }
    }
    Ok(format!("{{\n{}\n}}\n", out.join(",\n")))
}

/// What a sync did.
#[derive(Debug, Default)]
pub struct Synced {
    /// Entries the file brought to the table.
    pub into_table: Vec<(String, Action)>,
    /// Keys the table brought to the file.
    pub into_file: usize,
    /// Entries both sides had changed; the table's version was kept.
    pub conflicts: Vec<String>,
}

/// Bring the app's `i18n.json` and the published table into step.
///
/// Each entry is compared three ways — the file, the table, and what the two
/// last agreed on — so that a change on one side is carried to the other and
/// an unchanged side never overwrites a changed one.
pub async fn sync(
    dir: &std::path::Path,
    db: &dyn Storage,
    scope: &str,
    by: &str,
) -> Result<Synced> {
    let path = dir.join(FILE);
    let Ok(text) = std::fs::read_to_string(&path) else {
        // No file, nothing to keep in step with. A table with rows still
        // serves them; the file is the developer's to create.
        return Ok(Synced::default());
    };
    let file_table: Value =
        serde_json::from_str(&text).map_err(|e| Error::bad(format!("{FILE}: {e}")))?;
    let file = entries_of(&file_table);
    let rows = rows_of(db.translation_rows(None).await?, scope);
    let base_setting = if scope.is_empty() {
        BASE_SETTING.to_string()
    } else {
        format!("{BASE_SETTING}.{scope}")
    };
    let table: Entries = rows
        .iter()
        .filter(|r| r.session.is_empty())
        .map(|r| ((r.key.clone(), r.locale.clone()), r.text.clone()))
        .collect();
    let base: Entries = db
        .setting(&base_setting)
        .await?
        .and_then(|s| serde_json::from_str::<Vec<(String, String, String)>>(&s).ok())
        .map(|v| v.into_iter().map(|(k, l, t)| ((k, l), t)).collect())
        .unwrap_or_default();

    let mut out = Synced::default();
    let mut agreed = Entries::new();
    let mut to_table: Vec<(String, String, Option<String>)> = Vec::new();
    let mut file_changes: BTreeMap<(String, String), Option<String>> = BTreeMap::new();
    let everything: std::collections::BTreeSet<&(String, String)> =
        file.keys().chain(table.keys()).chain(base.keys()).collect();
    for entry in everything {
        let (f, t, b) = (file.get(entry), table.get(entry), base.get(entry));
        let result = if f == t {
            f.cloned()
        } else if t == b {
            // Only the file moved.
            let (key, locale) = entry;
            to_table.push((stored_key(scope, key), locale.clone(), f.cloned()));
            f.cloned()
        } else {
            if f != b {
                out.conflicts.push(format!("{}.{}", entry.0, entry.1));
            }
            file_changes.insert(entry.clone(), t.cloned());
            t.cloned()
        };
        if let Some(text) = result {
            agreed.insert(entry.clone(), text);
        }
    }

    // All in one transaction: a fresh server's whole file is thousands of rows.
    if !to_table.is_empty() {
        out.into_table = db.translation_put("", to_table, by).await?;
    }

    if !file_changes.is_empty() {
        let mut new_table = file_table.clone();
        let mut changed = std::collections::BTreeSet::new();
        let map = new_table.as_object_mut().expect("the file is an object");
        for ((key, locale), text) in &file_changes {
            changed.insert(key.clone());
            let entry = map
                .entry(key.clone())
                .or_insert_with(|| Value::Object(Map::new()));
            if let Some(entry) = entry.as_object_mut() {
                match text {
                    Some(text) => {
                        entry.insert(locale.clone(), Value::String(text.clone()));
                    }
                    None => {
                        entry.remove(locale);
                    }
                }
            }
            let locales = map
                .entry("locales")
                .or_insert_with(|| Value::Array(Vec::new()));
            if let Some(list) = locales.as_array_mut()
                && !list.iter().any(|l| l == locale.as_str())
            {
                list.push(Value::String(locale.clone()));
                changed.insert("locales".into());
            }
        }
        // A key left with no text in any language goes altogether.
        map.retain(|k, v| k == "locales" || v.as_object().is_none_or(|o| !o.is_empty()));
        std::fs::write(&path, render_file(&text, &new_table, &changed)?)
            .map_err(|e| Error::Other(e.into()))?;
        out.into_file = changed.len();
    }

    let base: Vec<(String, String, String)> =
        agreed.into_iter().map(|((k, l), t)| (k, l, t)).collect();
    db.put_setting(
        &base_setting,
        &serde_json::to_string(&base).unwrap_or_default(),
    )
    .await?;
    Ok(out)
}

/// How many rows a sync announces one at a time before it announces them
/// all at once instead.
const ANNOUNCED_ONE_BY_ONE: usize = 20;

/// Keep a served directory's `i18n.json` and its project's table in step,
/// for as long as the server runs.
///
/// Polled rather than watched: once a second it compares the file's
/// modification time and the table's latest write with what it last saw,
/// and syncs only when one moved. Cheap, and the same on every platform.
pub async fn keep_in_step(
    dir: std::path::PathBuf,
    projects: std::sync::Arc<crate::projects::Projects>,
    hub: std::sync::Arc<crate::realtime::Hub>,
    scope: String,
) {
    // The dashboard's rows are the server's own; an app's, its project's.
    let project = if scope == ADMIN {
        crate::bundles::CONTROL_PROJECT
    } else {
        crate::projects::DEFAULT_PROJECT
    };
    let scope = if scope == ADMIN { String::new() } else { scope };
    let mut last: Option<(Option<std::time::SystemTime>, String)> = None;
    loop {
        tokio::time::sleep(std::time::Duration::from_secs(1)).await;
        let db = if project == crate::bundles::CONTROL_PROJECT {
            projects.control().await
        } else {
            projects.get(project).await
        };
        let Ok(db) = db else {
            continue;
        };
        let modified = std::fs::metadata(dir.join(FILE))
            .and_then(|m| m.modified())
            .ok();
        if modified.is_none() {
            continue;
        }
        let latest = match db.translation_rows(None).await {
            Ok(rows) => {
                let rows = rows_of(rows, &scope);
                let published: Vec<_> = rows.iter().filter(|r| r.session.is_empty()).collect();
                format!(
                    "{}:{}",
                    published.len(),
                    published
                        .iter()
                        .map(|r| r.updated_at.as_str())
                        .max()
                        .unwrap_or("")
                )
            }
            Err(_) => continue,
        };
        let now = (modified, latest);
        if last.as_ref() == Some(&now) {
            continue;
        }
        match sync(&dir, db.as_ref(), &scope, "i18n.json").await {
            Ok(done) => {
                // A few rows are announced one by one, as any write is. A
                // file read in whole — a fresh server, or a new release with
                // new strings, thousands of rows — is announced once, as a
                // nudge without a key, which every listener takes as "read
                // the table again". One event per row made every open page
                // re-render itself thousands of times over, and froze it.
                if done.into_table.len() > ANNOUNCED_ONE_BY_ONE {
                    hub.ping(project, TRANSLATIONS, crate::storage::Record::new(), |_| {
                        true
                    });
                } else {
                    for (id, action) in &done.into_table {
                        if !id.is_empty() {
                            hub.publish(db.as_ref(), project, TRANSLATIONS, *action, id)
                                .await;
                        }
                    }
                }
                if !done.conflicts.is_empty() {
                    tracing::warn!(
                        entries = %done.conflicts.join(", "),
                        "i18n.json and the translations table both changed these; kept the table's"
                    );
                }
                if !done.into_table.is_empty() || done.into_file > 0 {
                    tracing::info!(
                        into_table = done.into_table.len(),
                        into_file = done.into_file,
                        "synced i18n.json"
                    );
                }
            }
            Err(e) => tracing::warn!("i18n.json: {e}"),
        }
        // Read again after a sync that wrote the file, so its own write is
        // not taken for somebody else's next time round.
        let modified = std::fs::metadata(dir.join(FILE))
            .and_then(|m| m.modified())
            .ok();
        let latest = match db.translation_rows(None).await {
            Ok(rows) => {
                let rows = rows_of(rows, &scope);
                let published: Vec<_> = rows.iter().filter(|r| r.session.is_empty()).collect();
                format!(
                    "{}:{}",
                    published.len(),
                    published
                        .iter()
                        .map(|r| r.updated_at.as_str())
                        .max()
                        .unwrap_or("")
                )
            }
            Err(_) => continue,
        };
        last = Some((modified, latest));
    }
}

/// `/i18n.json` from a served directory: the file with the published table
/// over it. Everything else passes through.
pub async fn serve_file(
    axum::extract::State(state): axum::extract::State<crate::api::AppState>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    if request.method() != axum::http::Method::GET {
        return next.run(request).await;
    }
    // `/i18n.json` is the app at `/`; `/<mount>/i18n.json` a mounted one's;
    // `/_/i18n.json` the dashboard's.
    let path = request.uri().path().to_string();
    let Some(prefix) = path.strip_suffix(&format!("/{FILE}")) else {
        return next.run(request).await;
    };
    let (scope, text, control) = if prefix.is_empty() {
        match state
            .public_dir
            .as_ref()
            .and_then(|dir| std::fs::read_to_string(dir.join(FILE)).ok())
        {
            Some(text) => (String::new(), text, false),
            None => return next.run(request).await,
        }
    } else if prefix == "/_" {
        (String::new(), ADMIN_TABLE.to_string(), true)
    } else {
        let name = prefix.trim_start_matches('/');
        match state
            .mounts
            .iter()
            .find(|m| m.name == name)
            .and_then(|m| std::fs::read_to_string(m.dir.join(FILE)).ok())
        {
            Some(text) => (name.to_string(), text, false),
            None => return next.run(request).await,
        }
    };
    let db = if control {
        state.projects.control().await
    } else {
        state.projects.get(crate::projects::DEFAULT_PROJECT).await
    };
    let Ok(db) = db else {
        return next.run(request).await;
    };
    match served(db.as_ref(), &scope, Some(&text), None).await {
        Ok(table) => (
            [
                (header::CONTENT_TYPE, "application/json; charset=utf-8"),
                (header::CACHE_CONTROL, "no-cache"),
            ],
            table.to_string(),
        )
            .into_response(),
        Err(_) => next.run(request).await,
    }
}

// ------------------------------------------------------------ links

/// The `_settings` key of the secret links are signed with, made when the
/// project opens.
pub const LINK_SECRET: &str = "i18n.link_secret";

/// The project's secret for signing session links.
async fn link_secret(db: &dyn Storage) -> Result<String> {
    db.setting(LINK_SECRET)
        .await?
        .ok_or_else(|| Error::Other(anyhow::anyhow!("this project has no link secret")))
}

fn signature(secret: &str, session: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(format!("{secret}:{session}").as_bytes());
    digest.iter().take(12).map(|b| format!("{b:02x}")).collect()
}

/// The link token for a session: `<id>.<signature>`.
pub async fn link_for(db: &dyn Storage, session: &str) -> Result<String> {
    Ok(format!(
        "{session}.{}",
        signature(&link_secret(db).await?, session)
    ))
}

/// The session a link token names, if the signature is good and the
/// session is still open.
pub async fn session_of_link(db: &dyn Storage, token: &str) -> Option<String> {
    let (session, given) = token.split_once('.')?;
    let secret = db.setting(LINK_SECRET).await.ok()??;
    let expected = signature(&secret, session);
    // Compared whole, in constant time: a signature is a secret.
    let same = expected.len() == given.len()
        && expected
            .bytes()
            .zip(given.bytes())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b))
            == 0;
    if !same {
        return None;
    }
    let record = db
        .get_record(SESSIONS, session, &crate::auth::Auth::superuser())
        .await
        .ok()?;
    (record.get("status").and_then(|s| s.as_str()) == Some("open")).then(|| session.to_string())
}

/// The room a socket topic names. A link's topic, `i18n:<id>.<signature>`,
/// is the session's room `i18n:<id>`: a guest joins with the link and is
/// then in the same room as the translators.
pub fn room_of(topic: &str) -> String {
    match topic
        .strip_prefix("i18n:")
        .and_then(|rest| rest.split_once('.'))
    {
        Some((session, _)) => format!("i18n:{session}"),
        None => topic.to_string(),
    }
}

/// May this socket join this `i18n:` topic: a translator for any session,
/// anybody for the session their link names.
pub async fn may_join(ctx: &Ctx, topic: &str) -> Result<()> {
    let rest = topic.strip_prefix("i18n:").unwrap_or_default();
    if rest.contains('.') {
        return match session_of_link(ctx.db.as_ref(), rest).await {
            Some(_) => Ok(()),
            None => Err(Error::Forbidden(
                "this translation link is not valid".into(),
            )),
        };
    }
    require_translator(ctx).await
}

/// Who is writing: a translator by their account, a guest by the name
/// they gave, marked as a guest.
fn author(ctx: &Ctx, guest: bool, name: Option<&str>) -> String {
    if !guest {
        return who(ctx);
    }
    let name: String = name
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .take(60)
        .collect();
    let name = name.trim();
    format!("{} (guest)", if name.is_empty() { "someone" } else { name })
}

/// Settle who may write to `session`: a translator, or the holder of that
/// session's link. Answers whether it is a guest.
async fn may_write(ctx: &Ctx, session: &str, link: Option<&str>) -> Result<bool> {
    if may_translate(ctx).await {
        return Ok(false);
    }
    match link {
        Some(link) if session_of_link(ctx.db.as_ref(), link).await.as_deref() == Some(session) => {
            Ok(true)
        }
        _ => Err(Error::Forbidden(
            "translating needs the translator role, or the session's link".into(),
        )),
    }
}

// ------------------------------------------------------------ endpoints

/// Whether the caller may translate: a superuser, or a person whose roles
/// include `translator`.
async fn may_translate(ctx: &Ctx) -> bool {
    if ctx.auth.superuser {
        return true;
    }
    let (Some(collection), Some(id)) = (ctx.auth.collection.as_deref(), ctx.auth.id.as_deref())
    else {
        return false;
    };
    let Ok(me) = ctx
        .db
        .get_record(collection, id, &crate::auth::Auth::superuser())
        .await
    else {
        return false;
    };
    let roles = me.get(crate::schema::ROLES).cloned().unwrap_or(Value::Null);
    let roles: Vec<String> = match roles {
        Value::Array(list) => list
            .into_iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect(),
        Value::String(text) => serde_json::from_str(&text).unwrap_or_default(),
        _ => Vec::new(),
    };
    roles.iter().any(|r| r == TRANSLATOR)
}

pub async fn require_translator(ctx: &Ctx) -> Result<()> {
    if may_translate(ctx).await {
        Ok(())
    } else {
        Err(Error::Forbidden(
            "translating needs the translator role".into(),
        ))
    }
}

fn who(ctx: &Ctx) -> String {
    ctx.auth
        .email
        .clone()
        .or_else(|| ctx.auth.id.clone())
        .unwrap_or_else(|| "superuser".into())
}

#[derive(Deserialize)]
pub struct SessionQuery {
    #[serde(default)]
    pub session: Option<String>,
    /// A session's link, for somebody without the translator role.
    #[serde(default)]
    pub link: Option<String>,
    /// The SHA-256 of the `i18n.json` the page was bundled with: when what is published is that file and nothing
    /// over it, the table is not sent again (`same`).
    #[serde(default)]
    pub have: Option<String>,
}

/// The app's own `i18n.json`, as written.
pub async fn file_of(ctx: &Ctx) -> Option<String> {
    if ctx.mount.as_deref() == Some(ADMIN) {
        return Some(ADMIN_TABLE.to_string());
    }
    crate::api::app_file(ctx, FILE).await
}

/// `GET /api/i18n`: the table as the page would get it, with a session's
/// drafts over it when one is named, and what the caller may do.
pub async fn get_table(ctx: Ctx, Query(q): Query<SessionQuery>) -> Result<Json<Value>> {
    let translator = may_translate(&ctx).await;
    let mut session = q.session.filter(|s| !s.is_empty());
    let mut guest = false;
    if let Some(link) = q.link.as_deref().filter(|l| !l.is_empty()) {
        // A link names its own session; one that does not check out, or
        // whose session is closed, shows nothing.
        match session_of_link(ctx.db.as_ref(), link).await {
            Some(id) => {
                session = Some(id);
                guest = !translator;
            }
            None => {
                return Err(Error::NotFound(
                    "this translation link is not valid any more".into(),
                ));
            }
        }
    } else if session.is_some() && !translator {
        return Err(Error::Forbidden(
            "a session's drafts are the translators'".into(),
        ));
    }
    let about = match &session {
        Some(id) => {
            let record = ctx
                .db
                .get_record(SESSIONS, id, &crate::auth::Auth::superuser())
                .await
                .map_err(|_| Error::NotFound("no such translation session".into()))?;
            let open = record.get("status").and_then(|s| s.as_str()) == Some("open");
            if !open && !translator {
                return Err(Error::NotFound("this translation session is closed".into()));
            }
            json!({
                "id": id,
                "name": record.get("name"),
                "status": record.get("status"),
                "link": link_for(ctx.db.as_ref(), id).await?,
            })
        }
        None => Value::Null,
    };
    let scope = scope_of(&ctx);
    let file = file_of(&ctx).await;
    // What the page already has: the file it was bundled with, and nothing published over it since.
    let same = session.is_none()
        && match (q.have.as_deref(), file.as_deref()) {
            (Some(have), Some(file)) => {
                let hash: String = <sha2::Sha256 as sha2::Digest>::digest(file.as_bytes()).iter().map(|b| format!("{b:02x}")).collect();
                hash == have && rows_of(ctx.db.translation_rows(None).await?, &scope).is_empty()
            }
            _ => false,
        };
    let table = if same { Value::Null } else { served(ctx.db.as_ref(), &scope, file.as_deref(), session.as_deref()).await? };
    // Which entries are drafts, so an editor can mark them.
    let drafts: Vec<Value> = match &session {
        Some(s) => rows_of(ctx.db.translation_rows(Some(s)).await?, &scope)
            .into_iter()
            .filter(|r| r.session == *s)
            .map(
                |r| json!({ "key": r.key, "locale": r.locale, "text": r.text, "by": r.updated_by }),
            )
            .collect(),
        None => Vec::new(),
    };
    Ok(Json(json!({
        "table": table,
        "same": same,
        "drafts": drafts,
        "translator": translator,
        "guest": guest,
        "session": about,
        "file": file.is_some(),
        "writable": dir_of(&ctx).is_some(),
        "app": ctx.mount.clone().unwrap_or_default(),
    })))
}

/// `GET /api/i18n/apps`: the apps there are to translate — the one at `/`,
/// each mounted at `/<name>/`, and the dashboard.
pub async fn apps(
    axum::extract::State(state): axum::extract::State<crate::api::AppState>,
    ctx: Ctx,
) -> Result<Json<Value>> {
    require_translator(&ctx).await?;
    let mut items = vec![json!({ "app": "" })];
    items.extend(state.mounts.iter().map(|m| json!({ "app": m.name })));
    if ctx.auth.superuser {
        items.push(json!({ "app": ADMIN }));
    }
    Ok(Json(json!({ "items": items })))
}

/// `GET /api/i18n/sessions`.
pub async fn list_sessions(ctx: Ctx) -> Result<Json<Value>> {
    require_translator(&ctx).await?;
    let page = ctx
        .db
        .list_records(
            SESSIONS,
            &crate::storage::ListQuery {
                sort: Some("-created_at".into()),
                per_page: 200,
                ..Default::default()
            },
            &crate::auth::Auth::superuser(),
        )
        .await?;
    let mut items = Vec::new();
    for mut item in page.items {
        if let Some(id) = item.get("id").and_then(|v| v.as_str()).map(str::to_string) {
            item.insert("link".into(), json!(link_for(ctx.db.as_ref(), &id).await?));
        }
        items.push(item);
    }
    Ok(Json(json!({ "items": items })))
}

#[derive(Deserialize)]
pub struct NewSession {
    pub name: String,
}

/// `POST /api/i18n/sessions`: open one.
pub async fn create_session(
    ctx: Ctx,
    Json(body): Json<NewSession>,
) -> Result<(StatusCode, Json<Value>)> {
    require_translator(&ctx).await?;
    let name = body.name.trim();
    if name.is_empty() || name.len() > 120 {
        return Err(Error::bad(
            "a session needs a name, of at most 120 characters",
        ));
    }
    let mut record = crate::storage::Record::new();
    record.insert("name".into(), json!(name));
    record.insert("status".into(), json!("open"));
    record.insert("created_by".into(), json!(who(&ctx)));
    let created = ctx
        .db
        .create_record(SESSIONS, record, &crate::auth::Auth::superuser())
        .await?;
    if let Some(id) = created.get("id").and_then(|v| v.as_str()) {
        ctx.hub
            .publish(ctx.db.as_ref(), &ctx.project, SESSIONS, Action::Create, id)
            .await;
    }
    let mut created = created;
    if let Some(id) = created
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::to_string)
    {
        created.insert("link".into(), json!(link_for(ctx.db.as_ref(), &id).await?));
    }
    Ok((StatusCode::CREATED, Json(Value::Object(created))))
}

#[derive(Deserialize)]
pub struct Entry {
    /// The session this draft belongs to. Required: nothing is written to
    /// the published table except by applying a session.
    #[serde(default)]
    pub session: String,
    pub key: String,
    pub locale: String,
    /// `null` takes the text out.
    pub text: Option<String>,
    /// The session's link, for somebody without the translator role.
    #[serde(default)]
    pub link: Option<String>,
    /// What a guest calls themselves, shown beside what they wrote.
    #[serde(default)]
    pub name: Option<String>,
}

fn valid_key(key: &str) -> bool {
    !key.is_empty() && key.len() <= 200 && key != "locales" && !key.chars().any(|c| c.is_control())
}

fn valid_locale(locale: &str) -> bool {
    !locale.is_empty()
        && locale.len() <= 16
        && locale
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
}

/// `PUT /api/i18n/entries`: write one entry into a session.
pub async fn put_entry(ctx: Ctx, Json(entry): Json<Entry>) -> Result<Json<Value>> {
    let guest = may_write(&ctx, &entry.session, entry.link.as_deref()).await?;
    if !valid_key(&entry.key) || !valid_locale(&entry.locale) {
        return Err(Error::bad(
            "a key and a locale such as en or pt-br are needed",
        ));
    }
    // Nobody writes what users see directly, superusers included: a change
    // is made in a session, where it can be seen and reviewed, and reaches
    // everybody by applying it. (Editing i18n.json is the developer's way.)
    if entry.session.is_empty() {
        return Err(Error::Forbidden(
            "translations are made in a session, and published by applying it".into(),
        ));
    }
    if entry.text.as_ref().is_some_and(|t| t.len() > 10_000) {
        return Err(Error::bad("a translation of at most 10,000 characters"));
    }
    if !entry.session.is_empty() {
        let session = ctx
            .db
            .get_record(SESSIONS, &entry.session, &crate::auth::Auth::superuser())
            .await?;
        if session.get("status").and_then(|s| s.as_str()) != Some("open") {
            return Err(Error::Conflict("this session is closed".into()));
        }
    }
    let (id, action) = ctx
        .db
        .translation_put(
            &entry.session,
            vec![(stored_key(&scope_of(&ctx), &entry.key), entry.locale.clone(), entry.text.clone())],
            &author(&ctx, guest, entry.name.as_deref()),
        )
        .await?
        .remove(0);
    if !id.is_empty() {
        ctx.hub
            .publish(ctx.db.as_ref(), &ctx.project, TRANSLATIONS, action, &id)
            .await;
    }
    Ok(Json(json!({ "id": id })))
}

#[derive(Deserialize)]
pub struct Revert {
    pub session: String,
    pub key: String,
    pub locale: String,
    #[serde(default)]
    pub link: Option<String>,
}

/// `DELETE /api/i18n/entries`: take a draft out of a session, so the entry
/// reads as published again. Answers with that published text, so the
/// editor can show it without reloading the table.
///
/// The realtime event for a row is read from the row, and a deleted row has
/// nothing to read; the reverting editor tells the session itself, on its
/// presence topic, as `reverted`.
pub async fn revert_entry(ctx: Ctx, Json(entry): Json<Revert>) -> Result<Json<Value>> {
    if entry.session.is_empty() {
        return Err(Error::bad("only a session's drafts can be reverted"));
    }
    may_write(&ctx, &entry.session, entry.link.as_deref()).await?;
    let scope = scope_of(&ctx);
    ctx.db
        .translation_revert(
            &entry.session,
            &stored_key(&scope, &entry.key),
            &entry.locale,
        )
        .await?;
    let file = file_of(&ctx).await;
    let table = served(ctx.db.as_ref(), &scope, file.as_deref(), None).await?;
    let text = table
        .get(&entry.key)
        .and_then(|e| e.get(&entry.locale))
        .cloned()
        .unwrap_or(Value::Null);
    Ok(Json(json!({ "text": text })))
}

/// After a publish, the served directory's file follows at once rather than
/// on the next tick, so the developer's editor shows it straight away.
async fn after_publish(ctx: &Ctx) {
    if let Some(dir) = dir_of(ctx)
        && let Err(e) = sync(&dir, ctx.db.as_ref(), &scope_of(ctx), &who(ctx)).await
    {
        tracing::warn!("i18n.json: {e}");
    }
}

/// `POST /api/i18n/sessions/{id}/apply`: publish every draft, at once.
pub async fn apply_session(ctx: Ctx, Path(id): Path<String>) -> Result<Json<Value>> {
    require_translator(&ctx).await?;
    let written = ctx.db.translation_apply(&id, &who(&ctx)).await?;
    for (row, action) in &written {
        if !row.is_empty() {
            ctx.hub
                .publish(ctx.db.as_ref(), &ctx.project, TRANSLATIONS, *action, row)
                .await;
        }
    }
    ctx.hub
        .publish(ctx.db.as_ref(), &ctx.project, SESSIONS, Action::Update, &id)
        .await;
    after_publish(&ctx).await;
    Ok(Json(json!({ "applied": written.len() })))
}

/// `POST /api/i18n/sessions/{id}/discard`: throw the drafts away.
pub async fn discard_session(ctx: Ctx, Path(id): Path<String>) -> Result<Json<Value>> {
    require_translator(&ctx).await?;
    let gone = ctx.db.translation_discard(&id, &who(&ctx)).await?;
    ctx.hub
        .publish(ctx.db.as_ref(), &ctx.project, SESSIONS, Action::Update, &id)
        .await;
    Ok(Json(json!({ "discarded": gone })))
}

/// `GET /api/i18n/export`: the table as a file, for an app served from a
/// bundle, whose own copy cannot be written.
pub async fn export(ctx: Ctx, Query(q): Query<SessionQuery>) -> Result<Response> {
    let session = q.session.filter(|s| !s.is_empty());
    if session.is_some() {
        require_translator(&ctx).await?;
    }
    let file = file_of(&ctx).await;
    let table = served(
        ctx.db.as_ref(),
        &scope_of(&ctx),
        file.as_deref(),
        session.as_deref(),
    )
    .await?;
    let changed = entries_of(&table)
        .keys()
        .map(|(k, _)| k.clone())
        .collect::<std::collections::BTreeSet<_>>();
    let body = match &file {
        Some(original) => render_file(original, &table, &changed)?,
        None => serde_json::to_string_pretty(&table).unwrap_or_default() + "\n",
    };
    Ok((
        [
            (header::CONTENT_TYPE, "application/json; charset=utf-8"),
            (
                header::CONTENT_DISPOSITION,
                "attachment; filename=\"i18n.json\"",
            ),
        ],
        body,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(session: &str, key: &str, locale: &str, text: &str) -> TranslationRow {
        TranslationRow {
            id: format!("{session}{key}{locale}"),
            session: session.into(),
            key: key.into(),
            locale: locale.into(),
            text: text.into(),
            updated_at: String::new(),
            updated_by: String::new(),
        }
    }

    #[test]
    fn drafts_lie_over_published_rows_over_the_file() {
        let file = r#"{"locales":["en","fr"],"hi":{"en":"Hi","fr":"Salut"},"bye":{"en":"Bye"}}"#;
        let rows = [
            row("", "hi", "fr", "Bonjour"),
            row("s1", "hi", "en", "Hello"),
            row("s1", "bye", "en", ""),
            row("s2", "hi", "en", "Hey"),
            row("", "new", "de", "Neu"),
        ];
        let prod = merged(Some(file), &rows, None);
        assert_eq!(prod["hi"]["fr"], "Bonjour");
        assert_eq!(prod["hi"]["en"], "Hi", "a session's draft leaked into prod");
        assert_eq!(prod["locales"], json!(["en", "fr", "de"]));
        let s1 = merged(Some(file), &rows, Some("s1"));
        assert_eq!(s1["hi"]["en"], "Hello");
        assert!(
            s1["bye"].get("en").is_none(),
            "an emptied draft takes the text out"
        );
        assert_eq!(s1["hi"]["fr"], "Bonjour");
    }

    #[test]
    fn the_file_keeps_its_order_and_its_untouched_entries() {
        let original = "{\n  \"locales\": [\"en\", \"fr\"],\n  \"b\": {\"en\": \"B\"},\n  \"a\": {\n    \"en\": \"A\"\n  }\n}\n";
        let table = json!({"locales": ["en", "fr"], "b": {"en": "B"}, "a": {"en": "A", "fr": "Á"}, "c": {"fr": "C"}});
        let changed = ["a".to_string()].into_iter().collect();
        let out = render_file(original, &table, &changed).unwrap();
        assert_eq!(
            out,
            "{\n  \"locales\": [\"en\", \"fr\"],\n  \"b\": {\"en\": \"B\"},\n  \"a\": {\n    \"en\": \"A\",\n    \"fr\": \"Á\"\n  },\n  \"c\": {\n    \"fr\": \"C\"\n  }\n}\n"
        );
    }
}
