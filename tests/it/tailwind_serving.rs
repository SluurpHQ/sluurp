//! The stylesheet, as the browser gets it.
//!
//! The engine has its own tests; these are about the part that has to be
//! true for any of it to reach a page — that the classes an application
//! writes end up in the CSS it is served, without anybody running anything.

use crate::harness::Server;

/// A directory that deletes itself, since the crate has no temp-dir
/// dependency and this needs one that outlives a server.
struct Scratch(std::path::PathBuf);

impl Scratch {
    fn new(tag: &str) -> Scratch {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("sluurp-tw-{}-{tag}-{n}", std::process::id()));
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

/// A server serving a directory, with the given files in it.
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
    // The directory is returned so it outlives the server; dropping it would
    // delete the files under a process that is still reading them.
    (server, dir)
}

#[tokio::test]
async fn the_stylesheet_holds_the_classes_the_app_wrote() {
    let (s, _dir) = serving(&[(
        "index.html",
        r#"<div class="flex items-center gap-2 rounded-md bg-primary"></div>"#,
    )])
    .await;

    let (status, css, headers) = s.anon().download("/_/tw.css").await;
    assert_eq!(status, 200);
    let css = String::from_utf8(css).expect("css is text");

    assert!(css.contains(".flex { display: flex; }"), "{css}");
    assert!(css.contains(".gap-2 { gap: 0.5rem; }"), "{css}");
    // The design token, not a literal — which is what lets one stylesheet
    // serve both themes.
    assert!(
        css.contains(".bg-primary { background-color: var(--primary); }"),
        "{css}"
    );
    assert_eq!(
        headers.get("content-type").unwrap(),
        "text/css; charset=utf-8"
    );
    // Revalidated, not held: a class added a moment ago must work on reload.
    assert_eq!(headers.get("cache-control").unwrap(), "no-cache");
}

#[tokio::test]
async fn a_class_nobody_wrote_is_not_in_the_stylesheet() {
    // An application pays for the classes it wrote, plus the component
    // library's own — which are there so that a component imported from the
    // kit works without the application having written its classes anywhere.
    // What must *not* be there is the rest of Tailwind.
    let (s, _dir) = serving(&[("app.js", r#"html`<div class="rotate-45">`"#)]).await;

    let (_, css, _) = s.anon().download("/_/tw.css").await;
    let css = String::from_utf8(css).unwrap();

    assert!(css.contains(".rotate-45"), "the app's own class is missing");
    // A colour nothing uses, written in a way nothing could use by accident.
    assert!(!css.contains("#abcdef"), "{css}");
    assert!(!css.contains("rotate-\\[17deg"), "{css}");
    // Not `line-clamp-2` any more: a navigation panel's link uses it, so it
    // is now one of the library's own and belongs in the sheet. The point of
    // this assertion is a class nothing uses, so it has to be one nothing
    // uses.
    assert!(!css.contains(".skew-y-6"), "{css}");
    // Still small: the whole of Tailwind is megabytes.
    assert!(css.len() < 120_000, "{} bytes", css.len());
}

#[tokio::test]
async fn every_kind_of_source_file_is_scanned() {
    // An application is HTML, JavaScript and whatever it was built from. A
    // class in any of them has to reach the stylesheet, or it works in one
    // file and not in another for no reason anybody can see.
    let (s, _dir) = serving(&[
        ("index.html", r#"<div class="rounded-full"></div>"#),
        ("app.js", r#"cn("bg-accent")"#),
        ("parts/thing.jsx", r#"<div className="tracking-tight" />"#),
        (
            "parts/typed.tsx",
            r#"<div className="underline-offset-4" />"#,
        ),
        ("readme.md", "```\nclass=\"z-50\"\n```"),
    ])
    .await;

    let (_, css, _) = s.anon().download("/_/tw.css").await;
    let css = String::from_utf8(css).unwrap();
    for expected in [
        ".rounded-full",
        ".bg-accent",
        ".tracking-tight",
        ".underline-offset-4",
        ".z-50",
    ] {
        assert!(css.contains(expected), "missing {expected} in {css}");
    }
}

#[tokio::test]
async fn the_conflict_table_matches_the_stylesheet() {
    let (s, _dir) = serving(&[(
        "index.html",
        r#"<div class="p-2 p-4 px-2 hover:p-8 flex"></div>"#,
    )])
    .await;

    let (status, module, headers) = s.anon().download("/_/tw-groups.js").await;
    assert_eq!(status, 200);
    let module = String::from_utf8(module).unwrap();
    assert_eq!(
        headers.get("content-type").unwrap(),
        "text/javascript; charset=utf-8"
    );

    // `cn` needs this to know that p-4 beats p-2 and px-2 is a different
    // question. Generated in the same pass as the CSS, so the two cannot
    // disagree about what conflicts with what.
    assert!(module.contains("export const GROUPS"), "{module}");
    assert!(module.contains("\"p-2\": \"p\""), "{module}");
    assert!(module.contains("\"p-4\": \"p\""), "{module}");
    assert!(module.contains("\"px-2\": \"px\""), "{module}");
    // A variant keeps its own entry; scoping is the client's job, because
    // `hover:p-8` and `p-4` do not conflict.
    assert!(module.contains("\"hover:p-8\": \"p\""), "{module}");
}

#[tokio::test]
async fn nothing_outside_the_served_directory_is_read() {
    // The scanner walks a directory the operator pointed at. It must not be
    // a way to find out what else is on the disk.
    let (s, dir) = serving(&[("index.html", r#"<div class="flex"></div>"#)]).await;
    let secret = dir.path().parent().unwrap().join("sluurp-secret-probe.js");
    // A class the component library cannot also contain, so its absence
    // means the file was not read rather than that nothing uses it.
    std::fs::write(&secret, r#"cn("bg-[#abcdef]")"#).ok();

    let (_, css, _) = s.anon().download("/_/tw.css").await;
    let css = String::from_utf8(css).unwrap();
    assert!(css.contains(".flex"));
    assert!(!css.contains("#abcdef"), "{css}");
    std::fs::remove_file(&secret).ok();
}


#[tokio::test]
async fn pseudo_elements_are_given_something_to_be() {
    // `after:absolute after:w-3` computes a width and, without a `content`,
    // generates no box at all: `content` defaults to `none` and a
    // pseudo-element with no content is not rendered. Every `before:`/
    // `after:` decoration in the library then silently does nothing — which
    // cost the resize handle its widened hit target, and cost a measurement
    // to find, because the CSS was all there and correct.
    let (s, _dir) = serving(&[("app.js", r#"cn("after:absolute after:w-3")"#)]).await;

    let (_, css, _) = s.anon().download("/_/tw.css").await;
    let css = String::from_utf8(css).unwrap();
    assert!(
        css.contains("--tw-content") && css.contains("content: var(--tw-content)"),
        "preflight does not give pseudo-elements a content"
    );
}

#[tokio::test]
async fn content_is_two_families_wearing_one_prefix() {
    // `content-center` aligns a flex container's lines; `content-['→']` sets
    // a pseudo-element's text. Same prefix, unrelated properties, told apart
    // by shape.
    let (s, _dir) = serving(&[(
        "app.js",
        r#"cn("content-center content-['→'] content-none")"#,
    )])
    .await;

    let (_, css, _) = s.anon().download("/_/tw.css").await;
    let css = String::from_utf8(css).unwrap();
    assert!(css.contains("align-content: center"), "{css}");
    assert!(css.contains("--tw-content: '→'"), "{css}");
    assert!(css.contains("--tw-content: none"), "{css}");
}
