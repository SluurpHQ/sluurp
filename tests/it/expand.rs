//! `expand`: related records embedded beside their ids, through the related
//! collection's own list rule, and nested (`user.class`).

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;

#[tokio::test]
async fn related_records_come_with_the_list_and_nest() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    let (status, page) = admin
        .get("/api/collections/absences/records?perPage=5&expand=user,user.class,class")
        .await;
    assert_eq!(status, 200, "{page}");
    let items = page["items"].as_array().unwrap();
    assert!(!items.is_empty(), "{page}");
    for row in items {
        // The id stays where it was; the record it names comes beside it.
        assert_eq!(row["expand"]["user"]["id"], row["user"], "{row}");
        assert_eq!(row["expand"]["class"]["id"], row["class"], "{row}");
        // And the pupil's own class, one further.
        let pupil = &row["expand"]["user"];
        if pupil["class"].as_str().is_some_and(|c| !c.is_empty()) {
            assert_eq!(pupil["expand"]["class"]["id"], pupil["class"], "{row}");
        }
    }

    // One record, the same way.
    let id = items[0]["id"].as_str().unwrap();
    let (status, one) = admin
        .get(&format!(
            "/api/collections/absences/records/{id}?expand=user"
        ))
        .await;
    assert_eq!(status, 200, "{one}");
    assert_eq!(one["expand"]["user"]["id"], one["user"], "{one}");

    // Only relation fields, named plainly, not too deep.
    for bad in ["reason", "user.nope", "user;drop", "a.b.c.d.e"] {
        let (status, body) = admin
            .get(&format!("/api/collections/absences/records?expand={bad}"))
            .await;
        assert_eq!(status, 400, "{bad}: {body}");
    }
}

#[tokio::test]
async fn a_record_its_own_rule_hides_is_not_handed_over_inside_another() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();
    let doc = json!({
        "collections": [
            { "name": "secrets", "rules": { "list": "@request.auth.staff = true", "view": "@request.auth.staff = true" },
              "schema": [{ "name": "name", "type": "text" }] },
            { "name": "notes", "rules": { "list": "@request.auth.id != null", "view": "@request.auth.id != null" },
              "schema": [{ "name": "text", "type": "text" }, { "name": "secret", "type": "relation", "relation": "secrets" }] }
        ],
        "records": {
            "secrets": [{ "id": "secret00000001", "name": "the answers" }],
            "notes": [{ "id": "note0000000001", "text": "see the answers", "secret": "secret00000001" }]
        }
    });
    let (status, report) = admin.post("/api/import", &doc).await;
    assert_eq!(status, 200, "{report}");

    let (_, seen) = admin
        .get("/api/collections/notes/records?expand=secret")
        .await;
    assert_eq!(
        seen["items"][0]["expand"]["secret"]["name"], "the answers",
        "{seen}"
    );

    // A pupil may list notes, not secrets: the id, and nothing behind it.
    let lisa = s
        .login("users", "lisa@springfield.k12.us", USER_PASSWORD)
        .await;
    let (status, hidden) = lisa
        .get("/api/collections/notes/records?expand=secret")
        .await;
    assert_eq!(status, 200, "{hidden}");
    assert_eq!(hidden["items"][0]["secret"], "secret00000001", "{hidden}");
    assert!(hidden["items"][0]["expand"]["secret"].is_null(), "{hidden}");
}

#[tokio::test]
async fn a_synced_shape_sends_a_row_again_when_a_record_it_shows_changes() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();
    let (_, page) = admin
        .get("/api/collections/absences/records?perPage=1")
        .await;
    let absence = page["items"][0].clone();
    let pupil = absence["user"].as_str().unwrap().to_string();

    let mut socket = admin.sync_socket().await;
    socket
        .send_raw(json!({ "t": "sub", "id": "s1", "collection": "absences",
                          "filter": format!("id = \"{}\"", absence["id"].as_str().unwrap()), "expand": "user" }))
        .await;
    let snapshot = socket.next().await;
    assert_eq!(snapshot["t"], "snapshot", "{snapshot}");
    assert_eq!(
        snapshot["rows"][0]["expand"]["user"]["id"], pupil,
        "{snapshot}"
    );

    // The pupil renamed: the absence has not changed, and comes again, showing the new name.
    let (status, body) = admin
        .patch(
            &format!("/api/collections/users/records/{pupil}"),
            &json!({ "first_name": "Renamed" }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let again = socket.next().await;
    assert_eq!(again["t"], "upsert", "{again}");
    assert_eq!(again["row"]["id"], absence["id"], "{again}");
    assert_eq!(
        again["row"]["expand"]["user"]["first_name"], "Renamed",
        "{again}"
    );
}
