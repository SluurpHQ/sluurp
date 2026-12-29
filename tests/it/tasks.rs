//! The task queue: claimed once, retried, dead, reaped, keyed.

use serde_json::json;
use sluurp::storage::{Storage, sqlite::SqliteStore};
use sluurp::tasks;
use std::sync::Arc;

async fn store() -> Arc<dyn Storage> {
    let db: Arc<dyn Storage> = Arc::new(SqliteStore::open_in_memory(sluurp::sys::Sys::production()).unwrap());
    db.migrate().await.unwrap();
    db
}

#[tokio::test]
async fn a_task_is_claimed_by_one_runner() {
    let db = store().await;
    tasks::add(db.as_ref(), "q", json!({ "n": 1 }), &json!({})).await.unwrap();
    let mut claims = Vec::new();
    for owner in ["a", "b", "c", "d"] {
        let db = db.clone();
        claims.push(tokio::spawn(async move { tasks::claim(db.as_ref(), "q", owner).await.unwrap() }));
    }
    let mut won = 0;
    for c in claims {
        if c.await.unwrap().is_some() {
            won += 1;
        }
    }
    assert_eq!(won, 1, "exactly one runner gets the task");
}

#[tokio::test]
async fn the_same_key_is_one_task() {
    let db = store().await;
    let a = tasks::add(db.as_ref(), "q", json!(1), &json!({ "key": "invoice-412" })).await.unwrap();
    let b = tasks::add(db.as_ref(), "q", json!(2), &json!({ "key": "invoice-412" })).await.unwrap();
    assert_eq!(a["id"], b["id"]);
    // Another queue may use the same key.
    let c = tasks::add(db.as_ref(), "other", json!(3), &json!({ "key": "invoice-412" })).await.unwrap();
    assert_ne!(a["id"], c["id"]);
}

#[tokio::test]
async fn a_failing_task_is_retried_later_then_dead() {
    let db = store().await;
    tasks::add(db.as_ref(), "q", json!({}), &json!({ "attempts": 2 })).await.unwrap();
    let t = tasks::claim(db.as_ref(), "q", "me").await.unwrap().unwrap();
    let id = t["id"].as_str().unwrap().to_string();
    tasks::fail(db.as_ref(), &id, "me", "boom", 3).await.unwrap();
    // Pending again, but not before its backoff.
    assert!(tasks::claim(db.as_ref(), "q", "me").await.unwrap().is_none());
    db.sql_batch(vec![("UPDATE _tasks SET run_at = 0".into(), vec![])]).await.unwrap();
    let t = tasks::claim(db.as_ref(), "q", "me").await.unwrap().unwrap();
    assert_eq!(t["attempt"].as_f64(), Some(2.0));
    tasks::fail(db.as_ref(), &id, "me", "boom again", 3).await.unwrap();
    let row = db.sql_rows("SELECT status, error FROM _tasks", vec![]).await.unwrap();
    assert_eq!(row[0]["status"], "dead");
    assert_eq!(row[0]["error"], "boom again");
    // And back, by hand.
    assert!(tasks::retry(db.as_ref(), &id).await.unwrap());
    assert!(tasks::claim(db.as_ref(), "q", "me").await.unwrap().is_some());
}

#[tokio::test]
async fn a_task_whose_runner_stopped_is_reaped() {
    let db = store().await;
    tasks::add(db.as_ref(), "q", json!({}), &json!({})).await.unwrap();
    let t = tasks::claim(db.as_ref(), "q", "gone").await.unwrap().unwrap();
    // The lease runs out.
    db.sql_batch(vec![("UPDATE _tasks SET lease_until = 0".into(), vec![])]).await.unwrap();
    assert_eq!(tasks::reap(db.as_ref(), 3).await.unwrap(), 1);
    // The old runner can no longer write its outcome; a new one claims it.
    let id = t["id"].as_str().unwrap();
    assert!(!tasks::heartbeat(db.as_ref(), id, "gone").await.unwrap());
    let again = tasks::claim(db.as_ref(), "q", "next").await.unwrap().unwrap();
    assert_eq!(again["attempt"].as_f64(), Some(2.0));
    tasks::succeed(db.as_ref(), id, "gone", &json!("late")).await.unwrap();
    tasks::succeed(db.as_ref(), id, "next", &json!("done")).await.unwrap();
    let row = db.sql_rows("SELECT status, result FROM _tasks", vec![]).await.unwrap();
    assert_eq!(row[0]["status"], "succeeded");
    assert_eq!(row[0]["result"], "\"done\"");
}

#[tokio::test]
async fn priority_then_age_and_delays_wait() {
    let db = store().await;
    tasks::add(db.as_ref(), "q", json!("old"), &json!({})).await.unwrap();
    tasks::add(db.as_ref(), "q", json!("later"), &json!({ "delay": "1h", "priority": 9 })).await.unwrap();
    tasks::add(db.as_ref(), "q", json!("urgent"), &json!({ "priority": 5 })).await.unwrap();
    let first = tasks::claim(db.as_ref(), "q", "me").await.unwrap().unwrap();
    assert_eq!(first["payload"], "\"urgent\"");
    let second = tasks::claim(db.as_ref(), "q", "me").await.unwrap().unwrap();
    assert_eq!(second["payload"], "\"old\"");
    assert!(tasks::claim(db.as_ref(), "q", "me").await.unwrap().is_none(), "the delayed one waits");
}

#[test]
fn durations_and_declarations() {
    assert_eq!(tasks::duration_ms(&json!("10m")), Some(600_000));
    assert_eq!(tasks::duration_ms(&json!("1.5s")), Some(1500));
    assert_eq!(tasks::duration_ms(&json!(250)), Some(250));
    assert_eq!(tasks::duration_ms(&json!("soon")), None);
    let h = tasks::declared("export const concurrency = 4;\nexport const attempts = 7\nexport default async () => {}");
    assert_eq!((h.concurrency, h.attempts), (4, 7));
    assert_eq!(tasks::declared("export default () => {}").concurrency, 1);
}
