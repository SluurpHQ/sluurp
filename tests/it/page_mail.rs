//! Email about pages: a publish told to whoever read the page, an answer to
//! the note it answers — right away, or in the day's letter — to those who
//! asked for it, and to nobody else.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;
use sluurp::mail::{Letter, Recorded};
use std::sync::Arc;

async fn school() -> (Server, Arc<Recorded>) {
    let mailer = Recorded::new();
    let sys = sluurp::sys::Sys::deterministic().with_mailer(mailer.clone());
    let s = Server::start_with_pages_sys(sys).await;
    s.seed_school().await;
    let (status, body) = s
        .admin()
        .post("/api/mail", &json!({ "host": "smtp.example.com", "port": 587, "from": "pages@springfield.k12.us", "baseUrl": "https://school.example.com" }))
        .await;
    assert_eq!(status, 200, "{body}");
    (s, mailer)
}

/// What was sent to `to` — sent after the answer, so waited for a moment.
async fn to(mailer: &Recorded, to: &str, n: usize) -> Vec<Letter> {
    // Sent from a queue: soon, not at once.
    for _ in 0..250 {
        let got: Vec<Letter> = mailer.sent().into_iter().filter(|l| l.to == to).collect();
        if got.len() >= n {
            return got;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    mailer.sent().into_iter().filter(|l| l.to == to).collect()
}

#[tokio::test]
async fn a_publish_and_an_answer_are_emailed_to_who_asked() {
    let (s, mailer) = school().await;
    let edna = s
        .login("users", "edna@springfield.k12.us", USER_PASSWORD)
        .await;
    let lisa = s
        .login("users", "lisa@springfield.k12.us", USER_PASSWORD)
        .await;

    let (_, pref) = lisa.get("/api/pages/mail").await;
    assert_eq!(pref, json!({ "mode": "off", "usable": true }));
    let (status, pref) = lisa.put("/api/pages/mail", &json!({ "mode": "now" })).await;
    assert_eq!(status, 200, "{pref}");
    assert_eq!(pref["mode"], "now");
    let (status, _) = lisa
        .put("/api/pages/mail", &json!({ "mode": "hourly" }))
        .await;
    assert_eq!(status, 400);

    // Read by her: a publish is news to her, told with what changed.
    lisa.post("/api/pages/trip4b/seen", &json!({})).await;
    edna.patch(
        "/api/pages/trip4b",
        &json!({ "blocks": [{ "id": "b1", "type": "text", "text": "We leave at nine." }] }),
    )
    .await;
    let (status, _) = edna
        .post(
            "/api/pages/trip4b/publish",
            &json!({ "changelog": "The time we leave." }),
        )
        .await;
    assert_eq!(status, 200);
    let got = to(&mailer, "lisa@springfield.k12.us", 1).await;
    assert_eq!(got.len(), 1, "{got:?}");
    assert!(got[0].subject.contains("published"), "{}", got[0].subject);
    assert!(
        got[0].body.contains("The time we leave."),
        "{}",
        got[0].body
    );
    assert!(
        got[0]
            .body
            .contains("https://school.example.com/#/pages/trip4b:changes"),
        "{}",
        got[0].body
    );
    assert!(
        to(&mailer, "edna@springfield.k12.us", 1).await.is_empty(),
        "not the publisher, who did not ask either"
    );

    // Her note answered: told as an answer.
    let (status, note) = lisa
        .post(
            "/api/pages/trip4b/notes",
            &json!({ "block": "b1", "quote": "nine", "body": "Is it nine sharp?" }),
        )
        .await;
    assert_eq!(status, 201, "{note}");
    edna.post(
        "/api/pages/trip4b/notes",
        &json!({ "block": "b1", "reply_to": note["id"], "body": "Sharp." }),
    )
    .await;
    let got = to(&mailer, "lisa@springfield.k12.us", 2).await;
    assert_eq!(got.len(), 2, "{got:?}");
    assert!(
        got[1].subject.contains("answered your note"),
        "{}",
        got[1].subject
    );
    assert!(
        got[1].body.contains("> Is it nine sharp?") && got[1].body.contains("Sharp."),
        "{}",
        got[1].body
    );
}

#[tokio::test]
async fn the_days_letter_gathers_what_happened() {
    let (s, mailer) = school().await;
    let edna = s
        .login("users", "edna@springfield.k12.us", USER_PASSWORD)
        .await;
    let lisa = s
        .login("users", "lisa@springfield.k12.us", USER_PASSWORD)
        .await;
    lisa.put("/api/pages/mail", &json!({ "mode": "daily" }))
        .await;
    lisa.post("/api/pages/trip4b/seen", &json!({})).await;
    edna.post("/api/pages/trip4b/publish", &json!({ "changelog": "One." }))
        .await;
    edna.post("/api/pages/trip4b/publish", &json!({ "changelog": "Two." }))
        .await;
    let admin = s.admin();
    // Told from a queue: both lines in the day's letter before it is sent.
    for _ in 0..100 {
        let (_, out) = admin.post("/api/sql", &json!({ "sql": "SELECT count(*) FROM _pages_mail_queue" })).await;
        if out["rows"][0][0] == json!(2) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    assert!(mailer.sent().is_empty(), "nothing until the day's letter");

    let (_, jobs) = admin.get("/api/crons").await;
    assert!(jobs.to_string().contains("job:default:pages/digests"), "{jobs}");
    let (status, run) = admin
        .post("/api/crons/job:default:pages%2Fdigests/run", &json!({}))
        .await;
    assert_eq!(status, 200, "{run}");
    let got = to(&mailer, "lisa@springfield.k12.us", 1).await;
    assert_eq!(got.len(), 1);
    assert!(got[0].subject.starts_with("2 "), "{}", got[0].subject);
    assert_eq!(
        got[0].body.matches("#/pages/trip4b:changes").count(),
        2,
        "{}",
        got[0].body
    );

    // Sent once.
    admin
        .post("/api/crons/job:default:pages%2Fdigests/run", &json!({}))
        .await;
    assert_eq!(to(&mailer, "lisa@springfield.k12.us", 2).await.len(), 1);
}
