//! Watches: the server's own measures (see `metrics`) looked at once a minute, and an alert when one of them
//! is out of the ordinary — mean or slowest response time, requests, errors, the share that failed:
//!
//! - over a line: `{ "measure": "avgMs", "minutes": 5, "above": 200 }`, the mean response time over the
//!   last five minutes above 200 ms;
//! - unusual: `{ "measure": "errors", "minutes": 5, "unusual": true }`, more than three standard deviations
//!   over what the hour before it was, a minute at a time.
//!
//! A watch that fires raises an `alert` (logged, and an event any agent can hear: see `events`) and mails
//! the address set with the watches. Once: it fires again only after it has been back to ordinary.
//! Kept in the default project's settings, set on the System screen (`/api/admin/watches`).

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::metrics::{Bucket, Metrics};

pub const SETTING: &str = "watches";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Watches {
    /// Where an alert is mailed; none, it is only raised.
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub rules: Vec<Rule>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Rule {
    /// `avgMs`, `maxMs`, `requests`, `errors` (a minute's, averaged over the minutes) or `errorRate` (%).
    pub measure: String,
    /// Over how many of the last whole minutes.
    #[serde(default = "five")]
    pub minutes: u32,
    /// Fires above this.
    #[serde(default)]
    pub above: Option<f64>,
    /// Fires when far over the hour before (three standard deviations).
    #[serde(default)]
    pub unusual: bool,
}
fn five() -> u32 {
    5
}

/// A measure over some minutes.
fn value(measure: &str, minutes: &[Bucket]) -> f64 {
    if minutes.is_empty() {
        return 0.0;
    }
    let requests: u64 = minutes.iter().map(|b| b.requests).sum();
    let errors: u64 = minutes.iter().map(|b| b.errors).sum();
    match measure {
        "avgMs" => {
            if requests == 0 { 0.0 } else { minutes.iter().map(|b| b.latency_ms_total).sum::<u64>() as f64 / requests as f64 }
        }
        "maxMs" => minutes.iter().map(|b| b.latency_ms_max).max().unwrap_or(0) as f64,
        "requests" => requests as f64 / minutes.len() as f64,
        "errors" => errors as f64 / minutes.len() as f64,
        "errorRate" => if requests == 0 { 0.0 } else { errors as f64 * 100.0 / requests as f64 },
        _ => 0.0,
    }
}

/// Whether a rule fires on these whole minutes (oldest first), and what it saw.
pub fn check(rule: &Rule, minutes: &[Bucket]) -> Option<(f64, String)> {
    let n = (rule.minutes.max(1) as usize).min(minutes.len());
    if n == 0 {
        return None;
    }
    let (before, window) = minutes.split_at(minutes.len() - n);
    let now = value(&rule.measure, window);
    if let Some(line) = rule.above
        && now > line
    {
        return Some((now, format!("{} over the last {} min is {:.1}, above {}", rule.measure, n, now, line)));
    }
    if rule.unusual {
        let hour: Vec<f64> = before.iter().rev().take(60).map(|b| value(&rule.measure, std::slice::from_ref(b))).collect();
        if hour.len() >= 10 {
            let mean = hour.iter().sum::<f64>() / hour.len() as f64;
            let sd = (hour.iter().map(|v| (v - mean).powi(2)).sum::<f64>() / hour.len() as f64).sqrt();
            if now > mean + 3.0 * sd.max(mean * 0.05).max(0.5) {
                return Some((now, format!("{} over the last {} min is {:.1}, unusual against {:.1} the hour before", rule.measure, n, now, mean)));
            }
        }
    }
    None
}

/// Look once a minute, for as long as the server runs.
pub fn spawn(metrics: Arc<Metrics>, projects: Arc<crate::projects::Projects>, sys: crate::sys::Sys) {
    let firing: Arc<Mutex<HashSet<String>>> = Arc::default();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_secs(60));
        ticker.tick().await;
        loop {
            ticker.tick().await;
            let Ok(control) = projects.control().await else { continue };
            let watches: Watches = control.setting(SETTING).await.ok().flatten().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
            if watches.rules.is_empty() {
                continue;
            }
            // Whole minutes only: the one under way would read low.
            let mut minutes = metrics.buckets();
            minutes.pop();
            for rule in &watches.rules {
                let key = serde_json::to_string(rule).unwrap_or_default();
                let fired = check(rule, &minutes);
                let was = firing.lock().expect("watches").contains(&key);
                match fired {
                    Some((now, said)) if !was => {
                        firing.lock().expect("watches").insert(key);
                        crate::events::alert(0, crate::projects::DEFAULT_PROJECT, "watch", &said, json!({ "measure": rule.measure, "value": now, "rule": rule }));
                        if !watches.email.trim().is_empty()
                            && let Ok(settings) = control.mail_settings().await
                            && settings.usable()
                        {
                            let letter = crate::mail::Letter { to: watches.email.trim().to_string(), subject: format!("Sluurp: {said}"), body: format!("{said}.\n\nSee the System screen of your Sluurp admin."), html: None };
                            if let Err(e) = sys.mailer.send(&settings, &letter).await {
                                tracing::warn!(error = %e, "watch alert not mailed");
                            }
                        }
                    }
                    None if was => {
                        firing.lock().expect("watches").remove(&key);
                    }
                    _ => {}
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn minute(requests: u64, errors: u64, ms: u64) -> Bucket {
        Bucket { minute: 0, requests, errors, latency_ms_total: ms * requests, latency_ms_max: ms }
    }

    #[test]
    fn a_line_and_the_unusual_fire() {
        let calm: Vec<Bucket> = (0..60).map(|i| minute(100, 0, 10 + i % 3)).collect();
        let above = Rule { measure: "avgMs".into(), minutes: 5, above: Some(200.0), unusual: false };
        assert!(check(&above, &calm).is_none());
        let mut slow = calm.clone();
        slow.extend((0..5).map(|_| minute(100, 0, 400)));
        assert!(check(&above, &slow).is_some());
        let unusual = Rule { measure: "errors".into(), minutes: 3, above: None, unusual: true };
        assert!(check(&unusual, &calm).is_none());
        let mut failing = calm.clone();
        failing.extend((0..3).map(|_| minute(100, 30, 10)));
        assert!(check(&unusual, &failing).unwrap().1.contains("unusual"));
    }
}
