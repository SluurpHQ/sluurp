//! Hosting several apps from one process, each pinned to its own project.

use crate::harness::Server;
use serde_json::json;
use sluurp::apps::{App, normalize_host};

#[test]
fn hostnames_compare_the_way_the_web_treats_them() {
    // Case and a trailing dot are not meaningful; a port is not part of the
    // identity, so the same app resolves on 8090 in development and 443 in
    // production.
    assert_eq!(normalize_host("School.Example.COM"), "school.example.com");
    assert_eq!(
        normalize_host("school.example.com:8090"),
        "school.example.com"
    );
    assert_eq!(normalize_host("school.example.com."), "school.example.com");
    assert_eq!(normalize_host(" school.example.com "), "school.example.com");

    // A proxy may append; the first entry is the one that arrived.
    assert_eq!(
        normalize_host("school.example.com, proxy.internal"),
        "school.example.com"
    );

    // An IPv6 literal keeps its brackets rather than losing a colon.
    assert_eq!(normalize_host("[::1]:8090"), "[::1]");
    assert_eq!(normalize_host("[::1]"), "[::1]");
}

#[tokio::test]
async fn an_apps_hostname_decides_its_project() {
    let s = Server::start().await;
    s.seed_school().await;
    let control = s.control().await;

    // Springfield's app is pinned to the default project; Shelbyville's to
    // its own.
    for (name, project, host) in [
        ("springfield", "default", "springfield.example.com"),
        ("shelbyville", "shelbyville", "shelbyville.example.com"),
    ] {
        control
            .put_app(App {
                name: name.into(),
                project: project.into(),
                channel: name.into(),
                host: Some(host.into()),
                signups: Default::default(),
                created_at: "2026-01-01T00:00:00Z".into(),
            })
            .await
            .unwrap();
    }
    let shelbyville_token = s.install_superuser(Some("shelbyville")).await;

    // Arriving on Springfield's hostname reaches Springfield's data.
    let (status, page) = s
        .admin()
        .with_host("springfield.example.com")
        .get("/api/collections/users/records")
        .await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["totalItems"], 6, "{page}");

    // The same request on Shelbyville's hostname reaches a different project
    // entirely — where the Springfield admin's token does not even verify,
    // because each project signs with its own secret.
    let (status, _) = s
        .admin()
        .with_host("shelbyville.example.com")
        .get("/api/collections/users/records")
        .await;
    assert_eq!(status, 401);

    let (status, _) = s
        .client_with_token(&shelbyville_token)
        .with_host("shelbyville.example.com")
        .get("/api/collections/users/records")
        .await;
    assert_eq!(status, 404, "shelbyville has no users collection yet");
}

#[tokio::test]
async fn a_pinned_app_cannot_be_talked_out_of_its_project() {
    let s = Server::start().await;
    s.seed_school().await;
    let control = s.control().await;

    control
        .put_app(App {
            name: "springfield".into(),
            project: "default".into(),
            channel: "prod".into(),
            host: Some("springfield.example.com".into()),
            signups: Default::default(),
            created_at: "2026-01-01T00:00:00Z".into(),
        })
        .await
        .unwrap();

    // The whole point: a page served for this app asks for another project
    // and is simply ignored, rather than being allowed through to be stopped
    // by rules later.
    let (status, page) = s
        .admin()
        .with_host("springfield.example.com")
        .get("/api/collections/users/records?project=shelbyville")
        .await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(
        page["totalItems"], 6,
        "the query string overrode the pin: {page}"
    );

    // And the header form is ignored too.
    let (status, page) = s
        .admin()
        .with_host("springfield.example.com")
        .with_project_header("shelbyville")
        .get("/api/collections/users/records")
        .await;
    assert_eq!(status, 200, "{page}");
    assert_eq!(page["totalItems"], 6, "the header overrode the pin: {page}");
}

#[tokio::test]
async fn explicit_selection_still_works_where_no_app_claims_the_host() {
    let s = Server::start().await;
    s.seed_school().await;

    // The admin UI and the CLI rely on this: with no app for this hostname,
    // the request chooses.
    let token = s.install_superuser(Some("shelbyville")).await;
    let (status, body) = s
        .admin_of("shelbyville", &token)
        .post(
            "/api/collections",
            &json!({ "name": "notes", "schema": [{ "name": "body", "type": "text" }] }),
        )
        .await;
    assert_eq!(status, 201, "{body}");

    let (status, collections) = s.admin().get("/api/collections").await;
    assert_eq!(status, 200);
    let names: Vec<&str> = collections["items"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert!(
        !names.contains(&"notes"),
        "projects bled together: {names:?}"
    );
}

#[tokio::test]
async fn two_apps_cannot_claim_one_hostname() {
    let s = Server::start().await;
    let control = s.control().await;

    let app = |name: &str| App {
        name: name.into(),
        project: "default".into(),
        channel: name.into(),
        host: Some("shared.example.com".into()),
        signups: Default::default(),
        created_at: "2026-01-01T00:00:00Z".into(),
    };

    control.put_app(app("first")).await.unwrap();
    let err = control
        .put_app(app("second"))
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("already answers on"), "{err}");

    // Re-registering the same app on its own hostname is not a conflict.
    control.put_app(app("first")).await.unwrap();
}

#[tokio::test]
async fn an_app_must_name_a_valid_project_and_channel() {
    let s = Server::start().await;
    let control = s.control().await;

    let base = App {
        name: "ok".into(),
        project: "default".into(),
        channel: "prod".into(),
        host: None,
        signups: Default::default(),
        created_at: "2026-01-01T00:00:00Z".into(),
    };

    for (broken, expected) in [
        (
            App {
                project: "../etc".into(),
                ..base.clone()
            },
            "project",
        ),
        (
            App {
                channel: "  ".into(),
                ..base.clone()
            },
            "channel",
        ),
        (
            App {
                host: Some("http://nope/".into()),
                ..base.clone()
            },
            "hostname",
        ),
        (
            App {
                name: "Not Valid".into(),
                ..base.clone()
            },
            "app",
        ),
    ] {
        let err = control.put_app(broken).await.unwrap_err().to_string();
        assert!(err.contains(expected), "expected {expected:?} in {err}");
    }
}


