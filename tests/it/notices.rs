//! `ctx.mail` and `ctx.link`, through the job that uses them most:
//! A school's notice job (`tests/fixtures/notice-mail.ts`), which mails each person the notices
//! they left unread — one letter a person and round, a few minutes after,
//! with a link to each; read ones and ones already mailed never.

use crate::harness::Server;
use serde_json::json;
use sluurp::apps::App;
use sluurp::mail::Recorded;
use sluurp::sys::FixedClock;
use std::sync::Arc;

/// The job, deployed alone as an app's bundle.
async fn deploy(s: &Server) {
    let dir = crate::harness::scratch_dir("sluurp-notice-mail");
    std::fs::create_dir_all(dir.join("jobs")).unwrap();
    std::fs::write(dir.join("index.html"), "<h1>school</h1>").unwrap();
    std::fs::write(
        dir.join("jobs").join("notice-mail.ts"),
        include_str!("../fixtures/notice-mail.ts"),
    )
    .unwrap();
    let control = s.control().await;
    let now = "2026-09-01T09:00:00Z".to_string();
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

#[tokio::test]
async fn a_job_mails_unread_notices_once_a_person_and_read_ones_never() {
    let mailer = Recorded::new();
    let clock = Arc::new(FixedClock::new("2026-09-01T09:00:00Z"));
    let sys = sluurp::sys::Sys {
        clock: clock.clone(),
        ..sluurp::sys::Sys::deterministic().with_mailer(mailer.clone())
    };
    let s = Server::start_with_both(
        sluurp::Config {
            multi_app: true,
            ..sluurp::Config::default()
        },
        sys,
    )
    .await;
    s.seed_school().await;
    deploy(&s).await;
    let admin = s.admin();
    let run = || async {
        admin
            .post("/api/crons/job:default:notice-mail/run", &json!({}))
            .await
    };

    for (title, href) in [
        ("New mark in Mathematics: 9", "#/grades"),
        ("A form to fill in: Photo day", "#/forms/x"),
    ] {
        let (status, body) = admin
            .post(
                "/api/collections/notices/records",
                &json!({ "user": "marjesimpson0", "title": title, "href": href, "read": false }),
            )
            .await;
        assert_eq!(status, 201, "{body}");
    }
    admin
        .post(
            "/api/collections/notices/records",
            &json!({ "user": "marjesimpson0", "title": "Already seen", "read": true }),
        )
        .await;

    // No mail set up: nothing goes, and nothing is marked as gone.
    clock.set("2026-09-01T09:10:00Z");
    let (status, out) = run().await;
    assert_eq!(status, 200, "{out}");
    assert!(mailer.sent().is_empty());

    let (status, body) = admin
        .post("/api/mail", &json!({ "host": "smtp.example.com", "port": 587, "from": "school@springfield.k12.us", "baseUrl": "https://school.example.com" }))
        .await;
    assert_eq!(status, 200, "{body}");

    // Too soon for one written a minute ago; the two older ones go, together.
    clock.set("2026-09-01T09:11:00Z");
    admin
        .post(
            "/api/collections/notices/records",
            &json!({ "user": "marjesimpson0", "title": "Just now", "read": false }),
        )
        .await;
    run().await;
    let sent = mailer.sent();
    assert_eq!(sent.len(), 1, "one letter for the two");
    let letter = &sent[0];
    assert_eq!(letter.to, "marge@springfield.k12.us");
    assert!(letter.subject.starts_with('2'), "{}", letter.subject);
    assert!(
        letter.body.contains("New mark in Mathematics: 9") && letter.body.contains("Photo day"),
        "{}",
        letter.body
    );
    assert!(
        letter.body.contains("https://school.example.com/#/grades"),
        "{}",
        letter.body
    );
    assert!(
        !letter.body.contains("Already seen") && !letter.body.contains("Just now"),
        "{}",
        letter.body
    );

    // Mailed once: not again; the newer one in its turn.
    clock.set("2026-09-01T09:20:00Z");
    run().await;
    let sent = mailer.sent();
    assert_eq!(sent.len(), 2);
    assert!(
        sent[1].body.contains("Just now") && !sent[1].body.contains("Photo day"),
        "{}",
        sent[1].body
    );
}
