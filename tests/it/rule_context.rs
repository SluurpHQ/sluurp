//! Rules that read the caller's own record.
//!
//! Four things about a caller come out of the token and cost nothing: their
//! id, their collection, their address, and whether they are a superuser.
//! Everything else — a `staff` flag, an organisation, a tier — is a row, and
//! "only staff may read this" is the rule people reach for first.
//!
//! What is worth testing is the shape of the trade: the row is fetched when a
//! rule asks for it and not otherwise, an anonymous caller has no row and is
//! simply refused, and a field that does not exist does not become a way to
//! reach into the table.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;

const EDNA: &str = "edna@springfield.k12.us";
const MARGE: &str = "marge@springfield.k12.us";
const BART: &str = "bart@springfield.k12.us";

#[tokio::test]
async fn a_rule_can_read_a_flag_on_the_caller() {
    let s = Server::start().await;
    s.seed_school().await;

    // Edna teaches, so she is staff and may read medical notes.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, page) = edna.get("/api/collections/medical/records").await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["totalItems"], 2, "{page}");

    // Marge is a guardian. She could read every child's notes when the rule
    // was "anyone signed in", which is the thing this fixes.
    let marge = s.login("users", MARGE, USER_PASSWORD).await;
    let (status, page) = marge.get("/api/collections/medical/records").await;
    // A list rule filters rather than refuses, so this is an empty page.
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["totalItems"], 0, "{page}");

    // And so is a pupil, including about themselves: the rule is about who
    // is asking, not about whose row it is.
    let bart = s.login("users", BART, USER_PASSWORD).await;
    let (_, page) = bart.get("/api/collections/medical/records").await;
    assert_eq!(page["totalItems"], 0, "{page}");
}

/// A rule reads a field of a record the caller points at: their school's, through `org`.
#[tokio::test]
async fn a_rule_reads_through_the_callers_relation() {
    let s = Server::start().await;
    s.seed_school().await;
    let rule = |name: &str| format!(r#"@request.auth.org.name = "{name}""#);
    let edna = s.login("users", EDNA, USER_PASSWORD).await;

    s.admin().patch("/api/collections/medical", &json!({ "rules": { "list": rule("Springfield Elementary") } })).await;
    let (_, page) = edna.get("/api/collections/medical/records").await;
    assert_eq!(page["totalItems"], 2, "{page}");

    s.admin().patch("/api/collections/medical", &json!({ "rules": { "list": rule("Shelbyville Elementary") } })).await;
    let (_, page) = edna.get("/api/collections/medical/records").await;
    assert_eq!(page["totalItems"], 0, "{page}");
}

#[tokio::test]
async fn an_anonymous_caller_has_no_record_to_read() {
    let s = Server::start().await;
    s.seed_school().await;

    // No row, so `@request.auth.staff` is NULL and the rule is false —
    // rather than an error, which would tell an anonymous caller that the
    // rule mentions a field at all.
    let (status, page) = s.anon().get("/api/collections/medical/records").await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["totalItems"], 0, "{page}");
}

#[tokio::test]
async fn a_single_record_is_hidden_the_same_way() {
    let s = Server::start().await;
    s.seed_school().await;

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, page) = edna.get("/api/collections/medical/records").await;
    let id = page["items"][0]["id"].as_str().unwrap().to_string();

    let marge = s.login("users", MARGE, USER_PASSWORD).await;
    let (status, _) = marge
        .get(&format!("/api/collections/medical/records/{id}"))
        .await;
    // 404, not 403: a rule must not confirm that a record exists.
    assert_eq!(status, 404);

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, _) = edna
        .get(&format!("/api/collections/medical/records/{id}"))
        .await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn a_rule_may_compare_a_column_against_the_callers_own_field() {
    let s = Server::start().await;
    s.seed_school().await;

    // "Only people in the same organisation", which is the other rule
    // everybody wants and which needs a field the token does not carry.
    let (status, body) = s
        .admin()
        .post(
            "/api/collections",
            &json!({
                "name": "bulletins",
                "schema": [
                    { "name": "org", "type": "relation", "relation": "orgs" },
                    { "name": "body", "type": "text", "required": true }
                ],
                "rules": {
                    "list": "org = @request.auth.org",
                    "view": "org = @request.auth.org",
                    "create": "@request.auth.staff = true"
                }
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, made) = edna
        .post(
            "/api/collections/bulletins/records",
            &json!({ "org": "springfieldes", "body": "Sports day is Friday" }),
        )
        .await;
    assert_eq!(status, 201, "{made}");

    // Marge is in the same organisation, so she sees it — even though she is
    // not staff and could not have written it.
    let marge = s.login("users", MARGE, USER_PASSWORD).await;
    let (_, page) = marge.get("/api/collections/bulletins/records").await;
    assert_eq!(page["totalItems"], 1, "{page}");

    let marge = s.login("users", MARGE, USER_PASSWORD).await;
    let (status, _) = marge
        .post(
            "/api/collections/bulletins/records",
            &json!({ "org": "springfieldes", "body": "not mine to write" }),
        )
        .await;
    assert_eq!(status, 403);
}

#[tokio::test]
async fn a_rule_asking_for_a_field_that_does_not_exist_is_simply_false() {
    let s = Server::start().await;
    s.seed_school().await;

    let (status, body) = s
        .admin()
        .post(
            "/api/collections",
            &json!({
                "name": "vault",
                "schema": [{ "name": "body", "type": "text", "required": true }],
                // `clearance` is not a column on `users`. A rule naming one
                // must not become a way to ask the table about arbitrary
                // names, and must not error either — an error would leak
                // that the field is missing.
                "rules": { "list": "@request.auth.clearance = 5" }
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, page) = edna.get("/api/collections/vault/records").await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["totalItems"], 0, "{page}");
}

#[tokio::test]
async fn a_field_name_cannot_break_out_into_the_sql_around_it() {
    let s = Server::start().await;
    s.seed_school().await;

    // The rule's text reaches the code that builds the lookup, so the field
    // name is the one place an injection could hide.
    let (status, body) = s
        .admin()
        .post(
            "/api/collections",
            &json!({
                "name": "sneaky",
                "schema": [{ "name": "body", "type": "text", "required": true }],
                "rules": { "list": "@request.auth.id_from_users__ = 1" }
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, page) = edna.get("/api/collections/sneaky/records").await;
    // No error, no leak, no rows: an unknown name resolves to NULL.
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["totalItems"], 0, "{page}");
}

#[tokio::test]
async fn a_rule_that_stays_within_the_token_reads_nothing_extra() {
    let s = Server::start().await;
    s.seed_school().await;

    // `absences.list` is `@request.auth.id != null`, which the token
    // answers; `medical.list` reads a column on the caller. Counting storage
    // operations is how this stays honest: the lazy fetch is only worth
    // having if it costs nothing extra.
    //
    // One client, warmed first, because the caches an authenticated request
    // touches on its way in are not what is being measured.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    edna.get("/api/collections/absences/records").await;
    edna.get("/api/collections/medical/records").await;

    let before = s.store_ops("default").await;
    edna.get("/api/collections/absences/records").await;
    let plain = s.store_ops("default").await - before;

    let before = s.store_ops("default").await;
    edna.get("/api/collections/medical/records").await;
    let fetching = s.store_ops("default").await - before;

    // The same: the extra read happens on the connection already open,
    // inside the same call, rather than as a second trip through the pool.
    assert_eq!(
        plain, fetching,
        "plain {plain}, fetching {fetching}: the lazy fetch cost an extra operation"
    );
}
