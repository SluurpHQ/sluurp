//! Streams: numbered in order, sent once per key, read by each consumer at its own pace.

use serde_json::json;
use sluurp::storage::{Storage, sqlite::SqliteStore};
use sluurp::streams;
use std::sync::Arc;

async fn store() -> Arc<dyn Storage> {
    let db: Arc<dyn Storage> = Arc::new(SqliteStore::open_in_memory(sluurp::sys::Sys::production()).unwrap());
    db.migrate().await.unwrap();
    db
}

fn seqs(batch: &[serde_json::Value]) -> Vec<i64> {
    batch.iter().map(|e| e["seq"].as_f64().unwrap() as i64).collect()
}

#[tokio::test]
async fn events_are_numbered_in_order_and_sent_once_per_key() {
    let db = store().await;
    for n in 0..3 {
        streams::send(db.as_ref(), "orders", json!({ "n": n }), &json!({})).await.unwrap();
    }
    let a = streams::send(db.as_ref(), "orders", json!("x"), &json!({ "key": "order-9" })).await.unwrap();
    let b = streams::send(db.as_ref(), "orders", json!("y"), &json!({ "key": "order-9" })).await.unwrap();
    assert_eq!(a["seq"], b["seq"]);
    assert_eq!(a["seq"].as_f64(), Some(4.0));
    // Another stream counts from one.
    let other = streams::send(db.as_ref(), "payments", json!(1), &json!({})).await.unwrap();
    assert_eq!(other["seq"].as_f64(), Some(1.0));
}

#[tokio::test]
async fn each_consumer_reads_at_its_own_pace() {
    let db = store().await;
    for n in 0..5 {
        streams::send(db.as_ref(), "orders", json!({ "n": n }), &json!({})).await.unwrap();
    }
    // From the beginning, two at a time.
    let (b, _) = streams::next_batch(db.as_ref(), "orders", "invoicing", 2, true).await.unwrap().unwrap();
    assert_eq!(seqs(&b), vec![1, 2]);
    // Not handled yet: the same batch again.
    let (again, _) = streams::next_batch(db.as_ref(), "orders", "invoicing", 2, true).await.unwrap().unwrap();
    assert_eq!(seqs(&again), vec![1, 2]);
    streams::advance(db.as_ref(), "orders", "invoicing", 2).await.unwrap();
    let (next, _) = streams::next_batch(db.as_ref(), "orders", "invoicing", 10, true).await.unwrap().unwrap();
    assert_eq!(seqs(&next), vec![3, 4, 5]);
    // Another consumer has its own cursor, untouched by the first.
    let (other, _) = streams::next_batch(db.as_ref(), "orders", "counting", 10, true).await.unwrap().unwrap();
    assert_eq!(other.len(), 5);
    // A consumer that starts at the newest sees only what comes after it.
    assert!(streams::next_batch(db.as_ref(), "orders", "late", 10, false).await.unwrap().is_none());
    streams::send(db.as_ref(), "orders", json!({ "n": 5 }), &json!({})).await.unwrap();
    let (late, _) = streams::next_batch(db.as_ref(), "orders", "late", 10, false).await.unwrap().unwrap();
    assert_eq!(seqs(&late), vec![6]);
}

#[tokio::test]
async fn a_failing_batch_waits_then_becomes_dead_letters() {
    let db = store().await;
    for n in 0..2 {
        streams::send(db.as_ref(), "orders", json!({ "n": n }), &json!({})).await.unwrap();
    }
    let (b, attempt) = streams::next_batch(db.as_ref(), "orders", "mailer", 10, true).await.unwrap().unwrap();
    assert_eq!(attempt, 1);
    streams::failed(db.as_ref(), "orders", "mailer", &b, attempt, 2, "smtp down").await.unwrap();
    // Backing off: nothing handed out before its time.
    assert!(streams::next_batch(db.as_ref(), "orders", "mailer", 10, true).await.unwrap().is_none());
    db.sql_batch(vec![("UPDATE _stream_cursors SET retry_at = 0".into(), vec![])]).await.unwrap();
    let (b, attempt) = streams::next_batch(db.as_ref(), "orders", "mailer", 10, true).await.unwrap().unwrap();
    assert_eq!(attempt, 2);
    streams::failed(db.as_ref(), "orders", "mailer", &b, attempt, 2, "smtp still down").await.unwrap();
    // Out of attempts: put aside as dead tasks, and the consumer moves on.
    let dead = db.sql_rows("SELECT queue, status, error, payload FROM _tasks ORDER BY key", vec![]).await.unwrap();
    assert_eq!(dead.len(), 2);
    assert!(dead.iter().all(|t| t["queue"] == "stream:mailer" && t["status"] == "dead" && t["error"] == "smtp still down"));
    assert!(dead[0]["payload"].as_str().unwrap().contains("\"stream\":\"orders\""));
    assert!(streams::next_batch(db.as_ref(), "orders", "mailer", 10, true).await.unwrap().is_none());
}

#[tokio::test]
async fn rotation_keeps_what_a_consumer_still_needs() {
    let db = store().await;
    for n in 0..4 {
        streams::send(db.as_ref(), "orders", json!({ "n": n }), &json!({})).await.unwrap();
    }
    streams::next_batch(db.as_ref(), "orders", "slow", 1, true).await.unwrap();
    streams::advance(db.as_ref(), "orders", "slow", 2).await.unwrap();
    // All old enough to go.
    db.sql_batch(vec![("UPDATE _stream_events SET at = 0".into(), vec![])]).await.unwrap();
    assert_eq!(streams::rotate(db.as_ref()).await.unwrap(), 2, "only what the slowest consumer has read");
    let (left, _) = streams::next_batch(db.as_ref(), "orders", "slow", 10, true).await.unwrap().unwrap();
    assert_eq!(seqs(&left), vec![3, 4]);
}

#[test]
fn a_consumer_declares_its_stream() {
    let c = streams::declared("export const from = \"orders\";\nexport const batch = 20\nexport const start = 'earliest';");
    assert_eq!(c.from.as_deref(), Some("orders"));
    assert_eq!((c.batch, c.earliest, c.attempts), (20, true, 5));
    assert!(streams::declared("export default () => {}").from.is_none());
}
