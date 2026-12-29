//! Setting a new password from a link in an email.
//!
//! What is under test is less "it works" than the properties that make it
//! safe: the link is single-use and expires, asking never reveals whether an
//! account exists, only a hash of the token is stored, and using it signs the
//! old sessions out.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;
use sluurp::mail::Recorded;
use sluurp::sys::FixedClock;
use std::sync::Arc;

const EDNA: &str = "edna@springfield.k12.us";

async fn with_mail() -> (Server, Arc<Recorded>) {
    let (s, mailer, _) = with_mail_and_clock().await;
    (s, mailer)
}

/// The same, keeping hold of the clock, for the test that has to move it.
async fn with_mail_and_clock() -> (Server, Arc<Recorded>, Arc<FixedClock>) {
    let mailer = Recorded::new();
    let clock = Arc::new(FixedClock::new("2026-01-01T00:00:00Z"));
    let sys = sluurp::sys::Sys {
        clock: clock.clone(),
        ..sluurp::sys::Sys::deterministic().with_mailer(mailer.clone())
    };
    let s = Server::start_with_sys(sys).await;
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
    (s, mailer, clock)
}

/// The letter goes out after the request is answered, so wait for it.
async fn letter_to(mailer: &Recorded, address: &str) -> sluurp::mail::Letter {
    for _ in 0..50 {
        if let Some(letter) = mailer.sent().into_iter().find(|l| l.to == address) {
            return letter;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("no letter to {address}: {:?}", mailer.sent());
}

/// The token, out of the link in a letter.
fn token_in(letter: &sluurp::mail::Letter) -> String {
    let at = letter.body.find("token=").expect("a link with a token") + "token=".len();
    letter.body[at..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect()
}

#[tokio::test]
async fn a_link_sets_a_new_password() {
    let (s, mailer) = with_mail().await;

    let (status, _) = s
        .anon()
        .post(
            "/api/collections/users/request-password-reset",
            &json!({ "email": EDNA }),
        )
        .await;
    assert_eq!(status, 204);

    let letter = letter_to(&mailer, EDNA).await;
    assert!(letter.subject.contains("Reset your password"), "{letter:?}");
    // The configured public address, and Sluurp's own page rather than one
    // the application may not have written.
    assert!(
        letter
            .body
            .contains("https://school.example.com/_/reset-password?collection=users&token="),
        "{}",
        letter.body
    );

    let token = token_in(&letter);
    let (status, body) = s
        .anon()
        .post(
            "/api/collections/users/confirm-password-reset",
            &json!({ "token": token, "password": "a-brand-new-one" }),
        )
        .await;
    assert_eq!(status, 204, "{body}");

    // The new one works, and the old one does not.
    let (status, _) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": EDNA, "password": "a-brand-new-one" }),
        )
        .await;
    assert_eq!(status, 200);
    let (status, _) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": EDNA, "password": USER_PASSWORD }),
        )
        .await;
    assert_eq!(status, 401);
}

/// Using a link signs every existing session out. Somebody resetting a
/// password they think is known wants the person who knows it gone.
#[tokio::test]
async fn a_reset_ends_every_session() {
    let (s, mailer) = with_mail().await;
    let before = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, _) = before.get("/api/collections/classes/records").await;
    assert_eq!(status, 200);

    s.anon()
        .post(
            "/api/collections/users/request-password-reset",
            &json!({ "email": EDNA }),
        )
        .await;
    let token = token_in(&letter_to(&mailer, EDNA).await);
    s.anon()
        .post(
            "/api/collections/users/confirm-password-reset",
            &json!({ "token": token, "password": "a-brand-new-one" }),
        )
        .await;

    let (status, _) = before.get("/api/collections/classes/records").await;
    assert_eq!(status, 401, "the old session outlived the reset");
}

/// Asking for an address with no account looks exactly like asking for one
/// with an account. Otherwise this endpoint is a way to find out who uses
/// the application.
#[tokio::test]
async fn asking_never_says_whether_there_is_an_account() {
    let (s, mailer) = with_mail().await;

    let (known, known_body) = s
        .anon()
        .post(
            "/api/collections/users/request-password-reset",
            &json!({ "email": EDNA }),
        )
        .await;
    let (unknown, unknown_body) = s
        .anon()
        .post(
            "/api/collections/users/request-password-reset",
            &json!({ "email": "nobody@nowhere.example" }),
        )
        .await;
    assert_eq!(known, unknown);
    assert_eq!(known_body, unknown_body);

    letter_to(&mailer, EDNA).await;
    assert!(
        !mailer
            .sent()
            .iter()
            .any(|l| l.to == "nobody@nowhere.example"),
        "a letter to an address with no account"
    );
}

#[tokio::test]
async fn a_link_works_once() {
    let (s, mailer) = with_mail().await;
    s.anon()
        .post(
            "/api/collections/users/request-password-reset",
            &json!({ "email": EDNA }),
        )
        .await;
    let token = token_in(&letter_to(&mailer, EDNA).await);

    let spend = |password: &'static str| {
        let s = &s;
        let token = token.clone();
        async move {
            s.anon()
                .post(
                    "/api/collections/users/confirm-password-reset",
                    &json!({ "token": token, "password": password }),
                )
                .await
        }
    };
    assert_eq!(spend("first-new-password").await.0, 204);
    let (status, body) = spend("second-new-password").await;
    assert_eq!(status, 400, "{body}");
}

/// Asking twice and using the second link closes the first, so an old
/// letter in an inbox is not still a key.
#[tokio::test]
async fn using_one_link_closes_the_others() {
    let (s, mailer) = with_mail().await;
    for _ in 0..2 {
        s.anon()
            .post(
                "/api/collections/users/request-password-reset",
                &json!({ "email": EDNA }),
            )
            .await;
    }
    // Both letters.
    for _ in 0..50 {
        if mailer.sent().iter().filter(|l| l.to == EDNA).count() == 2 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let tokens: Vec<String> = mailer
        .sent()
        .iter()
        .filter(|l| l.to == EDNA)
        .map(token_in)
        .collect();
    assert_eq!(tokens.len(), 2);
    assert_ne!(tokens[0], tokens[1]);

    let (status, _) = s
        .anon()
        .post(
            "/api/collections/users/confirm-password-reset",
            &json!({ "token": tokens[1], "password": "a-brand-new-one" }),
        )
        .await;
    assert_eq!(status, 204);
    let (status, _) = s
        .anon()
        .post(
            "/api/collections/users/confirm-password-reset",
            &json!({ "token": tokens[0], "password": "another-new-one" }),
        )
        .await;
    assert_eq!(status, 400, "the first link still worked");
}

/// A link expires. Thirty minutes is long enough to find the email and
/// short enough that one in an old inbox is not a key.
#[tokio::test]
async fn a_link_expires() {
    let (s, mailer, clock) = with_mail_and_clock().await;
    s.anon()
        .post(
            "/api/collections/users/request-password-reset",
            &json!({ "email": EDNA }),
        )
        .await;
    let token = token_in(&letter_to(&mailer, EDNA).await);

    clock.set("2026-01-01T00:31:00Z");

    let (status, body) = s
        .anon()
        .post(
            "/api/collections/users/confirm-password-reset",
            &json!({ "token": token, "password": "a-brand-new-one" }),
        )
        .await;
    assert_eq!(status, 400, "{body}");
}

/// A password too short to set does not use the link up.
#[tokio::test]
async fn a_bad_password_leaves_the_link_usable() {
    let (s, mailer) = with_mail().await;
    s.anon()
        .post(
            "/api/collections/users/request-password-reset",
            &json!({ "email": EDNA }),
        )
        .await;
    let token = token_in(&letter_to(&mailer, EDNA).await);

    let (status, _) = s
        .anon()
        .post(
            "/api/collections/users/confirm-password-reset",
            &json!({ "token": token, "password": "short" }),
        )
        .await;
    assert_eq!(status, 400);
    let (status, body) = s
        .anon()
        .post(
            "/api/collections/users/confirm-password-reset",
            &json!({ "token": token, "password": "long-enough-now" }),
        )
        .await;
    assert_eq!(status, 204, "{body}");
}

/// The token is looked up by its hash, so the hash itself is not a token.
///
/// The property that matters is that a copy of the database is not a list
/// of working links. The table holds hashes; if presenting one of them
/// worked, the table would be exactly that list.
#[tokio::test]
async fn the_stored_hash_is_not_a_working_token() {
    let (s, mailer) = with_mail().await;
    s.anon()
        .post(
            "/api/collections/users/request-password-reset",
            &json!({ "email": EDNA }),
        )
        .await;
    let token = token_in(&letter_to(&mailer, EDNA).await);

    let (status, _) = s
        .anon()
        .post(
            "/api/collections/users/confirm-password-reset",
            &json!({ "token": sluurp::links::hash(&token), "password": "a-brand-new-one" }),
        )
        .await;
    assert_eq!(status, 400, "the stored hash worked as a token");

    // And the token itself still does, because presenting the hash did not
    // spend it.
    let (status, _) = s
        .anon()
        .post(
            "/api/collections/users/confirm-password-reset",
            &json!({ "token": token, "password": "a-brand-new-one" }),
        )
        .await;
    assert_eq!(status, 204);
}

/// An administrator is told when mail cannot be sent; anybody else is not,
/// since for them it would be a clue about whether the account exists.
#[tokio::test]
async fn an_administrator_is_told_when_there_is_no_mail() {
    let s = Server::start().await;
    s.seed_school().await;

    let (status, body) = s
        .admin()
        .post(
            "/api/collections/users/request-password-reset",
            &json!({ "email": EDNA }),
        )
        .await;
    assert_eq!(status, 400, "{body}");
    assert!(body["message"].as_str().unwrap().contains("mail"), "{body}");

    let (status, _) = s
        .anon()
        .post(
            "/api/collections/users/request-password-reset",
            &json!({ "email": EDNA }),
        )
        .await;
    assert_eq!(status, 204);
}

/// The page the link opens exists and does not load the application.
#[tokio::test]
async fn the_link_opens_a_page() {
    let s = Server::start().await;
    let (status, bytes, headers) = s
        .anon()
        .download("/_/reset-password?collection=users&token=x")
        .await;
    assert_eq!(status, 200);
    let body = String::from_utf8_lossy(&bytes);
    assert!(body.contains("Choose a new password"), "{body}");
    // The token is in the address, so the page must not hand it to anything
    // it links to.
    assert!(
        body.contains(r#"name="referrer" content="no-referrer""#),
        "{body}"
    );
    assert!(
        headers
            .get("content-type")
            .is_some_and(|t| t.to_str().unwrap().starts_with("text/html")),
        "{headers:?}"
    );
}
