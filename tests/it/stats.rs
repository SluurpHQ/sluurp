//! Server statistics.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;
use sluurp::metrics::{Metrics, route_label};
use std::time::Duration;

#[test]
fn route_labels_are_bounded_by_shape_not_by_id() {
    // Ids must not become distinct labels, or the map grows with traffic.
    assert_eq!(
        route_label("/api/collections/absences/records/abc123"),
        route_label("/api/collections/users/records/zzz999")
    );
    assert_eq!(
        route_label("/api/collections/absences/records"),
        "/api/collections/:name/records"
    );
    assert_eq!(route_label("/api/collections"), "/api/collections");
    assert_eq!(route_label("/pupils/bart"), "/ (app)");
}

#[test]
fn buckets_summarise_a_minute_without_keeping_every_sample() {
    let metrics = Metrics::default();
    metrics.record("/api/x", 200, Duration::from_millis(10));
    metrics.record("/api/x", 200, Duration::from_millis(30));
    metrics.record("/api/x", 500, Duration::from_millis(50));
    metrics.record("/api/x", 403, Duration::from_millis(1));

    let totals = metrics.totals();
    assert_eq!(totals.requests, 4);
    assert_eq!(totals.errors, 1, "only 5xx counts as a server error");
    assert_eq!(totals.rejected, 1);
    assert_eq!(totals.auth_failures, 1);

    let bucket = metrics.buckets().pop().unwrap();
    assert_eq!(bucket.requests, 4);
    assert_eq!(bucket.errors, 1);
    assert_eq!(bucket.latency_ms_max, 50);
    assert!(
        (bucket.average_ms() - 22.75).abs() < 0.01,
        "{}",
        bucket.average_ms()
    );
}

#[tokio::test]
async fn stats_are_superuser_only() {
    let s = Server::start().await;
    s.seed_school().await;

    let (status, _) = s.anon().get("/api/admin/stats").await;
    assert_eq!(status, 403);

    let edna = s
        .login("users", "edna@springfield.k12.us", USER_PASSWORD)
        .await;
    let (status, _) = edna.get("/api/admin/stats").await;
    assert_eq!(status, 403);

    let (status, _) = s.admin().get("/api/admin/stats").await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn stats_describe_the_running_server() {
    let s = Server::start().await;
    s.seed_school().await;

    // Traffic worth counting, including something that fails.
    for _ in 0..5 {
        s.admin().get("/api/collections/absences/records").await;
    }
    // A collection with no rules is refused outright, which is what makes it
    // an auth failure. A list rule *filters* rather than refuses, so a
    // collection with one answers 200 with an empty page and counts as a
    // success — which is why this makes its own rather than borrowing one
    // from the example application, whose rules are somebody else's to change.
    let (status, _) = s
        .admin()
        .post(
            "/api/collections",
            &json!({ "name": "ledger", "schema": [{ "name": "entry", "type": "text" }] }),
        )
        .await;
    assert_eq!(status, 201);
    s.anon().get("/api/collections/ledger/records").await;

    let (status, stats) = s.admin().get("/api/admin/stats").await;
    assert_eq!(status, 200, "{stats}");

    assert!(
        stats["requests"]["requests"].as_u64().unwrap() >= 6,
        "{stats}"
    );
    assert!(
        stats["requests"]["authFailures"].as_u64().unwrap() >= 1,
        "{stats}"
    );

    let project = stats["projects"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "default")
        .expect("the default project should be described");
    // Every collection a sysadmin's view counts, system ones included: Sluurp's own eight (_superusers, _users,
    // the two translations live in, the event streams' two, tasks and workflow runs), the school model's
    // thirty-three, and the `ledger` this test made above. Pages, chat and feeds keep theirs in their plugins,
    // which this server has none of.
    assert_eq!(project["collections"], 42, "{project}");
    assert!(project["records"].as_u64().unwrap() >= 13, "{project}");
    assert!(project["databaseBytes"].as_u64().unwrap() > 0);

    // Routes are labelled by shape.
    let routes: Vec<&str> = stats["routes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["route"].as_str().unwrap())
        .collect();
    assert!(
        routes.contains(&"/api/collections/:name/records"),
        "{routes:?}"
    );
}

#[tokio::test]
async fn a_release_can_be_rolled_back_from_the_dashboard() {
    let s = Server::start().await;

    // Two versions of an app, deployed the way the CLI would.
    let dir = std::env::temp_dir().join(format!("sluurp-dash-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();

    let admin = s.admin();
    let mut ids = Vec::new();
    for body in ["<h1>one</h1>", "<h1>two</h1>"] {
        std::fs::write(dir.join("index.html"), body).unwrap();
        let control = s.control().await;
        let m = sluurp::bundles::push(control.as_ref(), &dir, None, "2026-01-01T00:00:00Z".into())
            .await
            .unwrap();
        let (status, _) = admin
            .post(
                &format!("/api/admin/channels/prod/deploy/{}", m.id),
                &serde_json::json!({}),
            )
            .await;
        assert_eq!(status, 200);
        ids.push(m.id);
    }

    // The control an operator actually reaches for after a bad release.
    let (status, deployment) = admin
        .post("/api/admin/channels/prod/rollback", &serde_json::json!({}))
        .await;
    assert_eq!(status, 200, "{deployment}");
    assert_eq!(deployment["bundle"], ids[0]);

    // And it is not something an ordinary account can do.
    let (status, _) = s
        .anon()
        .post("/api/admin/channels/prod/rollback", &serde_json::json!({}))
        .await;
    assert_eq!(status, 403);

    let _ = std::fs::remove_dir_all(&dir);
}
