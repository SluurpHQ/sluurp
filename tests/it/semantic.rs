//! Search by meaning: `?near=` on any collection, closest first, under its
//! rules, with sqlite-vector compiled in. With no embeddings model set up,
//! the words and their pieces are compared.

use crate::harness::Server;
use serde_json::json;

#[tokio::test]
async fn near_finds_the_closest_rows_first_and_keeps_to_the_rules() {
    let s = Server::start().await;
    let admin = s.admin();
    let (status, body) = admin
        .post(
            "/api/collections",
            &json!({
                "name": "notes",
                "schema": [{ "name": "title", "type": "text" }, { "name": "body", "type": "text" }, { "name": "secret", "type": "bool" }],
                "rules": { "list": "secret = false", "view": "secret = false" },
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    for (title, text, secret) in [
        (
            "Museum trip for 4B",
            "Permission slips and payments for the natural history museum",
            false,
        ),
        ("Chess club", "Tuesdays after school in the library", false),
        (
            "Football practice",
            "Wednesday on the field; bring boots",
            false,
        ),
        ("Museum of secrets", "Staff only: museum budget", true),
    ] {
        admin
            .post(
                "/api/collections/notes/records",
                &json!({ "title": title, "body": text, "secret": secret }),
            )
            .await;
    }

    let (status, page) = s
        .anon()
        .get("/api/collections/notes/records?near=museum%20trips")
        .await;
    assert_eq!(status, 200, "{page}");
    let items = page["items"].as_array().unwrap();
    assert_eq!(items[0]["title"], "Museum trip for 4B", "{page}");
    assert!(
        items.iter().all(|i| i["title"] != "Museum of secrets"),
        "the rules still decide: {page}"
    );
    assert!(
        items[0]["_score"].as_f64().unwrap() > items[1]["_score"].as_f64().unwrap(),
        "{page}"
    );

    // On chosen fields, and a changed row found as it now reads.
    let (_, page) = s
        .anon()
        .get("/api/collections/notes/records?near=library&on=body")
        .await;
    assert_eq!(page["items"][0]["title"], "Chess club", "{page}");
    let id = page["items"][0]["id"].as_str().unwrap().to_string();
    admin
        .patch(
            &format!("/api/collections/notes/records/{id}"),
            &json!({ "body": "Tuesdays in the gym" }),
        )
        .await;
    let (_, page) = s
        .anon()
        .get("/api/collections/notes/records?near=gym&on=body")
        .await;
    assert_eq!(
        page["items"][0]["title"], "Chess club",
        "made again once changed: {page}"
    );

    // A filter narrows it, as on any list.
    let (_, page) = s
        .anon()
        .get("/api/collections/notes/records?near=museum&filter=title%20~%20%22Chess%22")
        .await;
    assert_eq!(page["totalItems"], 1, "{page}");

    let (status, _) = s
        .anon()
        .get("/api/collections/notes/records?near=museum&on=nothing")
        .await;
    assert_eq!(status, 400);
}

/// With a model file set as the embeddings model, Sluurp makes the vectors
/// itself: "a day out to see fossils" finds the museum trip, which shares
/// no word with it. Run where the Nomic model LM Studio ships is on disk.
#[tokio::test]
async fn a_model_file_finds_what_shares_no_word() {
    let home = std::env::var_os("USERPROFILE")
        .or_else(|| std::env::var_os("HOME"))
        .map(std::path::PathBuf::from);
    let Some(path) = home
        .map(|h| h.join(".lmstudio/.internal/bundled-models/nomic-ai/nomic-embed-text-v1.5-GGUF/nomic-embed-text-v1.5.Q4_K_M.gguf"))
        .filter(|p| p.exists())
    else {
        return;
    };
    let s = Server::start_with_plugins(&["ai"]).await;
    let admin = s.admin();
    let (status, body) = admin
        .put(
            "/api/ai",
            &json!({ "provider": "", "embed_model": path.to_string_lossy() }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    admin
        .post(
            "/api/collections",
            &json!({ "name": "notes", "schema": [{ "name": "title", "type": "text" }] }),
        )
        .await;
    for title in [
        "Museum trip for class 4B",
        "Chess club on Tuesdays",
        "Quarterly VAT return",
        "Football practice",
    ] {
        admin
            .post("/api/collections/notes/records", &json!({ "title": title }))
            .await;
    }
    let (status, page) = admin
        .get("/api/collections/notes/records?near=a%20day%20out%20to%20see%20fossils")
        .await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(
        page["items"][0]["title"], "Museum trip for class 4B",
        "{page}"
    );
}
