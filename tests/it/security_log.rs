//! An account's security: the log of what happened to it and from where, and the email after a password change.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::{Value, json};
use sluurp::mail::Recorded;
use std::sync::Arc;

const EDNA: &str = "edna@springfield.k12.us";

async fn with_mail() -> (Server, Arc<Recorded>) {
    let mailer = Recorded::new();
    let s = Server::start_with_sys(sluurp::sys::Sys::deterministic().with_mailer(mailer.clone())).await;
    s.seed_school().await;
    let (status, body) = s
        .admin()
        .post("/api/mail", &json!({ "host": "smtp.example.com", "port": 587, "from": "school@springfield.k12.us", "baseUrl": "https://school.example.com" }))
        .await;
    assert_eq!(status, 200, "{body}");
    (s, mailer)
}

async fn letter_to(mailer: &Recorded, address: &str, subject: &str) -> sluurp::mail::Letter {
    for _ in 0..50 {
        if let Some(letter) = mailer.sent().into_iter().find(|l| l.to == address && l.subject.contains(subject)) {
            return letter;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    panic!("no letter to {address} about {subject}: {:?}", mailer.sent());
}

fn events(log: &Value) -> Vec<String> {
    log["items"].as_array().unwrap().iter().map(|e| format!("{} {}", e["event"].as_str().unwrap(), e["detail"].as_str().unwrap())).collect()
}

#[tokio::test]
async fn sign_ins_password_changes_and_where_they_came_from() {
    let (s, mailer) = with_mail().await;
    // Through a proxy on this machine, as Caddy is: the address it forwards for, and Cloudflare's location.
    let proxied = || {
        s.anon()
            .with_header("x-forwarded-for", "203.0.113.7, 10.0.0.1")
            .with_header("cf-ipcountry", "BE")
            .with_header("cf-ipcity", "Brussels")
            .with_header("user-agent", "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) Gecko/20100101 Firefox/131.0")
    };

    let (status, _) = proxied().post("/api/collections/users/auth-with-password", &json!({ "identity": EDNA, "password": "not it" })).await;
    assert_eq!(status, 401);
    let (status, signed) = proxied().post("/api/collections/users/auth-with-password", &json!({ "identity": EDNA, "password": USER_PASSWORD })).await;
    assert_eq!(status, 200, "{signed}");
    let id = signed["record"]["id"].as_str().unwrap().to_string();
    let edna = s.client_with_token(signed["token"].as_str().unwrap());

    let (status, log) = edna.get("/api/collections/users/security-log").await;
    assert_eq!(status, 200, "{log}");
    assert_eq!(events(&log), ["signed-in password", "sign-in-failed password"]);
    let newest = &log["items"][0];
    assert_eq!(newest["ip"], "203.0.113.7");
    assert_eq!(newest["location"], "Brussels, BE");
    assert_eq!(newest["device"], "Firefox on macOS");

    // A new password, set by its owner: in the log, and an email in her language, with a link to set another.
    let edna = edna
        .with_header("x-forwarded-for", "198.51.100.4")
        .with_header("accept-language", "fr")
        .with_header("user-agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/131.0 Safari/537.36");
    let (status, body) = edna.patch(&format!("/api/collections/users/records/{id}"), &json!({ "password": "a-brand-new-one" })).await;
    assert_eq!(status, 200, "{body}");
    let letter = letter_to(&mailer, EDNA, "mot de passe").await;
    for part in ["198.51.100.4", "Chrome on Windows", "depuis votre compte", "https://school.example.com/_/reset-password?collection=users&token="] {
        assert!(letter.body.contains(part), "{part} in:\n{}", letter.body);
    }

    // The link sets a new password, and that is logged and told too.
    let at = letter.body.find("token=").unwrap() + 6;
    let token: String = letter.body[at..].chars().take_while(|c| c.is_ascii_alphanumeric()).collect();
    let (status, body) = s.anon().post("/api/collections/users/confirm-password-reset", &json!({ "token": token, "password": "mine-again-now" })).await;
    assert_eq!(status, 204, "{body}");
    letter_to(&mailer, EDNA, "Your password was changed").await;

    // Her own log is closed to her old session (a new password signs out); an administrator reads it, nobody else.
    let (status, log) = s.admin().get(&format!("/api/collections/users/records/{id}/security-log")).await;
    assert_eq!(status, 200, "{log}");
    assert_eq!(events(&log)[..2], ["password-changed reset-link".to_string(), "password-changed owner".to_string()]);
    let (status, _) = s.anon().get(&format!("/api/collections/users/records/{id}/security-log")).await;
    assert_ne!(status, 200);
}
