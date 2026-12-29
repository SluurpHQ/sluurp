//! Stage 2: identity and API rules.
//!
//! The rules under test are the ones in `tests/fixtures/school.schema.json`, so these
//! assert the behaviour a real schema produces rather than a contrived one.

use crate::harness::{ADMIN_EMAIL, ADMIN_PASSWORD, Server, USER_PASSWORD};
use serde_json::json;

const EDNA: &str = "edna@springfield.k12.us";
const LISA: &str = "lisa@springfield.k12.us";

#[tokio::test]
async fn login_returns_a_token_and_never_the_hash() {
    let s = Server::start().await;
    s.seed_school().await;

    let (status, body) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": EDNA, "password": USER_PASSWORD }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert!(
        body["token"].as_str().is_some_and(|t| t.contains('.')),
        "{body}"
    );
    assert_eq!(body["record"]["email"], EDNA);

    // The column exists in the table but must never cross the wire.
    assert!(body["record"].get("password_hash").is_none(), "{body}");
    assert!(body["record"].get("password").is_none(), "{body}");

    // Nor through an ordinary read.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, page) = edna.get("/api/collections/users/records").await;
    for row in page["items"].as_array().unwrap() {
        assert!(row.get("password_hash").is_none(), "leaked in {row}");
    }
}

#[tokio::test]
async fn bad_credentials_are_rejected_without_saying_why() {
    let s = Server::start().await;
    s.seed_school().await;

    for body in [
        json!({ "identity": EDNA, "password": "wrong-password" }),
        json!({ "identity": "nobody@springfield.k12.us", "password": USER_PASSWORD }),
    ] {
        let (status, resp) = s
            .anon()
            .post("/api/collections/users/auth-with-password", &body)
            .await;
        assert_eq!(status, 401, "{resp}");
        // The same message either way: no account enumeration.
        assert_eq!(resp["message"], "invalid credentials", "{resp}");
    }
}

#[tokio::test]
async fn a_list_rule_filters_rather_than_refuses() {
    let s = Server::start().await;
    s.seed_school().await;

    // absences.list is `@request.auth.id != null`, so an anonymous caller gets
    // an empty page, not a 403. The count reflects the filter too.
    let (status, page) = s.anon().get("/api/collections/absences/records").await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["totalItems"], 0, "{page}");

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, page) = edna.get("/api/collections/absences/records").await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["totalItems"], 3, "{page}");
}

#[tokio::test]
async fn a_hidden_record_reads_as_missing_not_forbidden() {
    let s = Server::start().await;
    s.seed_school().await;

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, page) = edna.get("/api/collections/absences/records").await;
    let id = page["items"][0]["id"].as_str().unwrap().to_string();

    // 404 rather than 403: a rule must not confirm that a record exists.
    let (status, _) = s
        .anon()
        .get(&format!("/api/collections/absences/records/{id}"))
        .await;
    assert_eq!(status, 404);

    let (status, _) = edna
        .get(&format!("/api/collections/absences/records/{id}"))
        .await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn a_create_rule_refuses_outright() {
    let s = Server::start().await;
    s.seed_school().await;

    // Creating is different: there is nothing to hide the existence of, so a
    // failed create rule is a plain 403.
    let (status, body) = s
        .anon()
        .post(
            "/api/collections/absences/records",
            &json!({
                "class": "class4a0000000",
                "user": "lisasimpson00",
                "date": "2026-09-20T00:00:00Z"
            }),
        )
        .await;
    assert_eq!(status, 403, "{body}");

    // And nothing was written on the way to refusing.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, page) = edna.get("/api/collections/absences/records").await;
    assert_eq!(page["totalItems"], 3, "a rolled-back insert leaked: {page}");
}

/// A collection only its author may change.
///
/// Made here rather than borrowed from the example application: these tests
/// are about what an owner-scoped rule does, and tying them to somebody
/// else's schema means they break when that schema changes for unrelated
/// reasons — which is exactly what happened when chat moved into the server.
async fn notes(s: &Server) {
    let (status, body) = s
        .admin()
        .post(
            "/api/collections",
            &json!({
                "name": "notes",
                "schema": [
                    { "name": "author", "type": "relation", "relation": "users" },
                    { "name": "content", "type": "text", "required": true }
                ],
                "rules": {
                    "list": "@request.auth.id != null",
                    "view": "@request.auth.id != null",
                    "create": "@request.auth.id != null",
                    "update": "@request.auth.id = author",
                    "delete": "@request.auth.id = author"
                }
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
}

/// One note by Edna, and its path.
async fn ednas_note(s: &Server) -> String {
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, note) = edna
        .post(
            "/api/collections/notes/records",
            &json!({ "author": "ednakrabappel", "content": "Slips due Friday" }),
        )
        .await;
    assert_eq!(status, 201, "{note}");
    format!(
        "/api/collections/notes/records/{}",
        note["id"].as_str().unwrap()
    )
}

#[tokio::test]
async fn only_the_author_may_edit_a_message() {
    let s = Server::start().await;
    s.seed_school().await;
    notes(&s).await;
    let path = ednas_note(&s).await;

    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let (status, body) = lisa
        .patch(&path, &json!({ "content": "school is cancelled" }))
        .await;
    assert_eq!(status, 404, "{body}");
    assert_eq!(lisa.delete(&path).await, 404);

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna
        .patch(
            &path,
            &json!({ "content": "Permission slips are due Monday." }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["content"], "Permission slips are due Monday.");
}

#[tokio::test]
async fn an_update_rule_also_applies_to_the_result() {
    let s = Server::start().await;
    s.seed_school().await;
    notes(&s).await;
    let path = ednas_note(&s).await;

    // Reassigning authorship would move the row out of the set Edna is
    // allowed to touch, so it is refused and rolled back.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna
        .patch(&path, &json!({ "author": "lisasimpson00" }))
        .await;
    assert_eq!(status, 403, "{body}");

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, after) = edna.get(&path).await;
    assert_eq!(
        after["author"], "ednakrabappel",
        "the rollback failed: {after}"
    );
}

#[tokio::test]
async fn users_may_only_edit_themselves() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;

    let (status, body) = lisa
        .patch(
            "/api/collections/users/records/lisasimpson00",
            &json!({ "phone": "555-0113" }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["phone"], "555-0113");

    let (status, body) = lisa
        .patch(
            "/api/collections/users/records/bartsimpson00",
            &json!({ "phone": "555-0000" }),
        )
        .await;
    assert_eq!(status, 404, "{body}");
}

#[tokio::test]
async fn a_collection_with_no_rules_is_superuser_only() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;

    // Its own collection, not one borrowed from the example application.
    // medical, custodies and files have each stood here and each later
    // acquired rules for a reason that had nothing to do with this test —
    // which is how a test ends up asserting something about somebody else's
    // decision rather than about the thing it is named after.
    let (status, _) = s
        .admin()
        .post(
            "/api/collections",
            &json!({ "name": "ledger", "schema": [{ "name": "entry", "type": "text" }] }),
        )
        .await;
    assert_eq!(status, 201);

    let (status, body) = edna.get("/api/collections/ledger/records").await;
    assert_eq!(status, 403, "{body}");

    // Closed to everybody but an administrator, rather than closed to
    // everybody: an absent rule is "not yet decided", and somebody has to be
    // able to go and decide it.
    let (status, page) = s.admin().get("/api/collections/ledger/records").await;
    assert_eq!(status, 200, "{page}");
}

#[tokio::test]
async fn new_collections_are_locked_until_rules_are_set() {
    let s = Server::start().await;
    let admin = s.admin();

    let (status, _) = admin
        .post(
            "/api/collections",
            &json!({ "name": "notes", "schema": [{ "name": "body", "type": "text" }] }),
        )
        .await;
    assert_eq!(status, 201);

    let (status, body) = s.anon().get("/api/collections/notes/records").await;
    assert_eq!(
        status, 403,
        "a collection must not be public by default: {body}"
    );
}

#[tokio::test]
async fn schema_changes_need_a_superuser() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;

    let (status, _) = edna.get("/api/collections").await;
    assert_eq!(status, 403);

    let (status, _) = edna
        .post(
            "/api/collections",
            &json!({ "name": "grades", "schema": [] }),
        )
        .await;
    assert_eq!(status, 403);

    assert_eq!(edna.delete("/api/collections/absences").await, 403);

    // Importing defines rules, so it cannot be subject to them either.
    let (status, _) = edna
        .post("/api/import", &json!({ "collections": [] }))
        .await;
    assert_eq!(status, 403);
}

#[tokio::test]
async fn a_token_is_worthless_in_another_project() {
    let s = Server::start().await;
    s.seed_school().await;

    let other_token = s.install_superuser(Some("shelbyville")).await;

    // Each project signs with its own secret, so neither token verifies
    // against the other project.
    let crossed = s.admin_of("shelbyville", s.admin_token());
    let (status, _) = crossed.get("/api/collections").await;
    assert_eq!(status, 401);

    let (status, _) = s
        .admin_of("default", &other_token)
        .get("/api/collections")
        .await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn the_installer_closes_behind_itself() {
    let s = Server::start().await;

    // start() already installed one.
    let (status, body) = s
        .anon()
        .post(
            "/api/superusers/install",
            &json!({ "email": "usurper@springfield.k12.us", "password": "hunter2-but-longer" }),
        )
        .await;
    assert_eq!(status, 403, "{body}");
    assert!(
        body["message"].as_str().unwrap().contains("already exists"),
        "{body}"
    );
}

#[tokio::test]
async fn refresh_issues_a_new_token_for_the_same_record() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;

    let (status, body) = edna
        .post("/api/collections/users/auth-refresh", &json!({}))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["record"]["email"], EDNA);
    assert!(body["token"].as_str().is_some_and(|t| t.contains('.')));

    // A token minted for `users` cannot be refreshed as a superuser.
    let (status, _) = edna
        .post("/api/collections/_superusers/auth-refresh", &json!({}))
        .await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn superusers_authenticate_like_any_other_collection() {
    let s = Server::start().await;

    let (status, body) = s
        .anon()
        .post(
            "/api/collections/_superusers/auth-with-password",
            &json!({ "identity": ADMIN_EMAIL, "password": ADMIN_PASSWORD }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert!(body["record"].get("password_hash").is_none(), "{body}");
}
