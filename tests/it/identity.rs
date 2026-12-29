//! One person, several applications.
//!
//! A collection that `extends: "_users"` keeps what its application knows
//! about somebody; `_users` keeps who they are — an address, a password,
//! whether the address has been confirmed. The school model's `users` is written
//! that way, so most of what is asserted here is asserted against the real
//! example rather than a collection invented for the test.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;

const EDNA: &str = "edna@springfield.k12.us";
/// `email = "edna@springfield.k12.us"`, as a query string carries it.
const FILTER: &str = "email%20%3D%20%22edna%40springfield.k12.us%22";

/// A second application on the same server, keeping its own facts about the
/// same people.
async fn a_second_application(s: &Server) {
    let (status, body) = s
        .admin()
        .post(
            "/api/collections",
            &json!({
                "name": "library_cards",
                "extends": "_users",
                "schema": [{ "name": "borrowing_limit", "type": "number" }],
                "rules": { "list": "", "view": "", "create": "", "update": "" }
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
}

#[tokio::test]
async fn a_profile_reads_as_though_it_held_the_address_itself() {
    let s = Server::start().await;
    s.seed_school().await;

    // Nothing above the storage layer knows the address is in another table:
    // it is in the record, it can be filtered on, and it can be sorted by.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, page) = edna
        .get(&format!(
            "/api/collections/users/records?filter={FILTER}&sort=email"
        ))
        .await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["totalItems"], 1, "{page}");
    assert_eq!(page["items"][0]["email"], EDNA);
    assert_eq!(page["items"][0]["staff"], true);

    // And never the parts of an identity that are nobody's business.
    assert!(page["items"][0].get("password_hash").is_none(), "{page}");
    assert!(page["items"][0].get("token_key").is_none(), "{page}");
}

#[tokio::test]
async fn one_person_can_hold_a_profile_in_two_applications() {
    let s = Server::start().await;
    s.seed_school().await;
    a_second_application(&s).await;

    // Their id is who they are, so a second application adds a profile by
    // naming them rather than by repeating their address.
    let (_, page) = s
        .admin()
        .get(&format!("/api/collections/users/records?filter={FILTER}"))
        .await;
    let id = page["items"][0]["id"].as_str().unwrap().to_string();

    let (status, card) = s
        .admin()
        .post(
            "/api/collections/library_cards/records",
            &json!({ "id": id, "borrowing_limit": 12 }),
        )
        .await;
    assert_eq!(status, 201, "{card}");
    // The address comes with them; it was not given here and is not stored
    // here.
    assert_eq!(card["email"], EDNA);
    assert_eq!(card["borrowing_limit"], 12.0);

    // The same password works for both, because there is only one.
    let (status, body) = s
        .anon()
        .post(
            "/api/collections/library_cards/auth-with-password",
            &json!({ "identity": EDNA, "password": USER_PASSWORD }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["record"]["borrowing_limit"], 12.0);
}

#[tokio::test]
async fn adding_a_profile_for_somebody_cannot_change_their_password() {
    let s = Server::start().await;
    s.seed_school().await;
    a_second_application(&s).await;

    let (_, page) = s
        .admin()
        .get(&format!("/api/collections/users/records?filter={FILTER}"))
        .await;
    let id = page["items"][0]["id"].as_str().unwrap().to_string();

    // "Give this person a library card" and "set this person's password" are
    // different requests, and only one of them was made.
    let (status, body) = s
        .admin()
        .post(
            "/api/collections/library_cards/records",
            &json!({ "id": id, "password": "borrowed-credentials", "borrowing_limit": 1 }),
        )
        .await;
    assert_eq!(status, 400, "{body}");

    let (status, still) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": EDNA, "password": USER_PASSWORD }),
        )
        .await;
    assert_eq!(status, 200, "{still}");
}

#[tokio::test]
async fn somebody_with_no_profile_here_cannot_sign_in_here() {
    let s = Server::start().await;
    s.seed_school().await;
    a_second_application(&s).await;

    // Known to the server, unknown to this application. Refused as though
    // the account did not exist, because saying otherwise would tell an
    // anonymous caller where somebody does have one.
    let (status, body) = s
        .anon()
        .post(
            "/api/collections/library_cards/auth-with-password",
            &json!({ "identity": EDNA, "password": USER_PASSWORD }),
        )
        .await;
    assert_eq!(status, 401, "{body}");
    assert_eq!(body["message"], "invalid credentials");
}

#[tokio::test]
async fn changing_the_address_in_one_application_changes_it_everywhere() {
    let s = Server::start().await;
    s.seed_school().await;
    a_second_application(&s).await;

    let (_, page) = s
        .admin()
        .get(&format!("/api/collections/users/records?filter={FILTER}"))
        .await;
    let id = page["items"][0]["id"].as_str().unwrap().to_string();
    s.admin()
        .post(
            "/api/collections/library_cards/records",
            &json!({ "id": id, "borrowing_limit": 3 }),
        )
        .await;

    let moved = "edna.krabappel@springfield.k12.us";
    let (status, updated) = s
        .admin()
        .patch(
            &format!("/api/collections/users/records/{id}"),
            &json!({ "email": moved }),
        )
        .await;
    assert_eq!(status, 200, "{updated}");
    assert_eq!(updated["email"], moved);

    // There is one address, so the other application is not out of date —
    // it is reading the same row.
    let (_, card) = s
        .admin()
        .get(&format!("/api/collections/library_cards/records/{id}"))
        .await;
    assert_eq!(card["email"], moved);

    let (status, body) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": moved, "password": USER_PASSWORD }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
}

#[tokio::test]
async fn the_person_is_forgotten_with_their_last_profile() {
    let s = Server::start().await;
    s.seed_school().await;
    a_second_application(&s).await;

    let (_, page) = s
        .admin()
        .get(&format!("/api/collections/users/records?filter={FILTER}"))
        .await;
    let id = page["items"][0]["id"].as_str().unwrap().to_string();
    s.admin()
        .post(
            "/api/collections/library_cards/records",
            &json!({ "id": id, "borrowing_limit": 3 }),
        )
        .await;

    // One application forgetting somebody does not remove them from another.
    let status = s
        .admin()
        .delete(&format!("/api/collections/users/records/{id}"))
        .await;
    assert_eq!(status, 200);
    let (status, card) = s
        .admin()
        .get(&format!("/api/collections/library_cards/records/{id}"))
        .await;
    assert_eq!(status, 200, "{card}");
    assert_eq!(card["email"], EDNA);

    // The last one does. Otherwise their address stays taken by nobody, and
    // adding "the same person" again fails on a uniqueness constraint with
    // nothing on screen to explain it.
    let status = s
        .admin()
        .delete(&format!("/api/collections/library_cards/records/{id}"))
        .await;
    assert_eq!(status, 200);

    let (status, again) = s
        .admin()
        .post(
            "/api/collections/library_cards/records",
            &json!({ "email": EDNA, "password": USER_PASSWORD, "borrowing_limit": 1 }),
        )
        .await;
    assert_eq!(status, 201, "{again}");
}

#[tokio::test]
async fn a_profile_may_not_redefine_what_the_identity_owns() {
    let s = Server::start().await;
    s.seed_school().await;

    let (status, body) = s
        .admin()
        .post(
            "/api/collections",
            &json!({
                "name": "staff_notes",
                "extends": "_users",
                "schema": [{ "name": "email", "type": "email" }]
            }),
        )
        .await;
    assert_eq!(status, 400, "{body}");
    assert!(
        body["message"].as_str().unwrap().contains("identity"),
        "{body}"
    );

    // Nor index it: the column is in another table, and no index spans two.
    let (status, body) = s
        .admin()
        .post(
            "/api/collections",
            &json!({
                "name": "staff_notes",
                "extends": "_users",
                "schema": [{ "name": "note", "type": "text" }],
                "indexes": [{ "name": "by_email", "fields": ["email"], "unique": true }]
            }),
        )
        .await;
    assert_eq!(status, 400, "{body}");
}

#[tokio::test]
async fn only_the_identity_collection_may_be_extended() {
    let s = Server::start().await;
    s.seed_school().await;

    for (target, why) in [
        ("users", "a profile of a profile"),
        ("_superusers", "the administrators"),
    ] {
        let (status, body) = s
            .admin()
            .post(
                "/api/collections",
                &json!({
                    "name": "attempt",
                    "extends": target,
                    "schema": [{ "name": "note", "type": "text" }]
                }),
            )
            .await;
        assert_eq!(status, 400, "{why}: {body}");
    }
}
