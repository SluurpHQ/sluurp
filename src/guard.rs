//! Scanners kept out: the bots that walk a server asking for `/.env`, `/wp-json/…`, `/actuator/env`, hoping one of a
//! thousand known paths answers.
//!
//! - **Probes.** A path no Sluurp app serves (a PHP or ASP file, a dotfile but `/.well-known`, WordPress's, Spring's
//!   `actuator`, `cgi-bin`, a shell history, `Jenkinsfile`, `credentials`…) is answered 404 at once, before any app
//!   code, and counts against the client.
//! - **Strikes.** A probe is 10 strikes, any other 404 one (not for what a browser fetches for a page: pictures,
//!   styles, scripts, fonts, so a page with a missing picture never bans its reader). Strikes fade over 10 minutes.
//! - **Bans.** At 28 strikes (three probes) the client is shut out (403, nothing of the app runs, nothing logged per request): 15
//!   minutes, doubling at each ban to a day at most. The ban itself is logged once, and listed in the admin.
//! - **Never** the machine itself or the local network (a reverse proxy, a test run, a school behind its router): the
//!   client is its real address (`security::client_ip`), and those are never counted.
//!
//! Counted in memory, per node; the bans are kept in the control project's settings (`scanner_bans`) as they start
//! and end, and taken up again when the server starts. On by default; the rate limits' `scanners` switch turns it off.

use std::collections::HashMap;
use std::net::IpAddr;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

/// What a probe weighs, what any other 404 does, and where a ban starts.
const PROBE: f64 = 10.0;
const MISS: f64 = 1.0;
// (28, not 30: three probes a few seconds apart, their strikes faded a little, still make a ban.)
const BAN_AT: f64 = 28.0;
/// Seconds over which strikes fade away, a first ban, and the longest.
const FADE: f64 = 600.0;
const FIRST_BAN: u64 = 15 * 60;
const LONGEST_BAN: u64 = 24 * 60 * 60;

#[derive(Default)]
struct Client {
    strikes: f64,
    at: u64,
    banned_until: u64,
    bans: u32,
    /// What it asked for last that counted, for the admin.
    last: String,
}

#[derive(Default)]
pub struct Guard {
    clients: Mutex<HashMap<String, Client>>,
}

static GUARD: std::sync::OnceLock<Guard> = std::sync::OnceLock::new();
/// Where the bans are kept: the server's projects (its control project's settings).
static STORE: std::sync::OnceLock<(std::sync::Arc<crate::projects::Projects>, tokio::runtime::Handle)> = std::sync::OnceLock::new();
const SETTING: &str = "scanner_bans";

/// The bans kept in `projects`' settings from now on, and the ones kept there before taken up again.
pub fn keep_in(projects: std::sync::Arc<crate::projects::Projects>) {
    // (The server's runtime kept: a ban comes from Bun's thread too, where there is none.)
    let Ok(rt) = tokio::runtime::Handle::try_current() else { return };
    if STORE.set((projects, rt.clone())).is_err() {
        return;
    }
    rt.spawn(async {
        let Some((projects, _)) = STORE.get() else { return };
        let Ok(control) = projects.control().await else { return };
        let Some(raw) = control.setting(SETTING).await.ok().flatten() else { return };
        let Ok(saved) = serde_json::from_str::<Vec<(String, u64, u32)>>(&raw) else { return };
        let t = now();
        if let Ok(mut clients) = guard().clients.lock() {
            for (ip, until, bans) in saved.into_iter().filter(|(_, until, _)| *until > t) {
                let c = clients.entry(ip).or_default();
                c.banned_until = c.banned_until.max(until);
                c.bans = c.bans.max(bans);
            }
        }
    });
}

/// The bans now, written where they are kept (a ban started or lifted).
fn save() {
    let Some((projects, rt)) = STORE.get() else { return };
    let t = now();
    let bans: Vec<(String, u64, u32)> = match guard().clients.lock() {
        Ok(clients) => clients.iter().filter(|(_, c)| c.banned_until > t).map(|(ip, c)| (ip.clone(), c.banned_until, c.bans)).collect(),
        Err(_) => return,
    };
    let Ok(raw) = serde_json::to_string(&bans) else { return };
    rt.spawn(async move {
        if let Ok(control) = projects.control().await
            && let Err(e) = control.put_setting(SETTING, &raw).await
        {
            tracing::warn!(error = %e, "the scanners shut out could not be kept");
        }
    });
}
static ON: AtomicBool = AtomicBool::new(true);

pub fn guard() -> &'static Guard {
    GUARD.get_or_init(Guard::default)
}
/// On or off, as the rate limits say (on unless turned off).
pub fn set_enabled(on: bool) {
    ON.store(on, Ordering::Relaxed);
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Never counted: this machine and the local network.
fn local(ip: &str) -> bool {
    match ip.parse::<IpAddr>() {
        Ok(IpAddr::V4(v4)) => v4.is_loopback() || v4.is_private() || v4.is_link_local() || v4.is_unspecified(),
        Ok(IpAddr::V6(v6)) => v6.is_loopback() || v6.is_unspecified() || (v6.segments()[0] & 0xfe00) == 0xfc00 || (v6.segments()[0] & 0xffc0) == 0xfe80,
        Err(_) => true,
    }
}

/// A path only a scanner asks for: no Sluurp app serves it.
pub fn probe(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    let segments: Vec<&str> = lower.split('/').filter(|s| !s.is_empty()).collect();
    let Some(last) = segments.last() else { return false };
    // A dotfile or a dot folder anywhere but /.well-known.
    if segments.iter().any(|s| s.starts_with('.') && *s != ".well-known") {
        return true;
    }
    // A server-side script of another platform.
    if [".php", ".php5", ".phtml", ".asp", ".aspx", ".jsp", ".cgi", ".bak", ".sql", ".swp"].iter().any(|e| last.ends_with(e)) {
        return true;
    }
    // Another platform's admin and debug endpoints, wherever they are mounted.
    const ANYWHERE: &[&str] = &["actuator", "cgi-bin", "phpmyadmin", "phpunit", "wp-admin", "wp-content", "wp-includes", "wp-json", "jolokia"];
    if segments.iter().any(|s| ANYWHERE.contains(s)) {
        return true;
    }
    const FIRST: &[&str] = &["wordpress", "xmlrpc", "boaform", "hnap1", "owa", "autodiscover", "server-status", "_profiler", "geoserver"];
    if FIRST.contains(&segments[0]) {
        return true;
    }
    const FILES: &[&str] = &["jenkinsfile", "credentials", "wgetrc", "docker-compose.yml", "docker-compose.yaml", "dockerfile", "web.config", "id_rsa", "secrets.json", "sftp-config.json", "wp-config"];
    FILES.contains(last) || last.ends_with("_history") || last.ends_with("history.txt")
}

/// What a browser fetches for a page (a picture, a style, a script, a font): its 404 counts for nothing.
fn subresource(headers: &axum::http::HeaderMap, path: &str) -> bool {
    let dest = headers.get("sec-fetch-dest").and_then(|v| v.to_str().ok()).unwrap_or("");
    if matches!(dest, "image" | "style" | "script" | "font" | "audio" | "video" | "track" | "manifest" | "worker") {
        return true;
    }
    let last = path.rsplit('/').next().unwrap_or("").to_ascii_lowercase();
    [".png", ".jpg", ".jpeg", ".gif", ".webp", ".avif", ".svg", ".ico", ".css", ".js", ".mjs", ".map", ".woff", ".woff2", ".ttf", ".mp4", ".webm", ".mp3"].iter().any(|e| last.ends_with(e))
}

impl Guard {
    /// Seconds left of `ip`'s ban, if it is shut out.
    pub fn banned(&self, ip: &str) -> Option<u64> {
        let clients = self.clients.lock().ok()?;
        let c = clients.get(ip)?;
        let t = now();
        (c.banned_until > t).then(|| c.banned_until - t)
    }

    /// `weight` strikes against `ip` for asking for `path`; shut out once they add up.
    pub fn strike(&self, ip: &str, weight: f64, path: &str) {
        self.strike_at(ip, weight, path, now());
    }

    fn strike_at(&self, ip: &str, weight: f64, path: &str, t: u64) {
        if local(ip) {
            return;
        }
        if self.count(ip, weight, path, t) && std::ptr::eq(self, guard()) {
            save();
        }
    }

    /// The strikes counted: whether a ban started.
    fn count(&self, ip: &str, weight: f64, path: &str, t: u64) -> bool {
        let Ok(mut clients) = self.clients.lock() else { return false };
        // (A scan of a million addresses would fill memory: the oldest forgotten past this many.)
        if clients.len() > 50_000 {
            let cut = t.saturating_sub(FADE as u64);
            clients.retain(|_, c| c.at > cut || c.banned_until > t);
        }
        let c = clients.entry(ip.to_string()).or_default();
        let faded = (t.saturating_sub(c.at)) as f64 / FADE;
        c.strikes = (c.strikes * (1.0 - faded).max(0.0)) + weight;
        c.at = t;
        c.last = path.chars().take(200).collect();
        if c.strikes >= BAN_AT && c.banned_until <= t {
            let length = (FIRST_BAN << c.bans.min(10)).min(LONGEST_BAN);
            c.bans += 1;
            c.banned_until = t + length;
            c.strikes = 0.0;
            tracing::warn!(client = ip, minutes = length / 60, last = %c.last, "shut out a scanner");
            return true;
        }
        false
    }

    /// The clients shut out now: address, seconds left, bans so far, what it asked for last.
    pub fn bans(&self) -> Vec<(String, u64, u32, String)> {
        let t = now();
        let Ok(clients) = self.clients.lock() else { return vec![] };
        let mut out: Vec<_> = clients.iter().filter(|(_, c)| c.banned_until > t).map(|(ip, c)| (ip.clone(), c.banned_until - t, c.bans, c.last.clone())).collect();
        out.sort_by_key(|b| std::cmp::Reverse(b.1));
        out
    }

    /// Let `ip` in again, its strikes and bans forgotten.
    pub fn forgive(&self, ip: &str) -> bool {
        let gone = self.clients.lock().map(|mut c| c.remove(ip).is_some()).unwrap_or(false);
        if gone && std::ptr::eq(self, guard()) {
            save();
        }
        gone
    }
}

/// What to answer a request before anything else runs: 403 for a client shut out, 404 for a probe (counted), or
/// nothing. For the Bun front and the core alike.
pub fn gate(peer: Option<IpAddr>, headers: &axum::http::HeaderMap, path: &str) -> Option<u16> {
    if !ON.load(Ordering::Relaxed) {
        return None;
    }
    let ip = crate::security::client_ip(peer, headers)?;
    if local(&ip) {
        return None;
    }
    if guard().banned(&ip).is_some() {
        return Some(403);
    }
    if probe(path) {
        guard().strike(&ip, PROBE, path);
        return Some(404);
    }
    None
}

/// After an answer: a 404 the client asked for counts (not a page's picture or style).
pub fn answered(peer: Option<IpAddr>, headers: &axum::http::HeaderMap, path: &str, status: u16) {
    if status != 404 || !ON.load(Ordering::Relaxed) || subresource(headers, path) {
        return;
    }
    if let Some(ip) = crate::security::client_ip(peer, headers) {
        guard().strike(&ip, MISS, path);
    }
}

/// The core's outermost layer: shut-out clients and probes answered before anything runs (and not logged per request).
pub async fn layer(request: axum::http::Request<axum::body::Body>, next: axum::middleware::Next) -> axum::response::Response {
    use axum::response::IntoResponse;
    let peer = request.extensions().get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|c| c.0.ip());
    let path = request.uri().path().to_string();
    if let Some(status) = gate(peer, request.headers(), &path) {
        return (axum::http::StatusCode::from_u16(status).unwrap_or(axum::http::StatusCode::NOT_FOUND), "").into_response();
    }
    let headers = request.headers().clone();
    let response = next.run(request).await;
    answered(peer, &headers, &path, response.status().as_u16());
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_only_a_scanner_asks_for() {
        for p in [
            "/.env", "/.git/config", "/wp-json/atarim/v1/db/vc", "/wp-login.php", "/actuator/env", "/message-api/actuator/env",
            "/artemis/actuator/env", "/Jenkinsfile", "/credentials", "/wgetrc", "/psql_history", "/node_repl_history", "/cgi-bin/luci",
            "/vendor/phpunit/phpunit/src/Util/PHP/eval-stdin.php", "/lib/phpunit/x", "/xmlrpc.php", "/.aws/credentials", "/backup.sql",
        ] {
            assert!(probe(p), "{p} is a probe");
        }
        for p in ["/", "/vendor/react.js", "/api/collections/posts/records", "/_/", "/.well-known/acme-challenge/x", "/docs/actuators", "/pages/history", "/assets/app.js", "/manifest.json", "/api/health"] {
            assert!(!probe(p), "{p} is not a probe");
        }
    }

    #[test]
    fn strikes_add_up_to_a_ban_that_grows_and_fade_with_time() {
        let g = Guard::default();
        let ip = "203.0.113.9";
        g.strike_at(ip, PROBE, "/.env", 1000);
        g.strike_at(ip, PROBE, "/.git/config", 1000);
        assert!(g.clients.lock().unwrap()[ip].banned_until == 0, "two probes are not yet a ban");
        g.strike_at(ip, PROBE, "/wp-login.php", 1000);
        assert_eq!(g.clients.lock().unwrap()[ip].banned_until, 1000 + FIRST_BAN);
        // Back after the ban, scanning again: twice as long.
        for _ in 0..3 {
            g.strike_at(ip, PROBE, "/.env", 1000 + FIRST_BAN + 1);
        }
        assert_eq!(g.clients.lock().unwrap()[ip].bans, 2);
        assert_eq!(g.clients.lock().unwrap()[ip].banned_until, 1000 + FIRST_BAN + 1 + 2 * FIRST_BAN);
        // Strikes spread over time fade: a missing page now and then never adds up.
        let other = "198.51.100.7";
        for i in 0..100 {
            g.strike_at(other, MISS, "/old-page", 5000 + i * 120);
        }
        assert_eq!(g.clients.lock().unwrap()[other].banned_until, 0);
        // The local network is never counted.
        for _ in 0..10 {
            g.strike_at("192.168.1.20", PROBE, "/.env", 9000);
        }
        assert!(g.clients.lock().unwrap().get("192.168.1.20").is_none());
    }

    #[test]
    fn a_pages_pictures_count_for_nothing() {
        let mut h = axum::http::HeaderMap::new();
        assert!(subresource(&h, "/img/missing.png"));
        h.insert("sec-fetch-dest", "image".parse().unwrap());
        assert!(subresource(&h, "/img/missing"));
        h.insert("sec-fetch-dest", "document".parse().unwrap());
        assert!(!subresource(&h, "/old-page"));
    }
}
