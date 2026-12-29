//! Server-sent events for record changes.
//!
//! Subscribers declare what they want in the query string and get one SSE
//! stream, so a browser can use `EventSource` directly with no second request
//! to register interest.
//!
//! Events are filtered per subscriber, not broadcast blindly: a record only
//! reaches a stream if that subscriber's view rule admits it, and the payload
//! is the same field-filtered record the REST API would return.
//!
//! Doing that with one query per watcher per event does not survive a few
//! thousand connections, so watchers are grouped before any query runs:
//!
//! - A rule that never mentions `@request.` gives the same answer to everyone,
//!   so it is evaluated **once** and the result sent to every watcher. Ten
//!   thousand anonymous subscribers cost one query, not ten thousand.
//! - Superusers bypass rules, so they share a second evaluation.
//! - Only a genuinely viewer-dependent rule — `@request.auth.id = author` —
//!   needs per-identity evaluation, and even then watchers with identical
//!   identities share one query.

use crate::auth::Auth;
use crate::storage::{Record, Storage};
use serde::Serialize;
use serde_json::json;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Action {
    Create,
    Update,
    Delete,
}

#[derive(Debug, Clone, Serialize)]
pub struct Event {
    pub action: Action,
    pub collection: String,
    pub record: Record,
}

struct Subscriber {
    id: u64,
    project: String,
    collections: Vec<String>,
    auth: Auth,
    tx: mpsc::UnboundedSender<Event>,
}

impl Subscriber {
    fn watches(&self, project: &str, collection: &str) -> bool {
        self.project == project
            && (self.collections.is_empty() || self.collections.iter().any(|c| c == collection))
    }
}

/// Identities that a rule cannot tell apart share one evaluation.
#[derive(Clone, PartialEq, Eq, Hash)]
enum Audience {
    /// Rules are bypassed entirely.
    Superuser,
    /// The rule does not depend on who is asking.
    Anyone,
    /// The rule reads `@request.auth.*`, so this identity needs its own look.
    Identity {
        id: Option<String>,
        collection: Option<String>,
        email: Option<String>,
    },
}

impl Audience {
    fn of(auth: &Auth, viewer_dependent: bool) -> Audience {
        if auth.superuser {
            Audience::Superuser
        } else if !viewer_dependent {
            Audience::Anyone
        } else {
            Audience::Identity {
                id: auth.id.clone(),
                collection: auth.collection.clone(),
                email: auth.email.clone(),
            }
        }
    }
}

/// Does what this collection sends depend on who is asking?
///
/// A textual check is deliberate: `@request.` is the only way a rule can
/// reach the caller, and treating an unparseable rule as viewer-dependent
/// fails safe — it costs queries rather than leaking rows.
///
/// Both kinds of rule count. The view rule decides whether a subscriber gets
/// the event at all; a field's visibility rule decides what is in it, and two
/// people who may both see a record but not both see its salary column are
/// not one audience. Grouping them would compute the record once, for
/// whichever of them was asked first, and send it to the other.
fn viewer_dependent(collection: &crate::schema::Collection) -> bool {
    let row = match collection.rules.for_action(crate::schema::Action::View) {
        // Superuser-only: nobody else is getting an event regardless.
        None => false,
        Some(rule) => rule.contains("@request."),
    };
    row || collection.effective_schema().iter().any(|f| {
        f.visible
            .as_deref()
            .is_some_and(|r| r.contains("@request."))
    })
}

#[derive(Default)]
pub struct Hub {
    subscribers: Mutex<Vec<Subscriber>>,
    next_id: AtomicU64,
}

impl Hub {
    pub fn new() -> Arc<Hub> {
        Arc::new(Hub::default())
    }

    pub fn subscribe(
        &self,
        project: String,
        collections: Vec<String>,
        auth: Auth,
    ) -> (u64, mpsc::UnboundedReceiver<Event>) {
        let (tx, rx) = mpsc::unbounded_channel();
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.subscribers.lock().expect("hub lock").push(Subscriber {
            id,
            project,
            collections,
            auth,
            tx,
        });
        (id, rx)
    }

    pub fn unsubscribe(&self, id: u64) {
        self.subscribers
            .lock()
            .expect("hub lock")
            .retain(|s| s.id != id);
    }

    pub fn subscriber_count(&self) -> usize {
        self.subscribers.lock().expect("hub lock").len()
    }

    /// Identity and channel of everyone currently watching this collection.
    fn watchers(&self, project: &str, collection: &str) -> Vec<(u64, Auth)> {
        self.subscribers
            .lock()
            .expect("hub lock")
            .iter()
            .filter(|s| s.watches(project, collection))
            .map(|s| (s.id, s.auth.clone()))
            .collect()
    }

    /// Deliver one event to many subscribers under a single lock.
    ///
    /// Sending per recipient would rescan the subscriber list each time,
    /// which is quadratic in connection count — the shape that only hurts at
    /// exactly the scale this is meant to survive.
    fn send_many(&self, ids: &[u64], event: &Event) {
        if ids.is_empty() {
            return;
        }
        let wanted: HashSet<u64> = ids.iter().copied().collect();
        let subscribers = self.subscribers.lock().expect("hub lock");
        for sub in subscribers.iter().filter(|s| wanted.contains(&s.id)) {
            // A closed receiver just means the client went away; the stream's
            // own cleanup removes it.
            let _ = sub.tx.send(event.clone());
        }
    }

    /// A nudge, not a record: tell watchers of `topic` who pass `to` that
    /// something changed, with `about` saying roughly what — for them to
    /// read again through the API, whose rules decide what they see. For
    /// Sluurp's own tables, which have no collection rules to judge by.
    pub fn ping(&self, project: &str, topic: &str, about: Record, to: impl Fn(&Auth) -> bool) {
        let ids: Vec<u64> = self
            .watchers(project, topic)
            .into_iter()
            .filter(|(_, auth)| to(auth))
            .map(|(id, _)| id)
            .collect();
        self.send_many(
            &ids,
            &Event {
                action: Action::Update,
                collection: topic.to_string(),
                record: about,
            },
        );
    }

    /// Announce a record that still exists, to everyone allowed to see it.
    pub async fn publish(
        &self,
        db: &dyn Storage,
        project: &str,
        collection: &str,
        action: Action,
        id: &str,
    ) {
        for (_, group, record) in self.evaluate(db, project, collection, id).await {
            let Some(record) = record else { continue };
            let event = Event {
                action,
                collection: collection.to_string(),
                record,
            };
            self.send_many(&group, &event);
        }
    }

    /// Group this collection's watchers by what a view rule can distinguish,
    /// then read the record once per group.
    ///
    /// Returns, per group, the subscribers in it and the record as they would
    /// see it — `None` when the rule hides it from them.
    async fn evaluate(
        &self,
        db: &dyn Storage,
        project: &str,
        collection: &str,
        id: &str,
    ) -> Vec<(Audience, Vec<u64>, Option<Record>)> {
        let watchers = self.watchers(project, collection);
        if watchers.is_empty() {
            return Vec::new();
        }

        // One collection read decides how finely the rest must be split.
        let dependent = match db.get_collection(collection).await {
            Ok(c) => viewer_dependent(&c),
            // Unreadable schema: fall back to per-identity, which is slower
            // but never shows anyone a row they should not see.
            Err(_) => true,
        };

        let mut groups: Vec<(Audience, Vec<u64>, Auth)> = Vec::new();
        for (sub_id, auth) in watchers {
            let audience = Audience::of(&auth, dependent);
            match groups.iter_mut().find(|(a, _, _)| a == &audience) {
                Some((_, members, _)) => members.push(sub_id),
                None => groups.push((audience, vec![sub_id], auth)),
            }
        }

        let mut out = Vec::with_capacity(groups.len());
        for (audience, members, auth) in groups {
            let record = db.get_record(collection, id, &auth).await.ok();
            out.push((audience, members, record));
        }
        out
    }

    /// Which watchers can currently see this record.
    ///
    /// Must be called *before* a delete: once the row is gone there is no way
    /// to ask whether a given subscriber was allowed to know it existed, and
    /// announcing to everyone would leak ids that view rules hide.
    pub async fn visible_watchers(
        &self,
        db: &dyn Storage,
        project: &str,
        collection: &str,
        id: &str,
    ) -> Vec<u64> {
        self.evaluate(db, project, collection, id)
            .await
            .into_iter()
            .filter(|(_, _, record)| record.is_some())
            .flat_map(|(_, members, _)| members)
            .collect()
    }

    /// Announce a deletion to a set computed before the row was removed.
    pub fn publish_delete(&self, watchers: Vec<u64>, collection: &str, id: &str) {
        let mut record = Record::new();
        record.insert("id".to_string(), json!(id));
        let event = Event {
            action: Action::Delete,
            collection: collection.to_string(),
            record,
        };
        self.send_many(&watchers, &event);
    }
}

/// Removes its subscriber from the hub when the SSE response is dropped,
/// whether the client disconnected cleanly or not.
pub struct Subscription {
    pub id: u64,
    pub hub: Arc<Hub>,
    pub rx: mpsc::UnboundedReceiver<Event>,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        self.hub.unsubscribe(self.id);
    }
}
