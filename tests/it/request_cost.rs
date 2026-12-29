//! What a request costs the database.
//!
//! Authenticating used to add two database trips to every request — the
//! project's signing secret and the record's token_key — tripling the cost of
//! a simple list. That is the difference between comfortable and painful once
//! a node carries thousands of users.

use crate::harness::{Server, USER_PASSWORD};

const EDNA: &str = "edna@springfield.k12.us";

#[tokio::test]
async fn authenticating_a_request_is_not_a_database_round_trip() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;

    // Warm the caches the way a first request would.
    edna.get("/api/collections/absences/records").await;

    let before = s.store_ops("default").await;
    const REQUESTS: u64 = 20;
    for _ in 0..REQUESTS {
        let (status, _) = edna.get("/api/collections/absences/records").await;
        assert_eq!(status, 200);
    }
    let cost = s.store_ops("default").await - before;

    // A list's count and page share one connection, so the whole request
    // should be a single trip to the database. Verifying the token used to
    // add two more.
    let per_request = cost as f64 / REQUESTS as f64;
    assert!(
        per_request <= 1.5,
        "each request cost {per_request:.1} database operations; \
         authentication is reading from the database again"
    );
}

#[tokio::test]
async fn a_password_change_still_takes_effect_immediately() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;

    // Caching the token_key must not let a revoked session linger.
    let (status, _) = edna
        .get("/api/collections/users/records/ednakrabappel")
        .await;
    assert_eq!(status, 200);

    let (status, _) = edna
        .patch(
            "/api/collections/users/records/ednakrabappel",
            &serde_json::json!({ "password": "a-completely-new-one" }),
        )
        .await;
    assert_eq!(status, 200);

    let (status, _) = edna
        .get("/api/collections/users/records/ednakrabappel")
        .await;
    assert_eq!(status, 401, "the cache outlived the revocation");
}
