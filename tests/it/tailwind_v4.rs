//! Tailwind v4 as an app writes it: CSS-first configuration in its own
//! stylesheet, and the newer utilities and variants in its markup.

use crate::harness::Server;

#[tokio::test]
async fn an_app_configures_tailwind_in_its_css_and_uses_the_newer_utilities() {
    let dir = crate::harness::scratch_dir("updraft-v4");
    let css = r#"@theme {
  --color-brand: oklch(0.62 0.19 35);
  --font-display: "Fraunces", serif;
  --breakpoint-3xl: 120rem;
}
@utility content-auto { content-visibility: auto; }
@utility tab-* { tab-size: --value(integer); }
@custom-variant midnight (&:where([data-theme="midnight"] *));
.card { @apply rounded-lg p-4 hover:underline; }
"#;
    let html = r#"<link rel="stylesheet" href="/app.css">
<div class="bg-brand text-brand/50 font-display content-auto tab-4 midnight:bg-black 3xl:flex
  text-shadow-sm inset-shadow-xs inset-ring-2 mask-b-from-50% rotate-x-45 perspective-near transform-3d
  bg-radial bg-conic-90 scheme-dark wrap-anywhere
  not-first:mt-2 nth-3:font-bold supports-[display:grid]:grid forced-colors:border pointer-coarse:p-4
  inert:opacity-50 user-invalid:border starting:opacity-0 min-[900px]:flex details-content:block"></div>"#;
    for (file, text) in [("index.html", html), ("app.css", css)] {
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(file), text).unwrap();
    }
    let s = Server::start_with(sluurp::Config {
        public_dir: Some(dir),
        hot_reload: false,
        ..Default::default()
    })
    .await;
    let get = |path: &str| {
        let url = format!("{}{path}", s.base);
        async move { reqwest::get(url).await.unwrap().text().await.unwrap() }
    };

    let sheet = get("/_/tw.css").await;
    for expected in [
        // The app's theme in :root, beside Sluurp's own (its radius scale, its transitions).
        "--breakpoint-3xl: 120rem;",
        "--color-brand: oklch(0.62 0.19 35);",
        "--font-display: \"Fraunces\", serif;",
        ".bg-brand { background-color: var(--color-brand); }",
        "color-mix(in oklab, var(--color-brand) 50%, transparent)",
        "font-family: var(--font-display)",
        ".content-auto { content-visibility: auto; }",
        ".tab-4 { tab-size: 4; }",
        ".midnight\\:bg-black:where([data-theme=\"midnight\"] *)",
        "@media (min-width: 120rem)",
        "text-shadow:",
        "--tw-inset-shadow:",
        "--tw-inset-ring-shadow: inset 0 0 0 2px",
        "--tw-mask-bottom-from-position: 50%",
        "--tw-rotate-x: rotateX(45deg)",
        "perspective: 300px",
        "transform-style: preserve-3d",
        "radial-gradient(var(--tw-gradient-stops))",
        "--tw-gradient-position: from 90deg in oklab",
        "color-scheme: dark",
        "overflow-wrap: anywhere",
        ":not(:first-child)",
        ":nth-child(3)",
        "@supports (display:grid)",
        "@media (forced-colors: active)",
        "@media (pointer: coarse)",
        ":is([inert], [inert] *)",
        ":user-invalid",
        "@starting-style",
        "@media (min-width: 900px)",
        "::details-content",
    ] {
        assert!(sheet.contains(expected), "missing {expected:?}");
    }
}
