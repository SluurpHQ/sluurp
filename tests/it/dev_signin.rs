//! `POST /api/_dev/signin`: the admin signed in for somebody developing on
//! this machine, and for nobody else.

use crate::harness::Server;

#[tokio::test]
async fn only_this_machine_by_its_own_name_is_signed_in() {
    // As the dev server runs, asked to sign the admin in (`--admin-auto-login`).
    sluurp::api::ADMIN_AUTO_LOGIN.store(true, std::sync::atomic::Ordering::Relaxed);
    let s = Server::start_with(sluurp::Config {
        hot_reload: true,
        ..Default::default()
    })
    .await;
    let http = reqwest::Client::new();
    let url = format!("{}/api/_dev/signin", s.base);
    for (header, value) in [
        ("host", "evil.example"),
        ("origin", "https://evil.example"),
        ("x-forwarded-for", "203.0.113.9"),
    ] {
        let status = http
            .post(&url)
            .header(header, value)
            .send()
            .await
            .unwrap()
            .status();
        assert_eq!(status, 404, "{header}: {value}");
    }
    let got = http
        .post(&url)
        .header("host", "localhost")
        .send()
        .await
        .unwrap();
    assert_eq!(got.status(), 200);
    let body: serde_json::Value = got.json().await.unwrap();
    assert!(
        body["token"].as_str().is_some_and(|t| !t.is_empty()),
        "{body}"
    );
    sluurp::api::ADMIN_AUTO_LOGIN.store(false, std::sync::atomic::Ordering::Relaxed);
}

#[tokio::test]
async fn without_being_asked_nobody_is_signed_in() {
    let s = Server::start_with(sluurp::Config { hot_reload: true, ..Default::default() }).await;
    // Another test turns it on for a moment; this one only runs when it is off.
    if sluurp::api::ADMIN_AUTO_LOGIN.load(std::sync::atomic::Ordering::Relaxed) {
        return;
    }
    let status = reqwest::Client::new().post(format!("{}/api/_dev/signin", s.base)).header("host", "localhost").send().await.unwrap().status();
    assert_eq!(status, 404);
}
