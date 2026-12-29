//! Workflow runs: started once per key, steps saved, parked, resumed by matching events.

use serde_json::json;
use sluurp::storage::{Storage, sqlite::SqliteStore};
use sluurp::workflows;
use std::sync::Arc;

async fn store() -> Arc<dyn Storage> {
    let db: Arc<dyn Storage> = Arc::new(SqliteStore::open_in_memory(sluurp::sys::Sys::production()).unwrap());
    db.migrate().await.unwrap();
    db
}

async fn pending_tasks(db: &dyn Storage) -> Vec<String> {
    db.sql_rows("SELECT key FROM _tasks WHERE status = 'pending' ORDER BY key", vec![]).await.unwrap().into_iter().map(|r| r["key"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn a_key_starts_one_run_and_queues_it() {
    let db = store().await;
    let a = workflows::start(db.as_ref(), "order", json!({ "n": 1 }), &json!({ "key": "A-1" })).await.unwrap();
    let b = workflows::start(db.as_ref(), "order", json!({ "n": 2 }), &json!({ "key": "A-1" })).await.unwrap();
    assert_eq!(a["id"], b["id"]);
    assert_eq!(pending_tasks(db.as_ref()).await.len(), 1);
    let q = db.sql_rows("SELECT queue FROM _tasks", vec![]).await.unwrap();
    assert_eq!(q[0]["queue"], "workflow:order");
}

#[tokio::test]
async fn steps_are_saved_and_a_sleep_counts_as_done() {
    let db = store().await;
    let run = workflows::start(db.as_ref(), "w", json!({}), &json!({})).await.unwrap();
    let id = run["id"].as_str().unwrap();
    workflows::save_step(db.as_ref(), id, "first", &json!({ "x": 1 })).await.unwrap();
    workflows::park(db.as_ref(), id, "nap", &json!({ "delay": "1h" })).await.unwrap();
    let row = workflows::load(db.as_ref(), id).await.unwrap().unwrap();
    assert_eq!(row["status"], "sleeping");
    let steps: serde_json::Value = serde_json::from_str(row["steps"].as_str().unwrap()).unwrap();
    assert_eq!(steps["first"]["value"]["x"], 1);
    assert!(steps.get("nap").is_some(), "a sleep is done once it is parked: the resume goes on past it");
    // A task to wake it in an hour.
    let wake = db.sql_rows("SELECT run_at FROM _tasks WHERE key LIKE '%:nap'", vec![]).await.unwrap();
    assert!(wake[0]["run_at"].as_f64().unwrap() > sluurp::tasks::now_ms() as f64 + 3_500_000.0);
}

#[tokio::test]
async fn only_a_matching_event_resumes_a_waiting_run() {
    let db = store().await;
    let run = workflows::start(db.as_ref(), "w", json!({}), &json!({})).await.unwrap();
    let id = run["id"].as_str().unwrap();
    workflows::park(db.as_ref(), id, "paid", &json!({ "event": "order.paid", "match": { "order": "A" } })).await.unwrap();
    assert_eq!(workflows::deliver(db.as_ref(), "order.paid", &json!({ "order": "B" })).await.unwrap(), 0);
    assert_eq!(workflows::deliver(db.as_ref(), "order.shipped", &json!({ "order": "A" })).await.unwrap(), 0);
    assert_eq!(workflows::deliver(db.as_ref(), "order.paid", &json!({ "order": "A", "amount": 42 })).await.unwrap(), 1);
    let row = workflows::load(db.as_ref(), id).await.unwrap().unwrap();
    assert_eq!(row["status"], "running");
    let steps: serde_json::Value = serde_json::from_str(row["steps"].as_str().unwrap()).unwrap();
    assert_eq!(steps["paid"]["value"]["amount"], 42);
    // Delivered once: a second event finds nobody waiting.
    assert_eq!(workflows::deliver(db.as_ref(), "order.paid", &json!({ "order": "A" })).await.unwrap(), 0);
    assert!(pending_tasks(db.as_ref()).await.iter().any(|k| k.ends_with(":paid:event")));
}

#[tokio::test]
async fn a_cancelled_run_stays_stopped() {
    let db = store().await;
    let run = workflows::start(db.as_ref(), "w", json!({}), &json!({})).await.unwrap();
    let id = run["id"].as_str().unwrap();
    assert!(workflows::cancel(db.as_ref(), id).await.unwrap());
    assert!(!workflows::cancel(db.as_ref(), id).await.unwrap());
    assert_eq!(workflows::load(db.as_ref(), id).await.unwrap().unwrap()["status"], "cancelled");
}
