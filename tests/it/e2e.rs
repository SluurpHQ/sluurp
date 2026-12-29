//! End-to-end encryption, the server's half: it keeps public keys, locked
//! backups and sealed keys, gives each person only their own, lets only a
//! conversation's members hand its key out — and never lets one member's
//! copy be replaced by another member's.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;

const EDNA: &str = "edna@springfield.k12.us";
const HOOVER: &str = "hoover@springfield.k12.us";
const MARGE: &str = "marge@springfield.k12.us";
const EDNA_ID: &str = "ednakrabappel";
const HOOVER_ID: &str = "elizabethhoov";
const MARGE_ID: &str = "marjesimpson0";

#[tokio::test]
async fn keys_and_sealed_copies_go_only_where_they_belong() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    let marge = s.login("users", MARGE, USER_PASSWORD).await;

    // Keys: none, then set; others see the public half, never the backup.
    let (_, none) = edna.get("/api/e2e/me").await;
    assert_eq!(none["public"], serde_json::Value::Null);
    let (status, _) = edna
        .put(
            "/api/e2e/me",
            &json!({ "public": "{\"ecdh\":{},\"ecdsa\":{}}", "backup": "locked" }),
        )
        .await;
    assert_eq!(status, 200);
    let (status, _) = hoover
        .put(
            "/api/e2e/me",
            &json!({ "public": "not json", "backup": "x" }),
        )
        .await;
    assert_eq!(status, 400, "public keys are JSON");
    let (_, keys) = hoover
        .get(&format!("/api/e2e/keys?users={EDNA_ID},{MARGE_ID}"))
        .await;
    assert_eq!(keys[EDNA_ID], "{\"ecdh\":{},\"ecdsa\":{}}");
    assert!(keys.get(MARGE_ID).is_none(), "no keys, no entry: {keys}");
    assert!(
        !keys.to_string().contains("locked"),
        "a backup is its owner's alone"
    );

    // A conversation between Edna and Hoover: its key, sealed for each.
    let (status, conv) = edna
        .post(
            "/api/conversations",
            &json!({ "kind": "thread", "subject": "Report cards", "members": [HOOVER_ID] }),
        )
        .await;
    assert_eq!(status, 201, "{conv}");
    let scope = format!("conversation:{}", conv["id"].as_str().unwrap());
    let (status, _) = edna
        .post(
            "/api/e2e/sealed",
            &json!({ "scope": scope, "keys": { EDNA_ID: "for-edna", HOOVER_ID: "for-hoover" } }),
        )
        .await;
    assert_eq!(status, 200);

    // Each reads their own copy, and who holds one.
    let (_, mine) = hoover.get(&format!("/api/e2e/sealed?scope={scope}")).await;
    assert_eq!(mine["sealed"], "for-hoover");
    assert_eq!(mine["by"], EDNA_ID);
    assert_eq!(mine["holders"].as_array().unwrap().len(), 2);

    // Not a member: nothing, and nothing to give.
    let (status, _) = marge.get(&format!("/api/e2e/sealed?scope={scope}")).await;
    assert_eq!(status, 404);
    let (status, _) = marge
        .post(
            "/api/e2e/sealed",
            &json!({ "scope": scope, "keys": { MARGE_ID: "mine" } }),
        )
        .await;
    assert_eq!(status, 404);

    // A member cannot seal it to somebody outside the conversation…
    let (status, _) = edna
        .post(
            "/api/e2e/sealed",
            &json!({ "scope": scope, "keys": { MARGE_ID: "for-marge" } }),
        )
        .await;
    assert_eq!(status, 400);
    // …nor replace another member's copy with one of their own making.
    hoover
        .post(
            "/api/e2e/sealed",
            &json!({ "scope": scope, "keys": { EDNA_ID: "swapped" } }),
        )
        .await;
    let (_, edna_copy) = edna.get(&format!("/api/e2e/sealed?scope={scope}")).await;
    assert_eq!(
        edna_copy["sealed"], "for-edna",
        "another's copy is never replaced"
    );
    // Their own, they may.
    hoover
        .post(
            "/api/e2e/sealed",
            &json!({ "scope": scope, "keys": { HOOVER_ID: "re-sealed" } }),
        )
        .await;
    let (_, again) = hoover.get(&format!("/api/e2e/sealed?scope={scope}")).await;
    assert_eq!(again["sealed"], "re-sealed");
}

/// A member's copy of a scope's key, as they read it.
async fn copy_of(c: &crate::harness::Client, scope: &str) -> serde_json::Value {
    c.get(&format!("/api/e2e/sealed?scope={scope}")).await.1
}

/// A member whose copy opens nothing (sealed to keys they have since replaced) asks for the key again: holders see
/// the ask, and a holder's new copy replaces theirs, while the ask is open and from a holder only.
#[tokio::test]
async fn a_key_asked_for_again_is_given_again_by_a_holder() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    let marge = s.login("users", MARGE, USER_PASSWORD).await;
    let (status, conv) = edna
        .post("/api/conversations", &json!({ "kind": "thread", "subject": "Trip", "members": [HOOVER_ID, MARGE_ID] }))
        .await;
    assert_eq!(status, 201, "{conv}");
    let scope = format!("conversation:{}", conv["id"].as_str().unwrap());
    edna.post("/api/e2e/sealed", &json!({ "scope": scope, "keys": { EDNA_ID: "for-edna", HOOVER_ID: "old" } })).await;

    // Unasked, a holder's new copy does not replace it.
    edna.post("/api/e2e/sealed", &json!({ "scope": scope, "keys": { HOOVER_ID: "unasked" } })).await;
    assert_eq!(copy_of(&hoover, &scope).await["sealed"], "old");

    // Asked: the holders see it.
    let (status, asked) = hoover.post("/api/e2e/sealed/ask", &json!({ "scope": scope })).await;
    assert_eq!(status, 200, "{asked}");
    assert_eq!(asked["holders"], 1, "told to Edna, the one holder besides: {asked}");
    assert_eq!(copy_of(&edna, &scope).await["asking"], json!([HOOVER_ID]));

    // A member who holds none cannot answer it; a holder can, and that closes it.
    marge.post("/api/e2e/sealed", &json!({ "scope": scope, "keys": { HOOVER_ID: "from-marge" } })).await;
    assert_eq!(copy_of(&hoover, &scope).await["sealed"], "old", "only a holder answers");
    edna.post("/api/e2e/sealed", &json!({ "scope": scope, "keys": { HOOVER_ID: "fresh" } })).await;
    let now = copy_of(&hoover, &scope).await;
    assert_eq!(now["sealed"], "fresh");
    assert_eq!(now["asking"], json!([]), "answered, the ask is closed");
    edna.post("/api/e2e/sealed", &json!({ "scope": scope, "keys": { HOOVER_ID: "after" } })).await;
    assert_eq!(copy_of(&hoover, &scope).await["sealed"], "fresh", "and replaced no more");

    // Not a member: no asking.
    let s2 = s.login("users", "bart@springfield.k12.us", USER_PASSWORD).await;
    let (status, _) = s2.post("/api/e2e/sealed/ask", &json!({ "scope": scope })).await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn an_encrypted_message_is_not_quoted_in_its_email() {
    let mailer = sluurp::mail::Recorded::new();
    let s =
        Server::start_with_plugins_sys(&["conversations"], sluurp::sys::Sys::deterministic().with_mailer(mailer.clone())).await;
    s.seed_school().await;
    s.admin().post("/api/mail", &json!({ "host": "smtp.example.com", "port": 587, "from": "school@springfield.k12.us" })).await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, conv) = edna
        .post(
            "/api/conversations",
            &json!({ "kind": "thread", "subject": "Private", "members": [HOOVER_ID] }),
        )
        .await;
    let id = conv["id"].as_str().unwrap();
    let (status, _) = edna
        .post(
            &format!("/api/conversations/{id}/messages"),
            &json!({ "body": "e2e:v1:Y2lwaGVydGV4dA==" }),
        )
        .await;
    assert_eq!(status, 201);
    for _ in 0..50 {
        if !mailer.sent().is_empty() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let sent = mailer.sent();
    assert!(!sent.is_empty(), "a letter to Hoover");
    assert!(
        sent[0].body.contains("An encrypted message."),
        "{}",
        sent[0].body
    );
    assert!(
        !sent[0].body.contains("e2e:v1"),
        "no ciphertext in an email either"
    );
}

/// Unsent words — a mail draft, a line half-written in a room — are sealed
/// under a scope that is one person's own: they may keep its key, nobody
/// else may read it, and it cannot be sealed to anybody else.
#[tokio::test]
async fn a_persons_own_scope_is_theirs_alone() {
    let s = Server::start_with_plugins(&["conversations"]).await;
    s.seed_school().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let hoover = s.login("users", HOOVER, USER_PASSWORD).await;
    let scope = format!("own:{EDNA_ID}");

    let (status, got) = edna
        .post(
            "/api/e2e/sealed",
            &json!({ "scope": scope, "keys": { EDNA_ID: "for-edna" } }),
        )
        .await;
    assert_eq!(status, 200, "{got}");
    let (_, mine) = edna.get(&format!("/api/e2e/sealed?scope={scope}")).await;
    assert_eq!(mine["sealed"], "for-edna");

    // Not to anybody else, and not by anybody else.
    let (status, _) = edna
        .post(
            "/api/e2e/sealed",
            &json!({ "scope": scope, "keys": { HOOVER_ID: "for-hoover" } }),
        )
        .await;
    assert_eq!(status, 400);
    let (status, _) = hoover.get(&format!("/api/e2e/sealed?scope={scope}")).await;
    assert_eq!(status, 404);
    let (status, _) = hoover
        .post(
            "/api/e2e/sealed",
            &json!({ "scope": scope, "keys": { HOOVER_ID: "mine" } }),
        )
        .await;
    assert_eq!(status, 404);
}
