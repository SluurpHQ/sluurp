//! A collection that keeps its history: every change logged in the write's
//! own transaction, each record's past readable (as its read rule allows),
//! any version restored, lists `asOf` a moment, and a feed of changes.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::{Value, json};

const EDNA: &str = "edna@springfield.k12.us";
const LISA: &str = "lisa@springfield.k12.us";

/// Marks, which staff write and everybody reads, keeping their history.
async fn school() -> Server {
    let s = Server::start().await;
    s.seed_school().await;
    let (status, body) = s
        .admin()
        .post(
            "/api/collections",
            &json!({
                "name": "marks",
                "history": true,
                "schema": [{ "name": "pupil", "type": "text" }, { "name": "value", "type": "number" }],
                "rules": { "list": "", "view": "", "create": "@request.auth.staff = true", "update": "@request.auth.staff = true", "delete": "@request.auth.staff = true" }
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    assert_eq!(body["history"], true, "{body}");
    s
}

#[tokio::test]
async fn every_change_is_kept_with_who_and_why() {
    let s = school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, made) = edna
        .post(
            "/api/collections/marks/records",
            &json!({ "pupil": "Bart", "value": 6 }),
        )
        .await;
    let id = made["id"].as_str().unwrap().to_string();
    let appeal = s
        .login("users", EDNA, USER_PASSWORD)
        .await
        .with_reason("Re-marked after appeal");
    let (status, _) = appeal
        .patch(
            &format!("/api/collections/marks/records/{id}"),
            &json!({ "value": 8 }),
        )
        .await;
    assert_eq!(status, 200);

    let (status, history) = edna
        .get(&format!("/api/collections/marks/records/{id}/history"))
        .await;
    assert_eq!(status, 200, "{history}");
    let items = history["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{history}");
    // Newest first: who changed Bart's mark from 6 to 8, and why.
    assert_eq!(items[0]["action"], "update");
    assert_eq!(items[0]["reason"], "Re-marked after appeal");
    assert!(!items[0]["who"].as_str().unwrap().is_empty());
    assert_eq!(
        items[0]["changes"],
        json!([{ "field": "value", "from": 6.0, "to": 8.0 }])
    );
    assert_eq!(items[1]["action"], "create");
    assert_eq!(items[1]["record"]["value"], 6.0);
}

#[tokio::test]
async fn a_list_as_of_a_moment_shows_the_collection_as_it_was() {
    let clock = std::sync::Arc::new(sluurp::sys::FixedClock::new("2026-06-01T09:00:00Z"));
    let s = Server::start_with_sys(sluurp::sys::Sys {
        clock: clock.clone(),
        ..sluurp::sys::Sys::deterministic()
    })
    .await;
    s.seed_school().await;
    s.admin()
        .post(
            "/api/collections",
            &json!({
                "name": "marks",
                "history": true,
                "schema": [{ "name": "pupil", "type": "text" }, { "name": "value", "type": "number" }],
                "rules": { "list": "", "view": "", "create": "@request.auth.staff = true", "update": "@request.auth.staff = true" }
            }),
        )
        .await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, bart) = edna
        .post(
            "/api/collections/marks/records",
            &json!({ "pupil": "Bart", "value": 6 }),
        )
        .await;
    let bart = bart["id"].as_str().unwrap().to_string();
    // The end of term, and a correction and a new mark after it.
    let end_of_term = "2026-06-30".to_string();
    clock.set("2026-07-02T10:00:00Z");
    edna.patch(
        &format!("/api/collections/marks/records/{bart}"),
        &json!({ "value": 9 }),
    )
    .await;
    edna.post(
        "/api/collections/marks/records",
        &json!({ "pupil": "Lisa", "value": 10 }),
    )
    .await;

    let at = urlencoding(&end_of_term);
    let (status, then) = edna
        .get(&format!("/api/collections/marks/records?asOf={at}"))
        .await;
    assert_eq!(status, 200, "{then}");
    let values: Vec<(String, i64)> = then["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| {
            (
                r["pupil"].as_str().unwrap().to_string(),
                r["value"].as_f64().unwrap() as i64,
            )
        })
        .collect();
    assert_eq!(values, [("Bart".to_string(), 6)], "{then}");
    // Filters and aggregates see the same past.
    let (_, filtered) = edna
        .get(&format!(
            "/api/collections/marks/records?asOf={at}&filter=value%20%3E%207"
        ))
        .await;
    assert_eq!(filtered["items"].as_array().unwrap().len(), 0, "{filtered}");
    let (_, summed) = edna
        .get(&format!(
            "/api/collections/marks/aggregate?op=sum&field=value&asOf={at}"
        ))
        .await;
    assert_eq!(summed["groups"][0]["value"].as_f64(), Some(6.0), "{summed}");
    // And now, as it is.
    let (_, now) = edna.get("/api/collections/marks/records?sort=pupil").await;
    assert_eq!(now["items"].as_array().unwrap().len(), 2);

    // And in the SQL console, as SQL:2011 says it; plain SQL still reads now.
    let (status, then) = s
        .admin()
        .post("/api/sql", &json!({ "sql": "SELECT pupil, value FROM marks FOR SYSTEM_TIME AS OF '2026-06-30' ORDER BY pupil" }))
        .await;
    assert_eq!(status, 200, "{then}");
    assert_eq!(then["rows"], json!([["Bart", 6.0]]), "{then}");
    let (_, now) = s
        .admin()
        .post(
            "/api/sql",
            &json!({ "sql": "SELECT pupil, value FROM marks ORDER BY pupil" }),
        )
        .await;
    assert_eq!(now["rows"], json!([["Bart", 9.0], ["Lisa", 10.0]]), "{now}");
}

#[tokio::test]
async fn any_version_is_restored_even_after_a_delete() {
    let s = school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, made) = edna
        .post(
            "/api/collections/marks/records",
            &json!({ "pupil": "Bart", "value": 6 }),
        )
        .await;
    let id = made["id"].as_str().unwrap().to_string();
    edna.patch(
        &format!("/api/collections/marks/records/{id}"),
        &json!({ "value": 3 }),
    )
    .await;
    let (_, history) = edna
        .get(&format!("/api/collections/marks/records/{id}/history"))
        .await;
    let first = history["items"].as_array().unwrap().last().unwrap()["seq"]
        .as_i64()
        .unwrap();

    let (status, back) = edna
        .post(
            &format!("/api/collections/marks/records/{id}/history/{first}/restore"),
            &json!({}),
        )
        .await;
    assert_eq!(status, 200, "{back}");
    assert_eq!(back["value"], 6.0);

    assert_eq!(
        edna.delete(&format!("/api/collections/marks/records/{id}"))
            .await,
        200
    );
    let (status, again) = edna
        .post(
            &format!("/api/collections/marks/records/{id}/history/{first}/restore"),
            &json!({}),
        )
        .await;
    assert!(status == 200 || status == 201, "{again}");
    let (_, now) = edna
        .get(&format!("/api/collections/marks/records/{id}"))
        .await;
    assert_eq!(now["value"], 6.0);
    let (_, history) = edna
        .get(&format!("/api/collections/marks/records/{id}/history"))
        .await;
    let actions: Vec<&str> = history["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["action"].as_str().unwrap())
        .collect();
    assert_eq!(actions, ["create", "delete", "update", "update", "create"]);
}

#[tokio::test]
async fn history_is_read_as_the_record_is() {
    let s = school().await;
    // Only one's own marks, now.
    s.admin()
        .patch(
            "/api/collections/marks",
            &json!({ "rules": { "list": "pupil = @request.auth.first_name", "view": "pupil = @request.auth.first_name", "create": "@request.auth.staff = true", "update": "@request.auth.staff = true" } }),
        )
        .await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, made) = s
        .admin()
        .post(
            "/api/collections/marks/records",
            &json!({ "pupil": "Bart", "value": 6 }),
        )
        .await;
    let id = made["id"].as_str().unwrap().to_string();
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let (status, _) = lisa
        .get(&format!("/api/collections/marks/records/{id}/history"))
        .await;
    assert_eq!(
        status, 404,
        "Lisa may not read Bart's mark, so not its past either"
    );
    let _ = edna;
}

#[tokio::test]
async fn the_changes_come_in_order_to_follow() {
    let s = school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, a) = edna
        .post(
            "/api/collections/marks/records",
            &json!({ "pupil": "Bart", "value": 6 }),
        )
        .await;
    edna.post(
        "/api/collections/marks/records",
        &json!({ "pupil": "Lisa", "value": 10 }),
    )
    .await;
    let (_, feed) = edna.get("/api/collections/marks/changes").await;
    let changes = feed["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2, "{feed}");
    let next = feed["next"].as_i64().unwrap();
    edna.delete(&format!(
        "/api/collections/marks/records/{}",
        a["id"].as_str().unwrap()
    ))
    .await;
    let (_, more) = edna
        .get(&format!("/api/collections/marks/changes?since={next}"))
        .await;
    let more: Vec<&Value> = more["changes"].as_array().unwrap().iter().collect();
    assert_eq!(more.len(), 1);
    assert_eq!(more[0]["action"], "delete");
    assert_eq!(more[0]["id"], a["id"]);
}

#[tokio::test]
async fn history_started_late_begins_with_what_was_there() {
    let s = Server::start().await;
    let admin = s.admin();
    admin
        .post("/api/collections", &json!({ "name": "notes", "schema": [{ "name": "title", "type": "text" }], "rules": { "list": "", "view": "" } }))
        .await;
    let (_, made) = admin
        .post(
            "/api/collections/notes/records",
            &json!({ "title": "Before" }),
        )
        .await;
    let id = made["id"].as_str().unwrap().to_string();
    let (status, body) = admin
        .patch("/api/collections/notes", &json!({ "history": true }))
        .await;
    assert_eq!(status, 200, "{body}");
    admin
        .patch(
            &format!("/api/collections/notes/records/{id}"),
            &json!({ "title": "After" }),
        )
        .await;
    let (_, history) = admin
        .get(&format!("/api/collections/notes/records/{id}/history"))
        .await;
    let items = history["items"].as_array().unwrap();
    assert_eq!(items[1]["action"], "baseline");
    assert_eq!(
        items[0]["changes"],
        json!([{ "field": "title", "from": "Before", "to": "After" }])
    );

    // A collection without history says so rather than inventing a past.
    admin
        .post(
            "/api/collections",
            &json!({ "name": "plain", "schema": [{ "name": "t", "type": "text" }] }),
        )
        .await;
    let (status, body) = admin
        .get("/api/collections/plain/records?asOf=2026-01-01")
        .await;
    assert_eq!(status, 400, "{body}");
}

fn urlencoding(s: &str) -> String {
    s.replace(':', "%3A").replace('+', "%2B")
}

#[tokio::test]
async fn a_batch_says_why_once_for_all_of_it() {
    let s = school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, made) = edna
        .post(
            "/api/batch",
            &json!({ "reason": "Term marks entered", "requests": [
                { "method": "POST", "url": "/api/collections/marks/records", "body": { "pupil": "Bart", "value": 6 } },
                { "method": "POST", "url": "/api/collections/marks/records", "body": { "pupil": "Lisa", "value": 10 } },
            ] }),
        )
        .await;
    assert_eq!(status, 200, "{made}");
    let (_, feed) = edna.get("/api/collections/marks/changes").await;
    let reasons: Vec<&str> = feed["changes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["reason"].as_str().unwrap_or(""))
        .collect();
    assert_eq!(reasons, ["Term marks entered", "Term marks entered"]);
}

#[tokio::test]
async fn the_past_asked_again_is_the_same_until_it_is_not() {
    // A list asOf a moment is kept and used again (see `with_rows_as_of`):
    // asked twice it answers the same, and a change logged at or before
    // that moment since — a new row, a deleted one, a new field — is seen
    // the next time, never an answer kept from before it.
    let s = school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let later = "2999-01-01";
    let count = |body: &Value| body["items"].as_array().map(|a| a.len()).unwrap_or(0);
    let (_, made) = edna
        .post(
            "/api/collections/marks/records",
            &json!({ "pupil": "Bart", "value": 6 }),
        )
        .await;
    let (_, first) = edna
        .get(&format!("/api/collections/marks/records?asOf={later}"))
        .await;
    let (_, again) = edna
        .get(&format!("/api/collections/marks/records?asOf={later}"))
        .await;
    assert_eq!(count(&first), 1, "{first}");
    assert_eq!(first["items"], again["items"]);

    edna.post(
        "/api/collections/marks/records",
        &json!({ "pupil": "Lisa", "value": 9 }),
    )
    .await;
    let (_, more) = edna
        .get(&format!("/api/collections/marks/records?asOf={later}"))
        .await;
    assert_eq!(count(&more), 2, "a row written since is there: {more}");

    let id = made["id"].as_str().unwrap();
    edna.delete(&format!("/api/collections/marks/records/{id}"))
        .await;
    let (_, fewer) = edna
        .get(&format!("/api/collections/marks/records?asOf={later}"))
        .await;
    assert_eq!(count(&fewer), 1, "a row deleted since is gone: {fewer}");

    // And the present is the present: nothing kept for the past shows in it.
    let (_, now) = edna.get("/api/collections/marks/records").await;
    assert_eq!(count(&now), 1, "{now}");
}

#[tokio::test]
async fn several_moments_asked_in_turn_each_answer_their_own() {
    // A few moments are kept per table, the least used given up first: asked
    // in turn, and past what is kept, each moment still answers as it was.
    let clock = std::sync::Arc::new(sluurp::sys::FixedClock::new("2026-01-01T09:00:00Z"));
    let s = Server::start_with_sys(sluurp::sys::Sys {
        clock: clock.clone(),
        ..sluurp::sys::Sys::deterministic()
    })
    .await;
    s.seed_school().await;
    s.admin()
        .post(
            "/api/collections",
            &json!({ "name": "marks", "history": true, "schema": [{ "name": "value", "type": "number" }], "rules": { "list": "", "create": "" } }),
        )
        .await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    for month in 1..=6 {
        clock.set(&format!("2026-{month:02}-15T09:00:00Z"));
        edna.post("/api/collections/marks/records", &json!({ "value": month }))
            .await;
    }
    for round in 0..3 {
        for month in 1..=6 {
            let (status, body) = edna
                .get(&format!(
                    "/api/collections/marks/records?asOf=2026-{month:02}-20"
                ))
                .await;
            assert_eq!(status, 200, "{body}");
            let seen = body["items"].as_array().map(|a| a.len()).unwrap_or(0);
            assert_eq!(seen, month, "round {round}, month {month}: {body}");
        }
    }
}
