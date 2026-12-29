//! Signing in with a link in an email instead of a password.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;
use sluurp::mail::Recorded;
use sluurp::sys::FixedClock;
use std::sync::Arc;

const EDNA: &str = "edna@springfield.k12.us";

async fn with_mail() -> (Server, Arc<Recorded>, Arc<FixedClock>) {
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

async fn letters_to(
    mailer: &Recorded,
    address: &str,
    how_many: usize,
) -> Vec<sluurp::mail::Letter> {
    for _ in 0..50 {
        let found: Vec<_> = mailer
            .sent()
            .into_iter()
            .filter(|l| l.to == address)
            .collect();
        if found.len() >= how_many {
            return found;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!(
        "fewer than {how_many} letters to {address}: {:?}",
        mailer.sent()
    );
}

fn token_in(letter: &sluurp::mail::Letter) -> String {
    let at = letter.body.find("token=").expect("a link with a token") + "token=".len();
    letter.body[at..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric())
        .collect()
}

async fn ask(s: &Server, redirect: Option<&str>) {
    let (status, _) = s
        .anon()
        .post(
            "/api/collections/users/request-signin-link",
            &json!({ "email": EDNA, "redirect": redirect }),
        )
        .await;
    assert_eq!(status, 204);
}

async fn spend(s: &Server, token: &str) -> (u16, serde_json::Value) {
    s.anon()
        .post(
            "/api/collections/users/signin-with-link",
            &json!({ "token": token }),
        )
        .await
}

#[tokio::test]
async fn an_app_dresses_the_letter_in_its_own_html() {
    let app = crate::harness::scratch_dir("signin-html");
    std::fs::create_dir_all(app.join("emails")).unwrap();
    std::fs::write(app.join("index.html"), "<html><body>app</body></html>").unwrap();
    std::fs::write(
        app.join("emails/signin.html"),
        r#"<html><head><title>Your {{app}} sign-in link</title></head>
           <body><p>For {{email}}, {{minutes}} minutes:</p><a href="{{link}}">Sign in</a></body></html>"#,
    )
    .unwrap();
    let mailer = Recorded::new();
    let s = Server::start_with_both(
        sluurp::Config { public_dir: Some(app), ..sluurp::Config::default() },
        sluurp::sys::Sys::deterministic().with_mailer(mailer.clone()),
    )
    .await;
    s.seed_school().await;
    let (status, body) = s
        .admin()
        .post("/api/mail", &json!({ "host": "smtp.example.com", "from": "school@springfield.k12.us", "baseUrl": "https://school.example.com" }))
        .await;
    assert_eq!(status, 200, "{body}");
    ask(&s, None).await;

    let letter = letters_to(&mailer, EDNA, 1).await.remove(0);
    assert!(letter.subject.starts_with("Your ") && letter.subject.ends_with(" sign-in link"), "{letter:?}");
    let html = letter.html.as_deref().expect("the app's HTML");
    assert!(html.contains(&format!("For {EDNA}, ")), "{html}");
    assert!(html.contains(r#"<a href="https://school.example.com/_/signin?collection=users&amp;token="#), "{html}");
    // The text is still there for mail read as text, with the same link.
    assert!(html.contains(&token_in(&letter)), "{html}");
    // And the template is the server's, never served.
    let (status, _) = s.anon().get("/emails/signin.html").await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn a_link_signs_in() {
    let (s, mailer, _) = with_mail().await;
    ask(&s, Some("/#/messages")).await;

    let letter = letters_to(&mailer, EDNA, 1).await.remove(0);
    assert!(letter.subject.contains("Sign in"), "{letter:?}");
    assert!(
        letter
            .body
            .contains("https://school.example.com/_/signin?collection=users&token="),
        "{}",
        letter.body
    );
    // The place to land travels with the link, encoded as one value.
    assert!(
        letter.body.contains("redirect=/%23/messages"),
        "{}",
        letter.body
    );

    let (status, body) = spend(&s, &token_in(&letter)).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["record"]["email"], EDNA);

    // The token is a real session, as good as one from a password.
    let token = body["token"].as_str().unwrap();
    let (status, _) = s
        .client_with_token(token)
        .get("/api/collections/classes/records")
        .await;
    assert_eq!(status, 200);
}

/// Choosing a link for one sign-in changes nothing about the account: the
/// password still works afterwards.
#[tokio::test]
async fn a_link_leaves_the_password_alone() {
    let (s, mailer, _) = with_mail().await;
    ask(&s, None).await;
    let token = token_in(&letters_to(&mailer, EDNA, 1).await[0]);
    assert_eq!(spend(&s, &token).await.0, 200);

    s.login("users", EDNA, USER_PASSWORD).await;
}

#[tokio::test]
async fn a_link_works_once() {
    let (s, mailer, _) = with_mail().await;
    ask(&s, None).await;
    let token = token_in(&letters_to(&mailer, EDNA, 1).await[0]);
    assert_eq!(spend(&s, &token).await.0, 200);
    let (status, body) = spend(&s, &token).await;
    assert_eq!(status, 400, "{body}");
}

/// Shorter than a reset: somebody asking for a sign-in link is at the
/// sign-in page waiting for it.
#[tokio::test]
async fn a_link_expires_in_a_quarter_of_an_hour() {
    let (s, mailer, clock) = with_mail().await;
    ask(&s, None).await;
    let token = token_in(&letters_to(&mailer, EDNA, 1).await[0]);
    clock.set("2026-01-01T00:16:00Z");
    assert_eq!(spend(&s, &token).await.0, 400);
}

/// The two kinds of link are not interchangeable. A reset link must not
/// sign anybody in, and a sign-in link must not set a password.
#[tokio::test]
async fn a_link_only_does_what_it_was_sent_for() {
    let (s, mailer, _) = with_mail().await;

    s.anon()
        .post(
            "/api/collections/users/request-password-reset",
            &json!({ "email": EDNA }),
        )
        .await;
    let reset = token_in(&letters_to(&mailer, EDNA, 1).await[0]);
    let (status, _) = spend(&s, &reset).await;
    assert_eq!(status, 400, "a reset link signed somebody in");

    ask(&s, None).await;
    let signin = token_in(&letters_to(&mailer, EDNA, 2).await[1]);
    let (status, _) = s
        .anon()
        .post(
            "/api/collections/users/confirm-password-reset",
            &json!({ "token": signin, "password": "a-brand-new-one" }),
        )
        .await;
    assert_eq!(status, 400, "a sign-in link set a password");

    // And each still does its own job after being refused the other's.
    assert_eq!(spend(&s, &signin).await.0, 200);
}

/// Opening the link does not spend it. Mail scanners open every link in a
/// message; if that signed in, the scanner would use the link up before the
/// person it was sent to ever clicked.
#[tokio::test]
async fn opening_the_link_does_not_spend_it() {
    let (s, mailer, _) = with_mail().await;
    ask(&s, None).await;
    let token = token_in(&letters_to(&mailer, EDNA, 1).await[0]);

    for _ in 0..3 {
        let (status, bytes, _) = s
            .anon()
            .download(&format!("/_/signin?collection=users&token={token}"))
            .await;
        assert_eq!(status, 200);
        assert!(String::from_utf8_lossy(&bytes).contains("Continue"));
    }
    assert_eq!(
        spend(&s, &token).await.0,
        200,
        "opening the page spent the link"
    );
}

#[tokio::test]
async fn asking_never_says_whether_there_is_an_account() {
    let (s, mailer, _) = with_mail().await;
    let known = s
        .anon()
        .post(
            "/api/collections/users/request-signin-link",
            &json!({ "email": EDNA }),
        )
        .await;
    let unknown = s
        .anon()
        .post(
            "/api/collections/users/request-signin-link",
            &json!({ "email": "nobody@nowhere.example" }),
        )
        .await;
    assert_eq!(known, unknown);
    letters_to(&mailer, EDNA, 1).await;
    assert!(
        !mailer
            .sent()
            .iter()
            .any(|l| l.to == "nobody@nowhere.example")
    );
}

/// A redirect is a path on this site. One that names another origin would
/// make a sign-in link a way of handing the session to whoever wrote it.
#[tokio::test]
async fn a_link_cannot_send_the_session_elsewhere() {
    let (s, mailer, _) = with_mail().await;
    ask(&s, Some("https://evil.example/steal")).await;
    let letter = letters_to(&mailer, EDNA, 1).await.remove(0);
    assert!(!letter.body.contains("evil.example"), "{}", letter.body);
    assert!(letter.body.contains("redirect=/"), "{}", letter.body);
}
