//! Several frontends from one process: `--public app --public reports=reports`.

use crate::harness::Server;

struct Dirs(std::path::PathBuf);

impl Drop for Dirs {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn write(root: &std::path::Path, files: &[(&str, &str)]) {
    for (path, body) in files {
        let path = root.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, body).unwrap();
    }
}

/// An app at `/` and a `reports` app at `/reports/`, over one project.
async fn two_apps() -> (Server, Dirs) {
    let base = crate::harness::scratch_dir("sluurp-mounts");
    let app = base.join("app");
    let reports = base.join("reports");
    write(
        &app,
        &[
            ("index.html", "<html><head></head><body>app</body></html>"),
            (
                "functions/hello.js",
                r#"export const rule = ""; export default () => ({ from: "app" });"#,
            ),
        ],
    );
    write(
        &reports,
        &[
            (
                "index.html",
                r#"<html><head></head><body class="rotate-45">reports<script type="module" src="./app.tsx"></script></body></html>"#,
            ),
            (
                "app.tsx",
                "const n: number = 1; export const x = <b>{n}</b>;",
            ),
            (
                "importmap.json",
                r#"{"imports": {"chart": "/vendor/chart.js"}}"#,
            ),
            (
                "functions/hello.ts",
                r#"export const rule: string = ""; export default () => ({ from: "reports" });"#,
            ),
            (
                // Totals for anybody, from rows nobody anonymous may read.
                "functions/count.ts",
                r#"export const rule = ""; export const runAs = "system";
                   export default async (ctx) => ({ n: await ctx.collection("users").count() });"#,
            ),
            (
                "functions/peek.ts",
                r#"export const rule = "";
                   export default async (ctx) => ({ n: await ctx.collection("users").count() });"#,
            ),
        ],
    );
    let s = Server::start_with(sluurp::Config {
        public_dir: Some(app),
        mounts: vec![("reports".into(), reports)],
        ..sluurp::Config::default()
    })
    .await;
    (s, Dirs(base))
}

#[tokio::test]
async fn a_mounted_frontend_is_served_under_its_name_as_an_app_of_its_own() {
    let (s, _dirs) = two_apps().await;
    let anon = s.anon();

    // `/reports` goes to `/reports/`, where its relative paths work.
    let (status, page, _) = anon.download("/reports").await;
    assert_eq!(status, 200);
    let page = String::from_utf8(page).unwrap();
    assert!(page.contains("reports"), "{page}");
    // Its server code is never served.
    for path in ["/reports/functions/hello.ts", "/reports/functions/hello.js"] {
        let (status, _, _) = anon.download(path).await;
        assert_eq!(status, 404, "{path} was served");
    }

    // The app at `/` is still itself, and has no meta.
    let (_, page, _) = anon.download("/").await;
    let page = String::from_utf8(page).unwrap();
    assert!(
        page.contains("app") && !page.contains("sluurp-app"),
        "{page}"
    );

    // Each app its own stylesheet: a class only the reports use is in theirs,
    // asked for by `?app=` or by their page, and not in the one at `/`.
    let has_rotate = |css: Vec<u8>| String::from_utf8(css).unwrap().contains(".rotate-45");
    let (_, css, _) = anon.download("/_/tw.css?app=reports").await;
    assert!(has_rotate(css));
    let (_, css, _) = s
        .anon()
        .with_header("referer", &format!("{}/reports/", s.base))
        .download("/_/tw.css")
        .await;
    assert!(has_rotate(css));
    let (_, css, _) = anon.download("/_/tw.css").await;
    assert!(!has_rotate(css));
}

#[tokio::test]
async fn a_function_is_found_in_the_app_that_asks() {
    let (s, _dirs) = two_apps().await;
    let (status, body) = s.anon().get("/api/fn/hello").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["from"], "app");
    let (status, body) = s.anon().with_app("reports").get("/api/fn/hello").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["from"], "reports");
    // An app nobody mounted is not a way in to anything.
    let (status, _) = s.anon().with_app("nope").get("/api/fn/hello").await;
    assert_eq!(status, 200, "an unknown app falls back to the one at /");
}

#[tokio::test]
async fn run_as_system_answers_what_the_caller_could_not_read() {
    let (s, _dirs) = two_apps().await;
    s.seed_school().await;
    let reports = s.anon().with_app("reports");
    // As the anonymous caller: the rules hide every person.
    let (status, body) = reports.get("/api/fn/peek").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["n"], 0);
    // Declared `runAs = "system"`: the total, and only the total.
    let (status, body) = reports.get("/api/fn/count").await;
    assert_eq!(status, 200, "{body}");
    assert!(body["n"].as_u64().unwrap() > 0, "{body}");
}

#[tokio::test]
async fn each_app_has_its_own_translations_and_the_dashboard_its_own_too() {
    let (s, dirs) = two_apps().await;
    write(
        &dirs.0.join("app"),
        &[("i18n.json", r#"{"locales":["en"],"title":{"en":"Home"}}"#)],
    );
    write(
        &dirs.0.join("reports"),
        &[(
            "i18n.json",
            r#"{"locales":["en"],"title":{"en":"Reports"}}"#,
        )],
    );
    let anon = s.anon();
    let admin = s.admin();

    // One key, two apps, two entries.
    let (_, root) = anon.get("/i18n.json").await;
    assert_eq!(root["title"]["en"], "Home", "{root}");
    let (_, reports) = anon.get("/reports/i18n.json").await;
    assert_eq!(reports["title"]["en"], "Reports", "{reports}");

    // A translator works on the reports app by saying it is that app.
    let (status, session) = admin
        .post(
            "/api/i18n/sessions",
            &serde_json::json!({ "name": "reports in French" }),
        )
        .await;
    assert_eq!(status, 201, "{session}");
    let id = session["id"].as_str().unwrap();
    let as_reports = s.admin().with_app("reports");
    let (status, body) = as_reports
        .put("/api/i18n/entries", &serde_json::json!({ "session": id, "key": "title", "locale": "fr", "text": "Rapports" }))
        .await;
    assert_eq!(status, 200, "{body}");
    let (_, drafts) = as_reports.get(&format!("/api/i18n?session={id}")).await;
    assert_eq!(drafts["table"]["title"]["fr"], "Rapports", "{drafts}");
    assert_eq!(
        drafts["drafts"][0]["key"], "title",
        "the prefix is never seen: {drafts}"
    );
    let (status, _) = admin
        .post(
            &format!("/api/i18n/sessions/{id}/apply"),
            &serde_json::json!({}),
        )
        .await;
    assert_eq!(status, 200);

    let (_, reports) = anon.get("/reports/i18n.json").await;
    assert_eq!(reports["title"]["fr"], "Rapports", "{reports}");
    let (_, root) = anon.get("/i18n.json").await;
    assert!(
        root["title"].get("fr").is_none(),
        "the app at / is untouched: {root}"
    );

    // The dashboard is an app too, its words the server's own.
    let (_, dashboard) = s.admin().with_app("_admin").get("/api/i18n").await;
    assert_eq!(
        dashboard["table"]["Save"]["fr"], "Enregistrer",
        "{}",
        dashboard["app"]
    );
    assert!(dashboard["table"].get("title").is_none());
    let (_, listed) = admin.get("/api/i18n/apps").await;
    assert_eq!(
        listed["items"],
        serde_json::json!([{ "app": "" }, { "app": "reports" }, { "app": "_admin" }])
    );
}
