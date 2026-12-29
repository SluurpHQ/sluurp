//! What an app's pages may connect to, enforced by the browser: Chrome's connection allowlists (the
//! `Connection-Allowlist` response header, from Chrome 152). The server-side twin of `webapi`'s outbound
//! rules: those say where server code may fetch, this says where a page, and anything running in it
//! (a third-party script, generated code), may send anything at all.
//!
//! Three ways, per server:
//! - `report` (the default): nothing is blocked; the browser reports each connection the list would have
//!   refused to `/api/reports/connections`, and the admin lists them, to allow with a press;
//! - `enforce`: everything not on the list is refused by the browser, before it connects;
//! - `off`: no header.
//!
//! The page's own origin is always allowed (`response-origin`). The Storyboard's design frame, where
//! components an agent wrote are rendered, is always enforced to its own origin only.

use crate::error::{Error, Result};
use axum::Json;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::RwLock;

pub const POLICY_SETTING: &str = "connections.policy";
pub const SEEN_SETTING: &str = "connections.seen";
const ENDPOINT: &str = "/api/reports/connections";
const MAX_SEEN: usize = 200;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum Mode {
    Off,
    Report,
    Enforce,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Policy {
    pub mode: Mode,
    /// URL patterns (URLPattern syntax): `https://api.example.com/*`, `https://*.stripe.com/*`.
    #[serde(default)]
    pub allow: Vec<String>,
    /// Whether a request may follow a redirect, and WebRTC connect: both refused unless said.
    #[serde(default)]
    pub redirects: bool,
    #[serde(default)]
    pub webrtc: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Policy { mode: Mode::Report, allow: Vec::new(), redirects: true, webrtc: false }
    }
}

static POLICY: RwLock<Option<Policy>> = RwLock::new(None);

fn current() -> Policy {
    POLICY.read().expect("policy").clone().unwrap_or_default()
}

/// The policy as kept, read once at start (and again whenever it is changed).
pub async fn load(db: &dyn crate::storage::Storage) {
    let p = db.setting(POLICY_SETTING).await.ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    *POLICY.write().expect("policy") = Some(p);
}

/// A pattern as the header carries it: a quoted string, with nothing in it that could end the list.
fn pattern_ok(p: &str) -> bool {
    !p.is_empty() && p.len() < 512 && !p.contains(['"', '\\', '(', ')', ' ', '\n', '\r']) && (p.starts_with("https://") || p.starts_with("http://") || p.starts_with("wss://") || p.starts_with("ws://"))
}

fn list(allow: &[String]) -> String {
    let mut items: Vec<String> = allow.iter().filter(|p| pattern_ok(p)).map(|p| format!("\"{p}\"")).collect();
    items.push("response-origin".into());
    format!("({})", items.join(" "))
}

/// The headers an app's page is sent: none, the list reported, or the list enforced.
pub fn headers_for(path: &str) -> Vec<(&'static str, String)> {
    // Where an agent's components are rendered: their own origin, nothing else, always.
    if path == "/_/design-frame" {
        return vec![("connection-allowlist", "(response-origin); redirects=allow".into())];
    }
    if path.starts_with("/_/") || path.starts_with("/api/") {
        return Vec::new();
    }
    let p = current();
    let mut value = list(&p.allow);
    if p.redirects {
        value.push_str("; redirects=allow");
    }
    if p.webrtc {
        value.push_str("; webrtc=allow");
    }
    match p.mode {
        Mode::Off => Vec::new(),
        Mode::Enforce => vec![("connection-allowlist", value)],
        Mode::Report => vec![
            ("connection-allowlist-report-only", format!("{value}; report-to=sluurp-connections")),
            ("reporting-endpoints", format!("sluurp-connections=\"{ENDPOINT}\"")),
        ],
    }
}

/// `scheme://host[:port]` of a URL, lower case; none for anything without a host.
fn origin_of(url: &str) -> Option<String> {
    let (scheme, rest) = url.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    let ok = |c: char| c.is_ascii_alphanumeric() || ".-:[]".contains(c);
    (!host.is_empty() && host.chars().all(ok) && scheme.chars().all(|c| c.is_ascii_alphabetic())).then(|| format!("{}://{}", scheme.to_ascii_lowercase(), host.to_ascii_lowercase()))
}

/// What a report says was refused, as an origin, and the page it was on.
fn refused(report: &Value) -> Option<(String, String)> {
    let body = &report["body"];
    let url = ["blockedURL", "blockedUrl", "blocked-url", "url", "destination"].iter().find_map(|k| body[*k].as_str())?;
    let origin = origin_of(url)?;
    let page = body["documentURL"].as_str().or(report["url"].as_str()).unwrap_or("").to_string();
    Some((origin, page))
}

/// `POST /api/reports/connections`: the browser's reports (Reporting API), each refused origin counted.
/// Open to any page, as reports are sent without credentials; what is kept is capped and only ever shown
/// to superusers.
pub async fn report(ctx: crate::api::Ctx, body: axum::body::Bytes) -> Result<axum::http::StatusCode> {
    let v: Value = serde_json::from_slice(&body).map_err(|_| Error::bad("not a report"))?;
    let reports = match v {
        Value::Array(a) => a,
        one => vec![one],
    };
    let mut seen: serde_json::Map<String, Value> = ctx.db.setting(SEEN_SETTING).await.ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let now = time::OffsetDateTime::now_utc().format(&time::format_description::well_known::Rfc3339).unwrap_or_default();
    for r in reports.iter().take(50) {
        let Some((origin, page)) = refused(r) else { continue };
        if !seen.contains_key(&origin) && seen.len() >= MAX_SEEN {
            continue;
        }
        let e = seen.entry(origin).or_insert_with(|| json!({ "count": 0 }));
        e["count"] = json!(e["count"].as_u64().unwrap_or(0) + 1);
        e["last"] = json!(now);
        if !page.is_empty() {
            e["page"] = json!(page.chars().take(300).collect::<String>());
        }
    }
    ctx.db.put_setting(SEEN_SETTING, &serde_json::to_string(&seen).unwrap_or_default()).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// `GET /api/admin/connections`: the policy, and what pages tried to reach that it does not allow.
pub async fn get(ctx: crate::api::Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("reading the connection policy")?;
    let seen: Value = ctx.db.setting(SEEN_SETTING).await.ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or(json!({}));
    Ok(Json(json!({ "policy": current(), "seen": seen })))
}

/// `PUT /api/admin/connections` with a policy: kept, and sent from the next page on.
pub async fn put(ctx: crate::api::Ctx, Json(p): Json<Policy>) -> Result<Json<Value>> {
    ctx.require_superuser("changing the connection policy")?;
    set(ctx.db.as_ref(), p).await?;
    get(ctx).await
}

pub async fn set(db: &dyn crate::storage::Storage, p: Policy) -> Result<()> {
    if let Some(bad) = p.allow.iter().find(|x| !pattern_ok(x)) {
        return Err(Error::bad(format!("{bad:?} is not a URL pattern: https://api.example.com/*")));
    }
    db.put_setting(POLICY_SETTING, &serde_json::to_string(&p).unwrap_or_default()).await?;
    // Allowed now: no longer listed as refused.
    if let Some(mut seen) = db.setting(SEEN_SETTING).await.ok().flatten().and_then(|s| serde_json::from_str::<serde_json::Map<String, Value>>(&s).ok()) {
        seen.retain(|origin, _| !p.allow.iter().any(|a| a.starts_with(origin.as_str())));
        db.put_setting(SEEN_SETTING, &serde_json::to_string(&seen).unwrap_or_default()).await?;
    }
    *POLICY.write().expect("policy") = Some(p);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_header_carries_the_list_and_the_origin() {
        assert_eq!(list(&["https://api.example.com/*".into()]), "(\"https://api.example.com/*\" response-origin)");
        // Nothing that could end the list or the string gets in.
        assert_eq!(list(&["https://x.com/\" evil".into(), "javascript:1".into()]), "(response-origin)");
        assert_eq!(headers_for("/_/design-frame")[0].1, "(response-origin); redirects=allow");
        assert!(headers_for("/api/collections").is_empty());
    }

    #[test]
    fn a_report_names_an_origin() {
        let r = json!({ "type": "connection-allowlist", "url": "https://app.test/page", "body": { "blockedURL": "https://evil.example/steal?x=1" } });
        assert_eq!(refused(&r), Some(("https://evil.example".into(), "https://app.test/page".into())));
    }
}
