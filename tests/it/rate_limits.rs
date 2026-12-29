//! Rate limits, configured and enforced.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;

fn over_two_a_minute(enabled: bool) -> serde_json::Value {
    json!({
        "enabled": enabled,
        "rules": [{ "label": "health", "path": "/api/health", "max": 2, "window": 60 }],
    })
}

#[tokio::test]
async fn a_rule_refuses_past_its_maximum_and_says_when_to_come_back() {
    let s = Server::start().await;
    let (status, body) = s
        .admin()
        .put("/api/rate-limits", &over_two_a_minute(true))
        .await;
    assert_eq!(status, 200, "{body}");

    let anon = s.anon();
    assert_eq!(anon.get("/api/health").await.0, 200);
    assert_eq!(anon.get("/api/health").await.0, 200);
    let (status, body) = anon.get("/api/health").await;
    assert_eq!(status, 429, "{body}");
    assert!(
        body["message"].as_str().unwrap().contains("Try again"),
        "{body}"
    );

    // Anything the rule is not about is untouched.
    assert_ne!(anon.get("/api/collections").await.0, 429);

    // Switched off, it stops counting at once.
    s.admin()
        .put("/api/rate-limits", &over_two_a_minute(false))
        .await;
    assert_eq!(anon.get("/api/health").await.0, 200);
}

#[tokio::test]
async fn only_a_superuser_sets_them_and_nonsense_is_refused() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s
        .login("users", "edna@springfield.k12.us", USER_PASSWORD)
        .await;
    assert_eq!(
        edna.put("/api/rate-limits", &over_two_a_minute(true))
            .await
            .0,
        403
    );

    let zero = json!({ "enabled": true, "rules": [{ "path": "/api/x", "max": 0, "window": 60 }] });
    let (status, body) = s.admin().put("/api/rate-limits", &zero).await;
    assert_eq!(status, 400, "{body}");

    // The suggestions come with the reading, and are themselves valid.
    let (_, read) = s.admin().get("/api/rate-limits").await;
    let suggested = json!({ "enabled": true, "rules": read["suggested"] });
    assert_eq!(s.admin().put("/api/rate-limits", &suggested).await.0, 200);
}
