//! A model's draft for a page: asked for by somebody who may edit it,
//! held to what the page can take, and never written by itself.
//!
//! The model is a stand-in speaking the OpenAI chat shape — the way a model
//! on the school's own machine (Ollama, LM Studio) is reached.

use crate::harness::{Server, USER_PASSWORD};
use axum::Json;
use axum::routing::post;
use serde_json::{Value, json};

const EDNA: &str = "edna@springfield.k12.us";
const LISA: &str = "lisa@springfield.k12.us";

/// A model that answers every question with the same draft, wrapped in a
/// Markdown fence the way small local models do.
async fn fake_model() -> String {
    let answer = json!({
        "summary": "A packing list and one more pupil.",
        "blocks": [
            { "type": "h2", "text": "What to bring" },
            { "type": "todo", "text": "A packed lunch" },
            { "type": "html", "text": "<script>nope</script>" },
        ],
        "rows": [
            { "table": "_page_trip4b", "values_json": "{\"slip\":\"Sent home\",\"made_up\":1}" },
            { "table": "users", "values_json": "{\"email\":\"x@y.z\"}" },
        ],
        "subpages": [
            { "name": "Day one", "description": "The bus and the museum.", "blocks": [
                { "type": "text", "text": "We leave at eight." },
                { "type": "html", "text": "<b>no</b>" },
            ]},
            { "name": "  ", "description": "", "blocks": [] },
        ],
    });
    serve_model(answer).await
}

/// A model that answers every question with `answer`, fenced.
async fn serve_model(answer: Value) -> String {
    let app = axum::Router::new().route(
        "/v1/chat/completions",
        post(move |Json(_): Json<Value>| {
            let answer = answer.clone();
            async move { Json(json!({ "choices": [{ "message": { "content": format!("```json\n{answer}\n```") } }] })) }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{at}/v1")
}

#[tokio::test]
async fn a_draft_is_proposed_within_what_the_page_can_take() {
    let s = Server::start_with_ai().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;

    // Off until a superuser sets a model.
    let (_, trip) = edna.get("/api/pages/trip4b").await;
    assert_eq!(trip["may"]["ai"], false, "{trip}");
    let (status, _) = edna
        .post(
            "/api/pages/trip4b/propose",
            &json!({ "prompt": "a packing list" }),
        )
        .await;
    assert_eq!(status, 409, "no model set up: a state of the server, not a bad request");
    let (status, _) = edna.put("/api/ai", &json!({ "provider": "openai" })).await;
    assert_eq!(status, 403, "only a superuser sets the model");

    let base = fake_model().await;
    let (status, set) = s.admin().put("/api/ai", &json!({ "provider": "openai", "base_url": base, "model": "llama3", "api_key": "secret" })).await;
    assert_eq!(status, 200, "{set}");
    assert_eq!(set["has_key"], true);
    assert!(
        set.get("api_key").is_none(),
        "the key never comes back: {set}"
    );

    let (_, trip) = edna.get("/api/pages/trip4b").await;
    assert_eq!(trip["may"]["ai"], true);
    let (_, before) = edna.get("/api/collections/_page_trip4b/records").await;

    let (status, draft) = edna
        .post(
            "/api/pages/trip4b/propose",
            &json!({ "prompt": "a packing list" }),
        )
        .await;
    assert_eq!(status, 200, "{draft}");
    assert_eq!(draft["summary"], "A packing list and one more pupil.");
    let kinds: Vec<&str> = draft["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|b| b["type"].as_str())
        .collect();
    assert_eq!(kinds, vec!["h2", "todo"], "no HTML from a model: {draft}");
    assert_eq!(
        draft["rows"],
        json!([{ "table": "_page_trip4b", "values": { "slip": "Sent home" } }]),
        "the page's own tables and fields only"
    );

    // Proposed, not written.
    let (_, after) = edna.get("/api/collections/_page_trip4b/records").await;
    assert_eq!(before["totalItems"], after["totalItems"]);

    // Somebody who only reads the page does not ask.
    let (status, _) = lisa
        .post(
            "/api/pages/trip4b/propose",
            &json!({ "prompt": "a packing list" }),
        )
        .await;
    assert_eq!(status, 403);
}

/// A creator refines a page with the model, or plans the pages under it:
/// the words are rewritten with the tables kept where they stood, and the
/// subpages come back to be made — neither written until the creator does.
#[tokio::test]
async fn a_page_is_refined_or_outlined_but_only_proposed() {
    let s = Server::start_with_ai().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let base = fake_model().await;
    let (status, _) = s
        .admin()
        .put(
            "/api/ai",
            &json!({ "provider": "openai", "base_url": base, "model": "llama3" }),
        )
        .await;
    assert_eq!(status, 200);
    let (_, trip) = edna.get("/api/pages/trip4b").await;
    let tables_before = trip["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|b| b["type"] == "table")
        .count();

    let (status, _) = edna
        .post(
            "/api/pages/trip4b/propose",
            &json!({ "prompt": "x", "mode": "rewrite-it-all" }),
        )
        .await;
    assert_eq!(status, 400);

    // Adding never makes pages.
    let (_, added) = edna
        .post("/api/pages/trip4b/propose", &json!({ "prompt": "more" }))
        .await;
    assert_eq!(added["subpages"], json!([]));
    assert!(added.get("replace").is_none());

    // Refined: the whole page, its words the model's, its tables kept.
    let (status, refined) = edna
        .post(
            "/api/pages/trip4b/propose",
            &json!({ "prompt": "simpler", "mode": "revise" }),
        )
        .await;
    assert_eq!(status, 200, "{refined}");
    assert_eq!(refined["replace"], true);
    let blocks = refined["blocks"].as_array().unwrap();
    assert_eq!(
        blocks.iter().filter(|b| b["type"] == "table").count(),
        tables_before,
        "{refined}"
    );
    assert!(blocks.iter().any(|b| b["text"] == "What to bring"));
    assert!(!blocks.iter().any(|b| b["type"] == "html"));
    assert_eq!(refined["rows"], json!([]));

    // Outlined: pages to make, with nothing a model may not write, and
    // none without a name.
    let (status, outline) = edna
        .post(
            "/api/pages/trip4b/propose",
            &json!({ "prompt": "two days", "mode": "outline" }),
        )
        .await;
    assert_eq!(status, 200, "{outline}");
    assert_eq!(outline["blocks"], json!([]));
    let subpages = outline["subpages"].as_array().unwrap();
    assert_eq!(subpages.len(), 1, "{outline}");
    assert_eq!(subpages[0]["name"], "Day one");
    assert_eq!(subpages[0]["blocks"].as_array().unwrap().len(), 1);

    // Nothing written.
    let (_, after) = edna.get("/api/pages/trip4b").await;
    assert_eq!(after["blocks"], trip["blocks"]);
    let (_, list) = edna.get("/api/pages").await;
    assert!(
        !list["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p["name"] == "Day one"),
        "{list}"
    );
}

/// Words chosen on a page, rewritten, simplified, translated or carried on
/// by the model — proposed to the writer, never written by it.
#[tokio::test]
async fn chosen_words_are_helped_with_but_not_written() {
    let s = Server::start_with_ai().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    let base = serve_model(json!({ "text": "  We leave at nine.  " })).await;
    let (status, _) = s
        .admin()
        .put(
            "/api/ai",
            &json!({ "provider": "openai", "base_url": base, "model": "llama3" }),
        )
        .await;
    assert_eq!(status, 200);
    let (_, before) = edna.get("/api/pages/trip4b").await;

    for action in ["rewrite", "simplify", "continue"] {
        let (status, got) = edna
            .post(
                "/api/pages/trip4b/assist",
                &json!({ "text": "We are leaving at 9.", "action": action }),
            )
            .await;
        assert_eq!(status, 200, "{action}: {got}");
        assert_eq!(got["text"], "We leave at nine.", "trimmed");
    }
    let (status, _) = edna
        .post(
            "/api/pages/trip4b/assist",
            &json!({ "text": "Hello", "action": "translate" }),
        )
        .await;
    assert_eq!(status, 400, "translating needs a language");
    let (status, _) = edna
        .post(
            "/api/pages/trip4b/assist",
            &json!({ "text": "Hello", "action": "translate", "language": "French" }),
        )
        .await;
    assert_eq!(status, 200);
    let (status, _) = edna
        .post(
            "/api/pages/trip4b/assist",
            &json!({ "text": "Hello", "action": "shout" }),
        )
        .await;
    assert_eq!(status, 400);
    let (status, _) = edna
        .post(
            "/api/pages/trip4b/assist",
            &json!({ "text": "   ", "action": "rewrite" }),
        )
        .await;
    assert_eq!(status, 400);

    // A reader does not ask; and nothing was written.
    let (status, _) = lisa
        .post(
            "/api/pages/trip4b/assist",
            &json!({ "text": "We are leaving at 9.", "action": "rewrite" }),
        )
        .await;
    assert_eq!(status, 403);
    let (_, after) = edna.get("/api/pages/trip4b").await;
    assert_eq!(before["blocks"], after["blocks"]);
}

/// Notes on a page's paragraphs: comments everyone reading it sees, and a
/// reader's own — an answer a model gave them, kept — seen by them alone.
#[tokio::test]
async fn notes_are_shared_or_kept_and_asked_for() {
    let s = Server::start_with_ai().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;

    let (status, comment) = edna.post("/api/pages/trip4b/notes", &json!({ "block": "b1", "quote": "packed lunch", "body": "Nothing with nuts, please." })).await;
    assert_eq!(status, 201, "{comment}");
    let comment = comment["id"].as_str().unwrap().to_string();
    let (status, reply) = lisa
        .post(
            "/api/pages/trip4b/notes",
            &json!({ "reply_to": comment, "body": "Sandwiches are fine?" }),
        )
        .await;
    assert_eq!(status, 201, "{reply}");
    assert_eq!(
        reply["block"], "b1",
        "a reply is pinned where what it answers is"
    );

    // Lisa asks the model, and keeps the answer for herself.
    let base =
        serve_model(json!({ "answer": "A packed lunch is food you bring from home." })).await;
    s.admin()
        .put(
            "/api/ai",
            &json!({ "provider": "openai", "base_url": base, "model": "llama3" }),
        )
        .await;
    let (status, answer) = lisa
        .post(
            "/api/pages/trip4b/ask",
            &json!({ "text": "packed lunch", "question": "What is this?" }),
        )
        .await;
    assert_eq!(status, 200, "a reader asks, as a writer does: {answer}");
    assert_eq!(
        answer["answer"],
        "A packed lunch is food you bring from home."
    );
    let (status, mine) = lisa.post("/api/pages/trip4b/notes", &json!({ "block": "b1", "quote": "packed lunch", "body": answer["answer"], "kind": "ai", "private": true })).await;
    assert_eq!(status, 201);
    let mine = mine["id"].as_str().unwrap().to_string();

    let (_, hers) = lisa.get("/api/pages/trip4b/notes").await;
    assert_eq!(hers["items"].as_array().unwrap().len(), 3);
    let (_, his) = edna.get("/api/pages/trip4b/notes").await;
    assert_eq!(
        his["items"].as_array().unwrap().len(),
        2,
        "her own note is hers: {his}"
    );
    let (status, _) = edna
        .post(
            "/api/pages/trip4b/notes",
            &json!({ "reply_to": mine, "body": "?" }),
        )
        .await;
    assert_eq!(status, 404, "nobody answers a note they cannot see");

    // Shared, it is everyone's; only its author changes it.
    let (status, shared) = lisa
        .patch(
            &format!("/api/pages/trip4b/notes/{mine}"),
            &json!({ "private": false }),
        )
        .await;
    assert_eq!(status, 200);
    assert_eq!(shared["private"], false);
    let (status, _) = edna
        .patch(
            &format!("/api/pages/trip4b/notes/{mine}"),
            &json!({ "body": "mine now" }),
        )
        .await;
    assert_eq!(status, 403);

    // A reader removes her own; an editor of the page tidies anyone's.
    let status = lisa
        .delete(&format!("/api/pages/trip4b/notes/{comment}"))
        .await;
    assert_eq!(status, 403);
    let status = edna
        .delete(&format!("/api/pages/trip4b/notes/{mine}"))
        .await;
    assert_eq!(status, 204);
    let status = edna
        .delete(&format!("/api/pages/trip4b/notes/{comment}"))
        .await;
    assert_eq!(status, 204);
    let (_, left) = lisa.get("/api/pages/trip4b/notes").await;
    assert_eq!(left["items"], json!([]), "a note's replies go with it");
}

/// Notes others wrote for somebody: answers to theirs, and notes on pages
/// they write in — not their own, not anyone's private ones.
#[tokio::test]
async fn notes_for_me_are_answers_and_notes_on_my_pages() {
    let s = Server::start_with_ai().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let lisa = s.login("users", LISA, USER_PASSWORD).await;
    // Edna writes in the trip's page, so its notes are her business.
    let (status, _) = edna
        .patch(
            "/api/pages/trip4b",
            &json!({ "description": "Friday's trip." }),
        )
        .await;
    assert_eq!(status, 200);
    let (_, mine) = edna
        .post(
            "/api/pages/trip4b/notes",
            &json!({ "block": "b1", "body": "Leave at nine." }),
        )
        .await;
    let mine = mine["id"].as_str().unwrap().to_string();

    let (_, before) = edna.get("/api/pages/notes/recent").await;
    assert_eq!(
        before["items"],
        json!([]),
        "her own note is not news to her: {before}"
    );

    lisa.post(
        "/api/pages/trip4b/notes",
        &json!({ "reply_to": mine, "body": "Can I bring my cat?" }),
    )
    .await;
    lisa.post(
        "/api/pages/trip4b/notes",
        &json!({ "block": "b1", "body": "Is lunch included?" }),
    )
    .await;
    lisa.post(
        "/api/pages/trip4b/notes",
        &json!({ "block": "b1", "body": "just for me", "private": true }),
    )
    .await;

    let (status, got) = edna.get("/api/pages/notes/recent").await;
    assert_eq!(status, 200, "{got}");
    let items = got["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "not Lisa's private note: {got}");
    assert!(
        items
            .iter()
            .any(|n| n["body"] == "Can I bring my cat?" && n["reply_to_me"] == true)
    );
    assert!(
        items
            .iter()
            .any(|n| n["body"] == "Is lunch included?" && n["page_name"] == "Museum trip — 4B")
    );

    // Since a moment: only what came after it.
    let newest = items
        .iter()
        .filter_map(|n| n["created_at"].as_str())
        .max()
        .unwrap()
        .to_string();
    let (_, none) = edna
        .get(&format!(
            "/api/pages/notes/recent?since={}",
            urlencode(&newest)
        ))
        .await;
    assert_eq!(none["items"], json!([]));
}

fn urlencode(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || "-_.".contains(c) {
                c.to_string()
            } else {
                format!("%{:02X}", c as u32)
            }
        })
        .collect()
}
