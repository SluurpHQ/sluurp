//! A byte budget, and what it refuses.
//!
//! The interesting cases are all about arithmetic somebody could get wrong:
//! replacing a file should not be charged twice, deleting a record should
//! give the space back, and an allowance lowered below what is already
//! stored should stop growth without breaking anything.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;

const EDNA: &str = "edna@springfield.k12.us";

/// A PNG of a given size. The header is real so a content type can be read
/// off it; the rest is padding, because what is being tested is the count.
fn png(bytes: usize) -> Vec<u8> {
    let mut out = vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52,
    ];
    out.resize(bytes.max(out.len()), 0);
    out
}

/// A record with a file field to upload into.
async fn a_pupil(s: &Server) -> String {
    let (_, page) = s
        .admin()
        .get("/api/collections/users/records?filter=first_name%20%3D%20%22Bart%22")
        .await;
    page["items"][0]["id"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn without_an_allowance_there_is_no_limit() {
    let s = Server::start().await;
    s.seed_school().await;
    let bart = a_pupil(&s).await;

    let (status, body) = s
        .admin()
        .upload(
            &format!("/api/files/users/{bart}/avatar"),
            "face.png",
            png(200_000),
        )
        .await;
    assert_eq!(status, 200, "{body}");

    let (_, usage) = s
        .login("users", EDNA, USER_PASSWORD)
        .await
        .get("/api/storage")
        .await;
    assert_eq!(usage["used"], 200_000);
    assert_eq!(usage["quota"], json!(null));
    assert_eq!(usage["remaining"], json!(null));
    // A fraction of nothing is not a number to show anybody.
    assert_eq!(usage["fraction"], json!(null));
}

#[tokio::test]
async fn an_upload_past_the_allowance_is_refused() {
    let s = Server::start().await;
    s.seed_school().await;
    let bart = a_pupil(&s).await;

    let (status, _) = s
        .admin()
        .post("/api/storage", &json!({ "quota": "100KB" }))
        .await;
    assert_eq!(status, 200);

    let (status, body) = s
        .admin()
        .upload(
            &format!("/api/files/users/{bart}/avatar"),
            "big.png",
            png(200_000),
        )
        .await;
    assert_eq!(status, 400, "{body}");
    // The refusal says what would fit, not just what the limit is.
    let message = body["message"].as_str().unwrap_or_default();
    assert!(message.contains("100 KB"), "{message}");

    // And nothing was written: a refusal that half-stored the file would be
    // worse than no limit at all.
    let (_, usage) = s.admin().get("/api/storage").await;
    assert_eq!(usage["used"], 0);
    let (_, record) = s
        .admin()
        .get(&format!("/api/collections/users/records/{bart}"))
        .await;
    assert_eq!(record["avatar"], json!(null));
}

#[tokio::test]
async fn replacing_a_file_is_not_charged_twice() {
    let s = Server::start().await;
    s.seed_school().await;
    let bart = a_pupil(&s).await;

    let (status, _) = s
        .admin()
        .post("/api/storage", &json!({ "quota": "120KB" }))
        .await;
    assert_eq!(status, 200);

    let (status, _) = s
        .admin()
        .upload(
            &format!("/api/files/users/{bart}/avatar"),
            "first.png",
            png(100_000),
        )
        .await;
    assert_eq!(status, 200);

    // A second photo of about the same size would not fit if the first were
    // still counted — and it is about to be replaced, so it should not be.
    let (status, body) = s
        .admin()
        .upload(
            &format!("/api/files/users/{bart}/avatar"),
            "second.png",
            png(110_000),
        )
        .await;
    assert_eq!(status, 200, "{body}");

    let (_, usage) = s.admin().get("/api/storage").await;
    assert_eq!(usage["used"], 110_000, "the old file is still counted");
}

#[tokio::test]
async fn deleting_a_record_gives_the_space_back() {
    let s = Server::start().await;
    s.seed_school().await;
    let bart = a_pupil(&s).await;

    let (status, _) = s
        .admin()
        .upload(
            &format!("/api/files/users/{bart}/avatar"),
            "face.png",
            png(150_000),
        )
        .await;
    assert_eq!(status, 200);

    let (_, before) = s.admin().get("/api/storage").await;
    assert_eq!(before["used"], 150_000);

    assert_eq!(
        s.admin()
            .delete(&format!("/api/collections/users/records/{bart}"))
            .await,
        200
    );

    // A deleted record that goes on being charged for is a project that
    // fills up and cannot be emptied.
    let (_, after) = s.admin().get("/api/storage").await;
    assert_eq!(after["used"], 0);
}

#[tokio::test]
async fn an_allowance_below_what_is_stored_stops_growth_without_breaking_anything() {
    let s = Server::start().await;
    s.seed_school().await;
    let bart = a_pupil(&s).await;

    let (status, _) = s
        .admin()
        .upload(
            &format!("/api/files/users/{bart}/avatar"),
            "face.png",
            png(300_000),
        )
        .await;
    assert_eq!(status, 200);

    // Lowering it under what is there is how an administrator stops a
    // project growing without deleting anybody's files.
    let (status, usage) = s
        .admin()
        .post("/api/storage", &json!({ "quota": "100KB" }))
        .await;
    assert_eq!(status, 200, "{usage}");
    // `used - quota` underflows if nobody thought about it.
    assert_eq!(usage["remaining"], 0);
    assert_eq!(usage["fraction"], 1.0);

    // What is stored is still readable.
    let (status, bytes, _) = s
        .admin()
        .download(&format!("/api/files/users/{bart}/avatar"))
        .await;
    assert_eq!(status, 200);
    assert_eq!(bytes.len(), 300_000);

    // Nothing more goes in.
    let (status, _) = s
        .admin()
        .upload(
            &format!("/api/files/users/{bart}/avatar2"),
            "more.png",
            png(1000),
        )
        .await;
    assert!(status >= 400);
}

#[tokio::test]
async fn an_allowance_is_written_the_way_people_write_it() {
    let s = Server::start().await;
    s.seed_school().await;

    for (typed, expected) in [
        ("250MB", 250_u64 * 1024 * 1024),
        ("2 GB", 2_u64 * 1024 * 1024 * 1024),
        ("1048576", 1_048_576_u64),
    ] {
        let (status, usage) = s
            .admin()
            .post("/api/storage", &json!({ "quota": typed }))
            .await;
        assert_eq!(status, 200, "{typed}: {usage}");
        assert_eq!(usage["quota"], expected, "{typed}");
    }

    // Emptying it removes the limit rather than setting it to zero, which
    // would lock the project out of its own storage.
    let (_, usage) = s
        .admin()
        .post("/api/storage", &json!({ "quota": "" }))
        .await;
    assert_eq!(usage["quota"], json!(null));

    let (status, _) = s
        .admin()
        .post("/api/storage", &json!({ "quota": "ten parsecs" }))
        .await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn only_an_administrator_changes_the_allowance() {
    let s = Server::start().await;
    s.seed_school().await;

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, _) = edna.post("/api/storage", &json!({ "quota": "1GB" })).await;
    assert_eq!(status, 403);

    // But anybody signed in may ask how much room is left: an app that lets
    // people upload has to be able to say so before they choose a file.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, _) = edna.get("/api/storage").await;
    assert_eq!(status, 200);

    let (status, _) = s.anon().get("/api/storage").await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn the_ledger_says_where_each_file_is() {
    let s = Server::start().await;
    s.seed_school().await;
    let bart = a_pupil(&s).await;

    let (status, _) = s
        .admin()
        .upload(
            &format!("/api/files/users/{bart}/avatar"),
            "face.png",
            png(1234),
        )
        .await;
    assert_eq!(status, 200);

    let (status, page) = s.admin().get("/api/storage/files").await;
    assert_eq!(status, 200, "{page}");
    let item = &page["items"][0];
    assert_eq!(item["collection"], "users");
    assert_eq!(item["record"], bart);
    assert_eq!(item["field"], "avatar");
    assert!(item["name"].as_str().unwrap().starts_with("face_"), "{item}");
    assert_eq!(item["bytes"], 1234);
}

#[tokio::test]
async fn clearing_a_file_field_gives_the_space_back() {
    let s = Server::start().await;
    s.seed_school().await;
    let bart = a_pupil(&s).await;

    let (status, _) = s
        .admin()
        .upload(
            &format!("/api/files/users/{bart}/avatar"),
            "face.png",
            png(50_000),
        )
        .await;
    assert_eq!(status, 200);

    // Cleared by an ordinary write, not by the delete endpoint. This is the
    // path that used to leave the bytes on disk and the space counted for
    // ever, which quotas made visible and did not cause.
    let (status, body) = s
        .admin()
        .patch(
            &format!("/api/collections/users/records/{bart}"),
            &json!({ "avatar": null }),
        )
        .await;
    assert_eq!(status, 200, "{body}");

    let (_, usage) = s.admin().get("/api/storage").await;
    assert_eq!(usage["used"], 0, "the cleared file is still counted");

    let (_, files) = s.admin().get("/api/storage/files").await;
    assert_eq!(files["items"].as_array().unwrap().len(), 0);
}

#[tokio::test]
async fn deleting_a_file_gives_the_space_back() {
    let s = Server::start().await;
    s.seed_school().await;
    let bart = a_pupil(&s).await;

    s.admin()
        .upload(
            &format!("/api/files/users/{bart}/avatar"),
            "face.png",
            png(50_000),
        )
        .await;

    assert_eq!(
        s.admin()
            .delete(&format!("/api/files/users/{bart}/avatar"))
            .await,
        204
    );

    let (_, usage) = s.admin().get("/api/storage").await;
    assert_eq!(usage["used"], 0);
}

#[tokio::test]
async fn a_refused_write_releases_nothing() {
    let s = Server::start().await;
    s.seed_school().await;
    let bart = a_pupil(&s).await;

    s.admin()
        .upload(
            &format!("/api/files/users/{bart}/avatar"),
            "face.png",
            png(50_000),
        )
        .await;

    // A pupil may only edit her own record, so this is refused — and a
    // refusal that still freed the file would delete somebody's photo on
    // behalf of a caller who was not allowed to.
    let lisa = s
        .login("users", "lisa@springfield.k12.us", USER_PASSWORD)
        .await;
    let (status, _) = lisa
        .patch(
            &format!("/api/collections/users/records/{bart}"),
            &json!({ "avatar": null }),
        )
        .await;
    assert!(status >= 400);

    let (_, usage) = s.admin().get("/api/storage").await;
    assert_eq!(usage["used"], 50_000);
}

/// Everybody on the default, and a group given more by a rule over the
/// person — the first rule they pass deciding, their own allowance above
/// both. A rule that will not compile is refused when it is set.
#[tokio::test]
async fn a_rule_gives_a_group_its_own_allowance() {
    let s = Server::start().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, me) = s
        .admin()
        .get("/api/collections/users/records?filter=email%20%3D%20%22edna%40springfield.k12.us%22")
        .await;
    let id = me["items"][0]["id"].as_str().unwrap().to_string();
    let avatar = format!("/api/files/users/{id}/avatar");

    s.admin()
        .put("/api/storage/people", &json!({ "quota": "50 KB" }))
        .await;
    let (status, body) = edna.upload(&avatar, "me.png", png(100_000)).await;
    assert_eq!(status, 400, "the default holds: {body}");

    let (status, body) = s
        .admin()
        .put(
            "/api/storage/rules",
            &json!({ "rules": [{ "rule": "@request.auth.roles ~ \"teacher\"", "quota": "1 MB" }] }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["rules"][0]["quotaText"], "1.0 MB", "{body}");
    let (status, body) = edna.upload(&avatar, "me.png", png(100_000)).await;
    assert_eq!(status, 200, "teachers may upload more: {body}");

    // Her own allowance is above any rule.
    s.admin()
        .put(
            &format!("/api/storage/people/{id}"),
            &json!({ "quota": "10 KB" }),
        )
        .await;
    let (status, _) = edna.upload(&avatar, "me.png", png(50_000)).await;
    assert_eq!(status, 400, "her own allowance decides");

    let (status, _) = s
        .admin()
        .put(
            "/api/storage/rules",
            &json!({ "rules": [{ "rule": "roles ~~ nonsense", "quota": "1 MB" }] }),
        )
        .await;
    assert_eq!(status, 400);
}
