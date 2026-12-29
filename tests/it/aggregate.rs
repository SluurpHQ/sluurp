//! Grouped counts and totals, under the same rules as a listing.

use crate::harness::{Server, USER_PASSWORD};

#[tokio::test]
async fn rows_are_counted_and_totalled_by_group() {
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    let (status, by_class) = admin
        .get("/api/collections/users/aggregate?group=class")
        .await;
    assert_eq!(status, 200, "{by_class}");
    let count_for = |body: &serde_json::Value, key: &str| {
        body["groups"]
            .as_array()
            .unwrap()
            .iter()
            .find(|g| g["key"][0] == key)
            .map(|g| g["value"].clone())
    };
    assert_eq!(
        count_for(&by_class, "class4a0000000"),
        Some(2.into()),
        "{by_class}"
    );

    // Two fields, and a date bucketed by month.
    let (_, two) = admin
        .get("/api/collections/absences/aggregate?group=class,date:month")
        .await;
    assert!(
        two["groups"]
            .as_array()
            .unwrap()
            .iter()
            .any(|g| g["key"][1] == "2026-09"),
        "{two}"
    );

    // A measure over a field, with a filter.
    let (_, total) = admin
        .get("/api/collections/lessons/aggregate?op=max&field=slot&filter=weekday%20%3D%201")
        .await;
    assert!(total["groups"][0]["value"].as_f64().is_some(), "{total}");

    // Names that are not visible columns are refused, not interpolated.
    for bad in [
        "group=password_hash",
        "group=nope",
        "op=sum",
        "op=drop&field=slot",
        "group=date:week",
    ] {
        let (status, body) = admin
            .get(&format!("/api/collections/lessons/aggregate?{bad}"))
            .await;
        assert_eq!(status, 400, "{bad}: {body}");
    }
}

#[tokio::test]
async fn the_list_rule_decides_what_is_counted() {
    let s = Server::start().await;
    s.seed_school().await;
    // Custodies are listed for staff, and to a family its own: a pupil
    // counts hers, not the school's.
    let lisa = s
        .login("users", "lisa@springfield.k12.us", USER_PASSWORD)
        .await;
    let (status, body) = lisa.get("/api/collections/custodies/aggregate").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["groups"][0]["value"], 1, "{body}");
}
