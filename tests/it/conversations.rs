//! One primitive under both a chat and an inbox.
//!
//! The things worth testing are the ones a second implementation would get
//! wrong: that membership is the permission, that an unread count does not
//! count your own messages, that a read cursor only moves forward unless
//! somebody means it to go back, and that archiving is one person's opinion
//! rather than the conversation's.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;

const EDNA: &str = "edna@springfield.k12.us";
const HOOVER: &str = "hoover@springfield.k12.us";
const MARGE: &str = "marge@springfield.k12.us";

const EDNA_ID: &str = "ednakrabappel";
const HOOVER_ID: &str = "elizabethhoov";
const MARGE_ID: &str = "marjesimpson0";

/// A conversation between Edna and whoever else, started by Edna.
async fn started_by_edna(s: &Server, kind: &str, members: &[&str]) -> String {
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

/// One person's inbox, as a list.
async fn inbox(s: &Server, who: &str, query: &str) -> serde_json::Value {
    let client = s.login("users", who, USER_PASSWORD).await;
    let (status, body) = client.get(&format!("/api/conversations{query}")).await;
    assert_eq!(status, 200, "{body}");
    body
}

/// The entry for one conversation, found by id.
///
/// By id rather than by position: the seed ships conversations of its own,
/// and a test that reads `items[0]` is asserting about whichever one was
/// most recently spoken in.
fn entry<'a>(list: &'a serde_json::Value, id: &str) -> &'a serde_json::Value {
    list["items"]
        .as_array()
        .expect("items")
        .iter()
        .find(|item| item["id"] == id)
        .unwrap_or_else(|| panic!("{id} not in {list}"))
}

async fn say(s: &Server, who: &str, id: &str, what: &str) -> serde_json::Value {
    let speaker = s.login("users", who, USER_PASSWORD).await;
    let (status, body) = speaker
        .post(
            &format!("/api/conversations/{id}/messages"),
            &json!({ "body": what }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    body
}

#[tokio::test]
async fn a_conversation_is_only_visible_to_the_people_in_it() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let id = started_by_edna(&s, "channel", &[HOOVER_ID]).await;

    // A member sees it.
    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    let (status, body) = hoover.get(&format!("/api/conversations/{id}")).await;
    assert_eq!(status, 200, "{body}");

    // Somebody else does not — and is told it is missing rather than
    // forbidden, because "forbidden" would confirm it exists.
    let marge = s.login("users", MARGE, USER_PASSWORD).await;
    let (status, _) = marge.get(&format!("/api/conversations/{id}")).await;
    assert_eq!(status, 404);

    let marge = s.login("users", MARGE, USER_PASSWORD).await;
    let (status, _) = marge
        .post(
            &format!("/api/conversations/{id}/messages"),
            &json!({ "body": "let me in" }),
        )
        .await;
    assert_eq!(status, 404);

    // Not even a superuser's token makes somebody a member: this is not a
    // permission that escalates, it is a fact about who is in the room.
    let (status, _) = s.admin().get(&format!("/api/conversations/{id}")).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn the_person_starting_one_is_in_it() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    // Edna does not list herself.
    let id = started_by_edna(&s, "channel", &[HOOVER_ID]).await;

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna.get(&format!("/api/conversations/{id}")).await;
    assert_eq!(status, 200, "{body}");
    // Starting a conversation you are not part of is a broadcast, which is a
    // different thing.
    let members = body["members"].as_array().unwrap();
    assert!(members.iter().any(|m| m == EDNA_ID), "{body}");
}

#[tokio::test]
async fn an_unread_count_does_not_count_your_own_messages() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let id = started_by_edna(&s, "channel", &[HOOVER_ID]).await;

    say(&s, EDNA, &id, "Slips are due Friday").await;

    // Being told about your own message is absurd, and it is the commonest
    // way these counts end up wrong.
    let mine = inbox(&s, EDNA, "").await;
    assert_eq!(entry(&mine, &id)["unread"], 0, "{mine}");

    let theirs = inbox(&s, HOOVER, "").await;
    assert_eq!(entry(&theirs, &id)["unread"], 1, "{theirs}");
}

#[tokio::test]
async fn reading_it_clears_the_count_and_rewinding_brings_it_back() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let id = started_by_edna(&s, "channel", &[HOOVER_ID]).await;

    let first = say(&s, EDNA, &id, "one").await;
    say(&s, EDNA, &id, "two").await;

    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    assert_eq!(
        hoover
            .post(&format!("/api/conversations/{id}/read"), &json!({}))
            .await
            .0,
        204
    );

    let after = inbox(&s, HOOVER, "").await;
    assert_eq!(entry(&after, &id)["unread"], 0, "{after}");

    // Marking unread moves the cursor back to just before a message, which
    // makes it and everything after it unread again.
    let before_first = first["created_at"].as_str().unwrap().to_string();
    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    assert_eq!(
        hoover
            .post(
                &format!("/api/conversations/{id}/read"),
                &json!({ "through": "", "rewind": true }),
            )
            .await
            .0,
        204
    );

    let again = inbox(&s, HOOVER, "").await;
    assert_eq!(entry(&again, &id)["unread"], 2, "{again}");
    assert!(!before_first.is_empty());
}

#[tokio::test]
async fn a_stale_client_cannot_make_read_things_unread() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let id = started_by_edna(&s, "channel", &[HOOVER_ID]).await;
    say(&s, EDNA, &id, "one").await;

    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    hoover
        .post(&format!("/api/conversations/{id}/read"), &json!({}))
        .await;

    // A reconnecting tab reporting where it had got to an hour ago. Without
    // "forward only" this would undo the read every time.
    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    hoover
        .post(
            &format!("/api/conversations/{id}/read"),
            &json!({ "through": "2000-01-01T00:00:00Z" }),
        )
        .await;

    let after = inbox(&s, HOOVER, "").await;
    assert_eq!(entry(&after, &id)["unread"], 0, "{after}");
}

#[tokio::test]
async fn archiving_is_one_persons_opinion() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let id = started_by_edna(&s, "thread", &[HOOVER_ID]).await;

    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    assert_eq!(
        hoover
            .post(
                &format!("/api/conversations/{id}/archived"),
                &json!({ "archived": true }),
            )
            .await
            .0,
        204
    );

    // Gone from their list, asked for separately.
    let theirs = inbox(&s, HOOVER, "").await;
    assert!(
        !theirs["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == id.as_str()),
        "{theirs}"
    );

    let filed = inbox(&s, HOOVER, "?archived=true").await;
    assert_eq!(entry(&filed, &id)["archived"], true);

    // And still there for everybody else, which is the whole reason it lives
    // on the membership rather than on the conversation.
    let mine = inbox(&s, EDNA, "").await;
    assert_eq!(entry(&mine, &id)["archived"], false, "{mine}");
}

#[tokio::test]
async fn the_bin_is_its_own_shelf_and_gives_back_what_it_took() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let id = started_by_edna(&s, "thread", &[HOOVER_ID]).await;
    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    let listed = |list: &serde_json::Value| {
        list["items"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| item["id"] == id.as_str())
    };

    // Archived first, then binned: the bin wins, so it is in neither the
    // inbox nor the archive.
    let archive = format!("/api/conversations/{id}/archived");
    let bin = format!("/api/conversations/{id}/binned");
    hoover.post(&archive, &json!({ "archived": true })).await;
    assert_eq!(hoover.post(&bin, &json!({ "binned": true })).await.0, 204);

    assert!(!listed(&inbox(&s, HOOVER, "").await));
    assert!(!listed(&inbox(&s, HOOVER, "?archived=true").await));
    let binned = inbox(&s, HOOVER, "?binned=true").await;
    assert!(entry(&binned, &id)["binned"].as_str().is_some(), "{binned}");

    // Nobody else's bin is touched.
    assert!(listed(&inbox(&s, EDNA, "").await));

    // Taken out, it goes back where it was: the archive, not the inbox.
    hoover.post(&bin, &json!({ "binned": false })).await;
    assert!(!listed(&inbox(&s, HOOVER, "?binned=true").await));
    assert!(listed(&inbox(&s, HOOVER, "?archived=true").await));
}

#[tokio::test]
async fn a_chat_and_an_inbox_are_asked_for_separately() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let room = started_by_edna(&s, "channel", &[HOOVER_ID]).await;
    let thread = started_by_edna(&s, "thread", &[HOOVER_ID]).await;

    let channels = inbox(&s, EDNA, "?kind=channel").await;
    assert_eq!(entry(&channels, &room)["kind"], "channel");
    // Asking for channels does not hand back threads.
    assert!(
        channels["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["kind"] == "channel"),
        "{channels}"
    );

    let threads = inbox(&s, EDNA, "?kind=thread").await;
    assert_eq!(entry(&threads, &thread)["kind"], "thread");
    assert!(
        threads["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|item| item["kind"] == "thread"),
        "{threads}"
    );
}

#[tokio::test]
async fn the_most_recently_spoken_in_is_first() {
    // A real clock: this is a test about sequence, and the deterministic one
    // returns the same instant for every event.
    let s = Server::start_with_plugins_sys(&["conversations"], sluurp::sys::Sys::production()).await;
    s.seed_school().await;
    let quiet = started_by_edna(&s, "channel", &[HOOVER_ID]).await;
    let busy = started_by_edna(&s, "channel", &[HOOVER_ID]).await;

    say(&s, HOOVER, &quiet, "first").await;
    say(&s, HOOVER, &busy, "later").await;

    let list = inbox(&s, EDNA, "").await;
    let items = list["items"].as_array().unwrap();
    let place = |id: &str| items.iter().position(|item| item["id"] == id).unwrap();
    assert!(place(&busy) < place(&quiet), "{list}");
    // The preview a list shows, without a second request per row.
    assert_eq!(entry(&list, &busy)["latest"]["body"], "later");
}

#[tokio::test]
async fn a_transcript_pages_backwards() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let id = started_by_edna(&s, "channel", &[HOOVER_ID]).await;

    for n in 0..5 {
        say(&s, EDNA, &id, &format!("message {n}")).await;
    }

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, page) = edna
        .get(&format!("/api/conversations/{id}/messages?limit=2"))
        .await;
    assert_eq!(status, 200, "{page}");
    let items = page["items"].as_array().unwrap();
    // The *latest* two, oldest last, which is how a transcript is read.
    assert_eq!(items.len(), 2);
    assert_eq!(items[0]["body"], "message 3");
    assert_eq!(items[1]["body"], "message 4");

    let oldest = items[0]["id"].as_str().unwrap();
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, older) = edna
        .get(&format!(
            "/api/conversations/{id}/messages?limit=2&before={oldest}"
        ))
        .await;
    let items = older["items"].as_array().unwrap();
    assert_eq!(items[0]["body"], "message 1");
    assert_eq!(items[1]["body"], "message 2");
}

#[tokio::test]
async fn an_empty_message_is_refused() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let id = started_by_edna(&s, "channel", &[HOOVER_ID]).await;

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, _) = edna
        .post(
            &format!("/api/conversations/{id}/messages"),
            &json!({ "body": "   " }),
        )
        .await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn somebody_added_later_can_read_it_and_somebody_removed_cannot() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let id = started_by_edna(&s, "channel", &[HOOVER_ID]).await;
    say(&s, EDNA, &id, "before Marge arrived").await;

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    assert_eq!(
        edna.post(
            &format!("/api/conversations/{id}/members"),
            &json!({ "member": MARGE_ID }),
        )
        .await
        .0,
        204
    );

    // History is not hidden from somebody who joins: a conversation is a
    // record of what was said, not a stream you can only join live.
    let marge = s.login("users", MARGE, USER_PASSWORD).await;
    let (status, page) = marge
        .get(&format!("/api/conversations/{id}/messages"))
        .await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["items"][0]["body"], "before Marge arrived");

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    assert_eq!(
        edna.delete(&format!("/api/conversations/{id}/members/{MARGE_ID}"))
            .await,
        204
    );

    let marge = s.login("users", MARGE, USER_PASSWORD).await;
    let (status, _) = marge
        .get(&format!("/api/conversations/{id}/messages"))
        .await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn adding_somebody_twice_does_not_reset_what_they_have_read() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let id = started_by_edna(&s, "channel", &[HOOVER_ID]).await;
    say(&s, EDNA, &id, "one").await;

    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    hoover
        .post(&format!("/api/conversations/{id}/read"), &json!({}))
        .await;

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    edna.post(
        &format!("/api/conversations/{id}/members"),
        &json!({ "member": HOOVER_ID }),
    )
    .await;

    // Re-inviting somebody would otherwise mark the whole conversation
    // unread for them.
    let after = inbox(&s, HOOVER, "").await;
    assert_eq!(entry(&after, &id)["unread"], 0, "{after}");
}

#[tokio::test]
async fn conversations_need_somebody_signed_in() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;

    let (status, _) = s.anon().get("/api/conversations").await;
    assert_eq!(status, 401);

    let (status, _) = s
        .anon()
        .post("/api/conversations", &json!({ "members": [] }))
        .await;
    assert_eq!(status, 401);
}

/// Taking a message back: only its author may, it keeps its place and says
/// it was removed — its words gone from every answer — and undo puts it back
/// exactly as it was.
#[tokio::test]
async fn an_author_takes_a_message_back_and_can_undo_it() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let id = started_by_edna(&s, "channel", &[HOOVER_ID]).await;
    let said = say(&s, EDNA, &id, "Trip is on the 3rd").await;
    let message = said["id"].as_str().unwrap().to_string();
    let path = format!("/api/conversations/{id}/messages/{message}");

    // Somebody else's words are not theirs to unsay.
    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    assert_eq!(hoover.delete(&path).await, 403);

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    assert_eq!(edna.delete(&path).await, 204);

    let (_, got) = hoover
        .get(&format!("/api/conversations/{id}/messages"))
        .await;
    let items = got["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "it keeps its place");
    assert_eq!(items[0]["body"], "", "its words are not handed out");
    assert!(items[0]["deleted"].is_string(), "{got}");
    assert!(
        !got.to_string().contains("Trip is on"),
        "not anywhere in the answer"
    );

    // Undo, by its author only.
    let (status, _) = hoover.post(&format!("{path}/restore"), &json!({})).await;
    assert_eq!(status, 403);
    let (status, back) = edna.post(&format!("{path}/restore"), &json!({})).await;
    assert_eq!(status, 200, "{back}");
    assert_eq!(back["body"], "Trip is on the 3rd");
    let (_, got) = hoover
        .get(&format!("/api/conversations/{id}/messages"))
        .await;
    assert_eq!(got["items"][0]["body"], "Trip is on the 3rd");
    assert!(got["items"][0].get("deleted").is_none());
}

/// Everybody in a conversation can see how far the others have read — the
/// faces under the last message each has seen — and only them.
#[tokio::test]
async fn how_far_each_member_has_read_is_shown_to_the_members() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let id = started_by_edna(&s, "channel", &[HOOVER_ID]).await;
    let said = say(&s, EDNA, &id, "Coffee in ten").await;
    let created = said["created_at"].as_str().unwrap().to_string();

    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    let (status, _) = hoover
        .post(
            &format!("/api/conversations/{id}/read"),
            &json!({ "through": created }),
        )
        .await;
    assert_eq!(status, 204);

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, got) = edna.get(&format!("/api/conversations/{id}")).await;
    assert_eq!(status, 200, "{got}");
    assert_eq!(got["read"][HOOVER_ID], created, "{got}");
    assert_eq!(
        got["read"][EDNA_ID], created,
        "an author has read what they said"
    );

    let marge = s.login("users", MARGE, USER_PASSWORD).await;
    let (status, _) = marge.get(&format!("/api/conversations/{id}")).await;
    assert_ne!(status, 200, "not to anybody outside it");
    let _ = MARGE_ID;
}

/// A conversation somebody else started is a request until one answers it
/// or accepts it — and never to the one who started it.
#[tokio::test]
async fn a_conversation_somebody_else_started_is_a_request_until_answered_or_accepted() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let answered = started_by_edna(&s, "channel", &[HOOVER_ID]).await;
    let accepted = started_by_edna(&s, "channel", &[MARGE_ID]).await;
    say(&s, EDNA, &answered, "Hello").await;
    say(&s, EDNA, &accepted, "Hello").await;

    let list = inbox(&s, HOOVER, "?kind=channel").await;
    assert_eq!(entry(&list, &answered)["request"], true);
    let list = inbox(&s, EDNA, "?kind=channel").await;
    assert!(
        entry(&list, &answered).get("request").is_none(),
        "not to its starter"
    );

    say(&s, HOOVER, &answered, "Hi").await;
    let list = inbox(&s, HOOVER, "?kind=channel").await;
    assert!(entry(&list, &answered).get("request").is_none(), "answered");

    let marge = s.login("users", MARGE, USER_PASSWORD).await;
    let (status, _) = marge
        .post(
            &format!("/api/conversations/{accepted}/accepted"),
            &json!({}),
        )
        .await;
    assert_eq!(status, 204);
    let list = inbox(&s, MARGE, "?kind=channel").await;
    assert!(
        entry(&list, &accepted).get("request").is_none(),
        "accepted without a word"
    );

    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    let (status, _) = hoover
        .post(
            &format!("/api/conversations/{accepted}/accepted"),
            &json!({}),
        )
        .await;
    assert!(
        status == 403 || status == 404,
        "only a member accepts: {status}"
    );
}
