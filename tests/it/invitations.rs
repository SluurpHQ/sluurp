//! Who may open an account.
//!
//! The setting lives on the app, so most of these tests are about a request
//! arriving on one hostname rather than another — which is the only thing that
//! tells the server which product's policy applies.

use crate::harness::{ADMIN_EMAIL, ADMIN_PASSWORD, Server, USER_PASSWORD};
use serde_json::{Value, json};
use sluurp::apps::App;
use sluurp::invites::Signups;

const EDNA: &str = "edna@springfield.k12.us";

/// A hostname per policy, so one server can answer for all three.
const OPEN: &str = "open.example.com";
const INVITE: &str = "invite.example.com";
const CLOSED: &str = "closed.example.com";

fn now() -> String {
    sluurp::sys::Sys::production().clock.now()
}

/// Register the three apps, all serving the same project.
async fn three_policies(s: &Server) {
    let control = s.control().await;
    for (name, host, signups) in [
        ("openschool", OPEN, Signups::Open),
        ("invitedschool", INVITE, Signups::Invite),
        ("closedschool", CLOSED, Signups::Closed),
    ] {
        control
            .put_app(App {
                name: name.into(),
                project: "default".into(),
                channel: "prod".into(),
                host: Some(host.into()),
                signups,
                created_at: now(),
            })
            .await
            .unwrap();
    }
}

/// An invitation into `users`, sent by Edna.
async fn invite(s: &Server, email: &str, fields: Value) -> Value {
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna
        .with_host(INVITE)
        .post(
            "/api/collections/users/invites",
            &json!({ "email": email, "fields": fields }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    body
}

#[tokio::test]
async fn an_app_that_has_not_decided_is_not_open() {
    let s = Server::start().await;
    s.seed_school().await;

    // No app claims this hostname, so there is no policy — and the default is
    // the careful one. An application that has not thought about sign-ups
    // should not be discovering from its logs that it was taking them.
    let (status, body) = s
        .anon()
        .post(
            "/api/collections/users/signup",
            &json!({ "email": "stranger@example.com", "password": "letmein12345" }),
        )
        .await;
    assert_eq!(status, 403, "{body}");
    assert!(
        body["message"]
            .as_str()
            .unwrap_or_default()
            .contains("invitation"),
        "{body}"
    );
}

#[tokio::test]
async fn an_open_app_takes_anybody() {
    let s = Server::start().await;
    s.seed_school().await;
    three_policies(&s).await;

    let (status, body) = s
        .anon()
        .with_host(OPEN)
        .post(
            "/api/collections/users/signup",
            &json!({
                "email": "ralph@springfield.k12.us",
                "password": "ralphwiggum1",
                "first_name": "Ralph",
                "org": "springfieldes",
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");

    // Signed in on the way out: an account that cannot be used until a second
    // request is a sign-up that can fail halfway.
    assert!(
        body["token"].as_str().is_some_and(|t| !t.is_empty()),
        "{body}"
    );
    assert_eq!(body["record"]["first_name"], "Ralph");
    assert!(
        body["record"].get("password").is_none(),
        "the hash came back: {body}"
    );
}

#[tokio::test]
async fn a_closed_app_takes_nobody_invitation_or_not() {
    let s = Server::start().await;
    s.seed_school().await;
    three_policies(&s).await;

    let invite = invite(&s, "ned@springfield.k12.us", json!({})).await;
    let id = invite["id"].as_str().unwrap();

    let (status, body) = s
        .anon()
        .with_host(CLOSED)
        .post(
            "/api/collections/users/signup",
            &json!({ "invite": id, "password": "flanders1234" }),
        )
        .await;
    // A live invitation is not a way in when the door is shut, which is the
    // point of having `closed` as well as `invite`.
    assert_eq!(status, 403, "{body}");
}

#[tokio::test]
async fn an_invitation_decides_what_the_account_is() {
    let s = Server::start().await;
    s.seed_school().await;
    three_policies(&s).await;

    let invite = invite(
        &s,
        "ned@springfield.k12.us",
        json!({ "org": "springfieldes", "roles": ["parent"], "first_name": "Ned" }),
    )
    .await;
    let id = invite["id"].as_str().unwrap().to_string();

    let (status, body) = s
        .anon()
        .with_host(INVITE)
        .post(
            "/api/collections/users/signup",
            &json!({
                "invite": id,
                "password": "flanders1234",
                // Asking to be a teacher. The invitation said parent.
                "roles": ["teacher"],
                "family_name": "Flanders",
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");

    // This is the line the whole arrangement exists for: the roles an account
    // gets are the ones it was offered, not the ones it asked for.
    assert_eq!(body["record"]["roles"], json!(["parent"]));
    assert_eq!(body["record"]["org"], "springfieldes");
    // What the invitation did not decide still comes from the person.
    assert_eq!(body["record"]["family_name"], "Flanders");
    assert_eq!(body["record"]["first_name"], "Ned");
}

#[tokio::test]
async fn an_invitation_is_good_once() {
    let s = Server::start().await;
    s.seed_school().await;
    three_policies(&s).await;

    let invite = invite(
        &s,
        "ned@springfield.k12.us",
        json!({ "org": "springfieldes" }),
    )
    .await;
    let id = invite["id"].as_str().unwrap().to_string();
    let body = json!({ "invite": id, "password": "flanders1234" });

    let (status, _) = s
        .anon()
        .with_host(INVITE)
        .post("/api/collections/users/signup", &body)
        .await;
    assert_eq!(status, 201);

    let (status, again) = s
        .anon()
        .with_host(INVITE)
        .post("/api/collections/users/signup", &body)
        .await;
    assert_eq!(status, 403, "{again}");
    assert!(
        again["message"]
            .as_str()
            .unwrap_or_default()
            .contains("already been used"),
        "{again}"
    );
}

#[tokio::test]
async fn an_invitation_cannot_be_used_under_another_name() {
    let s = Server::start().await;
    s.seed_school().await;
    three_policies(&s).await;

    let invite = invite(
        &s,
        "ned@springfield.k12.us",
        json!({ "org": "springfieldes" }),
    )
    .await;
    let id = invite["id"].as_str().unwrap().to_string();

    let (status, body) = s
        .anon()
        .with_host(INVITE)
        .post(
            "/api/collections/users/signup",
            &json!({
                "invite": id,
                "email": "someone.else@example.com",
                "password": "flanders1234",
            }),
        )
        .await;
    // Refused rather than quietly corrected: somebody typing their own
    // address into a colleague's link should be told, not signed up as the
    // colleague.
    assert_eq!(status, 403, "{body}");

    // And it is still good afterwards, because it was never spent.
    let (status, _) = s
        .anon()
        .with_host(INVITE)
        .post(
            "/api/collections/users/signup",
            &json!({ "invite": id, "password": "flanders1234" }),
        )
        .await;
    assert_eq!(status, 201);
}

#[tokio::test]
async fn an_expired_invitation_is_refused() {
    let s = Server::start().await;
    s.seed_school().await;
    three_policies(&s).await;

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, invite) = edna
        .with_host(INVITE)
        .post(
            "/api/collections/users/invites",
            &json!({
                "email": "ned@springfield.k12.us",
                "expires": "2020-01-01T00:00:00Z",
            }),
        )
        .await;
    assert_eq!(status, 201, "{invite}");

    let id = invite["id"].as_str().unwrap();
    let (status, body) = s
        .anon()
        .with_host(INVITE)
        .post(
            "/api/collections/users/signup",
            &json!({ "invite": id, "password": "flanders1234" }),
        )
        .await;
    assert_eq!(status, 403, "{body}");
    assert!(
        body["message"]
            .as_str()
            .unwrap_or_default()
            .contains("expired"),
        "{body}"
    );
}

#[tokio::test]
async fn the_link_is_readable_and_says_nothing_extra() {
    let s = Server::start().await;
    s.seed_school().await;
    three_policies(&s).await;

    let invite = invite(
        &s,
        "ned@springfield.k12.us",
        json!({ "org": "springfieldes", "roles": ["teacher"] }),
    )
    .await;
    let id = invite["id"].as_str().unwrap();

    // Whoever was sent this has no account yet, so requiring one would make
    // the invitation unopenable.
    let (status, body) = s.anon().get(&format!("/api/invites/{id}")).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["email"], "ned@springfield.k12.us");
    assert_eq!(body["usable"], true);

    // But a collected link should not tell anyone what an account here is
    // worth.
    assert!(body.get("fields").is_none(), "{body}");
    assert!(body.get("invited_by").is_none(), "{body}");
}

#[tokio::test]
async fn only_somebody_signed_in_may_invite_or_look() {
    let s = Server::start().await;
    s.seed_school().await;
    three_policies(&s).await;
    invite(&s, "ned@springfield.k12.us", json!({})).await;

    let (status, _) = s
        .anon()
        .with_host(INVITE)
        .post(
            "/api/collections/users/invites",
            &json!({ "email": "me@example.com", "fields": { "roles": ["teacher"] } }),
        )
        .await;
    assert_eq!(status, 401);

    // Listing them would otherwise hand out every live link at once.
    let (status, _) = s
        .anon()
        .with_host(INVITE)
        .get("/api/collections/users/invites")
        .await;
    assert_eq!(status, 401);

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, page) = edna
        .with_host(INVITE)
        .get("/api/collections/users/invites")
        .await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["items"].as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn an_invitation_cannot_promise_a_field_that_does_not_exist() {
    let s = Server::start().await;
    s.seed_school().await;
    three_policies(&s).await;

    let (status, body) = s
        .login("users", EDNA, USER_PASSWORD)
        .await
        .with_host(INVITE)
        .post(
            "/api/collections/users/invites",
            &json!({ "email": "ned@springfield.k12.us", "fields": { "salary": 1 } }),
        )
        .await;
    // Otherwise the mistake surfaces when somebody tries to accept it, and
    // the person holding the link is told about an error they did not make.
    assert_eq!(status, 400, "{body}");

    // And never a password: that would be an account somebody else knows the
    // password to.
    let (status, body) = s
        .login("users", EDNA, USER_PASSWORD)
        .await
        .with_host(INVITE)
        .post(
            "/api/collections/users/invites",
            &json!({ "email": "ned@springfield.k12.us", "fields": { "password": "hunter2" } }),
        )
        .await;
    assert_eq!(status, 400, "{body}");
}

#[tokio::test]
async fn a_revoked_invitation_stops_working() {
    let s = Server::start().await;
    s.seed_school().await;
    three_policies(&s).await;

    let invite = invite(&s, "ned@springfield.k12.us", json!({})).await;
    let id = invite["id"].as_str().unwrap().to_string();

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    assert_eq!(
        edna.with_host(INVITE)
            .delete(&format!("/api/collections/users/invites/{id}"))
            .await,
        204
    );

    let (status, _) = s
        .anon()
        .with_host(INVITE)
        .post(
            "/api/collections/users/signup",
            &json!({ "invite": id, "password": "flanders1234" }),
        )
        .await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn the_policy_can_be_changed_from_the_dashboard() {
    let s = Server::start().await;
    s.seed_school().await;
    three_policies(&s).await;

    let body = json!({ "email": "ralph@springfield.k12.us", "password": "ralphwiggum1", "org": "springfieldes" });

    let (status, _) = s
        .anon()
        .with_host(INVITE)
        .post("/api/collections/users/signup", &body)
        .await;
    assert_eq!(status, 403);

    let (status, app) = s
        .admin()
        .patch("/api/apps/invitedschool", &json!({ "signups": "open" }))
        .await;
    assert_eq!(status, 200, "{app}");
    assert_eq!(app["signups"], "open");

    let (status, created) = s
        .anon()
        .with_host(INVITE)
        .post("/api/collections/users/signup", &body)
        .await;
    // The host map is invalidated on the way out of the change, so the next
    // request sees it rather than waiting out the cache.
    assert_eq!(status, 201, "{created}");
}

#[tokio::test]
async fn only_an_administrator_changes_the_policy() {
    let s = Server::start().await;
    s.seed_school().await;
    three_policies(&s).await;

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, _) = edna
        .patch("/api/apps/invitedschool", &json!({ "signups": "open" }))
        .await;
    // Inviting one person is an ordinary staff task. Opening the doors is not.
    assert_eq!(status, 403);
}

#[tokio::test]
async fn a_collection_without_accounts_has_nothing_to_sign_up_to() {
    let s = Server::start().await;
    s.seed_school().await;
    three_policies(&s).await;

    let (status, body) = s
        .anon()
        .with_host(OPEN)
        .post(
            "/api/collections/classes/signup",
            &json!({ "email": "x@example.com", "password": "somethinglong" }),
        )
        .await;
    assert_eq!(status, 400, "{body}");
}

#[tokio::test]
async fn a_parent_is_invited_to_a_child_who_is_already_on_the_roll() {
    let s = Server::start().await;
    s.seed_school().await;
    three_policies(&s).await;

    // The secretariat fills in their half: who this is, what they will be,
    // and which child they are the parent of. Bart is already on the roll
    // with no way to sign in, which is the ordinary case for a pupil.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, invite) = edna
        .with_host(INVITE)
        .post(
            "/api/collections/users/invites",
            &json!({
                "email": "homer@springfield.k12.us",
                "fields": { "org": "springfieldes", "roles": ["parent"] },
                "collect": [
                    { "field": "first_name", "label": "Given name", "required": true },
                    { "field": "family_name", "required": true },
                    { "field": "phone", "required": false }
                ],
                "links": [{
                    "collection": "custodies",
                    "fields": { "role": "parent", "custodian": "@invited", "child": "bartsimpson00" }
                }]
            }),
        )
        .await;
    assert_eq!(status, 201, "{invite}");
    let id = invite["id"].as_str().unwrap().to_string();

    // The page the parent opens knows which boxes to draw, without the
    // application hard-coding a form per kind of invitation.
    let (_, shown) = s.anon().get(&format!("/api/invites/{id}")).await;
    assert_eq!(shown["collect"][0]["label"], "Given name");
    assert_eq!(shown["collect"][0]["required"], true);
    assert_eq!(shown["collect"][2]["required"], false);
    // But not what it is worth: the roles are the secretariat's half.
    assert!(shown.get("fields").is_none(), "{shown}");

    // Half a form gets a list of what is missing, not a half-made account.
    let (status, body) = s
        .anon()
        .with_host(INVITE)
        .post(
            "/api/collections/users/signup",
            &json!({ "invite": id, "password": "dohdohdoh123", "first_name": "Homer" }),
        )
        .await;
    assert_eq!(status, 400, "{body}");
    assert!(
        body["message"]
            .as_str()
            .unwrap_or_default()
            .contains("family_name"),
        "{body}"
    );

    let (status, created) = s
        .anon()
        .with_host(INVITE)
        .post(
            "/api/collections/users/signup",
            &json!({
                "invite": id,
                "password": "dohdohdoh123",
                "first_name": "Homer",
                "family_name": "Simpson",
            }),
        )
        .await;
    assert_eq!(status, 201, "{created}");
    assert_eq!(created["record"]["roles"], json!(["parent"]));
    let homer = created["record"]["id"].as_str().unwrap().to_string();

    // And the custody exists, which is the step that otherwise gets
    // forgotten: an account with no child attached looks like a working
    // sign-up right up until somebody looks for the register.
    let (_, page) = s
        .admin()
        .get(&format!(
            "/api/collections/custodies/records?filter=custodian%20%3D%20%22{homer}%22"
        ))
        .await;
    assert_eq!(page["totalItems"], 1, "{page}");
    assert_eq!(page["items"][0]["child"], "bartsimpson00");
    assert_eq!(page["items"][0]["role"], "parent");
}

#[tokio::test]
async fn an_invitation_cannot_ask_for_a_field_that_does_not_exist() {
    let s = Server::start().await;
    s.seed_school().await;
    three_policies(&s).await;

    let (status, body) = s
        .login("users", EDNA, USER_PASSWORD)
        .await
        .with_host(INVITE)
        .post(
            "/api/collections/users/invites",
            &json!({
                "email": "ned@springfield.k12.us",
                "collect": [{ "field": "favourite_colour", "required": true }],
            }),
        )
        .await;
    assert_eq!(status, 400, "{body}");
}

/// An invitation may not ask the person accepting it to fill in a field with
/// a write rule.
///
/// The accepting write runs as the server, because the account does not exist
/// yet to pass a rule of its own. So a box on the sign-up page is a way to
/// set a field nobody was ever allowed to set — answered by the one person
/// the rule was most likely written about.
#[tokio::test]
async fn an_invitation_cannot_ask_for_a_field_with_a_write_rule() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.login("_superusers", ADMIN_EMAIL, ADMIN_PASSWORD).await;

    let (status, body) = admin
        .patch(
            "/api/collections/users",
            &json!({
                "schema": [
                    { "name": "first_name", "type": "text" },
                    { "name": "family_name", "type": "text" },
                    { "name": "org", "type": "relation", "relation": "orgs", "required": true,
                      "cascade_delete": true },
                    { "name": "staff", "type": "bool",
                      "writable": "@request.auth.superuser = true" },
                ],
            }),
        )
        .await;
    assert_eq!(status, 200, "{body}");

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna
        .post(
            "/api/collections/users/invites",
            &json!({
                "email": "newcomer@springfield.k12.us",
                "collect": [{ "field": "staff", "label": "Are you staff?" }],
            }),
        )
        .await;
    assert_eq!(status, 400, "{body}");
    assert!(
        body["message"].as_str().unwrap().contains("staff"),
        "{body}"
    );

    // `roles` is the same case, since it carries a write rule of its own.
    let (status, body) = edna
        .post(
            "/api/collections/users/invites",
            &json!({
                "email": "newcomer@springfield.k12.us",
                "collect": [{ "field": "roles" }],
            }),
        )
        .await;
    assert_eq!(status, 400, "{body}");

    // A field without one is still fair to ask.
    let (status, body) = edna
        .post(
            "/api/collections/users/invites",
            &json!({
                "email": "newcomer@springfield.k12.us",
                "collect": [{ "field": "first_name", "required": true }],
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
}

/// The escalation an invitation would otherwise be: an ordinary account
/// inviting an administrator and accepting the invitation itself.
///
/// The rule that decides it is the one already written on the field. Whoever
/// may set `roles` directly may grant them here — which for the school model is
/// its staff, because the school model says so in `carried`.
#[tokio::test]
async fn only_somebody_who_may_set_roles_may_grant_them() {
    let s = Server::start().await;
    s.seed_school().await;

    // A parent holds a role and is not staff. Delegating is not the test;
    // granting is.
    let marge = s
        .login("users", "marge@springfield.k12.us", USER_PASSWORD)
        .await;
    let (status, body) = marge
        .post(
            "/api/collections/users/invites",
            &json!({
                "email": "stranger@springfield.k12.us",
                "fields": { "org": "springfieldes", "roles": ["admin"] },
            }),
        )
        .await;
    assert_eq!(status, 403, "{body}");
    assert!(
        body["message"].as_str().unwrap().contains("roles"),
        "{body}"
    );

    // She may still invite somebody — what she cannot do is decide what they
    // will be.
    let (status, body) = marge
        .post(
            "/api/collections/users/invites",
            &json!({
                "email": "stranger@springfield.k12.us",
                "fields": { "org": "springfieldes" },
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");

    // A teacher is staff, so granting is hers — including a role she does not
    // hold, which is the ordinary case and the reason "only what you hold"
    // is the wrong rule.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna
        .post(
            "/api/collections/users/invites",
            &json!({
                "email": "newparent@springfield.k12.us",
                "fields": { "org": "springfieldes", "roles": ["parent"] },
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
}

/// A project that has said nothing has not said "anyone may".
#[tokio::test]
async fn granting_roles_is_superuser_only_until_a_project_says_otherwise() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.login("_superusers", ADMIN_EMAIL, ADMIN_PASSWORD).await;

    // Take the rule away, leaving the default.
    let (status, body) = admin
        .patch("/api/collections/users", &json!({ "carried": {} }))
        .await;
    assert_eq!(status, 200, "{body}");

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna
        .post(
            "/api/collections/users/invites",
            &json!({
                "email": "newparent@springfield.k12.us",
                "fields": { "org": "springfieldes", "roles": ["parent"] },
            }),
        )
        .await;
    assert_eq!(status, 403, "{body}");

    // And an administrator still may, which is what the default says.
    let (status, body) = admin
        .post(
            "/api/collections/users/invites",
            &json!({
                "email": "newparent@springfield.k12.us",
                "fields": { "org": "springfieldes", "roles": ["parent"] },
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
}

/// The same rule governs writing the column directly, which is what keeps the
/// invitation path from being a way around it.
#[tokio::test]
async fn the_rule_that_governs_granting_governs_setting() {
    let s = Server::start().await;
    s.seed_school().await;

    let (_, users) = s
        .login("_superusers", ADMIN_EMAIL, ADMIN_PASSWORD)
        .await
        .get("/api/collections/users/records")
        .await;
    let bart = users["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["email"] == "bart@springfield.k12.us")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    // The school model lets its staff set roles, so a teacher may — directly.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna
        .patch(
            &format!("/api/collections/users/records/{bart}"),
            &json!({ "roles": ["pupil", "librarian"] }),
        )
        .await;
    // The school model lets staff edit anybody in their school, and the roles
    // field rule lets staff set roles, so both rules agree and she may.
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["roles"], json!(["pupil", "librarian"]), "{body}");

    // Her own row too, for the same reason.
    let own = users["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["email"] == EDNA)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, body) = edna
        .patch(
            &format!("/api/collections/users/records/{own}"),
            &json!({ "roles": ["teacher", "librarian"] }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["roles"], json!(["teacher", "librarian"]), "{body}");

    // A pupil may edit her own row and may not touch her roles.
    let lisa = s
        .login("users", "lisa@springfield.k12.us", USER_PASSWORD)
        .await;
    let lisa_id = users["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["email"] == "lisa@springfield.k12.us")
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (status, body) = lisa
        .patch(
            &format!("/api/collections/users/records/{lisa_id}"),
            &json!({ "roles": ["teacher"] }),
        )
        .await;
    assert_eq!(status, 403, "{body}");
}
