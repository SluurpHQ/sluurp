//! Events (`src/events.rs`): a hook says what happened once its write has
//! gone through, an agent that watches the event hears it — and may mail,
//! write and say more, which other agents hear in turn. A refused write says
//! nothing but its alerts.

use crate::harness::Server;
use serde_json::{Value, json};
use sluurp::mail::Recorded;
use std::sync::Arc;
use std::time::Duration;

const HOOK: &str = r#"
export function beforeUpdate({ record, previous, emit }) {
  // `record` is what is changing; the order as it will be is both.
  const order = { ...previous, ...record };
  if (order.paid && !previous.paid) emit("order.paid", { id: order.id, email: order.email });
  return record;
}
export function beforeCreate({ record, reject, alert }) {
  if (String(record.note ?? "").includes("<script")) {
    alert("A script in an order's note", { email: record.email });
    reject("That note is not allowed.");
  }
  return { ...record, note: String(record.note ?? "").replace(/\d{16}/g, "[card]") };
}
"#;

const RECEIPTS: &str = r#"
export const watch = { event: "order.paid" };
export async function act({ event, mail, emit }) {
  mail({ to: event.data.email, subject: "Paid, thank you", text: `Order ${event.data.id} is paid.` });
  emit("receipt.sent", { order: event.data.id });
}
"#;

const AUDIT: &str = r#"
export const watch = { event: "receipt.sent" };
export async function act({ event, server }) {
  server.collection("audit").create({ what: `receipt for ${event.data.order}` });
}
"#;

const DOOR: &str = r#"
export const watch = { event: "door.opened" };
export async function act({ event, server }) {
  server.collection("audit").create({ what: `door ${event.data.door} at ${event.data.at}` });
}
"#;

const ALERTS: &str = r#"
export const watch = { event: "alert" };
export async function act({ event, server }) {
  server.collection("audit").create({ what: `alert: ${event.data.message}` });
}
"#;

async fn shop() -> (Server, Arc<Recorded>, std::path::PathBuf) {
    let dir = crate::harness::scratch_dir("sluurp-events");
    for (file, text) in [
        ("hooks/orders.ts", HOOK),
        ("agents/receipts.ts", RECEIPTS),
        ("agents/audit.ts", AUDIT),
        ("agents/alerts.ts", ALERTS),
        ("agents/door.ts", DOOR),
        ("index.html", "<h1>shop</h1>"),
    ] {
        let path = dir.join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mailer = Recorded::new();
    let s = Server::start_with_both(
        sluurp::Config {
            public_dir: Some(dir.clone()),
            hot_reload: false,
            ..Default::default()
        },
        sluurp::sys::Sys::deterministic().with_mailer(mailer.clone()),
    )
    .await;
    let admin = s.admin();
    for (name, schema) in [
        (
            "orders",
            json!([{ "name": "email", "type": "text" }, { "name": "paid", "type": "bool" }, { "name": "note", "type": "text" }]),
        ),
        ("audit", json!([{ "name": "what", "type": "text" }])),
    ] {
        let (status, body) = admin
            .post("/api/collections", &json!({ "name": name, "schema": schema, "rules": { "list": "", "view": "", "create": "", "update": "" } }))
            .await;
        assert_eq!(status, 201, "{body}");
    }
    let (status, body) = admin
        .post(
            "/api/mail",
            &json!({ "host": "smtp.example.com", "port": 587, "from": "shop@example.com" }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    // The agents start with the server, a moment after it answers.
    tokio::time::sleep(Duration::from_millis(300)).await;
    (s, mailer, dir)
}

/// What the audit collection holds, waited for until `want` rows are there.
async fn audit(s: &Server, want: usize) -> Vec<String> {
    for _ in 0..50 {
        let (_, body) = s
            .admin()
            .get("/api/collections/audit/records?sort=created_at")
            .await;
        let rows: Vec<String> = body["items"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|r| r["what"].as_str().unwrap_or("").to_string())
                    .collect()
            })
            .unwrap_or_default();
        if rows.len() >= want {
            return rows;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    Vec::new()
}

#[tokio::test]
async fn a_hook_says_it_a_listener_mails_and_another_hears_that() {
    let (s, mailer, _dir) = shop().await;
    let admin = s.admin();
    let (_, order) = admin
        .post("/api/collections/orders/records", &json!({ "email": "marge@example.com", "paid": false, "note": "card 4111111111111111" }))
        .await;
    // The hook changed the record before it was written.
    assert_eq!(order["note"], "card [card]", "{order}");
    let id = order["id"].as_str().unwrap().to_string();
    let (status, _) = admin
        .patch(
            &format!("/api/collections/orders/records/{id}"),
            &json!({ "paid": true }),
        )
        .await;
    assert_eq!(status, 200);

    let rows = audit(&s, 1).await;
    assert_eq!(
        rows,
        vec![format!("receipt for {id}")],
        "the second listener heard the first"
    );
    let sent = mailer.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].to, "marge@example.com");
    assert!(sent[0].body.contains(&id));
}

#[tokio::test]
async fn a_refused_write_says_its_alerts_and_nothing_else() {
    let (s, mailer, _dir) = shop().await;
    let (status, body) = s
        .admin()
        .post(
            "/api/collections/orders/records",
            &json!({ "email": "bart@example.com", "note": "<script>alert(1)</script>" }),
        )
        .await;
    assert_eq!(status, 403, "{body}");
    let rows = audit(&s, 1).await;
    assert_eq!(rows, vec!["alert: A script in an order's note".to_string()]);
    assert!(mailer.sent().is_empty());
    let (_, orders) = s.admin().get("/api/collections/orders/records").await;
    assert_eq!(orders["totalItems"], Value::from(0));
}

#[tokio::test]
async fn an_event_from_outside_arrives_as_json_to_the_app_it_is_for() {
    let (s, _mailer, _dir) = shop().await;
    // Another app's: not heard here.
    let (status, _) = s
        .admin()
        .post(
            "/api/events/door.opened?app=reports",
            &json!({ "door": 1, "at": "noon" }),
        )
        .await;
    assert_eq!(status, 202);
    // MessagePack, decoded to JSON on the way in.
    let packed = rmp_serde::to_vec_named(&json!({ "door": 3, "at": "night" })).unwrap();
    let res = reqwest::Client::new()
        .post(format!("{}/api/events/door.opened", s.base))
        .bearer_auth(&s.admin_token)
        .header("Content-Type", "application/msgpack")
        .body(packed)
        .send()
        .await
        .unwrap();
    assert_eq!(res.status(), 202);
    assert_eq!(audit(&s, 1).await, vec!["door 3 at night".to_string()]);
    // Not anybody's to say.
    let (status, _) = s.anon().post("/api/events/door.opened", &json!({})).await;
    assert!(status == 401 || status == 403, "{status}");
}
