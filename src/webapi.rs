//! The web platform's standard library, inside functions, hooks and views.
//!
//! Code written for Deno, Bun, Node 18+ or a browser reaches for the same
//! globals: `fetch` and its `Request`, `Response` and `Headers`; `URL` and
//! `URLSearchParams`; `TextEncoder` and `TextDecoder`; `atob` and `btoa`;
//! `crypto.getRandomValues`, `crypto.randomUUID` and `crypto.subtle`;
//! `setTimeout` and its kin; `structuredClone`; `AbortController`; `console`.
//! QuickJS has none of them — it is the language, not a platform — so a
//! snippet from any of those runtimes, or a package built on them, failed on
//! its first line here. These are the same names with the same shapes, so it
//! does not.
//!
//! Most of it is JavaScript, in `PRELUDE`: a URL parser, UTF-8, base64, the
//! bodies and headers of the fetch standard. What JavaScript cannot do on its
//! own crosses the one host bridge every script already has:
//!
//! - `fetch`: the request made by the server, under a policy (below).
//! - `random`: bytes from the operating system, not `Math.random`.
//! - `digest` and `hmac`: SHA-1, SHA-256, SHA-384 and SHA-512.
//! - `log`: `console.*`, into the server's log.
//!
//! # The event loop
//!
//! A function runs on a `Reactor`, as Node's code runs on its loop: `fetch`
//! starts the request on the server's async runtime and hands back a promise
//! at once, so `Promise.all` over three fetches makes them side by side, and
//! a response's body is a stream read as it arrives. While the script waits,
//! it holds no thread: the loop is a task on `SCRIPTS`, parked until a
//! request answers or a timer is due. The deadline counts the time spent
//! running JavaScript, not the time spent waiting, so a long poll or a big
//! download is fine and a loop that never ends is still stopped.
//!
//! Hooks and views run without a reactor: their `fetch` waits in place, and
//! is cut off after `FETCH_TIMEOUT`.
//!
//! # Fetching, and what may not be fetched
//!
//! A function runs on the server, beside things the internet should not
//! reach: the machine itself, a database on the private network, a cloud's
//! metadata address that hands out credentials. A script that could fetch
//! those would turn every function into a way in. Server code is trusted, so
//! every address may be fetched until the admin says otherwise: with
//! `fetch.public_only` set, a fetch goes only to public addresses — the name
//! is resolved first, and loopback, private, link-local and the like are
//! refused — unless the host is listed in `fetch.allow`. The outbound rules
//! and each script's learned hosts restrict further. Responses are capped at
//! 8 MB, and redirects are followed only to places the same policy allows.

use crate::error::{Error, Result};
use serde_json::{Value, json};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::Duration;

/// The longest one fetch may take where nothing waits on a reactor.
const FETCH_TIMEOUT: Duration = Duration::from_secs(5);
/// The longest a streamed response may go without sending anything.
const FETCH_IDLE: Duration = Duration::from_secs(300);
/// The most a response may hold.
const FETCH_MAX: usize = 8 * 1024 * 1024;
/// Where the hosts a project may fetch despite their address are listed.
pub const ALLOW_SETTING: &str = "fetch.allow";
/// The hosts each function, hook or job has fetched, by its name: learned as they run.
pub const SEEN_SETTING: &str = "fetch.seen";
/// Set ("1"): each one may fetch only the hosts it was seen fetching (or was allowed); the rest are refused.
pub const LOCKED_SETTING: &str = "fetch.locked";
/// The latest fetches refused while locked: who asked, for which host, when.
pub const REFUSED_SETTING: &str = "fetch.refused";

/// Set ("1"): scripts reach public addresses only, besides the hosts listed; otherwise every address.
pub const PUBLIC_ONLY_SETTING: &str = "fetch.public_only";

/// The admin's outbound rules, one a line, as AdGuard writes its filters (see `verdict`).
pub const RULES_SETTING: &str = "fetch.rules";

/// What the rules say of `host` fetched by `who`: `Some(true)` allowed, `Some(false)` blocked, `None` nothing.
///
/// Written as AdGuard's DNS filters are, so a list from there reads the same:
///
/// ```text
/// ! a comment (# too)
/// ||ads.example.com^        blocked: it and every name under it
/// @@||api.stripe.com^       allowed: it and every name under it
/// @@hooks.slack.com         allowed: that name only
/// @@*.internal              allowed: any name under internal
/// /^track\d+\./             blocked: names matching the expression
/// @@||mail.example.com^$script=newsletter|digest   only for those scripts
/// ||example.org^$important  wins over an allowing rule
/// ```
///
/// Of the rules that match, an `$important` one wins; else an allowing one; else a blocking one.
pub fn verdict(rules: &str, who: &str, host: &str) -> Option<bool> {
    let host = host.trim().to_ascii_lowercase();
    let (mut important, mut allowed, mut blocked) = (None, false, false);
    for line in rules.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('!') || line.starts_with('#') {
            continue;
        }
        let (allow, rest) = match line.strip_prefix("@@") {
            Some(r) => (true, r),
            None => (false, line),
        };
        // Modifiers after the last `$` (not inside a /regex/).
        let (pattern, mods) = match rest.rfind('$') {
            Some(i) if !(rest.starts_with('/') && rest[i..].contains('/')) => (&rest[..i], &rest[i + 1..]),
            _ => (rest, ""),
        };
        let mut is_important = false;
        let mut for_scripts: Option<Vec<&str>> = None;
        for m in mods.split(',').map(str::trim).filter(|m| !m.is_empty()) {
            if m == "important" {
                is_important = true;
            } else if let Some(list) = m.strip_prefix("script=") {
                for_scripts = Some(list.split('|').map(str::trim).collect());
            }
        }
        if for_scripts.is_some_and(|list| !list.iter().any(|s| *s == who || (s.ends_with('*') && who.starts_with(s.trim_end_matches('*'))))) {
            continue;
        }
        let pattern = pattern.trim().to_ascii_lowercase();
        let hit = if let Some(re) = pattern.strip_prefix('/').and_then(|p| p.strip_suffix('/')) {
            regex::Regex::new(re).is_ok_and(|r| r.is_match(&host))
        } else if let Some(domain) = pattern.strip_prefix("||").map(|d| d.trim_end_matches('^')) {
            host == domain || host.ends_with(&format!(".{domain}"))
        } else {
            names(pattern.trim_end_matches('^'), &host)
        };
        if !hit {
            continue;
        }
        if is_important {
            important = Some(allow);
        } else if allow {
            allowed = true;
        } else {
            blocked = true;
        }
    }
    important.or(if allowed { Some(true) } else if blocked { Some(false) } else { None })
}

/// `rules` with `add` put in (once) and `remove` taken out, comments and order kept.
pub fn edit_rules(rules: &str, add: &[String], remove: &[String]) -> String {
    let mut lines: Vec<String> = rules.lines().map(str::to_string).filter(|l| !remove.iter().any(|r| r.trim() == l.trim())).collect();
    for a in add.iter().map(|a| a.trim()).filter(|a| !a.is_empty()) {
        if !lines.iter().any(|l| l.trim() == a) {
            lines.push(a.to_string());
        }
    }
    lines.join("\n")
}

/// The collections each script has read and written, by its name (`read:grades`, `write:absences`).
pub const USES_SETTING: &str = "data.seen";

/// Each script's own data, as its hosts are: learned while Only these is off; once on, a collection it never
/// read (or wrote) is refused, and listed with the refused fetches for the admin to allow.
pub async fn may_use(db: &Arc<dyn crate::storage::Storage>, who: &str, kind: &str, collection: &str) -> Result<()> {
    // A migration is the app's own change to its data, run once: never held to what it did before.
    if who.starts_with("migrations/") {
        return Ok(());
    }
    let grant = format!("{kind}:{collection}");
    let mut seen: std::collections::BTreeMap<String, Vec<String>> =
        db.setting(USES_SETTING).await.ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    // What it may write, it may read.
    if seen.get(who).is_some_and(|g| g.contains(&grant) || (kind == "read" && g.contains(&format!("write:{collection}")))) {
        return Ok(());
    }
    if db.setting(LOCKED_SETTING).await.ok().flatten().as_deref() == Some("1") {
        let mut refused: Vec<Value> = db.setting(REFUSED_SETTING).await.ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        refused.retain(|r| !(r["who"] == who && r["host"] == grant));
        refused.insert(0, json!({ "who": who, "host": grant, "at": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }));
        refused.truncate(50);
        // What was learned is kept where it can be; a store that cannot keep it never stops the call.
        let _ = db.put_setting(REFUSED_SETTING, &Value::Array(refused).to_string()).await;
        tracing::warn!(who, grant, "data refused: not among this script's collections");
        return Err(Error::Forbidden(format!("{who} may not {kind} {collection} (allow it in Settings, Hosts and data each script may reach)")));
    }
    seen.entry(who.to_string()).or_default().push(grant);
    // What was learned is kept where it can be; a store that cannot keep it never stops the call.
    let _ = db.put_setting(USES_SETTING, &serde_json::to_string(&seen).unwrap_or_default()).await;
    Ok(())
}

/// Each script's own hosts, as Deno grants `--allow-net=host` but per function rather than per process:
/// learned while unlocked; once locked, a host the script was never seen (or allowed) to reach is refused,
/// and listed for the admin to allow.
async fn may_fetch(db: &Arc<dyn crate::storage::Storage>, who: &str, call: &Value, declared: &[String]) -> Result<()> {
    let Some(host) = reqwest::Url::parse(call["url"].as_str().unwrap_or("")).ok().and_then(|u| u.host_str().map(str::to_ascii_lowercase)) else {
        return Ok(());
    };
    // The admin's rules first: an allowed host goes, a blocked one is refused, whatever was learned.
    let said = verdict(&db.setting(RULES_SETTING).await.ok().flatten().unwrap_or_default(), who, &host);
    // Allowed, or named by the plugin's `plugin.json` (installing it said yes) and not blocked.
    if said == Some(true) || (said.is_none() && declared.iter().any(|l| names(l, &host))) {
        return Ok(());
    }
    let mut seen: std::collections::BTreeMap<String, Vec<String>> =
        db.setting(SEEN_SETTING).await.ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    if said.is_none() && seen.get(who).is_some_and(|hosts| hosts.iter().any(|h| names(h, &host))) {
        return Ok(());
    }
    if said == Some(false) || db.setting(LOCKED_SETTING).await.ok().flatten().as_deref() == Some("1") {
        let mut refused: Vec<Value> = db.setting(REFUSED_SETTING).await.ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        refused.retain(|r| !(r["who"] == who && r["host"] == host));
        refused.insert(0, json!({ "who": who, "host": host, "at": std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) }));
        refused.truncate(50);
        // What was learned is kept where it can be; a store that cannot keep it never stops the call.
        let _ = db.put_setting(REFUSED_SETTING, &Value::Array(refused).to_string()).await;
        tracing::warn!(who, host, "fetch refused: not among this script's hosts");
        return Err(Error::Forbidden(format!("fetch: {who} may not reach {host} (allow it in Settings, Outbound requests)")));
    }
    seen.entry(who.to_string()).or_default().push(host);
    // What was learned is kept where it can be; a store that cannot keep it never stops the call.
    let _ = db.put_setting(SEEN_SETTING, &serde_json::to_string(&seen).unwrap_or_default()).await;
    Ok(())
}

/// Hosts every project may fetch, from `--fetch-allow` and
/// `SLUURP_FETCH_ALLOW`.
static SERVER_ALLOW: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

/// Add hosts every project may fetch, besides those in `SLUURP_FETCH_ALLOW`.
pub fn allow_hosts(hosts: Vec<String>) {
    let from_env = std::env::var("SLUURP_FETCH_ALLOW").unwrap_or_default();
    let mut all = SERVER_ALLOW.write().expect("fetch allow");
    for h in hosts.iter().map(String::as_str).chain(from_env.split(',')) {
        let h = h.trim().to_ascii_lowercase();
        if !h.is_empty() && !all.contains(&h) {
            all.push(h);
        }
    }
}

/// The hosts `--fetch-allow` and `SLUURP_FETCH_ALLOW` name.
pub fn server_hosts() -> Vec<String> {
    SERVER_ALLOW.read().expect("fetch allow").clone()
}

/// Whether `host` is one a list names: itself, or `*.domain` for any
/// name under that domain.
fn names(list: &str, host: &str) -> bool {
    let list = list.trim().to_ascii_lowercase();
    match list.strip_prefix("*.") {
        Some(domain) => host.ends_with(&format!(".{domain}")),
        None => !list.is_empty() && list == host,
    }
}

/// A web operation, if this call is one; `None` hands it on to the database
/// operations.
pub fn handle(
    db: &Arc<dyn crate::storage::Storage>,
    handle: &tokio::runtime::Handle,
    reactor: Option<&Reactor>,
    raw: &str,
) -> Option<Value> {
    let call: Value = serde_json::from_str(raw).ok()?;
    let op = call["op"].as_str()?;
    // Whether a script may fetch this URL, asked by a host whose own fetch makes the request (Bun's): the same
    // answer this fetch gives, public addresses and the lists, and the script's own reach where it has a name.
    if op == "fetchCheck" {
        let who = reactor.and_then(|r| r.who.get().cloned());
        let declared = match (who.as_deref().and_then(|w| w.split_once('/')), reactor.and_then(|r| r.root.get())) {
            (Some((plugin, _)), Some(root)) => crate::plugin_calls::fetch_hosts(root, plugin),
            _ => Vec::new(),
        };
        let checked = handle.block_on(async {
            let url = reqwest::Url::parse(call["url"].as_str().unwrap_or("")).map_err(|e| Error::bad(format!("fetch: {e}")))?;
            if let Some(who) = &who {
                may_fetch(db, who, &call, &declared).await?;
            }
            allowed(db, &url, &declared, call["publicOnly"].as_bool() == Some(true)).await
        });
        // The address a name was checked at, for the host to connect to: looked up again, it could answer otherwise.
        return Some(match checked {
            Ok(Some((_, at))) => json!({ "ok": true, "value": { "address": at.ip().to_string() } }),
            Ok(None) => json!({ "ok": true, "value": null }),
            Err(e) => json!({ "ok": false, "error": e.to_string() }),
        });
    }
    if let Some(reactor) = reactor {
        match op {
            "fetch" => {
                let (db, bodies) = (db.clone(), reactor.bodies.clone());
                let id = reactor.next();
                let who = reactor.who.get().cloned();
                // A plugin's code (`plugin/file`) may reach the hosts its `plugin.json` names, private ones too.
                let declared = match (who.as_deref().and_then(|w| w.split_once('/')), reactor.root.get()) {
                    (Some((plugin, _)), Some(root)) => crate::plugin_calls::fetch_hosts(root, plugin),
                    _ => Vec::new(),
                };
                return Some(reactor.start(id, async move {
                    if let Some(who) = &who {
                        may_fetch(&db, who, &call, &declared).await?;
                    }
                    let (mut head, response) = fetch_head(&db, &call, None, &declared).await?;
                    bodies.lock().expect("bodies").insert(id, response);
                    head["stream"] = json!(id);
                    Ok(head)
                }));
            }
            "body.read" => {
                let stream = call["id"].as_u64().unwrap_or(0);
                let bodies = reactor.bodies.clone();
                return Some(reactor.start(reactor.next(), async move {
                    let taken = bodies.lock().expect("bodies").remove(&stream);
                    let Some(mut response) = taken else {
                        return Ok(json!({ "done": true }));
                    };
                    match response.chunk().await.map_err(|e| Error::bad(format!("fetch failed: {e}")))? {
                        Some(chunk) => {
                            bodies.lock().expect("bodies").insert(stream, response);
                            Ok(json!({ "done": false, "chunk": b64(&chunk) }))
                        }
                        None => Ok(json!({ "done": true })),
                    }
                }));
            }
            // `Sluurp.wasm.own("wasm/embed.wasm")`: a module from the calling plugin's own folder, compiled.
            "wasm.own" => {
                let who = reactor.who.get().cloned().unwrap_or_default();
                let path = call["path"].as_str().unwrap_or("").replace('\\', "/");
                let found = match (who.split_once('/'), reactor.root.get()) {
                    (Some((plugin, _)), Some(root)) if path.ends_with(".wasm") && !path.split('/').any(|p| p == ".." || p.is_empty()) => {
                        crate::vfs::read(&root.join("plugins").join(plugin).join(&path)).map_err(|e| Error::bad(format!("{path}: {e}")))
                    }
                    _ => Err(Error::bad("Sluurp.wasm.own reads a .wasm file of the plugin's own, by its path in the plugin")),
                };
                let answer = found.and_then(|bytes| crate::wasm::handle("wasm.compile", &call, |_| bytes.clone()));
                return Some(match answer {
                    Ok(v) => json!({ "ok": true, "value": v }),
                    Err(e) => json!({ "ok": false, "error": e.to_string() }),
                });
            }
            "plugin.call" => {
                let Some(root) = reactor.root.get().cloned() else {
                    return Some(json!({ "ok": false, "error": "no app to find plugins in" }));
                };
                let open = reactor.open.clone();
                return Some(reactor.start(reactor.next(), async move {
                    let plugin = call["plugin"].as_str().unwrap_or("").to_string();
                    let method = call["method"].as_str().unwrap_or("").to_string();
                    let tx = Some(&call["tx"]).filter(|t| !t.is_null());
                    let out = crate::native_plugins::call_plugin(&root, &plugin, &method, &call["params"], tx)
                        .await
                        .map_err(|e| Error::bad(format!("{e:#}")))?;
                    let mut open = open.lock().expect("open");
                    match (method.as_str(), tx) {
                        ("begin", None) => open.push((plugin, out.clone())),
                        ("commit" | "rollback", Some(tx)) => open.retain(|(p, t)| !(p == &plugin && t == tx)),
                        _ => {}
                    }
                    Ok(out)
                }));
            }
            "body.cancel" => {
                reactor.bodies.lock().expect("bodies").remove(&call["id"].as_u64().unwrap_or(0));
                return Some(json!({ "ok": true, "value": null }));
            }
            "abort" => {
                reactor.abort(call["id"].as_u64().unwrap_or(0));
                return Some(json!({ "ok": true, "value": null }));
            }
            _ => {}
        }
    }
    let outcome = match op {
        "random" => Ok(random(call["n"].as_u64().unwrap_or(0) as usize)),
        "digest" => digest(call["alg"].as_str().unwrap_or(""), &bytes(&call["data"]))
            .map(|d| json!(b64(&d))),
        "hmac" => hmac(
            call["alg"].as_str().unwrap_or(""),
            &bytes(&call["key"]),
            &bytes(&call["data"]),
        )
        .map(|d| json!(b64(&d))),
        "log" => {
            let text = call["text"].as_str().unwrap_or("");
            match call["level"].as_str() {
                Some("error") => tracing::error!(target: "script", "{text}"),
                Some("warn") => tracing::warn!(target: "script", "{text}"),
                Some("debug") => tracing::debug!(target: "script", "{text}"),
                _ => tracing::info!(target: "script", "{text}"),
            }
            Ok(Value::Null)
        }
        "fetch" => handle.block_on(fetch(db, &call)),
        "yaml.parse" => formats::yaml_parse(call["text"].as_str().unwrap_or("")),
        "yaml.stringify" => formats::yaml_stringify(&call["value"]).map(Value::String),
        "toml.parse" => formats::toml_parse(call["text"].as_str().unwrap_or("")),
        "toml.stringify" => formats::toml_stringify(&call["value"]).map(Value::String),
        "xml.parse" => crate::xml::parse(call["text"].as_str().unwrap_or("")),
        "json5.parse" => json5::from_str::<Value>(call["text"].as_str().unwrap_or(""))
            .map_err(|e| Error::bad(format!("JSON5: {e}"))),
        "json5.stringify" => json5::to_string(&call["value"])
            .map(Value::String)
            .map_err(|e| Error::bad(format!("JSON5: {e}"))),
        op if op.starts_with("subtle.") => crate::subtle::handle(op, &call),
        op if op.starts_with("wasm.") => crate::wasm::handle(op, &call, |k| bytes(&call[k])),
        op if op.starts_with("fs.") => handle.block_on(files(db, op, &call)),
        op if op.starts_with("disk.") => handle.block_on(disk(db, op, &call)),
        "password.hash" => crate::auth::hash_any(call["text"].as_str().unwrap_or("")).map(Value::String),
        "password.verify" => Ok(json!(crate::auth::verify_password(
            call["text"].as_str().unwrap_or(""),
            call["hash"].as_str().unwrap_or("")
        ))),
        // `Sluurp.image.resize(data, { width, height, fit, format, quality })`: the picture made over, as bytes.
        "image.resize" => {
            let o = &call["options"];
            let size = |k: &str| o[k].as_u64().map(|n| n.min(u32::MAX as u64) as u32);
            crate::media::resize_bytes(&bytes(&call["data"]), size("width"), size("height"), o["fit"].as_str().unwrap_or(""), o["format"].as_str().unwrap_or(""), o["quality"].as_u64().map(|q| q.min(100) as u8))
                .map(|(data, kind)| json!({ "data": b64(&data), "type": kind }))
        }
        "compress" => formats::compress(call["format"].as_str().unwrap_or(""), &bytes(&call["data"]), true).map(|d| json!(b64(&d))),
        "decompress" => formats::compress(call["format"].as_str().unwrap_or(""), &bytes(&call["data"]), false).map(|d| json!(b64(&d))),
        "tar.create" => formats::tar_create(&call),
        "tar.read" => formats::tar_read(&bytes(&call["data"])),
        _ => return None,
    };
    Some(match outcome {
        Ok(value) => json!({ "ok": true, "value": value }),
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    })
}

fn b64(data: &[u8]) -> String {
    data_encoding::BASE64.encode(data)
}

fn bytes(value: &Value) -> Vec<u8> {
    value
        .as_str()
        .and_then(|s| data_encoding::BASE64.decode(s.as_bytes()).ok())
        .unwrap_or_default()
}

fn random(n: usize) -> Value {
    use rand::Rng;
    // The standard's own ceiling for one call.
    let mut buf = vec![0u8; n.min(65_536)];
    rand::rng().fill_bytes(&mut buf);
    json!(b64(&buf))
}

fn digest(alg: &str, data: &[u8]) -> Result<Vec<u8>> {
    use sha2::Digest;
    Ok(match normal(alg).as_str() {
        "SHA-1" => {
            use sha1::Digest as _;
            sha1::Sha1::digest(data).to_vec()
        }
        "SHA-256" => sha2::Sha256::digest(data).to_vec(),
        "SHA-384" => sha2::Sha384::digest(data).to_vec(),
        "SHA-512" => sha2::Sha512::digest(data).to_vec(),
        other => return Err(Error::bad(format!("no such digest as {other:?}"))),
    })
}

fn normal(alg: &str) -> String {
    alg.trim()
        .to_ascii_uppercase()
        .replace("SHA", "SHA-")
        .replace("SHA--", "SHA-")
}

/// HMAC-SHA256, for signing requests elsewhere in the server.
pub(crate) fn hmac_sha256(key: &[u8], data: &[u8]) -> Vec<u8> {
    hmac("SHA-256", key, data).unwrap_or_default()
}

/// HMAC as RFC 2104 writes it, over whichever hash: the block size is the
/// only thing that differs between them.
fn hmac(alg: &str, key: &[u8], data: &[u8]) -> Result<Vec<u8>> {
    let alg = normal(alg);
    let block = match alg.as_str() {
        "SHA-1" | "SHA-256" => 64,
        "SHA-384" | "SHA-512" => 128,
        other => return Err(Error::bad(format!("no such HMAC hash as {other:?}"))),
    };
    let mut k = if key.len() > block {
        digest(&alg, key)?
    } else {
        key.to_vec()
    };
    k.resize(block, 0);
    let inner: Vec<u8> = k
        .iter()
        .map(|b| b ^ 0x36)
        .chain(data.iter().copied())
        .collect();
    let inner = digest(&alg, &inner)?;
    let outer: Vec<u8> = k.iter().map(|b| b ^ 0x5c).chain(inner).collect();
    digest(&alg, &outer)
}

/// Is this an address the internet at large could reach?
fn public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            !(v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_unspecified()
                || v4.is_broadcast()
                || v4.is_multicast()
                || v4.is_documentation()
                // Shared address space, used inside carriers and clouds.
                || (a == 100 && (64..128).contains(&b))
                || a == 0)
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return public(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            !(v6.is_loopback()
                || v6.is_unspecified()
                || v6.is_multicast()
                // Unique local and link-local.
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfe80)
        }
    }
}

/// May a script fetch from this URL? Refused in words that say why; when it
/// may, the address that was checked, for the request to be made to — a
/// name looked up once to check and again to connect could answer
/// differently the second time, which is the whole of DNS rebinding.
///
/// `untrusted`: an address somebody else gave (a link a user posted), held to public addresses whatever the
/// server allows its own code, the lists included.
async fn allowed(
    db: &Arc<dyn crate::storage::Storage>,
    url: &reqwest::Url,
    declared: &[String],
    untrusted: bool,
) -> Result<Option<(String, std::net::SocketAddr)>> {
    if url.scheme() != "http" && url.scheme() != "https" {
        return Err(Error::bad(format!(
            "fetch reaches http and https, not {}:",
            url.scheme()
        )));
    }
    let host = url
        .host_str()
        .ok_or_else(|| Error::bad("fetch needs a host"))?
        .trim_matches(['[', ']'])
        .to_string();
    // A list that cannot be read allows nothing extra: the stricter reading.
    let lower = host.to_ascii_lowercase();
    let listed = db
        .setting(ALLOW_SETTING)
        .await
        .ok()
        .flatten()
        .unwrap_or_default()
        .lines()
        .any(|l| names(l, &lower))
        || SERVER_ALLOW.read().expect("fetch allow").iter().any(|l| names(l, &lower))
        || declared.iter().any(|l| names(l, &lower));
    // Every address, until the admin keeps scripts to public ones: server code is trusted, as the app's own.
    let public_only = db.setting(PUBLIC_ONLY_SETTING).await.ok().flatten().as_deref() == Some("1");
    if !untrusted && (listed || !public_only) {
        return Ok(None);
    }
    let port = url.port_or_known_default().unwrap_or(443);
    let literal = host.parse::<IpAddr>().is_ok();
    let addresses: Vec<IpAddr> = match host.parse::<IpAddr>() {
        Ok(ip) => vec![ip],
        Err(_) => tokio::net::lookup_host((host.as_str(), port))
            .await
            .map_err(|e| Error::bad(format!("fetch could not find {host}: {e}")))?
            .map(|a| a.ip())
            .collect(),
    };
    if addresses.is_empty() || addresses.iter().any(|ip| !public(*ip)) {
        return Err(Error::bad(if untrusted {
            format!("fetch may not reach {host}: it is not a public address, and this request reaches public ones only")
        } else {
            format!("fetch may not reach {host}: it is not a public address (list it under Settings, Outbound requests, or start the server with --fetch-allow {host})")
        }));
    }
    Ok((!literal).then(|| (host, std::net::SocketAddr::new(addresses[0], port))))
}

/// A path in the app's files, made plain: no leading or doubled slashes, no
/// `.` or `..`. There is nothing outside to reach, but a path should mean one
/// file.
fn file_path(raw: &str) -> Result<String> {
    let mut parts = Vec::new();
    for part in raw.split('/') {
        match part {
            "" | "." => {}
            ".." => return Err(Error::bad(format!("Sluurp.files: {raw:?} climbs out with \"..\""))),
            p => parts.push(p),
        }
    }
    let path = parts.join("/");
    if path.len() > 1024 {
        return Err(Error::bad("Sluurp.files: the path is longer than 1024 characters"));
    }
    Ok(path)
}

async fn files(db: &Arc<dyn crate::storage::Storage>, op: &str, call: &Value) -> Result<Value> {
    let path = file_path(call["path"].as_str().unwrap_or(""))?;
    let entry = |(path, size, modified): (String, i64, String)| json!({ "path": path, "size": size, "modified": modified });
    match op {
        "fs.read" => Ok(db.fs_read(&path).await?.map(|d| json!(b64(&d))).unwrap_or(Value::Null)),
        "fs.write" => {
            if path.is_empty() {
                return Err(Error::bad("Sluurp.files: a file needs a name"));
            }
            let data = bytes(&call["data"]);
            let size = data.len();
            db.fs_write(&path, data).await?;
            Ok(json!(size))
        }
        "fs.list" => {
            let prefix = if path.is_empty() { String::new() } else { format!("{path}/") };
            Ok(Value::Array(db.fs_list(&prefix).await?.into_iter().map(entry).collect()))
        }
        "fs.stat" => Ok(db
            .fs_list(&path)
            .await?
            .into_iter()
            .find(|(p, _, _)| *p == path)
            .map(entry)
            .unwrap_or(Value::Null)),
        "fs.remove" => Ok(json!(db.fs_remove(&path).await?)),
        "fs.rename" => {
            let to = file_path(call["to"].as_str().unwrap_or(""))?;
            if path.is_empty() || to.is_empty() {
                return Err(Error::bad("Sluurp.files: a rename needs both names"));
            }
            Ok(json!(db.fs_rename(&path, &to).await?))
        }
        _ => Err(Error::bad(format!("unknown operation {op}"))),
    }
}

static DISK_ROOT: std::sync::RwLock<Option<std::path::PathBuf>> = std::sync::RwLock::new(None);

/// Where `Sluurp.disk` keeps each project's folder: `<data>/disk`, or
/// `SLUURP_DISK`.
pub fn set_disk_root(root: std::path::PathBuf) {
    *DISK_ROOT.write().expect("disk root") = Some(root);
}

/// Where this server keeps the model files plugins asked for by address (`Sluurp.wasm.keep({ file: url })`):
/// `<data>/models`, beside `disk`. Each node of a swarm keeps its own.
pub fn models_dir() -> std::path::PathBuf {
    let disk = DISK_ROOT.read().expect("disk root").clone().unwrap_or_else(|| std::env::temp_dir().join("sluurp-disk"));
    disk.with_file_name("models")
}

/// A file from a public address (Hugging Face, a GitHub release) written to `to` as it arrives, at most `max`
/// bytes: each hop of a redirect checked, as a script's fetch is, to be a public address.
pub async fn download_public(url: &str, to: &std::path::Path, max: u64) -> Result<()> {
    use tokio::io::AsyncWriteExt;
    let mut url = reqwest::Url::parse(url).map_err(|e| Error::bad(format!("not an address: {e}")))?;
    for _ in 0..8 {
        if url.scheme() != "https" {
            return Err(Error::bad("a model is fetched over https"));
        }
        let host = url.host_str().unwrap_or("").trim_matches(['[', ']']).to_string();
        let port = url.port_or_known_default().unwrap_or(443);
        let addresses: Vec<IpAddr> = tokio::net::lookup_host((host.as_str(), port)).await.map_err(|e| Error::bad(format!("{host}: {e}")))?.map(|a| a.ip()).collect();
        if addresses.is_empty() || addresses.iter().any(|ip| !public(*ip)) {
            return Err(Error::bad(format!("{host} is not a public address")));
        }
        let client = reqwest::Client::builder().redirect(reqwest::redirect::Policy::none()).user_agent("Sluurp").build().map_err(|e| Error::Other(e.into()))?;
        let mut response = client.get(url.clone()).send().await.map_err(|e| Error::bad(format!("{host}: {e}")))?;
        if response.status().is_redirection() {
            let next = response.headers().get(reqwest::header::LOCATION).and_then(|v| v.to_str().ok()).ok_or_else(|| Error::bad("a redirect to nowhere"))?;
            url = url.join(next).map_err(|e| Error::bad(format!("a redirect: {e}")))?;
            continue;
        }
        if !response.status().is_success() {
            return Err(Error::bad(format!("{host} answered {}", response.status())));
        }
        if response.content_length().is_some_and(|n| n > max) {
            return Err(Error::bad(format!("more than {} MB", max / 1024 / 1024)));
        }
        let part = to.with_extension("part");
        if let Some(dir) = to.parent() {
            tokio::fs::create_dir_all(dir).await.map_err(|e| Error::Other(e.into()))?;
        }
        let mut file = tokio::fs::File::create(&part).await.map_err(|e| Error::Other(e.into()))?;
        let mut got = 0u64;
        while let Some(chunk) = response.chunk().await.map_err(|e| Error::bad(format!("{host}: {e}")))? {
            got += chunk.len() as u64;
            if got > max {
                let _ = tokio::fs::remove_file(&part).await;
                return Err(Error::bad(format!("more than {} MB", max / 1024 / 1024)));
            }
            file.write_all(&chunk).await.map_err(|e| Error::Other(e.into()))?;
        }
        file.sync_all().await.map_err(|e| Error::Other(e.into()))?;
        drop(file);
        tokio::fs::rename(&part, to).await.map_err(|e| Error::Other(e.into()))?;
        return Ok(());
    }
    Err(Error::bad("too many redirects"))
}

/// The folder of the project `db` belongs to, made if it is not there.
async fn disk_folder(db: &Arc<dyn crate::storage::Storage>) -> Result<std::path::PathBuf> {
    let project = crate::functions::announcer_of(db).map(|(_, p)| p).unwrap_or_else(|| "default".into());
    let root = DISK_ROOT
        .read()
        .expect("disk root")
        .clone()
        .unwrap_or_else(|| std::env::temp_dir().join("sluurp-disk"));
    let folder = root.join(project);
    tokio::fs::create_dir_all(&folder).await.map_err(|e| Error::Other(e.into()))?;
    Ok(tokio::fs::canonicalize(&folder).await.unwrap_or(folder))
}

/// A path inside `folder`, refused when a link inside it leads out.
async fn inside(folder: &std::path::Path, path: &str) -> Result<std::path::PathBuf> {
    let full = folder.join(path);
    // What exists of it, followed through links, must still be in the folder.
    let mut probe = full.clone();
    while !probe.exists() {
        match probe.parent() {
            Some(p) => probe = p.to_path_buf(),
            None => break,
        }
    }
    let real = tokio::fs::canonicalize(&probe).await.unwrap_or(probe);
    if !real.starts_with(folder) {
        return Err(Error::bad(format!("Sluurp.disk: {path:?} leads outside the app's folder")));
    }
    Ok(full)
}

fn modified(meta: &std::fs::Metadata) -> String {
    meta.modified()
        .ok()
        .and_then(|t| time::OffsetDateTime::from(t).format(&time::format_description::well_known::Rfc3339).ok())
        .unwrap_or_default()
}

/// Every file under `dir`, as paths from `folder`.
fn walk(folder: &std::path::Path, dir: &std::path::Path, out: &mut Vec<Value>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut entries: Vec<_> = entries.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let Ok(meta) = entry.metadata() else { continue };
        let path = entry.path();
        if meta.is_dir() {
            walk(folder, &path, out);
        } else if meta.is_file() {
            let rel = path.strip_prefix(folder).unwrap_or(&path).to_string_lossy().replace('\\', "/");
            out.push(json!({ "path": rel, "size": meta.len(), "modified": modified(&meta) }));
        }
    }
}

/// `Sluurp.disk`: the same calls as `Sluurp.files`, on real files in the
/// project's own folder.
async fn disk(db: &Arc<dyn crate::storage::Storage>, op: &str, call: &Value) -> Result<Value> {
    let failed = |e: std::io::Error| Error::bad(format!("Sluurp.disk: {e}"));
    let folder = disk_folder(db).await?;
    let path = file_path(call["path"].as_str().unwrap_or(""))?;
    let full = inside(&folder, &path).await?;
    match op {
        "disk.read" => match tokio::fs::read(&full).await {
            Ok(data) => Ok(json!(b64(&data))),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Value::Null),
            Err(e) if full.is_dir() => Err(Error::bad(format!("Sluurp.disk: {path:?} is a folder: {e}"))),
            Err(e) => Err(failed(e)),
        },
        "disk.write" => {
            if path.is_empty() {
                return Err(Error::bad("Sluurp.disk: a file needs a name"));
            }
            let data = bytes(&call["data"]);
            if let Some(parent) = full.parent() {
                tokio::fs::create_dir_all(parent).await.map_err(failed)?;
            }
            // Written beside it and moved into place, so a reader never sees half.
            let part = full.with_extension(format!("{}.part", full.extension().and_then(|e| e.to_str()).unwrap_or("")));
            tokio::fs::write(&part, &data).await.map_err(failed)?;
            tokio::fs::rename(&part, &full).await.map_err(failed)?;
            Ok(json!(data.len()))
        }
        "disk.list" => {
            let mut out = Vec::new();
            walk(&folder, &full, &mut out);
            Ok(Value::Array(out))
        }
        "disk.stat" => Ok(match tokio::fs::metadata(&full).await {
            Ok(meta) if meta.is_file() => json!({ "path": path, "size": meta.len(), "modified": modified(&meta) }),
            _ => Value::Null,
        }),
        "disk.remove" => {
            if path.is_empty() {
                return Err(Error::bad("Sluurp.disk: name what to remove"));
            }
            let mut gone = Vec::new();
            walk(&folder, &full, &mut gone);
            match tokio::fs::metadata(&full).await {
                Ok(meta) if meta.is_dir() => tokio::fs::remove_dir_all(&full).await.map_err(failed)?,
                Ok(_) => {
                    tokio::fs::remove_file(&full).await.map_err(failed)?;
                    return Ok(json!(1));
                }
                Err(_) => return Ok(json!(0)),
            }
            Ok(json!(gone.len()))
        }
        "disk.rename" => {
            let to_path = file_path(call["to"].as_str().unwrap_or(""))?;
            if path.is_empty() || to_path.is_empty() {
                return Err(Error::bad("Sluurp.disk: a rename needs both names"));
            }
            let to = inside(&folder, &to_path).await?;
            let mut moved = Vec::new();
            walk(&folder, &full, &mut moved);
            let count = if full.is_file() { 1 } else { moved.len() };
            if !full.exists() {
                return Ok(json!(0));
            }
            if let Some(parent) = to.parent() {
                tokio::fs::create_dir_all(parent).await.map_err(failed)?;
            }
            if to.is_dir() {
                tokio::fs::remove_dir_all(&to).await.map_err(failed)?;
            }
            tokio::fs::rename(&full, &to).await.map_err(failed)?;
            Ok(json!(count))
        }
        _ => Err(Error::bad(format!("unknown operation {op}"))),
    }
}

/// A fetch made in place, its whole body read: for scripts without a reactor.
async fn fetch(db: &Arc<dyn crate::storage::Storage>, call: &Value) -> Result<Value> {
    let (mut head, mut response) = fetch_head(db, call, Some(FETCH_TIMEOUT), &[]).await?;
    let mut data = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| Error::bad(format!("fetch failed: {e}")))?
    {
        if data.len() + chunk.len() > FETCH_MAX {
            return Err(Error::bad(format!(
                "fetch failed: the response is larger than {} MB",
                FETCH_MAX / 1024 / 1024
            )));
        }
        data.extend_from_slice(&chunk);
    }
    head["body"] = json!(b64(&data));
    Ok(head)
}

/// A fetch up to its response's head; the body is left to be read.
async fn fetch_head(
    db: &Arc<dyn crate::storage::Storage>,
    call: &Value,
    timeout: Option<Duration>,
    declared: &[String],
) -> Result<(Value, reqwest::Response)> {
    let mut url = reqwest::Url::parse(call["url"].as_str().unwrap_or(""))
        .map_err(|e| Error::bad(format!("fetch: invalid URL: {e}")))?;
    let method = reqwest::Method::from_bytes(
        call["method"]
            .as_str()
            .unwrap_or("GET")
            .to_ascii_uppercase()
            .as_bytes(),
    )
    .map_err(|_| Error::bad("fetch: invalid method"))?;
    let follow = call["redirect"].as_str().unwrap_or("follow");
    let body = call["body"].as_str().map(|_| bytes(&call["body"]));
    let headers: Vec<(String, String)> = call["headers"]
        .as_array()
        .map(|list| {
            list.iter()
                .filter_map(|pair| {
                    Some((pair[0].as_str()?.to_string(), pair[1].as_str()?.to_string()))
                })
                .collect()
        })
        .unwrap_or_default();

    // Redirects are followed here rather than by the client, so each hop is
    // checked: a public URL that redirects to the metadata address is the
    // oldest way around a check made only once.
    let mut method = method;
    let mut body = body;
    let mut redirected = false;
    for _ in 0..10 {
        let pinned = allowed(db, &url, declared, call["publicOnly"].as_bool() == Some(true)).await?;
        let mut builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(10))
            .user_agent("Sluurp");
        builder = match timeout {
            Some(t) => builder.timeout(t),
            None => builder.read_timeout(FETCH_IDLE),
        };
        if let Some((host, address)) = pinned {
            builder = builder.resolve(&host, address);
        }
        let client = builder
            .build()
            .map_err(|e| Error::Other(anyhow::anyhow!("fetch: {e}")))?;
        let mut request = client.request(method.clone(), url.clone());
        for (k, v) in &headers {
            request = request.header(k, v);
        }
        if let Some(b) = &body {
            request = request.body(b.clone());
        }
        let response = request
            .send()
            .await
            .map_err(|e| Error::bad(format!("fetch failed: {e}")))?;
        let status = response.status();
        if status.is_redirection() && follow != "manual" {
            if follow == "error" {
                return Err(Error::bad("fetch failed: redirect was not allowed"));
            }
            if let Some(next) = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|l| l.to_str().ok())
            {
                url = url
                    .join(next)
                    .map_err(|e| Error::bad(format!("fetch: bad redirect: {e}")))?;
                redirected = true;
                // As browsers do: a 303, or a POST answered with 301 or 302,
                // becomes a GET without its body.
                if status == reqwest::StatusCode::SEE_OTHER
                    || (method == reqwest::Method::POST
                        && (status.as_u16() == 301 || status.as_u16() == 302))
                {
                    method = reqwest::Method::GET;
                    body = None;
                }
                continue;
            }
        }
        let headers: Vec<Value> = response
            .headers()
            .iter()
            .map(|(k, v)| json!([k.as_str(), String::from_utf8_lossy(v.as_bytes())]))
            .collect();
        let final_url = response.url().to_string();
        return Ok((
            json!({
                "status": status.as_u16(),
                "statusText": status.canonical_reason().unwrap_or(""),
                "headers": headers,
                "url": final_url,
                "redirected": redirected,
            }),
            response,
        ));
    }
    Err(Error::bad("fetch failed: too many redirects"))
}

/// A GET the server makes on its own account, under the same policy a
/// script's `fetch` is held to: public addresses only, each redirect
/// checked, a deadline, and at most `max` bytes. Answers the body, its
/// content type and the address it finally came from.
///
/// For the server's own reading of the web — a link's preview — so that it
/// cannot be pointed at the machine it runs on any more than a function can.
pub async fn get_public(
    db: &Arc<dyn crate::storage::Storage>,
    url: &str,
    max: usize,
) -> Result<(Vec<u8>, String, String)> {
    let mut url = reqwest::Url::parse(url).map_err(|e| Error::bad(format!("not a link: {e}")))?;
    for _ in 0..6 {
        let pinned = allowed(db, &url, &[], true).await?;
        let mut builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(FETCH_TIMEOUT)
            // Some sites answer a script with nothing and a browser with a
            // page; saying what this is, rather than pretending, and still
            // asking for HTML.
            .user_agent("Mozilla/5.0 (compatible; Sluurp link preview)");
        if let Some((host, address)) = pinned {
            builder = builder.resolve(&host, address);
        }
        let client = builder
            .build()
            .map_err(|e| Error::Other(anyhow::anyhow!("fetch: {e}")))?;
        let response = client
            .get(url.clone())
            .header(
                reqwest::header::ACCEPT,
                "text/html,application/xhtml+xml,image/*;q=0.8,*/*;q=0.5",
            )
            .send()
            .await
            .map_err(|e| Error::bad(format!("could not reach it: {e}")))?;
        let status = response.status();
        if status.is_redirection() {
            let next = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|l| l.to_str().ok())
                .ok_or_else(|| Error::bad("it redirects nowhere"))?;
            url = url
                .join(next)
                .map_err(|e| Error::bad(format!("a bad redirect: {e}")))?;
            continue;
        }
        if !status.is_success() {
            return Err(Error::bad(format!("it answered {status}")));
        }
        let kind = response
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let landed = response.url().to_string();
        let mut data = Vec::new();
        let mut stream = response;
        while let Some(chunk) = stream
            .chunk()
            .await
            .map_err(|e| Error::bad(format!("could not read it: {e}")))?
        {
            // Read up to the cap and stop: a page's head is at its top, and
            // the rest of a very large page is not worth the wait.
            let room = max.saturating_sub(data.len());
            data.extend_from_slice(&chunk[..chunk.len().min(room)]);
            if data.len() >= max {
                break;
            }
        }
        return Ok((data, kind, landed));
    }
    Err(Error::bad("it redirects too many times"))
}

/// The runtime scripts run on, one worker per core: a script that computes
/// for a while holds one of these, never a worker serving requests.
pub static SCRIPTS: std::sync::LazyLock<tokio::runtime::Runtime> = std::sync::LazyLock::new(|| {
    tokio::runtime::Builder::new_multi_thread()
        .thread_name("sluurp-js")
        .enable_all()
        .build()
        .expect("the script runtime starts")
});

/// Run `f` from a script's host call, where it may wait on the server's own
/// runtime: the script's worker is lent to the wait.
pub fn blocking<T>(f: impl FnOnce() -> T) -> T {
    match tokio::runtime::Handle::try_current() {
        Ok(h) if h.runtime_flavor() == tokio::runtime::RuntimeFlavor::MultiThread => tokio::task::block_in_place(f),
        _ => f(),
    }
}

type Settled = (u64, Value);

/// One script's event loop: the work it started on the server's runtime,
/// the bodies it is reading, and how long it has spent waiting.
pub struct Reactor {
    handle: tokio::runtime::Handle,
    tx: tokio::sync::mpsc::UnboundedSender<Settled>,
    next: std::sync::atomic::AtomicU64,
    tasks: std::sync::Mutex<std::collections::HashMap<u64, tokio::task::AbortHandle>>,
    bodies: Arc<std::sync::Mutex<std::collections::HashMap<u64, reqwest::Response>>>,
    started: std::time::Instant,
    waited: std::sync::Mutex<Duration>,
    budget: Duration,
    /// The script running, by its name: whose hosts its fetches are (see `may_fetch`).
    who: std::sync::OnceLock<String>,
    /// The app's folder, whose `plugins/` the script calls.
    root: std::sync::OnceLock<std::path::PathBuf>,
    /// Plugin transactions begun and not ended: `(plugin, tx)`, rolled back when the script ends.
    open: Arc<std::sync::Mutex<Vec<(String, Value)>>>,
}

impl Reactor {
    pub fn new(handle: tokio::runtime::Handle, budget: Duration) -> (Arc<Reactor>, tokio::sync::mpsc::UnboundedReceiver<Settled>) {
        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        let reactor = Reactor {
            handle,
            tx,
            next: 1.into(),
            tasks: Default::default(),
            bodies: Default::default(),
            started: std::time::Instant::now(),
            waited: Default::default(),
            budget,
            who: Default::default(),
            root: Default::default(),
            open: Default::default(),
        };
        (Arc::new(reactor), rx)
    }

    /// The script running, by its name, if it was named.
    pub fn who(&self) -> Option<String> {
        self.who.get().cloned()
    }

    /// Name the script running, for its fetches to be its own (see `may_fetch`).
    pub fn named(&self, who: &str) {
        let _ = self.who.set(who.to_string());
    }

    /// The app the script is of, for its plugins.
    pub fn rooted(&self, root: Option<&std::path::Path>) {
        if let Some(root) = root.map(std::path::Path::to_path_buf).or_else(crate::config::root) {
            let _ = self.root.set(root);
        }
    }

    fn next(&self) -> u64 {
        self.next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }

    /// Start `work`, and answer the ticket its promise waits on.
    fn start(&self, id: u64, work: impl Future<Output = Result<Value>> + Send + 'static) -> Value {
        // On Bun the script's thread waits in its host call (a worker's own thread, outside the runtime): the work is
        // done before the call returns, and its answer is the call's. A ticket would wait on a loop nobody drains.
        if crate::functions::bun::active() && tokio::runtime::Handle::try_current().is_err() {
            return match self.handle.block_on(work) {
                Ok(value) => json!({ "ok": true, "value": value }),
                Err(e) => json!({ "ok": false, "error": e.to_string() }),
            };
        }
        let tx = self.tx.clone();
        let task = self.handle.spawn(async move {
            let reply = match work.await {
                Ok(value) => json!({ "ok": true, "value": value }),
                Err(e) => json!({ "ok": false, "error": e.to_string() }),
            };
            let _ = tx.send((id, reply));
        });
        self.tasks.lock().expect("tasks").insert(id, task.abort_handle());
        json!({ "ok": true, "value": { "ticket": id } })
    }

    fn abort(&self, id: u64) {
        if let Some(task) = self.tasks.lock().expect("tasks").remove(&id) {
            task.abort();
            let _ = self.tx.send((id, json!({ "ok": false, "error": "The operation was aborted" })));
        }
        self.bodies.lock().expect("bodies").remove(&id);
    }

    /// Time the script spent in a host call: the database, WebAssembly. Not
    /// JavaScript, so not counted against its budget.
    pub fn outside(&self, spent: Duration) {
        *self.waited.lock().expect("waited") += spent;
    }

    /// Whether the script has run JavaScript for longer than its budget.
    pub fn overdue(&self) -> bool {
        let waited = *self.waited.lock().expect("waited");
        self.started.elapsed().saturating_sub(waited) > self.budget
    }

}

impl Drop for Reactor {
    fn drop(&mut self) {
        for task in self.tasks.lock().expect("tasks").values() {
            task.abort();
        }
        let left: Vec<_> = self.open.lock().expect("open").drain(..).collect();
        if let (Some(root), false) = (self.root.get().cloned(), left.is_empty()) {
            tracing::warn!("a script ended inside {} plugin transaction(s); rolling back", left.len());
            self.handle.spawn(async move {
                for (plugin, tx) in left {
                    let _ = crate::native_plugins::call_plugin(&root, &plugin, "rollback", &json!([]), Some(&tx)).await;
                }
            });
        }
    }
}

/// The formats a script may read and write: YAML, TOML, tar.
mod formats {
    use super::{b64, bytes};
    use crate::error::{Error, Result};
    use serde_json::{Map, Value, json};
    use yaml_rust2::{Yaml, YamlEmitter, YamlLoader};

    fn from_yaml(y: &Yaml) -> Value {
        match y {
            Yaml::Real(r) => r.parse::<f64>().map(|f| json!(f)).unwrap_or(Value::Null),
            Yaml::Integer(i) => json!(i),
            Yaml::String(s) => json!(s),
            Yaml::Boolean(b) => json!(b),
            Yaml::Array(a) => Value::Array(a.iter().map(from_yaml).collect()),
            Yaml::Hash(h) => Value::Object(
                h.iter()
                    .map(|(k, v)| {
                        let key = match k {
                            Yaml::String(s) => s.clone(),
                            Yaml::Integer(i) => i.to_string(),
                            Yaml::Real(r) => r.clone(),
                            Yaml::Boolean(b) => b.to_string(),
                            Yaml::Null => "null".into(),
                            other => format!("{other:?}"),
                        };
                        (key, from_yaml(v))
                    })
                    .collect(),
            ),
            _ => Value::Null,
        }
    }

    fn to_yaml(v: &Value) -> Yaml {
        match v {
            Value::Null => Yaml::Null,
            Value::Bool(b) => Yaml::Boolean(*b),
            Value::Number(n) => match n.as_i64() {
                Some(i) => Yaml::Integer(i),
                None => Yaml::Real(n.to_string()),
            },
            Value::String(s) => Yaml::String(s.clone()),
            Value::Array(a) => Yaml::Array(a.iter().map(to_yaml).collect()),
            Value::Object(o) => Yaml::Hash(
                o.iter()
                    .map(|(k, v)| (Yaml::String(k.clone()), to_yaml(v)))
                    .collect(),
            ),
        }
    }

    /// One document as its value; several, as Bun does, as a list of them.
    pub fn yaml_parse(text: &str) -> Result<Value> {
        let docs = YamlLoader::load_from_str(text).map_err(|e| Error::bad(format!("YAML: {e}")))?;
        Ok(match docs.len() {
            0 => Value::Null,
            1 => from_yaml(&docs[0]),
            _ => Value::Array(docs.iter().map(from_yaml).collect()),
        })
    }

    pub fn yaml_stringify(value: &Value) -> Result<String> {
        let mut out = String::new();
        YamlEmitter::new(&mut out)
            .dump(&to_yaml(value))
            .map_err(|e| Error::bad(format!("YAML: {e}")))?;
        let body = out.strip_prefix("---").unwrap_or(&out).trim_start();
        Ok(format!("{body}\n"))
    }

    fn from_toml(v: toml::Value) -> Value {
        match v {
            toml::Value::String(s) => json!(s),
            toml::Value::Integer(i) => json!(i),
            toml::Value::Float(f) => json!(f),
            toml::Value::Boolean(b) => json!(b),
            // As Bun gives it: the text, for `new Date(...)` where wanted.
            toml::Value::Datetime(d) => json!(d.to_string()),
            toml::Value::Array(a) => Value::Array(a.into_iter().map(from_toml).collect()),
            toml::Value::Table(t) => Value::Object(
                t.into_iter()
                    .map(|(k, v)| (k, from_toml(v)))
                    .collect::<Map<_, _>>(),
            ),
        }
    }

    pub fn toml_parse(text: &str) -> Result<Value> {
        let table: toml::Table = text.parse().map_err(|e| Error::bad(format!("TOML: {e}")))?;
        Ok(from_toml(toml::Value::Table(table)))
    }

    pub fn toml_stringify(value: &Value) -> Result<String> {
        if !value.is_object() {
            return Err(Error::bad("TOML: only a table can be written"));
        }
        toml::to_string(value).map_err(|e| Error::bad(format!("TOML: {e}")))
    }

    /// The most a script may put in, or take out of, one archive.
    const MOST: usize = 32 * 1024 * 1024;

    /// Compress or decompress a whole buffer: gzip, deflate (zlib),
    /// deflate-raw, or br (brotli).
    pub fn compress(format: &str, data: &[u8], compress: bool) -> Result<Vec<u8>> {
        use std::io::{Read, Write};
        let failed = |e: std::io::Error| Error::bad(format!("{format}: {e}"));
        let mut out = Vec::new();
        match (format, compress) {
            ("gzip", true) => {
                let mut w = flate2::write::GzEncoder::new(&mut out, flate2::Compression::default());
                w.write_all(data).map_err(failed)?;
                w.finish().map_err(failed)?;
            }
            ("gzip", false) => {
                flate2::read::MultiGzDecoder::new(data).read_to_end(&mut out).map_err(failed)?;
            }
            ("deflate", true) => {
                let mut w = flate2::write::ZlibEncoder::new(&mut out, flate2::Compression::default());
                w.write_all(data).map_err(failed)?;
                w.finish().map_err(failed)?;
            }
            ("deflate", false) => {
                flate2::read::ZlibDecoder::new(data).read_to_end(&mut out).map_err(failed)?;
            }
            ("deflate-raw", true) => {
                let mut w = flate2::write::DeflateEncoder::new(&mut out, flate2::Compression::default());
                w.write_all(data).map_err(failed)?;
                w.finish().map_err(failed)?;
            }
            ("deflate-raw", false) => {
                flate2::read::DeflateDecoder::new(data).read_to_end(&mut out).map_err(failed)?;
            }
            ("br", true) => {
                let mut w = brotli::CompressorWriter::new(&mut out, 4096, 5, 22);
                w.write_all(data).map_err(failed)?;
                w.flush().map_err(failed)?;
                drop(w);
            }
            ("br", false) => {
                brotli::Decompressor::new(data, 4096).read_to_end(&mut out).map_err(failed)?;
            }
            _ => return Err(Error::bad(format!("unsupported compression format {format:?}; use gzip, deflate, deflate-raw or br"))),
        }
        Ok(out)
    }

    pub fn tar_create(call: &Value) -> Result<Value> {
        let mut builder = tar::Builder::new(Vec::new());
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mut total = 0usize;
        for entry in call["files"].as_array().into_iter().flatten() {
            let name = entry[0].as_str().unwrap_or("").trim_start_matches('/');
            if name.is_empty() || name.split('/').any(|p| p == "..") {
                return Err(Error::bad(format!(
                    "Archive: {name:?} is not a name a file may have"
                )));
            }
            let data = bytes(&entry[1]);
            total += data.len();
            if total > MOST {
                return Err(Error::bad("Archive: more than 32 MB"));
            }
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            header.set_mtime(now);
            header.set_cksum();
            builder
                .append_data(&mut header, name, data.as_slice())
                .map_err(|e| Error::bad(format!("Archive: {e}")))?;
        }
        let tar = builder
            .into_inner()
            .map_err(|e| Error::bad(format!("Archive: {e}")))?;
        let out = if call["gzip"].as_bool().unwrap_or(false) {
            use std::io::Write;
            let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
            gz.write_all(&tar)
                .map_err(|e| Error::bad(format!("Archive: {e}")))?;
            gz.finish()
                .map_err(|e| Error::bad(format!("Archive: {e}")))?
        } else {
            tar
        };
        Ok(json!(b64(&out)))
    }

    /// Every file in a tar, gzipped or not, as `[name, bytes]`.
    pub fn tar_read(data: &[u8]) -> Result<Value> {
        use std::io::Read;
        let reader: Box<dyn Read> = if data.starts_with(&[0x1f, 0x8b]) {
            Box::new(flate2::read::GzDecoder::new(data))
        } else {
            Box::new(data)
        };
        let mut archive = tar::Archive::new(reader);
        let mut out = Vec::new();
        let mut total = 0usize;
        for entry in archive
            .entries()
            .map_err(|e| Error::bad(format!("Archive: {e}")))?
        {
            let mut entry = entry.map_err(|e| Error::bad(format!("Archive: {e}")))?;
            if !entry.header().entry_type().is_file() {
                continue;
            }
            let name = entry
                .path()
                .map_err(|e| Error::bad(format!("Archive: {e}")))?
                .to_string_lossy()
                .to_string();
            let mut buf = Vec::new();
            // Read no further than the limit allows: a small archive may
            // unpack into a very large one.
            (&mut entry)
                .take((MOST - total + 1) as u64)
                .read_to_end(&mut buf)
                .map_err(|e| Error::bad(format!("Archive: {e}")))?;
            total += buf.len();
            if total > MOST {
                return Err(Error::bad("Archive: unpacks to more than 32 MB"));
            }
            out.push(json!([name, b64(&buf)]));
        }
        Ok(Value::Array(out))
    }
}

/// The standard globals, in JavaScript, ahead of every script.
pub const PRELUDE: &str = include_str!("webapi.js");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outbound_rules_read_as_adguard_writes_them() {
        let rules = "! comment
# also
||ads.example.com^
@@||api.stripe.com^
@@hooks.slack.com
@@*.internal
/^track[0-9]+\\./
@@||mail.example.com^$script=newsletter|digest
||evil.com^$important
@@||evil.com^";
        assert_eq!(verdict(rules, "f", "ads.example.com"), Some(false));
        assert_eq!(verdict(rules, "f", "x.ads.example.com"), Some(false));
        assert_eq!(verdict(rules, "f", "api.stripe.com"), Some(true));
        assert_eq!(verdict(rules, "f", "eu.api.stripe.com"), Some(true));
        assert_eq!(verdict(rules, "f", "hooks.slack.com"), Some(true));
        assert_eq!(verdict(rules, "f", "x.hooks.slack.com"), None);
        assert_eq!(verdict(rules, "f", "db.internal"), Some(true));
        assert_eq!(verdict(rules, "f", "track12.example.net"), Some(false));
        assert_eq!(verdict(rules, "newsletter", "mail.example.com"), Some(true));
        assert_eq!(verdict(rules, "other", "mail.example.com"), None);
        assert_eq!(verdict(rules, "f", "evil.com"), Some(false));
        assert_eq!(verdict(rules, "f", "nothing.org"), None);
        assert_eq!(edit_rules("! a
||x.com^", &["@@||y.com^".into()], &["||x.com^".into()]), "! a
@@||y.com^");
    }

    #[test]
    fn allowed_hosts_are_named_or_under_a_domain() {
        assert!(names("localhost", "localhost"));
        assert!(names(" DB.internal ", "db.internal"));
        assert!(names("*.internal", "db.internal"));
        assert!(names("*.internal", "a.b.internal"));
        assert!(!names("*.internal", "internal"));
        assert!(!names("*.internal", "evilinternal"));
        assert!(!names("", "localhost"));
        assert!(!names("db.internal", "db.internal.example.com"));
    }

    #[test]
    fn hmac_matches_the_rfc() {
        // RFC 4231, test case 2.
        let mac = hmac("SHA-256", b"Jefe", b"what do ya want for nothing?").unwrap();
        assert_eq!(
            data_encoding::HEXLOWER.encode(&mac),
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        let mac = hmac("SHA-1", b"Jefe", b"what do ya want for nothing?").unwrap();
        assert_eq!(
            data_encoding::HEXLOWER.encode(&mac),
            "effcdf6ae5eb2fa2d27416d5f184df9c259a7c79"
        );
    }

    #[test]
    fn private_addresses_are_not_public() {
        for ip in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.0.1",
            "169.254.169.254",
            "100.64.0.1",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
        ] {
            assert!(!public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["1.1.1.1", "8.8.8.8", "2606:4700::1111"] {
            assert!(public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[tokio::test]
    async fn an_untrusted_address_reaches_public_ones_only() {
        let db: Arc<dyn crate::storage::Storage> = Arc::new(crate::storage::sqlite::SqliteStore::open_in_memory(crate::sys::Sys::production()).unwrap());
        db.sql_script("CREATE TABLE IF NOT EXISTS __settings (key TEXT PRIMARY KEY, value TEXT)").await.ok();
        db.put_setting(ALLOW_SETTING, "127.0.0.1").await.unwrap();
        let local = reqwest::Url::parse("http://127.0.0.1:9/").unwrap();
        // The server's own code may, as it is trusted; a link somebody gave may not, listed or not.
        assert!(allowed(&db, &local, &[], false).await.is_ok());
        assert!(allowed(&db, &local, &["127.0.0.1".into()], true).await.is_err());
        let public = reqwest::Url::parse("http://1.1.1.1/").unwrap();
        assert!(allowed(&db, &public, &[], true).await.is_ok());
    }
}

#[cfg(test)]
mod scripts {
    use crate::auth::Auth;
    use crate::functions::{Invocation, invoke};
    use std::sync::Arc;

    fn memory_db() -> Arc<dyn crate::storage::Storage> {
        Arc::new(crate::storage::sqlite::SqliteStore::open_in_memory(crate::sys::Sys::production()).unwrap())
    }

    async fn call(source: &str) -> crate::error::Result<serde_json::Value> {
        call_with(memory_db(), source).await
    }

    async fn call_with(db: Arc<dyn crate::storage::Storage>, source: &str) -> crate::error::Result<serde_json::Value> {
        use crate::auth::Auth;
        use crate::functions::{Invocation, invoke};
        invoke(
            db,
            source.to_string(),
            Invocation {
                params: None,
                path: None,
                ip: None,
                app_root: None,
                http: None,
                headers: None,
                name: "loop".into(),
                method: "GET".into(),
                query: serde_json::json!({}),
                body: serde_json::Value::Null,
                auth: Auth::superuser(),
                project: "default".into(),
                mail: None,
            },
        )
        .await
        .map(|o| o.body)
    }

    /// What one call costs: `cargo test --release --lib cost_of_a_call -- --ignored --nocapture`.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "a measurement"]
    async fn cost_of_a_call() {
        call("export default () => 1").await.unwrap();
        let from = std::time::Instant::now();
        for _ in 0..500 {
            call("export default () => ({ hello: 'world' })").await.unwrap();
        }
        eprintln!("a call, with a new database each: {:?}", from.elapsed() / 500);
        let db = memory_db();
        call_with(db.clone(), "export default () => 1").await.unwrap();
        let from = std::time::Instant::now();
        for _ in 0..500 {
            call_with(db.clone(), "export default () => ({ hello: 'world' })").await.unwrap();
        }
        eprintln!("a call: {:?}", from.elapsed() / 500);
    }

    /// Files kept by server code: written, read, listed, moved and removed.
    #[tokio::test(flavor = "multi_thread")]
    async fn server_code_keeps_files() {
        let db = memory_db();
        db.migrate().await.unwrap();
        let out = call_with(
            db,
            r#"export default async () => {
  const f = Sluurp.files;
  await f.write("/reports/2026/q1.json", JSON.stringify({ total: 3 }));
  await f.write("reports/2026/q2.txt", "second");
  await f.write("notes.bin", new Uint8Array([1, 2, 3]));
  const listed = (await f.list("reports")).map((e) => e.path);
  const q1 = await f.json("reports/2026/q1.json");
  const bin = [...(await f.read("notes.bin"))];
  const moved = await f.rename("reports/2026", "archive");
  const after = (await f.list()).map((e) => e.path);
  const gone = await f.remove("archive");
  const climbed = await f.read("../x").then(() => "read", (e) => e.message);
  return { listed, q1, bin, moved, after, gone, missing: await f.text("archive/q1.json"), size: (await f.stat("notes.bin")).size, climbed };
}"#,
        )
        .await
        .unwrap();
        assert_eq!(out["listed"], serde_json::json!(["reports/2026/q1.json", "reports/2026/q2.txt"]));
        assert_eq!(out["q1"]["total"], 3);
        assert_eq!(out["bin"], serde_json::json!([1, 2, 3]));
        assert_eq!(out["moved"], 2);
        assert_eq!(out["after"], serde_json::json!(["archive/q1.json", "archive/q2.txt", "notes.bin"]));
        assert_eq!(out["gone"], 2);
        assert_eq!(out["missing"], serde_json::Value::Null);
        assert_eq!(out["size"], 3);
        assert!(out["climbed"].as_str().unwrap().contains("climbs out"), "{out}");
    }

    /// The standard library Deno's `@std` and Bun's globals have.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_standard_library() {
        let out = call(
            r#"export default async () => {
  const { encoding: e, CSV } = Sluurp;
  const text = "héllo, world ".repeat(50);
  const round = {};
  for (const f of ["gzip", "deflate", "deflate-raw", "br"]) {
    const packed = await Sluurp.compress(text, f);
    round[f] = new TextDecoder().decode(await Sluurp.decompress(packed, f)) === text && packed.length < 100;
  }
  const streamed = await new Response(new Response(text).body.pipeThrough(new CompressionStream("gzip")).pipeThrough(new DecompressionStream("gzip"))).text();
  const hash = await Sluurp.password.hash("secret");
  const csv = 'name,note\r\nAna,"says ""hi"", twice"\r\nBo,"two\nlines"\r\n';
  return {
    round,
    streamed: streamed === text,
    password: [await Sluurp.password.verify("secret", hash), await Sluurp.password.verify("wrong", hash), hash.startsWith("$argon2")],
    hex: e.hex.encode("hi"),
    unhex: new TextDecoder().decode(e.hex.decode("6869")),
    b32: e.base32.encode("foobar"),
    unb32: new TextDecoder().decode(e.base32.decode("MZXW6YTBOI======")),
    b64url: e.base64url.encode(new Uint8Array([251, 255])),
    unb64url: [...e.base64url.decode("-_8")],
    csv: CSV.parse(csv, { header: true }),
    again: CSV.stringify(CSV.parse(csv, { header: true })) === csv,
  };
}"#,
        )
        .await
        .unwrap();
        assert_eq!(out["round"], serde_json::json!({ "gzip": true, "deflate": true, "deflate-raw": true, "br": true }), "{out}");
        assert_eq!(out["streamed"], true);
        assert_eq!(out["password"], serde_json::json!([true, false, true]));
        assert_eq!(out["hex"], "6869");
        assert_eq!(out["unhex"], "hi");
        assert_eq!(out["b32"], "MZXW6YTBOI======");
        assert_eq!(out["unb32"], "foobar");
        assert_eq!(out["b64url"], "-_8");
        assert_eq!(out["unb64url"], serde_json::json!([251, 255]));
        assert_eq!(out["csv"], serde_json::json!([{ "name": "Ana", "note": "says \"hi\", twice" }, { "name": "Bo", "note": "two\nlines" }]));
        assert_eq!(out["again"], true);
    }

    /// `crypto.subtle` beyond HMAC, against the RFCs' own vectors.
    #[tokio::test(flavor = "multi_thread")]
    async fn crypto_subtle() {
        let out = call(
            r#"export default async () => {
  const s = crypto.subtle;
  const hex = (b) => Sluurp.encoding.hex.encode(new Uint8Array(b));
  const unhex = (t) => Sluurp.encoding.hex.decode(t);
  const text = new TextEncoder().encode("attack at dawn");

  const aes = await s.generateKey({ name: "AES-GCM", length: 256 }, true, ["encrypt", "decrypt"]);
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const sealed = await s.encrypt({ name: "AES-GCM", iv }, aes, text);
  const opened = new TextDecoder().decode(await s.decrypt({ name: "AES-GCM", iv }, aes, sealed));
  const bad = new Uint8Array(sealed); bad[0] ^= 1;
  const tampered = await s.decrypt({ name: "AES-GCM", iv }, aes, bad).then(() => "opened", (e) => e.name);

  const ec = await s.generateKey({ name: "ECDSA", namedCurve: "P-256" }, true, ["sign", "verify"]);
  const sig = await s.sign({ name: "ECDSA", hash: "SHA-256" }, ec.privateKey, text);
  const spki = await s.exportKey("spki", ec.publicKey);
  const back = await s.importKey("spki", spki, { name: "ECDSA", namedCurve: "P-256" }, true, ["verify"]);
  const jwk = await s.exportKey("jwk", ec.privateKey);
  const fromJwk = await s.importKey("jwk", jwk, { name: "ECDSA", namedCurve: "P-256" }, true, ["sign"]);
  const pkcs8 = await s.importKey("pkcs8", await s.exportKey("pkcs8", ec.privateKey), { name: "ECDSA", namedCurve: "P-256" }, false, ["sign"]);
  const sig2 = await s.sign({ name: "ECDSA", hash: "SHA-256" }, fromJwk, text);
  const sig3 = await s.sign({ name: "ECDSA", hash: "SHA-256" }, pkcs8, text);

  const b64u = (t) => Sluurp.encoding.base64url.encode(unhex(t));
  const ed = await s.importKey("jwk", { kty: "OKP", crv: "Ed25519", d: b64u("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60"), x: b64u("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a") }, "Ed25519", true, ["sign"]);
  const edSig = hex(await s.sign("Ed25519", ed, new Uint8Array(0)));
  const edPublic = await s.importKey("raw", unhex("d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a"), "Ed25519", true, ["verify"]);

  const pw = await s.importKey("raw", new TextEncoder().encode("password"), "PBKDF2", false, ["deriveBits", "deriveKey"]);
  const pbkdf2 = hex(await s.deriveBits({ name: "PBKDF2", hash: "SHA-256", salt: new TextEncoder().encode("salt"), iterations: 1 }, pw, 256));
  const ikm = await s.importKey("raw", unhex("0b".repeat(22)), "HKDF", false, ["deriveBits"]);
  const hkdf = hex(await s.deriveBits({ name: "HKDF", hash: "SHA-256", salt: unhex("000102030405060708090a0b0c"), info: unhex("f0f1f2f3f4f5f6f7f8f9") }, ikm, 336));
  const derived = await s.deriveKey({ name: "PBKDF2", hash: "SHA-256", salt: new Uint8Array(16), iterations: 1000 }, pw, { name: "AES-GCM", length: 256 }, false, ["encrypt"]);

  return {
    opened, tampered, sealedLength: sealed.byteLength,
    ec: [await s.verify({ name: "ECDSA", hash: "SHA-256" }, back, sig, text), await s.verify({ name: "ECDSA", hash: "SHA-256" }, ec.publicKey, sig2, text), await s.verify({ name: "ECDSA", hash: "SHA-256" }, ec.publicKey, sig3, text), await s.verify({ name: "ECDSA", hash: "SHA-256" }, back, sig, new Uint8Array(1))],
    jwkShape: [jwk.kty, jwk.crv, typeof jwk.d, typeof jwk.x],
    edSig, edOk: await s.verify("Ed25519", edPublic, unhex(edSig), new Uint8Array(0)),
    pbkdf2, hkdf, derived: [derived.algorithm.name, derived.algorithm.length],
    rsa: await s.generateKey({ name: "RSA-PSS", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: "SHA-256" }, true, ["sign"]).then(() => "made", (e) => e.name),
  };
}"#,
        )
        .await
        .unwrap();
        assert_eq!(out["opened"], "attack at dawn", "{out}");
        assert_eq!(out["tampered"], "OperationError");
        assert_eq!(out["sealedLength"], 14 + 16);
        assert_eq!(out["ec"], serde_json::json!([true, true, true, false]));
        assert_eq!(out["jwkShape"], serde_json::json!(["EC", "P-256", "string", "string"]));
        assert_eq!(out["edSig"], "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e065224901555fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b");
        assert_eq!(out["edOk"], true);
        assert_eq!(out["pbkdf2"], "120fb6cffcf8b32c43e7225256c4f837a86548c92ccc35480805987cb70be17b");
        assert_eq!(out["hkdf"], "3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865");
        assert_eq!(out["derived"], serde_json::json!(["AES-GCM", 256]));
        assert_eq!(out["rsa"], "made");
    }

    /// RSA keys made elsewhere: imported, signing with both schemes, and
    /// their public half out as SPKI and JWK and back in.
    #[tokio::test(flavor = "multi_thread")]
    async fn crypto_subtle_rsa() {
        let out = call(&format!(
            r#"export default async () => {{
  const s = crypto.subtle;
  const der = Sluurp.encoding.base64.decode("MIIEvgIBADANBgkqhkiG9w0BAQEFAASCBKgwggSkAgEAAoIBAQDnfYgNxUbNFcXhEr3lPACxyuOQdhwbF4EbQeWT8bguGdCes114LxI7j4ezQAQvPERvPc7YQr8Dsg6bw4mkfvj3lRzcCX9+vQZSoJzBlWT4Q1A+TF8qfInionxS232ivkqB486s6HFdPaKzbhtFTWcIJgUZJFJbKX3od4r5oC6wbWYHBIFUN3iSc9d9M5DF+xIwB36pvzZ90Hv87n/HVUKFAvrAY+e4aaAkMirZ+4zXqUSWHHXPWhPQPEhXsEPAGMXsz7VwNvrBz+6eOMupflSedfkim0/eayOWzi3ABYl7/xQhCRXOegcKUrLuVVSqmUf8wZ0l+UJ2+D0QHg4W/uX9AgMBAAECggEAFPF/QemvfGYEI1cP/aGWWX+G456/77aKbHYjiGVF2cvlmzoUkodFscRMTWwVBNYBxgO0R04QnIu7NR31gb+oFDQ2KnUkhwmgfRDBZeU3f5uNcrlzobMnQW0cbN2lSfhH4uUCoZOdEAe/xNaJGpXEZNEVxH7MAanpFYNdPDThDH6JM2jc6NR0oEygHgL0EuppSzKfD06Dc7QmEm4N2pLgkgwFf7Uj4yiALFePXaAYEicxE/Kbp10fVps0dVd3kE2rCjza9lIodPhk5IHb/3Wa5ukXJakFopQnBGx0HHbRXcOMZ/CMT2rrYO60d3KR7C36hlebeOSION9pFwdZvRK5MQKBgQD/U9sKH27hPgGe+WKB80qXFpqRFWsDgNzs9JQz+wNDryvY54ISq9O9XwUeruW5zGyNp0j/THODivc4GSjKqxKTLq15SZE2BFSWYhR7N/kR5UkYCG5+vHCrXv7M3hlRgjTXNM99iJoXmxm1eaNsEz9Ik9ltLqxPqRJebKCMRO9m7QKBgQDoGZrERwU2OjH6ksYkO6lAK6N4MsfmK0ONMbsz4k7yASyQduZGdYStP/UzlGzTbr76Cyx3Jj6JSa7BRhPPJDDD9/CYhJfEf0WeSrlxcsdsNu+Wu2AWEb4glufu5CY7jkk16wHa2fq2i8Tcw+N4G4cWAl6doeuXyHZ9EyU5AgUJUQKBgQDkB14eQkhifWAxPIRPjprVKOjOHhS+wj2Mmjop2knmDvHX+5pdVnv6KnyGFKkyMHHaaMZ2yy53EosL3NxjdDlYnV1sbtlzJpbs35dvHGQjKWUIQ697HIx7YJGrIcf21ZSfhpiwgmksH+br/kCHawEfrnuGWSKm2lZ/YgBYhdBRWQKBgAVLaDtn/1dwVmmH5Zs3/TFojW8VgXffrsfOxZ12YSSmIDUfcTtUPPWSyu4lSaI9GYAstxP0vGJ3WtQv3A3SnoYp5sQj6i5iVN06iSZsXt46FpcSqSt3tiWaK6pIbBLZuRPQy5cJd+2oHJKIqWy4/AjlfvELm4s32HQb9rJpOGIxAoGBAOLgZPKzWssOwdYkSDHo8uAVyIeOwQ6MxLgtLwAUjgg7TK/GjBgxrZLdm8NTW/CYcU2D/zy+nl2pAiEf7//XfZOAwVFLA0p0uDIMWrLDMulGTg4IPUTR0N+CGArt8ebcuTnDwG6tQif/sdFY7tMoho0ZlrpFEfAi4ose+PLTtm/q");
  const text = new TextEncoder().encode("signed");
  const results = [];
  for (const name of ["RSASSA-PKCS1-v1_5", "RSA-PSS"]) {{
    const alg = {{ name, hash: "SHA-256" }};
    const priv = await s.importKey("pkcs8", der, alg, true, ["sign"]);
    const sig = await s.sign({{ name, saltLength: 32 }}, priv, text);
    const jwk = await s.exportKey("jwk", priv);
    const pub = await s.importKey("jwk", {{ kty: "RSA", n: jwk.n, e: jwk.e }}, alg, true, ["verify"]);
    const spki = await s.importKey("spki", await s.exportKey("spki", pub), alg, true, ["verify"]);
    const again = await s.importKey("jwk", jwk, alg, false, ["sign"]);
    const sig2 = await s.sign({{ name, saltLength: 32 }}, again, text);
    results.push(await s.verify({{ name, saltLength: 32 }}, pub, sig, text), await s.verify({{ name, saltLength: 32 }}, spki, sig2, text), await s.verify({{ name, saltLength: 32 }}, spki, sig, new Uint8Array(2)), sig.byteLength);
  }}
  return results;
}}"#
        ))
        .await
        .unwrap();
        assert_eq!(out, serde_json::json!([true, true, false, 256, true, true, false, 256]));
    }

    /// `Sluurp.disk`: the same calls on real files, in the app's folder only.
    #[tokio::test(flavor = "multi_thread")]
    async fn server_code_keeps_files_on_disk() {
        let root = std::env::temp_dir().join(format!("sluurp-disk-test-{}", std::process::id()));
        crate::webapi::set_disk_root(root.clone());
        let out = call(
            r#"export default async () => {
  const d = Sluurp.disk;
  const { text } = d;
  await d.write("/big/one.txt", "first");
  await d.write("big/two.bin", new Uint8Array([1, 2, 3]));
  const listed = (await d.list("big")).map((e) => e.path);
  const moved = await d.rename("big", "moved");
  const after = (await d.list()).map((e) => e.path);
  const read = await text("moved/one.txt");
  const size = (await d.stat("moved/two.bin")).size;
  const climbed = await d.read("../../etc/passwd").then(() => "read", (e) => e.message);
  const gone = await d.remove("moved");
  return { listed, moved, after, read, size, climbed, gone, left: await d.list() };
}"#,
        )
        .await
        .unwrap();
        assert_eq!(out["listed"], serde_json::json!(["big/one.txt", "big/two.bin"]), "{out}");
        assert_eq!(out["moved"], 2);
        assert_eq!(out["after"], serde_json::json!(["moved/one.txt", "moved/two.bin"]));
        assert_eq!(out["read"], "first");
        assert_eq!(out["size"], 3);
        assert!(out["climbed"].as_str().unwrap().contains("climbs out"), "{out}");
        assert_eq!(out["gone"], 2);
        assert_eq!(out["left"], serde_json::json!([]));
        assert!(root.join("default").is_dir(), "a folder per project");
        let _ = std::fs::remove_dir_all(root);
    }

    /// The rest of `crypto.subtle`: AES-CBC and AES-CTR against NIST SP
    /// 800-38A, X25519 against RFC 7748, ECDH both ways, RSA-OAEP with a key
    /// made here.
    #[tokio::test(flavor = "multi_thread")]
    async fn crypto_subtle_ciphers_and_agreement() {
        let out = call(
            r#"export default async () => {
  const s = crypto.subtle;
  const hex = (b) => Sluurp.encoding.hex.encode(new Uint8Array(b));
  const unhex = (t) => Sluurp.encoding.hex.decode(t);
  const b64u = (t) => Sluurp.encoding.base64url.encode(unhex(t));
  const block = unhex("6bc1bee22e409f96e93d7e117393172a");

  const cbcKey = await s.importKey("raw", unhex("2b7e151628aed2a6abf7158809cf4f3c"), "AES-CBC", true, ["encrypt", "decrypt"]);
  const iv = unhex("000102030405060708090a0b0c0d0e0f");
  const cbc = await s.encrypt({ name: "AES-CBC", iv }, cbcKey, block);
  const cbcBack = hex(await s.decrypt({ name: "AES-CBC", iv }, cbcKey, cbc));

  const ctrKey = await s.importKey("raw", unhex("2b7e151628aed2a6abf7158809cf4f3c"), "AES-CTR", false, ["encrypt"]);
  const counter = unhex("f0f1f2f3f4f5f6f7f8f9fafbfcfdfeff");
  const ctr = hex(await s.encrypt({ name: "AES-CTR", counter, length: 64 }, ctrKey, block));

  const alice = await s.importKey("jwk", { kty: "OKP", crv: "X25519", d: b64u("77076d0a7318a57d3c16c17251b26645df4c2f87ebc0992ab177fba51db92c2a"), x: b64u("8520f0098930a754748b7ddcb43ef75a0dbf3a0d26381af4eba4a98eaa9b4e6a") }, "X25519", false, ["deriveBits"]);
  const bob = await s.importKey("raw", unhex("de9edb7d7b7dc1b4d35b61c2ece435373f8343c85b78674dadfc7e146f882b4f"), "X25519", true, []);
  const x25519 = hex(await s.deriveBits({ name: "X25519", public: bob }, alice, 256));

  const ecdh = [];
  for (const namedCurve of ["P-256", "P-384"]) {
    const a = await s.generateKey({ name: "ECDH", namedCurve }, true, ["deriveBits"]);
    const b = await s.generateKey({ name: "ECDH", namedCurve }, true, ["deriveBits"]);
    const one = hex(await s.deriveBits({ name: "ECDH", public: b.publicKey }, a.privateKey, null));
    const two = hex(await s.deriveBits({ name: "ECDH", public: a.publicKey }, b.privateKey, null));
    ecdh.push(one === two && one.length === (namedCurve === "P-256" ? 64 : 96));
  }
  const pair = await s.generateKey({ name: "X25519" }, true, ["deriveKey"]);
  const derived = await s.deriveKey({ name: "X25519", public: bob }, pair.privateKey, { name: "AES-GCM", length: 256 }, false, ["encrypt"]);

  const rsa = await s.generateKey({ name: "RSA-OAEP", modulusLength: 2048, publicExponent: new Uint8Array([1, 0, 1]), hash: "SHA-256" }, true, ["encrypt", "decrypt"]);
  const label = new TextEncoder().encode("orders");
  const sealed = await s.encrypt({ name: "RSA-OAEP", label }, rsa.publicKey, new TextEncoder().encode("secret"));
  const opened = new TextDecoder().decode(await s.decrypt({ name: "RSA-OAEP", label }, rsa.privateKey, sealed));
  const spki = await s.exportKey("spki", rsa.publicKey);
  const again = await s.importKey("spki", spki, { name: "RSA-OAEP", hash: "SHA-256" }, true, ["encrypt"]);
  const sealed2 = await s.encrypt({ name: "RSA-OAEP", label }, again, new TextEncoder().encode("twice"));
  const opened2 = new TextDecoder().decode(await s.decrypt({ name: "RSA-OAEP", label }, rsa.privateKey, sealed2));

  return { cbc: hex(cbc), cbcBack, ctr, x25519, ecdh, derived: derived.algorithm, opened, opened2, rsaSize: sealed.byteLength };
}"#,
        )
        .await
        .unwrap();
        assert!(out["cbc"].as_str().unwrap().starts_with("7649abac8119b246cee98e9b12e9197d"), "{out}");
        assert_eq!(out["cbcBack"], "6bc1bee22e409f96e93d7e117393172a");
        assert_eq!(out["ctr"], "874d6191b620e3261bef6864990db6ce");
        assert_eq!(out["x25519"], "4a5d9d5ba4ce2de1728e3bf480350f25e07e21c947d19e3376f09b3c1e161742");
        assert_eq!(out["ecdh"], serde_json::json!([true, true]));
        assert_eq!(out["derived"], serde_json::json!({ "name": "AES-GCM", "length": 256 }));
        assert_eq!(out["opened"], "secret");
        assert_eq!(out["opened2"], "twice");
        assert_eq!(out["rsaSize"], 256);
    }

    /// WebAssembly: an export called with numbers, a WASI program given stdin
    /// and read from stdout, and a loop that never ends stopped.
    #[tokio::test(flavor = "multi_thread")]
    async fn webassembly_runs() {
        let out = call(
            r#"export default async () => {
  const math = await Sluurp.wasm.compile(`(module
    (func $fib (export "fib") (param $n i32) (result i32)
      (if (result i32) (i32.lt_s (local.get $n) (i32.const 2))
        (then (local.get $n))
        (else (i32.add (call $fib (i32.sub (local.get $n) (i32.const 1))) (call $fib (i32.sub (local.get $n) (i32.const 2)))))))
    (func (export "half") (param f64) (result f64) (f64.div (local.get 0) (f64.const 2))))`);
  const echo = await Sluurp.wasm.compile(`(module
    (import "wasi_snapshot_preview1" "fd_read" (func $read (param i32 i32 i32 i32) (result i32)))
    (import "wasi_snapshot_preview1" "fd_write" (func $write (param i32 i32 i32 i32) (result i32)))
    (import "wasi_snapshot_preview1" "proc_exit" (func $exit (param i32)))
    (memory (export "memory") 1)
    (func (export "_start")
      (i32.store (i32.const 0) (i32.const 100))
      (i32.store (i32.const 4) (i32.const 64))
      (drop (call $read (i32.const 0) (i32.const 0) (i32.const 1) (i32.const 8)))
      (i32.store (i32.const 4) (i32.load (i32.const 8)))
      (drop (call $write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 12)))
      (call $exit (i32.const 7))))`);
  return {
    fib: await math.call("fib", 25),
    half: await math.call("half", 5),
    exports: math.exports,
    // The same bytes compiled again: the same module, not another.
    same: (await Sluurp.wasm.compile(`(module (func (export "one") (result i32) i32.const 1))`)).id === (await Sluurp.wasm.compile(`(module (func (export "one") (result i32) i32.const 1))`)).id,
    echo: await echo.run({ stdin: "hello wasm" }),
    wasi: echo.wasi,
  };
}"#,
        )
        .await
        .unwrap();
        assert_eq!(out["fib"], 75025, "{out}");
        assert_eq!(out["half"], 2.5);
        assert_eq!(out["exports"], serde_json::json!(["fib", "half"]));
        assert_eq!(out["same"], true);
        assert_eq!(out["echo"]["stdout"], "hello wasm");
        assert_eq!(out["echo"]["code"], 7);
        assert_eq!(out["wasi"], true);
    }

    /// Waiting is not computing: a function may wait past the deadline.
    #[tokio::test(flavor = "multi_thread")]
    async fn waiting_does_not_count() {
        let out = call("export default async () => { await new Promise((r) => setTimeout(r, 5500)); return { waited: true }; }")
            .await
            .unwrap();
        assert_eq!(out["waited"], true);
    }

    /// Computing does: a loop that never ends is stopped.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_busy_loop_is_stopped() {
        let e = call("export default async () => { await null; for (;;) {} }").await.unwrap_err();
        assert!(e.to_string().contains("computed for more than"), "{e}");
    }

    /// Many functions waiting at once hold no thread each.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn many_wait_side_by_side() {
        let from = std::time::Instant::now();
        let calls = (0..2000).map(|_| call("export default async () => { await new Promise((r) => setTimeout(r, 300)); return 1; }"));
        let outs = futures::future::join_all(calls).await;
        assert!(outs.iter().all(|o| o.is_ok()), "{:?}", outs.iter().find(|o| o.is_err()));
        assert!(from.elapsed() < std::time::Duration::from_secs(20), "{:?}", from.elapsed());
    }

    /// Fetches run side by side, and a body is read as it arrives.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore = "reaches the internet"]
    async fn fetches_run_side_by_side_and_stream() {
        let out = call(
            r#"export default async () => {
  const [a, b, c] = await Promise.all([1, 2, 3].map(() => fetch("https://example.com/")));
  let bytes = 0;
  for await (const chunk of a.body) bytes += chunk.length;
  const reader = b.body.getReader();
  const first = await reader.read();
  const controller = new AbortController();
  const aborted = fetch("https://example.com/", { signal: controller.signal }).then(() => "no", (e) => e.name);
  controller.abort();
  return { bytes, first: first.value.length > 0, text: (await c.text()).includes("Example"), aborted: await aborted };
}"#,
        )
        .await
        .unwrap();
        assert!(out["bytes"].as_u64().unwrap() > 100, "{out}");
        assert_eq!(out["first"], true);
        assert_eq!(out["text"], true);
        assert_eq!(out["aborted"], "AbortError");
    }

    /// A function using the globals Deno, Bun and Node have, run in QuickJS.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_standard_globals_are_there() {
        let db: Arc<dyn crate::storage::Storage> = Arc::new(
            crate::storage::sqlite::SqliteStore::open_in_memory(crate::sys::Sys::production())
                .unwrap(),
        );
        let source = r#"
export default async function () {
  const url = new URL("../b/c?x=1&y=two#h", "https://example.com/a/z");
  url.searchParams.append("z", "a b");
  const bytes = new TextEncoder().encode("héllo 🌍");
  const key = await crypto.subtle.importKey("raw", new TextEncoder().encode("Jefe"), { name: "HMAC", hash: "SHA-256" }, false, ["sign"]);
  const mac = new Uint8Array(await crypto.subtle.sign("HMAC", key, new TextEncoder().encode("what do ya want for nothing?")));
  const digest = new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode("abc")));
  const hex = (b) => [...b].map((x) => x.toString(16).padStart(2, "0")).join("");
  const waited = await new Promise((resolve) => setTimeout(() => resolve("later"), 30));
  const response = Response.json({ ok: true }, { status: 201 });
  const headers = new Headers({ "Content-Type": "text/plain" });
  const blocked = await fetch("http://127.0.0.1:9/").then(() => "fetched", (e) => `${e.name}: ${e.message}: ${e.cause?.message}`);
  const controller = new AbortController();
  controller.abort();
  console.log("hello from a function", { n: 1 });
  return {
    href: url.href,
    decoded: new TextDecoder().decode(bytes),
    length: bytes.length,
    b64: btoa("hi there"),
    back: atob("aGkgdGhlcmU="),
    uuid: /^[0-9a-f]{8}-[0-9a-f]{4}-4[0-9a-f]{3}-[89ab][0-9a-f]{3}-[0-9a-f]{12}$/.test(crypto.randomUUID()),
    mac: hex(mac),
    digest: hex(digest),
    waited,
    code: response.status,
    parsed: await response.json(),
    type: headers.get("content-type"),
    clone: structuredClone(new Map([[1, new Date(0)]])).get(1).getTime(),
    blocked,
    aborted: controller.signal.aborted && controller.signal.reason.name,
  };
}
"#;
        let out = invoke(
            db,
            source.to_string(),
            Invocation {
                params: None,
                path: None,
                ip: None,
                app_root: None,
                http: None,
                headers: None,
                name: "web".into(),
                method: "GET".into(),
                query: serde_json::json!({}),
                body: serde_json::Value::Null,
                auth: Auth::superuser(),
                project: "default".into(),
                mail: None,
            },
        )
        .await
        .unwrap();
        let v = out.body;
        assert_eq!(
            v["href"], "https://example.com/b/c?x=1&y=two&z=a+b#h",
            "{v}"
        );
        assert_eq!(v["decoded"], "héllo 🌍");
        assert_eq!(v["length"], 11);
        assert_eq!(v["b64"], "aGkgdGhlcmU=");
        assert_eq!(v["back"], "hi there");
        assert_eq!(v["uuid"], true);
        assert_eq!(
            v["mac"],
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
        assert_eq!(
            v["digest"],
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(v["waited"], "later");
        assert_eq!(v["code"], 201);
        assert_eq!(v["parsed"]["ok"], true);
        assert_eq!(v["type"], "text/plain");
        assert_eq!(v["clone"], 0);
        assert!(
            v["blocked"]
                .as_str()
                .unwrap()
                .starts_with("TypeError"),
            "{v}"
        );
        assert_eq!(v["aborted"], "AbortError");
    }

    /// Sluurp's own: YAML, TOML, JSON5, JSONL, CSRF and tar, round trips.
    #[tokio::test(flavor = "multi_thread")]
    async fn formats_tokens_and_archives() {
        let db: Arc<dyn crate::storage::Storage> = Arc::new(
            crate::storage::sqlite::SqliteStore::open_in_memory(crate::sys::Sys::production())
                .unwrap(),
        );
        let source = r#"
export default async function () {
  const { YAML, TOML, JSON5, JSONL, NDJSON, CSRF, Archive } = Sluurp;
  const yaml = YAML.parse("name: Springfield\nclasses:\n  - 4A\n  - 4B\nopen: true\nsize: 2.5\n");
  const back = YAML.parse(YAML.stringify(yaml));
  const toml = TOML.parse('title = "Trip"\n[when]\nday = 1979-05-27\ncount = 3\n');
  const json5 = JSON5.parse("{ unquoted: 'single', trailing: [1, 2,], /* comment */ hex: 0x10 }");
  const lines = JSONL.parse('{"a":1}\n\n{"a":2}\n');
  const token = CSRF.generate("s3cret", { sessionId: "edna" });
  const archive = new Archive({ "hello.txt": "Hello", "data/x.json": JSON.stringify({ n: 1 }) }, { compress: "gzip" });
  const bytes = await archive.bytes();
  const read = await new Archive(bytes).files();
  const json = await new Archive(bytes).files("data/*.json");
  return {
    yaml, same: JSON.stringify(back) === JSON.stringify(yaml),
    toml, tomlOut: TOML.stringify({ a: 1, t: { b: "x" } }),
    json5, lines, jsonl: JSONL.stringify([{ a: 1 }, { b: 2 }]), ndjson: NDJSON === JSONL,
    good: CSRF.verify(token, { secret: "s3cret", sessionId: "edna" }),
    otherSession: CSRF.verify(token, { secret: "s3cret", sessionId: "bart" }),
    otherSecret: CSRF.verify(token, { secret: "nope", sessionId: "edna" }),
    expired: CSRF.verify(token, { secret: "s3cret", sessionId: "edna", maxAge: -1 }),
    gzipped: bytes[0] === 0x1f && bytes[1] === 0x8b,
    names: [...read.keys()].sort(),
    hello: await read.get("hello.txt").text(),
    globbed: [...json.keys()],
  };
}
"#;
        let out = invoke(
            db,
            source.to_string(),
            Invocation {
                params: None,
                path: None,
                ip: None,
                app_root: None,
                http: None,
                headers: None,
                name: "formats".into(),
                method: "GET".into(),
                query: serde_json::json!({}),
                body: serde_json::Value::Null,
                auth: Auth::superuser(),
                project: "default".into(),
                mail: None,
            },
        )
        .await
        .unwrap();
        let v = out.body;
        assert_eq!(
            v["yaml"],
            serde_json::json!({ "name": "Springfield", "classes": ["4A", "4B"], "open": true, "size": 2.5 }),
            "{v}"
        );
        assert_eq!(v["same"], true, "{v}");
        assert_eq!(
            v["toml"],
            serde_json::json!({ "title": "Trip", "when": { "day": "1979-05-27", "count": 3 } }),
            "{v}"
        );
        assert!(v["tomlOut"].as_str().unwrap().contains("[t]"), "{v}");
        assert_eq!(
            v["json5"],
            serde_json::json!({ "unquoted": "single", "trailing": [1, 2], "hex": 16 }),
            "{v}"
        );
        assert_eq!(v["lines"], serde_json::json!([{ "a": 1 }, { "a": 2 }]));
        assert_eq!(v["jsonl"], "{\"a\":1}\n{\"b\":2}\n");
        assert_eq!(v["ndjson"], true, "NDJSON is JSONL");
        assert_eq!(v["good"], true, "{v}");
        assert_eq!(v["otherSession"], false);
        assert_eq!(v["otherSecret"], false);
        assert_eq!(v["expired"], false);
        assert_eq!(v["gzipped"], true);
        assert_eq!(v["names"], serde_json::json!(["data/x.json", "hello.txt"]));
        assert_eq!(v["hello"], "Hello");
        assert_eq!(v["globbed"], serde_json::json!(["data/x.json"]));
    }

    /// Over the network, so not in the ordinary run: `cargo test -- --ignored`.
    #[tokio::test(flavor = "multi_thread")]
    #[ignore]
    async fn fetch_reaches_the_internet() {
        let db: Arc<dyn crate::storage::Storage> = Arc::new(
            crate::storage::sqlite::SqliteStore::open_in_memory(crate::sys::Sys::production())
                .unwrap(),
        );
        let source = r#"
export default async function () {
  const r = await fetch("https://example.com/");
  const text = await r.text();
  return { code: r.status, ok: r.ok, type: r.headers.get("content-type"), title: /<title>([^<]*)/.exec(text)?.[1] };
}
"#;
        let out = invoke(
            db,
            source.to_string(),
            Invocation {
                params: None,
                path: None,
                ip: None,
                app_root: None,
                http: None,
                headers: None,
                name: "net".into(),
                method: "GET".into(),
                query: serde_json::json!({}),
                body: serde_json::Value::Null,
                auth: Auth::superuser(),
                project: "default".into(),
                mail: None,
            },
        )
        .await
        .unwrap();
        assert_eq!(out.body["code"], 200, "{}", out.body);
        assert!(
            out.body["title"].as_str().unwrap_or("").contains("Example"),
            "{}",
            out.body
        );
    }
}
