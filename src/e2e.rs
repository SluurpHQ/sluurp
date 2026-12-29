//! End-to-end encryption: what the server keeps so that browsers can talk
//! to each other without it being able to read what they say.
//!
//! The server holds, and can read, only:
//!
//! - each person's **public keys** — one to seal keys to them (ECDH P-256),
//!   one to check what they sign (ECDSA P-256) — as the browser made them;
//! - each person's **backup**: their private keys, encrypted in their
//!   browser with a passphrase the server never sees, so another of their
//!   devices can unlock them; and more copies, each locked with one of their
//!   passkeys (WebAuthn PRF), for a device signed in without a password;
//! - **sealed keys**: for a conversation or a file, the random key that
//!   encrypts it, sealed once for each person who may read it. A group is
//!   one key sealed many times — not a signature scheme; who wrote what is
//!   proved by the writer's signature on each message instead.
//!
//! What is encrypted — a message's body, a file's bytes — is stored where it
//! always was, as ciphertext the server passes on without reading. See
//! `client/sluurp-e2e.ts` for the browser's half.

use crate::api::Ctx;
use crate::error::{Error, Result};
use axum::Json;
use axum::extract::Query;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;

/// How long a public key or a backup may be: generous for a JSON Web Key
/// pair, far short of anything abusive.
const MOST: usize = 16_000;

fn me(ctx: &Ctx) -> Result<String> {
    ctx.auth
        .id
        .clone()
        .ok_or_else(|| Error::Forbidden("sign in for encryption keys".into()))
}

/// `GET /api/e2e/me`: the caller's public keys and their locked backup, or
/// nothing if they have not set encryption up.
pub async fn mine(ctx: Ctx) -> Result<Json<Value>> {
    let me = me(&ctx)?;
    let row = ctx
        .db
        .sql_rows(
            "SELECT public, backup, created_at FROM __e2e_keys WHERE user = ?1",
            vec![json!(me)],
        )
        .await?
        .into_iter()
        .next();
    let passkeys = ctx
        .db
        .sql_rows(
            "SELECT credential, salt, backup FROM __e2e_passkeys WHERE user = ?1 ORDER BY created_at",
            vec![json!(me)],
        )
        .await?;
    Ok(Json(match row {
        Some(r) => json!({ "public": r["public"], "backup": r["backup"], "created_at": r["created_at"], "passkeys": passkeys }),
        None => json!({ "public": null, "backup": null, "passkeys": [] }),
    }))
}

#[derive(Deserialize)]
pub struct Passkey {
    /// The passkey's credential id, base64url, for a device to ask for that passkey.
    credential: String,
    /// What the passkey's PRF was asked with, base64url.
    salt: String,
    /// The private keys, locked with what the PRF gave.
    backup: String,
}

/// `POST /api/e2e/passkeys`: a copy of the caller's keys locked with one of their passkeys. The server keeps it as it
/// keeps the password's: it cannot open it, since the passkey's secret never leaves the person's devices.
pub async fn add_passkey(ctx: Ctx, Json(p): Json<Passkey>) -> Result<Json<Value>> {
    let me = me(&ctx)?;
    if p.credential.is_empty() || p.credential.len() > 1024 || p.salt.len() > 256 || p.backup.len() > MOST {
        return Err(Error::bad("a credential id, a salt and a backup under 16 kB"));
    }
    let has_keys = !ctx
        .db
        .sql_rows("SELECT 1 FROM __e2e_keys WHERE user = ?1", vec![json!(me)])
        .await?
        .is_empty();
    if !has_keys {
        return Err(Error::bad("set encryption up first: a passkey locks keys that exist"));
    }
    ctx.db
        .sql_batch(vec![(
            "INSERT INTO __e2e_passkeys (user, credential, salt, backup, created_at) VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT (user, credential) DO UPDATE SET salt = excluded.salt, backup = excluded.backup"
                .into(),
            vec![json!(me), json!(p.credential), json!(p.salt), json!(p.backup), json!(ctx.sys.clock.now())],
        )])
        .await?;
    if let Some(collection) = ctx.auth.collection.clone() {
        crate::security::record(&ctx, &collection, &me, "passkey-added", "").await;
    }
    mine(ctx).await
}

/// `DELETE /api/e2e/passkeys/{credential}`: that passkey no longer unlocks the keys.
pub async fn remove_passkey(ctx: Ctx, axum::extract::Path(credential): axum::extract::Path<String>) -> Result<Json<Value>> {
    let me = me(&ctx)?;
    ctx.db
        .sql_batch(vec![(
            "DELETE FROM __e2e_passkeys WHERE user = ?1 AND credential = ?2".into(),
            vec![json!(me), json!(credential)],
        )])
        .await?;
    if let Some(collection) = ctx.auth.collection.clone() {
        crate::security::record(&ctx, &collection, &me, "passkey-removed", "").await;
    }
    mine(ctx).await
}

#[derive(Deserialize)]
pub struct Keys {
    public: String,
    backup: String,
    /// Said outright to start again: the old keys go, and everything sealed
    /// to them stops opening.
    #[serde(default)]
    replace: bool,
}

/// `PUT /api/e2e/me`: the caller's public keys and locked backup, as their
/// browser made them.
///
/// Keys already set are not replaced by accident. Everything sealed to them
/// — every conversation, every file — opens with them and nothing else, so
/// a second `setup()` would quietly lose the lot. A browser without them
/// unlocks or is let in; starting again is said outright, with `replace`.
pub async fn set_mine(ctx: Ctx, Json(keys): Json<Keys>) -> Result<Json<Value>> {
    let me = me(&ctx)?;
    if keys.public.len() > MOST
        || keys.backup.len() > MOST
        || serde_json::from_str::<Value>(&keys.public).is_err()
    {
        return Err(Error::bad(
            "public keys as JSON, and a backup, each under 16 kB",
        ));
    }
    let already = ctx
        .db
        .sql_rows(
            "SELECT public FROM __e2e_keys WHERE user = ?1",
            vec![json!(me)],
        )
        .await?;
    if let Some(row) = already.first()
        && row["public"].as_str() != Some(keys.public.as_str())
        && !keys.replace
    {
        return Err(Error::bad(
            "these keys are already set: unlock this browser with the passphrase, or let it in from one already in. Starting again makes every message sealed to the old keys unreadable.",
        ));
    }
    let mut writes = vec![(
        "INSERT INTO __e2e_keys (user, public, backup, created_at) VALUES (?1, ?2, ?3, ?4) \
         ON CONFLICT (user) DO UPDATE SET public = excluded.public, backup = excluded.backup, created_at = excluded.created_at"
            .to_string(),
        vec![json!(me), json!(keys.public), json!(keys.backup), json!(ctx.sys.clock.now())],
    )];
    // New keys: the passkeys' copies were of the old ones.
    if already.first().is_some_and(|row| row["public"].as_str() != Some(keys.public.as_str())) {
        writes.push(("DELETE FROM __e2e_passkeys WHERE user = ?1".to_string(), vec![json!(me)]));
    }
    ctx.db.sql_batch(writes).await?;
    if let Some(collection) = ctx.auth.collection.clone() {
        let event = if already.is_empty() { "keys-made" } else if keys.replace { "keys-replaced" } else { "keys-locked-again" };
        crate::security::record(&ctx, &collection, &me, event, "").await;
    }
    mine(ctx).await
}

/* ------------------------------------------------------ letting a device in */

#[derive(Deserialize)]
pub struct Asking {
    /// The browser's own public key, for its owner's keys to be sealed to.
    public: String,
    /// What it calls itself: "Chrome on Windows", as the browser says.
    #[serde(default)]
    name: String,
    /// Words read out and compared with the device that approves it.
    words: String,
}

/// `POST /api/e2e/devices`: a browser with no keys asks to be let in.
///
/// Only the asking is here. Nothing is sealed until a device that already
/// has the keys says so, and the words are what its owner compares — a
/// stranger who got hold of the passphrase still has to be looked at by
/// somebody holding a device that is already in.
pub async fn ask_to_join(ctx: Ctx, Json(asking): Json<Asking>) -> Result<Json<Value>> {
    let me = me(&ctx)?;
    if asking.public.len() > MOST || serde_json::from_str::<Value>(&asking.public).is_err() {
        return Err(Error::bad("a public key as JSON, under 16 kB"));
    }
    let words: String = asking.words.chars().take(64).collect();
    let name: String = asking.name.chars().take(80).collect();
    // One device asks once: an old request of its own makes way.
    let id = ctx.sys.ids.new_id();
    ctx.db
        .sql_batch(vec![
            ("DELETE FROM __e2e_devices WHERE user = ?1 AND public = ?2".into(), vec![json!(me), json!(asking.public)]),
            (
                "INSERT INTO __e2e_devices (id, user, public, name, words, asked) VALUES (?1, ?2, ?3, ?4, ?5, ?6)".into(),
                vec![json!(id), json!(me), json!(asking.public), json!(name), json!(words), json!(ctx.sys.clock.now())],
            ),
        ])
        .await?;
    Ok(Json(json!({ "id": id, "words": words })))
}

/// `GET /api/e2e/devices`: this person's devices waiting to be let in, for
/// one that is already in to look at.
pub async fn devices(ctx: Ctx) -> Result<Json<Value>> {
    let me = me(&ctx)?;
    let rows = ctx
        .db
        .sql_rows(
            "SELECT id, public, name, words, sealed, asked FROM __e2e_devices WHERE user = ?1 ORDER BY asked DESC LIMIT 20",
            vec![json!(me)],
        )
        .await?;
    Ok(Json(json!({ "items": rows })))
}

#[derive(Deserialize)]
pub struct Sealed {
    /// This person's keys, sealed to the asking device's public key.
    sealed: String,
}

/// `POST /api/e2e/devices/{id}`: a device already in seals the keys to one
/// that asked. The server carries the parcel and cannot open it.
pub async fn let_device_in(
    ctx: Ctx,
    axum::extract::Path(id): axum::extract::Path<String>,
    Json(body): Json<Sealed>,
) -> Result<Json<Value>> {
    let me = me(&ctx)?;
    if body.sealed.len() > MOST || serde_json::from_str::<Value>(&body.sealed).is_err() {
        return Err(Error::bad(
            "the keys sealed to that device, as JSON under 16 kB",
        ));
    }
    let changed = ctx
        .db
        .sql_batch(vec![(
            "UPDATE __e2e_devices SET sealed = ?1, answered = ?2 WHERE id = ?3 AND user = ?4".into(),
            vec![
                json!(body.sealed),
                json!(ctx.sys.clock.now()),
                json!(id),
                json!(me),
            ],
        )])
        .await?;
    let _ = changed;
    Ok(Json(json!({ "ok": true })))
}

/// `DELETE /api/e2e/devices/{id}`: a request refused, or one taken back by
/// the device that made it once it is in.
pub async fn forget_device(
    ctx: Ctx,
    axum::extract::Path(id): axum::extract::Path<String>,
) -> Result<Json<Value>> {
    let me = me(&ctx)?;
    ctx.db
        .sql_batch(vec![(
            "DELETE FROM __e2e_devices WHERE id = ?1 AND user = ?2".into(),
            vec![json!(id), json!(me)],
        )])
        .await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
pub struct Who {
    /// Comma-separated user ids.
    users: String,
}

/// `GET /api/e2e/keys?users=a,b`: others' public keys, to seal to them and
/// to check their signatures. Public by nature; anybody signed in may ask.
pub async fn public_keys(ctx: Ctx, Query(who): Query<Who>) -> Result<Json<Value>> {
    me(&ctx)?;
    let mut out = serde_json::Map::new();
    for user in who
        .users
        .split(',')
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .take(200)
    {
        if let Some(r) = ctx
            .db
            .sql_rows(
                "SELECT public FROM __e2e_keys WHERE user = ?1",
                vec![json!(user)],
            )
            .await?
            .into_iter()
            .next()
        {
            out.insert(user.to_string(), r["public"].clone());
        }
    }
    Ok(Json(Value::Object(out)))
}

/// What a scope names, and whether the caller may have — and give — its key:
/// `conversation:<id>`, for its members; `file:<collection>:<record>`, for
/// whoever may read the record; `own:<user>`, for that one person — the key
/// their unsent words are sealed with, a draft being nobody else's.
async fn allowed(ctx: &Ctx, scope: &str) -> Result<Option<Vec<String>>> {
    let me = me(ctx)?;
    if let Some(user) = scope.strip_prefix("own:") {
        // Only one's own, and only ever to oneself: the member list is the
        // one person, so no copy of it can be sealed to anybody else.
        if user != me {
            return Err(Error::NotFound(format!("scope {scope}")));
        }
        return Ok(Some(vec![me]));
    }
    // A plugin's room (`conversation:<id>`): its people, as the plugin says (`rooms/<prefix>.ts`, MEMBERS).
    if let Some(found) = crate::plugin_calls::members(ctx, scope).await {
        let members = found.map_err(|_| Error::NotFound(format!("scope {scope}")))?;
        if !members.contains(&me) {
            return Err(Error::NotFound(format!("scope {scope}")));
        }
        return Ok(Some(members));
    }
    if let Some(rest) = scope.strip_prefix("file:") {
        let (collection, record) = rest
            .split_once(':')
            .ok_or_else(|| Error::bad("file:<collection>:<record>"))?;
        ctx.db
            .get_record(collection, record, &ctx.auth)
            .await
            .map_err(|_| Error::NotFound(format!("record {record}")))?;
        // A file's key goes to anybody its reader shares it with.
        return Ok(None);
    }
    Err(Error::bad(
        "a scope is a room of a plugin (conversation:<id>), file:<collection>:<record> or own:<user>",
    ))
}

#[derive(Deserialize)]
pub struct Scope {
    scope: String,
}

/// `GET /api/e2e/sealed?scope=`: the caller's sealed copy of a scope's key,
/// and who sealed it — to check that person's signature if it matters; who
/// holds a copy, and who is asking for one (`ask`), for a holder to answer.
pub async fn sealed(ctx: Ctx, Query(q): Query<Scope>) -> Result<Json<Value>> {
    allowed(&ctx, &q.scope).await?;
    let me = me(&ctx)?;
    let row = ctx
        .db
        .sql_rows(
            "SELECT sealed, by, created_at FROM __e2e_sealed WHERE scope = ?1 AND user = ?2",
            vec![json!(q.scope), json!(me)],
        )
        .await?
        .into_iter()
        .next();
    let holders: Vec<Value> = ctx
        .db
        .sql_rows(
            "SELECT user FROM __e2e_sealed WHERE scope = ?1",
            vec![json!(q.scope)],
        )
        .await?
        .into_iter()
        .map(|r| r["user"].clone())
        .collect();
    let asking = asking(&ctx, &q.scope).await?;
    Ok(Json(match row {
        Some(r) => {
            json!({ "sealed": r["sealed"], "by": r["by"], "created_at": r["created_at"], "holders": holders, "asking": asking })
        }
        None => json!({ "sealed": null, "holders": holders, "asking": asking }),
    }))
}

/// Who is asking for a scope's key.
async fn asking(ctx: &Ctx, scope: &str) -> Result<Vec<String>> {
    Ok(ctx
        .db
        .sql_rows("SELECT user FROM __e2e_asks WHERE scope = ?1", vec![json!(scope)])
        .await?
        .into_iter()
        .filter_map(|r| r["user"].as_str().map(str::to_string))
        .collect())
}

/// `POST /api/e2e/sealed/ask`: the caller has no copy of a scope's key that
/// opens — never sealed to them (their keys came after it was made), or sealed
/// to keys they have since replaced. The ask is kept until a holder answers it,
/// and said at once to each holder, wherever they are, as an `e2e-ask` in the
/// scope's topic: an open page of theirs seals it to the caller again.
pub async fn ask(ctx: Ctx, Json(q): Json<Scope>) -> Result<Json<Value>> {
    allowed(&ctx, &q.scope).await?;
    let me = me(&ctx)?;
    ctx.db
        .sql_batch(vec![(
            "INSERT INTO __e2e_asks (scope, user, asked_at) VALUES (?1, ?2, ?3) ON CONFLICT (scope, user) DO UPDATE SET asked_at = excluded.asked_at".to_string(),
            vec![json!(q.scope), json!(me), json!(ctx.sys.clock.now())],
        )])
        .await?;
    let holders: Vec<String> = ctx
        .db
        .sql_rows("SELECT user FROM __e2e_sealed WHERE scope = ?1 AND user != ?2", vec![json!(q.scope), json!(me)])
        .await?
        .into_iter()
        .filter_map(|r| r["user"].as_str().map(str::to_string))
        .collect();
    let frame = crate::ws::Outgoing::Emit { topic: q.scope.clone(), event: "e2e-ask".into(), from: Some(me.clone()), data: json!({ "user": me }) };
    ctx.rooms.send_to(&ctx.project, &holders, frame);
    Ok(Json(json!({ "asked": true, "holders": holders.len() })))
}

#[derive(Deserialize)]
pub struct Seal {
    scope: String,
    /// Each person's sealed copy of the key.
    keys: HashMap<String, String>,
}

/// `POST /api/e2e/sealed`: copies of a scope's key, each sealed to one
/// person, from somebody who has it. A copy already given is never
/// replaced — only its holder may replace their own — so a member cannot
/// swap another's key for one of their own making; except for somebody who
/// asked for it again (`ask`), whose copy opens nothing, and only by a holder.
pub async fn seal(ctx: Ctx, Json(seal): Json<Seal>) -> Result<Json<Value>> {
    let members = allowed(&ctx, &seal.scope).await?;
    let me = me(&ctx)?;
    let holds = !ctx
        .db
        .sql_rows("SELECT 1 FROM __e2e_sealed WHERE scope = ?1 AND user = ?2", vec![json!(seal.scope), json!(me)])
        .await?
        .is_empty();
    let asking = if holds { asking(&ctx, &seal.scope).await? } else { Vec::new() };
    let mut statements = Vec::new();
    for (user, sealed) in seal.keys.iter().take(500) {
        if sealed.len() > MOST {
            return Err(Error::bad("a sealed key is under 16 kB"));
        }
        if let Some(members) = &members
            && !members.iter().any(|m| m == user)
        {
            return Err(Error::bad(format!("{user} is not in the conversation")));
        }
        let answers = *user == me || asking.iter().any(|a| a == user);
        let sql = if answers {
            "INSERT INTO __e2e_sealed (scope, user, sealed, by, created_at) VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT (scope, user) DO UPDATE SET sealed = excluded.sealed, by = excluded.by, created_at = excluded.created_at"
        } else {
            "INSERT OR IGNORE INTO __e2e_sealed (scope, user, sealed, by, created_at) VALUES (?1, ?2, ?3, ?4, ?5)"
        };
        statements.push((
            sql.to_string(),
            vec![
                json!(seal.scope),
                json!(user),
                json!(sealed),
                json!(me),
                json!(ctx.sys.clock.now()),
            ],
        ));
        // Answered (by a holder, or their own copy written): their ask is closed. A copy ignored closes nothing.
        if answers {
            statements.push(("DELETE FROM __e2e_asks WHERE scope = ?1 AND user = ?2".to_string(), vec![json!(seal.scope), json!(user)]));
        }
    }
    if !statements.is_empty() {
        ctx.db.sql_batch(statements).await?;
    }
    Ok(Json(json!({ "sealed": seal.keys.len() })))
}

/// Whether a stored body is ciphertext from a browser: what a server must
/// not quote — in an email's preview, say.
pub fn is_encrypted(body: &str) -> bool {
    body.starts_with("e2e:")
}

/* ------------------------------------------------------ links, as Mega's */

#[derive(Deserialize)]
pub struct NewLink {
    collection: String,
    record: String,
    field: String,
}

/// `POST /api/e2e/links`: a link to an encrypted file, for anybody who has
/// it — its token for the server, its key after the `#` for the browser,
/// which never sends it. Only for a file the caller may read, and only for
/// one encrypted in a browser: the link serves nothing it could read.
pub async fn make_link(ctx: Ctx, Json(new): Json<NewLink>) -> Result<Json<Value>> {
    let me = me(&ctx)?;
    let record = ctx
        .db
        .get_record(&new.collection, &new.record, &ctx.auth)
        .await
        .map_err(|_| Error::NotFound(format!("record {}", new.record)))?;
    let file = record
        .get(&new.field)
        .and_then(|v| v.as_str())
        .filter(|f| !f.is_empty())
        .ok_or_else(|| Error::bad("no file there"))?
        .to_string();
    let bytes =
        crate::files::bytes_of(&ctx, &new.collection, &new.record, &new.field, &file).await?;
    if !bytes.starts_with(b"SLE2E1") {
        return Err(Error::bad(
            "only a file encrypted in the browser has a link",
        ));
    }
    // 128 bits, as three of the server's ids: not to be guessed.
    let token: String = (0..3).map(|_| ctx.sys.ids.new_id()).collect();
    let name = record
        .get("name")
        .and_then(|v| v.as_str())
        .unwrap_or(&file)
        .to_string();
    let kind = record
        .get("type")
        .and_then(|v| v.as_str())
        .unwrap_or("application/octet-stream")
        .to_string();
    ctx.db
        .sql_batch(vec![(
            "INSERT INTO __e2e_links (token, collection, record, field, file, name, type, created_by, created_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)"
                .into(),
            vec![
                json!(token), json!(new.collection), json!(new.record), json!(new.field), json!(file),
                json!(name), json!(kind), json!(me), json!(ctx.sys.clock.now()),
            ],
        )])
        .await?;
    Ok(Json(
        json!({ "token": token, "path": format!("/s/{token}") }),
    ))
}

async fn link(ctx: &Ctx, token: &str) -> Result<serde_json::Map<String, Value>> {
    ctx.db
        .sql_rows(
            "SELECT * FROM __e2e_links WHERE token = ?1",
            vec![json!(token)],
        )
        .await?
        .into_iter()
        .next()
        .ok_or_else(|| Error::NotFound("link".into()))
}

/// `GET /api/e2e/links/{token}`: what a link is to — the file's name and
/// type — for its page to say before it opens it.
pub async fn link_info(
    ctx: Ctx,
    axum::extract::Path(token): axum::extract::Path<String>,
) -> Result<Json<Value>> {
    let l = link(&ctx, &token).await?;
    Ok(Json(json!({ "name": l["name"], "type": l["type"] })))
}

/// `GET /api/e2e/links/{token}/bytes`: the file as stored — ciphertext —
/// for anybody with the token. Checked again as it goes: a file replaced
/// since by one not encrypted is not served.
pub async fn link_bytes(
    ctx: Ctx,
    axum::extract::Path(token): axum::extract::Path<String>,
) -> Result<axum::response::Response> {
    let l = link(&ctx, &token).await?;
    let text = |k: &str| l[k].as_str().unwrap_or("").to_string();
    let bytes = crate::files::bytes_of(
        &ctx,
        &text("collection"),
        &text("record"),
        &text("field"),
        &text("file"),
    )
    .await?;
    if !bytes.starts_with(b"SLE2E1") {
        return Err(Error::NotFound("link".into()));
    }
    Ok(axum::response::Response::builder()
        .header(axum::http::header::CONTENT_TYPE, "application/octet-stream")
        .header(axum::http::header::CACHE_CONTROL, "private, no-store")
        .body(axum::body::Body::from(bytes))
        .expect("link bytes response is well formed"))
}

/// `GET /s/{token}`: the page a link opens — anybody's, signed in or not.
/// It reads the key from after the `#`, which the browser never sends,
/// fetches the ciphertext, and opens it there.
pub async fn link_page() -> axum::response::Html<&'static str> {
    axum::response::Html(LINK_PAGE)
}

const LINK_PAGE: &str = r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="referrer" content="no-referrer">
<title>Encrypted file</title>
<style>
  :root { color-scheme: light dark; --fg: #1c1917; --muted: #78716c; --bg: #fafaf9; --card: #fff; --line: #e7e5e4; --accent: #513a2a; }
  @media (prefers-color-scheme: dark) { :root { --fg: #fafaf9; --muted: #a8a29e; --bg: #0c0a09; --card: #1c1917; --line: #292524; --accent: #c4966c; } }
  * { box-sizing: border-box; }
  body { margin: 0; min-height: 100svh; display: grid; place-items: center; background: var(--bg); color: var(--fg); font: 15px/1.5 system-ui, sans-serif; padding: 16px; }
  main { width: min(100%, 560px); background: var(--card); border: 1px solid var(--line); border-radius: 16px; padding: 24px; display: grid; gap: 14px; }
  h1 { font-size: 17px; margin: 0; word-break: break-word; }
  p { margin: 0; color: var(--muted); font-size: 13px; }
  button { justify-self: start; font: inherit; font-weight: 600; color: #fff; background: var(--accent); border: 0; border-radius: 10px; padding: 10px 16px; cursor: pointer; }
  img, video { max-width: 100%; border-radius: 10px; }
  .lock { font-size: 22px; }
</style>
</head>
<body>
<main>
  <div class="lock" aria-hidden="true">🔒</div>
  <h1 id="name">Opening…</h1>
  <p id="say">End-to-end encrypted: opened in this browser with the key in the link. The server only ever had it scrambled.</p>
  <div id="view"></div>
</main>
<script type="module">
const say = (t) => (document.getElementById("say").textContent = t);
const token = location.pathname.split("/").pop();
const key = location.hash.slice(1);
const unb64 = (s) => Uint8Array.from(atob(s.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
try {
  if (!key) throw new Error("This link has no key: it is the part after the #, which has to be copied too.");
  const info = await (await fetch(`/api/e2e/links/${token}`)).json();
  if (!info.name) throw new Error("This link is not, or no longer, there.");
  document.getElementById("name").textContent = info.name;
  const bytes = new Uint8Array(await (await fetch(`/api/e2e/links/${token}/bytes`)).arrayBuffer());
  const k = await crypto.subtle.importKey("raw", unb64(key), "AES-GCM", false, ["decrypt"]);
  let plain;
  try {
    plain = await crypto.subtle.decrypt({ name: "AES-GCM", iv: bytes.slice(6, 18) }, k, bytes.slice(18));
  } catch {
    throw new Error("The key in this link does not open this file.");
  }
  const url = URL.createObjectURL(new Blob([plain], { type: info.type || "application/octet-stream" }));
  const view = document.getElementById("view");
  if ((info.type || "").startsWith("image/")) view.innerHTML = `<img alt="">`, view.firstChild.src = url;
  else if ((info.type || "").startsWith("video/")) view.innerHTML = `<video controls></video>`, view.firstChild.src = url;
  else if ((info.type || "").startsWith("text/") && plain.byteLength < 200000) {
    const pre = document.createElement("pre");
    pre.style.cssText = "margin:0;padding:12px;border:1px solid var(--line);border-radius:10px;white-space:pre-wrap;word-break:break-word;font:13px/1.5 ui-monospace,monospace;max-height:50svh;overflow:auto";
    pre.textContent = new TextDecoder().decode(plain);
    view.append(pre);
  }
  const b = document.createElement("button");
  b.textContent = "Download";
  b.onclick = () => Object.assign(document.createElement("a"), { href: url, download: info.name }).click();
  document.querySelector("main").append(b);
} catch (e) {
  document.getElementById("name").textContent = "Cannot open this file";
  say(e.message);
}
</script>
</body>
</html>
"##;
