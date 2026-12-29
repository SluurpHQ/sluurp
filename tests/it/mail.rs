//! Telling somebody who is not looking.
//!
//! The message is in the application; the email says there is one. What is
//! worth testing is who is chosen and who is spared, because a notification
//! feature that tells people about things they are already reading is one
//! everybody turns off.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;
use sluurp::mail::Recorded;
use std::sync::Arc;

const EDNA: &str = "edna@springfield.k12.us";
const HOOVER: &str = "hoover@springfield.k12.us";

const HOOVER_ID: &str = "elizabethhoov";
const MARGE_ID: &str = "marjesimpson0";

/// A server whose mail is recorded rather than sent.
async fn with_mail() -> (Server, Arc<Recorded>) {
    let mailer = Recorded::new();
    let s =
        Server::start_with_plugins_sys(&["conversations"], sluurp::sys::Sys::deterministic().with_mailer(mailer.clone())).await;
    s.seed_school().await;

    let (status, body) = s
        .admin()
        .post(
            "/api/mail",
            &json!({
                "host": "smtp.example.com",
                "port": 587,
                "from": "school@springfield.k12.us",
                "fromName": "Springfield Elementary",
                "baseUrl": "https://school.example.com",
            }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    (s, mailer)
}

/// A conversation started by Edna, with the given members.
async fn started(s: &Server, kind: &str, members: &[&str]) -> String {
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna
        .post(
            "/api/conversations",
            &json!({ "kind": kind, "subject": "Field trip", "members": members }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    body["id"].as_str().unwrap().to_string()
}

async fn say(s: &Server, id: &str, what: &str) {
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna
        .post(
            &format!("/api/conversations/{id}/messages"),
            &json!({ "body": what }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    // Sending is queued, so the message returns before the mail is handed
    // over: waited for until no queue has work left, however busy the machine.
    settled(s).await;
}

/// Every task queued so far done: what was to be mailed, mailed.
async fn settled(s: &Server) {
    let admin = s.admin();
    let mut stats = serde_json::Value::Null;
    for _ in 0..200 {
        (_, stats) = admin.get("/api/admin/tasks").await;
        let busy = stats["queues"].as_object().into_iter().flatten().any(|(_, q)| q["pending"].as_i64().unwrap_or(0) + q["running"].as_i64().unwrap_or(0) > 0);
        if !busy {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("the mail queue did not empty in ten seconds: {stats}");
}

#[tokio::test]
async fn a_thread_notifies_everybody_but_its_author() {
    let (s, mailer) = with_mail().await;
    let id = started(&s, "thread", &[HOOVER_ID, MARGE_ID]).await;
    say(&s, &id, "Permission slips are due Friday.").await;

    let sent = mailer.sent();
    assert_eq!(sent.len(), 2, "{sent:?}");

    let to: Vec<&str> = sent.iter().map(|l| l.to.as_str()).collect();
    assert!(to.contains(&HOOVER));
    assert!(to.contains(&"marge@springfield.k12.us"));
    // Being emailed about your own message is absurd.
    assert!(!to.contains(&EDNA), "the author was notified: {to:?}");
}

#[tokio::test]
async fn a_notification_says_what_it_is_about_and_where_to_go() {
    let (s, mailer) = with_mail().await;
    let id = started(&s, "thread", &[HOOVER_ID]).await;
    say(&s, &id, "Permission slips are due Friday.\nSecond line.").await;

    let letter = mailer.sent().pop().expect("one letter");
    assert!(letter.subject.contains("Field trip"), "{}", letter.subject);

    // Who it is from, in words rather than as an address.
    assert!(letter.body.contains("Edna Krabappel"), "{}", letter.body);
    // One line of it, not the whole thing.
    assert!(letter.body.contains("Permission slips are due Friday."));
    assert!(!letter.body.contains("Second line"), "{}", letter.body);

    // The link, from the configured base rather than from the request.
    assert!(
        letter
            .body
            .contains("https://school.example.com/#/messages"),
        "{}",
        letter.body
    );
    // And the sentence that stops a reply going nowhere.
    assert!(letter.body.contains("not read"), "{}", letter.body);
}

#[tokio::test]
async fn a_chat_room_does_not_send_mail() {
    let (s, mailer) = with_mail().await;
    let id = started(&s, "channel", &[HOOVER_ID, MARGE_ID]).await;
    say(&s, &id, "Morning all").await;

    // A channel is a room people are in. Emailing every message in one is
    // how a notification feature teaches everybody to filter it.
    assert!(mailer.sent().is_empty(), "{:?}", mailer.sent());
}

#[tokio::test]
async fn nothing_is_sent_without_a_mail_server() {
    let mailer = Recorded::new();
    let s =
        Server::start_with_plugins_sys(&["conversations"], sluurp::sys::Sys::deterministic().with_mailer(mailer.clone())).await;
    s.seed_school().await;

    // No settings at all, which is the default and a perfectly good way to
    // run.
    let id = started(&s, "thread", &[HOOVER_ID]).await;
    say(&s, &id, "Nobody hears this").await;
    assert!(mailer.sent().is_empty(), "{:?}", mailer.sent());
}

#[tokio::test]
async fn somebody_with_the_conversation_open_is_not_emailed_about_it() {
    let (s, mailer) = with_mail().await;
    let id = started(&s, "thread", &[HOOVER_ID, MARGE_ID]).await;

    // Hoover is watching: a socket joined to the conversation's topic.
    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    let mut socket = hoover.socket(&["messages"]).await;
    socket.join(&format!("conversation:{id}")).await;
    tokio::time::sleep(std::time::Duration::from_millis(1000)).await;

    say(&s, &id, "Slips are due Friday").await;

    let sent = mailer.sent();
    let to: Vec<&str> = sent.iter().map(|l| l.to.as_str()).collect();
    // Telling somebody about a message they are looking at is the kind of
    // thing that makes people turn notifications off.
    assert!(!to.contains(&HOOVER), "notified a watcher: {to:?}");
    assert!(to.contains(&"marge@springfield.k12.us"), "{to:?}");
}

#[tokio::test]
async fn somebody_in_the_app_on_another_page_is_told_there_rather_than_by_mail() {
    let (s, mailer) = with_mail().await;
    let id = started(&s, "thread", &[HOOVER_ID, MARGE_ID]).await;

    // Hoover has the application open on some other page: a socket, joined
    // to nothing at all. This is the case the room-membership rule got
    // wrong — an email about a message that is about to appear on screen.
    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    let mut socket = hoover.socket(&[]).await;
    socket.next_of("ready").await;
    tokio::time::sleep(std::time::Duration::from_millis(1000)).await;

    say(&s, &id, "Slips are due Friday").await;

    let sent = mailer.sent();
    let to: Vec<&str> = sent.iter().map(|l| l.to.as_str()).collect();
    assert!(
        !to.contains(&HOOVER),
        "emailed somebody who is here: {to:?}"
    );
    // Marge is not in the application, so she is told the only way left.
    assert!(to.contains(&"marge@springfield.k12.us"), "{to:?}");

    // And the half that earns it: the message reaches them where they are,
    // without having joined the conversation's topic.
    let heard = socket.next_of("message").await;
    assert_eq!(heard["message"]["body"], "Slips are due Friday");
}

#[tokio::test]
async fn closing_the_tab_puts_somebody_back_in_reach_of_mail() {
    let (s, mailer) = with_mail().await;
    let id = started(&s, "thread", &[HOOVER_ID]).await;

    {
        let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
        let mut socket = hoover.socket(&[]).await;
        socket.next_of("ready").await;
        tokio::time::sleep(std::time::Duration::from_millis(1000)).await;
        say(&s, &id, "While you were here").await;
        assert!(mailer.sent().is_empty(), "{:?}", mailer.sent());
    }

    // Gone. Presence that outlives the socket would mean somebody who shut
    // their laptop is never told about anything again.
    tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    say(&s, &id, "After you left").await;

    let sent = mailer.sent();
    assert_eq!(sent.len(), 1, "{sent:?}");
    assert_eq!(sent[0].to, HOOVER);
}

#[tokio::test]
async fn a_password_is_stored_and_never_handed_back() {
    let (s, _) = with_mail().await;

    let (status, body) = s
        .admin()
        .post("/api/mail", &json!({ "password": "hunter2" }))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["hasPassword"], true);
    assert!(body.get("password").is_none(), "{body}");

    // Saving a form that never showed the password keeps it, rather than
    // clearing it because the field came back empty.
    let (_, body) = s
        .admin()
        .post("/api/mail", &json!({ "fromName": "Springfield" }))
        .await;
    assert_eq!(body["hasPassword"], true, "{body}");
    assert_eq!(body["fromName"], "Springfield");
}

#[tokio::test]
async fn starttls_is_on_unless_turned_off() {
    let (s, _) = with_mail().await;

    // The first save named no `tls`: STARTTLS stays on, as a relay on 587 needs.
    let (_, body) = s.admin().get("/api/mail").await;
    assert_eq!(body["tls"], true, "{body}");
    let (_, body) = s.admin().post("/api/mail", &json!({ "tls": false })).await;
    assert_eq!(body["tls"], false, "{body}");
    // Saving other fields leaves it as it was.
    let (_, body) = s.admin().post("/api/mail", &json!({ "fromName": "Springfield" })).await;
    assert_eq!(body["tls"], false, "{body}");
    let (_, body) = s.admin().post("/api/mail", &json!({ "tls": true })).await;
    assert_eq!(body["tls"], true, "{body}");
}

#[tokio::test]
async fn only_an_administrator_configures_mail() {
    let (s, _) = with_mail().await;

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, _) = edna.get("/api/mail").await;
    assert_eq!(status, 403);

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, _) = edna
        .post("/api/mail", &json!({ "host": "evil.example.com" }))
        .await;
    assert_eq!(status, 403);
}

#[tokio::test]
async fn a_test_message_goes_to_whoever_asked_for_it() {
    let (s, mailer) = with_mail().await;

    let (status, body) = s.admin().post("/api/mail/test", &json!({})).await;
    assert_eq!(status, 200, "{body}");

    let sent = mailer.sent();
    assert_eq!(sent.len(), 1);
    // The administrator's own address: finding out from the first real
    // notification means finding out from somebody who did not get one.
    assert_eq!(sent[0].to, crate::harness::ADMIN_EMAIL);
}
