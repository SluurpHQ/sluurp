//! Acceptance test: provision the school model's data model on Sluurp and drive the
//! workflows the real app performs.
//!
//! This is the stand-in for a synthetic fixture. A schema that came from a
//! working application exercises relations, composite uniqueness and cascade
//! deletes in combinations that hand-written tests tend to miss.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;

#[tokio::test]
async fn imports_the_whole_school() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    let report = s.seed_school().await;

    let created = report["collectionsCreated"].as_array().unwrap();
    // Nine, not the thirteen this started with: chat and mail became
    // conversations, which the server owns and which are not collections at
    // all; `lessons` was added because the original hard-coded its timetable
    // in a component; and `drafts` because a conversation only holds what
    // was sent. Then seven for the chat's own state — reactions, pins, a
    // room's look, the GIF key, mutes, the assistant's turns and drafts —
    // each small, and each a row per person or per room. Then fifteen for
    // school life: grades, forms and their answers, trips, optionals and
    // enrolments, newsletters, nudges, notices, slots, events, submissions,
    // albums and their photos, and councils. And two for the study room:
    // what is said in it, and what it learns about each pupil.
    assert_eq!(
        created.len(),
        33,
        "expected 33 collections, got {created:?}"
    );
    assert_eq!(report["conversationsCreated"], 4);

    assert_eq!(report["recordsInserted"]["orgs"], 1);
    assert_eq!(report["recordsInserted"]["users"], 6);
    assert_eq!(report["recordsInserted"]["absences"], 3);
    assert_eq!(report["recordsInserted"]["custodies"], 2);

    let (status, collections) = s.admin().get("/api/collections").await;
    assert_eq!(status, 200);
    let names: Vec<&str> = collections["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"absences"));
    assert!(names.contains(&"custodies"));
}

#[tokio::test]
async fn absence_register_is_unique_per_pupil_per_day() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s
        .login("users", "edna@springfield.k12.us", USER_PASSWORD)
        .await;

    // The original schema's `absences_uk` index: one row per class+pupil+date.
    let duplicate = json!({
        "class": "class4a0000000",
        "user": "bartsimpson00",
        "date": "2026-09-14T00:00:00Z",
        "first_half": true,
        "second_half": false
    });
    let (status, body) = edna
        .post("/api/collections/absences/records", &duplicate)
        .await;
    assert_eq!(status, 409, "expected a conflict, got {status}: {body}");

    // A different day for the same pupil is fine.
    let next_day = json!({
        "class": "class4a0000000",
        "user": "bartsimpson00",
        "date": "2026-09-15T00:00:00Z",
        "first_half": true,
        "second_half": true
    });
    let (status, body) = edna
        .post("/api/collections/absences/records", &next_day)
        .await;
    assert_eq!(status, 201, "{body}");
}

#[tokio::test]
async fn daily_register_query_for_one_class() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s
        .login("users", "edna@springfield.k12.us", USER_PASSWORD)
        .await;

    // What the teacher's register screen asks for.
    let (status, page) = edna
        .get("/api/collections/absences/records?filter=class%20%3D%20%22class4a0000000%22%20%26%26%20date%20%3D%20%222026-09-14T00%3A00%3A00Z%22&sort=created_at")
        .await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["totalItems"], 2, "{page}");

    // Morning-only absences, i.e. pupils who came back after lunch.
    let (status, page) = edna
        .get("/api/collections/absences/records?filter=first_half%20%3D%20true%20%26%26%20second_half%20%3D%20false")
        .await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["totalItems"], 1, "{page}");
    assert_eq!(page["items"][0]["comments"], "Dentist");

    // Booleans survive the round trip as booleans, not as 0/1.
    assert_eq!(page["items"][0]["first_half"], json!(true));
    assert_eq!(page["items"][0]["second_half"], json!(false));
}

#[tokio::test]
async fn relations_must_point_at_something_real() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s
        .login("users", "edna@springfield.k12.us", USER_PASSWORD)
        .await;

    let orphan = json!({
        "class": "class4a0000000",
        "user": "nosuchpupil00",
        "date": "2026-09-16T00:00:00Z"
    });
    let (status, body) = edna
        .post("/api/collections/absences/records", &orphan)
        .await;
    assert_eq!(status, 400, "{body}");
    assert!(
        body["message"].as_str().unwrap().contains("does not exist"),
        "{body}"
    );

    // An optional link left blank, as a form sends it ("") is no link, not a link to nothing.
    let admin = s.admin();
    let (status, body) = admin
        .post("/api/collections", &json!({ "name": "notes", "schema": [{ "name": "about", "type": "relation", "relation": "users" }] }))
        .await;
    assert!(status == 200 || status == 201, "{body}");
    let (status, body) = admin.post("/api/collections/notes/records", &json!({ "about": "" })).await;
    assert!(status == 200 || status == 201, "{body}");
}

#[tokio::test]
async fn a_trash_lists_what_one_deleted_and_puts_it_back() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();
    let (_, made) = admin
        .post("/api/collections", &json!({ "name": "notes", "schema": [{ "name": "text", "type": "text" }], "rules": { "list": "", "view": "", "create": "", "delete": "" } }))
        .await;
    assert!(made["name"] == "notes", "{made}");
    let edna = s.login("users", "edna@springfield.k12.us", USER_PASSWORD).await;
    let lisa = s.login("users", "lisa@springfield.k12.us", USER_PASSWORD).await;
    let (_, note) = edna.post("/api/collections/notes/records", &json!({ "text": "fire drill" })).await;
    let id = note["id"].as_str().unwrap().to_string();
    let status = edna.delete(&format!("/api/collections/notes/records/{id}")).await;
    assert!(status == 200 || status == 204);

    // In her trash, as it was; not in somebody else's.
    let (status, trash) = edna.get("/api/bin?collection=notes").await;
    assert_eq!(status, 200, "{trash}");
    assert_eq!(trash["items"][0]["record"], id.as_str());
    assert_eq!(trash["items"][0]["row"]["text"], "fire drill");
    let (_, other) = lisa.get("/api/bin?collection=notes").await;
    assert_eq!(other["items"].as_array().map(Vec::len), Some(0), "{other}");

    // Put back, and gone from the trash.
    let bin = trash["items"][0]["id"].as_str().unwrap();
    let (status, _) = edna.post(&format!("/api/bin/{bin}/restore"), &json!({})).await;
    assert_eq!(status, 200);
    let (_, after) = edna.get("/api/bin?collection=notes").await;
    assert_eq!(after["items"].as_array().map(Vec::len), Some(0), "{after}");
}

#[tokio::test]
async fn removing_a_pupil_clears_their_register_entries() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    let (_, before) = admin.get("/api/collections/absences/records").await;
    assert_eq!(before["totalItems"], 3);

    // absences.user and custodies.child both cascade.
    assert_eq!(
        admin
            .delete("/api/collections/users/records/bartsimpson00")
            .await,
        200
    );

    let (_, after) = admin.get("/api/collections/absences/records").await;
    assert_eq!(
        after["totalItems"], 2,
        "Bart's absence should be gone: {after}"
    );

    let (_, custodies) = admin.get("/api/collections/custodies/records").await;
    assert_eq!(custodies["totalItems"], 1, "{custodies}");
}

#[tokio::test]
async fn class_and_teacher_reference_each_other() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    // classes.responsible is seeded null because users do not exist yet at
    // import time; the app sets it once staff are loaded.
    let (status, class) = admin
        .patch(
            "/api/collections/classes/records/class4a0000000",
            &json!({ "responsible": "ednakrabappel" }),
        )
        .await;
    assert_eq!(status, 200, "{class}");
    assert_eq!(class["responsible"], "ednakrabappel");

    let (status, body) = admin
        .patch(
            "/api/collections/classes/records/class4b0000000",
            &json!({ "responsible": "whoisthis0000" }),
        )
        .await;
    assert_eq!(status, 400, "{body}");
}

#[tokio::test]
async fn one_teacher_per_class_name_within_an_org() {
    let s = Server::start().await;
    s.seed_school().await;

    // classes has a unique index on (org, name).
    let (status, body) = s
        .admin()
        .post(
            "/api/collections/classes/records",
            &json!({ "org": "springfieldes", "name": "4A" }),
        )
        .await;
    assert_eq!(status, 409, "{body}");
}

#[tokio::test]
async fn field_validation_rejects_bad_input() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    let cases = [
        (
            json!({ "org": "springfieldes", "email": "not-an-email", "password": "longenough1" }),
            "email",
        ),
        (
            json!({ "first_name": "Ralph", "email": "ralph@springfield.k12.us", "password": "longenough1" }),
            "org",
        ),
        (
            json!({ "org": "springfieldes", "email": "ralph@springfield.k12.us", "password": "short" }),
            "8 characters",
        ),
    ];
    for (body, expected) in cases {
        let (status, resp) = admin.post("/api/collections/users/records", &body).await;
        assert_eq!(status, 400, "{body} -> {resp}");
        assert!(
            resp["message"].as_str().unwrap().contains(expected),
            "expected {expected:?} in {resp}"
        );
    }

    let (status, resp) = admin
        .post(
            "/api/collections/files/records",
            &json!({
                "name": "report.pdf",
                "org": "springfieldes",
                "context": "sharepoint"
            }),
        )
        .await;
    assert_eq!(status, 400, "{resp}");
    assert!(
        resp["message"].as_str().unwrap().contains("drive"),
        "{resp}"
    );
}

#[tokio::test]
async fn filters_cannot_reach_past_the_schema() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    // password_hash is a real column but is not filterable, or it could be
    // probed one character at a time.
    let (status, body) = admin
        .get("/api/collections/users/records?filter=password_hash%20~%20%22argon%22")
        .await;
    assert_eq!(status, 400, "{body}");

    // A classic injection attempt is a value, not syntax.
    let (status, page) = admin
        .get("/api/collections/users/records?filter=first_name%20%3D%20%22%27%20OR%201%3D1%20--%22")
        .await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["totalItems"], 0, "{page}");

    // And the table is still there afterwards.
    let (status, page) = admin.get("/api/collections/users/records").await;
    assert_eq!(status, 200);
    assert_eq!(page["totalItems"], 6, "{page}");
}

#[tokio::test]
async fn projects_are_isolated_from_each_other() {
    let s = Server::start().await;
    s.seed_school().await;

    // A second school needs its own administrator; the first one's token is
    // signed with a different project's secret.
    let token = s.install_superuser(Some("shelbyville")).await;
    let other = s.admin_of("shelbyville", &token);

    let (status, body) = other
        .post(
            "/api/collections",
            &json!({ "name": "orgs", "schema": [{ "name": "name", "type": "text" }],
                     "rules": { "list": "", "view": "" } }),
        )
        .await;
    assert_eq!(status, 201, "{body}");

    let (status, page) = other.get("/api/collections/orgs/records").await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["totalItems"], 0, "{page}");

    // The other project does not even have an absences collection.
    let (status, _) = other.get("/api/collections/absences/records").await;
    assert_eq!(status, 404);

    // Springfield is untouched.
    let (_, page) = s.admin().get("/api/collections/orgs/records").await;
    assert_eq!(page["totalItems"], 1);
}

#[tokio::test]
async fn paging_is_stable_and_bounded() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    let (_, p1) = admin
        .get("/api/collections/users/records?perPage=2&page=1&sort=family_name")
        .await;
    let (_, p2) = admin
        .get("/api/collections/users/records?perPage=2&page=2&sort=family_name")
        .await;
    assert_eq!(p1["totalItems"], 6);
    assert_eq!(p1["totalPages"], 3);
    assert_eq!(p1["items"].as_array().unwrap().len(), 2);

    let first: Vec<&str> = p1["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["id"].as_str().unwrap())
        .collect();
    let second: Vec<&str> = p2["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["id"].as_str().unwrap())
        .collect();
    assert!(first.iter().all(|id| !second.contains(id)), "pages overlap");

    // perPage is clamped rather than rejected.
    let (status, page) = admin
        .get("/api/collections/users/records?perPage=99999")
        .await;
    assert_eq!(status, 200);
    assert_eq!(page["perPage"], 500, "{page}");
}

/// A pupil cannot promote herself, move class or school, or mark her own
/// register — each was open until the rules said otherwise.
#[tokio::test]
async fn a_pupil_edits_her_name_and_nothing_that_matters() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s
        .login("users", "lisa@springfield.k12.us", USER_PASSWORD)
        .await;
    let own = "/api/collections/users/records/lisasimpson00";

    let (status, body) = lisa.patch(own, &json!({ "first_name": "Lisa" })).await;
    assert_eq!(status, 200, "{body}");
    for field in [
        json!({ "staff": true }),
        json!({ "class": "class4a0000000" }),
        json!({ "org": "springfieldes" }),
    ] {
        let (status, body) = lisa.patch(own, &field).await;
        assert_eq!(status, 403, "{field}: {body}");
    }

    let (status, body) = lisa
        .post(
            "/api/collections/absences/records",
            &json!({
                "class": "class4b0000000",
                "user": "lisasimpson00",
                "date": "2026-09-14T00:00:00Z",
                "second_half": true,
            }),
        )
        .await;
    assert!(status >= 400, "a pupil wrote the register: {body}");
}

/// Staff look after the people in their school: correct a name, and remove
/// an account, though not their own.
#[tokio::test]
async fn staff_edit_and_remove_people_in_their_school() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s
        .login("users", "edna@springfield.k12.us", USER_PASSWORD)
        .await;

    let (status, body) = edna
        .patch(
            "/api/collections/users/records/milhousevanho",
            &json!({ "phone": "555-0199" }),
        )
        .await;
    assert_eq!(status, 200, "{body}");

    let status = edna
        .delete("/api/collections/users/records/ednakrabappel")
        .await;
    assert!(status >= 400, "staff removed their own account");

    let status = edna
        .delete("/api/collections/users/records/milhousevanho")
        .await;
    assert_eq!(status, 200);
}
