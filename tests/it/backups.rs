//! Backups taken, listed, fetched and removed through the API.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;

#[tokio::test]
async fn a_backup_is_taken_listed_downloaded_and_deleted() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    let (status, taken) = admin.post("/api/backups", &json!({})).await;
    assert_eq!(status, 201, "{taken}");
    let name = taken["name"].as_str().unwrap().to_string();
    assert_eq!(taken["reason"], "manual");
    assert!(taken["bytes"].as_u64().unwrap() > 0, "{taken}");
    assert!(
        taken["projects"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p == "default"),
        "{taken}"
    );

    let (_, list) = admin.get("/api/backups").await;
    assert_eq!(list["items"][0]["name"], name.as_str(), "{list}");

    // Each project's copy is a SQLite file of its own.
    let (status, bytes, _) = admin
        .download(&format!("/api/backups/{name}/default.db"))
        .await;
    assert_eq!(status, 200);
    assert!(bytes.starts_with(b"SQLite format 3"), "not a database");

    assert_eq!(admin.delete(&format!("/api/backups/{name}")).await, 204);
    let (_, list) = admin.get("/api/backups").await;
    assert_eq!(list["items"].as_array().unwrap().len(), 0, "{list}");
}

/// Through the API: a second backup after a small change stores little, says so (`stored`), and
/// still downloads whole after the first, which held the whole database, is deleted.
#[tokio::test]
async fn a_backup_keeps_only_what_changed() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    let (status, first) = admin.post("/api/backups", &json!({})).await;
    assert_eq!(status, 201, "{first}");
    let (status, made) = admin
        .post("/api/collections/users/records", &json!({ "org": "springfieldes", "email": "ralph@springfield.k12.us", "password": USER_PASSWORD }))
        .await;
    assert_eq!(status, 201, "{made}");
    let (_, second) = admin.post("/api/backups", &json!({})).await;
    let stored = |b: &serde_json::Value| b["stored"].as_u64().unwrap();
    assert!(stored(&second) < stored(&first) / 2, "a small change stores little: {second} after {first}");
    assert_eq!(second["bytes"], first["bytes"], "and still restores the whole databases");

    let name = |b: &serde_json::Value| b["name"].as_str().unwrap().to_string();
    assert_eq!(admin.delete(&format!("/api/backups/{}", name(&first))).await, 204);
    let (status, bytes, _) = admin.download(&format!("/api/backups/{}/default.db", name(&second))).await;
    assert_eq!(status, 200);
    let copy = std::env::temp_dir().join(format!("sluurp-api-backup-{}.db", std::process::id()));
    std::fs::write(&copy, &bytes).unwrap();
    let conn = rusqlite::Connection::open(&copy).unwrap();
    let tables: Vec<String> = conn.prepare("SELECT name FROM sqlite_schema WHERE type = 'table'").unwrap().query_map([], |r| r.get(0)).unwrap().map(|r| r.unwrap()).collect();
    let ralph: i64 = conn
        .query_row("SELECT count(*) FROM _users WHERE email = 'ralph@springfield.k12.us'", [], |r| r.get(0))
        .unwrap_or_else(|e| panic!("{e}; the backup has {} bytes and the tables {tables:?}", bytes.len()));
    drop(conn);
    let _ = std::fs::remove_file(&copy);
    assert_eq!(ralph, 1, "the second backup has what was written before it");
}

/// `sluurp restore` of a backup kept as LTX: the database put back together over the project's.
#[tokio::test]
async fn restore_puts_an_ltx_backup_back() {
    let s = Server::start().await;
    s.seed_school().await;
    let (_, taken) = s.admin().post("/api/backups", &json!({})).await;
    let name = taken["name"].as_str().unwrap().to_string();
    let snapshots = s.snapshots_dir();
    assert!(snapshots.join(&name).join("default.ltx").is_file(), "kept as an LTX file");

    // Restored into a data directory of its own, as `sluurp restore` does with the server stopped.
    let data = std::env::temp_dir().join(format!("sluurp-restore-ltx-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let target = data.join("snapshots").join(&name);
    std::fs::create_dir_all(&target).unwrap();
    for f in std::fs::read_dir(snapshots.join(&name)).unwrap().flatten() {
        std::fs::copy(f.path(), target.join(f.file_name())).unwrap();
    }
    let restored = sluurp::backups::restore(&data, "latest", Some("default")).unwrap();
    assert_eq!(restored, vec!["default".to_string()]);
    let people: i64 = rusqlite::Connection::open(data.join("default.db"))
        .unwrap()
        .query_row("SELECT count(*) FROM users", [], |r| r.get(0))
        .unwrap();
    assert!(people > 0, "the school's people are back");
    let _ = std::fs::remove_dir_all(&data);
}

#[tokio::test]
async fn backups_are_for_superusers_and_names_stay_in_their_directory() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s
        .login("users", "edna@springfield.k12.us", USER_PASSWORD)
        .await;
    assert_eq!(edna.get("/api/backups").await.0, 403);
    assert_eq!(edna.post("/api/backups", &json!({})).await.0, 403);

    let (status, _, _) = s
        .admin()
        .download("/api/backups/..%2F..%2Fsecrets/default.db")
        .await;
    assert_eq!(status, 404);
}

/// `sluurp restore`: a backup's file put back over the project's, what was
/// there kept first, and refused while something has the file open.
#[test]
fn restore_puts_a_backup_back_and_keeps_what_was_there() {
    let data = std::env::temp_dir().join(format!("sluurp-restore-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let backup = data.join("snapshots").join("2026-09-25T10-00-00Z-manual");
    std::fs::create_dir_all(&backup).unwrap();
    let write = |path: &std::path::Path, text: &str| {
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.execute_batch(&format!(
            "PRAGMA journal_mode = WAL; CREATE TABLE t (v TEXT); INSERT INTO t VALUES ('{text}');"
        ))
        .unwrap();
    };
    let read = |path: &std::path::Path| {
        rusqlite::Connection::open(path)
            .unwrap()
            .query_row("SELECT v FROM t", [], |r| r.get::<_, String>(0))
            .unwrap()
    };
    write(&backup.join("default.db"), "then");
    let project = data.join("default.db");
    write(&project, "now");

    // Open elsewhere: refused, and nothing touched.
    let holder = rusqlite::Connection::open(&project).unwrap();
    holder
        .query_row("SELECT count(*) FROM t", [], |r| r.get::<_, i64>(0))
        .unwrap();
    let refused = sluurp::backups::restore(&data, "latest", None)
        .unwrap_err()
        .to_string();
    assert!(refused.contains("stop the server"), "{refused}");
    drop(holder);
    assert_eq!(read(&project), "now");

    let restored = sluurp::backups::restore(&data, "latest", None).unwrap();
    assert_eq!(restored, vec!["default".to_string()]);
    assert_eq!(read(&project), "then");
    let kept = data
        .join("snapshots")
        .join("2026-09-25T10-00-00Z-manual-before-restore")
        .join("default.db");
    assert_eq!(
        read(&kept),
        "now",
        "what was there is kept, as a backup of its own"
    );

    assert!(sluurp::backups::restore(&data, "latest", Some("nothing")).is_err());
    let _ = std::fs::remove_dir_all(&data);
}

/// A server that stopped without checkpointing (a crash) leaves writes only in the WAL, and no `-shm`.
/// Restoring then keeps them: they go into the database before the copy made "before restore", not
/// away with the WAL.
#[test]
fn restore_keeps_writes_that_were_only_in_the_wal() {
    let data = std::env::temp_dir().join(format!("sluurp-restore-wal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&data);
    let backup = data.join("snapshots").join("2026-09-25T10-00-00Z-manual");
    std::fs::create_dir_all(&backup).unwrap();
    rusqlite::Connection::open(backup.join("default.db")).unwrap().execute_batch("CREATE TABLE t (v TEXT); INSERT INTO t VALUES ('then');").unwrap();
    // Written in WAL mode, never checkpointed, then the files as a crash leaves them: database and WAL.
    let elsewhere = data.join("running");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let live = elsewhere.join("default.db");
    let conn = rusqlite::Connection::open(&live).unwrap();
    conn.execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0; CREATE TABLE t (v TEXT); INSERT INTO t VALUES ('only in the wal');").unwrap();
    std::fs::copy(&live, data.join("default.db")).unwrap();
    std::fs::copy(elsewhere.join("default.db-wal"), data.join("default.db-wal")).unwrap();
    drop(conn);
    assert!(data.join("default.db-wal").exists() && !data.join("default.db-shm").exists());

    sluurp::backups::restore(&data, "latest", None).unwrap();
    let kept = data.join("snapshots").join("2026-09-25T10-00-00Z-manual-before-restore").join("default.db");
    let v: String = rusqlite::Connection::open(&kept).unwrap().query_row("SELECT v FROM t", [], |r| r.get(0)).unwrap();
    assert_eq!(v, "only in the wal", "the copy kept before restoring has what was only in the WAL");
    let _ = std::fs::remove_dir_all(&data);
}
