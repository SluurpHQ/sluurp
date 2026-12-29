//! Rate limits: how many requests of a kind, from whom, per window.
//!
//! Rules are an ordered list, and the first that matches a request is the
//! one that counts it. A rule names a path pattern, optionally the methods,
//! who it is about (guests, signed-in callers, or anyone), and a maximum per
//! window. Over the maximum, the request is answered 429 with `Retry-After`
//! and goes no further.
//!
//! # Counting
//!
//! Fixed windows, in memory, per rule and per caller. A caller is their
//! address, or for a rule about signed-in callers the identity their token
//! claims together with the address. The claim is not verified here, which
//! is why the address stays in the key: a forged token that names somebody
//! else only ever spends its own address's budget.
//!
//! Fixed windows allow a burst of twice the maximum across a boundary. That
//! is the known cost of the simplest counter there is, and it is the right
//! trade for a limit whose job is to make guessing passwords slow rather
//! than to meter anything to the request.
//!
//! # Off by default
//!
//! A school behind one router, or a test suite on one machine, is hundreds
//! of sign-ins from one address. A default limit would lock out the first
//! and break the second without either having asked for it, so the rules
//! start empty and the dashboard offers sensible ones to switch on.

use crate::error::{Error, Result};
use crate::projects::Projects;
use axum::extract::State;
use axum::http::{HeaderValue, Request, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// Where the rules are kept, in the control project's settings.
pub const SETTING: &str = "rate_limits";

/// Who a rule is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Audience {
    #[default]
    All,
    Guest,
    Signed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rule {
    /// What it is for, in words: "sign-in attempts".
    #[serde(default)]
    pub label: String,
    /// `/api/collections/*/auth-with-password`. `*` is one segment; `**` at
    /// the end is everything below.
    pub path: String,
    /// Upper-case methods. Empty is every method.
    #[serde(default)]
    pub methods: Vec<String>,
    #[serde(default)]
    pub audience: Audience,
    pub max: u32,
    /// Seconds.
    pub window: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub rules: Vec<Rule>,
    /// Scanners shut out (see `guard`): on unless turned off.
    #[serde(default = "on")]
    pub scanners: bool,
}
fn on() -> bool {
    true
}
impl Default for Limits {
    fn default() -> Self {
        Limits { enabled: false, rules: Vec::new(), scanners: true }
    }
}

impl Limits {
    /// Refuse a configuration that could not do what it says.
    pub fn validate(&self) -> Result<()> {
        for (i, rule) in self.rules.iter().enumerate() {
            let n = i + 1;
            if !rule.path.starts_with('/') {
                return Err(Error::bad(format!("rule {n}: a path starts with /")));
            }
            if rule.max == 0 {
                return Err(Error::bad(format!(
                    "rule {n}: a maximum of 0 refuses everything; remove the path from the app instead"
                )));
            }
            if rule.window == 0 || rule.window > 24 * 60 * 60 {
                return Err(Error::bad(format!(
                    "rule {n}: the window is between 1 second and a day"
                )));
            }
            if rule.path.contains("**") && !rule.path.ends_with("**") {
                return Err(Error::bad(format!("rule {n}: ** only goes at the end")));
            }
        }
        Ok(())
    }

    /// Rules worth starting from: slow down password guessing and email
    /// floods, and put a generous ceiling on everything else.
    pub fn suggested() -> Vec<Rule> {
        vec![
            Rule {
                label: "sign-in attempts".into(),
                path: "/api/collections/*/auth-with-password".into(),
                methods: vec!["POST".into()],
                audience: Audience::Guest,
                max: 10,
                window: 60,
            },
            Rule {
                label: "emails sent on request".into(),
                path: "/api/collections/*/request-**".into(),
                methods: vec!["POST".into()],
                audience: Audience::Guest,
                max: 5,
                window: 300,
            },
            Rule {
                label: "everything else".into(),
                path: "/api/**".into(),
                methods: vec![],
                audience: Audience::All,
                max: 600,
                window: 60,
            },
        ]
    }
}

/// Does `path` fit `pattern`?
pub fn matches(pattern: &str, path: &str) -> bool {
    let mut wanted = pattern.trim_end_matches('/').split('/');
    let mut given = path.trim_end_matches('/').split('/');
    loop {
        match (wanted.next(), given.next()) {
            (Some("**"), _) => return true,
            // A trailing wildcard inside a segment: `request-**`.
            (Some(w), Some(g)) if w.ends_with("**") => return g.starts_with(&w[..w.len() - 2]),
            (Some("*"), Some(_)) => continue,
            (Some(w), Some(g)) if w == g => continue,
            (None, None) => return true,
            _ => return false,
        }
    }
}

pub struct Limiter {
    projects: Arc<Projects>,
    limits: RwLock<Option<Limits>>,
    /// (rule, caller) -> (window start, count)
    hits: Hits,
}

impl Limiter {
    pub fn new(projects: Arc<Projects>) -> Arc<Limiter> {
        Arc::new(Limiter {
            projects,
            limits: RwLock::new(None),
            hits: Mutex::new(HashMap::new()),
        })
    }

    /// The rules in force, read from storage the first time they are needed.
    async fn current(&self) -> Limits {
        if let Some(limits) = self.limits.read().expect("limits").clone() {
            return limits;
        }
        let loaded = match self.projects.control().await {
            Ok(control) => control
                .setting(SETTING)
                .await
                .ok()
                .flatten()
                .and_then(|raw| serde_json::from_str(&raw).ok())
                .unwrap_or_default(),
            // No control project to read: no limits, rather than no server.
            Err(_) => Limits::default(),
        };
        *self.limits.write().expect("limits") = Some(loaded.clone());
        crate::guard::set_enabled(loaded.scanners);
        loaded
    }

    /// Replace the rules, and forget every count: a changed rule's old
    /// counts are counts of something else.
    pub fn set(&self, limits: Limits) {
        crate::guard::set_enabled(limits.scanners);
        *self.limits.write().expect("limits") = Some(limits);
        self.hits.lock().expect("hits").clear();
    }

    pub async fn get(&self) -> Limits {
        self.current().await
    }

    fn count(&self, rule: usize, caller: String, max: u32, window: u32, now: u64) -> Option<u64> {
        count(&self.hits, rule, caller, max, window, now)
    }
}

type Hits = Mutex<HashMap<(usize, String), (u64, u32)>>;

/// Count one request. `Some(seconds)` means refuse it, and when to try again.
fn count(hits: &Hits, rule: usize, caller: String, max: u32, window: u32, now: u64) -> Option<u64> {
    {
        let mut hits = hits.lock().expect("hits");
        // Stale windows are dropped now and then, so a scan of addresses
        // cannot grow the map for ever.
        if hits.len() > 50_000 {
            hits.retain(|_, (start, _)| now < *start + u64::from(window));
        }
        let start = now - now % u64::from(window);
        let entry = hits.entry((rule, caller)).or_insert((start, 0));
        if entry.0 != start {
            *entry = (start, 0);
        }
        entry.1 += 1;
        (entry.1 > max).then(|| start + u64::from(window) - now)
    }
}

/// The middleware: find the first rule, count, refuse if over.
pub async fn enforce(
    State(limiter): State<Arc<Limiter>>,
    request: Request<axum::body::Body>,
    next: Next,
) -> Response {
    let limits = limiter.current().await;
    if !limits.enabled || limits.rules.is_empty() {
        return next.run(request).await;
    }
    let path = request.uri().path();
    let method = request.method().as_str();
    let who = crate::metrics::claimed(&request);
    // (Each client by its own address, behind Caddy or Cloudflare too: not one bucket for all of them.)
    let peer = request.extensions().get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|info| info.0.ip());
    let ip = crate::security::client_ip(peer, request.headers()).unwrap_or_default();

    let found = limits.rules.iter().enumerate().find(|(_, rule)| {
        matches(&rule.path, path)
            && (rule.methods.is_empty() || rule.methods.iter().any(|m| m == method))
            && match rule.audience {
                Audience::All => true,
                Audience::Guest => who.is_none(),
                Audience::Signed => who.is_some(),
            }
    });
    if let Some((index, rule)) = found {
        let caller = match &who {
            Some(who) => format!("{ip}|{who}"),
            None => ip,
        };
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if let Some(wait) = limiter.count(index, caller, rule.max, rule.window, now) {
            let mut response = (
                StatusCode::TOO_MANY_REQUESTS,
                axum::Json(serde_json::json!({
                    "status": 429,
                    "message": format!("Too many requests. Try again in {wait} seconds."),
                })),
            )
                .into_response();
            if let Ok(value) = HeaderValue::from_str(&wait.max(1).to_string()) {
                response.headers_mut().insert("retry-after", value);
            }
            return response;
        }
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn patterns_match_by_segment() {
        assert!(matches(
            "/api/collections/*/auth-with-password",
            "/api/collections/users/auth-with-password"
        ));
        assert!(!matches(
            "/api/collections/*/auth-with-password",
            "/api/collections/users/records"
        ));
        assert!(matches("/api/**", "/api/collections/users/records"));
        assert!(!matches("/api/**", "/_/"));
        assert!(matches(
            "/api/collections/*/request-**",
            "/api/collections/users/request-password-reset"
        ));
        assert!(!matches(
            "/api/collections/*/request-**",
            "/api/collections/users/records"
        ));
        assert!(matches("/api/health", "/api/health/"));
    }

    #[test]
    fn a_window_counts_to_its_maximum_and_then_says_how_long() {
        let hits: Hits = Mutex::new(HashMap::new());
        for _ in 0..3 {
            assert_eq!(count(&hits, 0, "a".into(), 3, 60, 120), None);
        }
        assert_eq!(count(&hits, 0, "a".into(), 3, 60, 130), Some(50));
        // Somebody else has their own budget, and a new window starts over.
        assert_eq!(count(&hits, 0, "b".into(), 3, 60, 130), None);
        assert_eq!(count(&hits, 0, "a".into(), 3, 60, 180), None);
    }

    #[test]
    fn nonsense_is_refused() {
        let bad = |rule: Rule| {
            Limits {
                enabled: true,
                rules: vec![rule],
                scanners: true,
            }
            .validate()
            .is_err()
        };
        let base = Limits::suggested()[0].clone();
        assert!(bad(Rule {
            max: 0,
            ..base.clone()
        }));
        assert!(bad(Rule {
            window: 0,
            ..base.clone()
        }));
        assert!(bad(Rule {
            path: "api/x".into(),
            ..base.clone()
        }));
        assert!(bad(Rule {
            path: "/api/**/x".into(),
            ..base.clone()
        }));
        assert!(
            Limits {
                enabled: true,
                rules: Limits::suggested(),
                scanners: true,
            }
            .validate()
            .is_ok()
        );
    }
}
