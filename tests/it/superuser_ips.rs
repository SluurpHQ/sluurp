//! Where administrators may act from (`security::admit_superuser`): a list of addresses and ranges, held to wherever
//! a superuser token is taken or given, never one that leaves out whoever saves it, and always this machine.

use crate::harness::{ADMIN_EMAIL, ADMIN_PASSWORD, Server};
use serde_json::json;

#[tokio::test]
async fn administrators_act_only_from_the_addresses_listed() {
    let s = Server::start().await;
    let from = |ip: &str| s.admin().with_header("x-forwarded-for", ip);
    let sign_in = |ip: &str| {
        let anon = s.anon().with_header("x-forwarded-for", ip);
        async move { anon.post("/api/collections/_superusers/auth-with-password", &json!({ "identity": ADMIN_EMAIL, "password": ADMIN_PASSWORD })).await.0 }
    };

    // Empty: anywhere.
    let (status, body) = s.admin().get("/api/superuser-ips").await;
    assert_eq!((status, body["ips"].as_str()), (200, Some("")));
    assert_eq!(from("198.51.100.4").get("/api/collections").await.0, 200);

    // Not something that is no address, nor a list that would shut out whoever saves it.
    assert_eq!(s.admin().put("/api/superuser-ips", &json!({ "ips": "office.example.com" })).await.0, 400);
    let (status, body) = from("198.51.100.4").put("/api/superuser-ips", &json!({ "ips": "203.0.113.0/24" })).await;
    assert_eq!(status, 400, "{body}");
    assert!(body["message"].as_str().unwrap_or("").contains("198.51.100.4"), "{body}");

    let (status, body) = from("203.0.113.7").put("/api/superuser-ips", &json!({ "ips": "203.0.113.0/24\n2001:db8::/32, 203.0.113.0/24" })).await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["ips"], "203.0.113.0/24\n2001:db8::/32");
    assert_eq!(body["you"], "203.0.113.7");

    // A token used from elsewhere is refused, from the list it works, and from this machine always.
    let (status, body) = from("198.51.100.4").get("/api/collections").await;
    assert_eq!(status, 403, "{body}");
    assert_eq!(from("203.0.113.7").get("/api/collections").await.0, 200);
    assert_eq!(from("2001:db8::9").get("/api/collections").await.0, 200);
    assert_eq!(s.admin().get("/api/collections").await.0, 200);

    // The right password from elsewhere is not even tried; from the list, it signs in.
    assert_eq!(sign_in("198.51.100.4").await, 403);
    assert_eq!(sign_in("203.0.113.7").await, 200);

    // Nobody else is held to it.
    assert_eq!(s.anon().with_header("x-forwarded-for", "198.51.100.4").get("/api/health").await.0, 200);

    // Emptied, anywhere again.
    assert_eq!(s.admin().put("/api/superuser-ips", &json!({ "ips": "" })).await.0, 200);
    assert_eq!(from("198.51.100.4").get("/api/collections").await.0, 200);
}
