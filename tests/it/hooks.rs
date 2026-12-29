//! Write hooks shipped in the app bundle.
//!
//! The constraint under test is the one an API rule cannot express: "nobody
//! may be responsible for more than two classes" is about rows other than the
//! one being written, so it has to count.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;
use sluurp::apps::App;

const EDNA: &str = "edna@springfield.k12.us";
const HOST: &str = "school.example.com";

/// Publish a bundle whose `hooks/` directory holds these sources.
async fn deploy(s: &Server, hooks: &[(&str, &str)]) {
    let dir = crate::harness::scratch_dir("sluurp-hook");
    std::fs::create_dir_all(dir.join("hooks")).unwrap();
    std::fs::write(dir.join("index.html"), "<h1>school</h1>").unwrap();
    for (name, source) in hooks {
        std::fs::write(dir.join("hooks").join(format!("{name}.js")), source).unwrap();
    }

    let control = s.control().await;
    let manifest = sluurp::bundles::push(control.as_ref(), &dir, None, now())
        .await
        .unwrap();
    sluurp::bundles::deploy(control.as_ref(), "prod", &manifest.id, "test", now())
        .await
        .unwrap();
    control
        .put_app(App {
            name: "school".into(),
            project: "default".into(),
            channel: "prod".into(),
            host: Some(HOST.into()),
            signups: Default::default(),
            created_at: now(),
        })
        .await
        .unwrap();

    let _ = std::fs::remove_dir_all(&dir);
}

fn now() -> String {
    sluurp::sys::Sys::production().clock.now()
}

/// The rule the example ships, in the smallest form that shows the behaviour.
const CLASS_LIMIT: &str = r#"
export const LIMIT = 2;

async function enforce({ record, previous, db, reject }) {
  const teacher = record.responsible;
  if (!teacher) return;
  if (previous && previous.responsible === teacher) return;

  const held = await db.count("classes", `responsible = "${teacher}"`);
  if (held >= LIMIT) reject(`already responsible for ${held} classes`);
}

export const beforeCreate = enforce;
export const beforeUpdate = enforce;

export async function candidates({ field, db }) {
  if (field !== "responsible") return null;
  const people = await db.list("users", { perPage: 50 });
  const classes = await db.list("classes", { perPage: 500 });

  const held = new Map();
  for (const c of classes.items) {
    if (c.responsible) held.set(c.responsible, (held.get(c.responsible) ?? 0) + 1);
  }

  return people.items.map((p) => ({
    value: p.id,
    label: `${p.first_name} ${p.family_name}`,
    disabled: (held.get(p.id) ?? 0) >= LIMIT,
    reason: (held.get(p.id) ?? 0) >= LIMIT ? "at the limit" : "",
  }));
}
"#;

/// Create a class for a teacher, returning the status and body.
async fn add_class(s: &Server, name: &str, teacher: &str) -> (u16, serde_json::Value) {
    let admin = s.admin();
    let (_, orgs) = admin.get("/api/collections/orgs/records").await;
    let org = orgs["items"][0]["id"].as_str().unwrap().to_string();

    admin
        .with_host(HOST)
        .post(
            "/api/collections/classes/records",
            &json!({ "name": name, "org": org, "responsible": teacher }),
        )
        .await
}

#[tokio::test]
async fn a_hook_refuses_a_write_that_breaks_a_count() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(&s, &[("classes", CLASS_LIMIT)]).await;

    // Up to the limit is allowed.
    for name in ["5A", "5B"] {
        let (status, body) = add_class(&s, name, "elizabethhoov").await;
        assert_eq!(status, 201, "{name}: {body}");
    }

    // Past it is not, and the refusal says why.
    let (status, body) = add_class(&s, "5C", "elizabethhoov").await;
    assert_eq!(status, 403, "{body}");
    assert!(
        body["message"]
            .as_str()
            .unwrap_or_default()
            .contains("already responsible for 2 classes"),
        "unhelpful refusal: {body}"
    );

    // And the row really was not written.
    let admin = s.admin();
    let (_, page) = admin
        .get("/api/collections/classes/records?filter=responsible%20%3D%20%22elizabethhoov%22")
        .await;
    assert_eq!(page["totalItems"], 2, "{page}");
}

#[tokio::test]
async fn a_hook_leaves_unrelated_writes_alone() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(&s, &[("classes", CLASS_LIMIT)]).await;

    let (status, body) = add_class(&s, "5A", "elizabethhoov").await;
    assert_eq!(status, 201, "{body}");

    // A different teacher is nowhere near the limit.
    let (status, body) = add_class(&s, "6A", "elizabethhoov").await;
    assert_eq!(status, 201, "{body}");

    // Renaming a class does not change who is responsible for it, so the
    // count is not re-checked against itself.
    let admin = s.admin();
    let (_, page) = admin
        .get("/api/collections/classes/records?filter=name%20%3D%20%225A%22")
        .await;
    let id = page["items"][0]["id"].as_str().unwrap().to_string();

    let (status, body) = admin
        .with_host(HOST)
        .patch(
            &format!("/api/collections/classes/records/{id}"),
            &json!({ "name": "5A upper" }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
}

#[tokio::test]
async fn a_hook_sees_rows_the_caller_cannot() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "classes",
            r#"
            export function beforeCreate({ db, reject }) {
              // `users.list` requires an authenticated caller; a hook is not
              // subject to that, which is the point — a policy that could only
              // see what the caller sees could not enforce anything global.
              const page = db.list("users", { perPage: 100 });
              reject(`saw ${page.totalItems} users`);
            }
            "#,
        )],
    )
    .await;

    let (status, body) = add_class(&s, "7A", "elizabethhoov").await;
    assert_eq!(status, 403, "{body}");
    let message = body["message"].as_str().unwrap_or_default();
    assert!(message.starts_with("saw "), "{body}");
    assert_ne!(message, "saw 0 users", "the hook read as the caller");
}

#[tokio::test]
async fn a_hook_may_rewrite_the_record() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "classes",
            r#"
            export function beforeCreate({ record }) {
              // Returning a record replaces it, so a hook can normalise a
              // value rather than only refusing one.
              return { ...record, name: String(record.name).toUpperCase() };
            }
            "#,
        )],
    )
    .await;

    let (status, body) = add_class(&s, "8a", "marjesimpson0").await;
    assert_eq!(status, 201, "{body}");
    assert_eq!(body["name"], "8A");
}

#[tokio::test]
async fn a_refusal_is_not_a_crash() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "classes",
            r#"
            export function beforeCreate() {
              // A bug, not a decision: this must not read as a refusal.
              return missingFunction();
            }
            "#,
        )],
    )
    .await;

    let (status, body) = add_class(&s, "9A", "marjesimpson0").await;
    assert_eq!(
        status, 400,
        "a thrown error should not become a 403: {body}"
    );
    assert!(
        body["message"]
            .as_str()
            .unwrap_or_default()
            .contains("hook failed"),
        "{body}"
    );
}

#[tokio::test]
async fn candidates_answer_the_picker_with_the_same_rule() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(&s, &[("classes", CLASS_LIMIT)]).await;

    // Before: nobody is at the limit.
    let (status, body) = s
        .admin()
        .with_host(HOST)
        .get("/api/collections/classes/options/responsible")
        .await;
    assert_eq!(status, 200, "{body}");
    let items = body["items"].as_array().unwrap();
    assert!(!items.is_empty());
    assert!(
        items.iter().all(|i| i["disabled"] == false),
        "nobody should be at the limit yet: {body}"
    );

    // Once Edna reaches the limit the picker says so, before anyone tries to
    // save.
    for name in ["5A", "5B"] {
        let (status, body) = add_class(&s, name, "elizabethhoov").await;
        assert_eq!(status, 201, "{name}: {body}");
    }

    let (_, body) = s
        .admin()
        .with_host(HOST)
        .get("/api/collections/classes/options/responsible")
        .await;
    let items = body["items"].as_array().unwrap();
    let edna = items
        .iter()
        .find(|i| i["value"] == "elizabethhoov")
        .expect("Edna should still be listed, not hidden");
    assert_eq!(edna["disabled"], true, "{body}");
    assert_eq!(edna["reason"], "at the limit");

    // Everyone else is still available.
    assert!(
        items
            .iter()
            .any(|i| i["value"] != "elizabethhoov" && i["disabled"] == false),
        "{body}"
    );
}

#[tokio::test]
async fn a_collection_without_a_hook_is_unaffected() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(&s, &[("classes", CLASS_LIMIT)]).await;

    // `absences` ships no hook, so writes to it are exactly as they were.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (_, classes) = edna.get("/api/collections/classes/records").await;
    let (_, pupils) = edna.get("/api/collections/users/records").await;

    let (status, body) = edna
        .with_host(HOST)
        .post(
            "/api/collections/absences/records",
            &json!({
                "class": classes["items"][0]["id"],
                "user": pupils["items"][0]["id"],
                "date": "2026-11-02T00:00:00Z",
                "first_half": true,
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
}

#[tokio::test]
async fn options_fall_back_to_a_plain_search_without_a_hook() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(&s, &[]).await;

    let admin = s.admin();
    let (status, body) = admin
        .with_host(HOST)
        .get("/api/collections/classes/options/responsible?term=krab")
        .await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["collection"], "users");

    let items = body["items"].as_array().unwrap();
    assert_eq!(items.len(), 1, "the term should narrow the list: {body}");
    assert_eq!(items[0]["value"], "ednakrabappel");
    assert_eq!(items[0]["label"], "Edna Krabappel");
}

/// A batch runs in one transaction; a hook is a script outside it that would
/// wait for the lock the batch holds. So a batch leaves hooked collections alone.
#[tokio::test]
async fn a_batch_refuses_a_collection_with_a_hook() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(&s, &[("classes", CLASS_LIMIT)]).await;
    let (status, body) = s
        .admin()
        .with_host(HOST)
        .post(
            "/api/batch",
            &json!({ "requests": [{ "method": "POST", "url": "/api/collections/classes/records", "body": { "name": "5B" } }] }),
        )
        .await;
    assert_eq!(status, 400, "{body}");
    assert!(
        body["message"]
            .as_str()
            .unwrap_or("")
            .contains("classes has a hook"),
        "{body}"
    );
}
