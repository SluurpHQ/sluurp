//! Endpoints written in JavaScript and shipped in the app bundle.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::json;
use sluurp::apps::App;

const EDNA: &str = "edna@springfield.k12.us";
const HOST: &str = "school.example.com";

/// Publish a bundle whose `functions/` directory holds these sources, and
/// point an app at it.
async fn deploy(s: &Server, functions: &[(&str, &str)]) {
    let dir = crate::harness::scratch_dir("sluurp-fn");
    std::fs::create_dir_all(dir.join("functions")).unwrap();
    std::fs::write(dir.join("index.html"), "<h1>school</h1>").unwrap();
    for (name, source) in functions {
        // A bare name is a `.js` file; one with an extension is written as given.
        let file = if name.contains('.') {
            name.to_string()
        } else {
            format!("{name}.js")
        };
        let path = dir.join("functions").join(file);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, source).unwrap();
    }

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

#[tokio::test]
async fn a_function_runs_and_returns_json() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "hello",
            r#"
        export const rule = "";
        export default function (ctx) {
          return { greeting: "hello", method: ctx.method };
        }
        "#,
        )],
    )
    .await;

    let (status, body) = s.anon().with_host(HOST).get("/api/fn/hello").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["greeting"], "hello");
    assert_eq!(body["method"], "GET");
}

#[tokio::test]
async fn a_plugins_function_is_served_under_its_name() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "../plugins/forms/functions/hello.js",
            r#"
        export const rule = "";
        export default function (ctx) {
          return { from: "forms" };
        }
        "#,
        )],
    )
    .await;

    let (status, body) = s.anon().with_host(HOST).get("/api/fn/forms/hello").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["from"], "forms");
    let (status, _) = s.anon().with_host(HOST).get("/api/fn/forms/nothing").await;
    assert_eq!(status, 404);
    let (status, _) = s.anon().with_host(HOST).get("/api/fn/..%2Fx/hello").await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn a_function_answers_by_method_or_by_route() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[
            (
                "notes",
                r#"
        export const rule = "";
        export function GET() { return { did: "list" }; }
        export function POST(ctx) { return { status: 201, body: { did: "add", text: ctx.body.text } }; }
        "#,
            ),
            (
                "../plugins/forms/functions/form.js",
                r#"
        export const rule = "";
        export default router()
          .get("/", () => ({ did: "list" }))
          .get("/:name", (ctx) => ({ did: "show", name: ctx.params.name }))
          .delete("/:name", (ctx) => ({ status: 204, body: null }));
        "#,
            ),
        ],
    )
    .await;

    let anon = s.anon().with_host(HOST);
    let (status, body) = anon.get("/api/fn/notes").await;
    assert_eq!((status, body["did"].clone()), (200, json!("list")), "{body}");
    let (status, body) = anon.post("/api/fn/notes", &json!({ "text": "milk" })).await;
    assert_eq!((status, body["text"].clone()), (201, json!("milk")), "{body}");
    let status = anon.delete("/api/fn/notes").await;
    assert_eq!(status, 405, "a method with no handler");

    let (_, body) = anon.get("/api/fn/forms/form").await;
    assert_eq!(body["did"], "list", "{body}");
    let (_, body) = anon.get("/api/fn/forms/form/feedback").await;
    assert_eq!((body["did"].clone(), body["name"].clone()), (json!("show"), json!("feedback")), "{body}");
    assert_eq!(anon.delete("/api/fn/forms/form/feedback").await, 204);
    let (status, _) = anon.post("/api/fn/forms/form/feedback", &json!({})).await;
    assert_eq!(status, 405, "the path is there, the method is not");
    let (status, _) = anon.get("/api/fn/forms/form/a/b").await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn a_route_answers_methods_as_a_function_does() {
    let app = crate::harness::scratch_dir("sluurp-routes");
    std::fs::create_dir_all(app.join("routes/posts")).unwrap();
    std::fs::write(app.join("index.html"), "<h1>app</h1>").unwrap();
    std::fs::write(
        app.join("routes/posts/[slug].ts"),
        r#"export const rule = "";
        export function GET(ctx) { return { post: ctx.params.slug }; }
        export function PUT(ctx) { return { status: 201, body: { saved: ctx.params.slug, title: ctx.body.title } }; }"#,
    )
    .unwrap();
    std::fs::write(
        app.join("routes/notes.ts"),
        r#"export const rule = "";
        export default router().get("/", () => ({ notes: [] })).post("/", (ctx) => ({ status: 201, body: ctx.body }));"#,
    )
    .unwrap();
    let s = Server::start_serving(&app).await;

    let anon = s.anon();
    let (status, body) = anon.get("/posts/hello").await;
    assert_eq!((status, body["post"].clone()), (200, json!("hello")), "{body}");
    let (status, body) = anon.put("/posts/hello", &json!({ "title": "Hi" })).await;
    assert_eq!((status, body["title"].clone()), (201, json!("Hi")), "{body}");
    assert_eq!(anon.delete("/posts/hello").await, 405);
    let (_, body) = anon.get("/notes").await;
    assert_eq!(body["notes"], json!([]), "{body}");
    let (status, body) = anon.post("/notes", &json!({ "text": "milk" })).await;
    assert_eq!((status, body["text"].clone()), (201, json!("milk")), "{body}");
    let _ = std::fs::remove_dir_all(&app);
}

#[tokio::test]
async fn a_function_knows_the_address_checks_rules_and_limits() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "ask",
            r#"
        export const rule = "";
        export default async function (ctx) {
          return {
            ip: ctx.request.ip,
            signedIn: await ctx.rule("@request.auth.id != null"),
            anyone: await ctx.rule(""),
            within: await ctx.limit("x", 2, 60),
          };
        }
        "#,
        )],
    )
    .await;

    let (_, first) = s.anon().with_host(HOST).get("/api/fn/ask").await;
    assert_eq!(first["ip"], "127.0.0.1", "{first}");
    assert_eq!(first["signedIn"], false);
    assert_eq!(first["anyone"], true);
    assert_eq!(first["within"], true);
    let (_, second) = s.anon().with_host(HOST).get("/api/fn/ask").await;
    assert_eq!(second["within"], true);
    let (_, third) = s.anon().with_host(HOST).get("/api/fn/ask").await;
    assert_eq!(third["within"], false, "a third in the minute is over the limit");
    let (_, edna) = s.login("users", EDNA, USER_PASSWORD).await.with_host(HOST).get("/api/fn/ask").await;
    assert_eq!(edna["signedIn"], true, "{edna}");
}

#[tokio::test]
async fn a_function_reads_collections_as_the_caller() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "register",
            r#"
        export const rule = "@request.auth.id != null";
        export default async function (ctx) {
          const page = await ctx.collection("absences").list({ perPage: 100 });
          return { total: page.totalItems, caller: ctx.auth.email };
        }
        "#,
        )],
    )
    .await;

    // absences.list requires a signed-in caller, and the function inherits
    // that rather than bypassing it.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna.with_host(HOST).get("/api/fn/register").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["total"], 3);
    assert_eq!(body["caller"], EDNA);
}

#[tokio::test]
async fn a_function_cannot_read_past_collection_rules() {
    let s = Server::start().await;
    s.seed_school().await;

    // A collection of this test's own, with no rules, so that what it is
    // asserting cannot be changed by a decision about the example app.
    let (status, _) = s
        .admin()
        .post(
            "/api/collections",
            &json!({ "name": "ledger", "schema": [{ "name": "entry", "type": "text" }] }),
        )
        .await;
    assert_eq!(status, 201);

    deploy(
        &s,
        &[(
            "peek",
            r#"
        export const rule = "@request.auth.id != null";
        export default async function (ctx) {
          // `ledger` carries no rules at all, so only a superuser may read it.
          const page = await ctx.collection("ledger").list();
          return { total: page.totalItems };
        }
        "#,
        )],
    )
    .await;

    // Being allowed to *call* the function does not grant what the function
    // then attempts: the collection's own rule still decides, answered with its status.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let (status, body) = edna.with_host(HOST).get("/api/fn/peek").await;
    assert_eq!(status, 403, "{body}");
    assert!(
        body["message"].as_str().unwrap().contains("not allowed"),
        "{body}"
    );

    // A superuser calling the same function does get through, which shows the
    // refusal came from the caller's rights rather than from the function.
    let (status, body) = s.admin().with_host(HOST).get("/api/fn/peek").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["total"], 0);
}

#[tokio::test]
async fn the_rule_export_decides_who_may_call() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[
            (
                "open",
                r#"export const rule = ""; export default () => ({ ok: true });"#,
            ),
            (
                "members",
                r#"export const rule = "@request.auth.id != null";
               export default () => ({ ok: true });"#,
            ),
            ("locked", r#"export default () => ({ ok: true });"#),
        ],
    )
    .await;

    let anon = s.anon().with_host(HOST);
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let edna = edna.with_host(HOST);

    assert_eq!(anon.get("/api/fn/open").await.0, 200);
    assert_eq!(anon.get("/api/fn/members").await.0, 403);
    assert_eq!(edna.get("/api/fn/members").await.0, 200);

    // No rule at all is superuser-only, matching a collection's default.
    assert_eq!(edna.get("/api/fn/locked").await.0, 403);
    assert_eq!(s.admin().with_host(HOST).get("/api/fn/locked").await.0, 200);
}

#[tokio::test]
async fn a_function_writes_through_the_same_rules() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "post",
            r#"
        export const rule = "@request.auth.id != null";
        export const method = "POST";
        export default async function (ctx) {
          const mark = await ctx.collection("absences").create({
            class: ctx.body.channel,
            user: ctx.auth.id,
            date: "2026-09-25T00:00:00Z",
            first_half: true,
            comments: ctx.body.content,
            created_by: ctx.auth.id,
          });
          return { status: 201, body: { id: mark.id } };
        }
        "#,
        )],
    )
    .await;

    // A teacher: the school model lets staff write the register, and the function
    // is held to that as the REST API would be.
    let edna = s.login("users", EDNA, USER_PASSWORD).await;
    let edna = edna.with_host(HOST);

    // The declared method is enforced.
    assert_eq!(edna.get("/api/fn/post").await.0, 400);

    let (status, body) = edna
        .post(
            "/api/fn/post",
            &json!({ "channel": "class4b0000000", "content": "Rehearsal at four" }),
        )
        .await;
    assert_eq!(status, 201, "{body}");

    // The record really exists, and carries the caller as its author rather
    // than whatever the body claimed.
    let (_, page) = edna
        .get("/api/collections/absences/records?filter=comments%20~%20%22Rehearsal%22")
        .await;
    assert_eq!(page["totalItems"], 1, "{page}");
    assert_eq!(page["items"][0]["created_by"], "ednakrabappel");
}

#[tokio::test]
async fn a_runaway_function_is_stopped() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "spin",
            r#"export const rule = ""; export default function () { for (;;) {} }"#,
        )],
    )
    .await;

    let started = std::time::Instant::now();
    let (status, body) = s.anon().with_host(HOST).get("/api/fn/spin").await;
    assert_ne!(status, 200, "an endless loop returned successfully: {body}");
    assert!(
        started.elapsed() < sluurp::functions::DEADLINE + std::time::Duration::from_secs(5),
        "took {:?} to stop",
        started.elapsed()
    );

    // The server is still answering afterwards.
    let (status, _) = s.admin().get("/api/health").await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn a_function_runs_with_the_platform_it_is_on() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "probe",
            r#"
        export const rule = "";
        export default function () {
          return {
            fetch: typeof fetch,
            process: typeof process,
            require: typeof require,
            file: typeof Deno,
            // What should: plain language built-ins.
            json: typeof JSON,
            date: typeof Date,
          };
        }
        "#,
        )],
    )
    .await;

    let (status, body) = s.anon().with_host(HOST).get("/api/fn/probe").await;
    assert_eq!(status, 200, "{body}");
    // Server code is trusted, as an app's own code: it runs on Bun with what Bun gives (process, require), and
    // `fetch` behind the outbound policy (`webapi`).
    assert_eq!(body["fetch"], "function");
    assert_eq!(body["process"], "object");
    assert_eq!(body["require"], "function");
    assert_eq!(body["json"], "object");
    assert_eq!(body["date"], "function");
}

#[tokio::test]
async fn a_function_name_cannot_escape_the_functions_directory() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "ok",
            r#"export const rule = ""; export default () => ({});"#,
        )],
    )
    .await;

    // The name arrives in a URL, so it is validated rather than joined.
    for name in ["..%2F..%2Findex", "..", "with%20space", "nested%2Fpath"] {
        let (status, _) = s
            .anon()
            .with_host(HOST)
            .get(&format!("/api/fn/{name}"))
            .await;
        assert_eq!(status, 404, "{name} resolved to something");
    }
}

#[tokio::test]
async fn functions_belong_to_an_app() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "hello",
            r#"export const rule = ""; export default () => ({ ok: true });"#,
        )],
    )
    .await;

    // Reachable on the app's hostname.
    assert_eq!(s.anon().with_host(HOST).get("/api/fn/hello").await.0, 200);

    // Not on a hostname no app claims: there is no bundle to look in.
    let (status, body) = s.anon().get("/api/fn/hello").await;
    assert_eq!(status, 404, "{body}");
}

#[tokio::test]
async fn a_broken_function_reports_itself_rather_than_crashing() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[
            (
                "syntax",
                "export const rule = \"\"; this is not javascript {",
            ),
            (
                "throws",
                r#"export const rule = ""; export default () => { throw new Error("nope"); };"#,
            ),
            ("empty", r#"export const rule = "";"#),
        ],
    )
    .await;

    let anon = s.anon().with_host(HOST);
    for (name, expected) in [
        ("syntax", "syntax"),
        ("throws", "throws"),
        ("empty", "no default export"),
    ] {
        let (status, body) = anon.get(&format!("/api/fn/{name}")).await;
        assert_eq!(status, 400, "{name}: {body}");
        assert!(
            body["message"].as_str().unwrap().contains(expected),
            "{name}: expected {expected:?} in {body}"
        );
    }

    let (status, _) = s.admin().get("/api/health").await;
    assert_eq!(status, 200, "a bad function took the server with it");
}

#[tokio::test]
async fn a_function_may_be_typescript() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "typed.ts",
            r#"
        import type { Ctx } from "sluurp/server";
        interface Greeting { greeting: string; method: string }
        export const rule: string = "";
        export default function (ctx: Ctx): Greeting {
          const greeting = <string>"hello";
          return { greeting, method: ctx.method as string };
        }
        "#,
        )],
    )
    .await;

    // Asked for by name, as any function is: nothing says it is TypeScript.
    let (status, body) = s.anon().with_host(HOST).get("/api/fn/typed").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["greeting"], "hello");
    assert_eq!(body["method"], "GET");

    // And its source is not served, as TypeScript or as anything else.
    let (status, _) = s.anon().with_host(HOST).get("/functions/typed.ts").await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn a_function_imports_the_apps_json() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[
            (
                "../data/terms.json",
                r#"{"autumn": {"starts": "2026-09-01"}}"#,
            ),
            (
                "term.ts",
                r#"
        import terms from "../data/terms.json" with { type: "json" };
        export const rule: string = "";
        export default function () {
          return { starts: terms.autumn.starts };
        }
        "#,
            ),
        ],
    )
    .await;

    let (status, body) = s.anon().with_host(HOST).get("/api/fn/term").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["starts"], "2026-09-01");
}

#[tokio::test]
async fn a_function_imports_the_apps_modules() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[
            (
                "../lib/marks.ts",
                r#"
        import { round } from "./round";
        export * from "./names.js";
        export const average = (xs: number[]): number => round(xs.reduce((a, b) => a + b, 0) / xs.length);
        "#,
            ),
            ("../lib/round.ts", "export const round = (x: number) => Math.round(x * 10) / 10;"),
            ("../lib/names.ts", "export const subject = (s: string) => s.toUpperCase();"),
            (
                "grade.ts",
                r#"
        import { average, subject } from "../lib/marks.ts";
        export const rule: string = "";
        export default function () {
          return { average: average([7, 8, 8]), subject: subject("maths") };
        }
        "#,
            ),
        ],
    )
    .await;

    let (status, body) = s.anon().with_host(HOST).get("/api/fn/grade").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["average"], 7.7);
    assert_eq!(body["subject"], "MATHS");
}

#[tokio::test]
async fn a_function_may_await_at_the_top_level() {
    let s = Server::start().await;
    s.seed_school().await;
    deploy(
        &s,
        &[(
            "awaits",
            r#"
        const ready = await Promise.resolve("ready");
        export const rule = "";
        export default () => ({ ready });
        "#,
        )],
    )
    .await;
    let (status, body) = s.anon().with_host(HOST).get("/api/fn/awaits").await;
    assert_eq!(status, 200, "{body}");
    assert_eq!(body["ready"], "ready");
}
