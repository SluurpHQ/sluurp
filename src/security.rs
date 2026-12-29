//! An account's security: what happened to it, and from where.
//!
//! - **A log per person** (`__security_log`): signing in and how, a failed password on a real account, a password
//!   changed (by its owner, an administrator or a reset link), two-step sign-in turned on or off, encryption keys
//!   replaced, passkeys added or removed. Each entry keeps the IP address, the location when a proxy in front says it
//!   (Cloudflare's `CF-IPCountry` and `CF-IPCity`, Vercel's), and the device. A person reads their own log; an
//!   administrator reads anyone's.
//! - **An email after a password change**, in the person's language: when, from where, on what, and a link to set a
//!   new password. Not a link to undo it: whoever changed it knows the old one.
//!
//! An IP address is looked up nowhere else: where a proxy does not give the location, there is none.

use crate::api::Ctx;
use crate::auth::Auth;
use crate::error::Result;
use axum::http::request::Parts;
use std::net::IpAddr;
use serde_json::{Value, json};

/// Who a request came from: its address, where that is, and its browser.
#[derive(Clone, Debug, Default)]
pub struct Client {
    pub ip: Option<String>,
    pub location: Option<String>,
    pub agent: Option<String>,
}

/// The newest entries kept per person.
const KEPT: i64 = 500;

/// A request's client: its own address, or the one a proxy in front says it came from (see `client_ip`), its location
/// when that proxy says it, and its browser.
pub fn client_of(parts: &Parts) -> Client {
    let header = |name: &str| parts.headers.get(name).and_then(|v| v.to_str().ok()).map(str::trim).filter(|v| !v.is_empty());
    let peer = parts.extensions.get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|c| c.0.ip());
    let ip = client_ip(peer, &parts.headers);
    let city = header("cf-ipcity").or(header("x-vercel-ip-city")).map(|c| c.replace("%20", " "));
    let country = header("cf-ipcountry").or(header("x-vercel-ip-country")).filter(|c| *c != "XX" && *c != "T1");
    let location = match (city, country) {
        (Some(city), Some(country)) => Some(format!("{city}, {country}")),
        (None, Some(country)) => Some(country.to_string()),
        (Some(city), None) => Some(city),
        (None, None) => None,
    };
    let agent = header("user-agent").map(|a| a.chars().take(300).collect());
    Client { ip, location, agent }
}

/// Cloudflare's addresses (https://www.cloudflare.com/ips/): its edge forwards for the client it names.
const CLOUDFLARE: &[&str] = &[
    "173.245.48.0/20", "103.21.244.0/22", "103.22.200.0/22", "103.31.4.0/22", "141.101.64.0/18", "108.162.192.0/18",
    "190.93.240.0/20", "188.114.96.0/20", "197.234.240.0/22", "198.41.128.0/17", "162.158.0.0/15", "104.16.0.0/13",
    "104.24.0.0/14", "172.64.0.0/13", "131.0.72.0/22", "2400:cb00::/32", "2606:4700::/32", "2803:f800::/32",
    "2405:b500::/32", "2405:8100::/32", "2a06:98c0::/29", "2c0f:f248::/32",
];

/// Whether `ip` is in `cidr` (`10.0.0.0/8`, `2606:4700::/32`).
fn within(ip: IpAddr, cidr: &str) -> bool {
    let Some((base, bits)) = cidr.split_once('/') else { return false };
    let (Ok(base), Ok(bits)) = (base.parse::<IpAddr>(), bits.parse::<u32>()) else { return false };
    match (ip, base) {
        (IpAddr::V4(a), IpAddr::V4(b)) => bits <= 32 && (u32::from(a) ^ u32::from(b)).checked_shr(32 - bits).unwrap_or(0) == 0,
        (IpAddr::V6(a), IpAddr::V6(b)) => bits <= 128 && (u128::from(a) ^ u128::from(b)).checked_shr(128 - bits).unwrap_or(0) == 0,
        _ => false,
    }
}

fn cloudflare(ip: IpAddr) -> bool {
    CLOUDFLARE.iter().any(|c| within(ip, c))
}

/// A hop whose word about the client is believed: this machine, the local network (Caddy, a load balancer, Tailscale's
/// 100.64.0.0/10), or Cloudflare's edge.
fn trusted(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local() || within(ip, "100.64.0.0/10") || cloudflare(ip),
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return trusted(IpAddr::V4(v4));
            }
            v6.is_loopback() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80 || cloudflare(ip)
        }
    }
}

/// An address as a proxy writes it: `1.2.3.4`, `1.2.3.4:5678`, `[2001:db8::1]:443`, `"[2001:db8::1]"`.
fn address(s: &str) -> Option<IpAddr> {
    let s = s.trim().trim_matches('"');
    if let Ok(ip) = s.parse::<IpAddr>() {
        return Some(ip);
    }
    if let Some(rest) = s.strip_prefix('[') {
        return rest.split(']').next()?.parse().ok();
    }
    s.rsplit_once(':').and_then(|(host, _)| host.parse().ok())
}

/// The address a request came from. A proxy's word is taken only from a hop that can be believed (`trusted`): from
/// the connection inward, through `X-Forwarded-For` (or RFC 7239's `Forwarded`) from the right, the first address
/// that is not such a hop is the client. Through Cloudflare, whose edge is the last hop a proxy behind it saw, the
/// client is the one Cloudflare names (`CF-Connecting-IP`). A header sent from anywhere else is not believed.
pub fn client_ip(peer: Option<IpAddr>, headers: &axum::http::HeaderMap) -> Option<String> {
    let header = |name: &str| headers.get_all(name).iter().filter_map(|v| v.to_str().ok()).collect::<Vec<_>>().join(",");
    let Some(peer) = peer else { return None };
    if !trusted(peer) {
        return Some(peer.to_string());
    }
    let mut chain: Vec<IpAddr> = header("x-forwarded-for").split(',').filter_map(address).collect();
    if chain.is_empty() {
        let forwarded = header("forwarded");
        chain = forwarded
            .split([',', ';'])
            .filter_map(|part| {
                let (k, v) = part.split_once('=')?;
                k.trim().eq_ignore_ascii_case("for").then(|| address(v)).flatten()
            })
            .collect();
    }
    if chain.is_empty()
        && let Some(ip) = address(&header("x-real-ip"))
    {
        chain.push(ip);
    }
    let mut last = peer;
    for &hop in chain.iter().rev() {
        if !trusted(hop) {
            return Some(hop.to_string());
        }
        last = hop;
    }
    // Every hop a trusted one: through Cloudflare, the client it names; else the farthest hop said.
    if cloudflare(last)
        && let Some(ip) = address(&header("cf-connecting-ip"))
    {
        return Some(ip.to_string());
    }
    Some(last.to_string())
}

/// A browser's name and system, from its user agent: `Chrome on Windows`.
pub fn device(agent: &str) -> String {
    let has = |s: &str| agent.contains(s);
    let browser = if has("Edg/") {
        "Edge"
    } else if has("OPR/") {
        "Opera"
    } else if has("Firefox/") {
        "Firefox"
    } else if has("Chrome/") {
        "Chrome"
    } else if has("Safari/") {
        "Safari"
    } else if has("okhttp") {
        "an Android app"
    } else {
        ""
    };
    let system = if has("Android") {
        "Android"
    } else if has("iPhone") || has("iPad") {
        "iOS"
    } else if has("Windows") {
        "Windows"
    } else if has("Mac OS X") || has("Macintosh") {
        "macOS"
    } else if has("Linux") {
        "Linux"
    } else {
        ""
    };
    match (browser, system) {
        ("", "") => agent.chars().take(60).collect(),
        (b, "") => b.to_string(),
        ("", s) => s.to_string(),
        (b, s) => format!("{b} on {s}"),
    }
}

/// One entry in a person's log, as the system: written whatever the person may read.
pub async fn record(ctx: &Ctx, collection: &str, user: &str, event: &str, detail: &str) {
    let c = &ctx.client;
    let now = ctx.sys.clock.now();
    let id = crate::links::token(&ctx.sys);
    let wrote = ctx
        .db
        .sql_batch(vec![
            (
                "INSERT INTO __security_log (id, collection, user, event, detail, ip, location, agent, created_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)"
                    .into(),
                vec![json!(id), json!(collection), json!(user), json!(event), json!(detail), json!(c.ip), json!(c.location), json!(c.agent), json!(now)],
            ),
            (
                "DELETE FROM __security_log WHERE collection = ?1 AND user = ?2 AND id NOT IN \
                 (SELECT id FROM __security_log WHERE collection = ?1 AND user = ?2 ORDER BY created_at DESC LIMIT ?3)"
                    .into(),
                vec![json!(collection), json!(user), json!(KEPT)],
            ),
        ])
        .await;
    if let Err(e) = wrote {
        tracing::warn!(error = %e, event, "security log entry not written");
    }
}

/// A person's log, newest first, each entry with its device in words.
pub async fn log(ctx: &Ctx, collection: &str, user: &str, limit: i64) -> Result<Vec<Value>> {
    let rows = ctx
        .db
        .sql_rows(
            "SELECT id, event, detail, ip, location, agent, created_at FROM __security_log \
             WHERE collection = ?1 AND user = ?2 ORDER BY created_at DESC LIMIT ?3",
            vec![json!(collection), json!(user), json!(limit.clamp(1, KEPT))],
        )
        .await?;
    Ok(rows
        .into_iter()
        .map(|mut r| {
            let device = r.get("agent").and_then(|a| a.as_str()).map(device);
            r.insert("device".into(), json!(device));
            Value::Object(r)
        })
        .collect())
}

/// A password changed (`by`: `owner`, `administrator`, `reset-link`): logged, and its owner told by email with a link to
/// set a new one. The email goes after the answer, so how long a mail server takes says nothing.
pub async fn password_changed(ctx: &Ctx, collection: &str, user: &str, by: &str) {
    record(ctx, collection, user, "password-changed", by).await;
    let Ok(settings) = ctx.db.mail_settings().await else { return };
    if !settings.usable() {
        return;
    }
    let Ok(row) = ctx.db.get_record(collection, user, &Auth::superuser()).await else { return };
    let Some(to) = row.get("email").and_then(|v| v.as_str()).map(String::from) else { return };
    let token = crate::links::token(&ctx.sys);
    let now = ctx.sys.clock.now();
    let Ok(until) = crate::links::expiry(&now, crate::links::RESET) else { return };
    if ctx.db.store_link(&crate::links::hash(&token), crate::links::RESET, collection, user, &until).await.is_err() {
        return;
    }
    let host = ctx.app.as_ref().and_then(|a| a.host.clone());
    let link = crate::mail::link_for(&settings, host.as_deref(), &format!("/_/reset-password?collection={collection}&token={token}"));
    let app = ctx.app.as_ref().map(|a| a.name.clone()).unwrap_or_else(|| "Sluurp".into());
    let letter = password_letter(ctx.lang, &to, &app, &now, &ctx.client, by, &link);
    let mailer = ctx.sys.mailer.clone();
    tokio::spawn(async move {
        if let Err(e) = mailer.send(&settings, &letter).await {
            tracing::warn!(to = %letter.to, error = %e, "password change notice not sent");
        }
    });
}

/// The email after a password change, in `lang`.
pub fn password_letter(lang: &str, to: &str, app: &str, when: &str, client: &Client, by: &str, link: &str) -> crate::mail::Letter {
    let t = |key: &str, vars: &[(&str, &str)]| crate::messages::tr(lang, key, vars);
    let unknown = t("security.unknown", &[]);
    let when = when.get(..16).map(|w| format!("{} UTC", w.replace('T', " "))).unwrap_or_else(|| when.to_string());
    let device = client.agent.as_deref().map(device).unwrap_or_else(|| unknown.clone());
    let minutes = crate::links::lifetime_minutes(crate::links::RESET).to_string();
    let how = t(&format!("security.by.{by}"), &[]);
    crate::mail::Letter {
        to: to.to_string(),
        subject: t("security.password-changed.subject", &[("app", app)]),
        body: t(
            "security.password-changed.body",
            &[
                ("app", app),
                ("when", &when),
                ("how", &how),
                ("ip", client.ip.as_deref().unwrap_or(&unknown)),
                ("location", client.location.as_deref().unwrap_or(&unknown)),
                ("device", &device),
                ("link", link),
                ("minutes", &minutes),
            ],
        ),
        html: None,
    }
}

/// The setting naming where administrators may act from: an address or a range (`10.0.0.0/8`) a line. None: anywhere.
pub const SUPERUSER_IPS: &str = "superusers.ips";

/// The entries of an address list, each an address or a range, or why one is neither.
pub fn address_list(text: &str) -> std::result::Result<Vec<String>, String> {
    let mut list = Vec::new();
    for entry in text.split(['\n', ',']).map(str::trim).filter(|e| !e.is_empty()) {
        let ok = match entry.split_once('/') {
            Some((base, bits)) => base.parse::<IpAddr>().is_ok_and(|b| bits.parse::<u32>().is_ok_and(|n| n <= if b.is_ipv4() { 32 } else { 128 })),
            None => entry.parse::<IpAddr>().is_ok(),
        };
        if !ok {
            return Err(format!("not an address, nor a range such as 10.0.0.0/8: {entry}"));
        }
        if !list.iter().any(|e| e == entry) {
            list.push(entry.to_string());
        }
    }
    Ok(list)
}

/// Whether an administrator may act from `ip` under `list`: an empty list, a call from this machine (or from inside
/// the server, with no address), or an address the list names or one of its ranges holds.
pub fn admits(list: &[String], ip: Option<&str>) -> bool {
    let Some(ip) = ip else { return true };
    let Ok(ip) = ip.parse::<IpAddr>() else { return list.is_empty() };
    let ip = match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        v4 => v4,
    };
    list.is_empty() || ip.is_loopback() || list.iter().any(|e| if e.contains('/') { within(ip, e) } else { e.parse::<IpAddr>().is_ok_and(|a| a == ip) })
}

/// Refuses an administrator acting from an address the project's list leaves out.
pub async fn admit_superuser(db: &dyn crate::storage::Storage, client: &Client) -> Result<()> {
    let list = address_list(&db.setting(SUPERUSER_IPS).await?.unwrap_or_default()).unwrap_or_default();
    if admits(&list, client.ip.as_deref()) {
        return Ok(());
    }
    Err(crate::error::Error::Forbidden(format!(
        "administrators may not act from this address ({})",
        client.ip.as_deref().unwrap_or("unknown")
    )))
}

#[cfg(test)]
mod tests {
    #[test]
    fn administrators_act_only_from_the_addresses_listed() {
        let list = super::address_list("203.0.113.9\n10.0.0.0/8, 2001:db8::/32").unwrap();
        assert!(super::admits(&list, Some("203.0.113.9")));
        assert!(super::admits(&list, Some("10.4.5.6")));
        assert!(super::admits(&list, Some("2001:db8::1")));
        assert!(super::admits(&list, Some("::ffff:10.1.1.1")));
        assert!(!super::admits(&list, Some("203.0.113.10")));
        assert!(!super::admits(&list, Some("11.0.0.1")));
        // This machine always, and a call from inside the server; anyone while the list is empty.
        assert!(super::admits(&list, Some("127.0.0.1")));
        assert!(super::admits(&list, Some("::1")));
        assert!(super::admits(&list, None));
        assert!(super::admits(&[], Some("198.51.100.1")));
        assert!(super::address_list("10.0.0.0/33").is_err());
        assert!(super::address_list("example.com").is_err());
    }

    fn ip_of(peer: &str, headers: &[(&str, &str)]) -> Option<String> {
        let mut map = axum::http::HeaderMap::new();
        for (k, v) in headers {
            map.append(axum::http::HeaderName::from_bytes(k.as_bytes()).unwrap(), v.parse().unwrap());
        }
        super::client_ip(peer.parse().ok(), &map)
    }

    #[test]
    fn the_client_behind_proxies_that_can_be_believed() {
        // Straight from the internet: its own address, whatever it says.
        assert_eq!(ip_of("203.0.113.9", &[("x-forwarded-for", "1.1.1.1")]).as_deref(), Some("203.0.113.9"));
        // Caddy on this machine: the address it forwarded for.
        assert_eq!(ip_of("127.0.0.1", &[("x-forwarded-for", "203.0.113.9")]).as_deref(), Some("203.0.113.9"));
        // What the client claimed before Caddy is not believed: the first hop that is not a trusted one.
        assert_eq!(ip_of("127.0.0.1", &[("x-forwarded-for", "6.6.6.6, 203.0.113.9")]).as_deref(), Some("203.0.113.9"));
        // Through a load balancer on the network, then Caddy.
        assert_eq!(ip_of("::1", &[("x-forwarded-for", "203.0.113.9, 10.0.0.5")]).as_deref(), Some("203.0.113.9"));
        // Through Cloudflare, Caddy keeping only the edge: Cloudflare's word.
        assert_eq!(ip_of("127.0.0.1", &[("x-forwarded-for", "172.68.1.2"), ("cf-connecting-ip", "198.51.100.7")]).as_deref(), Some("198.51.100.7"));
        // Through Cloudflare, Caddy passing the chain on.
        assert_eq!(ip_of("127.0.0.1", &[("x-forwarded-for", "198.51.100.7, 172.68.1.2")]).as_deref(), Some("198.51.100.7"));
        // CF-Connecting-IP sent straight to Caddy (not through Cloudflare): not believed.
        assert_eq!(ip_of("127.0.0.1", &[("x-forwarded-for", "203.0.113.9"), ("cf-connecting-ip", "6.6.6.6")]).as_deref(), Some("203.0.113.9"));
        // RFC 7239, an IPv6 client with a port; X-Real-IP; nothing said.
        assert_eq!(ip_of("127.0.0.1", &[("forwarded", "for=\"[2001:db8::7]:4711\";proto=https")]).as_deref(), Some("2001:db8::7"));
        assert_eq!(ip_of("127.0.0.1", &[("x-real-ip", "203.0.113.9")]).as_deref(), Some("203.0.113.9"));
        assert_eq!(ip_of("127.0.0.1", &[]).as_deref(), Some("127.0.0.1"));
    }

    use super::*;

    #[test]
    fn a_device_in_words() {
        assert_eq!(device("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0 Safari/537.36"), "Chrome on Windows");
        assert_eq!(device("Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Mobile/15E148 Safari/604.1"), "Safari on iOS");
        assert_eq!(device("okhttp/4.12.0"), "an Android app");
    }

    #[test]
    fn the_letter_says_when_where_and_how_to_set_a_new_password() {
        let client = Client { ip: Some("203.0.113.7".into()), location: Some("Brussels, BE".into()), agent: Some("Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Firefox/131.0".into()) };
        let letter = password_letter("en", "ada@example.com", "Notes", "2026-10-04T15:20:31.123Z", &client, "owner", "https://x.test/_/reset-password?t=1");
        assert_eq!(letter.subject, "Your password was changed — Notes");
        for part in ["2026-10-04 15:20 UTC", "203.0.113.7", "Brussels, BE", "Firefox on macOS", "https://x.test/_/reset-password?t=1"] {
            assert!(letter.body.contains(part), "{part} in:\n{}", letter.body);
        }
        let fr = password_letter("fr", "ada@example.com", "Notes", "2026-10-04T15:20:31Z", &Client::default(), "reset-link", "L");
        assert!(fr.subject.starts_with("Votre mot de passe"), "{}", fr.subject);
    }
}
