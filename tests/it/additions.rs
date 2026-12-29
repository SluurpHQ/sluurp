//! `likes+: 1` and `stock-: 2`: numbers added to what is there, as PocketBase writes them.

use crate::harness::Server;
use serde_json::json;

#[tokio::test]
async fn additions_add_to_a_number_and_only_to_a_number() {
    let s = Server::start().await;
    let admin = s.admin();
    let (status, made) = admin
        .post("/api/collections", &json!({ "name": "counts", "schema": [{ "name": "label", "type": "text" }, { "name": "likes", "type": "number" }] }))
        .await;
    assert_eq!(status, 201, "{made}");
    let (_, row) = admin.post("/api/collections/counts/records", &json!({ "label": "post", "likes": 3 })).await;
    let id = row["id"].as_str().unwrap().to_string();
    let at = format!("/api/collections/counts/records/{id}");

    let (status, row) = admin.patch(&at, &json!({ "likes+": 2 })).await;
    assert_eq!(status, 200, "{row}");
    assert_eq!(row["likes"].as_f64(), Some(5.0));
    let (_, row) = admin.patch(&at, &json!({ "likes-": 1.5, "label": "renamed" })).await;
    assert_eq!(row["likes"].as_f64(), Some(3.5));
    assert_eq!(row["label"], "renamed");

    // Many at once, none lost.
    let one = json!({ "likes+": 1 });
    let all = (0..20).map(|_| admin.patch(&at, &one));
    for (status, _) in futures::future::join_all(all).await {
        assert_eq!(status, 200);
    }
    let (_, row) = admin.get(&at).await;
    assert_eq!(row["likes"].as_f64(), Some(23.5));

    // Only numbers add, only fields that exist, only by a number.
    for (body, says) in [
        (json!({ "label+": 1 }), "not a number field"),
        (json!({ "nothing+": 1 }), "no field nothing"),
        (json!({ "likes+": "two" }), "takes a number"),
    ] {
        let (status, answer) = admin.patch(&at, &body).await;
        assert_eq!(status, 400, "{body} -> {answer}");
        assert!(answer["message"].as_str().unwrap_or_default().contains(says), "{body} -> {answer}");
    }
}
