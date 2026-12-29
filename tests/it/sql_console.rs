//! The SQL console: read-only, one statement, for superusers.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;

#[tokio::test]
async fn a_query_answers_with_columns_and_rows() {
    let s = Server::start().await;
    s.seed_school().await;
    let (status, out) = s
        .admin()
        .post(
            "/api/sql",
            &json!({ "sql": "SELECT name FROM classes WHERE name = 'a;b' OR name LIKE '4%' ORDER BY name;" }),
        )
        .await;
    assert_eq!(status, 200, "{out}");
    assert_eq!(out["columns"], json!(["name"]));
    assert_eq!(out["rows"], json!([["4A"], ["4B"]]));
    assert_eq!(out["more"], false);
}

#[tokio::test]
async fn writing_is_refused_by_the_database_not_by_guessing() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();
    for sql in [
        "DELETE FROM classes",
        "UPDATE users SET first_name = 'x'",
        "WITH x AS (SELECT 1) INSERT INTO lessons (id) SELECT 1",
        "SELECT 1; DELETE FROM classes",
    ] {
        let (status, body) = admin.post("/api/sql", &json!({ "sql": sql })).await;
        assert_eq!(status, 400, "{sql}: {body}");
    }
    // And the connection it ran on writes normally afterwards.
    let (_, classes) = admin.get("/api/collections/classes/records").await;
    assert_eq!(classes["totalItems"], 2, "{classes}");
    let (status, _) = admin
        .post(
            "/api/collections/lessons/records",
            &json!({ "class": "class4a0000000", "weekday": 1, "slot": 8, "subject": "After" }),
        )
        .await;
    assert_eq!(status, 201);

    let edna = s
        .login("users", "edna@springfield.k12.us", USER_PASSWORD)
        .await;
    assert_eq!(
        edna.post("/api/sql", &json!({ "sql": "SELECT 1" })).await.0,
        403
    );
}
