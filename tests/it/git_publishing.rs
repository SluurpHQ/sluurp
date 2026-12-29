//! Publishing an app from a git repository.
//!
//! These drive a real repository created on disk, so the whole path — clone,
//! bundle, deploy — runs for real without touching the network.

use sluurp::bundles;
use sluurp::gitsync::{self, AppSource};
use sluurp::storage::{Storage, sqlite::SqliteStore};
use sluurp::sys::Sys;
use std::path::{Path, PathBuf};

/// A git repository on disk, with a working tree we can commit to.
struct Repo(PathBuf);

impl Repo {
    fn new(tag: &str) -> Repo {
        let dir = std::env::temp_dir().join(format!("sluurp-repo-{}-{tag}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        git2::Repository::init(&dir).unwrap();
        Repo(dir)
    }

    /// Write files and commit them, returning the commit id.
    fn commit(&self, files: &[(&str, &str)], message: &str) -> String {
        for (path, contents) in files {
            let full = self.0.join(path);
            if let Some(parent) = full.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(full, contents).unwrap();
        }

        let repo = git2::Repository::open(&self.0).unwrap();
        let mut index = repo.index().unwrap();
        index
            .add_all(["*"].iter(), git2::IndexAddOption::DEFAULT, None)
            .unwrap();
        index.write().unwrap();
        let tree = repo.find_tree(index.write_tree().unwrap()).unwrap();
        let who = git2::Signature::now("Test", "test@example.com").unwrap();

        let parents = match repo.head().ok().and_then(|h| h.peel_to_commit().ok()) {
            Some(parent) => vec![parent],
            None => Vec::new(),
        };
        let id = repo
            .commit(
                Some("HEAD"),
                &who,
                &who,
                message,
                &tree,
                &parents.iter().collect::<Vec<_>>(),
            )
            .unwrap();
        id.to_string()
    }

    /// The URL a clone would use. git2 handles plain paths on every platform.
    fn url(&self) -> String {
        self.0.to_string_lossy().replace('\\', "/")
    }

    /// The branch this repository's HEAD is on.
    fn branch(&self) -> String {
        let repo = git2::Repository::open(&self.0).unwrap();
        let head = repo.head().unwrap();
        head.shorthand().unwrap().to_string()
    }
}

impl Drop for Repo {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn control() -> SqliteStore {
    let db = SqliteStore::open_in_memory(Sys::production()).unwrap();
    db.migrate().await.unwrap();
    db
}

async fn connect(db: &SqliteStore, repo: &Repo, name: &str, subdir: &str, channel: &str) {
    db.put_app_source(AppSource {
        name: name.to_string(),
        repo: repo.url(),
        branch: repo.branch(),
        subdir: subdir.to_string(),
        channel: channel.to_string(),
        token: None,
        webhook_secret: Some("shhh".into()),
        last_commit: None,
        last_synced: None,
        created_at: now(),
    })
    .await
    .unwrap();
}

fn now() -> String {
    Sys::production().clock.now()
}

async fn served(db: &SqliteStore, channel: &str) -> String {
    let (_, bytes) = bundles::resolve(db, channel, "/").await.unwrap().unwrap();
    String::from_utf8(bytes).unwrap()
}

#[tokio::test]
async fn a_sync_publishes_the_current_commit() {
    let repo = Repo::new("publish");
    let commit = repo.commit(&[("index.html", "<h1>from git</h1>")], "initial");
    let db = control().await;
    connect(&db, &repo, "school", "", "prod").await;

    let report = gitsync::sync(&db, "school", now()).await.unwrap();
    assert_eq!(report.commit, commit);
    assert!(report.deployed);
    assert_eq!(served(&db, "prod").await, "<h1>from git</h1>");

    // The bundle records where it came from, and the app records how far it
    // has got.
    let manifest = db.bundle_manifest(&report.bundle).await.unwrap();
    assert_eq!(manifest.commit.as_deref(), Some(commit.as_str()));
    assert!(manifest.label.unwrap().contains(&commit[..7]));

    let source = db.app_source("school").await.unwrap().unwrap();
    assert_eq!(source.last_commit.as_deref(), Some(commit.as_str()));
    assert!(source.last_synced.is_some());
}

#[tokio::test]
async fn a_new_commit_becomes_a_new_version() {
    let repo = Repo::new("second");
    repo.commit(&[("index.html", "<h1>one</h1>")], "first");
    let db = control().await;
    connect(&db, &repo, "school", "", "prod").await;

    let first = gitsync::sync(&db, "school", now()).await.unwrap();
    repo.commit(&[("index.html", "<h1>two</h1>")], "second");
    let second = gitsync::sync(&db, "school", now()).await.unwrap();

    assert_ne!(first.bundle, second.bundle);
    assert_eq!(served(&db, "prod").await, "<h1>two</h1>");

    // And the usual rollback works on a git-published app, because a sync is
    // an ordinary deploy underneath.
    bundles::rollback(&db, "prod", now()).await.unwrap();
    assert_eq!(served(&db, "prod").await, "<h1>one</h1>");
}

#[tokio::test]
async fn re_syncing_unchanged_content_changes_nothing() {
    let repo = Repo::new("idempotent");
    repo.commit(&[("index.html", "<h1>same</h1>")], "only");
    let db = control().await;
    connect(&db, &repo, "school", "", "prod").await;

    let first = gitsync::sync(&db, "school", now()).await.unwrap();
    assert!(first.deployed);

    // Bundles are content-addressed, so nothing new is stored and the channel
    // is left alone rather than redeployed to the same thing.
    let second = gitsync::sync(&db, "school", now()).await.unwrap();
    assert_eq!(second.bundle, first.bundle);
    assert!(!second.deployed);
    assert_eq!(db.bundle_list().await.unwrap().len(), 1);
    assert_eq!(db.deployments(Some("prod"), 10).await.unwrap().len(), 1);
}

#[tokio::test]
async fn only_the_configured_subdirectory_is_published() {
    let repo = Repo::new("subdir");
    repo.commit(
        &[
            ("README.md", "not part of the app"),
            ("app/index.html", "<h1>app</h1>"),
            ("app/style.css", "body{}"),
        ],
        "with a subdirectory",
    );
    let db = control().await;
    connect(&db, &repo, "school", "app", "prod").await;

    let report = gitsync::sync(&db, "school", now()).await.unwrap();
    assert_eq!(served(&db, "prod").await, "<h1>app</h1>");

    // The repository root is not in the bundle.
    assert!(
        db.bundle_file(&report.bundle, "README.md")
            .await
            .unwrap()
            .is_none()
    );
    assert!(
        db.bundle_file(&report.bundle, "style.css")
            .await
            .unwrap()
            .is_some()
    );
}

#[tokio::test]
async fn git_metadata_never_reaches_the_bundle() {
    let repo = Repo::new("nogit");
    let commit = repo.commit(&[("index.html", "<h1>clean</h1>")], "only");
    let db = control().await;
    connect(&db, &repo, "school", "", "prod").await;

    let report = gitsync::sync(&db, "school", now()).await.unwrap();
    let manifest = db.bundle_manifest(&report.bundle).await.unwrap();

    // One file: the app. Shipping .git would leak the whole history.
    assert_eq!(manifest.files, 1, "the checkout's .git was bundled");
    assert!(
        db.bundle_file(&report.bundle, ".git/config")
            .await
            .unwrap()
            .is_none()
    );
    assert_eq!(report.commit, commit);
}

#[tokio::test]
async fn a_branch_maps_onto_its_own_channel() {
    let repo = Repo::new("branches");
    repo.commit(&[("index.html", "<h1>main</h1>")], "on main");
    let main_branch = repo.branch();

    // A second branch standing in for a pull request.
    {
        let opened = git2::Repository::open(&repo.0).unwrap();
        let head = opened.head().unwrap().peel_to_commit().unwrap();
        opened.branch("preview", &head, false).unwrap();
        opened.set_head("refs/heads/preview").unwrap();
        opened.checkout_head(None).unwrap();
    }
    repo.commit(&[("index.html", "<h1>preview</h1>")], "on preview");

    let db = control().await;
    connect(&db, &repo, "school-main", "", "prod").await;
    db.put_app_source(AppSource {
        name: "school-preview".into(),
        repo: repo.url(),
        branch: "preview".into(),
        subdir: String::new(),
        channel: "preview".into(),
        token: None,
        webhook_secret: None,
        last_commit: None,
        last_synced: None,
        created_at: now(),
    })
    .await
    .unwrap();

    // The main source still tracks its own branch, not whatever HEAD is.
    db.put_app_source(AppSource {
        name: "school-main".into(),
        repo: repo.url(),
        branch: main_branch,
        subdir: String::new(),
        channel: "prod".into(),
        token: None,
        webhook_secret: None,
        last_commit: None,
        last_synced: None,
        created_at: now(),
    })
    .await
    .unwrap();

    gitsync::sync(&db, "school-main", now()).await.unwrap();
    gitsync::sync(&db, "school-preview", now()).await.unwrap();

    assert_eq!(served(&db, "prod").await, "<h1>main</h1>");
    assert_eq!(served(&db, "preview").await, "<h1>preview</h1>");
}

#[tokio::test]
async fn a_missing_subdirectory_is_reported_rather_than_published_empty() {
    let repo = Repo::new("badsubdir");
    repo.commit(&[("index.html", "<h1>root only</h1>")], "only");
    let db = control().await;
    connect(&db, &repo, "school", "does-not-exist", "prod").await;

    let err = gitsync::sync(&db, "school", now())
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("does not exist"), "{err}");
    assert!(db.channels().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_checkout_does_not_outlive_the_sync() {
    let repo = Repo::new("cleanup");
    repo.commit(&[("index.html", "<h1>x</h1>")], "only");
    let db = control().await;
    // A name of its own: sibling tests run in the same process and may have
    // their own checkouts legitimately in flight.
    connect(&db, &repo, "cleanup_probe", "", "prod").await;

    gitsync::sync(&db, "cleanup_probe", now()).await.unwrap();

    // Git leaves read-only files behind, which is exactly what stops a naive
    // recursive delete on Windows.
    let mine = &bundles::blob_hash(b"cleanup_probe")[..8];
    let leaked: Vec<PathBuf> = std::fs::read_dir(std::env::temp_dir())
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("sluurp-sync-") && n.contains(mine))
        })
        .collect();
    assert!(leaked.is_empty(), "checkouts left behind: {leaked:?}");
}

// ------------------------------------------------------------- webhooks

#[test]
fn a_github_signature_is_required_to_be_correct() {
    let secret = "shhh";
    let body = br#"{"ref":"refs/heads/main"}"#;

    // Computed independently of the implementation, from GitHub's algorithm:
    // HMAC-SHA256 of the raw body, keyed by the secret, hex, "sha256=" prefix.
    let expected = reference_hmac(secret.as_bytes(), body);
    let signature = format!("sha256={expected}");

    assert!(gitsync::webhook_is_authentic(
        secret,
        body,
        Some(&signature),
        None
    ));
    assert!(!gitsync::webhook_is_authentic(
        "wrong",
        body,
        Some(&signature),
        None
    ));
    assert!(!gitsync::webhook_is_authentic(
        secret,
        br#"{"ref":"refs/heads/evil"}"#,
        Some(&signature),
        None
    ));
    assert!(!gitsync::webhook_is_authentic(secret, body, None, None));
    assert!(!gitsync::webhook_is_authentic(
        secret,
        body,
        Some("sha256=00"),
        None
    ));
}

#[test]
fn a_gitlab_token_is_compared_whole() {
    let secret = "shhh";
    assert!(gitsync::webhook_is_authentic(
        secret,
        b"{}",
        None,
        Some("shhh")
    ));
    assert!(!gitsync::webhook_is_authentic(
        secret,
        b"{}",
        None,
        Some("shh")
    ));
    assert!(!gitsync::webhook_is_authentic(
        secret,
        b"{}",
        None,
        Some("shhhh")
    ));
    assert!(!gitsync::webhook_is_authentic(
        secret,
        b"{}",
        None,
        Some("")
    ));
}

/// A second HMAC implementation, so the test does not merely agree with the
/// code under test about what HMAC means.
pub(crate) fn reference_hmac(key: &[u8], message: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut block = [0u8; 64];
    if key.len() > 64 {
        block[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        block[..key.len()].copy_from_slice(key);
    }
    let inner: Vec<u8> = block.iter().map(|b| b ^ 0x36).collect();
    let outer: Vec<u8> = block.iter().map(|b| b ^ 0x5c).collect();

    let mut h = Sha256::new();
    h.update(&inner);
    h.update(message);
    let digest = h.finalize();

    let mut h2 = Sha256::new();
    h2.update(&outer);
    h2.update(digest);
    h2.finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
}

/// Keeps `Path` in use for readers of the helper signatures above.
#[allow(dead_code)]
fn _paths(_: &Path) {}
