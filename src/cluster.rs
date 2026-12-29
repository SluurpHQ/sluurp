//! Which node holds what, so a live view survives a load balancer.
//!
//! A live view is stateful: the session's state and its open event stream live
//! on the node that created them. Behind a load balancer the next request may
//! land somewhere else, and a session that is not here cannot be served from
//! here.
//!
//! Two mechanisms, in that order:
//!
//! 1. **Affinity.** A mount sets a `sluurp_node` cookie. A load balancer
//!    configured for cookie affinity then keeps a tab on one node and none of
//!    the rest of this file ever runs. That is the fast path and the one to
//!    configure.
//!
//! 2. **Forwarding.** When a request for someone else's session lands here
//!    anyway, it is passed to the node that owns it rather than refused.
//!    Correctness does not depend on the load balancer being set up
//!    correctly — which is the point, because it frequently is not.
//!
//! # Why the session id carries the node
//!
//! Looking a session up in a shared table would mean a database round trip on
//! every event, to answer a question that never changes. The id says who owns
//! it, so the answer costs a string split.
//!
//! # What this does not do
//!
//! It does not move a session. A node going away takes its sessions with it,
//! and the browser re-mounts — which rebuilds the state from the database, so
//! nothing is lost but the reader's scroll position. Migrating live state
//! between nodes would buy a smoother failure at the cost of a consensus
//! problem, which is not a trade worth making for a register.

use crate::error::{Error, Result};
use crate::storage::Storage;
use serde::{Deserialize, Serialize};

/// Separates the node from the rest of a session id.
///
/// A character that cannot appear in a generated id, so splitting is
/// unambiguous and an id from an older version — which has no node in it —
/// is recognisably nodeless rather than silently misread.
pub const SEPARATOR: char = '~';

/// How long a node's registration is trusted after its last heartbeat.
///
/// Three missed beats: long enough to ride out a pause, short enough that a
/// dead node stops being forwarded to while the browser is still retrying.
pub const NODE_TTL_SECONDS: i64 = 45;
pub const HEARTBEAT_SECONDS: u64 = 15;

/// The cookie a load balancer can pin on.
pub const COOKIE: &str = "sluurp_node";

/// One process in the swarm.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Node {
    pub id: String,
    /// Where other nodes can reach this one. Empty means it does not accept
    /// forwarded requests, so its sessions are its own.
    pub address: String,
    pub seen: String,
}

/// This process's identity.
#[derive(Debug, Clone)]
pub struct Identity {
    pub id: String,
    pub address: String,
}

impl Identity {
    /// A session id belonging to this node.
    pub fn session_id(&self, random: &str) -> String {
        format!("{}{SEPARATOR}{random}", self.id)
    }

    /// Whether a session id was issued here.
    ///
    /// An id with no node in it is treated as ours: it predates this, and the
    /// only node that could be holding it is one that never wrote a node into
    /// an id.
    pub fn owns(&self, session: &str) -> bool {
        match owner_of(session) {
            Some(node) => node == self.id,
            None => true,
        }
    }
}

/// The node that issued a session id.
pub fn owner_of(session: &str) -> Option<&str> {
    session.split_once(SEPARATOR).map(|(node, _)| node)
}

/// Record that this node is alive and where to reach it.
pub async fn heartbeat(control: &dyn Storage, me: &Identity, now: &str) -> Result<()> {
    control.put_node(&me.id, &me.address, now).await
}

/// Where to forward a request for another node's session.
///
/// `None` when the node is unknown, silent for too long, or has no address —
/// each of which means the same thing to a caller: this cannot be forwarded,
/// so say so plainly rather than hanging on a connection to nowhere.
pub async fn address_of(control: &dyn Storage, node: &str, now: &str) -> Result<Option<String>> {
    let Some(found) = control.node(node).await? else {
        return Ok(None);
    };
    if found.address.is_empty() || !fresh(&found.seen, now) {
        return Ok(None);
    }
    Ok(Some(found.address))
}

/// Whether a heartbeat is recent enough to trust.
fn fresh(seen: &str, now: &str) -> bool {
    use time::format_description::well_known::Rfc3339;
    let (Ok(seen), Ok(now)) = (
        time::OffsetDateTime::parse(seen, &Rfc3339),
        time::OffsetDateTime::parse(now, &Rfc3339),
    ) else {
        // An unparseable timestamp is a bug somewhere else; refusing to
        // forward is the safe reading of it.
        return false;
    };
    (now - seen).whole_seconds() <= NODE_TTL_SECONDS
}

/// A forwarded request failed to reach the node that owns the session.
pub fn unreachable(node: &str) -> Error {
    Error::NotFound(format!(
        "this session belongs to node {node}, which cannot be reached; \
         the page will start a new one"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn me() -> Identity {
        Identity {
            id: "n1".into(),
            address: "http://10.0.0.1:8090".into(),
        }
    }

    #[test]
    fn a_session_id_says_who_issued_it() {
        let id = me().session_id("abc123");
        assert_eq!(id, "n1~abc123");
        assert_eq!(owner_of(&id), Some("n1"));
        assert!(me().owns(&id));
    }

    #[test]
    fn another_nodes_session_is_not_ours() {
        assert!(!me().owns("n2~abc123"));
        assert_eq!(owner_of("n2~abc123"), Some("n2"));
    }

    #[test]
    fn an_id_without_a_node_is_treated_as_ours() {
        // It predates this, so the only node that could hold it is one that
        // never wrote a node into an id.
        assert_eq!(owner_of("abc123"), None);
        assert!(me().owns("abc123"));
    }

    #[test]
    fn a_stale_heartbeat_is_not_forwarded_to() {
        assert!(fresh("2026-01-01T00:00:00Z", "2026-01-01T00:00:30Z"));
        assert!(fresh("2026-01-01T00:00:00Z", "2026-01-01T00:00:45Z"));
        // Three missed beats and the node is assumed gone.
        assert!(!fresh("2026-01-01T00:00:00Z", "2026-01-01T00:01:00Z"));
        assert!(!fresh("nonsense", "2026-01-01T00:00:30Z"));
    }
}
