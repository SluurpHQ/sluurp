//! Request logs: what the server kept about each request.

use crate::harness::{Server, USER_PASSWORD};

#[tokio::test]
async fn a_request_is_logged_without_its_query_and_with_who_asked() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s
        .login("users", "edna@springfield.k12.us", USER_PASSWORD)
        .await;

    // A query string can carry a token; the log keeps the path alone.
    edna.get("/api/collections/classes/records?filter=name%3D%224A%22&token=secret")
        .await;

    let (status, body) = s.admin().get("/api/logs?q=/classes/records").await;
    assert_eq!(status, 200, "{body}");
    let entry = body["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["path"] == "/api/collections/classes/records")
        .unwrap_or_else(|| panic!("the request was not logged: {body}"));
    assert_eq!(entry["method"], "GET");
    assert_eq!(entry["status"], 200);
    assert_eq!(entry["who"], "users/ednakrabappel");
    assert!(
        !body.to_string().contains("secret"),
        "a query leaked into the log"
    );
}

#[tokio::test]
async fn logs_narrow_by_status_and_are_for_superusers() {
    let s = Server::start().await;
    s.seed_school().await;
    s.anon().get("/api/collections/nosuchthing/records").await;

    let (_, errors) = s.admin().get("/api/logs?status=4xx").await;
    let items = errors["items"].as_array().unwrap();
    assert!(!items.is_empty(), "{errors}");
    assert!(
        items
            .iter()
            .all(|e| (400..500).contains(&e["status"].as_u64().unwrap())),
        "{errors}"
    );

    let edna = s
        .login("users", "edna@springfield.k12.us", USER_PASSWORD)
        .await;
    let (status, _) = edna.get("/api/logs").await;
    assert_eq!(status, 403);
}
