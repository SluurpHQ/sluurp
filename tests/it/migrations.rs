//! Schema migrations: the path a released binary takes when it meets a
//! database written by an older one.

use rusqlite::Connection;
use serde_json::json;
use sluurp::auth::Auth;
use sluurp::schema::NewCollection;
use sluurp::storage::migrations;
use sluurp::storage::{Record, Storage, sqlite::SqliteStore};
use sluurp::sys::Sys;

/// A scratch database file that cleans up after itself.
struct TempDb(std::path::PathBuf);

impl TempDb {
    fn new(tag: &str) -> TempDb {
        let path =
            std::env::temp_dir().join(format!("sluurp-migrations-{}-{tag}.db", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(sluurp::storage::node::path_for(&path));
        TempDb(path)
    }

    fn open(&self) -> SqliteStore {
        SqliteStore::open(&self.0, Sys::production()).unwrap()
    }

    fn raw(&self) -> Connection {
        Connection::open(&self.0).unwrap()
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(sluurp::storage::node::path_for(&self.0));
    }
}

async fn seed(store: &SqliteStore) {
    store
        .create_collection(
            serde_json::from_value::<NewCollection>(json!({
                "name": "notes",
                "schema": [{ "name": "body", "type": "text" }],
                "rules": { "list": "", "view": "", "create": "" }
            }))
            .unwrap(),
        )
        .await
        .unwrap();

    let mut row = Record::new();
    row.insert("body".into(), json!("written before the upgrade"));
    store
        .create_record("notes", row, &Auth::superuser())
        .await
        .unwrap();
}

#[tokio::test]
async fn a_fresh_database_lands_on_the_latest_version() {
    let db = TempDb::new("fresh");
    let store = db.open();
    store.migrate().await.unwrap();

    let applied = store.migration_status().await.unwrap();
    assert_eq!(applied.len(), migrations::MIGRATIONS.len());
    assert_eq!(
        applied.last().unwrap().0,
        migrations::latest_version(),
        "{applied:?}"
    );
}

#[tokio::test]
async fn what_is_about_this_server_alone_moves_to_its_own_file() {
    let db = TempDb::new("node-apart");
    db.open().migrate().await.unwrap();
    // As a database written before migration 6 had it: a log line in the project's own file.
    {
        let c = db.raw();
        c.execute_batch(
            "CREATE TABLE __logs (id INTEGER PRIMARY KEY AUTOINCREMENT, time TEXT NOT NULL, method TEXT NOT NULL,
               path TEXT NOT NULL, status INTEGER NOT NULL, ms INTEGER NOT NULL, ip TEXT, who TEXT);
             INSERT INTO __logs (time, method, path, status, ms) VALUES ('2026-10-13T10:00:00Z', 'GET', '/before', 200, 3);
             DELETE FROM __migrations WHERE version = 6;",
        )
        .unwrap();
    }
    db.open().migrate().await.unwrap();

    let c = db.raw();
    let left: i64 = c.query_row("SELECT count(*) FROM sqlite_schema WHERE name = '__logs'", [], |r| r.get(0)).unwrap();
    assert_eq!(left, 0, "the project's file still has the log");
    let node = Connection::open(sluurp::storage::node::path_for(&db.0)).unwrap();
    let path: String = node.query_row("SELECT path FROM __logs", [], |r| r.get(0)).unwrap();
    assert_eq!(path, "/before");
}

#[tokio::test]
async fn migrating_twice_changes_nothing() {
    let db = TempDb::new("twice");
    let store = db.open();
    store.migrate().await.unwrap();
    seed(&store).await;

    let before = store.migration_status().await.unwrap();
    store.migrate().await.unwrap();
    store.migrate().await.unwrap();
    let after = store.migration_status().await.unwrap();

    assert_eq!(before, after, "a re-run applied something again");

    let page = store
        .list_records("notes", &Default::default(), &Auth::superuser())
        .await
        .unwrap();
    assert_eq!(page.total_items, 1);
}

#[tokio::test]
async fn a_collection_from_before_automatic_search_is_indexed_at_the_next_start() {
    let db = TempDb::new("heal-search");
    let store = db.open();
    store.migrate().await.unwrap();
    seed(&store).await;
    db.raw().execute_batch("DROP TRIGGER __fts_notes_ai; DROP TRIGGER __fts_notes_ad; DROP TRIGGER __fts_notes_au; DROP TABLE __fts_notes;").unwrap();

    store.migrate().await.unwrap();
    let query = sluurp::storage::ListQuery { search: Some("upgrade".into()), ..Default::default() };
    let page = store.list_records("notes", &query, &Auth::superuser()).await.unwrap();
    assert_eq!(page.total_items, 1);
}

#[tokio::test]
async fn a_database_from_a_newer_binary_is_refused() {
    let db = TempDb::new("future");
    {
        let store = db.open();
        store.migrate().await.unwrap();
    }
    db.raw()
        .execute(
            "INSERT INTO __migrations (version, name, applied_at, took_ms, sluurp, checksum, content)
             VALUES (?1, 'V99__from_the_future.sql', '2030-01-01T00:00:00Z', 0, '9.9.9', '', '')",
            [migrations::latest_version() + 5],
        )
        .unwrap();

    let store = db.open();
    let err = store.migrate().await.unwrap_err().to_string();
    assert!(
        err.contains("newer Sluurp"),
        "expected a refusal to downgrade, got: {err}"
    );
}

#[test]
fn two_processes_opening_one_database_do_not_race_to_migrate() {
    // A swarm shares a data directory, so two nodes starting together both
    // open the same file and both try to bring it up to date. Reading the
    // ledger outside a transaction let both see it empty, both apply
    // everything, and the second fail on the version it had just watched the
    // first insert — which is what made the cluster tests flaky and would
    // have been a failed rollout in earnest.
    //
    // Driven at the level the race happens rather than through the store: a
    // barrier releases every thread into `run` at once.
    //
    // Honest about what this is: a guard, not a proof. The original
    // interleaving needed one thread to read the ledger and another to
    // commit before the first wrote, and reproducing that reliably would
    // mean a delay injected into the runner. What makes the bug impossible
    // now is structural — the write lock is held from before the ledger is
    // read until after the last row is inserted — and this catches a gross
    // regression of that.
    let db = TempDb::new("race");
    let sys = Sys::production();

    let gate = std::sync::Arc::new(std::sync::Barrier::new(8));
    let mut racers = Vec::new();
    for _ in 0..8 {
        let path = db.0.clone();
        let gate = gate.clone();
        let sys = sys.clone();
        racers.push(std::thread::spawn(move || {
            let mut conn = Connection::open(&path).unwrap();
            // The timeout the pool gives every connection, which is what
            // makes a second writer wait rather than fail at once.
            conn.busy_timeout(std::time::Duration::from_secs(5))
                .unwrap();
            // As the store's connections open: with this node's own file beside.
            sluurp::storage::node::on_connect(&conn, Some(&path)).unwrap();
            gate.wait();
            migrations::run(&mut conn, &sys).map(|applied| applied.len())
        }));
    }

    let mut total = 0;
    for racer in racers {
        total += racer
            .join()
            .expect("a thread panicked")
            .expect("migrating a database another thread is migrating");
    }

    // Exactly one thread did the work; the other seven found it done.
    assert_eq!(total as i64, migrations::latest_version());

    let conn = db.raw();
    let rows: i64 = conn
        .query_row("SELECT COUNT(*) FROM __migrations", [], |r| r.get(0))
        .unwrap();
    assert_eq!(rows, migrations::latest_version());
}

#[tokio::test]
async fn migrating_again_applies_nothing() {
    // The property a retry depends on: a run that did not commit can simply
    // be run again, and one that did changes nothing.
    let db = TempDb::new("idempotent");
    let store = db.open();
    store.migrate().await.unwrap();

    let conn = db.raw();
    let before: i64 = conn
        .query_row("SELECT COUNT(*) FROM __migrations", [], |r| r.get(0))
        .unwrap();
    drop(conn);

    store.migrate().await.unwrap();
    let conn = db.raw();
    let after: i64 = conn
        .query_row("SELECT COUNT(*) FROM __migrations", [], |r| r.get(0))
        .unwrap();
    assert_eq!(before, after, "a second run re-applied something");
}

#[tokio::test]
async fn the_database_itself_refuses_to_change_a_write_once_field() {
    let db = TempDb::new("write-once");
    let store = db.open();
    store.migrate().await.unwrap();

    store
        .create_collection(
            serde_json::from_value::<NewCollection>(json!({
                "name": "absences",
                "schema": [
                    { "name": "pupil", "type": "text", "immutable": true },
                    { "name": "comments", "type": "text" }
                ],
                "rules": { "list": "", "view": "", "create": "" }
            }))
            .unwrap(),
        )
        .await
        .unwrap();

    let mut row = Record::new();
    row.insert("pupil".into(), json!("lisa"));
    row.insert("comments".into(), json!("dentist"));
    let made = store
        .create_record("absences", row, &Auth::superuser())
        .await
        .unwrap();
    let id = made["id"].as_str().unwrap().to_string();

    // Straight at the table, going around every check the API makes. This is
    // the point of the trigger: a rule only the request path enforces is a
    // rule until something else writes.
    let conn = db.raw();
    let refused = conn.execute(
        "UPDATE \"absences\" SET \"pupil\" = ?1 WHERE id = ?2",
        rusqlite::params!["bart", &id],
    );
    let message = refused.unwrap_err().to_string();
    assert!(message.contains("cannot be changed"), "{message}");

    // The rest of the row is still an ordinary row.
    conn.execute(
        "UPDATE \"absences\" SET \"comments\" = ?1 WHERE id = ?2",
        rusqlite::params!["off sick", &id],
    )
    .unwrap();

    let after = store
        .get_record("absences", &id, &Auth::superuser())
        .await
        .unwrap();
    assert_eq!(after["pupil"], "lisa");
    assert_eq!(after["comments"], "off sick");
}

#[tokio::test]
async fn a_database_written_before_the_guard_existed_gets_it_on_the_next_start() {
    let db = TempDb::new("write-once-heal");
    {
        let store = db.open();
        store.migrate().await.unwrap();
        store
            .create_collection(
                serde_json::from_value::<NewCollection>(json!({
                    "name": "absences",
                    "schema": [{ "name": "pupil", "type": "text", "immutable": true }],
                    "rules": { "list": "", "view": "", "create": "" }
                }))
                .unwrap(),
            )
            .await
            .unwrap();
    }

    // What such a database looks like: the schema says write-once and there
    // is no trigger, because the version that wrote it had none.
    db.raw()
        .execute_batch("DROP TRIGGER \"wo_absences\"")
        .unwrap();

    let store = db.open();
    store.migrate().await.unwrap();

    let guards: i64 = db
        .raw()
        .query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'trigger' AND name = 'wo_absences'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(guards, 1, "the guard was not put back");
}

/// A project deleted is put away, not erased: its database moves under
/// snapshots/deleted, it's no longer listed, and the default one stays.
#[tokio::test]
async fn a_deleted_project_is_put_away() {
    let dir = crate::harness::scratch_dir("sluurp-delete-project");
    let projects = sluurp::projects::Projects::on_disk(dir.clone(), sluurp::sys::Sys::production());
    projects.get("scratch").await.unwrap();
    assert!(projects.list().await.contains(&"scratch".to_string()));
    let (kept, moved) = projects.remove("scratch").await.unwrap();
    assert!(moved);
    assert!(kept.join("scratch.db").exists(), "kept at {}", kept.display());
    assert!(!dir.join("scratch.db").exists());
    assert!(!projects.list().await.contains(&"scratch".to_string()));
    assert!(projects.remove("default").await.is_err());
    assert!(projects.remove("nothing").await.is_err());

    // Still held open (a job, an agent): gone at once, its files moved when they're let go.
    let held = projects.get("held").await.unwrap();
    let (_, moved) = projects.remove("held").await.unwrap();
    assert!(!projects.list().await.contains(&"held".to_string()));
    assert!(projects.get("held").await.is_err(), "can't be opened again meanwhile");
    if !moved {
        drop(held);
        // A server started now finishes it.
        let again = sluurp::projects::Projects::on_disk(dir.clone(), sluurp::sys::Sys::production());
        assert!(!dir.join("held.db").exists());
        assert!(!again.list().await.contains(&"held".to_string()));
    }
}
