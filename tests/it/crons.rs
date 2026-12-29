//! Scheduled jobs: a function that asks for a clock, and the backup.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;
use sluurp::apps::App;

async fn deploy(s: &Server, functions: &[(&str, &str)]) {
    let dir = crate::harness::scratch_dir("sluurp-cron");
    std::fs::create_dir_all(dir.join("jobs")).unwrap();
    std::fs::write(dir.join("index.html"), "<h1>school</h1>").unwrap();
    for (name, source) in functions {
        let file = if name.contains('.') {
            name.to_string()
        } else {
            format!("{name}.js")
        };
        std::fs::write(dir.join("jobs").join(file), source).unwrap();
    }
    let control = s.control().await;
    let now = sluurp::sys::Sys::production().clock.now();
    let manifest = sluurp::bundles::push(control.as_ref(), &dir, None, now.clone())
        .await
        .unwrap();
    sluurp::bundles::deploy(control.as_ref(), "prod", &manifest.id, "test", now.clone())
        .await
        .unwrap();
    control
        .put_app(App {
            name: "school".into(),
            project: "default".into(),
            channel: "prod".into(),
            host: Some("school.example.com".into()),
            signups: Default::default(),
            created_at: now,
        })
        .await
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}

const TIDY: &str = r#"
export const schedule = "0 6 * * 1-5";
export default async function (ctx) {
  if (ctx.method !== "CRON") return { status: 400, body: { message: "scheduled only" } };
  await ctx.collection("lessons").create({ class: "class4a0000000", weekday: 5, slot: 8, subject: "Tidied" });
  return { status: 200, body: {} };
}
"#;

#[tokio::test]
async fn a_job_runs_on_its_schedule_as_the_system_and_is_never_served() {
    // Serving apps by hostname, so the app's files are really served here.
    let s = Server::start_serving_apps().await;
    s.seed_school().await;
    deploy(
        &s,
        &[
            ("tidy", TIDY),
            ("plain", "export default () => ({ status: 200, body: {} })"),
        ],
    )
    .await;
    let admin = s.admin();

    let (status, list) = admin.get("/api/crons").await;
    assert_eq!(status, 200, "{list}");
    let items = list["items"].as_array().unwrap();
    let tidy = items
        .iter()
        .find(|j| j["id"] == "job:default:tidy")
        .unwrap_or_else(|| panic!("the function was not listed: {list}"));
    assert_eq!(tidy["schedule"], "0 6 * * 1-5");
    assert!(tidy["next"].as_str().is_some(), "{tidy}");
    // A module in jobs/ without a schedule is not a job.
    assert!(
        !items.iter().any(|j| j["id"] == "job:default:plain"),
        "{list}"
    );

    let (status, run) = admin
        .post("/api/crons/job:default:tidy/run", &json!({}))
        .await;
    assert_eq!(status, 200, "{run}");
    assert_eq!(run["ok"], true, "{run}");

    // Written as the system: pupils may not write lessons, and nobody signed
    // in did.
    let (_, lessons) = admin
        .get("/api/collections/lessons/records?filter=subject%20%3D%20%22Tidied%22")
        .await;
    assert_eq!(lessons["totalItems"], 1, "{lessons}");

    // A job's source is the server's, not a download, while the app's own
    // files are served on the same host as ever.
    let (status, _) = s
        .anon()
        .with_host("school.example.com")
        .get("/index.html")
        .await;
    assert_eq!(status, 200, "the app itself is not being served here");
    let (status, _) = s
        .anon()
        .with_host("school.example.com")
        .get("/jobs/tidy.js")
        .await;
    assert_eq!(status, 404, "the job's source was served");

    let (_, list) = admin.get("/api/crons").await;
    let tidy = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["id"] == "job:default:tidy")
        .unwrap()
        .clone();
    assert_eq!(tidy["runs"][0]["trigger"], "manual", "{tidy}");
}

const NOTE: &str = r#"
export const schedule = "0 6 * * 1-5";
export default async function (ctx) {
  await ctx.collection("notes").create({ title: "Run here" });
  return { status: 200, body: {} };
}
"#;

#[tokio::test]
async fn a_job_run_by_hand_runs_on_the_project_it_is_asked_from() {
    let s = Server::start_serving_apps().await;
    deploy(&s, &[("note", NOTE)]).await;
    // Another project (as a test run makes for itself), with the collection the job writes; the app's has none.
    let token = s.install_superuser(Some("other")).await;
    let other = s.admin_of("other", &token);
    let (status, made) = other
        .post("/api/collections", &json!({ "name": "notes", "schema": [{ "name": "title", "type": "text" }] }))
        .await;
    assert_eq!(status, 201, "{made}");

    let (status, run) = other.post("/api/crons/job:default:note/run", &json!({})).await;
    assert_eq!(status, 200, "{run}");
    assert_eq!(run["ok"], true, "{run}");
    let (_, notes) = other.get("/api/collections/notes/records").await;
    assert_eq!(notes["totalItems"], 1, "{notes}");
    // From the app's own project, as ever: it has no notes to write.
    let (_, run) = s.admin().post("/api/crons/job:default:note/run", &json!({})).await;
    assert_eq!(run["ok"], false, "{run}");
}

#[tokio::test]
async fn the_backup_job_keeps_only_as_many_as_it_is_told() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    let (status, body) = admin
        .put(
            "/api/backups/schedule",
            &json!({ "enabled": true, "schedule": "@daily", "keep": 2 }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (status, _) = admin
        .put(
            "/api/backups/schedule",
            &json!({ "enabled": true, "schedule": "every day", "keep": 2 }),
        )
        .await;
    assert_eq!(status, 400);

    // A manual backup is never pruned by the schedule.
    admin.post("/api/backups", &json!({})).await;
    for _ in 0..3 {
        let (_, run) = admin.post("/api/crons/backup/run", &json!({})).await;
        assert_eq!(run["ok"], true, "{run}");
        // Names are to the second-and-fraction, so three in a row are three.
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    let (_, list) = admin.get("/api/backups").await;
    let reasons: Vec<&str> = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b["reason"].as_str().unwrap())
        .collect();
    assert_eq!(
        reasons.iter().filter(|r| **r == "scheduled").count(),
        2,
        "{list}"
    );
    assert_eq!(
        reasons.iter().filter(|r| **r == "manual").count(),
        1,
        "{list}"
    );

    let edna = s
        .login("users", "edna@springfield.k12.us", USER_PASSWORD)
        .await;
    assert_eq!(edna.get("/api/crons").await.0, 403);
}

const SWEEP: &str = r#"
export const schedule = "@daily";
export default async function (ctx) {
  const lessons = ctx.collection("lessons");
  for (const [slot, subject] of [[9, "Stale"], [10, "Stale"], [11, "Kept"]]) {
    await lessons.create({ class: "class4a0000000", weekday: 5, slot, subject });
  }
  let refused = false;
  try { await lessons.deleteMany(""); } catch { refused = true; }
  if (!refused) throw new Error("an empty filter deleted everything");
  const removed = await lessons.deleteMany('subject = "Stale"');
  if (removed !== 2) throw new Error(`removed ${removed}`);
  return { status: 200, body: { removed } };
}
"#;

#[tokio::test]
async fn delete_many_takes_what_the_filter_names_and_refuses_no_filter() {
    let s = Server::start_serving_apps().await;
    s.seed_school().await;
    deploy(&s, &[("sweep", SWEEP)]).await;
    let admin = s.admin();

    let (status, run) = admin
        .post("/api/crons/job:default:sweep/run", &json!({}))
        .await;
    assert_eq!(status, 200, "{run}");
    assert_eq!(run["ok"], true, "{run}");

    let (_, stale) = admin
        .get("/api/collections/lessons/records?filter=subject%20%3D%20%22Stale%22")
        .await;
    assert_eq!(stale["totalItems"], 0, "{stale}");
    let (_, kept) = admin
        .get("/api/collections/lessons/records?filter=subject%20%3D%20%22Kept%22")
        .await;
    assert_eq!(kept["totalItems"], 1, "{kept}");
}

const TYPED: &str = r#"
import type { Ctx } from "sluurp/server";
export const schedule: string = "@weekly";
interface Lesson { class: string; weekday: number; slot: number; subject: string }
export default async function (ctx: Ctx) {
  const lesson: Lesson = { class: "class4a0000000", weekday: 5, slot: 12, subject: "Typed" };
  await ctx.collection("lessons").create(lesson);
  return { status: 200, body: {} };
}
"#;

#[tokio::test]
async fn a_job_may_be_typescript() {
    let s = Server::start_serving_apps().await;
    s.seed_school().await;
    deploy(&s, &[("typed.ts", TYPED)]).await;
    let admin = s.admin();

    let (_, list) = admin.get("/api/crons").await;
    let typed = list["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["id"] == "job:default:typed")
        .unwrap_or_else(|| panic!("the TypeScript job was not listed: {list}"))
        .clone();
    assert_eq!(typed["label"], "jobs/typed.ts");
    // Read through the annotation.
    assert_eq!(typed["schedule"], "@weekly");

    let (status, run) = admin
        .post("/api/crons/job:default:typed/run", &json!({}))
        .await;
    assert_eq!(status, 200, "{run}");
    assert_eq!(run["ok"], true, "{run}");
    let (_, lessons) = admin
        .get("/api/collections/lessons/records?filter=subject%20%3D%20%22Typed%22")
        .await;
    assert_eq!(lessons["totalItems"], 1, "{lessons}");
}
