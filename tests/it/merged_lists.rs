//! A list of one field's values (`feed = "a" || feed = "b"`), sorted by one field an index follows: each value's
//! first rows read and merged rather than every match sorted. The same rows, in the same order, page by page, as
//! the list read the long way; and rules hold.

use crate::harness::Server;
use serde_json::{Value, json};

fn encoded(s: &str) -> String {
    s.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn ids(page: &Value) -> Vec<String> {
    page["items"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn a_list_of_several_feeds_reads_each_and_merges_them() {
    let s = Server::start().await;
    let admin = s.admin();
    let (status, body) = admin
        .post(
            "/api/collections",
            &json!({
                "name": "posts",
                "schema": [{ "name": "feed", "type": "text" }, { "name": "n", "type": "number" }],
                "indexes": [{ "name": "by_feed", "fields": ["feed", "created_at"] }, { "name": "by_n", "fields": ["feed", "n"] }, { "name": "by_time", "fields": ["created_at"] }],
                "rules": { "list": "n != 7" }
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    for i in 0..60 {
        let (status, body) = admin.post("/api/collections/posts/records", &json!({ "feed": format!("f{}", i % 4), "n": i % 13 })).await;
        assert_eq!(status, 201, "{body}");
    }
    let list = |filter: &str, sort: &str, page: u32| {
        format!("/api/collections/posts/records?perPage=7&page={page}&sort={}&filter={}", encoded(sort), encoded(filter))
    };
    for filter in [r#"(feed = "f0" || feed = "f2")"#, r#"feed in ("f1", "f2", "f3") && n > 3"#] {
        for (merged, plain) in [("-created_at", "-created_at,-id"), ("n", "n,-id")] {
            for page in 1..=4 {
                let (_, a) = admin.get(&list(filter, merged, page)).await;
                let (_, b) = admin.get(&list(filter, plain, page)).await;
                assert_eq!(ids(&a), ids(&b), "{filter} {merged} page {page}");
                assert_eq!(a["totalItems"], b["totalItems"]);
            }
        }
    }

    // A rule still holds: somebody listing sees no row the rule hides.
    let (status, body) = admin.post("/api/collections/_users/records", &json!({ "email": "reader@test.local", "password": crate::harness::USER_PASSWORD, "verified": true })).await;
    assert_eq!(status, 201, "{body}");
    let reader = s.login("_users", "reader@test.local", crate::harness::USER_PASSWORD).await;
    let (_, mine) = reader.get(&format!("/api/collections/posts/records?perPage=60&sort=-created_at&filter={}", encoded(r#"feed = "f0" || feed = "f1" || feed = "f2" || feed = "f3""#))).await;
    let rows = mine["items"].as_array().unwrap();
    assert!(!rows.is_empty() && rows.iter().all(|r| r["n"] != 7), "{mine}");
}
