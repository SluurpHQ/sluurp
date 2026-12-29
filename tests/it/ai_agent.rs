//! The agent: a model at work on the wiki in turns — reading pages and
//! proposing changes through tools — held to what its caller may read and
//! change, and writing nothing itself.

use crate::harness::{Server, USER_PASSWORD};
use axum::Json;
use axum::routing::post;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

const EDNA: &str = "edna@springfield.k12.us";

fn call(id: &str, name: &str, args: Value) -> Value {
    json!({ "id": id, "type": "function", "function": { "name": name, "arguments": args.to_string() } })
}

/// A model that plays a script, one turn per request, and keeps what it
/// was sent.
async fn scripted(turns: Vec<Value>) -> (String, Arc<Mutex<Vec<Value>>>) {
    let heard = Arc::new(Mutex::new(Vec::new()));
    let kept = heard.clone();
    let turns = Arc::new(turns);
    let app = axum::Router::new().route(
        "/v1/chat/completions",
        post(move |Json(body): Json<Value>| {
            let heard = kept.clone();
            let turns = turns.clone();
            async move {
                let n = {
                    let mut h = heard.lock().unwrap();
                    h.push(body);
                    h.len() - 1
                };
                let message = turns
                    .get(n)
                    .cloned()
                    .unwrap_or(json!({ "role": "assistant", "content": "done" }));
                Json(json!({ "choices": [{ "message": message }] }))
            }
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{at}/v1"), heard)
}

#[tokio::test]
async fn the_agent_reads_and_proposes_but_writes_nothing() {
    let s = Server::start_with_ai().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, before) = edna.get("/api/pages").await;
    let (_, rows_before) = edna.get("/api/collections/_page_trip4b/records").await;

    let turns = vec![
        json!({ "role": "assistant", "content": null, "tool_calls": [call("c1", "read_page", json!({ "page": "trip4b" }))] }),
        json!({ "role": "assistant", "content": null, "tool_calls": [
            call("c2", "propose_new_page", json!({ "ref": "new-1", "name": "The dinosaurs", "blocks": [{ "type": "h2", "text": "What we will see" }, { "type": "html", "text": "<b>no</b>" }], "why": "a page for the hall" })),
            call("c3", "propose_page_text", json!({ "page": "new-1", "mode": "append", "blocks": [{ "type": "text", "text": "T. rex is the star." }], "why": "more" })),
            call("c4", "propose_rows", json!({ "table": "_page_trip4b", "rows": [{ "slip": "Sent home", "nonsense": 1 }], "why": "a row" })),
        ]}),
        json!({ "role": "assistant", "content": "I proposed a page on the dinosaurs and a row." }),
    ];
    let (base, heard) = scripted(turns).await;
    let (status, _) = s
        .admin()
        .put(
            "/api/ai",
            &json!({ "provider": "openai", "base_url": base, "model": "llama3" }),
        )
        .await;
    assert_eq!(status, 200);

    let (status, got) = edna
        .post(
            "/api/pages/trip4b/agent",
            &json!({ "prompt": "Plan the trip's pages" }),
        )
        .await;
    assert_eq!(status, 200, "{got}");
    assert_eq!(
        got["summary"],
        "I proposed a page on the dinosaurs and a row."
    );
    let proposals = got["proposals"].as_array().unwrap();
    let kinds: Vec<&str> = proposals
        .iter()
        .filter_map(|p| p["kind"].as_str())
        .collect();
    assert_eq!(kinds, vec!["page", "text", "rows"], "{got}");
    assert_eq!(
        proposals[0]["blocks"].as_array().unwrap().len(),
        1,
        "no HTML from a model"
    );
    assert_eq!(
        proposals[1]["page"], "new-1",
        "text for a page it proposed, by its ref"
    );
    assert_eq!(
        proposals[2]["rows"],
        json!([{ "slip": "Sent home" }]),
        "the table's own fields only"
    );
    let steps = got["steps"].as_array().unwrap();
    assert_eq!(steps.len(), 4);

    // The model heard back the page it read.
    // A copy: the lock is not held across the awaits below.
    let heard = heard.lock().unwrap().clone();
    let second = heard[1]["messages"].to_string();
    assert!(
        second.contains("Museum trip"),
        "read_page answered with the page"
    );
    drop(heard);

    // Nothing written.
    let (_, after) = edna.get("/api/pages").await;
    assert_eq!(
        before["items"].as_array().unwrap().len(),
        after["items"].as_array().unwrap().len()
    );
    let (_, rows_after) = edna.get("/api/collections/_page_trip4b/records").await;
    assert_eq!(rows_before["totalItems"], rows_after["totalItems"]);
}

#[tokio::test]
async fn only_an_editor_sets_the_agent_to_work() {
    let s = Server::start_with_ai().await;
    s.seed_school().await;
    let lisa = s
        .login("users", "lisa@springfield.k12.us", USER_PASSWORD)
        .await;
    let (status, _) = lisa
        .post("/api/pages/trip4b/agent", &json!({ "prompt": "hello" }))
        .await;
    assert_eq!(status, 403);
}

/// Watched, the agent's steps come as they are taken — a line of JSON each
/// — and its answer last.
#[tokio::test]
async fn the_agent_is_watched_step_by_step() {
    let s = Server::start_with_ai().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let turns = vec![
        json!({ "role": "assistant", "content": null, "tool_calls": [call("c1", "read_page", json!({ "page": "trip4b" }))] }),
        json!({ "role": "assistant", "content": null, "tool_calls": [call("c2", "search_pages", json!({ "query": "trip" }))] }),
        json!({ "role": "assistant", "content": "Nothing to change." }),
    ];
    let (base, _) = scripted(turns).await;
    s.admin()
        .put(
            "/api/ai",
            &json!({ "provider": "openai", "base_url": base, "model": "llama3" }),
        )
        .await;

    let response = reqwest::Client::new()
        .post(format!("{}/api/pages/trip4b/agent", s.base))
        .bearer_auth(edna.token())
        .header("Accept", "application/x-ndjson")
        .json(&json!({ "prompt": "look around" }))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 200);
    assert!(
        response.headers()["content-type"]
            .to_str()
            .unwrap()
            .starts_with("application/x-ndjson")
    );
    let body = response.text().await.unwrap();
    let lines: Vec<Value> = body
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    let kinds: Vec<&str> = lines.iter().filter_map(|l| l["type"].as_str()).collect();
    assert_eq!(kinds, vec!["step", "step", "done"], "{body}");
    assert_eq!(lines[0]["step"]["tool"], "read_page");
    assert_eq!(lines[1]["step"]["tool"], "search_pages");
    assert_eq!(lines[2]["summary"], "Nothing to change.");

    // A model that is not there is an error line, not a hang.
    s.admin()
        .put(
            "/api/ai",
            &json!({ "provider": "openai", "base_url": "http://127.0.0.1:9/v1", "model": "x" }),
        )
        .await;
    let body = reqwest::Client::new()
        .post(format!("{}/api/pages/trip4b/agent", s.base))
        .bearer_auth(edna.token())
        .header("Accept", "application/x-ndjson")
        .json(&json!({ "prompt": "look around" }))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert!(body.contains("\"type\":\"error\""), "{body}");
}

/// Blocks taken off a page: proposed by their ids, refused when they are
/// the whole page or not there, and nothing written either way.
#[tokio::test]
async fn the_agent_proposes_taking_blocks_off_a_page() {
    let s = Server::start_with_ai().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, page) = edna.get("/api/pages/trip4b").await;
    let blocks = page["blocks"].as_array().unwrap().clone();
    let first = blocks[0]["id"].as_str().unwrap().to_string();
    let last = blocks[blocks.len() - 1]["id"].as_str().unwrap().to_string();

    let turns = vec![
        json!({ "role": "assistant", "content": null, "tool_calls": [
            call("c1", "propose_remove_blocks", json!({ "page": "trip4b", "from": first, "to": first, "why": "the heading is said twice" })),
            call("c2", "propose_remove_blocks", json!({ "page": "trip4b", "from": first, "to": last, "why": "all of it" })),
            call("c3", "propose_remove_blocks", json!({ "page": "trip4b", "from": "nope", "why": "not there" })),
        ]}),
        json!({ "role": "assistant", "content": "I proposed taking the first block off." }),
    ];
    let (base, _) = scripted(turns).await;
    s.admin()
        .put(
            "/api/ai",
            &json!({ "provider": "openai", "base_url": base, "model": "llama3" }),
        )
        .await;

    let (status, got) = edna
        .post(
            "/api/pages/trip4b/agent",
            &json!({ "prompt": "tidy the top" }),
        )
        .await;
    assert_eq!(status, 200, "{got}");
    let oks: Vec<bool> = got["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["ok"].as_bool().unwrap())
        .collect();
    assert_eq!(
        oks,
        vec![true, false, false],
        "the whole page and a block that is not there are refused: {got}"
    );
    let p = got["proposals"].as_array().unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!(p[0]["kind"], "cut");
    assert_eq!(
        p[0]["removed"][0]["id"], first,
        "what would go, as it stands"
    );

    // Nothing written.
    let (_, after) = edna.get("/api/pages/trip4b").await;
    assert_eq!(after["blocks"].as_array().unwrap().len(), blocks.len());
}

/// The agent's other proposals: a table of its own, rows changed and
/// removed — each checked, and none written.
#[tokio::test]
async fn the_agent_makes_tables_and_changes_rows_only_as_proposals() {
    let s = Server::start_with_ai().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, rows) = edna.get("/api/collections/_page_trip4b/records").await;
    let row = rows["items"][0]["id"].as_str().unwrap().to_string();
    let slip = rows["items"][0]["slip"].clone();

    let turns = vec![
        json!({ "role": "assistant", "content": null, "tool_calls": [call("c1", "read_history", json!({ "page": "trip4b" }))] }),
        json!({ "role": "assistant", "content": null, "tool_calls": [
            call("c4", "propose_table", json!({ "page": "trip4b", "fields": [{ "name": "What", "type": "text" }, { "name": "done", "type": "bool" }], "rows": [{ "what": "Lunch", "done": false, "extra": 1 }], "why": "a list" })),
            call("c5", "propose_table", json!({ "page": "trip4b", "fields": [{ "name": "kind", "type": "select" }], "why": "no values" })),
            call("c6", "propose_row_changes", json!({ "table": "_page_trip4b", "update": [{ "id": row, "values": { "slip": "Signed", "nope": 1 } }], "delete": [row], "why": "tidy" })),
        ]}),
        json!({ "role": "assistant", "content": "Proposed." }),
    ];
    let (base, _) = scripted(turns).await;
    s.admin()
        .put(
            "/api/ai",
            &json!({ "provider": "openai", "base_url": base, "model": "llama3" }),
        )
        .await;

    let (status, got) = edna
        .post("/api/pages/trip4b/agent", &json!({ "prompt": "tidy up" }))
        .await;
    assert_eq!(status, 200, "{got}");
    let oks: Vec<bool> = got["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["ok"].as_bool().unwrap())
        .collect();
    assert_eq!(
        oks,
        vec![true, true, false, true],
        "the select without values is refused: {got}"
    );
    let p = got["proposals"].as_array().unwrap();
    assert_eq!(p[0]["kind"], "table");
    assert_eq!(
        p[0]["fields"][0]["name"], "what",
        "a column's name made plain"
    );
    assert_eq!(p[0]["rows"], json!([{ "what": "Lunch", "done": false }]));
    assert_eq!(p[1]["kind"], "row_changes");
    assert_eq!(p[1]["update"][0]["values"], json!({ "slip": "Signed" }));
    assert_eq!(
        p[1]["update"][0]["before"]["slip"], slip,
        "what it held, to compare and put back"
    );
    assert_eq!(p[1]["delete"][0]["id"], row);

    // Nothing written.
    let (_, trip) = edna.get("/api/pages/trip4b").await;
    assert_eq!(trip["tables"].as_array().unwrap().len(), 1);
    let (_, after) = edna.get("/api/collections/_page_trip4b/records").await;
    assert_eq!(after["items"][0]["slip"], slip);
}

/// A table a page grew can be taken away again — the way back from one the
/// agent made — but never the page's first.
#[tokio::test]
async fn a_pages_extra_table_can_be_removed_but_not_its_first() {
    let s = Server::start_with_ai().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, table) = edna
        .post(
            "/api/pages/trip4b/tables",
            &json!({ "fields": [{ "name": "what", "type": "text" }] }),
        )
        .await;
    assert_eq!(status, 201, "{table}");
    let name = table["collection"].as_str().unwrap().to_string();
    let status = edna
        .delete(&format!("/api/pages/trip4b/tables/{name}"))
        .await;
    assert_eq!(status, 204);
    let (_, trip) = edna.get("/api/pages/trip4b").await;
    assert_eq!(trip["tables"].as_array().unwrap().len(), 1);
    let status = edna.delete("/api/pages/trip4b/tables/_page_trip4b").await;
    assert_eq!(status, 400);
}

/// What the agent was asked is kept for the page: its editors see it again,
/// and whether it was applied — a reader does not.
#[tokio::test]
async fn the_agent_remembers_what_it_was_asked() {
    let s = Server::start_with_ai().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let lisa = s
        .login("users", "lisa@springfield.k12.us", USER_PASSWORD)
        .await;
    let turns = vec![
        json!({ "role": "assistant", "content": null, "tool_calls": [call("c1", "propose_page_text", json!({ "page": "trip4b", "mode": "append", "blocks": [{ "type": "text", "text": "Bring a hat." }], "why": "sun" }))] }),
        json!({ "role": "assistant", "content": "Added a line about hats." }),
    ];
    let (base, _) = scripted(turns).await;
    s.admin()
        .put(
            "/api/ai",
            &json!({ "provider": "openai", "base_url": base, "model": "llama3" }),
        )
        .await;

    let (status, got) = edna
        .post(
            "/api/pages/trip4b/agent",
            &json!({ "prompt": "Anything about the sun?" }),
        )
        .await;
    assert_eq!(status, 200, "{got}");
    let run = got["run"].as_str().unwrap().to_string();

    let (status, runs) = edna.get("/api/pages/trip4b/agent/runs").await;
    assert_eq!(status, 200);
    let items = runs["items"].as_array().unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(
        items[0]["prompt"], "Anything about the sun?",
        "what was asked, not what the model was told"
    );
    assert_eq!(items[0]["summary"], "Added a line about hats.");
    assert_eq!(items[0]["proposals"][0]["kind"], "text");
    assert_eq!(items[0]["applied"], 0);

    let (status, _) = edna
        .patch(
            &format!("/api/pages/trip4b/agent/runs/{run}"),
            &json!({ "applied": 1 }),
        )
        .await;
    assert_eq!(status, 204);
    let (_, runs) = edna.get("/api/pages/trip4b/agent/runs").await;
    assert_eq!(runs["items"][0]["applied"], 1);
    let (status, _) = edna
        .patch(
            &format!("/api/pages/trip4b/agent/runs/{run}"),
            &json!({ "undone": true }),
        )
        .await;
    assert_eq!(status, 204);
    let (_, runs) = edna.get("/api/pages/trip4b/agent/runs").await;
    assert_eq!(runs["items"][0]["undone"], true);

    let (status, _) = lisa.get("/api/pages/trip4b/agent/runs").await;
    assert_eq!(
        status, 403,
        "a reader does not see what the page's editors asked"
    );
}

#[tokio::test]
async fn the_agent_reads_a_page_by_its_sections_and_proposes_colours() {
    let s = Server::start_with_ai().await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let blocks = json!([
        { "id": "h1", "type": "h2", "text": "The idea" },
        { "id": "a", "type": "text", "text": "One." },
        { "id": "h2", "type": "h3", "text": "Why it mattered" },
        { "id": "b", "type": "text", "text": "Two." },
        { "id": "c", "type": "callout", "text": "Three.", "emoji": "💡" },
        { "id": "h3", "type": "h2", "text": "After" },
        { "id": "d", "type": "text", "text": "Four." }
    ]);
    let (status, _) = edna
        .patch(
            "/api/pages/trip4b",
            &json!({ "blocks": blocks, "look": { "palette": ["#112233", "#445566", "#778899"] } }),
        )
        .await;
    assert_eq!(status, 200);

    let turns = vec![
        json!({ "role": "assistant", "content": null, "tool_calls": [call("c1", "read_page", json!({ "page": "trip4b" }))] }),
        json!({ "role": "assistant", "content": null, "tool_calls": [
            call("c2", "propose_colours", json!({ "page": "trip4b", "changes": [{ "block": "b", "colour": "c1" }, { "block": "c", "colour": "c2" }], "why": "the section's paragraphs" })),
            call("c3", "propose_colours", json!({ "page": "trip4b", "changes": [{ "block": "d", "colour": "c3" }], "why": "past the palette" })),
        ]}),
        json!({ "role": "assistant", "content": "Coloured the section." }),
    ];
    let (base, heard) = scripted(turns).await;
    s.admin()
        .put(
            "/api/ai",
            &json!({ "provider": "openai", "base_url": base, "model": "llama3" }),
        )
        .await;
    let (status, got) = edna
        .post(
            "/api/pages/trip4b/agent",
            &json!({ "prompt": "Colour every paragraph under Why it mattered" }),
        )
        .await;
    assert_eq!(status, 200, "{got}");

    // It read the page as sections: the heading, and the blocks under it.
    // A copy: the lock is not held across the awaits below.
    let heard = heard.lock().unwrap().clone();
    let read: Value = heard[1]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|m| m["role"] == "tool")
        .map(|m| serde_json::from_str(m["content"].as_str().unwrap()).unwrap())
        .unwrap();
    let why = read["outline"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["heading"] == "Why it mattered")
        .unwrap();
    assert_eq!(why["blocks"], json!(["b", "c"]), "{read}");
    let the_idea = read["outline"]
        .as_array()
        .unwrap()
        .iter()
        .find(|o| o["heading"] == "The idea")
        .unwrap();
    assert_eq!(
        the_idea["blocks"],
        json!(["a", "b", "c"]),
        "a section takes in its subsections: {read}"
    );
    assert_eq!(read["palette_colours"], 3);
    let c = read["blocks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|b| b["id"] == "c")
        .unwrap();
    assert_eq!(c["section"], "Why it mattered");
    assert_eq!(c["emoji"], "💡");

    // One proposal; the other, past the palette's three, refused.
    let proposals = got["proposals"].as_array().unwrap();
    assert_eq!(proposals.len(), 1, "{got}");
    assert_eq!(proposals[0]["kind"], "colours");
    assert_eq!(proposals[0]["changes"][0]["block"], "b");
    assert_eq!(proposals[0]["changes"][0]["colour"], "c1");
    assert_eq!(proposals[0]["changes"][1]["text"], "Three.");
    assert_eq!(got["steps"][2]["ok"], false, "{got}");

    // Nothing written; and the palette kept with the page.
    let (_, page) = edna.get("/api/pages/trip4b").await;
    assert!(
        page["blocks"]
            .as_array()
            .unwrap()
            .iter()
            .all(|b| b.get("color").is_none())
    );
    assert_eq!(
        page["look"]["palette"],
        json!(["#112233", "#445566", "#778899"])
    );
}

/// An app's own tools: named by `agent-tools.js` in its bundle, offered to
/// the model beside sluurp's, run as the caller — answering what they read,
/// or proposing what the wiki knows how to apply.
#[tokio::test]
async fn an_app_brings_agent_tools_of_its_own() {
    const HOST: &str = "school.example.com";
    let s = Server::start_with_ai().await;
    s.seed_school().await;

    let dir = crate::harness::scratch_dir("sluurp-agent-tools");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.html"), "<h1>school</h1>").unwrap();
    std::fs::write(
        dir.join("agent-tools.js"),
        r#"
export const rule = "@request.auth.id != null";
const TOOLS = [
  { name: "read_terms", description: "The school's terms.", input: { type: "object", properties: {} } },
  { name: "propose_note", description: "A note at the end of a page.", input: { type: "object", required: ["page"], properties: { page: { type: "string" } } } },
  { name: "read_page", description: "A name sluurp already uses.", input: { type: "object", properties: {} } },
  { name: "propose_nonsense", description: "A kind the wiki does not know.", input: { type: "object", properties: {} } },
];
export default async function (ctx) {
  const { tool, args = {}, page } = ctx.body ?? {};
  if (!tool) return TOOLS;
  if (tool === "read_terms") return { read: ["Autumn", "Spring", "Summer"] };
  if (tool === "propose_note") {
    return { propose: { kind: "text", page: args.page ?? page, mode: "append", blocks: [{ type: "text", text: "Written by the school's own tool." }], why: "because" } };
  }
  if (tool === "propose_nonsense") return { propose: { kind: "mischief", page: "trip4b" } };
  throw new Error("no tool " + tool);
}
"#,
    )
    .unwrap();
    let now = sluurp::sys::Sys::production().clock.now();
    let manifest = sluurp::bundles::push(s.control().await.as_ref(), &dir, None, now.clone())
        .await
        .unwrap();
    sluurp::bundles::deploy(
        s.control().await.as_ref(),
        "prod",
        &manifest.id,
        "test",
        now.clone(),
    )
    .await
    .unwrap();
    s.control()
        .await
        .put_app(sluurp::apps::App {
            name: "school".into(),
            project: "default".into(),
            channel: "prod".into(),
            host: Some(HOST.into()),
            signups: Default::default(),
            created_at: now,
        })
        .await
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    let turns = vec![
        json!({ "role": "assistant", "content": null, "tool_calls": [
            call("c1", "read_terms", json!({})),
            call("c2", "propose_note", json!({ "page": "trip4b" })),
            call("c3", "propose_nonsense", json!({})),
        ]}),
        json!({ "role": "assistant", "content": "Proposed a note." }),
    ];
    let (base, heard) = scripted(turns).await;
    s.admin()
        .put(
            "/api/ai",
            &json!({ "provider": "openai", "base_url": base, "model": "llama3" }),
        )
        .await;

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let at_school = s.login("users", EDNA, USER_PASSWORD).await.with_host(HOST);
    let (status, got) = at_school
        .post(
            "/api/pages/trip4b/agent",
            &json!({ "prompt": "use the school's tools" }),
        )
        .await;
    assert_eq!(status, 200, "{got}");

    // Offered: the app's tools, and not one that takes a name sluurp uses.
    let offered = heard.lock().unwrap()[0]["tools"].to_string();
    assert!(
        offered.contains("read_terms") && offered.contains("propose_note"),
        "{offered}"
    );
    assert_eq!(
        offered.matches(r#""name":"read_page""#).count(),
        1,
        "the app cannot take a name sluurp already uses"
    );
    drop(heard);

    let oks: Vec<bool> = got["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["ok"].as_bool().unwrap())
        .collect();
    assert_eq!(
        oks,
        vec![true, true, false],
        "a kind the wiki does not know is refused: {got}"
    );
    let p = got["proposals"].as_array().unwrap();
    assert_eq!(p.len(), 1);
    assert_eq!(p[0]["kind"], "text");
    assert_eq!(
        p[0]["page_name"], "Museum trip — 4B",
        "named for the teacher, as sluurp's own are"
    );

    // Nothing written.
    let (_, page) = edna.get("/api/pages/trip4b").await;
    let words = page["blocks"].as_array().unwrap().iter().any(|b| {
        b["text"]
            .as_str()
            .is_some_and(|t| t.contains("school's own tool"))
    });
    assert!(!words, "a proposal is not a change");
}

/// Talking, not drafting: the conversation goes to the model as turns, in
/// order and alternating, and its answer comes back as words. Nobody signed
/// out gets to spend the school's model.
#[tokio::test]
async fn a_conversation_with_the_model_is_sent_as_turns() {
    let s = Server::start_with_ai().await;
    s.seed_school().await;
    let (base, heard) = scripted(vec![
        json!({ "role": "assistant", "content": "Photosynthesis turns light into sugar." }),
    ])
    .await;
    let (status, _) = s
        .admin()
        .put(
            "/api/ai",
            &json!({ "provider": "openai", "base_url": base, "model": "llama3" }),
        )
        .await;
    assert_eq!(status, 200);

    let (status, _) = s
        .anon()
        .post(
            "/api/ai/chat",
            &json!({ "turns": [{ "role": "user", "text": "hi" }] }),
        )
        .await;
    assert_eq!(status, 401, "signed out, no model");

    let lisa = s
        .login("users", "lisa@springfield.k12.us", USER_PASSWORD)
        .await;
    let (status, got) = lisa
        .post(
            "/api/ai/chat",
            &json!({
                "system": "You help pupils with homework.",
                "turns": [
                    { "role": "assistant", "text": "a greeting nobody asked for" },
                    { "role": "user", "text": "What is photosynthesis?" },
                    { "role": "user", "text": "In one line." }
                ]
            }),
        )
        .await;
    assert_eq!(status, 200, "{got}");
    assert_eq!(got["text"], "Photosynthesis turns light into sugar.");

    // A copy: the lock is not held across the awaits below.
    let heard = heard.lock().unwrap().clone();
    let messages = heard[0]["messages"].as_array().unwrap();
    assert_eq!(messages[0]["role"], "system");
    assert_eq!(messages[0]["content"], "You help pupils with homework.");
    // A history that opened with the model is trimmed to start with a
    // person, and two of theirs in a row are one turn.
    assert_eq!(messages.len(), 2, "{messages:?}");
    assert_eq!(messages[1]["role"], "user");
    assert_eq!(
        messages[1]["content"],
        "What is photosynthesis?\n\nIn one line."
    );
}

/// A school can cap how many questions one person puts to the assistant in
/// a day, so one class cannot spend a shared quota; the answer past the cap
/// says so rather than failing, and administrators are not counted.
#[tokio::test]
async fn a_person_has_a_daily_share_of_questions() {
    let s = Server::start_with_ai().await;
    s.seed_school().await;
    let (base, heard) = scripted(vec![]).await;
    let (status, _) = s
        .admin()
        .put("/api/ai", &json!({ "provider": "openai", "base_url": base, "model": "llama3", "daily_per_person": 2 }))
        .await;
    assert_eq!(status, 200);
    let ask = json!({ "turns": [{ "role": "user", "text": "hi" }] });

    let lisa = s
        .login("users", "lisa@springfield.k12.us", USER_PASSWORD)
        .await;
    for _ in 0..2 {
        let (status, got) = lisa.post("/api/ai/chat", &ask).await;
        assert_eq!(status, 200, "{got}");
        assert_eq!(got["text"], "done");
    }
    let (status, got) = lisa.post("/api/ai/chat", &ask).await;
    assert_eq!(status, 200, "{got}");
    assert_eq!(got["limit"], 2, "{got}");
    assert!(got["message"].as_str().unwrap().contains('2'), "{got}");
    assert_eq!(
        heard.lock().unwrap().len(),
        2,
        "the third never reached the model"
    );

    // Somebody else still has theirs.
    let bart = s
        .login("users", "bart@springfield.k12.us", USER_PASSWORD)
        .await;
    let (_, got) = bart.post("/api/ai/chat", &ask).await;
    assert_eq!(got["text"], "done", "{got}");
}

/// Asked for lines, the answer comes as it is written — each piece a
/// `delta`, then the answer with all of it — from a model that streams in
/// the OpenAI shape.
#[tokio::test]
async fn an_answer_can_stream_as_it_is_written() {
    let s = Server::start_with_ai().await;
    s.seed_school().await;
    let app = axum::Router::new().route(
        "/v1/chat/completions",
        post(|Json(body): Json<Value>| async move {
            assert_eq!(body["stream"], true, "asked to stream");
            let piece = |t: &str| {
                format!(
                    "data: {}\n\n",
                    json!({ "choices": [{ "delta": { "content": t } }] })
                )
            };
            let text = format!("{}{}data: [DONE]\n\n", piece("Photo"), piece("synthesis."));
            (
                [(axum::http::header::CONTENT_TYPE, "text/event-stream")],
                text,
            )
        }),
    );
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let at = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    s.admin()
        .put("/api/ai", &json!({ "provider": "openai", "base_url": format!("http://{at}/v1"), "model": "llama3" }))
        .await;

    let lisa = s
        .login("users", "lisa@springfield.k12.us", USER_PASSWORD)
        .await;
    let token = lisa.token().to_string();
    let got = reqwest::Client::new()
        .post(format!("{}/api/ai/chat", s.base))
        .bearer_auth(token)
        .header("Accept", "application/x-ndjson")
        .json(&json!({ "turns": [{ "role": "user", "text": "What is it?" }] }))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let lines: Vec<Value> = got.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(lines.iter().filter(|l| l["type"] == "delta").count(), 2, "{got}");
    assert_eq!(lines.last().unwrap()["text"], "Photosynthesis.", "{got}");
}
