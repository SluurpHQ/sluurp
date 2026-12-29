//! An app's `migrations/` (`src/app_migrations.rs`): each file once, in
//! version order — an import document, a patch that adds and takes away by
//! name, SQL, JavaScript with the server API — and a file changed after it
//! ran refused.

use serde_json::json;
use sluurp::auth::Auth;
use sluurp::storage::{ListQuery, Storage};
use std::sync::Arc;

async fn db() -> Arc<dyn Storage> {
    // JavaScript migrations run on Bun, as under the harness's server.
    sluurp::functions::bun::use_process_for_tests();
    let db: Arc<dyn Storage> = Arc::new(
        sluurp::storage::sqlite::SqliteStore::open_in_memory(sluurp::sys::Sys::deterministic())
            .unwrap(),
    );
    db.migrate().await.unwrap();
    db
}

async fn titles(db: &Arc<dyn Storage>) -> Vec<String> {
    let page = db
        .list_records(
            "trips",
            &ListQuery {
                sort: Some("title".into()),
                ..Default::default()
            },
            &Auth::superuser(),
        )
        .await
        .unwrap();
    page.items
        .iter()
        .map(|r| r["title"].as_str().unwrap_or("").to_string())
        .collect()
}

#[tokio::test]
async fn migrations_run_in_order_once_and_skip_a_changed_file_noting_it() {
    let dir = crate::harness::scratch_dir("sluurp-app-migrations");
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write("V1__init.json", &json!({
        "collections": [{ "name": "trips", "schema": [{ "name": "title", "type": "text" }, { "name": "note", "type": "text" }] }],
        "records": { "trips": [{ "title": "Zoo" }] }
    }).to_string());
    // Settings alone, with no records beside them, go in too.
    write(
        "V1_1__settings.json",
        &json!({ "settings": { "pages.create": "@request.auth.staff = true" } }).to_string(),
    );
    write("V2__price.json", &json!({ "patch": { "trips": { "fields": { "price": { "type": "number" }, "note": null } } } }).to_string());
    write(
        "V3__free.sql",
        "UPDATE trips SET price = 0 WHERE price IS NULL;\nINSERT INTO trips (id, created_at, updated_at, title, price) VALUES ('sql000000000001', '', '', 'Museum', 12);",
    );
    write(
        "V4__beach.js",
        "export default async function (ctx) {\n  ctx.collection(\"trips\").create({ title: \"Beach\", price: 5 });\n}\n",
    );
    let sys = sluurp::sys::Sys::deterministic();
    let db = db().await;

    let first = sluurp::app_migrations::run(db.clone(), "", &dir, &sys, false, None, None)
        .await
        .unwrap();
    assert_eq!(
        first.applied,
        [
            "V1__init.json",
            "V1_1__settings.json",
            "V2__price.json",
            "V3__free.sql",
            "V4__beach.js"
        ]
    );
    assert_eq!(
        db.setting("pages.create").await.unwrap().as_deref(),
        Some("@request.auth.staff = true")
    );
    assert_eq!(titles(&db).await, ["Beach", "Museum", "Zoo"]);
    let trips = db
        .list_collections()
        .await
        .unwrap()
        .into_iter()
        .find(|c| c.name == "trips")
        .unwrap();
    let fields: Vec<&str> = trips.schema.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(
        fields,
        ["title", "price"],
        "the patch added price and took note away"
    );

    // Run again: nothing to do, nothing twice.
    let again = sluurp::app_migrations::run(db.clone(), "", &dir, &sys, false, None, None)
        .await
        .unwrap();
    assert!(again.applied.is_empty(), "{:?}", again.applied);
    assert_eq!(titles(&db).await.len(), 3);

    // A new version runs; a changed old one is skipped, as it ran, and noted.
    write(
        "V5__more.sql",
        "INSERT INTO trips (id, created_at, updated_at, title, price) VALUES ('sql000000000002', '', '', 'Park', 0);",
    );
    let plan = sluurp::app_migrations::run(db.clone(), "", &dir, &sys, true, None, None)
        .await
        .unwrap();
    assert_eq!(plan.pending, ["V5__more.sql"]);
    let ran_before = std::fs::read_to_string(dir.join("V3__free.sql")).unwrap().replace('\r', "");
    write("V3__free.sql", "-- changed after it ran\r\nSELECT 1;");
    let report = sluurp::app_migrations::run(db.clone(), "", &dir, &sys, false, None, None)
        .await
        .unwrap();
    assert_eq!(report.applied, ["V5__more.sql"]);
    assert_eq!(report.changed, ["V3__free.sql"]);
    assert_eq!(titles(&db).await.len(), 4, "V5 ran; V3 did not run again");

    // The ledger, for auditing: each file's text as it ran, its SHA-256,
    // when, how long, how and by which Sluurp; and the change, with its own.
    let rows = db
        .sql_rows(
            "SELECT file, checksum, content, took_ms, how, sluurp, changed, changed_checksum, changed_content FROM __app_migrations ORDER BY rowid",
            vec![],
        )
        .await
        .unwrap();
    let sha = |text: &str| -> String {
        use sha2::Digest;
        sha2::Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
    };
    for r in &rows {
        let content = r["content"].as_str().unwrap();
        assert_eq!(r["checksum"].as_str().unwrap(), sha(content), "{}", r["file"]);
        assert_eq!(r["how"], "ran");
        assert_eq!(r["sluurp"], env!("CARGO_PKG_VERSION"));
        assert!(r["took_ms"].as_i64().is_some());
    }
    let v3 = rows.iter().find(|r| r["file"] == "V3__free.sql").unwrap();
    assert_eq!(v3["content"], ran_before.as_str(), "the text that ran is kept");
    assert!(v3["changed"].is_string());
    assert_eq!(v3["changed_content"], "-- changed after it ran\nSELECT 1;");
    assert_eq!(v3["changed_checksum"].as_str().unwrap(), sha("-- changed after it ran\nSELECT 1;"));
    let history = sluurp::app_migrations::history(db.clone(), "").await.unwrap();
    assert_eq!(history.len(), rows.len());

    // Seen again, the same change is not noted again.
    let seen = v3["changed"].clone();
    sluurp::app_migrations::run(db.clone(), "", &dir, &sys, false, None, None).await.unwrap();
    let again = db
        .sql_rows("SELECT changed FROM __app_migrations WHERE file = 'V3__free.sql'", vec![])
        .await
        .unwrap();
    assert_eq!(again[0]["changed"], seen);
}

/// A run that fails is undone from the snapshot taken before it: the data
/// model, the data and the record of what ran, as they were, including the
/// versions before the failing one in the same run.
#[tokio::test]
async fn a_failed_run_is_put_back_from_its_snapshot() {
    let dir = crate::harness::scratch_dir("sluurp-app-migrations-undo");
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write(
        "V1__init.json",
        &json!({
            "collections": [{ "name": "trips", "schema": [{ "name": "title", "type": "text" }] }],
            "records": { "trips": [{ "title": "Zoo" }] }
        })
        .to_string(),
    );
    let sys = sluurp::sys::Sys::deterministic();
    let db = db().await;
    sluurp::app_migrations::run(db.clone(), "", &dir, &sys, false, None, None)
        .await
        .unwrap();

    // A field added, a record written, then a script that writes and throws.
    write("V2__price.json", &json!({ "patch": { "trips": { "fields": { "price": { "type": "number" } } } }, "records": { "trips": [{ "title": "Museum", "price": 12 }] } }).to_string());
    write(
        "V3__broken.js",
        "export default async function (ctx) {\n  await ctx.collection(\"trips\").create({ title: \"Beach\" });\n  throw new Error(\"halfway\");\n}\n",
    );
    let snapshot = dir.join("snapshot").join("default.db");
    let failed =
        sluurp::app_migrations::run(db.clone(), "", &dir, &sys, false, Some(snapshot.clone()), None)
            .await;
    let said = failed.unwrap_err().to_string();
    assert!(
        said.contains("V3__broken.js") && said.contains("back as it was"),
        "{said}"
    );

    assert_eq!(
        titles(&db).await,
        ["Zoo"],
        "V2's record and V3's write are gone"
    );
    let trips = db
        .list_collections()
        .await
        .unwrap()
        .into_iter()
        .find(|c| c.name == "trips")
        .unwrap();
    assert_eq!(
        trips
            .schema
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>(),
        ["title"],
        "V2's field is gone"
    );
    assert!(snapshot.is_file(), "the snapshot is kept");

    // Mended, the same run goes through: V2 was not recorded either.
    write(
        "V3__broken.js",
        "export default async function (ctx) {\n  await ctx.collection(\"trips\").create({ title: \"Beach\" });\n}\n",
    );
    let mended = sluurp::app_migrations::run(
        db.clone(),
        "",
        &dir,
        &sys,
        false,
        Some(dir.join("again").join("default.db")),
        None,
    )
    .await
    .unwrap();
    assert_eq!(mended.applied, ["V2__price.json", "V3__broken.js"]);
    assert_eq!(titles(&db).await, ["Beach", "Museum", "Zoo"]);
}

/// Collections dropped together go in the order that lets them, whatever
/// order the patch names them in: the one naming the other first.
#[tokio::test]
async fn collections_dropped_together_go_in_an_order_that_works() {
    let dir = crate::harness::scratch_dir("sluurp-app-migrations-drop");
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write("V1__init.json", &json!({ "collections": [
        { "name": "clubs", "schema": [{ "name": "title", "type": "text" }] },
        { "name": "members", "schema": [{ "name": "club", "type": "relation", "relation": "clubs" }] },
    ] }).to_string());
    write(
        "V2__gone.json",
        r#"{ "patch": { "clubs": null, "members": null } }"#,
    );
    let sys = sluurp::sys::Sys::deterministic();
    let db = db().await;
    let ran = sluurp::app_migrations::run(db.clone(), "", &dir, &sys, false, None, None)
        .await
        .unwrap();
    assert_eq!(ran.applied, ["V1__init.json", "V2__gone.json"]);
    let names: Vec<String> = db
        .list_collections()
        .await
        .unwrap()
        .into_iter()
        .map(|c| c.name)
        .collect();
    assert!(
        !names.iter().any(|n| n == "clubs" || n == "members"),
        "{names:?}"
    );
}

/// A field an index names can be dropped: the index goes with it, and a
/// patch may give the collection new ones in the same breath.
#[tokio::test]
async fn a_field_in_an_index_is_dropped_with_its_index() {
    let dir = crate::harness::scratch_dir("sluurp-app-migrations-index");
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    write(
        "V1__init.json",
        &json!({ "collections": [{
        "name": "nudges",
        "schema": [{ "name": "user", "type": "text" }, { "name": "form", "type": "text" }],
        "indexes": [{ "name": "user_form", "fields": ["user", "form"], "unique": true }],
    }] })
        .to_string(),
    );
    write(
        "V2__page.json",
        &json!({ "patch": { "nudges": {
        "fields": { "form": null, "page": { "type": "text" } },
        "indexes": [{ "name": "user_page", "fields": ["user", "page"], "unique": true }],
    } } })
        .to_string(),
    );
    let sys = sluurp::sys::Sys::deterministic();
    let db = db().await;
    let ran = sluurp::app_migrations::run(db.clone(), "", &dir, &sys, false, None, None)
        .await
        .unwrap();
    assert_eq!(ran.applied, ["V1__init.json", "V2__page.json"]);
    let nudges = db
        .list_collections()
        .await
        .unwrap()
        .into_iter()
        .find(|c| c.name == "nudges")
        .unwrap();
    assert_eq!(
        nudges
            .schema
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>(),
        ["user", "page"]
    );
    assert_eq!(
        nudges
            .indexes
            .iter()
            .map(|i| i.name.as_str())
            .collect::<Vec<_>>(),
        ["user_page"]
    );
}

#[tokio::test]
async fn a_baseline_records_what_a_database_already_has_and_runs_only_what_comes_after() {
    let dir = crate::harness::scratch_dir("sluurp-app-migrations-baseline");
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, text: &str| std::fs::write(dir.join(name), text).unwrap();
    // The database already has trips (made by hand): V1 would fail on it.
    write("V1__init.json", &json!({ "collections": [{ "name": "trips", "schema": [{ "name": "title", "type": "text" }] }], "records": { "trips": [{ "title": "Zoo" }] } }).to_string());
    write("V2__price.json", &json!({ "patch": { "trips": { "fields": { "price": { "type": "number" } } } } }).to_string());
    let sys = sluurp::sys::Sys::deterministic();
    let db = db().await;
    db.sql_script("SELECT 1").await.unwrap();
    sluurp::app_migrations::run(db.clone(), "", &dir, &sys, false, None, None).await.unwrap();
    // As if made by hand: the record of what ran forgotten, the data kept.
    db.sql_script("DELETE FROM __app_migrations").await.unwrap();
    write("V3__beach.js", "export default async function (ctx) {\n  ctx.collection(\"trips\").create({ title: \"Beach\", price: 5 });\n}\n");

    let recorded = sluurp::app_migrations::baseline(db.clone(), "", &dir, &sys, "V2").await.unwrap();
    assert_eq!(recorded, ["V1__init.json", "V2__price.json"]);
    let next = sluurp::app_migrations::run(db.clone(), "", &dir, &sys, false, None, None).await.unwrap();
    assert_eq!(next.applied, ["V3__beach.js"]);
    assert_eq!(titles(&db).await, ["Beach", "Zoo"]);
    // A version that is not there is refused.
    assert!(sluurp::app_migrations::baseline(db.clone(), "", &dir, &sys, "V9").await.is_err());
}

/// `"id": "$id_…"` has the server make a record's id, and the same text
/// elsewhere in the document stands for it: before it is made, after it,
/// and around a cycle (a class naming its head, a pupil naming the class).
#[tokio::test]
async fn placeholders_stand_for_ids_the_server_makes() {
    let dir = crate::harness::scratch_dir("sluurp-app-migrations-placeholders");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("V1__school.json"),
        json!({
            "collections": [
                { "name": "classes", "schema": [{ "name": "name", "type": "text" }, { "name": "head", "type": "relation", "relation": "pupils" }] },
                { "name": "pupils", "schema": [{ "name": "name", "type": "text" }, { "name": "class", "type": "relation", "relation": "classes" }, { "name": "friends", "type": "json" }] }
            ],
            "records": {
                "classes": [{ "id": "$id_5a", "name": "5A", "head": "$id_ana" }],
                "pupils": [
                    { "id": "$id_ana", "name": "Ana", "class": "$id_5a", "friends": ["$id_bo"] },
                    { "id": "$id_bo", "name": "Bo", "class": "$id_5a", "friends": [] }
                ]
            }
        })
        .to_string(),
    )
    .unwrap();
    let db = db().await;
    sluurp::app_migrations::run(db.clone(), "", &dir, &sluurp::sys::Sys::deterministic(), false, None, None)
        .await
        .unwrap();

    let all = |c: &'static str| {
        let db = db.clone();
        async move { db.list_records(c, &ListQuery::default(), &Auth::superuser()).await.unwrap().items }
    };
    let classes = all("classes").await;
    let pupils = all("pupils").await;
    let id = |rows: &[sluurp::storage::Record], name: &str| {
        rows.iter().find(|r| r["name"] == name).unwrap()["id"].as_str().unwrap().to_string()
    };
    let (class, ana, bo) = (id(&classes, "5A"), id(&pupils, "Ana"), id(&pupils, "Bo"));
    assert!(!class.starts_with('$') && !ana.starts_with('$'), "the server made the ids");
    assert_eq!(classes[0]["head"], ana.as_str());
    for p in &pupils {
        assert_eq!(p["class"], class.as_str());
    }
    let friends = pupils.iter().find(|r| r["name"] == "Ana").unwrap()["friends"].clone();
    assert_eq!(friends, json!([bo]));
}

/// A placeholder nothing in the document is made as fails the migration,
/// saying which.
#[tokio::test]
async fn an_unknown_placeholder_is_refused() {
    let dir = crate::harness::scratch_dir("sluurp-app-migrations-unknown-placeholder");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("V1__one.json"),
        json!({
            "collections": [{ "name": "notes", "schema": [{ "name": "text", "type": "text" }, { "name": "parent", "type": "relation", "relation": "notes" }] }],
            "records": { "notes": [{ "id": "$id_a", "text": "A", "parent": "$id_nobody" }] }
        })
        .to_string(),
    )
    .unwrap();
    let db = db().await;
    let e = sluurp::app_migrations::run(db.clone(), "", &dir, &sluurp::sys::Sys::deterministic(), false, None, None)
        .await
        .unwrap_err();
    assert!(e.to_string().contains("$id_nobody"), "{e}");
}
