//! Request logs past the database's week: a gzipped file a day, searched as
//! if they had never left.
//!
//! The database keeps [`LOG_RETAIN_DAYS`](crate::metrics::LOG_RETAIN_DAYS)
//! of them, which is what the Logs screen reads quickly. Older entries are
//! taken out and appended to `<data>/logs/<day>.jsonl.gz` — one JSON entry a
//! line, each flush a gzip member of its own, which a gzip reader reads as
//! one stream — and the files are kept [`ARCHIVE_DAYS`] days.
//!
//! A search whose window reaches back past the database reads the days it
//! covers, newest first: each day is loaded into a database in memory and
//! asked the same SQL (`read_logs`), so the query language, the order and
//! the paging are the same whether an entry is in the database or a file.

use crate::metrics::{LogEntry, LogQuery};
use anyhow::Result;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;

/// How long an archived day is kept before it is deleted.
pub const ARCHIVE_DAYS: u64 = 90;

/// Append entries to their days' files.
pub fn append(dir: &Path, entries: &[LogEntry]) -> Result<()> {
    if entries.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    let mut by_day: std::collections::BTreeMap<&str, Vec<&LogEntry>> = Default::default();
    for e in entries {
        by_day
            .entry(e.time.get(..10).unwrap_or("unknown"))
            .or_default()
            .push(e);
    }
    for (day, list) in by_day {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(format!("{day}.jsonl.gz")))?;
        let mut gz = flate2::write::GzEncoder::new(file, flate2::Compression::default());
        for e in list {
            serde_json::to_writer(&mut gz, e)?;
            gz.write_all(b"\n")?;
        }
        gz.finish()?;
    }
    Ok(())
}

/// Delete the days older than [`ARCHIVE_DAYS`] before `today` (`YYYY-MM-DD`).
pub fn prune(dir: &Path, oldest_kept: &str) -> Result<usize> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Ok(0);
    };
    let mut gone = 0;
    for entry in read.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(day) = name.strip_suffix(".jsonl.gz")
            && day < oldest_kept
        {
            std::fs::remove_file(entry.path())?;
            gone += 1;
        }
    }
    Ok(gone)
}

/// One day's entries, read back.
fn read_day(file: &Path) -> Result<Vec<LogEntry>> {
    let reader = BufReader::new(flate2::read::MultiGzDecoder::new(std::fs::File::open(
        file,
    )?));
    let mut out = Vec::new();
    for line in reader.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        // A line that does not read (a file cut short by a crash) is skipped
        // rather than losing the day.
        if let Ok(e) = serde_json::from_str::<LogEntry>(&line) {
            out.push(e);
        }
    }
    Ok(out)
}

/// The archived days a window covers, newest first: `from` to `to` (or to
/// `until`, where the database begins, when `to` is later).
fn days(
    dir: &Path,
    from: &str,
    to: Option<&str>,
    until: &str,
) -> Vec<(String, std::path::PathBuf)> {
    let end = match to {
        Some(to) if to < until => to,
        _ => until,
    };
    let (Some(from_day), Some(end_day)) = (from.get(..10), end.get(..10)) else {
        return vec![];
    };
    let Ok(read) = std::fs::read_dir(dir) else {
        return vec![];
    };
    let mut found: Vec<(String, std::path::PathBuf)> = read
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            let day = name.strip_suffix(".jsonl.gz")?.to_string();
            (day.as_str() >= from_day && day.as_str() <= end_day).then(|| (day, e.path()))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    found
}

/// What the archive holds for a search, newest first, at most `want`.
///
/// `until` is where the database's own entries begin; only a window that
/// starts before it reads any file.
pub fn search(dir: &Path, query: &LogQuery, until: &str, want: usize) -> Result<Vec<LogEntry>> {
    let Some(from) = query.from.as_deref().filter(|f| *f < until) else {
        return Ok(vec![]);
    };
    let mut out = Vec::new();
    for (_, file) in days(dir, from, query.to.as_deref(), until) {
        if out.len() >= want {
            break;
        }
        let entries = read_day(&file)?;
        let conn = rusqlite::Connection::open_in_memory()?;
        conn.execute_batch(
            "CREATE TABLE __logs (id INTEGER PRIMARY KEY, time TEXT NOT NULL, method TEXT NOT NULL, path TEXT NOT NULL,
             status INTEGER NOT NULL, ms INTEGER NOT NULL, ip TEXT, who TEXT)",
        )?;
        {
            let mut insert = conn
                .prepare("INSERT OR IGNORE INTO __logs VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)")?;
            for e in &entries {
                insert.execute(rusqlite::params![
                    e.id,
                    e.time,
                    e.method,
                    e.path,
                    e.status,
                    e.ms as i64,
                    e.ip,
                    e.who
                ])?;
            }
        }
        let mut day_query = query.clone();
        day_query.limit = Some((want - out.len()) as u32);
        out.extend(crate::storage::sqlite::read_logs(&conn, &day_query)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: i64, time: &str, status: u16) -> LogEntry {
        LogEntry {
            id,
            time: time.into(),
            method: "GET".into(),
            path: format!("/api/x/{id}"),
            status,
            ms: 3,
            ip: None,
            who: None,
        }
    }

    #[test]
    fn archived_days_are_searched_as_the_database_is() {
        let dir = std::env::temp_dir().join(format!("sluurp-log-archive-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        append(
            &dir,
            &[
                entry(1, "2026-01-01T10:00:00Z", 200),
                entry(2, "2026-01-02T10:00:00Z", 500),
            ],
        )
        .unwrap();
        // A second flush into the same day: another gzip member, read as one.
        append(&dir, &[entry(3, "2026-01-02T11:00:00Z", 200)]).unwrap();

        let q = LogQuery {
            from: Some("2026-01-01T00:00:00Z".into()),
            ..Default::default()
        };
        let all = search(&dir, &q, "2026-01-08T00:00:00Z", 100).unwrap();
        assert_eq!(all.iter().map(|e| e.id).collect::<Vec<_>>(), [3, 2, 1]);

        let q = LogQuery {
            from: Some("2026-01-01T00:00:00Z".into()),
            filter: Some("status:5xx".into()),
            ..Default::default()
        };
        assert_eq!(
            search(&dir, &q, "2026-01-08T00:00:00Z", 100).unwrap().len(),
            1
        );

        // Paging on: older than the last one seen.
        let q = LogQuery {
            from: Some("2026-01-01T00:00:00Z".into()),
            before: Some(2),
            ..Default::default()
        };
        assert_eq!(
            search(&dir, &q, "2026-01-08T00:00:00Z", 100).unwrap()[0].id,
            1
        );

        // A window inside the database's week reads no file.
        let q = LogQuery {
            from: Some("2026-01-09T00:00:00Z".into()),
            ..Default::default()
        };
        assert!(
            search(&dir, &q, "2026-01-08T00:00:00Z", 100)
                .unwrap()
                .is_empty()
        );

        assert_eq!(prune(&dir, "2026-01-02").unwrap(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
