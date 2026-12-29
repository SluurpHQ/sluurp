//! What every response says about itself to the browser.

use crate::harness::Server;

#[tokio::test]
async fn a_page_is_not_framed_elsewhere_and_https_is_kept_to() {
    let dir = std::env::temp_dir().join(format!("sluurp-headers-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.html"), "<!doctype html><title>x</title>").unwrap();
    let s = Server::start_serving(&dir).await;
    let http = reqwest::Client::new();
    let page = http.get(format!("{}/", s.base)).send().await.unwrap();
    let h = page.headers();
    assert_eq!(h["x-content-type-options"], "nosniff");
    assert_eq!(h["x-frame-options"], "SAMEORIGIN");
    assert_eq!(h["content-security-policy"], "frame-ancestors 'self'");
    assert!(
        h.get("strict-transport-security").is_none(),
        "not over plain HTTP"
    );

    let https = http
        .get(format!("{}/", s.base))
        .header("x-forwarded-proto", "https")
        .send()
        .await
        .unwrap();
    assert_eq!(
        https.headers()["strict-transport-security"],
        "max-age=31536000"
    );
}
