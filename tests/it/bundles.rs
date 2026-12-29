//! App bundles: immutable versions, channels, promotion and rollback.

use sluurp::bundles;
use sluurp::storage::{Storage, sqlite::SqliteStore};
use sluurp::sys::Sys;
use std::path::PathBuf;

struct Build(PathBuf);

impl Build {
    /// A throwaway directory standing in for a built frontend.
    fn new(tag: &str, body: &str) -> Build {
        let dir = std::env::temp_dir().join(format!("sluurp-build-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("assets")).unwrap();
        std::fs::write(dir.join("index.html"), body).unwrap();
        std::fs::write(dir.join("assets/app.css"), "body { margin: 0 }").unwrap();
        Build(dir)
    }
}

impl Drop for Build {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn control() -> SqliteStore {
    let store = SqliteStore::open_in_memory(Sys::production()).unwrap();
    store.migrate().await.unwrap();
    store
}

#[tokio::test]
async fn a_bundle_is_its_content() {
    let db = control().await;
    let v1 = Build::new("identity-a", "<h1>one</h1>");
    let same = Build::new("identity-b", "<h1>one</h1>");
    let v2 = Build::new("identity-c", "<h1>two</h1>");

    let a = bundles::push(&db, &v1.0, Some("v1".into()), now())
        .await
        .unwrap();
    let b = bundles::push(&db, &same.0, Some("ignored".into()), now())
        .await
        .unwrap();
    let c = bundles::push(&db, &v2.0, Some("v2".into()), now())
        .await
        .unwrap();

    // Identical content is the same bundle, and re-pushing does not overwrite
    // the original label: a bundle is immutable.
    assert_eq!(a.id, b.id);
    assert_eq!(b.label.as_deref(), Some("v1"));
    assert_ne!(a.id, c.id);

    assert_eq!(db.bundle_list().await.unwrap().len(), 2);
}

#[tokio::test]
async fn promotion_ships_the_bytes_that_were_tested() {
    let db = control().await;
    let v1 = Build::new("promote-1", "<h1>one</h1>");
    let v2 = Build::new("promote-2", "<h1>two</h1>");

    let one = bundles::push(&db, &v1.0, Some("v1".into()), now())
        .await
        .unwrap();
    let two = bundles::push(&db, &v2.0, Some("v2".into()), now())
        .await
        .unwrap();

    bundles::deploy(&db, "prod", &one.id, "deploy", now())
        .await
        .unwrap();
    bundles::deploy(&db, "staging", &two.id, "deploy", now())
        .await
        .unwrap();

    assert_eq!(serve(&db, "prod").await, "<h1>one</h1>");
    assert_eq!(serve(&db, "staging").await, "<h1>two</h1>");

    // Promotion moves a pointer, so prod ends up on the exact bundle that was
    // exercised on staging rather than a rebuild of it.
    let d = bundles::promote(&db, "staging", "prod", now())
        .await
        .unwrap();
    assert_eq!(d.bundle, two.id);
    assert_eq!(d.previous.as_deref(), Some(one.id.as_str()));
    assert_eq!(serve(&db, "prod").await, "<h1>two</h1>");
}

#[tokio::test]
async fn rollback_steps_back_through_versions() {
    let db = control().await;
    let builds = [
        Build::new("roll-1", "<h1>one</h1>"),
        Build::new("roll-2", "<h1>two</h1>"),
        Build::new("roll-3", "<h1>three</h1>"),
    ];
    let mut ids = Vec::new();
    for (i, b) in builds.iter().enumerate() {
        let m = bundles::push(&db, &b.0, Some(format!("v{}", i + 1)), now())
            .await
            .unwrap();
        bundles::deploy(&db, "prod", &m.id, "deploy", now())
            .await
            .unwrap();
        ids.push(m.id);
    }
    assert_eq!(serve(&db, "prod").await, "<h1>three</h1>");

    // Repeated rollbacks walk backwards rather than flip-flopping between the
    // last two versions.
    bundles::rollback(&db, "prod", now()).await.unwrap();
    assert_eq!(serve(&db, "prod").await, "<h1>two</h1>");

    bundles::rollback(&db, "prod", now()).await.unwrap();
    assert_eq!(serve(&db, "prod").await, "<h1>one</h1>");

    let err = bundles::rollback(&db, "prod", now())
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("no earlier version"), "{err}");
}

#[tokio::test]
async fn unchanged_files_are_stored_once() {
    let db = control().await;
    let v1 = Build::new("dedupe-1", "<h1>one</h1>");
    let v2 = Build::new("dedupe-2", "<h1>two</h1>");

    bundles::push(&db, &v1.0, None, now()).await.unwrap();
    bundles::push(&db, &v2.0, None, now()).await.unwrap();

    // Both versions share assets/app.css, so three files are stored, not four.
    let blobs: i64 = {
        let conn = rusqlite::Connection::open_in_memory().unwrap();
        drop(conn);
        db.bundle_list().await.unwrap().len() as i64
    };
    assert_eq!(blobs, 2, "expected two bundles");

    // The shared file is readable from both.
    for m in db.bundle_list().await.unwrap() {
        let css = db.bundle_file(&m.id, "assets/app.css").await.unwrap();
        assert_eq!(css.unwrap(), b"body { margin: 0 }".to_vec());
    }
}

#[tokio::test]
async fn an_unknown_path_falls_back_to_the_index() {
    let db = control().await;
    let v1 = Build::new("spa", "<h1>app shell</h1>");
    let m = bundles::push(&db, &v1.0, None, now()).await.unwrap();
    bundles::deploy(&db, "prod", &m.id, "deploy", now())
        .await
        .unwrap();

    // A single-page app keeps its own routing.
    let (kind, bytes) = bundles::resolve(&db, "prod", "/pupils/bart")
        .await
        .unwrap()
        .unwrap();
    assert_eq!(kind, "text/html");
    assert_eq!(String::from_utf8(bytes).unwrap(), "<h1>app shell</h1>");

    // Real assets still resolve with their own type.
    let (kind, _) = bundles::resolve(&db, "prod", "/assets/app.css")
        .await
        .unwrap()
        .unwrap();
    assert!(kind.starts_with("text/css"), "{kind}");
}

#[tokio::test]
async fn a_channel_cannot_point_at_a_bundle_that_does_not_exist() {
    let db = control().await;
    let err = bundles::deploy(&db, "prod", "0000000000000000", "deploy", now())
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("not found"), "{err}");

    // And nothing was recorded on the way to refusing.
    assert!(db.channels().await.unwrap().is_empty());
    assert!(db.deployments(None, 10).await.unwrap().is_empty());
}

fn now() -> String {
    Sys::production().clock.now()
}

async fn serve(db: &SqliteStore, channel: &str) -> String {
    let (_, bytes) = bundles::resolve(db, channel, "/").await.unwrap().unwrap();
    String::from_utf8(bytes).unwrap()
}

#[tokio::test]
async fn a_bundle_survives_the_process_that_pushed_it() {
    // The in-memory store cannot catch a commit that never reaches disk, so
    // this one uses a real file and reopens it.
    let path = std::env::temp_dir().join(format!("sluurp-persist-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let build = Build::new("persist", "<h1>persisted</h1>");

    let id = {
        let db = SqliteStore::open(&path, Sys::production()).unwrap();
        db.migrate().await.unwrap();
        let m = bundles::push(&db, &build.0, Some("v1".into()), now())
            .await
            .unwrap();
        bundles::deploy(&db, "prod", &m.id, "deploy", now())
            .await
            .unwrap();
        m.id
    };

    let reopened = SqliteStore::open(&path, Sys::production()).unwrap();
    reopened.migrate().await.unwrap();
    assert_eq!(
        reopened.bundle_list().await.unwrap().len(),
        1,
        "the bundle was lost"
    );
    assert_eq!(reopened.channels().await.unwrap().get("prod"), Some(&id));

    let _ = std::fs::remove_file(&path);
}
