//! Versioned app bundles, channels, promotion and rollback.
//!
//! A *bundle* is one immutable version of an app's frontend. Its id is the
//! hash of its content, so pushing the same build twice yields the same bundle
//! and cannot fork history.
//!
//! A *channel* is a named pointer to a bundle — `staging`, `prod`, anything.
//! Deploy, promote and rollback are all the same operation: move a pointer.
//! Nothing is copied, so promotion is instant and rollback costs exactly what
//! promotion did.
//!
//! **Bundles live in the database, not on each node's disk.** Once more than
//! one process serves the same app, a file on one node's filesystem is the
//! wrong home for both the content and the pointer: nodes would drift, and a
//! promotion has to be one fact the whole cluster agrees on rather than a
//! file each node edits for itself. Putting them in the control-plane project
//! means a push replicates like any other write, and a promotion is a single
//! row change every node observes.
//!
//! What this deliberately does **not** do is roll back data. Code and schema
//! move on different ratchets: a bundle that ran a migration cannot un-run it
//! by being un-deployed. That is why app migrations should be
//! expand-then-contract — add a column, ship, backfill, drop it a release
//! later — so an older bundle still works against a newer schema.

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

/// Rejected above this, to stop a stray build directory being pushed whole.
pub const MAX_BUNDLE_BYTES: u64 = 256 * 1024 * 1024;

/// Directories never worth shipping.
const SKIP_DIRS: [&str; 4] = ["node_modules", ".git", ".svelte-kit", ".next"];

/// The project holding cluster-wide state rather than any tenant's data.
///
/// The leading underscore keeps it out of reach of `validate_ident`, so no
/// user-created project can collide with it. When replication lands this is
/// the project that lives on *every* node, while tenant projects shard.
pub const CONTROL_PROJECT: &str = "_system";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub id: String,
    /// Human label, usually a version or a commit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    pub created_at: String,
    pub files: usize,
    pub bytes: u64,
    /// The commit this was built from, when it came from a repository.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Deployment {
    pub channel: String,
    pub bundle: String,
    /// What the channel pointed at before, and therefore what a rollback
    /// returns to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub previous: Option<String>,
    pub action: String,
    pub at: String,
}

/// One file of a bundle, ready to store.
pub struct BundleFile {
    pub path: String,
    pub contents: Vec<u8>,
}

/// A build read off disk, hashed and ready to push.
pub struct Prepared {
    pub id: String,
    pub files: Vec<BundleFile>,
    pub bytes: u64,
}

/// Read a directory, skipping the usual noise, and derive its bundle id.
///
/// Paths are hashed alongside contents, so moving a file changes the id.
pub fn prepare(source: &Path) -> Result<Prepared> {
    if !source.is_dir() {
        return Err(Error::bad(format!(
            "{} is not a directory",
            source.display()
        )));
    }

    let mut files = collect(source)?;
    if files.is_empty() {
        return Err(Error::bad(format!(
            "{} contains no files",
            source.display()
        )));
    }
    files.sort_by(|a, b| a.path.cmp(&b.path));

    let bytes: u64 = files.iter().map(|f| f.contents.len() as u64).sum();
    if bytes > MAX_BUNDLE_BYTES {
        return Err(Error::bad(format!(
            "bundle is {} MiB, over the {} MiB limit",
            bytes / 1024 / 1024,
            MAX_BUNDLE_BYTES / 1024 / 1024
        )));
    }

    let mut hasher = Sha256::new();
    for file in &files {
        hasher.update(file.path.as_bytes());
        hasher.update([0]);
        hasher.update(&file.contents);
        hasher.update([0]);
    }
    // sha2 0.11 returns a byte array rather than something hex-formattable.
    let id = hex(&hasher.finalize())[..16].to_string();

    Ok(Prepared { id, files, bytes })
}

/// Content hash of one file's bytes, used to share blobs between bundles.
pub fn blob_hash(contents: &[u8]) -> String {
    hex(&Sha256::digest(contents))
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes.iter().fold(String::new(), |mut out, b| {
        let _ = write!(out, "{b:02x}");
        out
    })
}

/// The content type a served bundle file should carry.
/// Directories of an app that the server runs rather than serves.
///
/// Functions, views, hooks, server-rendered routes and jobs are code for the
/// server, and the place an app keeps a secret. They are read by the server
/// to run them and never handed to a browser: their files answer 404 over
/// HTTP, from a bundle or from a directory being served. `islands/` is not
/// here, because an island is code for the browser.
pub const SERVER_ONLY: &[&str] = &["functions", "views", "hooks", "routes", "jobs", "tools", "emails"];

/// Is this request path inside one of them?
pub fn is_server_only(path: &str) -> bool {
    // Decoded, so `%66unctions` is not a way round it.
    let parts: Vec<String> = path.trim_start_matches('/').split('/').map(percent_decoded).collect();
    let first = parts.first().map(String::as_str).unwrap_or("");
    // A plugin's files (`plugins/<name>/…`): a browser gets its browser code, its docs and pictures, and the plain
    // files at its top (plugin.json, its licence, its changelog). Its server code (functions, server modules, queues,
    // hooks, jobs, migrations, a top-level `migrate.ts`) is read by the server alone.
    if first.eq_ignore_ascii_case("plugins") && parts.len() > 2 {
        let rest = &parts[2..];
        return match rest {
            [file] => crate::transpile::is_typescript(file) || crate::transpile::is_javascript(file),
            [folder, ..] => !["client", "admin", "docs", "media"].iter().any(|ok| folder.eq_ignore_ascii_case(ok)),
            [] => false,
        };
    }
    SERVER_ONLY
        .iter()
        .any(|dir| first.eq_ignore_ascii_case(dir))
}

pub(crate) fn percent_decoded(segment: &str) -> String {
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(byte) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                out.push(byte);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

pub fn content_type(path: &str) -> String {
    mime_guess::from_path(path)
        .first_or_octet_stream()
        .to_string()
}

fn collect(root: &Path) -> Result<Vec<BundleFile>> {
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];

    while let Some(dir) = stack.pop() {
        let entries = std::fs::read_dir(&dir)
            .map_err(|e| Error::Other(anyhow::anyhow!("reading {}: {e}", dir.display())))?;
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if path.is_dir() {
                if !SKIP_DIRS.contains(&name.as_str()) {
                    stack.push(path);
                }
                continue;
            }
            let relative = path
                .strip_prefix(root)
                .unwrap_or(&path)
                .to_string_lossy()
                .replace('\\', "/");
            let contents = std::fs::read(&path)
                .map_err(|e| Error::Other(anyhow::anyhow!("reading {}: {e}", path.display())))?;
            out.push(BundleFile {
                path: relative,
                contents,
            });
        }
    }
    Ok(out)
}

// ------------------------------------------------------- orchestration

use crate::storage::Storage;

/// Read a build off disk and store it. Re-pushing identical content is a
/// no-op that returns the original manifest.
pub async fn push(
    db: &dyn Storage,
    source: &Path,
    label: Option<String>,
    now: String,
) -> Result<Manifest> {
    push_from_commit(db, source, label, None, now).await
}

/// As `push`, recording which commit the build came from.
pub async fn push_from_commit(
    db: &dyn Storage,
    source: &Path,
    label: Option<String>,
    commit: Option<String>,
    now: String,
) -> Result<Manifest> {
    let prepared = prepare(source)?;
    let manifest = Manifest {
        id: prepared.id,
        label,
        created_at: now,
        files: prepared.files.len(),
        bytes: prepared.bytes,
        commit,
    };
    db.bundle_push(manifest, prepared.files).await
}

/// Point a channel at a bundle.
pub async fn deploy(
    db: &dyn Storage,
    channel: &str,
    bundle: &str,
    action: &str,
    now: String,
) -> Result<Deployment> {
    let channels = db.channels().await?;
    let previous = channels.get(channel).cloned();
    if previous.as_deref() == Some(bundle) {
        return Err(Error::bad(format!("{channel} already serves {bundle}")));
    }
    let deployment = Deployment {
        channel: channel.to_string(),
        bundle: bundle.to_string(),
        previous,
        action: action.to_string(),
        at: now,
    };
    // Verifies the bundle exists before moving the pointer.
    db.set_channel(deployment.clone()).await?;
    Ok(deployment)
}

/// Point `to` at whatever `from` currently serves. This is the promotion: the
/// bytes tested on staging are the bytes that go live, because they are the
/// same bundle.
pub async fn promote(db: &dyn Storage, from: &str, to: &str, now: String) -> Result<Deployment> {
    let channels = db.channels().await?;
    let bundle = channels
        .get(from)
        .cloned()
        .ok_or_else(|| Error::NotFound(format!("channel {from:?}")))?;
    deploy(db, to, &bundle, &format!("promote from {from}"), now).await
}

/// Return a channel to the version it served before the current one.
///
/// Rollback undoes *forward* changes, so it is computed from the lineage of
/// deploys and promotions with previous rollbacks excluded. Taking the current
/// bundle's own history entry instead would find the rollback that produced it
/// and send the channel straight back where it came from, flip-flopping
/// between two versions instead of walking back through them.
pub async fn rollback(db: &dyn Storage, channel: &str, now: String) -> Result<Deployment> {
    let channels = db.channels().await?;
    let current = channels
        .get(channel)
        .ok_or_else(|| Error::NotFound(format!("channel {channel:?}")))?;

    let mut history = db.deployments(Some(channel), 500).await?;
    history.reverse(); // oldest first

    let mut lineage: Vec<String> = Vec::new();
    for deployment in history.iter().filter(|d| d.action != "rollback") {
        if lineage.last() != Some(&deployment.bundle) {
            lineage.push(deployment.bundle.clone());
        }
    }

    let target = lineage
        .iter()
        .rposition(|b| b == current)
        .filter(|position| *position > 0)
        .map(|position| lineage[position - 1].clone())
        .ok_or_else(|| Error::bad(format!("{channel} has no earlier version to return to")))?;

    deploy(db, channel, &target, "rollback", now).await
}

/// One file from a channel's bundle, with no index fallback.
///
/// Separate from `resolve` because the fallback that makes a single-page app
/// work would otherwise hand a missing function the HTML shell and try to run
/// it as JavaScript.
pub async fn resolve_exact(db: &dyn Storage, channel: &str, path: &str) -> Result<Option<Vec<u8>>> {
    let channels = db.channels().await?;
    let Some(bundle) = channels.get(channel) else {
        return Ok(None);
    };
    db.bundle_file(bundle, path).await
}

/// Every file a channel's bundle holds.
///
/// Needed because a dynamic route cannot be matched without knowing the file
/// exists: the request says `hello`, and only the listing says that `hello`
/// is a `slug`.
pub async fn channel_paths(db: &dyn Storage, channel: &str) -> Result<Vec<String>> {
    let channels = db.channels().await?;
    let Some(bundle) = channels.get(channel) else {
        return Ok(Vec::new());
    };
    db.bundle_paths(bundle).await
}

/// Resolve a request path within a channel to bytes.
///
/// Unknown paths fall back to `index.html`, so a single-page app keeps its own
/// routing exactly as it does when served from a directory.
pub async fn resolve(
    db: &dyn Storage,
    channel: &str,
    path: &str,
) -> Result<Option<(String, Vec<u8>)>> {
    let channels = db.channels().await?;
    let Some(bundle) = channels.get(channel) else {
        return Ok(None);
    };

    let wanted = path.trim_start_matches('/');
    let wanted = if wanted.is_empty() {
        "index.html"
    } else {
        wanted
    };

    if let Some(bytes) = db.bundle_file(bundle, wanted).await? {
        return Ok(Some((content_type(wanted), bytes)));
    }
    match db.bundle_file(bundle, "index.html").await? {
        Some(bytes) => Ok(Some(("text/html".to_string(), bytes))),
        None => Ok(None),
    }
}

#[cfg(test)]
mod server_only_tests {
    use super::is_server_only;

    #[test]
    fn server_code_is_not_served() {
        for path in [
            "/functions/x.js",
            "views/register.js",
            "/hooks/",
            "/jobs/tidy.js",
            "/routes/a.js",
            "/%66unctions/x.js",
            "/FUNCTIONS/x.js",
        ] {
            assert!(is_server_only(path), "{path}");
        }
        for path in [
            "/",
            "/index.html",
            "/islands/tally.js",
            "/assets/functions.png",
            "/api/fn/x",
            "/%",
        ] {
            assert!(!is_server_only(path), "{path}");
        }
    }

    #[test]
    fn a_plugins_server_code_is_not_served_its_browser_code_is() {
        for path in [
            "/plugins/pages/functions/api.ts",
            "/plugins/pages/server/core.ts",
            "/plugins/billing/hooks/_all.ts",
            "/plugins/pages/migrations/V1__x.json",
            "/plugins/store/queues/licensed.ts",
            "/plugins/pages/migrate.ts",
            "/plugins/pages/%66unctions/api.ts",
            "/plugins/pages/SERVER/core.ts",
        ] {
            assert!(is_server_only(path), "{path}");
        }
        for path in [
            "/plugins/pages/client/index.js",
            "/plugins/pages/admin/pages.js",
            "/plugins/pages/docs/pages.md",
            "/plugins/pages/media/shot.png",
            "/plugins/pages/plugin.json",
            "/plugins/pages/CHANGELOG.md",
            "/plugins/pages",
        ] {
            assert!(!is_server_only(path), "{path}");
        }
    }
}
