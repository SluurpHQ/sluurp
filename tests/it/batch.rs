//! `POST /api/batch`: many record writes, in one transaction, as the caller.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;

const EDNA: &str = "edna@springfield.k12.us";
const LISA: &str = "lisa@springfield.k12.us";

/// The school model, and a collection of this test's own: staff write, all read.
async fn school() -> Server {
    let s = Server::start().await;
    s.seed_school().await;
    let (status, body) = s
        .admin()
        .post(
            "/api/collections",
            &json!({
                "name": "memos",
                "schema": [{ "name": "title", "type": "text", "required": true }, { "name": "room", "type": "text" }],
                "rules": { "list": "", "view": "", "create": "@request.auth.staff = true", "update": "@request.auth.staff = true", "delete": "@request.auth.staff = true" }
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    s
}

async fn titles(s: &Server) -> Vec<String> {
    let (_, page) = s
        .admin()
        .get("/api/collections/memos/records?sort=title")
        .await;
    page["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["title"].as_str().unwrap_or("").to_string())
        .collect()
}

#[tokio::test]
async fn a_batch_writes_in_order_and_answers_each_request() {
    let s = school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, made) = edna
        .post(
            "/api/batch",
            &json!({ "requests": [
                { "method": "POST", "url": "/api/collections/memos/records", "body": { "title": "Fire drill" } },
                { "method": "POST", "url": "/api/collections/memos/records", "body": { "title": "Picture day" } },
            ] }),
        )
        .await;
    assert_eq!(status, 200, "{made}");
    assert_eq!(made[0]["status"], 201);
    assert_eq!(made[1]["body"]["title"], "Picture day");
    let drill = made[0]["body"]["id"].as_str().unwrap().to_string();
    let picture = made[1]["body"]["id"].as_str().unwrap().to_string();

    // An update and a delete in one go, the delete binned as on its own.
    let (status, done) = edna
        .post(
            "/api/batch",
            &json!({ "requests": [
                { "method": "PATCH", "url": format!("/api/collections/memos/records/{drill}"), "body": { "room": "Gym" } },
                { "method": "DELETE", "url": format!("/api/collections/memos/records/{picture}") },
            ] }),
        )
        .await;
    assert_eq!(status, 200, "{done}");
    assert_eq!(done[0]["body"]["room"], "Gym");
    assert!(done[1]["body"]["bin"].is_string(), "{done}");
    assert_eq!(titles(&s).await, ["Fire drill"]);
}

#[tokio::test]
async fn one_failing_request_undoes_the_whole_batch() {
    let s = school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna
        .post(
            "/api/batch",
            &json!({ "requests": [
                { "method": "POST", "url": "/api/collections/memos/records", "body": { "title": "Kept only with the next" } },
                { "method": "POST", "url": "/api/collections/memos/records", "body": { "room": "no title" } },
            ] }),
        )
        .await;
    assert_eq!(status, 400, "{body}");
    assert!(
        body["message"]
            .as_str()
            .unwrap_or("")
            .starts_with("request 1: "),
        "{body}"
    );
    assert!(
        titles(&s).await.is_empty(),
        "the first request was undone too"
    );

    // And the connection went back: the next write works.
    let (status, _) = edna
        .post(
            "/api/collections/memos/records",
            &json!({ "title": "After" }),
        )
        .await;
    assert_eq!(status, 201);
}

#[tokio::test]
async fn each_request_is_held_to_the_callers_rules() {
    let s = school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let (status, body) = lisa
        .post("/api/batch", &json!({ "requests": [{ "method": "POST", "url": "/api/collections/memos/records", "body": { "title": "Mine" } }] }))
        .await;
    assert_eq!(status, 403, "{body}");
    assert!(
        body["message"]
            .as_str()
            .unwrap_or("")
            .starts_with("request 0: "),
        "{body}"
    );
    assert!(titles(&s).await.is_empty());
}

#[tokio::test]
async fn what_cannot_be_batched_is_refused_before_anything_is_written() {
    let s = school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let ok = json!({ "method": "POST", "url": "/api/collections/memos/records", "body": { "title": "Never" } });

    for requests in [
        json!([]),
        json!([ok, { "method": "GET", "url": "/api/collections/memos/records" }]),
        json!([ok, { "method": "POST", "url": "/api/sql" }]),
        json!(vec![ok.clone(); 101]),
    ] {
        let (status, body) = edna
            .post("/api/batch", &json!({ "requests": requests }))
            .await;
        assert_eq!(status, 400, "{body}");
    }
    assert!(titles(&s).await.is_empty());
}
