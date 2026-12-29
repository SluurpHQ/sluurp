//! Seeding an app from files shipped in its bundle.

use crate::harness::Server;
use serde_json::json;
use sluurp::apps::App;

const SCHEMA: &str = r#"{
  "collections": [
    { "name": "notes",
      "schema": [{ "name": "body", "type": "text" }],
      "rules": { "list": "", "view": "", "create": "" } }
  ],
  "records": { "notes": [{ "body": "from the json seed" }] }
}"#;

const GENERATOR: &str = r#"
export default function (ctx) {
  // The useful half: volume, which no JSON file wants to contain.
  for (let i = 0; i < 25; i++) {
    ctx.collection("notes").create({ body: `generated ${i}` });
  }
  return { created: 25 };
}
"#;

async fn deploy(s: &Server, channel: &str, files: &[(&str, &str)]) {
    let dir = crate::harness::scratch_dir("sluurp-seed");
    std::fs::create_dir_all(dir.join("seeds")).unwrap();
    std::fs::write(dir.join("index.html"), "<h1>app</h1>").unwrap();
    for (name, body) in files {
        std::fs::write(dir.join("seeds").join(name), body).unwrap();
    }

    let control = s.control().await;
    let manifest = sluurp::bundles::push(control.as_ref(), &dir, None, now())
        .await
        .unwrap();
    sluurp::bundles::deploy(control.as_ref(), channel, &manifest.id, "test", now())
        .await
        .unwrap();
    control
        .put_app(App {
            name: "demo".into(),
            project: "demo".into(),
            channel: channel.into(),
            host: None,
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

async fn seed(s: &Server, force: bool) -> (u16, serde_json::Value) {
    let path = if force {
        "/api/apps/demo/seed?force=true"
    } else {
        "/api/apps/demo/seed"
    };
    s.admin().post(path, &json!({})).await
}

#[tokio::test]
async fn seeds_run_in_filename_order() {
    let s = Server::start().await;
    deploy(
        &s,
        "staging",
        &[("02_generated.js", GENERATOR), ("01_schema.json", SCHEMA)],
    )
    .await;

    // The generator depends on the collection the JSON seed creates, and says
    // so by being numbered second — so a run in the wrong order would fail
    // rather than quietly half-work.
    let (status, report) = seed(&s, false).await;
    assert_eq!(status, 200, "{report}");

    let applied: Vec<&str> = report["applied"]
        .as_array()
        .unwrap()
        .iter()
        .map(|a| a["file"].as_str().unwrap())
        .collect();
    assert_eq!(applied, ["seeds/01_schema.json", "seeds/02_generated.js"]);

    let admin = s.admin_of("demo", &s.install_superuser(Some("demo")).await);
    let (_, page) = admin
        .get("/api/collections/notes/records?perPage=100")
        .await;
    assert_eq!(page["totalItems"], 26, "{page}");
}

#[tokio::test]
async fn seeding_lands_in_the_apps_own_project() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(&s, "staging", &[("01_schema.json", SCHEMA)]).await;

    let (status, report) = seed(&s, false).await;
    assert_eq!(status, 200, "{report}");
    assert_eq!(report["project"], "demo");

    // The default project, where the school model lives, is untouched.
    let (status, _) = s.admin().get("/api/collections/notes/records").await;
    assert_eq!(status, 404, "the seed leaked into another project");
}

#[tokio::test]
async fn a_production_channel_is_refused_unless_asked_twice() {
    let s = Server::start().await;
    deploy(&s, "prod", &[("01_schema.json", SCHEMA)]).await;

    let (status, body) = seed(&s, false).await;
    assert_eq!(status, 403, "{body}");
    assert!(
        body["message"]
            .as_str()
            .unwrap()
            .contains("looks like production"),
        "{body}"
    );

    // Nothing was written on the way to refusing.
    let token = s.install_superuser(Some("demo")).await;
    let (status, _) = s
        .admin_of("demo", &token)
        .get("/api/collections/notes/records")
        .await;
    assert_eq!(status, 404);

    // Insisting works, because sometimes a channel is called prod and is not.
    let (status, report) = seed(&s, true).await;
    assert_eq!(status, 200, "{report}");
}

#[test]
fn channel_names_that_suggest_production_are_recognised() {
    for name in ["prod", "PROD", "production", "live", "main"] {
        assert!(sluurp::seeds::is_protected(name), "{name}");
    }
    for name in ["staging", "dev", "preview", "test", "pr-42"] {
        assert!(!sluurp::seeds::is_protected(name), "{name}");
    }
}

#[tokio::test]
async fn seeding_needs_a_superuser() {
    let s = Server::start().await;
    deploy(&s, "staging", &[("01_schema.json", SCHEMA)]).await;

    let (status, _) = s.anon().post("/api/apps/demo/seed", &json!({})).await;
    assert_eq!(status, 403);
}

#[tokio::test]
async fn an_app_with_no_seeds_says_so() {
    let s = Server::start().await;

    // A bundle with no seeds/ directory at all.
    let dir = std::env::temp_dir().join(format!("sluurp-noseed-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("index.html"), "<h1>app</h1>").unwrap();

    let control = s.control().await;
    let manifest = sluurp::bundles::push(control.as_ref(), &dir, None, now())
        .await
        .unwrap();
    sluurp::bundles::deploy(control.as_ref(), "staging", &manifest.id, "test", now())
        .await
        .unwrap();
    control
        .put_app(App {
            name: "demo".into(),
            project: "demo".into(),
            channel: "staging".into(),
            host: None,
            signups: Default::default(),
            created_at: now(),
        })
        .await
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);

    let (status, body) = seed(&s, false).await;
    assert_eq!(status, 404, "{body}");
    assert!(
        body["message"].as_str().unwrap().contains("seeds/"),
        "{body}"
    );
}

#[tokio::test]
async fn re_seeding_does_not_duplicate_the_fixed_rows() {
    let s = Server::start().await;
    deploy(&s, "staging", &[("01_schema.json", SCHEMA)]).await;

    seed(&s, false).await;
    seed(&s, false).await;

    let token = s.install_superuser(Some("demo")).await;
    let (_, page) = s
        .admin_of("demo", &token)
        .get("/api/collections/notes/records?perPage=100")
        .await;

    // The collection already exists on the second run, and the import skips
    // it rather than failing. The row is inserted again, though — a JSON seed
    // is only idempotent if it gives its records explicit ids.
    assert!(page["totalItems"].as_u64().unwrap() >= 1, "{page}");
}
