//! What an event *costs*, as subscriber counts grow.
//!
//! These assert on database operations rather than wall time, because that is
//! the thing that scales with connection count and the thing a regression
//! would quietly reintroduce.

use serde_json::json;
use sluurp::auth::Auth;
use sluurp::realtime::{Action, Hub};
use sluurp::schema::NewCollection;
use sluurp::storage::{Record, Storage, sqlite::SqliteStore};
use sluurp::sys::Sys;

async fn store_with_rule(view: &str) -> SqliteStore {
    let db = SqliteStore::open_in_memory(Sys::production()).unwrap();
    db.migrate().await.unwrap();
    db.create_collection(
        serde_json::from_value::<NewCollection>(json!({
            "name": "notes",
            "schema": [
                { "name": "body", "type": "text" },
                { "name": "owner", "type": "text" }
            ],
            "rules": { "list": view, "view": view, "create": "" }
        }))
        .unwrap(),
    )
    .await
    .unwrap();
    db
}

async fn add_note(db: &SqliteStore, owner: &str) -> String {
    let mut row = Record::new();
    row.insert("body".into(), json!("hello"));
    row.insert("owner".into(), json!(owner));
    let created = db
        .create_record("notes", row, &Auth::superuser())
        .await
        .unwrap();
    created["id"].as_str().unwrap().to_string()
}

fn signed_in(id: &str) -> Auth {
    Auth {
        id: Some(id.to_string()),
        collection: Some("users".into()),
        email: Some(format!("{id}@example.com")),
        superuser: false,
        reason: None,
        actor: None,
    }
}

#[tokio::test]
async fn a_rule_that_ignores_the_caller_costs_one_read_for_everyone() {
    let db = store_with_rule("").await;
    let id = add_note(&db, "anyone").await;
    let hub = Hub::new();

    // A thousand anonymous subscribers. Before grouping this was a thousand
    // queries per event.
    let mut streams = Vec::new();
    for _ in 0..1000 {
        let (_, rx) = hub.subscribe("default".into(), vec!["notes".into()], Auth::anonymous());
        streams.push(rx);
    }

    let before = db.store_ops();
    hub.publish(&db, "default", "notes", Action::Update, &id)
        .await;
    let cost = db.store_ops() - before;

    // One read of the collection to learn whether the rule is viewer
    // dependent, and one read of the record for the single group.
    assert!(
        cost <= 3,
        "an event cost {cost} queries for 1000 subscribers"
    );

    // And every one of them was actually told.
    for rx in &mut streams {
        let event = rx.try_recv().expect("subscriber missed the event");
        assert_eq!(event.record["body"], "hello");
    }
}

#[tokio::test]
async fn a_viewer_dependent_rule_costs_one_read_per_distinct_identity() {
    let db = store_with_rule("@request.auth.id = owner").await;
    let id = add_note(&db, "alice").await;
    let hub = Hub::new();

    // Three hundred connections, three identities. Cost should follow the
    // identities, not the connections.
    let mut alice = Vec::new();
    let mut others = Vec::new();
    for i in 0..300 {
        let who = match i % 3 {
            0 => "alice",
            1 => "bob",
            _ => "carol",
        };
        let (_, rx) = hub.subscribe("default".into(), vec!["notes".into()], signed_in(who));
        if who == "alice" {
            alice.push(rx)
        } else {
            others.push(rx)
        }
    }

    let before = db.store_ops();
    hub.publish(&db, "default", "notes", Action::Update, &id)
        .await;
    let cost = db.store_ops() - before;

    assert!(cost <= 5, "an event cost {cost} queries for 3 identities");

    // Only the owner hears about it.
    for rx in &mut alice {
        assert!(rx.try_recv().is_ok(), "the owner missed their own record");
    }
    for rx in &mut others {
        assert!(
            rx.try_recv().is_err(),
            "a rule leaked a record to the wrong viewer"
        );
    }
}

#[tokio::test]
async fn a_superuser_never_shares_a_group_with_anyone_else() {
    // The rule hides everything from ordinary callers, but superusers bypass
    // rules — so they must be evaluated separately rather than folded in.
    let db = store_with_rule("owner = \"nobody\"").await;
    let id = add_note(&db, "alice").await;
    let hub = Hub::new();

    let (_, mut ordinary) =
        hub.subscribe("default".into(), vec!["notes".into()], signed_in("alice"));
    let (_, mut admin) = hub.subscribe("default".into(), vec!["notes".into()], Auth::superuser());

    hub.publish(&db, "default", "notes", Action::Create, &id)
        .await;

    assert!(
        ordinary.try_recv().is_err(),
        "the rule should have hidden this"
    );
    assert!(
        admin.try_recv().is_ok(),
        "a superuser should see everything"
    );
}

#[tokio::test]
async fn dropping_a_subscription_stops_the_work_it_caused() {
    let db = store_with_rule("").await;
    let id = add_note(&db, "anyone").await;
    let hub = Hub::new();

    let mut kept = Vec::new();
    for i in 0..100 {
        let (sub_id, rx) = hub.subscribe("default".into(), vec!["notes".into()], Auth::anonymous());
        if i % 2 == 0 {
            hub.unsubscribe(sub_id);
        } else {
            kept.push(rx);
        }
    }
    assert_eq!(hub.subscriber_count(), 50);

    hub.publish(&db, "default", "notes", Action::Update, &id)
        .await;
    for rx in &mut kept {
        assert!(rx.try_recv().is_ok());
    }
}

#[tokio::test]
async fn an_authenticated_request_does_not_re_read_the_signing_secret() {
    let db = SqliteStore::open_in_memory(Sys::production()).unwrap();
    db.migrate().await.unwrap();

    let first = db.jwt_secret().await.unwrap();
    let before = db.store_ops();
    for _ in 0..50 {
        assert_eq!(db.jwt_secret().await.unwrap(), first);
    }
    assert_eq!(
        db.store_ops(),
        before,
        "the signing secret was read from the database again"
    );
}
