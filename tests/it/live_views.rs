//! Server-rendered views that update over a live connection.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;
use sluurp::apps::App;
use sluurp::live::{Patch, Rendered};

const EDNA: &str = "edna@springfield.k12.us";
const HOST: &str = "school.example.com";

async fn deploy(s: &Server, views: &[(&str, &str)]) {
    let dir = crate::harness::scratch_dir("sluurp-view");
    std::fs::create_dir_all(dir.join("views")).unwrap();
    std::fs::write(dir.join("index.html"), "<h1>school</h1>").unwrap();
    for (name, source) in views {
        std::fs::write(dir.join("views").join(format!("{name}.js")), source).unwrap();
    }

    let control = s.control().await;
    let manifest = sluurp::bundles::push(control.as_ref(), &dir, None, now())
        .await
        .unwrap();
    sluurp::bundles::deploy(control.as_ref(), "prod", &manifest.id, "test", now())
        .await
        .unwrap();
    control
        .put_app(App {
            name: "school".into(),
            project: "default".into(),
            channel: "prod".into(),
            host: Some(HOST.into()),
            signups: Default::default(),
            created_at: now(),
        })
        .await
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

fn now() -> String {
    sluurp::sys::Sys::production().clock.now()
}

const COUNTER: &str = r#"
export const rule = "";
export function mount() { return { count: 0, label: "clicks" }; }
export function render(state, html) {
  return html`<p>${state.label}: <b>${state.count}</b></p>`;
}
export function handle(event, payload, state) {
  if (event === "bump") return { ...state, count: state.count + (payload.by ?? 1) };
  if (event === "relabel") return { ...state, label: payload.value };
  return state;
}
"#;

// ------------------------------------------------------------- diffing

#[test]
fn only_changed_slots_travel() {
    let before = Rendered {
        statics: vec!["<p>".into(), ": <b>".into(), "</b></p>".into()],
        dynamics: vec!["clicks".into(), "0".into()],
    };
    let after = Rendered {
        dynamics: vec!["clicks".into(), "1".into()],
        ..before.clone()
    };

    // The label did not change, so it is not sent — that is the entire point
    // of splitting statics from dynamics.
    match after
        .diff(&before)
        .expect("a change should produce a patch")
    {
        Patch::Dynamics { changed } => {
            assert_eq!(changed.len(), 1, "{changed:?}");
            assert_eq!(changed.get(&1).map(String::as_str), Some("1"));
        }
        other => panic!("expected a slot patch, got {other:?}"),
    }
}

#[test]
fn an_unchanged_render_sends_nothing() {
    let rendered = Rendered {
        statics: vec!["<p>".into(), "</p>".into()],
        dynamics: vec!["same".into()],
    };
    assert!(rendered.diff(&rendered.clone()).is_none());
}

#[test]
fn a_different_template_replaces_rather_than_patches() {
    // A view that branches produces different statics, and slot indices no
    // longer mean the same thing — patching them would scramble the page.
    let before = Rendered {
        statics: vec!["<p>".into(), "</p>".into()],
        dynamics: vec!["loading".into()],
    };
    let after = Rendered {
        statics: vec!["<ul><li>".into(), "</li></ul>".into()],
        dynamics: vec!["done".into()],
    };

    match after.diff(&before).expect("a patch") {
        Patch::Replace { html } => assert_eq!(html, "<ul><li>done</li></ul>"),
        other => panic!("expected a replacement, got {other:?}"),
    }
}

#[test]
fn assembling_interleaves_statics_and_dynamics() {
    let rendered = Rendered {
        statics: vec!["<b>".into(), "</b> is ".into(), "".into()],
        dynamics: vec!["Edna".into(), "42".into()],
    };
    assert_eq!(rendered.to_html(), "<b>Edna</b> is 42");
}

// ------------------------------------------------------------- mounting

#[tokio::test]
async fn mounting_renders_the_initial_state() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(&s, &[("counter", COUNTER)]).await;

    let (status, body) = s
        .anon()
        .with_host(HOST)
        .post("/api/live/counter", &json!({}))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["html"], "<p>clicks: <b>0</b></p>");
    assert!(body["session"].as_str().is_some_and(|s| !s.is_empty()));

    // The client is given the split, not just the document, so it can apply
    // slot patches without asking for the template again.
    assert_eq!(body["statics"].as_array().unwrap().len(), 3);
    assert_eq!(body["dynamics"][0], "clicks");
    assert_eq!(body["dynamics"][1], "0");
}

const OPENS_ON: &str = r#"
export const rule = "";
export function mount(ctx, params) { return { day: params?.day ?? "any day" }; }
export function render(state, html) { return html`<p>${state.day}</p>`; }
"#;

#[tokio::test]
async fn a_view_opens_on_what_the_page_asks_for() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(&s, &[("day", OPENS_ON)]).await;
    let client = s.anon().with_host(HOST);

    let (status, asked) = client
        .post(
            "/api/live/day",
            &json!({ "params": { "day": "2026-09-14" } }),
        )
        .await;
    assert_eq!(status, 200, "{asked}");
    assert_eq!(asked["html"], "<p>2026-09-14</p>");

    // Without params the view chooses, as it always has.
    let (_, unasked) = client.post("/api/live/day", &json!({})).await;
    assert_eq!(unasked["html"], "<p>any day</p>");
}

#[tokio::test]
async fn an_event_updates_the_state_it_is_given() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(&s, &[("counter", COUNTER)]).await;

    let client = s.anon().with_host(HOST);
    let (_, mounted) = client.post("/api/live/counter", &json!({})).await;
    let session = mounted["session"].as_str().unwrap();

    let (status, body) = client
        .post(
            "/api/live/counter/event",
            &json!({ "session": session, "event": "bump", "payload": { "by": 5 } }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["changed"], true);

    // State persisted on the server: a second event builds on the first.
    let (_, body) = client
        .post(
            "/api/live/counter/event",
            &json!({ "session": session, "event": "bump", "payload": {} }),
        )
        .await;
    assert_eq!(body["changed"], true, "{body}");

    // Re-mounting is a fresh session, which proves the first one was real
    // rather than the count living in the request.
    let (_, remounted) = client.post("/api/live/counter", &json!({})).await;
    assert_eq!(remounted["html"], "<p>clicks: <b>0</b></p>");
}

const TALLY: &str = r#"
export const rule = "";
export function mount() { return { count: 0 }; }
export function render(state, html) { return html`<p>${state.count}</p>`; }
export function handle(event, payload, state) {
  if (event === "add") return { count: state.count + 1 };
  if (event === "expect" && state.count !== payload.n) {
    throw new Error(`count is ${state.count}, not ${payload.n}`);
  }
  return state;
}
"#;

#[tokio::test]
async fn events_sent_together_are_all_applied() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(&s, &[("tally", TALLY)]).await;

    let client = s.anon().with_host(HOST);
    let (_, mounted) = client.post("/api/live/tally", &json!({})).await;
    let session = mounted["session"].as_str().unwrap().to_string();

    // Twenty at once, as a person clicking quickly sends them. Each is
    // handled from the state before it, so without one-at-a-time handling
    // most of them would be lost.
    let add = json!({ "session": session, "event": "add", "payload": {} });
    let adds = (0..20).map(|_| client.post("/api/live/tally/event", &add));
    for (status, body) in futures::future::join_all(adds).await {
        assert_eq!(status, 200, "{body}");
    }

    let (status, body) = client
        .post(
            "/api/live/tally/event",
            &json!({ "session": session, "event": "expect", "payload": { "n": 20 } }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
}

#[tokio::test]
async fn an_event_that_changes_nothing_reports_so() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(&s, &[("counter", COUNTER)]).await;

    let client = s.anon().with_host(HOST);
    let (_, mounted) = client.post("/api/live/counter", &json!({})).await;
    let session = mounted["session"].as_str().unwrap();

    let (status, body) = client
        .post(
            "/api/live/counter/event",
            &json!({ "session": session, "event": "unknown", "payload": {} }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["changed"], false, "an unhandled event still patched");
}

#[tokio::test]
async fn a_patch_arrives_on_the_event_stream() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(&s, &[("counter", COUNTER)]).await;

    let client = s.anon().with_host(HOST);
    let (_, mounted) = client.post("/api/live/counter", &json!({})).await;
    let session = mounted["session"].as_str().unwrap().to_string();

    let mut stream = client
        .subscribe_raw(&format!("/api/live/counter/events?session={session}"))
        .await;
    assert_eq!(stream.next_event().await.0, "attached");

    client
        .post(
            "/api/live/counter/event",
            &json!({ "session": session, "event": "bump", "payload": { "by": 3 } }),
        )
        .await;

    let (kind, patch) = stream.next_event().await;
    assert_eq!(kind, "patch");
    assert_eq!(patch["kind"], "dynamics");
    // Only the count moved; the label was not re-sent.
    assert_eq!(patch["d"].as_object().unwrap().len(), 1, "{patch}");
    assert_eq!(patch["d"]["1"], "3");
}

// -------------------------------------------------------------- safety

const EMPTY_RAW: &str = r#"
export const rule = "";
export function mount() { return {}; }
export function render(state, html) { return html`<p>${raw("")}</p>`; }
"#;

#[tokio::test]
async fn empty_raw_markup_renders_as_nothing() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(&s, &[("empty", EMPTY_RAW)]).await;
    let (_, body) = s
        .anon()
        .with_host(HOST)
        .post("/api/live/empty", &json!({}))
        .await;
    assert_eq!(body["html"], "<p></p>", "{body}");
}

#[tokio::test]
async fn interpolated_values_are_escaped() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "greet",
            r#"
        export const rule = "";
        export function mount() { return { name: "<script>alert(1)</script>" }; }
        export function render(state, html) { return html`<p>${state.name}</p>`; }
        "#,
        )],
    )
    .await;

    let (status, body) = s
        .anon()
        .with_host(HOST)
        .post("/api/live/greet", &json!({}))
        .await;
    assert_eq!(status, 200, "{body}");

    // A value carrying markup is text, not markup — escaping happens in the
    // tag function so a view author cannot forget it.
    let html = body["html"].as_str().unwrap();
    assert!(!html.contains("<script>"), "{html}");
    assert!(html.contains("&lt;script&gt;"), "{html}");
}

#[tokio::test]
async fn a_view_obeys_its_rule() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "private",
            r#"
        export const rule = "@request.auth.id != null";
        export function mount() { return {}; }
        export function render(state, html) { return html`<p>secret</p>`; }
        "#,
        )],
    )
    .await;

    let (status, _) = s
        .anon()
        .with_host(HOST)
        .post("/api/live/private", &json!({}))
        .await;
    assert_eq!(status, 403);

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna
        .with_host(HOST)
        .post("/api/live/private", &json!({}))
        .await;
    assert_eq!(status, 200, "{body}");
}

#[tokio::test]
async fn a_session_cannot_be_driven_by_someone_else() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(&s, &[("counter", COUNTER)]).await;

    // Edna mounts; knowing the session id must not be enough for anyone else.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, mounted) = edna
        .with_host(HOST)
        .post("/api/live/counter", &json!({}))
        .await;
    let session = mounted["session"].as_str().unwrap();

    let (status, body) = s
        .anon()
        .with_host(HOST)
        .post(
            "/api/live/counter/event",
            &json!({ "session": session, "event": "bump", "payload": {} }),
        )
        .await;
    assert_eq!(status, 401, "{body}");
}

#[tokio::test]
async fn an_unknown_session_is_reported_rather_than_ignored() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(&s, &[("counter", COUNTER)]).await;

    let (status, _) = s
        .anon()
        .with_host(HOST)
        .post(
            "/api/live/counter/event",
            &json!({ "session": "nosuchsession", "event": "bump", "payload": {} }),
        )
        .await;
    assert_eq!(status, 404, "the client needs to know to re-mount");
}

#[tokio::test]
async fn a_view_name_cannot_escape_the_views_directory() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(&s, &[("counter", COUNTER)]).await;

    for name in ["..%2F..%2Findex", "..", "nested%2Fpath"] {
        let (status, _) = s
            .anon()
            .with_host(HOST)
            .post(&format!("/api/live/{name}"), &json!({}))
            .await;
        assert_eq!(status, 404, "{name} resolved to something");
    }
}

#[tokio::test]
async fn a_view_can_read_collections_as_the_caller() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "register",
            r#"
        export const rule = "@request.auth.id != null";
        export function mount(ctx) {
          const page = ctx.collection("absences").list({ perPage: 100 });
          return { total: page.totalItems };
        }
        export function render(state, html) {
          return html`<p>${state.total} absences</p>`;
        }
        "#,
        )],
    )
    .await;

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna
        .with_host(HOST)
        .post("/api/live/register", &json!({}))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["html"], "<p>3 absences</p>");
}
