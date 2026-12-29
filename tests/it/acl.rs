//! Asking "may I?" before trying, and getting the same answer.
//!
//! Every assertion here is paired with the thing it predicts: a verdict that
//! says allow is followed by the request succeeding, one that says deny by
//! the request failing. That pairing is the whole point — a permissions
//! endpoint that can disagree with enforcement is worse than none, because a
//! screen built on it is wrong in the direction of offering things.

use crate::harness::{ADMIN_EMAIL, ADMIN_PASSWORD, Server, USER_PASSWORD};
use serde_json::json;

const EDNA: &str = "edna@springfield.k12.us";
const LISA: &str = "lisa@springfield.k12.us";

/// `@request.auth.id != null` and `@request.auth.staff = true` mention no
/// column, so who is asking settles them outright.
#[tokio::test]
async fn a_rule_about_the_caller_alone_is_answered_outright() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;

    let (status, body) = edna.get("/api/acl").await;
    assert_eq!(status, 200, "{body}");
    let acl = &body["collections"];

    assert_eq!(acl["orgs"]["list"], "allow", "{acl}");
    // Staff, so the confidential collections are hers in full.
    assert_eq!(acl["custodies"]["view"], "allow", "{acl}");
    // And no rule at all means nobody but a superuser.
    assert_eq!(acl["orgs"]["create"], "deny", "{acl}");

    // What it predicted, actually attempted.
    let (status, _) = edna.get("/api/collections/orgs/records").await;
    assert_eq!(status, 200);
    let (status, _) = edna.get("/api/collections/custodies/records").await;
    assert_eq!(status, 200);
    let (status, _) = edna
        .post(
            "/api/collections/orgs/records",
            &json!({ "name": "Shelbyville" }),
        )
        .await;
    assert_eq!(status, 403);
}

/// The same rules, a different person: a pupil is not staff.
#[tokio::test]
async fn the_answer_is_about_who_is_asking() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;

    let (_, body) = lisa.get("/api/acl").await;
    let acl = &body["collections"];

    assert_eq!(acl["orgs"]["list"], "allow", "{acl}");
    // `@request.auth.staff = true` is false for her: of custodies she sees
    // her own, a question about rows; and a collection where nothing at all
    // is possible is not even named.
    assert_eq!(acl["custodies"]["list"], "conditional", "{acl}");
    assert!(acl.get("medical").is_none(), "{acl}");

    // Deny on a list is not a refusal — Sluurp filters rather than slams the
    // door, so what she gets is an empty page. Which is why a screen wants
    // the verdict: an empty page and a forbidden one look identical to her,
    // and only one of them is worth drawing a table for.
    let (status, page) = lisa.get("/api/collections/medical/records").await;
    assert_eq!(status, 200);
    assert_eq!(page["items"].as_array().map(|i| i.len()), Some(0), "{page}");
}

/// A rule still mentioning a column after compilation is a question about
/// rows, and the honest answer is that it depends.
#[tokio::test]
async fn a_rule_about_the_record_is_conditional() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;

    let (_, body) = edna.get("/api/acl").await;
    let acl = &body["collections"];

    // She may edit a user — hers. Which one is a property of the row.
    assert_eq!(acl["users"]["update"], "conditional", "{acl}");
    assert_eq!(acl["files"]["list"], "conditional", "{acl}");

    // Conditional means some, so both outcomes are real. Shown by a pupil:
    // staff may edit anybody in their own school, which is also a condition
    // on the row, but one whose other outcome needs a second school.
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let (_, everyone) = lisa.get("/api/collections/users/records").await;
    let id_of = |wanted: bool| {
        everyone["items"]
            .as_array()
            .unwrap()
            .iter()
            .find(|u| (u["email"] == LISA) == wanted)
            .expect("a row")["id"]
            .as_str()
            .unwrap()
            .to_string()
    };
    let (own, other) = (id_of(true), id_of(false));

    let (status, body) = lisa
        .patch(
            &format!("/api/collections/users/records/{own}"),
            &json!({ "first_name": "Lisa" }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (status, _) = lisa
        .patch(
            &format!("/api/collections/users/records/{other}"),
            &json!({ "first_name": "Nope" }),
        )
        .await;
    assert_eq!(status, 404, "a rule hides rather than refuses");
}

/// Nobody has to sign in to find out what signing in is for.
#[tokio::test]
async fn an_anonymous_caller_gets_the_public_surface() {
    let s = Server::start().await;
    s.seed_school().await;

    let (status, body) = s.anon().get("/api/acl").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["auth"]["id"], json!(null), "{body}");
    let acl = &body["collections"];

    // A rule naming the caller alone is settled for them, and the answer is
    // no: `@request.auth.id != null` is false when there is no caller.
    assert!(acl.get("orgs").is_none(), "{acl}");
    assert!(acl.get("medical").is_none(), "{acl}");

    // But `created_by = @request.auth.id` is not settled — it became
    // `created_by IS NULL`, which is a question about rows. Conditional is
    // the honest answer even though nothing will ever satisfy it, because
    // the only thing that could say otherwise is the data.
    assert_eq!(acl["files"]["list"], "conditional", "{acl}");
    let (_, page) = s.anon().get("/api/collections/files/records").await;
    assert_eq!(page["items"].as_array().map(|i| i.len()), Some(0), "{page}");
}

/// A superuser is not subject to rules, and the answer says so rather than
/// reporting whatever the rules happen to be.
#[tokio::test]
async fn a_superuser_may_do_everything() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.login("_superusers", ADMIN_EMAIL, ADMIN_PASSWORD).await;

    let (_, body) = admin.get("/api/acl").await;
    let acl = &body["collections"];
    assert_eq!(body["auth"]["superuser"], true, "{body}");
    for collection in ["orgs", "users", "files", "medical"] {
        for action in ["list", "view", "create", "update", "delete"] {
            assert_eq!(acl[collection][action], "allow", "{collection}.{action}");
        }
    }
}

/// Roles are a grant, and a grant the applicant can write is not one.
#[tokio::test]
async fn nobody_promotes_themselves() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;

    let (_, me) = lisa.get("/api/collections/users/records").await;
    let own = me["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["email"] == LISA)
        .expect("her own row")["id"]
        .as_str()
        .unwrap()
        .to_string();

    // Her own row, which she is otherwise allowed to edit.
    let (status, body) = lisa
        .patch(
            &format!("/api/collections/users/records/{own}"),
            &json!({ "roles": ["admin"] }),
        )
        .await;
    assert_eq!(status, 403, "{body}");

    let (_, after) = lisa
        .get(&format!("/api/collections/users/records/{own}"))
        .await;
    assert_ne!(after["roles"], json!(["admin"]), "{after}");
}

/// A role rule, end to end: the same collection, the same request, two
/// people, two answers — and the answer arrives as a filter rather than as a
/// refusal, so nobody can ask for more than theirs.
#[tokio::test]
async fn a_role_decides_what_comes_back() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.login("_superusers", ADMIN_EMAIL, ADMIN_PASSWORD).await;

    let (status, body) = admin
        .post(
            "/api/collections",
            &json!({
                "name": "staffroom",
                "schema": [{ "name": "note", "type": "text" }],
                "rules": {
                    "list": "@request.auth.roles ~ \"teacher\"",
                    "view": "@request.auth.roles ~ \"teacher\"",
                    "create": "@request.auth.roles ~ \"teacher\"",
                },
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    let (_, body) = admin
        .post(
            "/api/collections/staffroom/records",
            &json!({ "note": "the coffee machine is broken again" }),
        )
        .await;
    assert!(body["id"].is_string(), "{body}");

    // Edna's seeded role.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, acl) = edna.get("/api/acl").await;
    assert_eq!(acl["collections"]["staffroom"]["list"], "allow", "{acl}");
    let (_, page) = edna.get("/api/collections/staffroom/records").await;
    assert_eq!(page["items"].as_array().map(|i| i.len()), Some(1), "{page}");

    // A pupil has no roles at all, so the rule is settled against her before
    // a row is looked at — and the collection is not even named to her.
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let (_, acl) = lisa.get("/api/acl").await;
    assert!(acl["collections"].get("staffroom").is_none(), "{acl}");
    let (_, page) = lisa.get("/api/collections/staffroom/records").await;
    assert_eq!(page["items"].as_array().map(|i| i.len()), Some(0), "{page}");
    let (status, _) = lisa
        .post(
            "/api/collections/staffroom/records",
            &json!({ "note": "hi" }),
        )
        .await;
    assert_eq!(status, 403);
}

/// The census behind the roles editor: what this project already calls
/// people, so granting an existing role is a click and inventing one is a
/// deliberate act of typing.
#[tokio::test]
async fn the_roles_in_use_are_countable() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.login("_superusers", ADMIN_EMAIL, ADMIN_PASSWORD).await;

    let (status, body) = admin.get("/api/roles").await;
    assert_eq!(status, 200, "{body}");
    let items = body["items"].as_array().unwrap();
    let held = |name: &str| {
        items
            .iter()
            .find(|r| r["name"] == name)
            .and_then(|r| r["heldBy"].as_u64())
    };
    assert_eq!(held("teacher"), Some(2), "{body}");
    assert_eq!(held("pupil"), Some(3), "{body}");
    assert_eq!(held("parent"), Some(1), "{body}");
    // Only what somebody holds. There is no register of roles to be out of
    // step with the rules, so an unheld name simply is not one.
    assert_eq!(held("caretaker"), None, "{body}");

    // Granting one moves the count, which is the whole use of the list.
    let (_, users) = admin.get("/api/collections/users/records").await;
    let someone = users["items"][0]["id"].as_str().unwrap().to_string();
    let (status, body) = admin
        .patch(
            &format!("/api/collections/users/records/{someone}"),
            &json!({ "roles": ["caretaker"] }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (_, body) = admin.get("/api/roles").await;
    assert!(
        body["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["name"] == "caretaker" && r["heldBy"] == 1),
        "{body}"
    );

    // A census of the people in this project is not an ordinary caller's
    // business.
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let (status, _) = lisa.get("/api/roles").await;
    assert_eq!(status, 403);
}

/// The school's own colours are its administrators' to set: a teacher with
/// the admin role may, another teacher may not, and neither may touch what
/// belongs to whoever runs the server.
#[tokio::test]
async fn an_administrator_sets_the_schools_colours() {
    let s = Server::start().await;
    s.seed_school().await;
    let (_, orgs) = s.admin().get("/api/collections/orgs/records").await;
    let school = orgs["items"][0]["id"].as_str().unwrap().to_string();
    let path = format!("/api/collections/orgs/records/{school}");

    let edna = s
        .login("users", "edna@springfield.k12.us", USER_PASSWORD)
        .await;
    let (status, set) = edna
        .patch(
            &path,
            &json!({ "palette": "[\"#112233\",\"#445566\",\"#778899\"]" }),
        )
        .await;
    assert_eq!(status, 200, "an administrator sets them: {set}");
    assert!(set["palette"].as_str().unwrap().contains("#112233"));

    let hoover = s
        .login("users", "hoover@springfield.k12.us", USER_PASSWORD)
        .await;
    let (status, refused) = hoover.patch(&path, &json!({ "palette": "[]" })).await;
    assert!(
        status == 403 || status == 404,
        "a teacher who is not an administrator may not: {status} {refused}"
    );

    // The name and the allowance stay with whoever runs the server.
    let (status, kept) = edna
        .patch(&path, &json!({ "name": "Someone else's school" }))
        .await;
    assert!(
        status == 403 || kept["name"] != "Someone else's school",
        "{status} {kept}"
    );
}
