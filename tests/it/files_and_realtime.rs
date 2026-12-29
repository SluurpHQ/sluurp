//! Stage 2c: file fields, realtime subscriptions, and token revocation.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;

const EDNA: &str = "edna@springfield.k12.us";
const LISA: &str = "lisa@springfield.k12.us";

// ----------------------------------------------------------------- files

#[tokio::test]
async fn a_file_field_round_trips() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;

    let png = b"\x89PNG\r\n\x1a\n-not-really-a-png-but-bytes-are-bytes";
    let (status, record) = lisa
        .upload(
            "/api/files/users/lisasimpson00/avatar",
            "saxophone.png",
            png.to_vec(),
        )
        .await;
    assert_eq!(status, 200, "{record}");
    // Kept under its name with a suffix of its own: a replaced file is a new name.
    let stored = record["avatar"].as_str().unwrap().to_string();
    assert!(stored.starts_with("saxophone_") && stored.ends_with(".png") && stored.len() == "saxophone_.png".len() + 10, "{record}");

    // Who uploaded it and when, for whoever may see the record.
    let (status, info) = lisa.get("/api/files/users/lisasimpson00/avatar/info").await;
    assert_eq!(status, 200, "{info}");
    assert_eq!(info["name"], stored.as_str());
    assert_eq!(info["uploadedBy"], "lisasimpson00");
    assert!(info["uploadedAt"].as_str().is_some_and(|t| !t.is_empty()), "{info}");
    assert_eq!(info["bytes"], png.len());

    let (status, bytes, headers) = lisa.download("/api/files/users/lisasimpson00/avatar").await;
    assert_eq!(status, 200);
    assert_eq!(bytes, png.to_vec(), "the bytes came back changed");
    assert_eq!(headers.get("content-type").unwrap(), "image/png");

    assert_eq!(
        lisa.delete("/api/files/users/lisasimpson00/avatar").await,
        204
    );
    let (status, record) = lisa
        .get("/api/collections/users/records/lisasimpson00")
        .await;
    assert_eq!(status, 200);
    assert!(record["avatar"].is_null(), "{record}");

    let (status, _, _) = lisa.download("/api/files/users/lisasimpson00/avatar").await;
    assert_eq!(status, 404);
}

/// The bytes are spread across directories rather than piled into one.
///
/// Nothing about the API says which of these is happening, which is exactly
/// why it is worth a test: the day a project holds a million files, the
/// difference between these two layouts is the difference between a working
/// backup and a filesystem call that takes a minute.
/// A record whose file field is required is made with its file, in one request; without it, refused, and nothing
/// left behind.
#[tokio::test]
async fn a_record_is_made_with_its_required_file_in_one_request() {
    let s = Server::start().await;
    let admin = s.admin();
    let (status, body) = admin
        .post("/api/collections", &json!({ "name": "photos", "schema": [{ "name": "image", "type": "file", "required": true }, { "name": "caption", "type": "text" }], "rules": { "list": "", "view": "", "create": "", "update": "", "delete": "" } }))
        .await;
    assert_eq!(status, 201, "{body}");
    let (status, made) = admin.create_with_file("/api/collections/photos/records", &json!({ "caption": "first day" }), "image", "class.png", b"png bytes".to_vec()).await;
    assert_eq!(status, 201, "{made}");
    assert!(made["image"].as_str().unwrap().starts_with("class_") && made["image"].as_str().unwrap().ends_with(".png"), "{made}");
    assert_eq!(made["caption"], "first day");
    let id = made["id"].as_str().unwrap();
    let back = reqwest::get(format!("{}/api/files/photos/{id}/image", s.base)).await.unwrap();
    assert_eq!(back.status(), 200);
    assert_eq!(back.bytes().await.unwrap().as_ref(), b"png bytes");
    // Made without it: refused, as before.
    let (status, _) = admin.post("/api/collections/photos/records", &json!({ "caption": "no picture" })).await;
    assert_eq!(status, 400);
    let (_, all) = admin.get("/api/collections/photos/records").await;
    assert_eq!(all["totalItems"], 1);
}

#[tokio::test]
async fn uploaded_bytes_are_spread_across_directories() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;

    let (status, record) = lisa
        .upload(
            "/api/files/users/lisasimpson00/avatar",
            "saxophone.png",
            b"bytes".to_vec(),
        )
        .await;
    assert_eq!(status, 200);
    let stored = record["avatar"].as_str().unwrap().to_string();

    // `lisasimpson00` fans out as li/sa, so the file is four levels down
    // rather than one.
    let sharded = s
        .files_dir("default")
        .join("users")
        .join("li")
        .join("sa")
        .join("lisasimpson00")
        .join("avatar")
        .join(&stored);
    assert!(sharded.is_file(), "not at {}", sharded.display());

    // And not where the flat layout would have put it.
    let flat = s
        .files_dir("default")
        .join("users")
        .join("lisasimpson00")
        .join("avatar")
        .join(&stored);
    assert!(!flat.exists(), "also written flat at {}", flat.display());
}

/// The same bytes uploaded twice are on disk once, and each stays when the other goes.
#[tokio::test]
async fn the_same_bytes_are_stored_once() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let picture = b"\x89PNG the same picture".to_vec();

    let (status, a) = lisa.upload("/api/files/users/lisasimpson00/avatar", "me.png", picture.clone()).await;
    assert_eq!(status, 200);
    let (status, b) = edna.upload("/api/files/users/ednakrabappel/avatar", "photo.png", picture.clone()).await;
    assert_eq!(status, 200);

    let path = |id: &str, name: &str| {
        let dir = s.files_dir("default").join("users").join(&id[0..2]).join(&id[2..4]).join(id).join("avatar");
        dir.join(name)
    };
    let lisas = path("lisasimpson00", a["avatar"].as_str().unwrap());
    let ednas = path("ednakrabappel", b["avatar"].as_str().unwrap());
    // One file under two names: a change through one is seen through the other.
    std::fs::write(&lisas, b"changed").unwrap();
    assert_eq!(std::fs::read(&ednas).unwrap(), b"changed");
    std::fs::write(&lisas, &picture).unwrap();

    std::fs::remove_file(&lisas).unwrap();
    assert_eq!(std::fs::read(&ednas).unwrap(), picture);
}

/// A file written before sharding is still served after it.
///
/// The half that makes this an upgrade rather than a migration: a deployment
/// that already holds files keeps serving them, and only new writes go into
/// the fan. Simulated by putting a file where the old layout would have.
#[tokio::test]
async fn a_file_in_the_old_flat_layout_is_still_found() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;

    let (status, record) = lisa
        .upload(
            "/api/files/users/lisasimpson00/avatar",
            "saxophone.png",
            b"old bytes".to_vec(),
        )
        .await;
    assert_eq!(status, 200);
    let stored = record["avatar"].as_str().unwrap().to_string();

    // Move it back to where the previous release would have written it.
    let root = s.files_dir("default").join("users");
    let sharded = root.join("li").join("sa").join("lisasimpson00");
    let flat = root.join("lisasimpson00");
    std::fs::create_dir_all(flat.parent().unwrap()).unwrap();
    std::fs::rename(&sharded, &flat).unwrap();

    let (status, bytes, _) = lisa.download("/api/files/users/lisasimpson00/avatar").await;
    assert_eq!(
        status, 200,
        "a file written by the previous release is lost"
    );
    assert_eq!(bytes, b"old bytes".to_vec());

    // And deleting it clears the old location rather than only the new one,
    // which would leave bytes nothing refers to.
    assert_eq!(
        lisa.delete("/api/files/users/lisasimpson00/avatar").await,
        204
    );
    assert!(
        !flat.join("avatar").join(&stored).exists(),
        "the old bytes survived the delete"
    );
}

#[tokio::test]
async fn uploads_obey_the_update_rule() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;

    // users.update is `@request.auth.id = id`, so Lisa cannot set Bart's
    // avatar — and nothing should be written to disk on the way to refusing.
    let (status, body) = lisa
        .upload(
            "/api/files/users/bartsimpson00/avatar",
            "prank.png",
            b"gotcha".to_vec(),
        )
        .await;
    assert_eq!(status, 404, "{body}");

    let (status, _, _) = s
        .admin()
        .download("/api/files/users/bartsimpson00/avatar")
        .await;
    assert_eq!(status, 404, "a refused upload still stored bytes");
}

#[tokio::test]
async fn downloads_obey_the_view_rule() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;

    lisa.upload(
        "/api/files/users/lisasimpson00/avatar",
        "me.png",
        b"pixels".to_vec(),
    )
    .await;

    // users.view requires a signed-in caller.
    let (status, _, _) = s
        .anon()
        .download("/api/files/users/lisasimpson00/avatar")
        .await;
    assert_eq!(status, 404);

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, bytes, _) = edna.download("/api/files/users/lisasimpson00/avatar").await;
    assert_eq!(status, 200);
    assert_eq!(bytes, b"pixels".to_vec());
}

#[tokio::test]
async fn upload_filenames_cannot_escape_their_directory() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;

    let (status, record) = lisa
        .upload(
            "/api/files/users/lisasimpson00/avatar",
            "../../../../etc/passwd",
            b"nope".to_vec(),
        )
        .await;
    assert_eq!(status, 200, "{record}");

    // Reduced to its final component with nothing traversable left.
    let stored = record["avatar"].as_str().unwrap();
    assert!(stored.starts_with("passwd_") && !stored.contains('/') && !stored.contains('\\'), "{record}");
    assert!(!stored.contains(".."), "{record}");
    assert!(!stored.contains('/'), "{record}");

    // And it is still readable where it actually landed.
    let (status, bytes, _) = lisa.download("/api/files/users/lisasimpson00/avatar").await;
    assert_eq!(status, 200);
    assert_eq!(bytes, b"nope".to_vec());
}

#[tokio::test]
async fn only_file_fields_accept_uploads() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;

    let (status, body) = lisa
        .upload(
            "/api/files/users/lisasimpson00/phone",
            "x.txt",
            b"x".to_vec(),
        )
        .await;
    assert_eq!(status, 400, "{body}");
    assert!(
        body["message"]
            .as_str()
            .unwrap()
            .contains("not a file field"),
        "{body}"
    );
}

// -------------------------------------------------------------- realtime

#[tokio::test]
async fn subscribers_are_told_about_records_they_can_see() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;

    let mut stream = edna.subscribe("absences").await;
    assert_eq!(stream.next_event().await.0, "connected");

    let (status, created) = edna
        .post(
            "/api/collections/absences/records",
            &json!({
                "class": "class4b0000000",
                "user": "lisasimpson00",
                "date": "2026-09-21T00:00:00Z",
                "first_half": true,
                "comments": "Orchestra"
            }),
        )
        .await;
    assert_eq!(status, 201, "{created}");
    let id = created["id"].as_str().unwrap().to_string();

    let (kind, event) = stream.next_event().await;
    assert_eq!(kind, "record");
    assert_eq!(event["action"], "create");
    assert_eq!(event["collection"], "absences");
    assert_eq!(event["record"]["id"], id);
    assert_eq!(event["record"]["comments"], "Orchestra");

    let (status, _) = edna
        .patch(
            &format!("/api/collections/absences/records/{id}"),
            &json!({ "comments": "Orchestra rehearsal" }),
        )
        .await;
    assert_eq!(status, 200);
    let (_, event) = stream.next_event().await;
    assert_eq!(event["action"], "update");
    assert_eq!(event["record"]["comments"], "Orchestra rehearsal");

    assert_eq!(
        edna.delete(&format!("/api/collections/absences/records/{id}"))
            .await,
        200
    );
    let (_, event) = stream.next_event().await;
    assert_eq!(event["action"], "delete");
    assert_eq!(event["record"]["id"], id);
}

#[tokio::test]
async fn subscribers_are_not_told_about_records_hidden_from_them() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;

    // absences.list and .view both require a signed-in caller, so an
    // anonymous subscriber must hear nothing at all.
    let mut anon = s.anon().subscribe("absences").await;
    assert_eq!(anon.next_event().await.0, "connected");

    let (status, _) = edna
        .post(
            "/api/collections/absences/records",
            &json!({
                "class": "class4b0000000",
                "user": "lisasimpson00",
                "date": "2026-09-22T00:00:00Z",
                "first_half": true
            }),
        )
        .await;
    assert_eq!(status, 201);

    assert!(
        anon.try_next_event().await.is_none(),
        "an anonymous subscriber received an event it should not see"
    );
}

#[tokio::test]
async fn subscriptions_are_scoped_to_their_collections() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;

    let mut stream = edna.subscribe("absences").await;
    assert_eq!(stream.next_event().await.0, "connected");

    // A write to a collection this stream did not subscribe to.
    s.admin()
        .patch(
            "/api/collections/classes/records/class4b0000000",
            &json!({ "name": "4B-renamed" }),
        )
        .await;
    assert!(
        stream.try_next_event().await.is_none(),
        "leaked across collections"
    );

    // But its own collection still arrives.
    edna.post(
        "/api/collections/absences/records",
        &json!({
            "class": "class4b0000000",
            "user": "lisasimpson00",
            "date": "2026-09-23T00:00:00Z",
            "first_half": true,
            "comments": "Rehearsal moved to Thursday."
        }),
    )
    .await;
    let (_, event) = stream.next_event().await;
    assert_eq!(event["collection"], "absences");
    assert_eq!(event["record"]["comments"], "Rehearsal moved to Thursday.");
}

// ------------------------------------------------------- token rotation

#[tokio::test]
async fn changing_a_password_invalidates_existing_tokens() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;

    let (status, _) = lisa
        .get("/api/collections/users/records/lisasimpson00")
        .await;
    assert_eq!(status, 200, "the token should work before the change");

    // Lisa changes her own password; her token_key rotates with it.
    let (status, body) = lisa
        .patch(
            "/api/collections/users/records/lisasimpson00",
            &json!({ "password": "a-brand-new-secret" }),
        )
        .await;
    assert_eq!(status, 200, "{body}");

    // The token she is still holding is now signed with a stale key.
    let (status, body) = lisa
        .get("/api/collections/users/records/lisasimpson00")
        .await;
    assert_eq!(
        status, 401,
        "the old token survived a password change: {body}"
    );

    // The old password no longer works, the new one does.
    let (status, _) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": LISA, "password": USER_PASSWORD }),
        )
        .await;
    assert_eq!(status, 401);

    let fresh = s.login("users", LISA, "a-brand-new-secret").await;
    let (status, _) = fresh
        .get("/api/collections/users/records/lisasimpson00")
        .await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn one_users_rotation_does_not_disturb_another() {
    let s = Server::start().await;
    s.seed_school().await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;

    lisa.patch(
        "/api/collections/users/records/lisasimpson00",
        &json!({ "password": "another-new-secret" }),
    )
    .await;

    let (status, _) = edna.get("/api/collections/absences/records").await;
    assert_eq!(status, 200, "Edna's session should be untouched");
}


