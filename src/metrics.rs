//! What the server is doing, for whoever has to keep it running.
//!
//! Kept in memory as per-minute buckets and flushed to the control-plane
//! project once a minute, so a dashboard has history across a restart without
//! anyone running a time-series database next to a single binary. Old buckets
//! are pruned, so the table cannot grow without bound.
//!
//! Everything here is deliberately cheap: counters are atomics, the bucket
//! ring is a short deque behind one mutex, and nothing touches the database on
//! the request path.

use crate::error::Result;
use crate::storage::Storage;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, VecDeque};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How much per-minute history to hold in memory.
const BUCKETS: usize = 180;

/// How long persisted buckets are kept.
const RETAIN_DAYS: i64 = 14;

/// Request logs are kept for a week: long enough to answer "what happened on
/// Tuesday", short enough that a busy server's log is not most of its disk.
pub const LOG_RETAIN_DAYS: u64 = 7;

/// Where the database's entries begin: older ones are in the archive.
pub fn log_cutoff() -> String {
    crate::sys::rfc3339(SystemTime::now() - Duration::from_secs(LOG_RETAIN_DAYS * 24 * 60 * 60))
}

/// Requests held in memory between flushes, at most.
const MAX_PENDING_LOGS: usize = 20_000;

/// One request, as the log keeps it.
///
/// The path is kept without its query string: a query can carry a token (a
/// browser cannot put a header on a WebSocket or an event stream), and a log
/// is the last place one should end up. `who` is the identity the request
/// *claimed*, read from its token without checking the signature, because
/// the log is for finding a request, not for trusting it; a forged token
/// shows up here with whatever name it forged, and was refused anyway.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct LogEntry {
    #[serde(default)]
    pub id: i64,
    pub time: String,
    pub method: String,
    pub path: String,
    pub status: u16,
    pub ms: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ip: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub who: Option<String>,
}

/// What a log listing asks for. Every part is optional.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct LogQuery {
    /// `2xx`, `4xx`, `5xx`, or an exact status.
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub method: Option<String>,
    /// Part of the path.
    #[serde(default)]
    pub q: Option<String>,
    /// A search in the Logs query language (see `log_query`):
    /// `status:5xx and path:/api/*`.
    #[serde(default, rename = "where")]
    pub filter: Option<String>,
    /// The window, RFC 3339: from (inclusive) and to (exclusive). Reaching
    /// back past the database's week reads the archived days as well.
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub to: Option<String>,
    /// Page backwards from this entry's id.
    #[serde(default)]
    pub before: Option<i64>,
    #[serde(default)]
    pub limit: Option<u32>,
}

/// Distinct route labels tracked before new ones are folded into "other",
/// so a scan of random paths cannot grow the map without bound.
const MAX_ROUTES: usize = 48;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Bucket {
    /// Unix minute this covers.
    pub minute: i64,
    pub requests: u64,
    pub errors: u64,
    /// Summed so an average can be derived without storing every sample.
    pub latency_ms_total: u64,
    pub latency_ms_max: u64,
}

impl Bucket {
    pub fn average_ms(&self) -> f64 {
        if self.requests == 0 {
            0.0
        } else {
            self.latency_ms_total as f64 / self.requests as f64
        }
    }
}

pub struct Metrics {
    /// Requests seen since the last flush, waiting to be written as logs.
    pending_logs: Mutex<Vec<LogEntry>>,
    started: Instant,
    requests: AtomicU64,
    errors: AtomicU64,
    rejected: AtomicU64,
    auth_failures: AtomicU64,
    buckets: Mutex<VecDeque<Bucket>>,
    /// The last ten minutes second by second, for the dashboard's live charts: in memory only.
    seconds: Mutex<VecDeque<Bucket>>,
    routes: Mutex<BTreeMap<String, u64>>,
}

/// How many seconds the live charts can look back.
const SECONDS: usize = 600;

impl Default for Metrics {
    fn default() -> Self {
        Metrics {
            pending_logs: Mutex::new(Vec::new()),
            started: Instant::now(),
            requests: AtomicU64::new(0),
            errors: AtomicU64::new(0),
            rejected: AtomicU64::new(0),
            auth_failures: AtomicU64::new(0),
            buckets: Mutex::new(VecDeque::new()),
            seconds: Mutex::new(VecDeque::new()),
            routes: Mutex::new(BTreeMap::new()),
        }
    }
}

fn current_minute() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64 / 60)
        .unwrap_or(0)
}

/// Reduce a path to a bounded label.
///
/// `/api/collections/absences/records/abc123` becomes
/// `/api/collections/:name/records`, so the map is keyed by shape rather than
/// by every id that has ever been fetched.
pub fn route_label(path: &str) -> String {
    let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
    match parts.as_slice() {
        [] => "/".to_string(),
        ["api", "collections"] => "/api/collections".to_string(),
        ["api", "collections", _] => "/api/collections/:name".to_string(),
        ["api", "collections", _, tail @ ..] => {
            format!("/api/collections/:name/{}", tail.first().unwrap_or(&""))
        }
        ["api", "files", ..] => "/api/files/:record".to_string(),
        ["api", "hooks", ..] => "/api/hooks/git/:app".to_string(),
        ["api", rest @ ..] => format!("/api/{}", rest.join("/")),
        ["_", ..] => "/_/ (admin)".to_string(),
        ["_sluurp", ..] => "/_sluurp (dev)".to_string(),
        _ => "/ (app)".to_string(),
    }
}

impl Metrics {
    pub fn new() -> std::sync::Arc<Metrics> {
        std::sync::Arc::new(Metrics::default())
    }

    /// Record one finished request.
    pub fn record(&self, route: &str, status: u16, elapsed: Duration) {
        self.requests.fetch_add(1, Ordering::Relaxed);
        if status >= 500 {
            self.errors.fetch_add(1, Ordering::Relaxed);
        } else if status >= 400 {
            self.rejected.fetch_add(1, Ordering::Relaxed);
            if status == 401 || status == 403 {
                self.auth_failures.fetch_add(1, Ordering::Relaxed);
            }
        }

        let ms = elapsed.as_millis() as u64;
        let minute = current_minute();
        {
            let mut buckets = self.buckets.lock().expect("metrics buckets");
            if buckets.back().map(|b| b.minute) != Some(minute) {
                buckets.push_back(Bucket {
                    minute,
                    ..Default::default()
                });
                while buckets.len() > BUCKETS {
                    buckets.pop_front();
                }
            }
            let current = buckets.back_mut().expect("just pushed");
            current.requests += 1;
            if status >= 500 {
                current.errors += 1;
            }
            current.latency_ms_total += ms;
            current.latency_ms_max = current.latency_ms_max.max(ms);
        }
        {
            // The same, a second at a time (`minute` holds the Unix second here).
            let second = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
            let mut seconds = self.seconds.lock().expect("metrics seconds");
            if seconds.back().map(|b| b.minute) != Some(second) {
                seconds.push_back(Bucket { minute: second, ..Default::default() });
                while seconds.len() > SECONDS {
                    seconds.pop_front();
                }
            }
            let current = seconds.back_mut().expect("just pushed");
            current.requests += 1;
            if status >= 500 {
                current.errors += 1;
            }
            current.latency_ms_total += ms;
            current.latency_ms_max = current.latency_ms_max.max(ms);
        }

        let mut routes = self.routes.lock().expect("metrics routes");
        if routes.len() >= MAX_ROUTES && !routes.contains_key(route) {
            *routes.entry("other".to_string()).or_insert(0) += 1;
        } else {
            *routes.entry(route.to_string()).or_insert(0) += 1;
        }
    }

    pub fn uptime(&self) -> Duration {
        self.started.elapsed()
    }

    pub fn totals(&self) -> Totals {
        Totals {
            requests: self.requests.load(Ordering::Relaxed),
            errors: self.errors.load(Ordering::Relaxed),
            rejected: self.rejected.load(Ordering::Relaxed),
            auth_failures: self.auth_failures.load(Ordering::Relaxed),
        }
    }

    /// The seconds after `since` (Unix seconds) that saw requests; a second with none is not listed.
    pub fn seconds_since(&self, since: i64) -> Vec<Bucket> {
        self.seconds.lock().expect("metrics seconds").iter().filter(|b| b.minute > since).cloned().collect()
    }

    pub fn buckets(&self) -> Vec<Bucket> {
        self.buckets
            .lock()
            .expect("metrics buckets")
            .iter()
            .cloned()
            .collect()
    }

    pub fn routes(&self) -> Vec<(String, u64)> {
        let routes = self.routes.lock().expect("metrics routes");
        let mut out: Vec<(String, u64)> = routes.iter().map(|(k, v)| (k.clone(), *v)).collect();
        out.sort_by_key(|(_, count)| std::cmp::Reverse(*count));
        out
    }

    /// Write completed buckets to the control project and prune old ones.
    ///
    /// The bucket still being filled is skipped, so a flush never records a
    /// partial minute that a later flush would have to correct.
    /// Keep one request for the log. Nothing is written here: the request
    /// path does not touch the database.
    pub fn log(&self, entry: LogEntry) {
        // For log files and collectors (see `main::logging`); kept out of
        // the console, where a line per request would drown everything else.
        tracing::info!(
            target: "sluurp::http",
            method = %entry.method,
            path = %entry.path,
            status = entry.status,
            ms = entry.ms,
            ip = entry.ip.as_deref().unwrap_or(""),
            who = entry.who.as_deref().unwrap_or(""),
            "request"
        );
        let mut pending = self.pending_logs.lock().expect("logs");
        // A flush that cannot run (the control project unreachable) must not
        // let this grow without bound; the oldest go first.
        if pending.len() >= MAX_PENDING_LOGS {
            pending.drain(..MAX_PENDING_LOGS / 10);
        }
        pending.push(entry);
    }

    /// Write the waiting logs, and move the ones past the database's week
    /// to the archive (see `log_archive`), whose oldest days go.
    pub async fn flush_logs(&self, db: &dyn Storage, archive: &std::path::Path) -> Result<usize> {
        let waiting: Vec<LogEntry> = std::mem::take(&mut *self.pending_logs.lock().expect("logs"));
        let written = waiting.len();
        if written > 0 {
            db.put_logs(waiting).await?;
        }
        let old = db.take_logs(&log_cutoff()).await?;
        if !old.is_empty() {
            let dir = archive.to_path_buf();
            tokio::task::spawn_blocking(move || -> Result<()> {
                crate::log_archive::append(&dir, &old)?;
                let oldest = crate::sys::rfc3339(
                    SystemTime::now()
                        - Duration::from_secs(crate::log_archive::ARCHIVE_DAYS * 86_400),
                );
                crate::log_archive::prune(&dir, oldest.get(..10).unwrap_or(""))?;
                Ok(())
            })
            .await
            .map_err(|e| crate::error::Error::Other(e.into()))??;
        }
        Ok(written)
    }

    pub async fn flush(&self, db: &dyn Storage) -> Result<usize> {
        let minute = current_minute();
        let complete: Vec<Bucket> = self
            .buckets()
            .into_iter()
            .filter(|b| b.minute < minute)
            .collect();
        if complete.is_empty() {
            return Ok(0);
        }
        let written = complete.len();
        db.put_metrics(complete).await?;
        db.prune_metrics(minute - RETAIN_DAYS * 24 * 60).await?;
        Ok(written)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Totals {
    pub requests: u64,
    pub errors: u64,
    pub rejected: u64,
    #[serde(rename = "authFailures")]
    pub auth_failures: u64,
}

// ------------------------------------------------------------ middleware

use axum::extract::State;
use axum::http::Request;
use axum::middleware::Next;
use axum::response::Response;

/// Time every request and fold it into the current bucket.
pub async fn track(
    State(metrics): State<std::sync::Arc<Metrics>>,
    request: Request<axum::body::Body>,
    next: Next,
) -> Response {
    let route = route_label(request.uri().path());
    let method = request.method().to_string();
    let path = request.uri().path().to_string();
    // (Behind Caddy, Cloudflare or this server's own Bun front, the client they forwarded for.)
    let peer = request.extensions().get::<axum::extract::ConnectInfo<std::net::SocketAddr>>().map(|info| info.0.ip());
    let ip = crate::security::client_ip(peer, request.headers());
    let who = claimed(&request);
    let started = Instant::now();
    let response = next.run(request).await;
    let elapsed = started.elapsed();
    let status = response.status().as_u16();
    metrics.record(&route, status, elapsed);
    metrics.log(LogEntry {
        id: 0,
        time: crate::sys::rfc3339(SystemTime::now()),
        method,
        path,
        status,
        ms: elapsed.as_millis() as u64,
        ip,
        who,
    });
    response
}

/// Who a request says it is: `collection/id` from its token, unverified.
pub fn claimed(request: &Request<axum::body::Body>) -> Option<String> {
    let token = request
        .headers()
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .map(crate::auth::token_from_header)
        .filter(|t| !t.is_empty())
        .or_else(|| {
            request.uri().query().and_then(|q| {
                q.split('&')
                    .find_map(|pair| pair.strip_prefix("token="))
                    .map(str::to_string)
            })
        })?;
    let claims = crate::auth::peek_claims(&token).ok()?;
    Some(format!("{}/{}", claims.col, claims.sub))
}

/// Persist completed buckets once a minute, for as long as the server runs.
pub fn spawn_flusher(
    metrics: std::sync::Arc<Metrics>,
    projects: std::sync::Arc<crate::projects::Projects>,
) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(60));
        // The first tick fires immediately; skip it so the opening minute is
        // allowed to finish before it is written.
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let Ok(control) = projects.control().await else {
                continue;
            };
            if let Err(e) = metrics.flush(control.as_ref()).await {
                tracing::warn!("could not persist metrics: {e}");
            }
            if let Err(e) = metrics
                .flush_logs(control.as_ref(), &projects.logs_dir())
                .await
            {
                tracing::warn!("could not persist request logs: {e}");
            }
        }
    });
}
