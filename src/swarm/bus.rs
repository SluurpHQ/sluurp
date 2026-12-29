//! The cluster bus: what is said in a room (typing, cursors, who is here, a message to a person) reaches
//! the same room on every node, at once, without touching a database.
//!
//! A browser stays connected to whichever node it reached. What its room hears here is passed to every
//! other node, in order (one sender per node), and delivered there to that room's sockets, never passed
//! on again. Who is in a room merges every node's people; a node gone takes its people with it.

use super::Node;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};
use tokio::sync::mpsc;

/// This node's rooms, for what other nodes say.
pub static ROOMS: OnceLock<Arc<crate::ws::Rooms>> = OnceLock::new();

/// One sender per other node: what goes to it goes in the order it was said.
static SENDERS: OnceLock<Mutex<HashMap<u64, mpsc::UnboundedSender<Value>>>> = OnceLock::new();

/// Rooms here join the bus.
pub fn install(node: Arc<Node>, rooms: Arc<crate::ws::Rooms>) {
    let _ = ROOMS.set(rooms);
    let _ = SENDERS.set(Default::default());
    let me = format!("{:016x}", node.identity.id);
    let _ = crate::ws::FORWARD.set(Box::new(move |message: Value| {
        let peers: Vec<(u64, String)> = node.raft.metrics().borrow().membership_config.membership().nodes().filter(|(id, _)| **id != node.identity.id).map(|(id, m)| (*id, m.addr.clone())).collect();
        let mut senders = SENDERS.get().expect("installed").lock().expect("senders");
        let body = json!({ "node": me, "message": message });
        for (id, addr) in peers {
            let tx = senders.entry(id).or_insert_with(|| {
                let (tx, mut rx) = mpsc::unbounded_channel::<Value>();
                let client = node.client.clone();
                if let Some(h) = super::data::RUNTIME.get() {
                    h.spawn(async move {
                        while let Some(body) = rx.recv().await {
                            let _ = client.post(format!("https://{addr}/swarm/bus")).json(&body).timeout(std::time::Duration::from_secs(2)).send().await;
                        }
                    });
                }
                tx
            });
            let _ = tx.send(body.clone());
        }
    }));
}

/// `/swarm/bus`: what another node's rooms said.
pub fn deliver(body: &Value) {
    if let Some(rooms) = ROOMS.get() {
        rooms.deliver(body["node"].as_str().unwrap_or(""), &body["message"]);
    }
}

/// A node that stopped answering: its people leave the rooms here.
pub fn gone(id: u64) {
    if let Some(rooms) = ROOMS.get() {
        rooms.forget_node(&format!("{id:016x}"));
    }
}
