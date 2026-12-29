//! Scheduled jobs: backups, and an app's own jobs.
//!
//! An app's jobs live in its `jobs/` directory, beside `functions/`, one
//! module each, saying when:
//!
//! ```js
//! // jobs/tidy-drafts.js
//! export const schedule = "0 6 * * 1-5";   // weekdays at 06:00 UTC
//! export default async function (ctx) { … }
//! ```
//!
//! A directory of their own rather than functions with a schedule: a
//! function is also an endpoint anybody may call, and a job should run when
//! the clock says and not when a stranger does. Nothing under `jobs/` is
//! served over HTTP.
//!
//! The schedule is read out of the source rather than by running the
//! module, so listing the jobs never executes an app's code. A job runs as
//! the system, with the same `ctx` a function gets and `CRON` as its method.
//!
//! The one built-in job is the backup: off until configured, then a schedule
//! and how many scheduled backups to keep.
//!
//! # The clock
//!
//! Standard five-field cron, in UTC: minute, hour, day of month, month, day
//! of week (0 is Sunday). `*`, `*/n`, `a-b`, `a-b/n` and lists, plus
//! `@hourly`, `@daily`, `@weekly` and `@monthly`. A ticker wakes on each
//! minute and runs whatever matches it; a server that was down for a minute
//! does not catch up on it, which is what cron has always done.
//!
//! One run of a job at a time: a run still going when its next minute comes
//! is not started again.

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};
use time::OffsetDateTime;

/// Where the backup job's settings live, in the control project.
pub const BACKUP_SETTING: &str = "backup_schedule";
/// The jobs switched off in the admin, by id: a JSON list.
pub const OFF_SETTING: &str = "crons_off";

/// Where an app's jobs live, in its bundle or directory.
pub const JOBS: &str = "jobs/";

/// The id of the built-in backup job.
pub const BACKUP_JOB: &str = "backup";

// ------------------------------------------------------------ schedules

#[derive(Debug, Clone, PartialEq)]
pub struct Schedule {
    minutes: Vec<bool>,
    hours: Vec<bool>,
    days: Vec<bool>,
    months: Vec<bool>,
    weekdays: Vec<bool>,
    /// Both day fields restricted: either may match, as cron has it.
    either_day: bool,
}

impl Schedule {
    pub fn parse(expression: &str) -> Result<Schedule> {
        let expression = match expression.trim() {
            "@hourly" => "0 * * * *",
            "@daily" | "@midnight" => "0 0 * * *",
            "@weekly" => "0 0 * * 0",
            "@monthly" => "0 0 1 * *",
            other => other,
        };
        let fields: Vec<&str> = expression.split_whitespace().collect();
        if fields.len() != 5 {
            return Err(Error::bad(format!(
                "{expression:?}: a schedule has five fields (minute hour day month weekday)"
            )));
        }
        let field = |text: &str, low: u32, high: u32, name: &str| -> Result<Vec<bool>> {
            let mut set = vec![false; high as usize + 1];
            for part in text.split(',') {
                let (range, step) = match part.split_once('/') {
                    Some((range, step)) => (
                        range,
                        step.parse::<u32>()
                            .ok()
                            .filter(|s| *s > 0)
                            .ok_or_else(|| Error::bad(format!("{name}: {step:?} is not a step")))?,
                    ),
                    None => (part, 1),
                };
                let (from, to) = if range == "*" {
                    (low, high)
                } else if let Some((a, b)) = range.split_once('-') {
                    (number(a, name)?, number(b, name)?)
                } else {
                    let n = number(range, name)?;
                    (n, if part.contains('/') { high } else { n })
                };
                if from < low || to > high || from > to {
                    return Err(Error::bad(format!(
                        "{name}: {part:?} is outside {low}-{high}"
                    )));
                }
                for n in (from..=to).step_by(step as usize) {
                    set[n as usize] = true;
                }
            }
            Ok(set)
        };
        let mut weekdays = field(fields[4], 0, 7, "weekday")?;
        // 7 is Sunday too.
        if weekdays[7] {
            weekdays[0] = true;
        }
        Ok(Schedule {
            minutes: field(fields[0], 0, 59, "minute")?,
            hours: field(fields[1], 0, 23, "hour")?,
            days: field(fields[2], 1, 31, "day")?,
            months: field(fields[3], 1, 12, "month")?,
            weekdays,
            either_day: fields[2] != "*" && fields[4] != "*",
        })
    }

    pub fn matches(&self, at: OffsetDateTime) -> bool {
        let day = self.days[at.day() as usize];
        let weekday = self.weekdays[at.weekday().number_days_from_sunday() as usize];
        let day_ok = if self.either_day {
            day || weekday
        } else {
            day && weekday
        };
        self.minutes[at.minute() as usize]
            && self.hours[at.hour() as usize]
            && self.months[u8::from(at.month()) as usize]
            && day_ok
    }

    /// The first minute after `after` that matches, within a year and a day.
    pub fn next_after(&self, after: OffsetDateTime) -> Option<OffsetDateTime> {
        let mut at = minute_of(after) + time::Duration::MINUTE;
        let limit = at + time::Duration::days(367);
        while at < limit {
            if !self.months[u8::from(at.month()) as usize] {
                // Skip to the first of next month rather than walking it.
                let (y, m) = if at.month() == time::Month::December {
                    (at.year() + 1, time::Month::January)
                } else {
                    (at.year(), at.month().next())
                };
                at = time::Date::from_calendar_date(y, m, 1)
                    .ok()?
                    .midnight()
                    .assume_utc();
                continue;
            }
            if self.matches(at) {
                return Some(at);
            }
            at += time::Duration::MINUTE;
        }
        None
    }
}

fn number(text: &str, name: &str) -> Result<u32> {
    text.parse()
        .map_err(|_| Error::bad(format!("{name}: {text:?} is not a number")))
}

fn minute_of(at: OffsetDateTime) -> OffsetDateTime {
    at.replace_second(0)
        .and_then(|t| t.replace_nanosecond(0))
        .unwrap_or(at)
}

/// A function's `export const schedule = "…"`, if it has one.
pub fn declared_schedule(source: &str) -> Option<String> {
    let at = source.find("export const schedule")?;
    let rest = &source[at + "export const schedule".len()..];
    let mut rest = rest.trim_start();
    // `export const schedule: string = "…"`, in TypeScript.
    if let Some(typed) = rest.strip_prefix(':') {
        rest = &typed[typed.find('=')?..];
    }
    let rest = rest.strip_prefix('=')?.trim_start();
    let quote = rest
        .chars()
        .next()
        .filter(|c| matches!(c, '"' | '\'' | '`'))?;
    let body = &rest[1..];
    let end = body.find(quote)?;
    Some(body[..end].to_string())
}

// ------------------------------------------------------------ jobs

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BackupSchedule {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "daily_at_three")]
    pub schedule: String,
    /// Scheduled backups kept; manual ones are never pruned.
    #[serde(default = "a_week")]
    pub keep: usize,
}

impl BackupSchedule {
    /// None asked for yet: daily at three, a week kept, off.
    pub fn default_off() -> Self {
        Self { enabled: false, schedule: daily_at_three(), keep: a_week() }
    }
}

fn daily_at_three() -> String {
    "0 3 * * *".into()
}
fn a_week() -> usize {
    7
}

/// One run, as the history keeps it.
#[derive(Debug, Clone, Serialize)]
pub struct Run {
    pub started: String,
    pub ms: u64,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// `schedule` or `manual`.
    pub trigger: String,
}

/// What a job is, for listing.
#[derive(Debug, Clone, Serialize)]
pub struct Job {
    pub id: String,
    pub label: String,
    pub schedule: String,
    pub enabled: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    pub runs: Vec<Run>,
    /// Run once as the server starts too (`export const atStart = true`).
    #[serde(skip)]
    pub at_start: bool,
    #[serde(skip)]
    pub kind: Kind,
}

#[derive(Debug, Clone, Default)]
pub enum Kind {
    #[default]
    Backup,
    /// A function in an app's bundle, or in the directory being served.
    Function {
        project: String,
        name: String,
        source: String,
    },
}

/// Recent runs and what is running, shared by the ticker and the API.
#[derive(Default)]
pub struct Crons {
    history: Mutex<HashMap<String, VecDeque<Run>>>,
    running: Mutex<HashSet<String>>,
}

const HISTORY: usize = 20;

impl Crons {
    pub fn new() -> Arc<Crons> {
        Arc::new(Crons::default())
    }

    pub fn runs(&self, id: &str) -> Vec<Run> {
        self.history
            .lock()
            .expect("history")
            .get(id)
            .map(|runs| runs.iter().cloned().collect())
            .unwrap_or_default()
    }

    fn record(&self, id: &str, run: Run) {
        let mut history = self.history.lock().expect("history");
        let runs = history.entry(id.to_string()).or_default();
        runs.push_front(run);
        runs.truncate(HISTORY);
    }
}

/// Every job there is, with its next run.
pub async fn jobs(state: &crate::api::AppState) -> Result<Vec<Job>> {
    let now = OffsetDateTime::now_utc();
    let next = |schedule: &str| {
        Schedule::parse(schedule)
            .ok()
            .and_then(|s| s.next_after(now))
            .and_then(|t| {
                t.format(&time::format_description::well_known::Rfc3339)
                    .ok()
            })
    };

    let control = state.projects.control().await?;
    let backup: BackupSchedule = control
        .setting(BACKUP_SETTING)
        .await?
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_else(BackupSchedule::default_off);
    let mut out = vec![Job {
        id: BACKUP_JOB.into(),
        label: format!(
            "Back up every project, keeping {}{}",
            backup.keep,
            if crate::offsite::settings(&state.projects).await.is_ok_and(|s| s.enabled) { ", and copy offsite" } else { "" }
        ),
        next: backup.enabled.then(|| next(&backup.schedule)).flatten(),
        schedule: backup.schedule,
        enabled: backup.enabled,
        runs: state.crons.runs(BACKUP_JOB),
        at_start: false,
        kind: Kind::Backup,
    }];

    let off: HashSet<String> = control
        .setting(OFF_SETTING)
        .await?
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default();
    let mut seen = HashSet::new();
    // `linked` is what runs: the job with the JSON and modules it imports,
    // read by the caller from wherever the job itself came from; see
    // `server_link`. The schedule is read off `source`, as written.
    let mut add = |project: &str,
                   app: Option<&str>,
                   name: String,
                   extension: &str,
                   source: String,
                   linked: String,
                   out: &mut Vec<Job>| {
        let Some(schedule) = declared_schedule(&source) else {
            return;
        };
        // A mounted frontend's jobs are named after it; see `mounts`.
        let id = match app {
            Some(app) => format!("job:{project}:{app}/{name}"),
            None => format!("job:{project}:{name}"),
        };
        if !seen.insert(id.clone()) {
            return;
        }
        let valid = Schedule::parse(&schedule).is_ok();
        let at_start = runs_at_start(&source);
        // The schedule is read off the source as written; what runs is
        // the JavaScript.
        // A plugin's (`pages/digests`) is in its folder: `plugins/pages/jobs/digests.ts`.
        let path = match name.split_once('/') {
            Some((plugin, rest)) => format!("plugins/{plugin}/jobs/{rest}.{extension}"),
            None => format!("jobs/{name}.{extension}"),
        };
        let source = linked;
        out.push(Job {
            label: match app {
                Some(app) => format!("{app}/{path}"),
                None => path,
            },
            next: (valid && !off.contains(&id)).then(|| next(&schedule)).flatten(),
            enabled: valid && !off.contains(&id),
            runs: state.crons.runs(&id),
            at_start,
            id,
            schedule,
            kind: Kind::Function {
                project: project.to_string(),
                name,
                source,
            },
        });
    };

    for script in app_scripts(state, JOBS).await {
        add(&script.project, script.app.as_deref(), script.name, &script.extension, script.source, script.linked, &mut out);
    }
    Ok(out)
}

/// A script of an app's in one of its folders (`jobs/`, `queues/`, `workflows/`): where it runs, its
/// name, the source as written, and `linked`, what runs (the module with the JSON and modules it
/// imports; see `server_link`).
pub struct Script {
    pub project: String,
    /// A mounted frontend's name; `None` for the app at `/` or a deployed bundle.
    pub app: Option<String>,
    pub name: String,
    pub extension: String,
    pub source: String,
    pub linked: String,
}

/// The `.js` and `.ts` files directly in `folder` (like `"jobs/"`): in each registered app's bundle,
/// then in the directories being served, which is how development looks.
pub async fn app_scripts(state: &crate::api::AppState, folder: &str) -> Vec<Script> {
    let mut out = Vec::new();
    let Ok(control) = state.projects.control().await else { return out };
    for app in control.apps().await.unwrap_or_default() {
        for path in crate::bundles::channel_paths(control.as_ref(), &app.channel).await.unwrap_or_default() {
            let Some((name, extension)) = path
                .strip_prefix(folder)
                .and_then(|p| p.rsplit_once('.'))
                .filter(|(n, e)| !n.contains('/') && matches!(*e, "js" | "ts"))
            else {
                continue;
            };
            if let Ok(Some(bytes)) = crate::bundles::resolve_exact(control.as_ref(), &app.channel, &path).await
                && let Ok(source) = String::from_utf8(bytes)
            {
                let (control, channel) = (control.as_ref(), app.channel.as_str());
                let reader = move |p: String| -> futures::future::BoxFuture<'_, Option<String>> {
                    Box::pin(async move {
                        let bytes = crate::bundles::resolve_exact(control, channel, &p).await.ok()??;
                        String::from_utf8(bytes).ok()
                    })
                };
                let linked = crate::server_link::link(&path, source.clone(), &reader).await;
                out.push(Script { project: app.project.clone(), app: None, name: name.to_string(), extension: extension.to_string(), source, linked });
            }
        }
    }
    let served = state.public_dir.iter().map(|dir| (None, dir)).chain(state.mounts.iter().map(|m| (Some(m.name.clone()), &m.dir)));
    for (app, dir) in served {
        // The app's own folder, and each of its plugins' (`plugins/pages/queues/mail.ts` is `pages/mail`).
        let mut places = vec![(String::new(), folder.to_string())];
        for plugin in crate::vfs::read_dir(&dir.join("plugins")) {
            if let Some(name) = plugin.file_name().to_str().filter(|n| plugin.is_dir() && crate::plugin_calls::active(dir, n)) {
                places.push((format!("{name}/"), format!("plugins/{name}/{folder}")));
            }
        }
        for (prefix, at) in places {
            for entry in crate::vfs::read_dir(&dir.join(at.trim_end_matches('/'))) {
                let path = entry.path();
                let Some(extension) = path.extension().and_then(|e| e.to_str()).filter(|e| matches!(*e, "js" | "ts")).map(str::to_string) else { continue };
                if path.to_string_lossy().ends_with(".d.ts") {
                    continue;
                }
                let (Some(stem), Ok(source)) = (path.file_stem().and_then(|s| s.to_str()).map(str::to_string), crate::vfs::read_to_string(&path)) else { continue };
                let reader = |p: String| -> futures::future::BoxFuture<'_, Option<String>> {
                    let at = dir.join(&p);
                    Box::pin(async move { crate::vfs::read_to_string(&at).ok() })
                };
                let label = format!("{at}{stem}.{extension}");
                let linked = crate::server_link::link(&label, source.clone(), &reader).await;
                out.push(Script { project: crate::projects::DEFAULT_PROJECT.to_string(), app: app.clone(), name: format!("{prefix}{stem}"), extension, source, linked });
            }
        }
    }
    out
}

/// What a script is called when it runs (`ctx`'s name): `queues/mail` for an app's, `pages/queues/mail` for a
/// plugin's (`pages/mail`), so the plugin's own settings and collections are its to reach.
pub fn script_name(folder: &str, name: &str) -> String {
    match name.split_once('/') {
        Some((plugin, rest)) => format!("{plugin}/{folder}{rest}"),
        None => format!("{folder}{name}"),
    }
}

/// Run one job now, whatever its schedule says.
pub async fn run(state: &crate::api::AppState, job: &Job, trigger: &str) -> Result<Run> {
    {
        let mut running = state.crons.running.lock().expect("running");
        if !running.insert(job.id.clone()) {
            return Err(Error::Conflict(format!("{} is already running", job.label)));
        }
    }
    let started_at = OffsetDateTime::now_utc();
    let clock = std::time::Instant::now();
    let outcome = execute(state, job).await;
    state.crons.running.lock().expect("running").remove(&job.id);

    let run = Run {
        started: started_at
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_default(),
        ms: clock.elapsed().as_millis() as u64,
        ok: outcome.is_ok(),
        message: match &outcome {
            Ok(message) => message.clone(),
            Err(e) => Some(e.to_string()),
        },
        trigger: trigger.into(),
    };
    if let Err(e) = &outcome {
        tracing::warn!(job = %job.id, "scheduled job failed: {e}");
    }
    state.crons.record(&job.id, run.clone());
    Ok(run)
}

async fn execute(state: &crate::api::AppState, job: &Job) -> Result<Option<String>> {
    match &job.kind {
        Kind::Backup => {
            let taken = crate::backups::take(&state.projects, &state.sys, "scheduled").await?;
            let control = state.projects.control().await?;
            let keep = control
                .setting(BACKUP_SETTING)
                .await?
                .and_then(|raw| serde_json::from_str::<BackupSchedule>(&raw).ok())
                .map(|s| s.keep)
                .unwrap_or_else(a_week);
            let removed = crate::backups::prune(&state.projects, "scheduled", keep)?;
            let mut said = format!(
                "{} ({} KiB){}",
                taken.name,
                taken.bytes / 1024,
                if removed > 0 {
                    format!(", {removed} older removed")
                } else {
                    String::new()
                }
            );
            // Then offsite, when it is on: the backup is taken either way, and a copy that fails fails the run.
            if crate::offsite::settings(&state.projects).await?.enabled {
                match crate::offsite::copy_now(&state.projects, &state.sys).await {
                    Ok(copied) => said.push_str(&format!("; offsite: {}", copied.summary())),
                    Err(e) => return Err(Error::Other(anyhow::anyhow!("{said}; the offsite copy failed: {e}"))),
                }
            }
            Ok(Some(said))
        }
        Kind::Function {
            project,
            name,
            source,
        } => {
            let db = state.projects.get(project).await?;
            let outcome = crate::functions::invoke(
                db,
                source.clone(),
                crate::functions::Invocation {
                    params: None,
                    path: None,
                    ip: None,
                    app_root: None,
                    http: None,
                    headers: None,
                    name: name.clone(),
                    method: "CRON".into(),
                    query: serde_json::Value::Null,
                    body: serde_json::json!({ "scheduled": state.sys.clock.now() }),
                    auth: crate::auth::Auth::superuser(),
                    project: project.clone(),
                    mail: crate::functions::Mailing::of(&state.sys, None),
                },
            )
            .await?;
            if outcome.status >= 400 {
                return Err(Error::Other(anyhow::anyhow!(
                    "returned {}: {}",
                    outcome.status,
                    outcome.body
                )));
            }
            Ok(None)
        }
    }
}

/// Wake on every minute and run what is due.
/// Whether a job says `export const atStart = true`: run once as the server
/// starts, as well as on its schedule — for data a deploy should put back at
/// once (a demo's), not first at the next time the schedule names.
pub fn runs_at_start(source: &str) -> bool {
    source.lines().any(|line| {
        let line = line.trim();
        line.starts_with("export const atStart") && line.contains("true")
    })
}

/// The jobs that say `atStart`, run once: called when the served apps'
/// schemas are in place, so the collections they write are there.
pub async fn run_at_start(state: &crate::api::AppState) {
    // In a swarm, once its leader is known: on the leader only.
    if crate::swarm::NODE.get().is_some() {
        for _ in 0..40 {
            if crate::swarm::NODE.get().is_some_and(|n| n.raft.metrics().borrow().current_leader.is_some()) {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        }
    }
    if !crate::swarm::runs_here() {
        return;
    }
    let Ok(all) = jobs(state).await else { return };
    for job in all.into_iter().filter(|j| j.enabled && j.at_start) {
        let state = state.clone();
        tokio::spawn(async move {
            let _ = run(&state, &job, "start").await;
        });
    }
}

/// The scheduler, with the state as the server serves it: its apps' folders
/// and mounts known, so their `jobs/` are found (see `lib::serve`).
pub fn spawn(state: crate::api::AppState) {
    tokio::spawn(async move {
        loop {
            // To the start of the next minute, so a job due at 03:00 runs at
            // 03:00 and not whenever the server happened to start.
            let now = OffsetDateTime::now_utc();
            let wait = 60 - u64::from(now.second());
            tokio::time::sleep(std::time::Duration::from_secs(wait.max(1))).await;
            let minute = minute_of(OffsetDateTime::now_utc());
            // In a swarm, the leader runs the schedule: once, not once per node.
            if !crate::swarm::runs_here() {
                continue;
            }
            let Ok(all) = jobs(&state).await else {
                continue;
            };
            for job in all.into_iter().filter(|j| j.enabled) {
                let due = Schedule::parse(&job.schedule)
                    .map(|s| s.matches(minute))
                    .unwrap_or(false);
                if due {
                    let state = state.clone();
                    tokio::spawn(async move {
                        let _ = run(&state, &job, "schedule").await;
                    });
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::macros::datetime;

    #[test]
    fn a_job_may_ask_to_run_as_the_server_starts() {
        assert!(runs_at_start(
            "export const schedule = \"*/10 * * * *\";\nexport const atStart = true;\n"
        ));
        assert!(!runs_at_start("export const schedule = \"@daily\";\n"));
        assert!(!runs_at_start("export const atStart = false;"));
    }

    #[test]
    fn a_schedule_says_which_minutes_it_means() {
        let weekdays_at_six = Schedule::parse("0 6 * * 1-5").unwrap();
        assert!(weekdays_at_six.matches(datetime!(2026-09-21 06:00 UTC))); // a Monday
        assert!(!weekdays_at_six.matches(datetime!(2026-09-20 06:00 UTC))); // a Sunday
        assert!(!weekdays_at_six.matches(datetime!(2026-09-21 06:01 UTC)));

        let every_quarter = Schedule::parse("*/15 * * * *").unwrap();
        assert!(every_quarter.matches(datetime!(2026-09-21 10:45 UTC)));
        assert!(!every_quarter.matches(datetime!(2026-09-21 10:50 UTC)));

        assert_eq!(
            Schedule::parse("@daily").unwrap(),
            Schedule::parse("0 0 * * *").unwrap()
        );
        // 7 is Sunday as well as 0.
        assert!(
            Schedule::parse("0 0 * * 7")
                .unwrap()
                .matches(datetime!(2026-09-20 00:00 UTC))
        );
    }

    #[test]
    fn the_next_run_is_found_across_months() {
        let first_of_month = Schedule::parse("30 2 1 * *").unwrap();
        assert_eq!(
            first_of_month.next_after(datetime!(2026-09-21 10:00 UTC)),
            Some(datetime!(2026-10-01 02:30 UTC))
        );
        let february_only = Schedule::parse("0 0 1 2 *").unwrap();
        assert_eq!(
            february_only.next_after(datetime!(2026-09-21 10:00 UTC)),
            Some(datetime!(2027-02-01 00:00 UTC))
        );
    }

    #[test]
    fn nonsense_says_what_is_wrong() {
        for bad in [
            "",
            "* * * *",
            "60 * * * *",
            "* 24 * * *",
            "*/0 * * * *",
            "a * * * *",
            "5-1 * * * *",
        ] {
            assert!(Schedule::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn a_functions_schedule_is_read_without_running_it() {
        assert_eq!(
            declared_schedule("export const schedule = \"0 6 * * *\";\nexport default () => {}"),
            Some("0 6 * * *".into())
        );
        assert_eq!(
            declared_schedule("export const schedule='@hourly'"),
            Some("@hourly".into())
        );
        assert_eq!(declared_schedule("export default () => {}"), None);
    }
}
