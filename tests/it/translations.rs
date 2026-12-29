//! Translations: a table beside i18n.json, sessions that publish all at once.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;

const EDNA: &str = "edna@springfield.k12.us";
const HOOVER: &str = "hoover@springfield.k12.us";

const FILE: &str = r#"{
  "locales": ["en", "fr"],
  "hi": {
    "en": "Hi"
  }
}
"#;

async fn serving() -> (Server, std::path::PathBuf) {
    let dir = crate::harness::scratch_dir("sluurp-i18n");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("i18n.json"), FILE).unwrap();
    std::fs::write(dir.join("index.html"), "<h1>app</h1>").unwrap();
    let s = Server::start_with(sluurp::Config {
        public_dir: Some(dir.clone()),
        ..sluurp::Config::default()
    })
    .await;
    (s, dir)
}

/// Poll until `check` holds, for up to five seconds.
async fn eventually(mut check: impl AsyncFnMut() -> bool) -> bool {
    for _ in 0..50 {
        if check().await {
            return true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    false
}

#[tokio::test]
async fn a_session_is_invisible_until_applied_and_then_reaches_the_file() {
    let (s, dir) = serving().await;
    s.seed_school().await;
    let admin = s.admin();

    // Nobody without the role may open a session.
    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    let (status, _) = hoover
        .post("/api/i18n/sessions", &json!({ "name": "French" }))
        .await;
    assert_eq!(status, 403);

    // Given the role, a person may. (The school model's seed already makes Edna
    // a translator; granting it again is what an administrator would do.)
    let (_, users) = admin
        .get("/api/collections/users/records?filter=email%20%3D%20%22edna%40springfield.k12.us%22")
        .await;
    let id = users["items"][0]["id"].as_str().unwrap().to_string();
    let (status, body) = admin
        .patch(
            &format!("/api/collections/users/records/{id}"),
            &json!({ "roles": ["translator"] }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, session) = edna
        .post("/api/i18n/sessions", &json!({ "name": "French" }))
        .await;
    assert_eq!(status, 201, "{session}");
    let session = session["id"].as_str().unwrap().to_string();

    // A translator writes in a session, never straight to what users see.
    let (status, _) = edna
        .put(
            "/api/i18n/entries",
            &json!({ "key": "hi", "locale": "fr", "text": "Salut" }),
        )
        .await;
    assert_eq!(status, 403);
    let (status, body) = edna
        .put(
            "/api/i18n/entries",
            &json!({ "session": session, "key": "hi", "locale": "fr", "text": "Salut" }),
        )
        .await;
    assert_eq!(status, 200, "{body}");

    // Isolated: the page still gets the file as it was.
    let (_, served) = s.anon().get("/i18n.json").await;
    assert!(served["hi"].get("fr").is_none(), "a draft leaked: {served}");
    // Inside the session, the draft is there.
    let (_, inside) = edna.get(&format!("/api/i18n?session={session}")).await;
    assert_eq!(inside["table"]["hi"]["fr"], "Salut", "{inside}");
    // Without the session's id nobody sees it; the id is the preview link.
    let (_, outside) = s.anon().get("/api/i18n").await;
    assert!(outside["table"]["hi"].get("fr").is_none(), "{outside}");

    // Applied: published, served, and written into the file on disk.
    let (status, body) = edna
        .post(&format!("/api/i18n/sessions/{session}/apply"), &json!({}))
        .await;
    assert_eq!(status, 200, "{body}");
    let (_, served) = s.anon().get("/i18n.json").await;
    assert_eq!(served["hi"]["fr"], "Salut", "{served}");
    let on_disk = std::fs::read_to_string(dir.join("i18n.json")).unwrap();
    assert!(on_disk.contains("\"fr\": \"Salut\""), "{on_disk}");
    // In the file's own shape: the untouched parts as they were.
    assert!(
        on_disk.starts_with("{\n  \"locales\": [\"en\", \"fr\"],"),
        "{on_disk}"
    );

    // Final: an applied session takes no more drafts.
    let (status, _) = edna
        .put(
            "/api/i18n/entries",
            &json!({ "session": session, "key": "hi", "locale": "fr", "text": "Coucou" }),
        )
        .await;
    assert_eq!(status, 409);

    // And the other way: an edit to the file reaches the table.
    let edited = on_disk.replace("\"en\": \"Hi\"", "\"en\": \"Hello\"");
    std::fs::write(dir.join("i18n.json"), edited).unwrap();
    let anon = s.anon();
    assert!(
        eventually(async || {
            let (_, t) = anon.get("/api/i18n").await;
            t["table"]["hi"]["en"] == "Hello"
        })
        .await,
        "the file's edit did not reach the table"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_discarded_session_leaves_nothing_behind() {
    let (s, dir) = serving().await;
    let admin = s.admin();
    let (_, session) = admin
        .post("/api/i18n/sessions", &json!({ "name": "Try" }))
        .await;
    let session = session["id"].as_str().unwrap().to_string();
    admin
        .put(
            "/api/i18n/entries",
            &json!({ "session": session, "key": "bye", "locale": "en", "text": "Bye" }),
        )
        .await;
    let (status, body) = admin
        .post(&format!("/api/i18n/sessions/{session}/discard"), &json!({}))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["discarded"], 1);
    let (_, served) = s.anon().get("/i18n.json").await;
    assert!(served.get("bye").is_none(), "{served}");
    let (_, inside) = admin.get(&format!("/api/i18n?session={session}")).await;
    assert!(inside["table"].get("bye").is_none(), "{inside}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test]
async fn a_sessions_link_lets_anyone_help_but_not_publish() {
    let (s, dir) = serving().await;
    let admin = s.admin();
    let (_, session) = admin
        .post("/api/i18n/sessions", &json!({ "name": "Review" }))
        .await;
    let id = session["id"].as_str().unwrap().to_string();
    let link = session["link"].as_str().unwrap().to_string();
    assert!(link.starts_with(&format!("{id}.")), "{link}");

    // The id alone opens nothing; it is not the link.
    let guest = s.anon();
    let (status, _) = guest.get(&format!("/api/i18n?session={id}")).await;
    assert_eq!(status, 403);
    // A made-up signature neither.
    let (status, _) = guest.get(&format!("/api/i18n?link={id}.0000")).await;
    assert_eq!(status, 404);

    // The link: a guest sees the session and may write in it, as themselves.
    let (status, seen) = guest.get(&format!("/api/i18n?link={link}")).await;
    assert_eq!(status, 200, "{seen}");
    assert_eq!(seen["guest"], true);
    assert_eq!(seen["session"]["name"], "Review");
    let (status, body) = guest
        .put(
            "/api/i18n/entries",
            &json!({ "session": id, "link": link, "name": "Ana", "key": "hi", "locale": "en", "text": "Howdy" }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (_, seen) = guest.get(&format!("/api/i18n?link={link}")).await;
    assert_eq!(seen["table"]["hi"]["en"], "Howdy");
    assert_eq!(seen["drafts"][0]["by"], "Ana (guest)");
    // Only in that session: the link is no key to the published table.
    let (status, _) = guest
        .put(
            "/api/i18n/entries",
            &json!({ "session": "", "link": link, "key": "hi", "locale": "en", "text": "x" }),
        )
        .await;
    assert_eq!(status, 403);

    // Undoing works for a guest too, and says what is published.
    let (status, body) = guest
        .send_json(
            reqwest::Method::DELETE,
            "/api/i18n/entries",
            &json!({ "session": id, "link": link, "key": "hi", "locale": "en" }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["text"], "Hi");

    // Publishing is not a guest's to do.
    let (status, _) = guest
        .post(&format!("/api/i18n/sessions/{id}/apply"), &json!({}))
        .await;
    assert_eq!(status, 403);

    // And a closed session's link opens nothing.
    admin
        .post(&format!("/api/i18n/sessions/{id}/discard"), &json!({}))
        .await;
    let (status, _) = guest.get(&format!("/api/i18n?link={link}")).await;
    assert_eq!(status, 404);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file read in whole is announced once, as a nudge to read the table
/// again — not once per row, which froze every page listening. A small
/// change is still announced row by row.
#[tokio::test]
async fn a_large_sync_is_announced_once_and_a_small_one_row_by_row() {
    let (s, dir) = serving().await;
    let admin = s.admin();
    // The first sync, of the file as it started, has run.
    assert!(
        eventually(async || admin.get("/api/i18n").await.1["table"]["hi"]["en"] == "Hi").await,
        "the file was never read"
    );
    let mut stream = admin.subscribe("_translations").await;
    assert_eq!(stream.next_event().await.0, "connected");

    let mut big = serde_json::Map::new();
    big.insert("locales".into(), json!(["en", "fr"]));
    big.insert("hi".into(), json!({ "en": "Hi" }));
    for n in 0..30 {
        big.insert(
            format!("word{n}"),
            json!({ "en": format!("Word {n}"), "fr": format!("Mot {n}") }),
        );
    }
    std::fs::write(
        dir.join("i18n.json"),
        serde_json::to_string_pretty(&big).unwrap(),
    )
    .unwrap();
    let (kind, event) = loop {
        let got = stream.next_event().await;
        if got.0 == "record" {
            break got;
        }
    };
    assert_eq!(kind, "record");
    assert!(
        event["record"].get("key").is_none(),
        "one nudge, not a row: {event}"
    );
    assert!(
        stream.try_next_event().await.is_none(),
        "and nothing after it"
    );

    big.insert("hi".into(), json!({ "en": "Hello" }));
    std::fs::write(
        dir.join("i18n.json"),
        serde_json::to_string_pretty(&big).unwrap(),
    )
    .unwrap();
    let (_, event) = stream.next_event().await;
    assert_eq!(event["record"]["key"], "hi", "{event}");
    assert_eq!(event["record"]["text"], "Hello");
}
