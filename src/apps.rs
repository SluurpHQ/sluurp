//! Apps: the binding between a frontend, the data it may touch, and the name
//! it answers to.
//!
//! Until now a bundle was served and the *client* chose which project it
//! addressed, through `?project=` or a header. Rules still applied, so nothing
//! leaked to an unauthenticated caller, but the arrangement was backwards: an
//! app's own pages could name a project that was none of their business.
//!
//! An app fixes that. It binds a name to exactly one project and one channel,
//! and optionally to a hostname. When a request arrives on an app's host, the
//! project is **taken from the app, not from the request** — a page served at
//! `school.example.com` can only ever reach the school's data, whatever it
//! puts in the query string.
//!
//! Explicit project selection still works where no app claims the host, which
//! is what keeps the admin UI and a plain `--public` directory usable.

use crate::error::{Error, Result};
use crate::schema::validate_ident;
use crate::storage::Storage;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::RwLock;
use std::time::{Duration, Instant};

/// How long the host map is trusted before it is read again.
///
/// Short, because it decides which data an app can reach: adding an app should
/// take effect promptly, and a removed one should stop resolving promptly.
const CACHE_TTL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct App {
    pub name: String,
    /// The project this app's data lives in. Not negotiable per request.
    pub project: String,
    /// The channel whose bundle is served for this app.
    pub channel: String,
    /// Hostname this app answers on. Absent means it is only reachable as the
    /// server's default app.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// Whether a stranger may open an account in this app's project.
    ///
    /// On the app rather than on the collection because it is a decision
    /// about the product, not about a table: "can people sign themselves up"
    /// is the same question whether the accounts are called users, staff or
    /// members, and an app that binds a frontend to a project is the thing
    /// that has an answer to it.
    #[serde(default)]
    pub signups: crate::invites::Signups,
    pub created_at: String,
}

pub fn validate(app: &App) -> Result<()> {
    // A name, never an identifier: hyphens as in hostnames (school-staging), unlike a project's.
    let name = &app.name;
    if name.is_empty() || name.len() > 64 || !name.starts_with(|c: char| c.is_ascii_lowercase()) || !name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-') {
        return Err(Error::bad(format!("an app's name is 1-64 of a-z, 0-9, - and _, starting with a letter: {name:?}")));
    }
    validate_ident("project", &app.project)?;
    if app.channel.trim().is_empty() {
        return Err(Error::bad("an app needs a channel to serve"));
    }
    if let Some(host) = &app.host {
        if host.trim().is_empty() {
            return Err(Error::bad("host cannot be empty; omit it instead"));
        }
        if host.contains('/') || host.contains(' ') {
            return Err(Error::bad(format!("{host:?} is not a hostname")));
        }
    }
    Ok(())
}

/// Reduce a `Host` header to something comparable.
///
/// The port is dropped so the same app resolves on 8090 in development and 443
/// in production, and case is normalised because hostnames are case
/// insensitive while a map lookup is not.
pub fn normalize_host(raw: &str) -> String {
    let host = raw.split(',').next().unwrap_or(raw).trim();
    // An IPv6 literal keeps its brackets; only a trailing :port is removed.
    let without_port = match host.rfind(':') {
        Some(at)
            if !host[at + 1..].contains(']')
                && host[at + 1..].chars().all(|c| c.is_ascii_digit()) =>
        {
            &host[..at]
        }
        _ => host,
    };
    without_port.trim_end_matches('.').to_ascii_lowercase()
}

/// A host map, with the generation and moment it was built from.
struct Snapshot {
    generation: u64,
    built: Instant,
    hosts: HashMap<String, App>,
}

/// Host to app, cached so the decision costs nothing per request.
#[derive(Default)]
pub struct Registry {
    cached: RwLock<Option<Snapshot>>,
}

impl Registry {
    pub fn new() -> std::sync::Arc<Registry> {
        std::sync::Arc::new(Registry::default())
    }

    /// Drop the cache, so the next lookup reads through.
    pub fn invalidate(&self) {
        *self.cached.write().expect("app registry") = None;
    }

    async fn hosts(&self, control: &dyn Storage) -> HashMap<String, App> {
        let generation = control.apps_generation();

        // Two conditions, for two different kinds of staleness. The generation
        // catches a change made by this process, so registering an app takes
        // effect at once rather than after the TTL. The TTL catches a change
        // made by another node, which this process cannot observe directly.
        if let Some(snapshot) = self.cached.read().expect("app registry").as_ref()
            && snapshot.generation == generation
            && snapshot.built.elapsed() < CACHE_TTL
        {
            return snapshot.hosts.clone();
        }

        let map: HashMap<String, App> = control
            .apps()
            .await
            .unwrap_or_default()
            .into_iter()
            .filter_map(|app| app.host.clone().map(|h| (normalize_host(&h), app)))
            .collect();
        *self.cached.write().expect("app registry") = Some(Snapshot {
            generation,
            built: Instant::now(),
            hosts: map.clone(),
        });
        map
    }

    /// The app claiming this `Host` header, if any.
    pub async fn resolve(&self, control: &dyn Storage, host: Option<&str>) -> Option<App> {
        let host = normalize_host(host?);
        self.hosts(control).await.get(&host).cloned()
    }
}
