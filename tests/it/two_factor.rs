//! A second factor: codes from an authenticator app, and a way back for
//! somebody who lost the phone.

use crate::harness::{ADMIN_EMAIL, ADMIN_PASSWORD, Server, USER_PASSWORD};
use serde_json::{Value, json};
use sluurp::sys::FixedClock;
use std::sync::Arc;

const EDNA: &str = "edna@springfield.k12.us";

/// The test clock's start, as the seconds a TOTP code is computed from.
const T0: i64 = 1_767_225_600; // 2026-01-01T00:00:00Z

async fn server() -> (Server, Arc<FixedClock>) {
    let clock = Arc::new(FixedClock::new("2026-01-01T00:00:00Z"));
    let sys = sluurp::sys::Sys {
        clock: clock.clone(),
        ..sluurp::sys::Sys::deterministic()
    };
    let s = Server::start_with_sys(sys).await;
    s.seed_school().await;
    (s, clock)
}

/// What the phone would show at `secs`.
fn code(secret: &str, secs: i64) -> String {
    let bytes = sluurp::totp::decode(secret).expect("a base32 secret");
    sluurp::totp::code_at(&bytes, sluurp::totp::step_of(secs))
}

/// Edna, with a second factor turned on. Returns her secret.
async fn enrolled(s: &Server) -> String {
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna
        .post("/api/collections/users/2fa/setup", &json!({}))
        .await;
    assert_eq!(status, 200, "{body}");
    let secret = body["secret"].as_str().unwrap().to_string();
    let (status, body) = edna
        .post(
            "/api/collections/users/2fa/enable",
            &json!({ "code": code(&secret, T0) }),
        )
        .await;
    assert_eq!(status, 204, "{body}");
    secret
}

async fn password(s: &Server) -> (u16, Value) {
    s.anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": EDNA, "password": USER_PASSWORD }),
        )
        .await
}

async fn verify(s: &Server, ticket: &str, code: &str) -> (u16, Value) {
    s.anon()
        .post(
            "/api/collections/users/2fa/verify",
            &json!({ "ticket": ticket, "code": code }),
        )
        .await
}

#[tokio::test]
async fn setting_up_hands_over_a_secret_and_a_qr_code() {
    let (s, _) = server().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna
        .post("/api/collections/users/2fa/setup", &json!({}))
        .await;
    assert_eq!(status, 200, "{body}");
    assert!(body["secret"].as_str().unwrap().len() >= 32, "{body}");
    assert!(
        body["uri"].as_str().unwrap().starts_with("otpauth://totp/"),
        "{body}"
    );
    assert!(body["qr"].as_str().unwrap().contains("<svg"), "{body}");

    // Set up is not on: until a code is typed back, nothing is protected.
    let (_, status) = edna.get("/api/collections/users/2fa").await;
    assert_eq!(status["enabled"], false);
    let (status, body) = password(&s).await;
    assert_eq!(status, 200);
    assert!(
        body["token"].is_string(),
        "a half-set-up factor was asked for: {body}"
    );
}

/// A wrong code does not turn it on, so a QR code scanned into the wrong app
/// cannot lock anybody out.
#[tokio::test]
async fn a_wrong_code_does_not_turn_it_on() {
    let (s, _) = server().await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    edna.post("/api/collections/users/2fa/setup", &json!({}))
        .await;
    let (status, _) = edna
        .post(
            "/api/collections/users/2fa/enable",
            &json!({ "code": "000000" }),
        )
        .await;
    assert_eq!(status, 400);
    let (_, body) = edna.get("/api/collections/users/2fa").await;
    assert_eq!(body["enabled"], false);
}

#[tokio::test]
async fn a_password_alone_is_no_longer_enough() {
    let (s, clock) = server().await;
    let secret = enrolled(&s).await;

    let (status, body) = password(&s).await;
    assert_eq!(status, 200);
    // A challenge, not a session: no token, and nothing about the account.
    assert_eq!(body["mfaRequired"], true, "{body}");
    assert!(body.get("token").is_none(), "{body}");
    assert!(body.get("record").is_none(), "{body}");

    // A later code, since the one used to turn it on is spent.
    clock.set("2026-01-01T00:00:30Z");
    let (status, body) = verify(
        &s,
        body["ticket"].as_str().unwrap(),
        &code(&secret, T0 + 30),
    )
    .await;
    assert_eq!(status, 200, "{body}");
    let token = body["token"].as_str().unwrap();
    let (status, _) = s
        .client_with_token(token)
        .get("/api/collections/classes/records")
        .await;
    assert_eq!(status, 200);
}

/// A code is one-time. Somebody who watched it being typed cannot use it for
/// a sign-in of their own.
#[tokio::test]
async fn a_code_works_once() {
    let (s, clock) = server().await;
    let secret = enrolled(&s).await;
    clock.set("2026-01-01T00:00:30Z");
    let now_code = code(&secret, T0 + 30);

    let (_, first) = password(&s).await;
    assert_eq!(
        verify(&s, first["ticket"].as_str().unwrap(), &now_code)
            .await
            .0,
        200
    );

    let (_, second) = password(&s).await;
    let (status, _) = verify(&s, second["ticket"].as_str().unwrap(), &now_code).await;
    assert_eq!(status, 401, "the same code signed in twice");

    // The next one does.
    clock.set("2026-01-01T00:01:00Z");
    let (status, _) = verify(
        &s,
        second["ticket"].as_str().unwrap(),
        &code(&secret, T0 + 60),
    )
    .await;
    assert_eq!(status, 200);
}

/// Six digits are a million guesses. Five are a typo or two.
#[tokio::test]
async fn a_run_of_wrong_codes_ends_the_sign_in() {
    let (s, clock) = server().await;
    let secret = enrolled(&s).await;
    clock.set("2026-01-01T00:00:30Z");

    let (_, body) = password(&s).await;
    let ticket = body["ticket"].as_str().unwrap().to_string();
    for _ in 0..5 {
        assert_eq!(verify(&s, &ticket, "111111").await.0, 401);
    }
    let (status, body) = verify(&s, &ticket, &code(&secret, T0 + 30)).await;
    assert_eq!(
        status, 401,
        "the right code worked after five wrong ones: {body}"
    );
}

#[tokio::test]
async fn a_challenge_expires() {
    let (s, clock) = server().await;
    let secret = enrolled(&s).await;
    let (_, body) = password(&s).await;
    clock.set("2026-01-01T00:06:00Z");
    let (status, _) = verify(
        &s,
        body["ticket"].as_str().unwrap(),
        &code(&secret, T0 + 360),
    )
    .await;
    assert_eq!(status, 401);
}

/// Turning it off takes a code, not only a session: whoever holds a session
/// they should not have must not be able to remove what would have stopped
/// them getting the next one.
#[tokio::test]
async fn turning_it_off_takes_a_code() {
    let (s, clock) = server().await;
    let secret = enrolled(&s).await;
    clock.set("2026-01-01T00:00:30Z");
    let (_, body) = password(&s).await;
    let (_, session) = verify(
        &s,
        body["ticket"].as_str().unwrap(),
        &code(&secret, T0 + 30),
    )
    .await;
    let edna = s.client_with_token(session["token"].as_str().unwrap());

    let (status, _) = edna
        .post(
            "/api/collections/users/2fa/disable",
            &json!({ "code": "000000" }),
        )
        .await;
    assert_eq!(status, 400);

    clock.set("2026-01-01T00:01:00Z");
    let (status, _) = edna
        .post(
            "/api/collections/users/2fa/disable",
            &json!({ "code": code(&secret, T0 + 60) }),
        )
        .await;
    assert_eq!(status, 204);
    let (_, body) = password(&s).await;
    assert!(body["token"].is_string(), "{body}");
}

/// Somebody who lost their phone asks an administrator, who turns it off —
/// and signs them out everywhere, because whoever has the phone now may have
/// a session too.
#[tokio::test]
async fn an_administrator_can_turn_it_off() {
    let (s, clock) = server().await;
    let secret = enrolled(&s).await;
    clock.set("2026-01-01T00:00:30Z");
    let (_, body) = password(&s).await;
    let (_, session) = verify(
        &s,
        body["ticket"].as_str().unwrap(),
        &code(&secret, T0 + 30),
    )
    .await;
    let old = s.client_with_token(session["token"].as_str().unwrap());

    let admin = s.login("_superusers", ADMIN_EMAIL, ADMIN_PASSWORD).await;
    let path = "/api/collections/users/records/ednakrabappel/2fa";
    let (_, status) = admin.get(path).await;
    assert_eq!(status["enabled"], true);
    assert_eq!(admin.delete(path).await, 204);

    let (status, _) = old.get("/api/collections/classes/records").await;
    assert_eq!(status, 401, "the old session outlived the reset");
    let (_, body) = password(&s).await;
    assert!(body["token"].is_string(), "still asked for a code: {body}");
}

#[tokio::test]
async fn only_an_administrator_can_turn_off_somebody_else() {
    let (s, _) = server().await;
    enrolled(&s).await;
    let lisa = s
        .login("users", "lisa@springfield.k12.us", USER_PASSWORD)
        .await;
    assert_eq!(
        lisa.delete("/api/collections/users/records/ednakrabappel/2fa")
            .await,
        403
    );
}
