//! `@@` in filters: full-text search of a field, along relations, by each
//! collection's own index and as the caller may read it.

use crate::harness::Server;
use serde_json::{Value, json};

const OPEN: &str = r#"{ "list": "", "view": "", "create": "", "update": "", "delete": "" }"#;

async fn orgs_and_members() -> Server {
    seeded(Server::start().await).await
}

async fn seeded(s: Server) -> Server {
    let admin = s.admin();
    let rules: Value = serde_json::from_str(OPEN).unwrap();
    for body in [
        json!({ "name": "countries", "schema": [{ "name": "name", "type": "text" }], "rules": rules }),
        json!({ "name": "orgs", "schema": [
            { "name": "name", "type": "text" },
            { "name": "about", "type": "text" },
            { "name": "notes", "type": "text", "visible": "@request.auth.id != null" },
            { "name": "country", "type": "relation", "relation": "countries" }
        ], "rules": rules }),
        json!({ "name": "members", "schema": [
            { "name": "name", "type": "text" },
            { "name": "org", "type": "relation", "relation": "orgs" }
        ], "rules": rules }),
    ] {
        let (status, out) = admin.post("/api/collections", &body).await;
        assert_eq!(status, 201, "{out}");
    }
    let make = |c: &str, body: Value| {
        let admin = s.admin();
        let c = c.to_string();
        async move { admin.post(&format!("/api/collections/{c}/records"), &body).await.1["id"].as_str().unwrap().to_string() }
    };
    let be = make("countries", json!({ "name": "Belgium" })).await;
    let ro = make("countries", json!({ "name": "Romania" })).await;
    let acme = make("orgs", json!({ "name": "Acme Robotics", "about": "Warehouse automation", "notes": "takeover rumour", "country": be })).await;
    let bake = make("orgs", json!({ "name": "Bread & Co", "about": "Bakeries", "country": ro })).await;
    make("members", json!({ "name": "Ana", "org": acme })).await;
    make("members", json!({ "name": "Bob", "org": bake })).await;
    make("members", json!({ "name": "Cy", "org": acme })).await;
    s
}

async fn names(s: &Server, filter: &str) -> (u16, Vec<String>) {
    let url = format!("/api/collections/members/records?sort=name&expand=org&filter={}", urlencode(filter));
    let (status, page) = s.anon().get(&url).await;
    let names = page["items"].as_array().map(|items| items.iter().map(|r| r["name"].as_str().unwrap().to_string()).collect()).unwrap_or_default();
    (status, names)
}

fn urlencode(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

#[tokio::test]
async fn words_are_found_along_relations() {
    let s = orgs_and_members().await;
    // A field of the related record, by its words (prefixes too), and the org it is in returned beside.
    assert_eq!(names(&s, r#"org.name @@ "robot""#).await, (200, vec!["Ana".into(), "Cy".into()]));
    let (_, page) = s.anon().get(&format!("/api/collections/members/records?expand=org&filter={}", urlencode(r#"org.name @@ "acme""#))).await;
    assert_eq!(page["items"][0]["expand"]["org"]["name"], "Acme Robotics");
    // The relation itself: any of its searchable fields.
    assert_eq!(names(&s, r#"org @@ "bakeries""#).await.1, ["Bob"]);
    // Two relations deep, and combined with other conditions.
    assert_eq!(names(&s, r#"org.country.name @@ "belgium" && name != "Cy""#).await.1, ["Ana"]);
    assert_eq!(names(&s, r#"org.country @@ "romania" || org @@ "warehouse""#).await.1, ["Ana", "Bob", "Cy"]);
    // The other way round: orgs that have a member called Bob.
    let (_, orgs) = s.anon().get(&format!("/api/collections/orgs/records?filter={}", urlencode(r#"members_via_org.name @@ "bob""#))).await;
    assert_eq!(orgs["items"][0]["name"], "Bread & Co");
    // A field the caller may not see cannot be searched for what it holds, by name or as part of the whole.
    assert_eq!(names(&s, r#"org @@ "rumour""#).await.1, Vec::<String>::new());
    assert_eq!(names(&s, r#"org.notes @@ "rumour""#).await.0, 400);
    // A field that is not searchable is said plainly.
    assert_eq!(names(&s, r#"org.country @@ "x" && org.id @@ "x""#).await.0, 400);
}

#[tokio::test]
async fn the_es_api_reads_paths_the_same_way() {
    let s = seeded(Server::start_with_plugins(&["elasticsearch"]).await).await;
    let (status, found) = s
        .anon()
        .post("/api/es/members/_search", &json!({ "query": { "bool": { "filter": [{ "match": { "org.name": "acme" } }] } }, "sort": ["name"] }))
        .await;
    assert_eq!(status, 200, "{found}");
    let got: Vec<_> = found["hits"]["hits"].as_array().unwrap().iter().map(|h| h["_source"]["name"].clone()).collect();
    assert_eq!(got, [json!("Ana"), json!("Cy")]);
    let (_, found) = s
        .anon()
        .post("/api/es/members/_search", &json!({ "query": { "multi_match": { "query": "belgium", "fields": ["org.country.name"] } } }))
        .await;
    assert_eq!(found["hits"]["total"]["value"], 2);
}

#[tokio::test]
async fn fields_pick_what_comes_back_at_any_depth() {
    let s = orgs_and_members().await;
    let filter = urlencode(r#"org.name @@ "acme""#);
    let (status, page) = s
        .anon()
        .get(&format!("/api/collections/members/records?sort=name&filter={filter}&expand=org.country&fields=name,expand.org.name,expand.org.expand.country.name"))
        .await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(
        page["items"][0],
        json!({ "name": "Ana", "expand": { "org": { "name": "Acme Robotics", "expand": { "country": { "name": "Belgium" } } } } })
    );
    // The object form: the org's name only, the member whole.
    let expand = urlencode(r#"{"org": {"fields": "name"}}"#);
    let (_, page) = s.anon().get(&format!("/api/collections/members/records?sort=name&filter={filter}&expand={expand}")).await;
    let ana = &page["items"][0];
    assert_eq!(ana["name"], "Ana");
    assert!(ana["id"].is_string() && ana["org"].is_string());
    assert_eq!(ana["expand"]["org"], json!({ "name": "Acme Robotics" }));
    // One record, and a bad list refused.
    let id = ana["id"].as_str().unwrap();
    let (_, one) = s.anon().get(&format!("/api/collections/members/records/{id}?fields=name")).await;
    assert_eq!(one, json!({ "name": "Ana" }));
    let (status, _) = s.anon().get("/api/collections/members/records?fields=name%3Bdrop").await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn related_matches_rank_and_each_score_is_returned() {
    let s = orgs_and_members().await;
    let admin = s.admin();
    let (_, org) = admin.post("/api/collections/orgs/records", &json!({ "name": "Acme" })).await;
    admin.post("/api/collections/members/records", &json!({ "name": "Dee", "org": org["id"] })).await;

    // Best first: all of "Acme" matches, only half of "Acme Robotics".
    let filter = urlencode(r#"org.name @@ "acme""#);
    let (_, page) = s.anon().get(&format!("/api/collections/members/records?filter={filter}")).await;
    let items = page["items"].as_array().unwrap();
    assert_eq!(items.len(), 3);
    assert_eq!(items[0]["name"], "Dee");
    let first = &items[0];
    assert!(first["_scores"]["org.name"].as_f64().unwrap() > items[1]["_scores"]["org.name"].as_f64().unwrap());
    assert_eq!(first["_score"], first["_scores"]["org.name"]);

    // Each source by name, to weigh as the caller likes: the row's own words and the org's.
    let filter = urlencode(r#"org @@ "acme" || org.country.name @@ "romania""#);
    let (_, page) = s.anon().get(&format!("/api/collections/members/records?search=ana&filter={filter}")).await;
    let ana = &page["items"][0];
    assert_eq!(ana["name"], "Ana");
    let scores = ana["_scores"].as_object().unwrap();
    let mut keys: Vec<_> = scores.keys().collect();
    keys.sort();
    assert_eq!(keys, ["org", "org.country.name", "search"]);
    assert!(scores["search"].as_f64().unwrap() > 0.0 && scores["org"].as_f64().unwrap() > 0.0);
    // Ana's org is in Belgium: that part found nothing for her.
    assert!(scores["org.country.name"].is_null());
    let sum = scores["search"].as_f64().unwrap() + scores["org"].as_f64().unwrap();
    assert!((ana["_score"].as_f64().unwrap() - sum).abs() < 1e-9);

    // By meaning too: closest first, the likeness and the org's words each kept.
    let filter = urlencode(r#"org.name @@ "acme""#);
    let (status, page) = s.anon().get(&format!("/api/collections/members/records?near=ana&filter={filter}")).await;
    assert_eq!(status, 200, "{page}");
    let top = &page["items"][0];
    assert_eq!(top["name"], "Ana");
    assert!(top["_scores"]["near"].as_f64().is_some() && top["_scores"]["org.name"].as_f64().is_some(), "{top}");
    assert_eq!(top["_score"], top["_scores"]["near"]);

    // A sort wins over the ranking.
    let filter = urlencode(r#"org.name @@ "acme""#);
    let (_, page) = s.anon().get(&format!("/api/collections/members/records?sort=-name&filter={filter}")).await;
    assert_eq!(page["items"][0]["name"], "Dee");
    let (_, page) = s.anon().get(&format!("/api/collections/members/records?sort=name&filter={filter}")).await;
    assert_eq!(page["items"][0]["name"], "Ana");
}
