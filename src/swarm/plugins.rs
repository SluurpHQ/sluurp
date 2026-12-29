//! An app's plugins in a swarm: installed on the leader, the same on every node.
//!
//! Their files are rows of `_plugin_files` (see `vfs`), so the swarm has them on every node as it has any data: an
//! install, update or removal runs where writes run, on the leader (`forward_writes`), and each node reads its plugins
//! again as the change is applied. A dev tool (`"dev": true`: the Storyboard, Hawkeye) is kept apart, on the server it
//! was installed on: a swarm is production.

use anyhow::{Result, anyhow};
use std::path::Path;

/// One change to an app's plugins at a time, here: an install is held from start to finish.
pub static CHANGING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Whether the plugin commands may change this folder's plugins themselves: not on a swarm's node, where
/// they are changed through the cluster (the admin's Marketplace, `/api/plugins`).
pub fn local_changes_allowed(data: &Path) -> Result<()> {
    if super::configured(data) {
        return Err(anyhow!("this server is in a swarm: change its plugins through the cluster (the admin's Marketplace, or POST /api/plugins), so every node gets them"));
    }
    Ok(())
}
