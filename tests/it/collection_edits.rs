//! Changing a collection after it exists.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;

#[tokio::test]
async fn a_field_can_be_added_to_a_collection_with_rows_in_it() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    let (status, updated) = admin
        .patch(
            "/api/collections/classes",
            &json!({ "schema": [
                { "name": "org", "type": "relation", "relation": "orgs", "required": true },
                { "name": "name", "type": "text", "required": true },
                { "name": "responsible", "type": "relation", "relation": "users" },
                { "name": "room", "type": "text" }
            ]}),
        )
        .await;
    assert_eq!(status, 200, "{updated}");

    let names: Vec<&str> = updated["schema"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"room"));

    // The rows that were already there are untouched, and the new column
    // takes a value.
    let (_, page) = admin.get("/api/collections/classes/records").await;
    assert_eq!(page["totalItems"], 2, "{page}");
    let id = page["items"][0]["id"].as_str().unwrap().to_string();

    let (status, written) = admin
        .patch(
            &format!("/api/collections/classes/records/{id}"),
            &json!({ "room": "B12" }),
        )
        .await;
    assert_eq!(status, 200, "{written}");
    assert_eq!(written["room"], "B12");
}

#[tokio::test]
async fn a_field_added_later_is_not_forced_onto_the_rows_already_there() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    // Required, even though existing rows cannot possibly have a value: the
    // column itself stays nullable, because there is no honest default for
    // "the answer somebody should have given".
    let (status, body) = admin
        .patch(
            "/api/collections/classes",
            &json!({ "schema": [
                { "name": "org", "type": "relation", "relation": "orgs", "required": true },
                { "name": "name", "type": "text", "required": true },
                { "name": "responsible", "type": "relation", "relation": "users" },
                { "name": "wing", "type": "text", "required": true }
            ]}),
        )
        .await;
    assert_eq!(status, 200, "{body}");

    let (status, page) = admin.get("/api/collections/classes/records").await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["totalItems"], 2);
}

#[tokio::test]
async fn removing_a_field_removes_its_data() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    let (_, before) = admin.get("/api/collections/absences/records").await;
    assert!(before["items"][0]["comments"].is_string());

    let (status, updated) = admin
        .patch(
            "/api/collections/absences",
            &json!({ "schema": [
                { "name": "class", "type": "relation", "relation": "classes", "required": true },
                { "name": "user", "type": "relation", "relation": "users", "required": true },
                { "name": "date", "type": "date", "required": true },
                { "name": "first_half", "type": "bool" },
                { "name": "second_half", "type": "bool" },
                { "name": "created_by", "type": "relation", "relation": "users" }
            ]}),
        )
        .await;
    assert_eq!(status, 200, "{updated}");

    // The column is gone, and so is what was in it. That is what removing a
    // field means; the dashboard says so before it does it.
    let (_, after) = admin.get("/api/collections/absences/records").await;
    assert_eq!(after["totalItems"], 3);
    assert!(after["items"][0].get("comments").is_none(), "{after}");
}

#[tokio::test]
async fn changing_a_fields_type_is_refused_rather_than_guessed_at() {
    let s = Server::start().await;
    s.seed_school().await;

    let (status, body) = s
        .admin()
        .patch(
            "/api/collections/absences",
            &json!({ "schema": [
                { "name": "class", "type": "relation", "relation": "classes", "required": true },
                { "name": "user", "type": "relation", "relation": "users", "required": true },
                { "name": "date", "type": "date", "required": true },
                // Was a bool.
                { "name": "first_half", "type": "number" },
                { "name": "second_half", "type": "bool" },
                { "name": "comments", "type": "text" },
                { "name": "created_by", "type": "relation", "relation": "users" }
            ]}),
        )
        .await;
    // There is no reading of "true, as a number" that is right for everyone,
    // so it says so instead of picking one.
    assert_eq!(status, 400, "{body}");
    assert!(
        body["message"]
            .as_str()
            .unwrap_or_default()
            .contains("first_half"),
        "{body}"
    );
}

#[tokio::test]
async fn rules_can_be_changed_without_touching_the_fields() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    // `classes.list` requires a signed-in caller in the seed.
    let (_, before) = s.anon().get("/api/collections/classes/records").await;
    assert_eq!(before["totalItems"], 0);

    let (status, body) = admin
        .patch(
            "/api/collections/classes",
            &json!({ "rules": { "list": "" } }),
        )
        .await;
    assert_eq!(status, 200, "{body}");

    let (status, after) = s.anon().get("/api/collections/classes/records").await;
    assert_eq!(status, 200, "{after}");
    assert_eq!(after["totalItems"], 2, "an opened rule did not take effect");

    // The fields are as they were: a patch that mentions only rules changes
    // only rules.
    let (_, collection) = admin.get("/api/collections/classes").await;
    assert_eq!(collection["schema"].as_array().unwrap().len(), 4);
}

#[tokio::test]
async fn a_rule_removed_entirely_is_administrators_only_again() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    admin
        .patch(
            "/api/collections/classes",
            &json!({ "rules": { "list": "" } }),
        )
        .await;
    let (status, _) = s.anon().get("/api/collections/classes/records").await;
    assert_eq!(status, 200);

    // An absent rule is the safe default, not a missing setting.
    let (status, body) = admin
        .patch("/api/collections/classes", &json!({ "rules": {} }))
        .await;
    assert_eq!(status, 200, "{body}");

    let (status, after) = s.anon().get("/api/collections/classes/records").await;
    if status == 200 {
        assert_eq!(after["totalItems"], 0, "{after}");
    } else {
        assert!(status >= 400, "{after}");
    }
}

#[tokio::test]
async fn only_an_administrator_may_change_a_collection() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s
        .login(
            "users",
            "edna@springfield.k12.us",
            crate::harness::USER_PASSWORD,
        )
        .await;

    let (status, _) = edna
        .patch(
            "/api/collections/classes",
            &json!({ "rules": { "list": "" } }),
        )
        .await;
    assert!(status >= 400, "a teacher changed a collection's rules");
}

#[tokio::test]
async fn a_new_field_with_a_bad_name_is_refused() {
    let s = Server::start().await;
    s.seed_school().await;

    let (status, _) = s
        .admin()
        .patch(
            "/api/collections/classes",
            &json!({ "schema": [
                { "name": "org", "type": "relation", "relation": "orgs", "required": true },
                { "name": "name", "type": "text", "required": true },
                { "name": "responsible", "type": "relation", "relation": "users" },
                { "name": "drop table", "type": "text" }
            ]}),
        )
        .await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn a_write_once_field_cannot_be_changed_after_the_record_exists() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    // Which pupil an absence is about. Changing it does not correct the row,
    // it turns it into a row about somebody else.
    let (_, page) = admin.get("/api/collections/absences/records").await;
    let row = &page["items"][0];
    let id = row["id"].as_str().unwrap().to_string();
    let user = row["user"].as_str().unwrap().to_string();

    let (_, others) = admin.get("/api/collections/users/records").await;
    let somebody_else = others["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|u| u["id"].as_str().unwrap())
        .find(|candidate| *candidate != user)
        .unwrap()
        .to_string();

    let (status, body) = admin
        .patch(
            &format!("/api/collections/absences/records/{id}"),
            &json!({ "user": somebody_else }),
        )
        .await;
    assert_eq!(status, 400, "{body}");
    assert!(body.to_string().contains("cannot be changed"), "{body}");

    // The rest of the record is still editable, and sending the unchanged
    // value back with it is not an attempt to change it — which is what a
    // client that reads a record, edits one field and writes it all back
    // does every time.
    let (status, written) = admin
        .patch(
            &format!("/api/collections/absences/records/{id}"),
            &json!({ "user": user, "comments": "off sick" }),
        )
        .await;
    assert_eq!(status, 200, "{written}");
    assert_eq!(written["comments"], "off sick");
    assert_eq!(written["user"], user);

    // Nor may it be emptied. The database's own guard allows a write-once
    // column to be cleared, because that is how a relation whose target is
    // deleted stops pointing at nothing; a caller doing it is a caller
    // changing what the record is about, and is refused here.
    let (status, body) = admin
        .patch(
            &format!("/api/collections/absences/records/{id}"),
            &json!({ "user": null }),
        )
        .await;
    assert_eq!(status, 400, "{body}");
}

/// What comes out goes back in.
///
/// The point of an export is moving a schema to another environment, so the
/// test that matters is not what the document looks like but whether a fresh
/// project given it ends up the same.
#[tokio::test]
async fn an_export_is_an_import() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    let (status, doc) = admin.get("/api/export").await;
    assert_eq!(status, 200, "{doc}");
    let exported = doc["collections"].as_array().unwrap();
    assert!(exported.iter().any(|c| c["name"] == "absences"), "{doc}");

    // Sluurp's own collections are not an application's to move: they arrive
    // with the feature that made them.
    assert!(
        !exported.iter().any(|c| c["name"] == "_superusers"),
        "{doc}"
    );
    assert!(!exported.iter().any(|c| c["name"] == "_users"), "{doc}");

    // The carried rules travel, which is the part that decides who may grant
    // a role in the project this lands in.
    let users = exported.iter().find(|c| c["name"] == "users").unwrap();
    assert_eq!(users["extends"], "_users", "{users}");
    assert_eq!(
        users["carried"]["roles"]["writable"], "@request.auth.staff = true",
        "{users}"
    );

    // Into a project that has none of it.
    let fresh = Server::start().await;
    let other = fresh.admin();
    let (status, result) = other.post("/api/import", &doc).await;
    assert_eq!(status, 200, "{result}");

    // And the same document comes back out of it.
    let (_, again) = other.get("/api/export").await;
    assert_eq!(again, doc, "an export of an import is not the export");
}

/// A schema is usually moved a piece at a time.
#[tokio::test]
async fn an_export_can_be_narrowed() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    let (status, doc) = admin.get("/api/export?only=orgs,classes").await;
    assert_eq!(status, 200, "{doc}");
    let names: Vec<&str> = doc["collections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["classes", "orgs"], "{doc}");
}

/// A schema says what every rule in the project is. It is not public.
#[tokio::test]
async fn an_export_is_for_administrators() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s
        .login("users", "edna@springfield.k12.us", USER_PASSWORD)
        .await;
    let (status, _) = edna.get("/api/export").await;
    assert_eq!(status, 403);
}

/// A date column takes a day on its own — what a person writes, and what a
/// model proposes — and keeps it as that day's midnight, in UTC.
#[tokio::test]
async fn a_date_may_be_a_day_on_its_own() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();
    let (status, made) = admin
        .post(
            "/api/collections",
            &json!({ "name": "outings", "schema": [
                { "name": "what", "type": "text" },
                { "name": "day", "type": "date" }
            ]}),
        )
        .await;
    assert_eq!(status, 201, "{made}");

    let (status, row) = admin
        .post(
            "/api/collections/outings/records",
            &json!({ "what": "Museum", "day": "2026-09-18" }),
        )
        .await;
    assert_eq!(status, 201, "{row}");
    assert_eq!(row["day"], "2026-09-18T00:00:00Z");

    // The whole of RFC 3339 is still taken, as it was.
    let (status, row) = admin
        .post(
            "/api/collections/outings/records",
            &json!({ "what": "Planetarium", "day": "2026-09-24T09:30:00Z" }),
        )
        .await;
    assert_eq!(status, 201, "{row}");
    assert_eq!(row["day"], "2026-09-24T09:30:00Z");

    // Nonsense is still refused.
    let (status, bad) = admin
        .post(
            "/api/collections/outings/records",
            &json!({ "what": "Nowhere", "day": "next Tuesday" }),
        )
        .await;
    assert_eq!(status, 400, "{bad}");
}
