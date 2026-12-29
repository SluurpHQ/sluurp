//! The filter language on real rows: relation paths through each related
//! collection's rule, `in`, `!(…)`, starts and ends with, any of a list.

use crate::harness::{Server, USER_PASSWORD};

fn encoded(filter: &str) -> String {
    filter
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' => (b as char).to_string(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

#[tokio::test]
async fn a_relation_path_finds_what_the_ids_would() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();
    let count = |body: &serde_json::Value| body["totalItems"].as_u64().unwrap();

    let (_, classes) = admin
        .get("/api/collections/classes/records?perPage=1")
        .await;
    let class = &classes["items"][0];
    let (id, name) = (
        class["id"].as_str().unwrap(),
        class["name"].as_str().unwrap(),
    );

    let by_id = format!("class = \"{id}\"");
    let by_path = format!("class.name = \"{name}\"");
    let (_, a) = admin
        .get(&format!(
            "/api/collections/absences/records?filter={}",
            encoded(&by_id)
        ))
        .await;
    let (status, b) = admin
        .get(&format!(
            "/api/collections/absences/records?filter={}",
            encoded(&by_path)
        ))
        .await;
    assert_eq!(status, 200, "{b}");
    assert_eq!(count(&a), count(&b), "{a} {b}");

    // Two relations deep: the absence's pupil's class.
    let deep = format!("user.class.name = \"{name}\"");
    let (status, c) = admin
        .get(&format!(
            "/api/collections/absences/records?filter={}",
            encoded(&deep)
        ))
        .await;
    assert_eq!(status, 200, "{c}");
    for row in c["items"].as_array().unwrap() {
        let (_, pupil) = admin
            .get(&format!(
                "/api/collections/users/records/{}",
                row["user"].as_str().unwrap()
            ))
            .await;
        assert_eq!(pupil["class"], id, "{row}");
    }

    // `in`, its opposite, and a group negated, add up.
    let (_, all) = admin.get("/api/collections/absences/records").await;
    let inside = format!("class in (\"{id}\")");
    let outside = format!("class not in (\"{id}\")");
    let (_, i) = admin
        .get(&format!(
            "/api/collections/absences/records?filter={}",
            encoded(&inside)
        ))
        .await;
    let (_, o) = admin
        .get(&format!(
            "/api/collections/absences/records?filter={}",
            encoded(&outside)
        ))
        .await;
    let (_, n) = admin
        .get(&format!(
            "/api/collections/absences/records?filter={}",
            encoded(&format!("!({inside})"))
        ))
        .await;
    assert_eq!(count(&i), count(&a));
    assert_eq!(count(&i) + count(&o), count(&all));
    assert_eq!(count(&n), count(&o));

    // Starts with.
    let (_, lisas) = admin
        .get(&format!(
            "/api/collections/users/records?filter={}",
            encoded("first_name ^= \"Lis\"")
        ))
        .await;
    assert!(
        lisas["items"]
            .as_array()
            .unwrap()
            .iter()
            .all(|u| u["first_name"].as_str().unwrap().starts_with("Lis")),
        "{lisas}"
    );
    assert!(count(&lisas) >= 1, "{lisas}");

    // Not a relation, or not a field there.
    for bad in ["reason.x = 1", "class.nope = 1"] {
        let (status, body) = admin
            .get(&format!(
                "/api/collections/absences/records?filter={}",
                encoded(bad)
            ))
            .await;
        assert_eq!(status, 400, "{bad}: {body}");
    }
}

#[tokio::test]
async fn a_path_through_a_collection_the_caller_cannot_list_finds_nothing() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();
    // medical is for staff: a pupil filtering through it learns nothing.
    let doc = serde_json::json!({
        "collections": [{ "name": "visits", "rules": { "list": "@request.auth.id != null" },
                          "schema": [{ "name": "record", "type": "relation", "relation": "medical" }] }]
    });
    let (status, report) = admin.post("/api/import", &doc).await;
    assert_eq!(status, 200, "{report}");
    let (_, medical) = admin
        .get("/api/collections/medical/records?perPage=1")
        .await;
    let record = medical["items"][0]["id"]
        .as_str()
        .expect("a medical record in the seed")
        .to_string();
    let (status, made) = admin
        .post(
            "/api/collections/visits/records",
            &serde_json::json!({ "record": record }),
        )
        .await;
    assert_eq!(status, 201, "{made}");
    // The staff see it through the path; the pupil, who may list visits but not medical, does not.
    let (_, seen) = admin
        .get(&format!(
            "/api/collections/visits/records?filter={}",
            encoded("record.id != \"\"")
        ))
        .await;
    assert_eq!(seen["totalItems"], 1, "{seen}");
    let lisa = s
        .login("users", "lisa@springfield.k12.us", USER_PASSWORD)
        .await;
    let (status, body) = lisa
        .get(&format!(
            "/api/collections/visits/records?filter={}",
            encoded("record.id != \"\"")
        ))
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["totalItems"], 0, "{body}");
}

/// `skipTotal`: the page without a count of everything that matches.
#[tokio::test]
async fn a_page_can_leave_its_total_uncounted() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();
    let (_, counted) = admin.get("/api/collections/classes/records?perPage=1").await;
    assert!(counted["totalItems"].as_i64().unwrap() > 1, "{counted}");
    let (status, body) = admin.get("/api/collections/classes/records?perPage=1&skipTotal=true").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!((body["totalItems"].as_i64(), body["totalPages"].as_i64()), (Some(-1), Some(-1)), "{body}");
    assert_eq!(body["items"].as_array().unwrap().len(), 1);
}
