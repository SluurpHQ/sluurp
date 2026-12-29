//! `/api/openapi.json`: the API as it is now, for superusers.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::{Value, json};

fn refs(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::Object(m) => {
            if let Some(Value::String(r)) = m.get("$ref") {
                out.push(r.clone());
            }
            m.values().for_each(|x| refs(x, out));
        }
        Value::Array(a) => a.iter().for_each(|x| refs(x, out)),
        _ => {}
    }
}

#[tokio::test]
async fn the_document_describes_every_collection_and_resolves() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();
    let (status, _) = admin
        .post(
            "/api/collections",
            &json!({ "name": "absence_counts", "type": "view",
                     "query": "SELECT user AS id, count(*) AS absences FROM absences GROUP BY user" }),
        )
        .await;
    assert_eq!(status, 201);

    let (status, doc) = admin.get("/api/openapi.json").await;
    assert_eq!(status, 200, "{doc}");
    assert_eq!(doc["openapi"], "3.1.0");
    let paths = &doc["paths"];
    let grades = &paths["/api/collections/grades/records"];
    assert!(
        grades["get"].is_object() && grades["post"].is_object(),
        "{grades}"
    );
    assert!(
        grades["get"]["description"]
            .as_str()
            .unwrap()
            .contains("@request.auth.staff"),
        "{grades}"
    );
    // A view is read: no create, update or delete.
    let view = &paths["/api/collections/absence_counts/records"];
    assert!(view["get"].is_object() && view["post"].is_null(), "{view}");
    assert!(paths["/api/collections/absence_counts/records/{id}"]["patch"].is_null());
    // The fields, typed.
    let grade = &doc["components"]["schemas"]["Grades"]["properties"];
    assert_eq!(grade["student"]["type"], "string", "{grade}");
    // Every reference points at something.
    let mut all = Vec::new();
    refs(&doc, &mut all);
    for r in all {
        let name = r.trim_start_matches("#/components/schemas/");
        assert!(
            doc["components"]["schemas"][name].is_object(),
            "{r} resolves"
        );
    }

    // For superusers: a signed-in pupil is refused.
    let lisa = s
        .login("users", "lisa@springfield.k12.us", USER_PASSWORD)
        .await;
    let (status, _) = lisa.get("/api/openapi.json").await;
    assert_eq!(status, 403);
}
