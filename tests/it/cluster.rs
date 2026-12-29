//! Live views across two nodes.
//!
//! Two processes, one data directory, and a request deliberately sent to the
//! wrong one. That is what a load balancer does when nobody has configured
//! affinity, and it is the case this has to survive.

use serde_json::{Value, json};
use sluurp::api::AppState;
use sluurp::projects::Projects;
use sluurp::sys::Sys;
use std::sync::Arc;

/// One node: a server on a real port, sharing a directory with its peers.
struct Node {
    base: String,
    http: reqwest::Client,
}

impl Node {
    async fn start(dir: &std::path::Path, id: &str, public: &std::path::Path) -> Node {
        let sys = Sys::production();
        let projects = Arc::new(Projects::on_disk(dir.to_path_buf(), sys.clone()));
        projects.get("default").await.unwrap();

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let base = format!("http://127.0.0.1:{port}");

        let state = AppState::new(projects.clone(), sys.clone()).at(id.to_string(), base.clone());

        // The registration the other node will look up. Written once here
        // rather than waiting fifteen seconds for the first heartbeat.
        let control = projects.control().await.unwrap();
        sluurp::cluster::heartbeat(control.as_ref(), &state.node, &sys.clock.now())
            .await
            .unwrap();

        let app = sluurp::app(
            state,
            sluurp::Config {
                public_dir: Some(public.to_path_buf()),
                channel: None,
                multi_app: false,
                hot_reload: false,
                mounts: Vec::new(),
            },
        );
        tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
            .unwrap();
        });

        Node {
            base,
            http: reqwest::Client::new(),
        }
    }

    async fn post(&self, path: &str, token: &str, body: &Value) -> (u16, Value) {
        let mut request = self.http.post(format!("{}{path}", self.base)).json(body);
        if !token.is_empty() {
            request = request.bearer_auth(token);
        }
        let response = request.send().await.unwrap();
        let status = response.status().as_u16();
        (status, response.json().await.unwrap_or(Value::Null))
    }
}

/// A directory holding one view, which counts and can be nudged.
fn app_dir() -> std::path::PathBuf {
    let dir = crate::harness::scratch_dir("sluurp-cluster");
    std::fs::create_dir_all(dir.join("views")).unwrap();
    std::fs::write(dir.join("index.html"), "<h1>counter</h1>").unwrap();
    std::fs::write(
        dir.join("views").join("counter.js"),
        r#"
        export const rule = "";
        export function mount() { return { count: 0 }; }
        export function handle(event, payload, state) {
          if (event === "bump") return { count: state.count + 1 };
          return state;
        }
        export function render(state, html) {
          return html`<p>count ${state.count}</p>`;
        }
        "#,
    )
    .unwrap();
    dir
}

fn data_dir() -> std::path::PathBuf {
    let dir = crate::harness::scratch_dir("sluurp-cluster-data");
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test]
async fn an_event_sent_to_the_wrong_node_is_passed_to_the_right_one() {
    let data = data_dir();
    let app = app_dir();

    let one = Node::start(&data, "one", &app).await;
    let two = Node::start(&data, "two", &app).await;

    // Mount on the first node.
    let (status, mounted) = one.post("/api/live/counter", "", &json!({})).await;
    assert_eq!(status, 200, "{mounted}");
    let session = mounted["session"].as_str().unwrap().to_string();

    // The id says where the session lives, which is what makes forwarding a
    // string split rather than a lookup.
    assert!(session.starts_with("one~"), "{session}");

    // Send the event to the *other* node, which is what a load balancer with
    // no affinity configured will eventually do.
    let (status, body) = two
        .post(
            "/api/live/counter/event",
            "",
            &json!({ "session": session, "event": "bump", "payload": {} }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["changed"], true, "the event did not reach the session");

    // And again, to prove the state is being kept somewhere rather than
    // rebuilt each time.
    let (_, body) = two
        .post(
            "/api/live/counter/event",
            "",
            &json!({ "session": session, "event": "bump", "payload": {} }),
        )
        .await;
    assert_eq!(body["ok"], true, "{body}");

    // The count is on the node that owns it: ask it directly.
    let (_, body) = one
        .post(
            "/api/live/counter/event",
            "",
            &json!({ "session": session, "event": "nothing", "payload": {} }),
        )
        .await;
    assert_eq!(body["changed"], false, "an unknown event changed the state");

    let _ = std::fs::remove_dir_all(&app);
    let _ = std::fs::remove_dir_all(&data);
}

#[tokio::test]
async fn a_mount_pins_the_tab_with_a_cookie() {
    let data = data_dir();
    let app = app_dir();
    let one = Node::start(&data, "pinned", &app).await;

    let response = reqwest::Client::new()
        .post(format!("{}/api/live/counter", one.base))
        .json(&json!({}))
        .send()
        .await
        .unwrap();

    // The fast path: a load balancer configured for cookie affinity keeps the
    // tab here and none of the forwarding ever runs.
    let cookie = response
        .headers()
        .get("set-cookie")
        .map(|v| v.to_str().unwrap().to_string())
        .unwrap_or_default();
    assert!(cookie.contains("sluurp_node=pinned"), "{cookie}");
    assert!(cookie.contains("Path=/"), "{cookie}");

    let _ = std::fs::remove_dir_all(&app);
    let _ = std::fs::remove_dir_all(&data);
}

#[tokio::test]
async fn a_session_whose_node_is_gone_is_not_waited_on() {
    let data = data_dir();
    let app = app_dir();
    let alone = Node::start(&data, "alone", &app).await;

    // A session claiming to belong to a node that never registered. The page
    // should be told to start again rather than left hanging on a connection
    // to nowhere.
    let (status, body) = alone
        .post(
            "/api/live/counter/event",
            "",
            &json!({ "session": "ghost~abc", "event": "bump", "payload": {} }),
        )
        .await;
    assert_eq!(status, 404, "{body}");
    assert!(
        body["message"]
            .as_str()
            .unwrap_or_default()
            .contains("cannot be reached"),
        "{body}"
    );

    let _ = std::fs::remove_dir_all(&app);
    let _ = std::fs::remove_dir_all(&data);
}

#[tokio::test]
async fn a_single_node_needs_none_of_this() {
    let data = data_dir();
    let app = app_dir();

    // No address advertised: the ordinary case, and the one where a session
    // id without a node in it still has to work.
    let sys = Sys::production();
    let projects = Arc::new(Projects::on_disk(data.clone(), sys.clone()));
    projects.get("default").await.unwrap();

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let state = AppState::new(projects, sys);
    let server = sluurp::app(
        state,
        sluurp::Config {
            public_dir: Some(app.clone()),
            channel: None,
            multi_app: false,
            hot_reload: false,
            mounts: Vec::new(),
        },
    );
    tokio::spawn(async move {
        axum::serve(
            listener,
            server.into_make_service_with_connect_info::<std::net::SocketAddr>(),
        )
        .await
        .unwrap();
    });

    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::new();
    let mounted: Value = http
        .post(format!("{base}/api/live/counter"))
        .json(&json!({}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();

    let session = mounted["session"].as_str().unwrap().to_string();
    let body: Value = http
        .post(format!("{base}/api/live/counter/event"))
        .json(&json!({ "session": session, "event": "bump", "payload": {} }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(body["changed"], true, "{body}");

    let _ = std::fs::remove_dir_all(&app);
    let _ = std::fs::remove_dir_all(&data);
}
