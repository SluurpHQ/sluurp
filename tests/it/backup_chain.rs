//! Backups that keep only what changed (`backup_ltx`): every backup, put back together, is the
//! database as it was when taken, schema and data, whatever came after, and whichever backups were
//! deleted or squashed meanwhile. Checked against what the database said at each backup.

use rusqlite::Connection;
use sluurp::backups;
use sluurp::projects::Projects;
use sluurp::storage::Storage;
use sluurp::sys::Sys;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

struct Env {
    dir: PathBuf,
    projects: Arc<Projects>,
    sys: Sys,
}

impl Env {
    async fn new(label: &str) -> Env {
        let dir = std::env::temp_dir().join(format!("sluurp-chain-{label}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sys = Sys::deterministic();
        let projects = Arc::new(Projects::on_disk(dir.clone(), sys.clone()));
        let env = Env { dir, projects, sys };
        // Made as the server makes a project; written to afterwards as any other writer would.
        env.db().await;
        env.sql("CREATE TABLE IF NOT EXISTS t (id INTEGER PRIMARY KEY, v TEXT)").await;
        env
    }

    async fn db(&self) -> Arc<dyn Storage> {
        self.projects.get("p").await.unwrap()
    }

    /// Written through a connection of its own, as any other writer would: transactions, VACUUM and all.
    async fn sql(&self, script: &str) {
        let c = Connection::open(self.dir.join("p.db")).unwrap();
        c.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
        c.execute_batch(script).unwrap();
    }

    /// Everything the database says: its schema and every row of every table, in order.
    fn dump(path: &Path) -> String {
        let c = Connection::open(path).unwrap();
        let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
        assert_eq!(ok, "ok", "{} is not a sound database", path.display());
        let mut out = String::new();
        let mut schema = c.prepare("SELECT type, name, sql FROM sqlite_schema WHERE name NOT LIKE 'sqlite_%' ORDER BY type, name").unwrap();
        let entries: Vec<(String, String, Option<String>)> = schema.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(|r| r.unwrap()).collect();
        for (kind, name, sql) in &entries {
            out.push_str(&format!("{kind} {name}: {}\n", sql.clone().unwrap_or_default()));
            if kind == "table" {
                // By every column: some tables (WITHOUT ROWID) have no rowid to go by.
                let n = c.prepare(&format!("SELECT * FROM \"{name}\"")).unwrap().column_count();
                let by: Vec<String> = (1..=n).map(|i| i.to_string()).collect();
                let mut rows = c.prepare(&format!("SELECT * FROM \"{name}\" ORDER BY {}", by.join(", "))).unwrap();
                let mut q = rows.query([]).unwrap();
                while let Some(row) = q.next().unwrap() {
                    let cells: Vec<String> = (0..n).map(|i| format!("{:?}", row.get_ref(i).unwrap())).collect();
                    out.push_str(&cells.join("|"));
                    out.push('\n');
                }
            }
        }
        out
    }

    /// The live database as it is now (read through its file and WAL, as any reader would).
    fn now(&self) -> String {
        Env::dump(&self.dir.join("p.db"))
    }

    async fn backup(&self) -> backups::Backup {
        backups::take(&self.projects, &self.sys, "manual").await.unwrap()
    }

    /// A backup's copy of the project, put back together, as its schema and rows.
    fn restored(&self, name: &str) -> String {
        let file = backups::file(&self.projects, name, "p").unwrap();
        let dump = Env::dump(&file);
        let _ = std::fs::remove_file(&file);
        dump
    }

    /// What every backup's files take on disk, together.
    fn on_disk(&self) -> u64 {
        let mut total = 0;
        for b in std::fs::read_dir(self.dir.join("snapshots")).unwrap().flatten() {
            for f in std::fs::read_dir(b.path()).unwrap().flatten() {
                total += f.metadata().unwrap().len();
            }
        }
        total
    }

    fn check_all(&self, expected: &BTreeMap<String, String>) {
        for (name, dump) in expected {
            let got = self.restored(name);
            if &got != dump {
                let (g, d): (Vec<&str>, Vec<&str>) = (got.lines().collect(), dump.lines().collect());
                let at = g.iter().zip(&d).position(|(a, b)| a != b).unwrap_or(g.len().min(d.len()));
                let cut = |l: Option<&&str>| l.map(|l| l.chars().take(160).collect::<String>()).unwrap_or_else(|| "(nothing)".into());
                panic!("backup {name} is not the database as it was when taken: line {at} of {} is
  {}
where it was
  {}", d.len(), cut(g.get(at)), cut(d.get(at)));
            }
        }
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// Text that does not compress away: a pack's size then says how many pages it holds.
fn noise(seed: &mut u64, len: usize) -> String {
    (0..len)
        .map(|_| {
            *seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (b'a' + ((*seed >> 33) % 26) as u8) as char
        })
        .collect()
}

#[tokio::test]
async fn additions_changes_deletions_and_schema_changes_each_restore_as_they_were() {
    let env = Env::new("kinds").await;
    let mut seed = 7;
    let mut expected = BTreeMap::new();

    // Additions: about 4 MB, the first backup holds all of it.
    let mut rows = String::from("BEGIN;");
    for i in 0..2000 {
        rows.push_str(&format!("INSERT INTO t (id, v) VALUES ({i}, '{}');", noise(&mut seed, 2000)));
    }
    rows.push_str("COMMIT;");
    env.sql(&rows).await;
    let first = env.backup().await;
    expected.insert(first.name.clone(), env.now());
    assert!(first.stored > 2_000_000, "the first backup holds the whole database: {first:?}");

    // A change to one row: the next backup holds a few pages, not the database again.
    env.sql(&format!("UPDATE t SET v = '{}' WHERE id = 1000", noise(&mut seed, 2000))).await;
    let changed = env.backup().await;
    expected.insert(changed.name.clone(), env.now());
    assert!(changed.stored < first.stored / 50, "a small change makes a small backup: {} after {}", changed.stored, first.stored);
    assert_eq!(changed.bytes, first.bytes, "and still restores the whole database");

    // Schema changes: a column, an index, a table of its own.
    env.sql("ALTER TABLE t ADD COLUMN flag INTEGER DEFAULT 0; CREATE INDEX t_flag ON t(flag); CREATE TABLE u (k TEXT PRIMARY KEY, n REAL); INSERT INTO u VALUES ('a', 1.5), ('b', NULL); UPDATE t SET flag = 1 WHERE id % 7 = 0").await;
    let schema = env.backup().await;
    expected.insert(schema.name.clone(), env.now());

    // Deletions, a table dropped, and the file shrunk: fewer pages, and still exact.
    env.sql("DELETE FROM t WHERE id % 2 = 0; DROP TABLE u;").await;
    env.sql("VACUUM").await;
    let shrunk = env.backup().await;
    expected.insert(shrunk.name.clone(), env.now());
    assert!(shrunk.bytes < schema.bytes, "a smaller database restores smaller: {} after {}", shrunk.bytes, schema.bytes);

    env.check_all(&expected);
}

#[tokio::test]
async fn deleting_the_full_backup_or_any_other_leaves_the_rest_whole() {
    let env = Env::new("delete").await;
    let mut seed = 11;
    let mut expected = BTreeMap::new();
    let mut names = Vec::new();
    for round in 0..5 {
        let mut script = String::from("BEGIN;");
        for i in 0..300 {
            script.push_str(&format!("INSERT OR REPLACE INTO t (id, v) VALUES ({}, '{}');", round * 150 + i, noise(&mut seed, 1500)));
        }
        script.push_str("COMMIT;");
        env.sql(&script).await;
        let b = env.backup().await;
        expected.insert(b.name.clone(), env.now());
        names.push(b.name);
    }
    // The oldest, which holds the whole database: the next takes its pages and stands alone.
    backups::delete(&env.projects, &names[0]).unwrap();
    expected.remove(&names[0]);
    env.check_all(&expected);
    // One in the middle, then the newest.
    backups::delete(&env.projects, &names[2]).unwrap();
    expected.remove(&names[2]);
    env.check_all(&expected);
    backups::delete(&env.projects, &names[4]).unwrap();
    expected.remove(&names[4]);
    env.check_all(&expected);
    assert_eq!(backups::list(&env.projects).unwrap().len(), 2);
}

#[tokio::test]
async fn squashed_backups_leave_one_whole_backup_no_bigger_than_the_database() {
    let env = Env::new("squash").await;
    let mut seed = 13;
    let mut names = Vec::new();
    for round in 0..6 {
        let mut script = String::from("BEGIN;");
        for i in 0..200 {
            script.push_str(&format!("INSERT OR REPLACE INTO t (id, v) VALUES ({}, '{}');", (round * 37 + i) % 500, noise(&mut seed, 1500)));
        }
        script.push_str("COMMIT;");
        env.sql(&script).await;
        names.push(env.backup().await.name);
    }
    let last = names.last().unwrap().clone();
    let expected = env.now();
    let before = env.on_disk();
    let squashed = backups::squash(&env.projects, &last, &names[..5]).unwrap();
    assert_eq!(squashed.len(), 5);
    assert_eq!(backups::list(&env.projects).unwrap().len(), 1, "one backup left");
    assert_eq!(env.restored(&last), expected);
    let after = env.on_disk();
    let database = std::fs::metadata(env.dir.join("p.db")).unwrap().len() + std::fs::metadata(env.dir.join("p.db-wal")).map(|m| m.len()).unwrap_or(0);
    assert!(after < before, "squashing frees what only the old backups needed: {after} after {before}");
    assert!(after <= database + database / 4, "what is left is about one database, not six: {after} for {database}");
}

/// Many rounds of random work, backups taken and deleted along the way: every backup left restores
/// as the database was when it was taken.
#[tokio::test]
async fn random_work_backups_and_deletions_always_restore_exactly() {
    for seed in [2026, 7, 99, 1234, 31337, 4242] {
        random_run(seed).await;
    }
}

async fn random_run(start: u64) {
    let env = Env::new(&format!("random{start}")).await;
    let mut seed: u64 = start;
    let mut roll = |n: u64| {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (seed >> 33) % n
    };
    let mut text = 99u64;
    let mut expected: BTreeMap<String, String> = BTreeMap::new();
    let mut tables = vec!["t".to_string()];
    for round in 0..40 {
        let mut script = String::from("BEGIN;");
        for _ in 0..(1 + roll(30)) {
            let table = tables[roll(tables.len() as u64) as usize].clone();
            match roll(10) {
                0..=4 => script.push_str(&format!("INSERT INTO \"{table}\" (v) VALUES ('{}');", noise(&mut text, 50 + roll(3000) as usize))),
                5..=6 => script.push_str(&format!("UPDATE \"{table}\" SET v = '{}' WHERE id % {} = 0;", noise(&mut text, 100 + roll(500) as usize), 2 + roll(20))),
                _ => script.push_str(&format!("DELETE FROM \"{table}\" WHERE id % {} = {};", 3 + roll(10), roll(3))),
            }
        }
        script.push_str("COMMIT;");
        env.sql(&script).await;
        match roll(12) {
            0 => {
                let name = format!("r{round}");
                env.sql(&format!("CREATE TABLE \"{name}\" (id INTEGER PRIMARY KEY, v TEXT, extra BLOB)")).await;
                tables.push(name);
            }
            1 if tables.len() > 1 => {
                let gone = tables.remove(1 + roll(tables.len() as u64 - 1) as usize);
                env.sql(&format!("DROP TABLE \"{gone}\"")).await;
            }
            2 => env.sql(&format!("ALTER TABLE t ADD COLUMN c{round} TEXT DEFAULT '{}'", noise(&mut text, 8))).await,
            3 => env.sql("VACUUM").await,
            _ => {}
        }
        if roll(3) == 0 {
            let b = env.backup().await;
            expected.insert(b.name, env.now());
        }
        if expected.len() > 2 && roll(4) == 0 {
            let names = in_order(&expected);
            let gone = names[roll(names.len() as u64) as usize].clone();
            backups::delete(&env.projects, &gone).unwrap();
            expected.remove(&gone);
        }
        // Now and then, a run of backups squashed into the newest of them.
        if expected.len() > 3 && roll(6) == 0 {
            let names = in_order(&expected);
            let keep = 1 + roll(names.len() as u64 - 1) as usize;
            let from = roll(keep as u64) as usize;
            let squashed = backups::squash(&env.projects, &names[keep], &names[from..keep]).unwrap();
            for gone in squashed {
                expected.remove(&gone);
            }
        }
    }
    assert!(!expected.is_empty(), "backups kept to check");
    env.check_all(&expected);
}

/// The backups' names, oldest first, as their times and numbers put them.
fn in_order(expected: &BTreeMap<String, String>) -> Vec<String> {
    let mut names: Vec<String> = expected.keys().cloned().collect();
    names.sort_by(|a, b| sluurp::backup_ltx::order(a).cmp(&sluurp::backup_ltx::order(b)));
    names
}

/// A backup taken while others write is one moment: never half a transaction.
#[tokio::test]
async fn a_backup_taken_during_writes_is_one_moment() {
    let env = Env::new("busy").await;
    env.sql("CREATE TABLE pairs (batch INTEGER, side INTEGER, pad TEXT)").await;
    let path = env.dir.join("p.db");
    let writing = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let still = writing.clone();
    let writer = tokio::task::spawn_blocking(move || {
        let c = Connection::open(path).unwrap();
        c.busy_timeout(std::time::Duration::from_secs(10)).unwrap();
        let pad = "x".repeat(3000);
        let mut batch = 0;
        while still.load(std::sync::atomic::Ordering::Relaxed) {
            c.execute_batch(&format!("BEGIN; INSERT INTO pairs VALUES ({batch}, 1, '{pad}'); INSERT INTO pairs VALUES ({batch}, 2, '{pad}'); COMMIT;")).unwrap();
            batch += 1;
        }
    });
    tokio::time::sleep(std::time::Duration::from_millis(200)).await;
    let mut names = Vec::new();
    for _ in 0..3 {
        names.push(env.backup().await.name);
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    writing.store(false, std::sync::atomic::Ordering::Relaxed);
    writer.await.unwrap();
    for name in names {
        let file = backups::file(&env.projects, &name, "p").unwrap();
        let c = Connection::open(&file).unwrap();
        let ok: String = c.query_row("PRAGMA integrity_check", [], |r| r.get(0)).unwrap();
        assert_eq!(ok, "ok");
        let halves: i64 = c.query_row("SELECT count(*) FROM (SELECT batch FROM pairs GROUP BY batch HAVING count(*) != 2)", [], |r| r.get(0)).unwrap();
        let whole: i64 = c.query_row("SELECT count(*) FROM pairs", [], |r| r.get(0)).unwrap();
        drop(c);
        let _ = std::fs::remove_file(&file);
        assert_eq!(halves, 0, "backup {name} caught a transaction half done");
        assert!(whole > 0, "backup {name} has the writes made before it");
    }
}

/// A file damaged, or one a later backup follows on from gone, is said when restoring, never restored as
/// something else.
#[tokio::test]
async fn a_damaged_or_missing_file_is_reported_not_restored() {
    let env = Env::new("damage").await;
    env.sql(&format!("INSERT INTO t (v) VALUES ('{}')", "y".repeat(20_000))).await;
    let first = env.backup().await;
    env.sql(&format!("INSERT INTO t (v) VALUES ('{}')", "z".repeat(20_000))).await;
    let second = env.backup().await;
    let file = env.dir.join("snapshots").join(&first.name).join("p.ltx");
    let mut bytes = std::fs::read(&file).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid..mid + 64].iter_mut().for_each(|b| *b = !*b);
    std::fs::write(&file, &bytes).unwrap();
    let damaged = backups::file(&env.projects, &first.name, "p").unwrap_err().to_string();
    assert!(damaged.contains("damaged"), "{damaged}");
    // The later backup goes back to it: said too.
    let later = backups::file(&env.projects, &second.name, "p").unwrap_err().to_string();
    assert!(later.contains("damaged"), "{later}");
    std::fs::remove_file(&file).unwrap();
    let missing = backups::file(&env.projects, &second.name, "p").unwrap_err().to_string();
    assert!(missing.contains("gone"), "{missing}");
}

/// Backups kept as page packs, before LTX, are cleaned away as the backups are listed.
#[tokio::test]
async fn old_page_packs_are_cleaned_away() {
    let env = Env::new("old-packs").await;
    let old = env.dir.join("snapshots").join("2026-09-01T00-00-00Z-scheduled");
    std::fs::create_dir_all(&old).unwrap();
    std::fs::write(old.join("p.index"), b"x").unwrap();
    std::fs::write(old.join("p.pack"), b"x").unwrap();
    let kept = env.backup().await;
    let listed: Vec<String> = backups::list(&env.projects).unwrap().into_iter().map(|b| b.name).collect();
    assert_eq!(listed, vec![kept.name]);
    assert!(!old.exists());
}
