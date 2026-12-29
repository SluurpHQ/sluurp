//! Server-rendered pages, as the browser gets them.
//!
//! The unit tests in `routes.rs` cover which file answers which URL. These
//! cover the part that cannot be tested without a server: that a page runs,
//! that it is closed until it says otherwise, and — the point of the whole
//! exercise — that it shares a directory with static files, a single-page
//! app and the API without any of them shadowing the others.

use crate::harness::Server;

struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir =
            std::env::temp_dir().join(format!("sluurp-pages-{}-{tag}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("scratch dir");
        Scratch(dir)
    }

    fn path(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn serving(files: &[(&str, &str)]) -> (Server, Scratch) {
    let dir = Scratch::new("serve");
    for (name, body) in files {
        let path = dir.path().join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, body).unwrap();
    }
    let server = Server::start_with(sluurp::Config {
        public_dir: Some(dir.path().to_path_buf()),
        ..sluurp::Config::default()
    })
    .await;
    (server, dir)
}

const PAGE: &str = r#"
export const rule = "";
export function load(ctx) {
  return { title: "Hello", who: ctx.params.who ?? "world", url: ctx.url };
}
export function render(data, html) {
  return html`<h1>${data.title}, ${data.who}</h1><p>${data.url}</p>`;
}
"#;

/// The body of a response, as text.
async fn get(server: &Server, path: &str) -> (u16, String, String) {
    let (status, body, headers) = server.anon().download(path).await;
    let kind = headers
        .get("content-type")
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    (status, String::from_utf8(body).unwrap_or_default(), kind)
}

#[tokio::test]
async fn a_page_runs_on_the_server_and_arrives_as_html() {
    let (s, _dir) = serving(&[("routes/about.js", PAGE)]).await;

    let (status, body, kind) = get(&s, "/about").await;
    assert_eq!(status, 200);
    assert!(kind.starts_with("text/html"), "served as {kind}");
    assert!(body.contains("<h1>Hello, world</h1>"), "{body}");
    // No layout, so the minimal document — which has to be a document, not a
    // fragment, or the browser is parsing it in quirks mode.
    assert!(body.contains("<!doctype html>"), "{body}");
    assert!(body.contains("<title>Hello</title>"), "{body}");
}

#[tokio::test]
async fn a_page_is_open_until_it_says_otherwise() {
    // As a static file beside it is. What `load` reads it reads as the
    // visitor, so the collections' rules still decide what a page can show;
    // a page that should not be seen at all says so with its `rule`.
    let (s, _dir) = serving(&[
        (
            "routes/open.js",
            "export function render(_, html) { return html`<p>hello</p>`; }",
        ),
        (
            "routes/secret.js",
            "export const rule = \"@request.auth.id != null\";
export function render(_, html) { return html`<p>shh</p>`; }",
        ),
    ])
    .await;

    let (status, body, _) = get(&s, "/open").await;
    assert_eq!(status, 200, "{body}");
    assert!(body.contains("<p>hello</p>"), "{body}");
    let (status, body, _) = get(&s, "/secret").await;
    assert_eq!(status, 403, "{body}");
}

#[tokio::test]
async fn a_parameter_reaches_the_page() {
    let (s, _dir) = serving(&[("routes/hello/[who].js", PAGE)]).await;

    let (_, body, _) = get(&s, "/hello/ada").await;
    assert!(body.contains("<h1>Hello, ada</h1>"), "{body}");
    assert!(body.contains("<p>/hello/ada</p>"), "{body}");
}

#[tokio::test]
async fn a_page_does_not_shadow_a_file_or_the_api() {
    // Three things living at `/`, which is the whole point: a rendered page,
    // a static file and the API. Any one of them quietly winning over
    // another is the failure this is here to catch.
    let (s, _dir) = serving(&[
        ("routes/about.js", PAGE),
        ("index.html", "<h1>the app shell</h1>"),
        ("styles.css", "body { color: red }"),
    ])
    .await;

    let (_, page, _) = get(&s, "/about").await;
    assert!(page.contains("Hello, world"), "the page did not answer");

    let (_, file, kind) = get(&s, "/styles.css").await;
    assert!(file.contains("color: red"), "the file did not answer");
    assert!(kind.starts_with("text/css"), "served as {kind}");

    let (status, _, kind) = get(&s, "/api/health").await;
    assert_eq!(status, 200);
    assert!(kind.starts_with("application/json"), "served as {kind}");

    // And an unclaimed path still reaches the single-page app's shell, so a
    // client-side router keeps working beside all of it.
    let (_, shell, _) = get(&s, "/somewhere/a/router/owns").await;
    assert!(shell.contains("the app shell"), "{shell}");
}

#[tokio::test]
async fn a_layout_wraps_the_page() {
    let (s, _dir) = serving(&[
        ("routes/about.js", PAGE),
        (
            "routes/_layout.js",
            r#"
            export function render(state, html) {
              return html`<!doctype html><html><body><nav>chrome</nav>
                <main>${state.content}</main></body></html>`;
            }
            "#,
        ),
    ])
    .await;

    let (_, body, _) = get(&s, "/about").await;
    assert!(body.contains("<nav>chrome</nav>"), "{body}");
    // The page's markup goes in as markup. If the layout escaped it the page
    // would be shown as source, which is the mistake this is guarding.
    assert!(body.contains("<h1>Hello, world</h1>"), "{body}");
    assert!(
        !body.contains("&lt;h1&gt;"),
        "the layout escaped the page: {body}"
    );
}

#[tokio::test]
async fn a_page_escapes_what_it_interpolates() {
    let (s, _dir) = serving(&[(
        "routes/hello/[who].js",
        r#"
        export const rule = "";
        export function load(ctx) { return { who: ctx.params.who }; }
        export function render(data, html) { return html`<p>${data.who}</p>`; }
        "#,
    )])
    .await;

    let (_, body, _) = get(&s, "/hello/%3Cscript%3Ealert(1)%3C%2Fscript%3E").await;
    assert!(
        !body.contains("<script>alert(1)"),
        "a parameter reached the page unescaped:\n{body}"
    );
    assert!(body.contains("&lt;script&gt;"), "{body}");
}


#[tokio::test]
async fn nothing_under_a_leading_underscore_is_reachable() {
    let (s, _dir) = serving(&[
        (
            "routes/_layout.js",
            "export function render(s, html) { return html`<p>${s.content}</p>`; }",
        ),
        ("index.html", "<h1>the app shell</h1>"),
    ])
    .await;

    // The layout is the framework's, not a page. Asking for it directly gets
    // the shell, like any other unclaimed path.
    let (_, body, _) = get(&s, "/_layout").await;
    assert!(body.contains("the app shell"), "{body}");
}

#[tokio::test]
async fn a_page_without_a_title_is_named_by_its_heading() {
    let (s, _dir) = serving(&[(
        "routes/about.js",
        "export function render(_, html) { return html`<main><h1>About <em>us</em> &amp; <b>&lt;them&gt;</b></h1></main>`; }",
    )])
    .await;
    let (status, body, _) = get(&s, "/about").await;
    assert_eq!(status, 200, "{body}");
    assert!(
        body.contains("<title>About us &amp; &lt;them&gt;</title>"),
        "{body}"
    );
}

#[tokio::test]
async fn a_markdown_page_sits_in_its_folders_layout_which_lists_its_neighbours() {
    let (s, _dir) = serving(&[
        ("routes/docs/intro.md", "---\ntitle: Intro\norder: 1\n---\n\n# Welcome\n\nSome *text* and <sluurp-island src=\"x\"></sluurp-island>.\n\n```ts title=\"a.ts\"\nconst a = 1; // one\n```\n"),
        ("routes/docs/later.md", "---\norder: 2\n---\n# Later on\n"),
        (
            "routes/docs/_layout.js",
            "export function render(state, html) { return html`<nav>${state.pages.map((p) => html`<a href=\"${p.url}\" class=\"${p.url === state.url ? 'on' : ''}\">${p.title}</a>`)}</nav><article>${state.content}</article>`; }",
        ),
        (
            "routes/_layout.js",
            "export function render(state, html) { return html`<!doctype html><title>${state.data.title}</title><body>${state.content}</body>`; }",
        ),
    ])
    .await;

    let (status, body, _) = get(&s, "/docs/intro").await;
    assert_eq!(status, 200, "{body}");
    // The frontmatter's title, in the outer layout.
    assert!(body.contains("<title>Intro</title>"), "{body}");
    // The folder's layout, inside it, listing both pages in order.
    assert!(
        body.contains(r#"<nav><a href="/docs/intro" class="on">Intro</a><a href="/docs/later" class="">Later on</a></nav>"#),
        "{body}"
    );
    // Marked with where it is written, for the Design tools, while developing.
    assert!(body.contains(r#"<h1 data-src="routes/docs/intro.md@31" id="welcome">Welcome</h1>"#), "{body}");
    assert!(
        body.contains(r#"<sluurp-island src="x"></sluurp-island>"#),
        "{body}"
    );
    assert!(body.contains(r#"<figcaption>a.ts</figcaption>"#), "{body}");
    assert!(body.contains(r#"<span class="c">// one</span>"#), "{body}");
}



