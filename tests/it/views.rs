//! View collections: read-only rows a SELECT makes, listed, filtered, sorted,
//! expanded and ruled like any collection's.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;

#[tokio::test]
async fn a_view_is_listed_filtered_and_ruled_like_a_collection() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    // Absences per pupil: a GROUP BY, the pupil's id as the row's.
    let (status, made) = admin
        .post(
            "/api/collections",
            &json!({
                "name": "absence_counts", "type": "view",
                "query": "SELECT user AS id, count(*) AS absences FROM absences GROUP BY user",
                "rules": { "list": "@request.auth.staff = true", "view": "@request.auth.staff = true" }
            }),
        )
        .await;
    assert_eq!(status, 201, "{made}");
    // The fields, read off what the query returns.
    assert!(
        made["schema"]
            .as_array()
            .unwrap()
            .iter()
            .any(|f| f["name"] == "absences" && f["type"] == "number"),
        "{made}"
    );

    let (status, page) = admin
        .get("/api/collections/absence_counts/records?sort=-absences&perPage=3")
        .await;
    assert_eq!(status, 200, "{page}");
    let items = page["items"].as_array().unwrap();
    assert!(!items.is_empty(), "{page}");
    assert!(
        items
            .windows(2)
            .all(|w| w[0]["absences"].as_f64() >= w[1]["absences"].as_f64()),
        "{page}"
    );
    let (status, some) = admin
        .get("/api/collections/absence_counts/records?filter=absences%20%3E%3D%201")
        .await;
    assert_eq!(status, 200, "{some}");
    assert!(some["totalItems"].as_u64().unwrap() >= 1, "{some}");

    // Its own rule: a pupil may not list it.
    let lisa = s
        .login("users", "lisa@springfield.k12.us", USER_PASSWORD)
        .await;
    let (_, refused) = lisa.get("/api/collections/absence_counts/records").await;
    assert_eq!(refused["totalItems"].as_u64().unwrap_or(0), 0, "{refused}");

    // Read, never written.
    let (status, body) = admin
        .post(
            "/api/collections/absence_counts/records",
            &json!({ "absences": 3 }),
        )
        .await;
    assert_eq!(status, 400, "{body}");

    // What it reads is not deleted from under it.
    assert_eq!(admin.delete("/api/collections/absences").await, 409);
    let status = admin.delete("/api/collections/absence_counts").await;
    assert!(status == 200 || status == 204, "{status}");
}

#[tokio::test]
async fn a_view_joins_and_expands_through_a_declared_relation() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();
    let (status, made) = admin
        .post(
            "/api/collections",
            &json!({
                "name": "absence_names", "type": "view",
                "query": "SELECT a.id, a.user, u.first_name FROM absences a JOIN users u ON u.id = a.user",
                "schema": [{ "name": "user", "type": "relation", "relation": "users" }],
                "rules": { "list": "@request.auth.id != null", "view": "@request.auth.id != null" }
            }),
        )
        .await;
    assert_eq!(status, 201, "{made}");
    let (status, page) = admin
        .get("/api/collections/absence_names/records?perPage=2&expand=user")
        .await;
    assert_eq!(status, 200, "{page}");
    let row = &page["items"][0];
    assert_eq!(
        row["expand"]["user"]["first_name"], row["first_name"],
        "{row}"
    );

    // Bad queries are refused, plainly.
    for (name, query) in [
        ("v_no_id", "SELECT first_name FROM users"),
        ("v_write", "DELETE FROM absences"),
        ("v_two", "SELECT id FROM users; SELECT id FROM classes"),
        ("v_nowhere", "SELECT id FROM nope"),
    ] {
        let (status, body) = admin
            .post(
                "/api/collections",
                &json!({ "name": name, "type": "view", "query": query }),
            )
            .await;
        assert_eq!(status, 400, "{name}: {body}");
    }
}
