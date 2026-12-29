//! A field somebody may not see, and the promise that they cannot ask for it
//! either.
//!
//! The whole claim is that this happens where the rows are. A screen that
//! hides a column is a courtesy; a server that never sends it is the thing
//! being tested here, and the filter tests at the bottom are what stop the
//! column being read one character at a time by somebody who noticed.

use crate::harness::{ADMIN_EMAIL, ADMIN_PASSWORD, Server, USER_PASSWORD};
use serde_json::json;

const EDNA: &str = "edna@springfield.k12.us";
const LISA: &str = "lisa@springfield.k12.us";

/// A collection where one field is staff-only and another is the author's.
async fn staffroom(s: &Server) -> crate::harness::Client {
    let admin = s.login("_superusers", ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let (status, body) = admin
        .post(
            "/api/collections",
            &json!({
                "name": "notes",
                "schema": [
                    { "name": "subject", "type": "text" },
                    // Settled by who is asking: a role, and nothing else.
                    { "name": "assessment", "type": "text",
                      "visible": "@request.auth.roles ~ \"teacher\"" },
                    // Settled by the row: yours, and nobody else's.
                    { "name": "private_note", "type": "text",
                      "visible": "author = @request.auth.id" },
                    { "name": "author", "type": "text" },
                ],
                "rules": { "list": "", "view": "", "create": "", "update": "" },
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    admin
}

#[tokio::test]
async fn a_field_a_caller_may_not_see_does_not_come_back() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = staffroom(&s).await;

    let (_, users) = admin.get("/api/collections/users/records").await;
    let lisa_id = users["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["email"] == LISA)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();

    let (_, made) = admin
        .post(
            "/api/collections/notes/records",
            &json!({
                "subject": "Bart",
                "assessment": "could try harder",
                "private_note": "between me and me",
                "author": lisa_id,
            }),
        )
        .await;
    let id = made["id"].as_str().unwrap().to_string();

    // Edna is a teacher: the staff field is hers, the private one is not.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, note) = edna
        .get(&format!("/api/collections/notes/records/{id}"))
        .await;
    assert_eq!(note["assessment"], "could try harder", "{note}");
    // Absent, not null. Null is an answer — "there is no note" — and this is
    // not an answer, it is none of hers.
    assert!(note.get("private_note").is_none(), "{note}");
    assert_eq!(note["subject"], "Bart", "the rest of the row is untouched");

    // Lisa is not staff, but the private note is about her.
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let (_, note) = lisa
        .get(&format!("/api/collections/notes/records/{id}"))
        .await;
    assert!(note.get("assessment").is_none(), "{note}");
    assert_eq!(note["private_note"], "between me and me", "{note}");

    // The same two answers through a list, which takes a different path.
    let (_, page) = lisa.get("/api/collections/notes/records").await;
    let row = &page["items"][0];
    assert!(row.get("assessment").is_none(), "{row}");
    assert_eq!(row["private_note"], "between me and me", "{row}");

    // And a superuser sees what is actually there, because the dashboard is
    // where somebody goes to find out what a rule is doing.
    let (_, note) = admin
        .get(&format!("/api/collections/notes/records/{id}"))
        .await;
    assert_eq!(note["assessment"], "could try harder", "{note}");
    assert_eq!(note["private_note"], "between me and me", "{note}");
}

/// Writing to the record is not a way around reading it.
#[tokio::test]
async fn a_write_does_not_echo_back_what_a_read_withholds() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = staffroom(&s).await;

    let (_, made) = admin
        .post(
            "/api/collections/notes/records",
            &json!({ "subject": "Milhouse", "assessment": "distracted", "author": "nobody" }),
        )
        .await;
    let id = made["id"].as_str().unwrap().to_string();

    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let (status, body) = lisa
        .patch(
            &format!("/api/collections/notes/records/{id}"),
            &json!({ "subject": "Milhouse Van Houten" }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["subject"], "Milhouse Van Houten");
    assert!(body.get("assessment").is_none(), "{body}");
}

/// The one that matters: a hidden field cannot be searched, which is how it
/// would otherwise be read a character at a time.
#[tokio::test]
async fn a_hidden_field_cannot_be_filtered_or_sorted_on() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = staffroom(&s).await;
    admin
        .post(
            "/api/collections/notes/records",
            &json!({ "subject": "Bart", "assessment": "could try harder", "author": "nobody" }),
        )
        .await;

    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let (status, body) = lisa
        .get("/api/collections/notes/records?filter=assessment%20~%20%22try%22")
        .await;
    assert_eq!(status, 400, "{body}");
    assert!(
        body["message"].as_str().unwrap().contains("assessment"),
        "{body}"
    );

    // Sorting leaks the same thing more slowly, so it is refused too.
    let (status, body) = lisa
        .get("/api/collections/notes/records?sort=assessment")
        .await;
    assert_eq!(status, 400, "{body}");

    // A per-row rule is refused as well: whether she may see *this* row's
    // value is not knowable before the query the filter is part of.
    let (status, body) = lisa
        .get("/api/collections/notes/records?filter=private_note%20~%20%22me%22")
        .await;
    assert_eq!(status, 400, "{body}");

    // What she may see, she may still search.
    let (status, page) = lisa
        .get("/api/collections/notes/records?filter=subject%20~%20%22Bart%22")
        .await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["items"].as_array().map(|i| i.len()), Some(1), "{page}");

    // And a teacher may search the staff field, because for her it is not
    // hidden at all.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, page) = edna
        .get("/api/collections/notes/records?filter=assessment%20~%20%22try%22")
        .await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["items"].as_array().map(|i| i.len()), Some(1), "{page}");
}

/// The leak this would otherwise have: two subscribers who may both see a
/// record but not both see one of its fields are not one audience.
///
/// Realtime groups subscribers that a rule cannot tell apart and computes the
/// record once per group. Before field rules existed, the view rule decided
/// the grouping; a field rule the grouping did not know about would have sent
/// one person's copy of the row to the other.
#[tokio::test]
async fn two_subscribers_are_not_one_audience_because_of_a_field() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.login("_superusers", ADMIN_EMAIL, ADMIN_PASSWORD).await;

    // A view rule everybody satisfies identically — so the *only* thing
    // telling these two apart is the field.
    let (status, body) = admin
        .post(
            "/api/collections",
            &json!({
                "name": "bulletins",
                "schema": [
                    { "name": "headline", "type": "text" },
                    { "name": "staff_only", "type": "text",
                      "visible": "@request.auth.roles ~ \"teacher\"" },
                ],
                "rules": { "list": "", "view": "", "create": "" },
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let mut teacher = edna.subscribe("bulletins").await;
    let mut pupil = lisa.subscribe("bulletins").await;
    assert_eq!(teacher.next_event().await.0, "connected");
    assert_eq!(pupil.next_event().await.0, "connected");

    admin
        .post(
            "/api/collections/bulletins/records",
            &json!({ "headline": "Sports day", "staff_only": "bring the first aid kit" }),
        )
        .await;

    let (_, seen_by_teacher) = teacher.next_event().await;
    let (_, seen_by_pupil) = pupil.next_event().await;

    // Same record, same event, two different shapes.
    assert_eq!(seen_by_teacher["record"]["headline"], "Sports day");
    assert_eq!(
        seen_by_teacher["record"]["staff_only"],
        "bring the first aid kit"
    );
    assert_eq!(seen_by_pupil["record"]["headline"], "Sports day");
    assert!(
        seen_by_pupil["record"].get("staff_only").is_none(),
        "the pupil's copy carried the staff field: {seen_by_pupil}"
    );
}

/// Signing in hands somebody their own row, and their own row is not an
/// exception to what they may see.
#[tokio::test]
async fn signing_in_does_not_hand_back_a_hidden_field() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.login("_superusers", ADMIN_EMAIL, ADMIN_PASSWORD).await;

    // A note on a person that the person may not read.
    let (status, body) = admin
        .patch(
            "/api/collections/users",
            &json!({
                "schema": [
                    { "name": "first_name", "type": "text" },
                    { "name": "family_name", "type": "text" },
                    { "name": "org", "type": "relation", "relation": "orgs", "required": true,
                      "cascade_delete": true },
                    { "name": "staff", "type": "bool" },
                    { "name": "class", "type": "relation", "relation": "classes" },
                    { "name": "birthday", "type": "date" },
                    { "name": "avatar", "type": "file" },
                    { "name": "safeguarding", "type": "text",
                      "visible": "@request.auth.staff = true" },
                ],
            }),
        )
        .await;
    assert_eq!(status, 200, "{body}");

    let (status, signed_in) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": LISA, "password": USER_PASSWORD }),
        )
        .await;
    assert_eq!(status, 200, "{signed_in}");
    // Hers, and readable — but not the part that is about her rather than
    // hers to read.
    assert_eq!(signed_in["record"]["email"], LISA);
    assert!(
        signed_in["record"].get("safeguarding").is_none(),
        "{signed_in}"
    );

    // And the same through a refresh, which reads the row the same way.
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let (status, refreshed) = lisa
        .post("/api/collections/users/auth-refresh", &json!({}))
        .await;
    assert_eq!(status, 200, "{refreshed}");
    assert!(
        refreshed["record"].get("safeguarding").is_none(),
        "{refreshed}"
    );

    // A member of staff signing in does get it, so what the test above
    // proves is the rule and not an empty column.
    let (_, users) = admin.get("/api/collections/users/records").await;
    let edna_id = users["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|u| u["email"] == EDNA)
        .unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    admin
        .patch(
            &format!("/api/collections/users/records/{edna_id}"),
            &json!({ "safeguarding": "designated lead" }),
        )
        .await;

    let (_, edna) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": EDNA, "password": USER_PASSWORD }),
        )
        .await;
    assert_eq!(edna["record"]["safeguarding"], "designated lead", "{edna}");
}

/// The typeahead behind a relation picker builds its own filter, so it is the
/// one place the server could leak a hidden column on a caller's behalf.
#[tokio::test]
async fn the_relation_picker_does_not_search_a_hidden_field() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.login("_superusers", ADMIN_EMAIL, ADMIN_PASSWORD).await;
    staffroom(&s).await;

    // `notes.author` points at nothing in particular; what matters is that
    // the picker for a relation into `notes` cannot match on `assessment`.
    let (status, body) = admin
        .post(
            "/api/collections",
            &json!({
                "name": "citations",
                "schema": [{ "name": "note", "type": "relation", "relation": "notes" }],
                "rules": { "list": "", "view": "", "create": "" },
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    admin
        .post(
            "/api/collections/notes/records",
            &json!({ "subject": "Ralph", "assessment": "eats paste", "author": "nobody" }),
        )
        .await;

    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    // The subject matches, so the picker works at all.
    let (status, found) = lisa
        .get("/api/collections/citations/options/note?term=Ralph")
        .await;
    assert_eq!(status, 200, "{found}");
    assert_eq!(
        found["items"].as_array().map(|i| i.len()),
        Some(1),
        "{found}"
    );

    // The hidden field does not, which is what stops the picker being read
    // one guess at a time.
    let (status, found) = lisa
        .get("/api/collections/citations/options/note?term=paste")
        .await;
    assert_eq!(status, 200, "{found}");
    assert_eq!(
        found["items"].as_array().map(|i| i.len()),
        Some(0),
        "{found}"
    );
}

/// A file behind a hidden field is not fetched by knowing its name.
///
/// The download endpoint serves by *record and field* rather than by path,
/// and it reads the record as the caller — so the projection is what decides
/// whether the bytes exist at all. This is the test that says so, because
/// "the filename is withheld" would be a weak guarantee on its own: a
/// filename is guessable, and a name the uploader knows is a name they can
/// pass to somebody who may not have it.
#[tokio::test]
async fn a_file_behind_a_hidden_field_is_not_served() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.login("_superusers", ADMIN_EMAIL, ADMIN_PASSWORD).await;

    let (status, body) = admin
        .post(
            "/api/collections",
            &json!({
                "name": "dossiers",
                "schema": [
                    { "name": "subject", "type": "text" },
                    { "name": "report", "type": "file",
                      "visible": "@request.auth.roles ~ \"teacher\"" },
                ],
                "rules": { "list": "", "view": "", "create": "", "update": "" },
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");

    let (_, made) = admin
        .post(
            "/api/collections/dossiers/records",
            &json!({ "subject": "Nelson" }),
        )
        .await;
    let id = made["id"].as_str().unwrap().to_string();
    let (status, uploaded) = admin
        .upload(
            &format!("/api/files/dossiers/{id}/report"),
            "assessment.txt",
            b"confidential".to_vec(),
        )
        .await;
    assert_eq!(status, 200, "{uploaded}");

    let path = format!("/api/files/dossiers/{id}/report");

    // The teacher, who may see the field, gets the bytes.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, bytes, _) = edna.download(&path).await;
    assert_eq!(status, 200);
    assert_eq!(bytes, b"confidential");

    // The pupil may see the record — `subject` comes back — and still cannot
    // have the file, though she knows exactly where to ask for it.
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let (_, row) = lisa
        .get(&format!("/api/collections/dossiers/records/{id}"))
        .await;
    assert_eq!(row["subject"], "Nelson", "{row}");
    assert!(row.get("report").is_none(), "{row}");

    let (status, _, _) = lisa.download(&path).await;
    assert_eq!(status, 404, "the pupil was served the file");

    // Nor by asking for a resized copy, which is a different branch of the
    // same endpoint.
    let (status, _, _) = lisa.download(&format!("{path}?width=10")).await;
    assert_eq!(status, 404);

    // And an anonymous caller, who is nobody at all.
    let (status, _, _) = s.anon().download(&path).await;
    assert_eq!(status, 404);
}

/// Reading and writing are different questions, and a field can answer them
/// differently: a pupil may read their mark and only staff may set it.
#[tokio::test]
async fn a_field_can_be_readable_and_not_writable() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.login("_superusers", ADMIN_EMAIL, ADMIN_PASSWORD).await;

    let (status, body) = admin
        .post(
            "/api/collections",
            &json!({
                "name": "marks",
                "schema": [
                    { "name": "pupil", "type": "text" },
                    { "name": "comment", "type": "text" },
                    // Everybody's to read; the examiner's to set.
                    { "name": "grade", "type": "text",
                      "writable": "@request.auth.roles ~ \"teacher\"" },
                ],
                "rules": { "list": "", "view": "", "create": "", "update": "" },
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, made) = edna
        .post(
            "/api/collections/marks/records",
            &json!({ "pupil": "Bart", "grade": "C", "comment": "improving" }),
        )
        .await;
    assert_eq!(status, 201, "{made}");
    let id = made["id"].as_str().unwrap().to_string();

    // The pupil can read it — this is not a visibility rule.
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let (_, row) = lisa
        .get(&format!("/api/collections/marks/records/{id}"))
        .await;
    assert_eq!(row["grade"], "C", "{row}");

    // And cannot award herself a better one.
    let (status, body) = lisa
        .patch(
            &format!("/api/collections/marks/records/{id}"),
            &json!({ "grade": "A" }),
        )
        .await;
    assert_eq!(status, 403, "{body}");
    assert!(
        body["message"].as_str().unwrap().contains("grade"),
        "{body}"
    );

    // Refused, not quietly dropped: the rest of that request did not land
    // either, so nobody is told "saved" about a change that did not happen.
    let (_, row) = lisa
        .get(&format!("/api/collections/marks/records/{id}"))
        .await;
    assert_eq!(row["grade"], "C", "{row}");

    // What she may write, she still writes.
    let (status, body) = lisa
        .patch(
            &format!("/api/collections/marks/records/{id}"),
            &json!({ "comment": "I disagree" }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["comment"], "I disagree");

    // Nor can she set it on a record she creates, where the rule is asked of
    // the row as written rather than of a row that already exists.
    let (status, body) = lisa
        .post(
            "/api/collections/marks/records",
            &json!({ "pupil": "Lisa", "grade": "A+" }),
        )
        .await;
    assert_eq!(status, 403, "{body}");
    let (_, page) = lisa
        .get("/api/collections/marks/records?filter=pupil%20~%20%22Lisa%22")
        .await;
    assert_eq!(page["items"].as_array().map(|i| i.len()), Some(0), "{page}");

    // The teacher sets it, which is the whole point of the rule existing.
    let (status, body) = edna
        .patch(
            &format!("/api/collections/marks/records/{id}"),
            &json!({ "grade": "B" }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["grade"], "B");
}

/// A per-row write rule: yours to change while it is yours.
#[tokio::test]
async fn a_write_rule_can_depend_on_the_row() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.login("_superusers", ADMIN_EMAIL, ADMIN_PASSWORD).await;

    let (status, body) = admin
        .post(
            "/api/collections",
            &json!({
                "name": "jottings",
                "schema": [
                    { "name": "author", "type": "text" },
                    { "name": "body", "type": "text", "writable": "author = @request.auth.id" },
                ],
                "rules": { "list": "", "view": "", "create": "", "update": "" },
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");

    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let (_, mine) = lisa
        .post(
            "/api/collections/jottings/records",
            &json!({ "author": "lisasimpson00", "body": "mine" }),
        )
        .await;
    let (_, theirs) = admin
        .post(
            "/api/collections/jottings/records",
            &json!({ "author": "bartsimpson00", "body": "his" }),
        )
        .await;

    let (status, _) = lisa
        .patch(
            &format!(
                "/api/collections/jottings/records/{}",
                mine["id"].as_str().unwrap()
            ),
            &json!({ "body": "still mine" }),
        )
        .await;
    assert_eq!(status, 200);

    let (status, body) = lisa
        .patch(
            &format!(
                "/api/collections/jottings/records/{}",
                theirs["id"].as_str().unwrap()
            ),
            &json!({ "body": "not any more" }),
        )
        .await;
    assert_eq!(status, 403, "{body}");
}

/// The fields a view or form is built from: as the caller meets them, by the
/// same rules as the reads, so a form never offers a field the server hides.
#[tokio::test]
async fn the_fields_are_told_as_the_caller_meets_them() {
    let s = Server::start().await;
    s.seed_school().await;
    staffroom(&s).await;
    let fields = |body: &serde_json::Value| {
        body["items"].as_array().unwrap().iter().map(|f| (f["name"].as_str().unwrap().to_string(), f["read"].as_str().unwrap().to_string())).collect::<Vec<_>>()
    };

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna.get("/api/collections/notes/fields").await;
    assert_eq!(status, 200, "{body}");
    let seen = fields(&body);
    assert!(seen.contains(&("assessment".into(), "allow".into())), "{body}");
    assert!(seen.contains(&("private_note".into(), "conditional".into())), "{body}");
    assert!(body.to_string().find("@request").is_none(), "the rules' words stay on the server: {body}");

    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let (_, body) = lisa.get("/api/collections/notes/fields").await;
    assert!(fields(&body).iter().all(|(name, _)| name != "assessment"), "not a teacher: {body}");

    // A collection she may not read at all is not described either.
    let (status, _) = lisa.get("/api/collections/medical/fields").await;
    assert_eq!(status, 403);
}
