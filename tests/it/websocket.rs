//! The socket, end to end.
//!
//! What it carries that the SSE stream cannot: writes without a second round
//! trip, presence, and messages nobody wants stored. What matters is that
//! none of it is a way around a rule — a socket is a different way in, not a
//! different set of permissions.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;

const EDNA: &str = "edna@springfield.k12.us";
const HOOVER: &str = "hoover@springfield.k12.us";
const MARGE: &str = "marge@springfield.k12.us";
const HOOVER_ID: &str = "elizabethhoov";

async fn conversation(s: &Server, kind: &str, members: &[&str]) -> String {
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna
        .post(
            "/api/conversations",
            &json!({ "kind": kind, "subject": "Staff room", "members": members }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    body["id"].as_str().unwrap().to_string()
}

#[tokio::test]
async fn a_socket_says_who_it_thinks_you_are() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let mut socket = edna.socket(&[]).await;
    let ready = socket.next_of("ready").await;
    // The token travelled in the query, because a browser cannot put a
    // header on a handshake. It is verified the same way regardless.
    assert_eq!(ready["identity"], "ednakrabappel");

    let mut anonymous = s.anon().socket(&[]).await;
    let ready = anonymous.next_of("ready").await;
    assert_eq!(ready["identity"], json!(null));
}

#[tokio::test]
async fn a_write_over_a_socket_obeys_the_same_rules() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;

    // `absences.create` needs an authenticated caller, and a socket is not
    // a way around that.
    let mut anonymous = s.anon().socket(&["absences"]).await;
    anonymous.next_of("ready").await;
    anonymous
        .write(
            "absences",
            json!({
                "class": "class4a0000000",
                "user": "bartsimpson00",
                "date": "2026-09-30T00:00:00Z",
                "first_half": true
            }),
        )
        .await;
    let refusal = anonymous.next_of("error").await;
    assert!(
        !refusal["message"].as_str().unwrap_or_default().is_empty(),
        "{refusal}"
    );

    // And nothing was written.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, page) = edna.get("/api/collections/absences/records").await;
    assert_eq!(page["totalItems"], 3, "{page}");
}

#[tokio::test]
async fn a_record_written_anywhere_reaches_a_subscribed_socket() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let mut socket = edna.socket(&["absences"]).await;
    socket.next_of("ready").await;

    // Written over HTTP by somebody else entirely.
    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    let (status, _) = hoover
        .post(
            "/api/collections/absences/records",
            &json!({
                "class": "class4a0000000",
                "user": "milhousevanho",
                "date": "2026-09-30T00:00:00Z",
                "first_half": true
            }),
        )
        .await;
    assert_eq!(status, 201);

    let event = socket.next_of("record").await;
    assert_eq!(event["action"], "create");
    assert_eq!(event["collection"], "absences");
    assert_eq!(event["record"]["user"], "milhousevanho");
}

#[tokio::test]
async fn a_subscription_does_not_leak_other_collections() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let mut socket = edna.socket(&["absences"]).await;
    socket.next_of("ready").await;

    s.admin()
        .patch(
            "/api/collections/classes/records/class4a0000000",
            &json!({ "name": "4A-renamed" }),
        )
        .await;

    assert!(
        socket
            .quiet_for(std::time::Duration::from_millis(400))
            .await,
        "a write to another collection reached the socket"
    );
}

#[tokio::test]
async fn joining_a_conversation_needs_membership() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let id = conversation(&s, "channel", &[HOOVER_ID]).await;

    // Marge is not in it. A topic is authorised by membership, which no view
    // rule could express — so this is the check that has to be right.
    let marge = s.login("users", MARGE, USER_PASSWORD).await;
    let mut socket = marge.socket(&[]).await;
    socket.next_of("ready").await;
    socket.join(&format!("conversation:{id}")).await;

    let refusal = socket.next_of("error").await;
    assert!(
        refusal["message"]
            .as_str()
            .unwrap_or_default()
            .contains(&id),
        "{refusal}"
    );
}

#[tokio::test]
async fn presence_says_who_is_in_the_room() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let id = conversation(&s, "channel", &[HOOVER_ID]).await;
    let topic = format!("conversation:{id}");

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let mut first = edna.socket(&[]).await;
    first.next_of("ready").await;
    first.join(&topic).await;

    let alone = first.next_of("presence").await;
    assert_eq!(alone["members"].as_array().unwrap().len(), 1);

    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    let mut second = hoover.socket(&[]).await;
    second.next_of("ready").await;
    second.join(&topic).await;

    // Everybody already in the room is told, not just the one arriving.
    let both = first.next_of("presence").await;
    assert_eq!(both["members"].as_array().unwrap().len(), 2, "{both}");

    second.leave(&topic).await;
    let after = first.next_of("presence").await;
    assert_eq!(after["members"].as_array().unwrap().len(), 1, "{after}");
}

#[tokio::test]
async fn a_typing_notice_reaches_the_room_and_stops_there() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let id = conversation(&s, "channel", &[HOOVER_ID]).await;
    let topic = format!("conversation:{id}");

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let mut sender = edna.socket(&[]).await;
    sender.next_of("ready").await;
    sender.join(&topic).await;
    sender.next_of("presence").await;

    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    let mut listener = hoover.socket(&[]).await;
    listener.next_of("ready").await;
    listener.join(&topic).await;
    listener.next_of("presence").await;

    sender.emit(&topic, "typing", json!({})).await;

    let heard = listener.next_of("emit").await;
    assert_eq!(heard["event"], "typing");
    assert_eq!(heard["from"], "ednakrabappel");
    assert_eq!(heard["topic"], topic);
}

#[tokio::test]
async fn a_socket_cannot_type_into_a_room_it_never_joined() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let id = conversation(&s, "channel", &[HOOVER_ID]).await;
    let topic = format!("conversation:{id}");

    // Edna is a member and could join — but has not, and membership of the
    // room is what an emit is checked against.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let mut socket = edna.socket(&[]).await;
    socket.next_of("ready").await;
    socket.emit(&topic, "typing", json!({})).await;

    let refusal = socket.next_of("error").await;
    assert!(
        refusal["message"]
            .as_str()
            .unwrap_or_default()
            .contains("not in"),
        "{refusal}"
    );
}

#[tokio::test]
async fn a_message_posted_over_http_reaches_a_joined_socket() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let id = conversation(&s, "channel", &[HOOVER_ID]).await;

    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    let mut socket = hoover.socket(&[]).await;
    socket.next_of("ready").await;
    socket.join(&format!("conversation:{id}")).await;
    socket.next_of("presence").await;

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, _) = edna
        .post(
            &format!("/api/conversations/{id}/messages"),
            &json!({ "body": "Slips are due Friday" }),
        )
        .await;
    assert_eq!(status, 201);

    // A phone on the REST API and a desktop on a socket see the same thing.
    let heard = socket.next_of("message").await;
    assert_eq!(heard["message"]["body"], "Slips are due Friday");
    assert_eq!(heard["message"]["author"], "ednakrabappel");
}

#[tokio::test]
async fn a_malformed_message_does_not_close_the_socket() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let mut socket = edna.socket(&["absences"]).await;
    socket.next_of("ready").await;

    socket.join("not-a-topic").await;
    let refusal = socket.next_of("error").await;
    assert!(
        refusal["message"]
            .as_str()
            .unwrap_or_default()
            .contains("topic"),
        "{refusal}"
    );

    // Still up. A chat that drops the connection because one frame was wrong
    // looks broken while it is working.
    socket.join("conversation:nope").await;
    socket.next_of("error").await;
}

/// A new password ends every session at once: each page the person has open is told, before its next request.
#[tokio::test]
async fn a_new_password_signs_out_every_open_page() {
    let s = Server::start().await;
    s.seed_school().await;
    let here = s.login("users", EDNA, USER_PASSWORD).await;
    let mut socket = here.socket(&[]).await;
    socket.next_of("ready").await;
    let elsewhere = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = elsewhere.patch("/api/collections/users/records/ednakrabappel", &json!({ "password": "a brand new one" })).await;
    assert_eq!(status, 200, "{body}");
    let told = socket.next_of("message").await;
    assert_eq!(told["message"]["type"], "signed-out", "{told}");
    // And the old session is over.
    let (status, _) = here.get("/api/collections/users/records/ednakrabappel").await;
    assert_eq!(status, 401);
}
