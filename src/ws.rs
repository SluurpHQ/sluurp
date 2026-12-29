//! One socket for reading, writing and the things worth saying but not storing.
//!
//! The realtime stream already pushes record changes, and the REST API already
//! takes writes. Anything collaborative needs a third thing neither provides:
//! *ephemeral* traffic — who is here, who is typing, whose cursor is where —
//! which is worth sending and not worth keeping. Persisting a keystroke to
//! answer "is anyone typing" would be absurd, and asking clients to poll for
//! it is worse.
//!
//! # What this module is not
//!
//! It is the transport and nothing above it. It knows about sockets, topics,
//! people and frames; it does not know what a conversation is, who may join
//! what, or why anybody would be emailed. Those live in [`crate::api`], which
//! is where policy belongs — a topic is authorised there, and the payload of
//! a delivery is opaque here. The test for whether something belongs in this
//! file is whether a second feature with nothing to do with chat would want
//! it, which is how presence and [`Rooms::send_to`] ended up general.
//!
//! ```js
//! const socket = new WebSocket(`/api/ws?token=${token}&subscribe=messages`);
//! socket.send(JSON.stringify({ type: "join", topic: "chats:general" }));
//! socket.send(JSON.stringify({ type: "send", collection: "messages",
//!                              data: { channel_id: "general", content: "hello" } }));
//! socket.send(JSON.stringify({ type: "emit", topic: "chats:general",
//!                              event: "typing", data: {} }));
//! ```
//!
//! # A topic is a record
//!
//! `chats:general` means the `chats` record called `general`, and joining it
//! requires being able to *view* that record. The rule that already governs
//! the room governs who may watch it, so there is no second policy language
//! and no way for the two to disagree. A free-form topic string would have
//! been easier and would have let anyone listen to `chats:payroll`.
//!
//! # What is durable and what is not
//!
//! A `send` goes through the ordinary collection write, so create rules apply
//! and the record lands in the database; every subscriber then hears about it
//! through the same hub the SSE stream uses, whoever wrote it. An `emit` goes
//! only to the sockets currently in the topic and is gone afterwards. Mixing
//! them on one connection is the convenience; confusing them would be the bug,
//! so they are different verbs.

use crate::auth::Auth;
use crate::realtime::Event;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;

/// What a client sends.
#[derive(Debug, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Incoming {
    /// Watch a topic, and be counted among those present.
    Join {
        topic: String,
    },
    Leave {
        topic: String,
    },
    /// Write a record. Rules apply exactly as they do over HTTP.
    Send {
        collection: String,
        data: crate::storage::Record,
    },
    /// Say something to the topic without keeping it.
    Emit {
        topic: String,
        event: String,
        #[serde(default)]
        data: Value,
    },
    /// Answer a ping, so a client can measure the connection.
    Ping,
}

/// What the server sends.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum Outgoing {
    /// The socket is up.
    Ready {
        identity: Option<String>,
    },
    /// A record changed, from any source.
    Record {
        #[serde(flatten)]
        event: Event,
    },
    /// Something durable happened that is not a record change.
    ///
    /// Opaque on purpose. This module moves frames; it does not know what a
    /// conversation is, and the day a second feature wants a delivery of its
    /// own it should not have to add a variant here or teach the transport
    /// about itself. Whoever sends one owns its shape.
    ///
    /// Separate from `record` because the thing it carries need not be a
    /// collection row with a view rule, and separate from `emit` because it
    /// is addressed to people rather than to a room — see [`Rooms::send_to`].
    Message {
        message: Value,
    },
    /// Somebody said something ephemeral.
    Emit {
        topic: String,
        event: String,
        from: Option<String>,
        data: Value,
    },
    /// Who is in a topic now.
    Presence {
        topic: String,
        members: Vec<Member>,
    },
    Pong,
    /// Something went wrong with one message, not with the connection.
    ///
    /// A bad message closes nothing: a chat that drops the socket because one
    /// write was refused is a chat that looks broken when it is working.
    Error {
        message: String,
    },
}

/// One person in a topic.
#[derive(Debug, Clone, Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct Member {
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub email: Option<String>,
}

/// A socket, as the rooms know it.
struct Socket {
    id: u64,
    member: Member,
    project: String,
    out: mpsc::UnboundedSender<Outgoing>,
}

/// In a swarm: how what is said in a room here reaches the rooms of the other nodes (see
/// `swarm::bus`). Unset on a server of its own.
pub static FORWARD: std::sync::OnceLock<Box<dyn Fn(Value) + Send + Sync>> = std::sync::OnceLock::new();

fn forward(message: Value) {
    if let Some(f) = FORWARD.get() {
        f(message);
    }
}

/// Who is in which topic, and who is connected at all.
///
/// The second is not the first. A socket that has joined nothing is in no
/// topic and is still an open connection to somebody — the difference
/// between "reading this particular thing" and "reachable". Both questions
/// get asked, so both are answered, and neither answer knows what the
/// caller intends to do with it.
#[derive(Default)]
pub struct Rooms {
    topics: Mutex<HashMap<String, Vec<Socket>>>,
    /// In a swarm: who is in each topic on the other nodes, by node.
    remote: Mutex<HashMap<String, HashMap<String, Vec<Member>>>>,
    /// Every open socket, by its id. A person may have several.
    connected: Mutex<HashMap<u64, Presence>>,
    next_id: AtomicU64,
}

/// One connected socket, whether or not it is in any room.
struct Presence {
    member: Member,
    project: String,
    out: mpsc::UnboundedSender<Outgoing>,
}

/// A topic, split into the record it names.
///
/// `chats:general` is the `chats` record `general`. Anything else is not a
/// topic, which is deliberate: a name that does not point at a record cannot
/// be checked against a rule, and an unenforceable name is worse than none.
pub fn topic_parts(topic: &str) -> Option<(&str, &str)> {
    let (collection, id) = topic.split_once(':')?;
    let valid = |s: &str| {
        !s.is_empty()
            && s.len() <= 64
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    };
    (valid(collection) && valid(id)).then_some((collection, id))
}

impl Rooms {
    pub fn new() -> Arc<Rooms> {
        Arc::new(Rooms::default())
    }

    pub fn next_id(&self) -> u64 {
        self.next_id.fetch_add(1, Ordering::Relaxed)
    }

    /// Note that somebody has the application open.
    ///
    /// Recorded when the socket opens rather than when it joins something,
    /// because the question this answers — should we email them? — is about
    /// whether they are there at all.
    pub fn connected(
        &self,
        id: u64,
        member: Member,
        project: &str,
        out: mpsc::UnboundedSender<Outgoing>,
    ) {
        self.connected.lock().expect("rooms lock").insert(
            id,
            Presence {
                member,
                project: project.to_string(),
                out,
            },
        );
    }

    /// Is this person connected right now?
    ///
    /// Any open socket counts, in any room or none — which is the whole
    /// reason this is not [`Rooms::members`]. What a caller does with the
    /// answer, and what it costs to be wrong about it, is the caller's.
    pub fn is_online(&self, project: &str, member: &str) -> bool {
        self.connected
            .lock()
            .expect("rooms lock")
            .values()
            .any(|p| p.project == project && p.member.id == member)
    }

    /// Send to these people wherever they are, rather than to a room.
    ///
    /// The other way to address a frame. A topic reaches whoever joined it;
    /// this reaches named people on every socket they have open, in no topic
    /// or in an unrelated one. Who those people are is the caller's business
    /// — this does not know why they were chosen.
    ///
    /// It is what makes "they will see it in the application" true, which is
    /// a claim something else then relies on: a notification that declines to
    /// email somebody on the grounds that they are here has to be right that
    /// the frame reached them where they actually were.
    pub fn send_to(&self, project: &str, members: &[String], message: Outgoing) {
        if let Outgoing::Message { message } = &message {
            forward(serde_json::json!({ "kind": "send_to", "project": project, "members": members, "message": message }));
        }
        self.send_to_here(project, members, message);
    }

    fn send_to_here(&self, project: &str, members: &[String], message: Outgoing) {
        let connected = self.connected.lock().expect("rooms lock");
        for presence in connected
            .values()
            .filter(|p| p.project == project && members.contains(&p.member.id))
        {
            let _ = presence.out.send(message.clone());
        }
    }

    /// Put a socket in a topic and tell the topic who is there now.
    pub fn join(
        &self,
        topic: &str,
        id: u64,
        member: Member,
        project: &str,
        out: mpsc::UnboundedSender<Outgoing>,
    ) {
        {
            let mut topics = self.topics.lock().expect("rooms lock");
            let sockets = topics.entry(topic.to_string()).or_default();
            // Joining twice is not an error — a reconnecting tab does it —
            // but it must not make the same person appear twice.
            if !sockets.iter().any(|s| s.id == id) {
                sockets.push(Socket {
                    id,
                    member,
                    project: project.to_string(),
                    out,
                });
            }
        }
        self.announce(topic);
    }

    pub fn leave(&self, topic: &str, id: u64) {
        {
            let mut topics = self.topics.lock().expect("rooms lock");
            if let Some(sockets) = topics.get_mut(topic) {
                sockets.retain(|s| s.id != id);
                if sockets.is_empty() {
                    topics.remove(topic);
                }
            }
        }
        self.announce(topic);
    }

    /// Take a socket out of every topic it was in, and off the roll.
    pub fn forget(&self, id: u64) {
        self.connected.lock().expect("rooms lock").remove(&id);
        let touched: Vec<String> = {
            let mut topics = self.topics.lock().expect("rooms lock");
            let mut touched = Vec::new();
            topics.retain(|topic, sockets| {
                let before = sockets.len();
                sockets.retain(|s| s.id != id);
                if sockets.len() != before {
                    touched.push(topic.clone());
                }
                !sockets.is_empty()
            });
            touched
        };
        for topic in touched {
            self.announce(&topic);
        }
    }

    /// Send something ephemeral to everyone in a topic.
    ///
    /// Only to sockets in the same project: a topic name is not unique across
    /// projects, and two tenants sharing `chats:general` must not share a
    /// conversation.
    pub fn emit(&self, topic: &str, project: &str, message: Outgoing) {
        if let Outgoing::Emit { event, from, data, .. } = &message {
            forward(serde_json::json!({ "kind": "emit", "topic": topic, "project": project, "event": event, "from": from, "data": data }));
        }
        self.emit_here(topic, project, message);
    }

    fn emit_here(&self, topic: &str, project: &str, message: Outgoing) {
        let topics = self.topics.lock().expect("rooms lock");
        let Some(sockets) = topics.get(topic) else {
            return;
        };
        for socket in sockets.iter().filter(|s| s.project == project) {
            // A closed receiver is a socket that has gone; the reader's own
            // cleanup removes it.
            let _ = socket.out.send(message.clone());
        }
    }

    /// Whether a socket is in a topic, so an emit cannot be aimed at a room
    /// its sender never joined.
    pub fn holds(&self, topic: &str, id: u64) -> bool {
        self.topics
            .lock()
            .expect("rooms lock")
            .get(topic)
            .is_some_and(|sockets| sockets.iter().any(|s| s.id == id))
    }

    pub fn members(&self, topic: &str) -> Vec<Member> {
        let mut seen = self.members_here(topic);
        // In a swarm, the people in it on the other nodes too.
        for members in self.remote.lock().expect("rooms lock").get(topic).into_iter().flat_map(|by| by.values()) {
            for m in members {
                if !seen.contains(m) {
                    seen.push(m.clone());
                }
            }
        }
        seen
    }

    fn members_here(&self, topic: &str) -> Vec<Member> {
        let topics = self.topics.lock().expect("rooms lock");
        let Some(sockets) = topics.get(topic) else {
            return Vec::new();
        };
        // One entry per person, not per tab: two windows is still one reader.
        let mut seen: Vec<Member> = Vec::new();
        for socket in sockets {
            if !seen.contains(&socket.member) {
                seen.push(socket.member.clone());
            }
        }
        seen
    }

    /// In a swarm: what another node's rooms said, delivered here as if said here (and not passed on).
    pub fn deliver(&self, node: &str, message: &Value) {
        let text = |k: &str| message[k].as_str().unwrap_or("").to_string();
        match message["kind"].as_str() {
            Some("emit") => self.emit_here(
                &text("topic"),
                &text("project"),
                Outgoing::Emit { topic: text("topic"), event: text("event"), from: message["from"].as_str().map(str::to_string), data: message["data"].clone() },
            ),
            Some("send_to") => {
                let members: Vec<String> = serde_json::from_value(message["members"].clone()).unwrap_or_default();
                self.send_to_here(&text("project"), &members, Outgoing::Message { message: message["message"].clone() });
            }
            Some("presence") => {
                let members: Vec<Member> = serde_json::from_value(message["members"].clone()).unwrap_or_default();
                let topic = text("topic");
                {
                    let mut remote = self.remote.lock().expect("rooms lock");
                    let by = remote.entry(topic.clone()).or_default();
                    if members.is_empty() {
                        by.remove(node);
                    } else {
                        by.insert(node.to_string(), members);
                    }
                    if by.is_empty() {
                        remote.remove(&topic);
                    }
                }
                self.announce_here(&topic);
            }
            _ => {}
        }
    }

    /// In a swarm: a node gone, and the people it had in rooms with it.
    pub fn forget_node(&self, node: &str) {
        let touched: Vec<String> = {
            let mut remote = self.remote.lock().expect("rooms lock");
            let touched = remote.iter().filter(|(_, by)| by.contains_key(node)).map(|(t, _)| t.clone()).collect();
            for by in remote.values_mut() {
                by.remove(node);
            }
            remote.retain(|_, by| !by.is_empty());
            touched
        };
        for topic in touched {
            self.announce_here(&topic);
        }
    }

    fn announce(&self, topic: &str) {
        forward(serde_json::json!({ "kind": "presence", "topic": topic, "members": self.members_here(topic) }));
        self.announce_here(topic);
    }

    fn announce_here(&self, topic: &str) {
        let members = self.members(topic);
        let topics = self.topics.lock().expect("rooms lock");
        let Some(sockets) = topics.get(topic) else {
            return;
        };
        let message = Outgoing::Presence {
            topic: topic.to_string(),
            members,
        };
        for socket in sockets {
            let _ = socket.out.send(message.clone());
        }
    }

    /// How many sockets are open, for the dashboard.
    pub fn socket_count(&self) -> usize {
        self.connected.lock().expect("rooms lock").len()
    }
}

/// Who a caller is, as the room shows them.
pub fn member_of(auth: &Auth) -> Member {
    Member {
        id: auth.id.clone().unwrap_or_else(|| "anonymous".into()),
        email: auth.email.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn member(id: &str) -> Member {
        Member {
            id: id.into(),
            email: None,
        }
    }

    fn channel() -> (
        mpsc::UnboundedSender<Outgoing>,
        mpsc::UnboundedReceiver<Outgoing>,
    ) {
        mpsc::unbounded_channel()
    }

    #[test]
    fn a_topic_names_a_record() {
        assert_eq!(topic_parts("chats:general"), Some(("chats", "general")));
        // Without a record behind it there is nothing to check a rule
        // against, and an unenforceable name is worse than none.
        assert_eq!(topic_parts("general"), None);
        assert_eq!(topic_parts("chats:"), None);
        assert_eq!(topic_parts(":general"), None);
        assert_eq!(topic_parts("chats:../secrets"), None);
        assert_eq!(topic_parts("chats:a:b"), None);
    }

    #[test]
    fn presence_counts_people_not_tabs() {
        let rooms = Rooms::default();
        let (tx, _rx) = channel();

        rooms.join("chats:g", 1, member("edna"), "default", tx.clone());
        rooms.join("chats:g", 2, member("edna"), "default", tx.clone());
        rooms.join("chats:g", 3, member("bart"), "default", tx);

        let members = rooms.members("chats:g");
        assert_eq!(members.len(), 2, "two windows is still one reader");
        assert!(members.contains(&member("edna")));
    }

    #[test]
    fn joining_twice_is_not_an_error() {
        // A reconnecting tab does exactly this.
        let rooms = Rooms::default();
        let (tx, _rx) = channel();
        rooms.join("chats:g", 1, member("edna"), "default", tx.clone());
        rooms.join("chats:g", 1, member("edna"), "default", tx);
        assert_eq!(rooms.members("chats:g").len(), 1);
    }

    #[test]
    fn leaving_removes_only_the_one_who_left() {
        let rooms = Rooms::default();
        let (tx, _rx) = channel();
        rooms.join("chats:g", 1, member("edna"), "default", tx.clone());
        rooms.join("chats:g", 2, member("bart"), "default", tx);

        rooms.leave("chats:g", 1);
        assert_eq!(rooms.members("chats:g"), vec![member("bart")]);
    }

    #[test]
    fn a_dropped_socket_leaves_every_topic() {
        let rooms = Rooms::default();
        let (tx, _rx) = channel();
        rooms.join("chats:a", 1, member("edna"), "default", tx.clone());
        rooms.join("chats:b", 1, member("edna"), "default", tx.clone());
        rooms.join("chats:b", 2, member("bart"), "default", tx);

        rooms.forget(1);
        assert!(rooms.members("chats:a").is_empty());
        assert_eq!(rooms.members("chats:b"), vec![member("bart")]);
    }

    #[test]
    fn an_emit_reaches_the_topic_and_stops_there() {
        let rooms = Rooms::default();
        let (here, mut inbox) = channel();
        let (elsewhere, mut other) = channel();

        rooms.join("chats:a", 1, member("edna"), "default", here);
        rooms.join("chats:b", 2, member("bart"), "default", elsewhere);
        // Drain the presence announcements.
        while inbox.try_recv().is_ok() {}
        while other.try_recv().is_ok() {}

        rooms.emit(
            "chats:a",
            "default",
            Outgoing::Emit {
                topic: "chats:a".into(),
                event: "typing".into(),
                from: Some("edna".into()),
                data: Value::Null,
            },
        );

        assert!(inbox.try_recv().is_ok());
        assert!(other.try_recv().is_err(), "it reached another topic");
    }

    #[test]
    fn a_topic_is_not_shared_between_projects() {
        let rooms = Rooms::default();
        let (ours, mut inbox) = channel();
        let (theirs, mut other) = channel();

        rooms.join("chats:general", 1, member("edna"), "school", ours);
        rooms.join(
            "chats:general",
            2,
            member("someone"),
            "other-tenant",
            theirs,
        );
        while inbox.try_recv().is_ok() {}
        while other.try_recv().is_ok() {}

        rooms.emit(
            "chats:general",
            "school",
            Outgoing::Emit {
                topic: "chats:general".into(),
                event: "typing".into(),
                from: None,
                data: Value::Null,
            },
        );

        assert!(inbox.try_recv().is_ok());
        assert!(
            other.try_recv().is_err(),
            "a topic name is not unique across projects"
        );
    }

    #[test]
    fn being_in_the_application_is_not_being_in_a_room() {
        let rooms = Rooms::default();
        let (tx, _rx) = channel();

        // A socket that has joined nothing. They are looking at some other
        // page, and will see a message arrive.
        rooms.connected(1, member("edna"), "school", tx.clone());
        assert!(rooms.is_online("school", "edna"));
        assert!(rooms.members("chats:g").is_empty());

        // Somebody who was never here at all.
        assert!(!rooms.is_online("school", "bart"));
        // And a project is not a global namespace.
        assert!(!rooms.is_online("other-tenant", "edna"));

        rooms.forget(1);
        assert!(!rooms.is_online("school", "edna"));
    }

    #[test]
    fn a_message_reaches_somebody_who_joined_nothing() {
        let rooms = Rooms::default();
        let (here, mut inbox) = channel();
        let (elsewhere, mut other) = channel();

        rooms.connected(1, member("edna"), "school", here);
        rooms.connected(2, member("bart"), "school", elsewhere);

        rooms.send_to(
            "school",
            &["edna".to_string()],
            Outgoing::Error {
                message: "for edna".into(),
            },
        );

        assert!(inbox.try_recv().is_ok());
        // Not a broadcast: only the people named.
        assert!(other.try_recv().is_err());
    }

    #[test]
    fn an_emit_needs_the_sender_to_be_in_the_room() {
        let rooms = Rooms::default();
        let (tx, _rx) = channel();
        rooms.join("chats:a", 1, member("edna"), "default", tx);

        assert!(rooms.holds("chats:a", 1));
        assert!(!rooms.holds("chats:a", 2), "a stranger could type into it");
        assert!(!rooms.holds("chats:b", 1));
    }
}
