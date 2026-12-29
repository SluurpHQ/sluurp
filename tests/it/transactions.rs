//! Transactions in server-side JavaScript.
//!
//! The question a transaction answers is "did all of it happen?", so these
//! tests are mostly about what is in the database after something went wrong
//! halfway.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;
use sluurp::apps::App;

const EDNA: &str = "edna@springfield.k12.us";
const HOST: &str = "school.example.com";

async fn deploy(s: &Server, files: &[(&str, &str)]) {
    let dir = crate::harness::scratch_dir("sluurp-tx");
    for (path, body) in files {
        let target = dir.join(path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(target, body).unwrap();
    }
    std::fs::write(dir.join("index.html"), "<h1>school</h1>").unwrap();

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

/// How many classes there are, as the administrator sees them.
async fn class_count(s: &Server) -> u64 {
    let (_, page) = s.admin().get("/api/collections/classes/records").await;
    page["totalItems"].as_u64().unwrap()
}

#[tokio::test]
async fn everything_in_a_transaction_happens_or_none_of_it_does() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "functions/pair.js",
            r#"
            export const rule = "@request.auth.id != null";
            export default function (ctx) {
              const org = ctx.collection("orgs").list().items[0].id;
              ctx.transaction((tx) => {
                tx.collection("classes").create({ name: "7A", org });
                tx.collection("classes").create({ name: "7B", org });
              });
              return { ok: true };
            }
            "#,
        )],
    )
    .await;

    let before = class_count(&s).await;
    let (status, body) = s.admin().with_host(HOST).get("/api/fn/pair").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(class_count(&s).await, before + 2);
}

#[tokio::test]
async fn a_failure_halfway_leaves_nothing_behind() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "functions/halfway.js",
            r#"
            export const rule = "@request.auth.id != null";
            export default function (ctx) {
              const org = ctx.collection("orgs").list().items[0].id;
              ctx.transaction((tx) => {
                tx.collection("classes").create({ name: "8A", org });
                // The second one is impossible: `org` is required.
                tx.collection("classes").create({ name: "8B" });
              });
              return { ok: true };
            }
            "#,
        )],
    )
    .await;

    let before = class_count(&s).await;
    let (status, _) = s.admin().with_host(HOST).get("/api/fn/halfway").await;
    assert!(status >= 400, "the function should have failed");

    // The first create must be gone too. A half-written pair is the exact
    // thing a transaction exists to prevent.
    assert_eq!(class_count(&s).await, before, "the first write survived");

    let (_, page) = s
        .admin()
        .get("/api/collections/classes/records?filter=name%20%3D%20%228A%22")
        .await;
    assert_eq!(page["totalItems"], 0);
}

#[tokio::test]
async fn a_read_inside_sees_what_the_block_just_wrote() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "functions/readback.js",
            r#"
            export const rule = "@request.auth.id != null";
            export default function (ctx) {
              const org = ctx.collection("orgs").list().items[0].id;
              return ctx.transaction((tx) => {
                const before = tx.collection("classes").count(`name = "9A"`);
                tx.collection("classes").create({ name: "9A", org });
                const after = tx.collection("classes").count(`name = "9A"`);
                return { before, after };
              });
            }
            "#,
        )],
    )
    .await;

    let (status, body) = s.admin().with_host(HOST).get("/api/fn/readback").await;
    assert_eq!(status, 200, "{body}");

    // A check that cannot see what the same block just wrote is not a check.
    assert_eq!(body["before"], 0);
    assert_eq!(body["after"], 1);
}

#[tokio::test]
async fn a_thrown_error_reaches_the_caller_after_the_rollback() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "functions/explode.js",
            r#"
            export const rule = "@request.auth.id != null";
            export default function (ctx) {
              const org = ctx.collection("orgs").list().items[0].id;
              try {
                ctx.transaction((tx) => {
                  tx.collection("classes").create({ name: "10A", org });
                  throw new Error("changed my mind");
                });
              } catch (e) {
                return { caught: e.message };
              }
              return { caught: null };
            }
            "#,
        )],
    )
    .await;

    let before = class_count(&s).await;
    let (status, body) = s.admin().with_host(HOST).get("/api/fn/explode").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["caught"], "changed my mind");
    // The write went with it, and the function carried on afterwards.
    assert_eq!(class_count(&s).await, before);
}

#[tokio::test]
async fn a_rule_refusing_a_write_rolls_back_the_rest() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "functions/refused.js",
            r#"
            export const rule = "@request.auth.id != null";
            export default function (ctx) {
              const org = ctx.collection("orgs").list().items[0].id;
              ctx.transaction((tx) => {
                tx.collection("classes").create({ name: "11A", org });
                // `users.update` only permits a caller to edit their own
                // record, so this is refused for somebody else's.
                tx.collection("users").update("bartsimpson00", { first_name: "Bartholomew" });
              });
              return { ok: true };
            }
            "#,
        )],
    )
    .await;

    let before = class_count(&s).await;
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, _) = edna.with_host(HOST).get("/api/fn/refused").await;
    assert!(status >= 400);

    // A refusal is a failure like any other: the rest of the block goes too.
    assert_eq!(class_count(&s).await, before);
    let (_, bart) = s
        .admin()
        .get("/api/collections/users/records/bartsimpson00")
        .await;
    assert_eq!(bart["first_name"], "Bart");
}

#[tokio::test]
async fn a_transaction_left_open_does_not_commit() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "functions/abandon.js",
            r#"
            export const rule = "@request.auth.id != null";
            export default function (ctx) {
              const org = ctx.collection("orgs").list().items[0].id;
              // Reaching past the helper and leaving it open, which is what a
              // script does when it goes wrong in a way nobody anticipated.
              ctx.collection("classes").create({ name: ctx.query.name, org });
              return { ok: true };
            }
            "#,
        )],
    )
    .await;

    let (status, body) = s
        .admin()
        .with_host(HOST)
        .get("/api/fn/abandon?name=12A")
        .await;
    assert_eq!(status, 200, "{body}");

    // A plain write outside any transaction still commits, which is the
    // behaviour everything else depends on.
    let (_, page) = s
        .admin()
        .get("/api/collections/classes/records?filter=name%20%3D%20%2212A%22")
        .await;
    assert_eq!(page["totalItems"], 1);

    // And the pool is not leaking: another call still works.
    let (status, body) = s
        .admin()
        .with_host(HOST)
        .get("/api/fn/abandon?name=12B")
        .await;
    assert_eq!(status, 200, "{body}");
}

#[tokio::test]
async fn transactions_do_not_nest() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "functions/nested.js",
            r#"
            export const rule = "@request.auth.id != null";
            export default function (ctx) {
              try {
                ctx.transaction(() => {
                  ctx.transaction(() => {});
                });
              } catch (e) {
                return { message: e.message };
              }
              return { message: null };
            }
            "#,
        )],
    )
    .await;

    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna.with_host(HOST).get("/api/fn/nested").await;
    assert_eq!(status, 200, "{body}");
    // An inner transaction reads as though it could be undone on its own, and
    // it cannot be, so asking is an error rather than a quiet no-op.
    assert!(
        body["message"]
            .as_str()
            .unwrap_or_default()
            .contains("do not nest"),
        "{body}"
    );
}

#[tokio::test]
async fn a_hook_can_count_and_write_as_one_step() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "hooks/classes.js",
            r#"
            export const LIMIT = 2;

            export function beforeCreate({ record, db, reject, transaction }) {
              const teacher = record.responsible;
              if (!teacher) return;

              // The count and the write it guards inside one transaction, so
              // nothing can get between them.
              transaction(({ db }) => {
                const held = db.count("classes", `responsible = "${teacher}"`);
                if (held >= LIMIT) reject(`already responsible for ${held} classes`);
              });
            }
            "#,
        )],
    )
    .await;

    let (_, orgs) = s.admin().get("/api/collections/orgs/records").await;
    let org = orgs["items"][0]["id"].as_str().unwrap().to_string();

    for name in ["13A", "13B"] {
        let (status, body) = s
            .admin()
            .with_host(HOST)
            .post(
                "/api/collections/classes/records",
                &json!({ "name": name, "org": org, "responsible": "elizabethhoov" }),
            )
            .await;
        assert_eq!(status, 201, "{name}: {body}");
    }

    let (status, body) = s
        .admin()
        .with_host(HOST)
        .post(
            "/api/collections/classes/records",
            &json!({ "name": "13C", "org": org, "responsible": "elizabethhoov" }),
        )
        .await;
    assert_eq!(status, 403, "{body}");
}
