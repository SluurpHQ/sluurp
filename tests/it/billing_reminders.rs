//! Payment reminders: by hand from an invoice, and by the scheduler once
//! the billing settings turn them on — to each payer, in email, with the
//! amount, the IBAN, the reference and a link.

use crate::harness::Server;
use serde_json::{Value, json};
use sluurp::mail::Recorded;
use sluurp::sys::FixedClock;
use std::sync::Arc;

async fn school() -> (Server, Arc<Recorded>, Arc<FixedClock>) {
    let mailer = Recorded::new();
    let clock = Arc::new(FixedClock::new("2026-09-01T09:00:00Z"));
    let sys = sluurp::sys::Sys {
        clock: clock.clone(),
        ..sluurp::sys::Sys::deterministic().with_mailer(mailer.clone())
    };
    // A Belgian school: billing, and its structured communications (+++…+++).
    let s = Server::start_with_plugins_sys(&["payments", "billing", "billing-be"], sys).await;
    s.seed_school().await;
    let (status, body) = s
        .admin()
        .post(
            "/api/mail",
            &json!({ "host": "smtp.example.com", "port": 587, "from": "billing@springfield.k12.us", "baseUrl": "https://school.example.com" }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    (s, mailer, clock)
}

/// An invoice of €12.50 for a pupil who has a custodian, due on the 15th.
async fn an_invoice(s: &Server) -> (String, String) {
    let admin = s.admin();
    let (_, custodies) = admin
        .get("/api/collections/custodies/records?perPage=1")
        .await;
    let custody = &custodies["items"][0];
    let child = custody["child"].as_str().unwrap().to_string();
    let custodian = custody["custodian"].as_str().unwrap().to_string();
    let (_, person) = admin
        .get(&format!("/api/collections/users/records/{custodian}"))
        .await;
    let email = person["email"].as_str().unwrap().to_string();

    let (status, issuer) = admin
        .put("/api/billing/issuers/new", &json!({ "name": "Comité scolaire", "iban": "BE97 0011 5414 0049", "bic": "GEBABEBB", "due_days": 14 }))
        .await;
    assert_eq!(status, 200, "{issuer}");
    let issuer = issuer["id"].as_str().unwrap();
    let (status, body) = admin
        .post("/api/billing/charges", &json!({ "accounts": [child], "issuer": issuer, "label": "Class trip", "unit_cents": 1250 }))
        .await;
    assert_eq!(status, 200, "{body}");
    let (status, body) = admin
        .post(
            "/api/billing/run",
            &json!({ "issuer": issuer, "from": "2026-09-01", "to": "2026-09-30" }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    let (_, list) = admin
        .get(&format!("/api/billing/invoices?account={child}"))
        .await;
    let id = list["invoices"][0]["id"].as_str().unwrap().to_string();

    // Owed in euros to an IBAN: the invoice carries its payment QR's text.
    let (_, inv) = admin.get(&format!("/api/billing/invoices/{id}")).await;
    let epc = inv["epc"].as_str().expect("an EPC payload");
    assert!(
        epc.starts_with(
            "BCD\n002\n1\nSCT\nGEBABEBB\nComité scolaire\nBE97001154140049\nEUR12.50\n"
        ),
        "{epc}"
    );
    (id, email)
}

#[tokio::test]
async fn a_reminder_by_hand_is_emailed_to_the_payers() {
    let (s, mailer, _) = school().await;
    let (id, email) = an_invoice(&s).await;
    let (status, body) = s
        .admin()
        .put(
            "/api/billing",
            &json!({ "reminders": { "link": "/#/billing/{id}" } }),
        )
        .await;
    assert_eq!(status, 200, "{body}");

    let (status, r) = s
        .admin()
        .post(&format!("/api/billing/invoices/{id}/remind"), &json!({}))
        .await;
    assert_eq!(status, 200, "{r}");
    assert_eq!(r["reminders"], 1);
    assert!(r["sent"].as_u64().unwrap() >= 1, "{r}");
    let letter = mailer
        .sent()
        .into_iter()
        .find(|l| l.to == email)
        .expect("a letter to the custodian");
    assert!(letter.subject.contains("12.50"), "{}", letter.subject);
    assert!(
        letter.body.contains("BE97 0011 5414 0049") && letter.body.contains("+++"),
        "{}",
        letter.body
    );
    assert!(
        letter
            .body
            .contains(&format!("https://school.example.com/#/billing/{id}")),
        "{}",
        letter.body
    );
}

#[tokio::test]
async fn the_scheduler_reminds_after_the_due_date_and_not_again_too_soon() {
    let (s, mailer, clock) = school().await;
    let (id, email) = an_invoice(&s).await;
    let admin = s.admin();
    let (status, body) = admin
        .put(
            "/api/billing",
            &json!({ "reminders": { "after_days": 3, "every_days": 7, "max": 2 } }),
        )
        .await;
    assert_eq!(status, 200, "{body}");

    let (_, jobs) = admin.get("/api/crons").await;
    let job = jobs["items"]
        .as_array()
        .unwrap()
        .iter()
        .find(|j| j["id"].as_str().is_some_and(|id| id.ends_with("billing/reminders")))
        .cloned()
        .expect("a reminders job");
    // Every hour, sending at the hour the settings say (8, unset).
    assert_eq!(job["schedule"], "0 * * * *");
    let path = format!("/api/crons/{}/run", job["id"].as_str().unwrap().replace('/', "%2F"));
    let run = || async { admin.post(&path, &json!({})).await };
    let letters = || mailer.sent().into_iter().filter(|l| l.to == email).count();

    // Due on the 15th: not yet on the 16th, on the 18th, not again a day later.
    clock.set("2026-09-16T08:00:00Z");
    let (status, out) = run().await;
    assert_eq!(status, 200, "{out}");
    assert_eq!(letters(), 0);
    clock.set("2026-09-18T08:00:00Z");
    run().await;
    assert_eq!(letters(), 1);
    clock.set("2026-09-19T08:00:00Z");
    run().await;
    assert_eq!(letters(), 1);
    clock.set("2026-09-25T08:00:00Z");
    run().await;
    assert_eq!(letters(), 2);
    // And no more than `max`.
    clock.set("2026-10-30T08:00:00Z");
    run().await;
    assert_eq!(letters(), 2);
    let (_, inv) = admin.get(&format!("/api/billing/invoices/{id}")).await;
    assert_eq!(inv["invoice"]["reminders"], Value::from(2));
}
