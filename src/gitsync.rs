//! Publishing an app straight from a git repository.
//!
//! The shape is Cloudflare Pages': connect a repo and a branch, and each sync
//! turns the current commit into a bundle and points a channel at it. It is
//! simpler here than at Pages, because a Sluurp-enabled app has no build step
//! — "building" is reading a directory — so there is no build container, no
//! toolchain detection and no build cache to get wrong.
//!
//! Everything a sync produces flows into the machinery that already exists:
//! the bundle is content-addressed, so a sync that changes nothing costs
//! nothing and creates no new version; the channel move is the same pointer
//! write as a manual deploy; and a bad deploy is undone by the same
//! `rollback`. A branch maps cleanly onto a channel, which is what makes
//! per-branch preview environments fall out rather than need building.

use crate::bundles::{self, Manifest};
use crate::error::{Error, Result};
use crate::storage::Storage;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppSource {
    pub name: String,
    pub repo: String,
    pub branch: String,
    /// Subdirectory holding the app, empty for the repository root.
    #[serde(default)]
    pub subdir: String,
    /// Channel a sync deploys to.
    pub channel: String,
    /// Access token for a private repository. Never returned by the API.
    #[serde(skip_serializing)]
    pub token: Option<String>,
    /// Shared secret a webhook must prove it knows.
    #[serde(skip_serializing)]
    pub webhook_secret: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_commit: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_synced: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Serialize)]
pub struct SyncReport {
    pub app: String,
    pub commit: String,
    pub bundle: String,
    pub channel: String,
    /// False when the commit produced a bundle that already existed, which is
    /// the common case for a re-sync of unchanged content.
    pub deployed: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
}

/// Fetch a repository into `into` and return the commit it landed on.
///
/// Always a fresh shallow-ish checkout rather than an incremental fetch: a
/// working copy that survives between syncs is a working copy that can drift,
/// and the cost of re-fetching a frontend repo is small next to the class of
/// bug that avoids.
pub fn checkout(source: &AppSource, into: &Path) -> Result<String> {
    // Only the tip is needed, so ask for a shallow clone — but not every
    // transport supports one (a local path does not), so fall back to a full
    // clone rather than failing on the cheaper attempt.
    let repo = match clone(source, into, true) {
        Ok(repo) => repo,
        Err(e) if e.class() == git2::ErrorClass::Net || is_shallow_unsupported(&e) => {
            let _ = std::fs::remove_dir_all(into);
            clone(source, into, false).map_err(|e| clone_error(source, &e))?
        }
        Err(e) => return Err(clone_error(source, &e)),
    };

    let head = repo
        .head()
        .and_then(|h| h.peel_to_commit())
        .map_err(|e| Error::bad(format!("reading HEAD of {}: {}", source.repo, e.message())))?;
    Ok(head.id().to_string())
}

fn is_shallow_unsupported(e: &git2::Error) -> bool {
    e.message().contains("shallow")
}

fn clone_error(source: &AppSource, e: &git2::Error) -> Error {
    Error::bad(format!(
        "cloning {} ({}): {}",
        source.repo,
        source.branch,
        e.message()
    ))
}

fn clone(
    source: &AppSource,
    into: &Path,
    shallow: bool,
) -> std::result::Result<git2::Repository, git2::Error> {
    use git2::build::RepoBuilder;
    use git2::{FetchOptions, RemoteCallbacks};

    let mut callbacks = RemoteCallbacks::new();
    if let Some(token) = source.token.clone() {
        callbacks.credentials(move |_url, username, _allowed| {
            // Both GitHub and GitLab accept a token as the password with any
            // non-empty username; x-access-token is the documented spelling.
            git2::Cred::userpass_plaintext(username.unwrap_or("x-access-token"), &token)
        });
    }

    let mut fetch = FetchOptions::new();
    fetch.remote_callbacks(callbacks);
    if shallow {
        fetch.depth(1);
    }

    RepoBuilder::new()
        .fetch_options(fetch)
        .branch(&source.branch)
        .clone(&source.repo, into)
}

/// The directory inside a checkout that holds the app.
fn app_dir(checkout: &Path, subdir: &str) -> Result<PathBuf> {
    let trimmed = subdir.trim_matches('/');
    if trimmed.is_empty() {
        return Ok(checkout.to_path_buf());
    }
    // The subdirectory comes from configuration rather than a request, but a
    // traversal would still read outside the checkout, so reject it.
    if trimmed
        .split('/')
        .any(|part| part == ".." || part.is_empty())
    {
        return Err(Error::bad(format!("invalid subdirectory {subdir:?}")));
    }
    let dir = checkout.join(trimmed);
    if !dir.is_dir() {
        return Err(Error::bad(format!(
            "{subdir:?} does not exist in this repository"
        )));
    }
    Ok(dir)
}

/// Fetch, bundle and deploy. The whole publish, in one call.
pub async fn sync(db: &dyn Storage, name: &str, now: String) -> Result<SyncReport> {
    let source = db
        .app_source(name)
        .await?
        .ok_or_else(|| Error::NotFound(format!("app {name:?}")))?;

    // Unique per sync, not per app: keying it by name alone means two syncs
    // of the same app race each other through the same directory, and the
    // loser sees a half-deleted checkout.
    static SYNC: AtomicU64 = AtomicU64::new(0);
    let work = std::env::temp_dir().join(format!(
        "sluurp-sync-{}-{}-{}",
        std::process::id(),
        &bundles::blob_hash(name.as_bytes())[..8],
        SYNC.fetch_add(1, Ordering::Relaxed)
    ));
    let _ = remove_checkout(&work);

    // The checkout is removed whatever happens below, including on error.
    let guard = Cleanup(work.clone());
    let commit = checkout(&source, &work)?;
    let dir = app_dir(&work, &source.subdir)?;

    let label = format!("{}@{}", source.branch, &commit[..commit.len().min(7)]);
    let manifest: Manifest =
        bundles::push_from_commit(db, &dir, Some(label), Some(commit.clone()), now.clone()).await?;
    drop(guard);

    // Content-addressed, so an unchanged repository redeploys nothing.
    let channels = db.channels().await?;
    let already = channels.get(&source.channel) == Some(&manifest.id);
    let previous = channels.get(&source.channel).cloned();

    if !already {
        bundles::deploy(db, &source.channel, &manifest.id, "git sync", now.clone()).await?;
    }

    db.record_sync(name, &commit, &now).await?;

    Ok(SyncReport {
        app: name.to_string(),
        commit,
        bundle: manifest.id,
        channel: source.channel,
        deployed: !already,
        previous,
    })
}

/// Verify a webhook against the app's shared secret.
///
/// Accepts GitHub's `X-Hub-Signature-256` HMAC and GitLab's plain
/// `X-Gitlab-Token`, because those are what the two send and neither is
/// configurable at the sending end.
pub fn webhook_is_authentic(
    secret: &str,
    body: &[u8],
    signature: Option<&str>,
    plain_token: Option<&str>,
) -> bool {
    if let Some(token) = plain_token {
        return constant_time_eq(token.as_bytes(), secret.as_bytes());
    }
    let Some(signature) = signature else {
        return false;
    };
    let expected = format!("sha256={}", hmac_sha256_hex(secret.as_bytes(), body));
    constant_time_eq(signature.as_bytes(), expected.as_bytes())
}

fn hmac_sha256_hex(key: &[u8], message: &[u8]) -> String {
    use sha2::{Digest, Sha256};

    const BLOCK: usize = 64;
    let mut padded = [0u8; BLOCK];
    if key.len() > BLOCK {
        padded[..32].copy_from_slice(&Sha256::digest(key));
    } else {
        padded[..key.len()].copy_from_slice(key);
    }

    let mut inner_key = [0x36u8; BLOCK];
    let mut outer_key = [0x5cu8; BLOCK];
    for i in 0..BLOCK {
        inner_key[i] ^= padded[i];
        outer_key[i] ^= padded[i];
    }

    let mut inner = Sha256::new();
    inner.update(inner_key);
    inner.update(message);
    let inner = inner.finalize();

    let mut outer = Sha256::new();
    outer.update(outer_key);
    outer.update(inner);

    outer.finalize().iter().fold(String::new(), |mut out, b| {
        use std::fmt::Write;
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// Comparison that does not return early, so a mismatch reveals nothing about
/// where the two inputs diverged.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Removes a checkout directory when dropped.
struct Cleanup(PathBuf);

impl Drop for Cleanup {
    fn drop(&mut self) {
        if let Err(e) = remove_checkout(&self.0) {
            // Not fatal to the sync, but it will fill the temp directory, so
            // it should be visible rather than silent.
            tracing::warn!("could not remove checkout {}: {e}", self.0.display());
        }
    }
}

/// Delete a checkout, including the read-only files git leaves behind.
///
/// Git marks objects and pack files read-only. On Windows that makes
/// `remove_dir_all` fail outright, so every checkout would survive its sync
/// and temp would grow without bound.
pub fn remove_checkout(dir: &Path) -> std::io::Result<()> {
    if !dir.exists() {
        return Ok(());
    }
    clear_read_only(dir)?;
    std::fs::remove_dir_all(dir)
}

fn clear_read_only(dir: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let metadata = entry.metadata()?;
        if metadata.is_dir() {
            clear_read_only(&path)?;
        } else {
            let mut permissions = metadata.permissions();
            if permissions.readonly() {
                #[allow(clippy::permissions_set_readonly_false)]
                permissions.set_readonly(false);
                std::fs::set_permissions(&path, permissions)?;
            }
        }
    }
    Ok(())
}
