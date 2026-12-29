//! `/api/es` (the elasticsearch plugin): Elasticsearch's REST API over collections, held to their rules.

use crate::harness::Server;
use serde_json::{Value, json};

async fn notes() -> Server {
    let s = Server::start_with_plugins(&["elasticsearch"]).await;
    let (status, body) = s
        .admin()
        .post(
            "/api/collections",
            &json!({
                "name": "notes",
                "schema": [
                    { "name": "title", "type": "text", "searchable": true },
                    { "name": "tag", "type": "text" },
                    { "name": "stars", "type": "number" },
                    { "name": "day", "type": "date" }
                ],
                "rules": { "list": "tag != \"secret\"", "view": "", "create": "", "update": "", "delete": "@request.auth.id != null" }
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    let ndjson = [
        r#"{"index":{"_index":"notes","_id":"n1aaaaaaaaaaaaa"}}"#,
        r#"{"title":"Rust search engines","tag":"rust","stars":5,"day":"2026-01-10"}"#,
        r#"{"index":{"_index":"notes","_id":"n2aaaaaaaaaaaaa"}}"#,
        r#"{"title":"Gardening in spring","tag":"home","stars":3,"day":"2026-02-11"}"#,
        r#"{"create":{"_index":"notes","_id":"n3aaaaaaaaaaaaa"}}"#,
        r#"{"title":"Rust and SQLite","tag":"rust","stars":4,"day":"2026-02-20"}"#,
        r#"{"index":{"_index":"notes"}}"#,
        r#"{"title":"Hidden plans","tag":"secret","stars":1,"day":"2026-03-01"}"#,
        "",
    ]
    .join("\n");
    let (status, out) = s.admin().post_bytes("/api/es/_bulk", "application/x-ndjson", ndjson.into_bytes()).await;
    assert_eq!(status, 200, "{out}");
    assert_eq!(out["errors"], false, "{out}");
    assert_eq!(out["items"][2]["create"]["status"], 201);
    s
}

fn ids(found: &Value) -> Vec<&str> {
    found["hits"]["hits"].as_array().unwrap().iter().map(|h| h["_id"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn a_search_answers_as_elasticsearch_does() {
    let s = notes().await;
    let anon = s.anon();
    let (status, found) = anon
        .post(
            "/api/es/notes/_search",
            &json!({
                "query": { "bool": {
                    "must": [{ "match": { "title": "rust" } }],
                    "filter": [{ "range": { "stars": { "gte": 4 } } }]
                } },
                "highlight": { "fields": { "title": {} } },
                "aggs": { "tags": { "terms": { "field": "tag.keyword" }, "aggs": { "best": { "max": { "field": "stars" } } } } }
            }),
        )
        .await;
    assert_eq!(status, 200, "{found}");
    assert_eq!(found["hits"]["total"]["value"], 2);
    let mut got = ids(&found);
    got.sort();
    assert_eq!(got, ["n1aaaaaaaaaaaaa", "n3aaaaaaaaaaaaa"]);
    let hit = &found["hits"]["hits"][0];
    assert!(hit["_source"]["title"].is_string() && hit["_source"].get("id").is_none());
    assert!(hit["highlight"]["title"][0].as_str().unwrap().contains("<em>Rust</em>"), "{hit}");
    let tags = &found["aggregations"]["tags"]["buckets"];
    assert_eq!(tags[0]["key"], "rust");
    assert_eq!(tags[0]["doc_count"], 2);
    assert_eq!(tags[0]["best"]["value"], 5.0);

    // The list rule holds: the secret note is neither found nor counted.
    let (_, all) = anon.get("/api/es/notes/_count").await;
    assert_eq!(all["count"], 3);
    let (_, by_month) = anon
        .post("/api/es/notes/_search", &json!({ "size": 0, "aggs": { "m": { "date_histogram": { "field": "day", "calendar_interval": "month" } } } }))
        .await;
    let months: Vec<_> = by_month["aggregations"]["m"]["buckets"].as_array().unwrap().iter().map(|b| b["key_as_string"].clone()).collect();
    assert_eq!(months, [json!("2026-01"), json!("2026-02")]);

    // Sorting, paging and a URI search.
    let (_, page) = anon.get("/api/es/notes/_search?sort=stars:desc&size=1&from=1").await;
    assert_eq!(ids(&page), ["n3aaaaaaaaaaaaa"]);
    let (_, q) = anon.get("/api/es/notes/_search?q=tag:home").await;
    assert_eq!(ids(&q), ["n2aaaaaaaaaaaaa"]);
    let (status, bad) = anon.post("/api/es/notes/_search", &json!({ "query": { "fuzzy": { "title": "x" } } })).await;
    assert_eq!(status, 400);
    assert_eq!(bad["error"]["type"], "illegal_argument_exception");
}

#[tokio::test]
async fn documents_are_written_read_and_deleted() {
    let s = notes().await;
    let admin = s.admin();
    let (status, made) = admin.put("/api/es/notes/_doc/n9aaaaaaaaaaaaa", &json!({ "title": "New", "stars": 2 })).await;
    assert_eq!((status, made["result"].as_str()), (201, Some("created")), "{made}");
    let (status, _) = admin.post("/api/es/notes/_update/n9aaaaaaaaaaaaa", &json!({ "doc": { "stars": 3 } })).await;
    assert_eq!(status, 200);
    let (_, doc) = admin.get("/api/es/notes/_doc/n9aaaaaaaaaaaaa").await;
    assert_eq!((doc["found"].as_bool(), doc["_source"]["stars"].as_f64()), (Some(true), Some(3.0)));
    let (status, _) = admin.put("/api/es/notes/_create/n9aaaaaaaaaaaaa", &json!({ "title": "Again" })).await;
    assert_eq!(status, 409);
    assert_eq!(admin.delete("/api/es/notes/_doc/n9aaaaaaaaaaaaa").await, 200);
    let (status, gone) = admin.get("/api/es/notes/_doc/n9aaaaaaaaaaaaa").await;
    assert_eq!((status, gone["found"].as_bool()), (404, Some(false)));

    let (_, map) = admin.get("/api/es/notes/_mapping").await;
    assert_eq!(map["notes"]["mappings"]["properties"]["title"]["type"], "text");
    assert_eq!(map["notes"]["mappings"]["properties"]["stars"]["type"], "double");
}

#[tokio::test]
async fn clients_sign_in_with_an_api_key_or_basic() {
    let s = notes().await;
    let http = reqwest::Client::new();
    assert_ne!(s.anon().delete("/api/es/notes/_doc/n1aaaaaaaaaaaaa").await, 200);
    let url = format!("{}/api/es/notes/_doc/n1aaaaaaaaaaaaa", s.base);
    let key = http.delete(&url).header("authorization", format!("ApiKey {}", s.admin_token)).send().await.unwrap();
    assert_eq!(key.status(), 200);
    assert_eq!(key.headers()["x-elastic-product"], "Elasticsearch");
    let url = format!("{}/api/es/notes/_doc/n2aaaaaaaaaaaaa", s.base);
    let basic = http.delete(&url).basic_auth("elastic", Some(&s.admin_token)).send().await.unwrap();
    assert_eq!(basic.status(), 200);
}

#[tokio::test]
async fn an_index_shows_only_what_the_caller_may_read() {
    let s = notes().await;
    let admin = s.admin();
    let (status, out) = admin
        .post(
            "/api/collections",
            &json!({ "name": "vault", "schema": [{ "name": "code", "type": "text" }], "rules": {} }),
        )
        .await;
    assert_eq!(status, 201, "{out}");
    let (status, _) = admin
        .patch(
            "/api/collections/notes",
            &json!({ "schema": [
                { "name": "title", "type": "text", "searchable": true },
                { "name": "tag", "type": "text" },
                { "name": "stars", "type": "number" },
                { "name": "day", "type": "date" },
                { "name": "secret", "type": "text", "visible": "@request.auth.id != null" }
            ] }),
        )
        .await;
    assert_eq!(status, 200);
    let anon = s.anon();
    // Fields the caller may not read are not in the mapping.
    let (_, map) = anon.get("/api/es/notes/_mapping").await;
    let props = &map["notes"]["mappings"]["properties"];
    assert!(props.get("title").is_some() && props.get("secret").is_none(), "{map}");
    let (_, map) = admin.get("/api/es/notes/_mapping").await;
    assert!(map["notes"]["mappings"]["properties"].get("secret").is_some());
    // A collection the caller may not read: no mapping, and not said to exist.
    let (status, _) = anon.get("/api/es/vault/_mapping").await;
    assert!(status == 403 || status == 404, "{status}");
    let http = reqwest::Client::new();
    let head = http.head(format!("{}/api/es/vault", s.base)).send().await.unwrap();
    assert_eq!(head.status(), 404);
    let (status, _) = anon.post("/api/es/vault/_search", &json!({})).await;
    assert!(status == 403 || status == 404, "{status}");
}
