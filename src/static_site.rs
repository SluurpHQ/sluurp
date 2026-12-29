//! `sluurp static`: an app as files, for a host that only serves files —
//! GitHub Pages, a bucket, any CDN.
//!
//! The app is served as `sluurp serve` would, on this machine, and read as a
//! visitor reads it: every page from `/` and each mounted app, and everything
//! they name — links, scripts, stylesheets, islands, what the import map
//! points to, what a module imports, what a stylesheet's `url()` loads. Each
//! answer is written where its path says: a page as `path/index.html`, a
//! file as itself. Pages are rendered on the server, so they arrive complete;
//! islands are modules, so they still hydrate in the browser.
//!
//! What needs the server stays behind: `/api/`, sync, `"use server"`
//! functions. An island that only renders and reacts works; one that talks to
//! the server has nobody to answer it.
//!
//! Two things a file host needs that a Sluurp server does not:
//! * a module compiled from `.ts` or `.tsx` is saved as `….tsx.js`, and
//!   every reference to it rewritten, since a file host sends `.tsx` with a
//!   type no browser runs as a script;
//! * a `.nojekyll`, so GitHub Pages does not drop `/_/` (the theme and the
//!   stylesheet), as Jekyll drops anything starting with an underscore.
//!
//! And one it may: a base path, for a site served from a folder — GitHub
//! Pages serves a project's site at `/<repo>/`. Every path the pages and
//! stylesheets name from the root is moved under it, and each page's import
//! map sends the root's folders there too, so what a module imports — and
//! the islands the runtime imports by name — arrives under the base with no
//! module's text touched.

use anyhow::{Context, Result};
use regex::Regex;
use reqwest::Url;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// What was written.
#[derive(Debug, Default)]
pub struct Built {
    pub pages: usize,
    pub files: usize,
    pub bytes: u64,
    /// Asked for, and not there: `(path, status)`.
    pub missing: Vec<(String, u16)>,
}

static ATTR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\s(?:href|src)\s*=\s*["']([^"'<>]+)["']"#).unwrap());
static ISLAND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<sluurp-island\b[^>]*?\ssrc\s*=\s*["']([^"']+)["']"#).unwrap()
});
/// A React island (the Bun host's): its `src` names the island, loaded from `/_rsc/` as the page links it.
static REACT_ISLAND: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<sluurp-react\b[^>]*?\ssrc\s*=\s*["']([^"']+)["']"#).unwrap()
});
static CSS_COMMENT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)/\*.*?\*/").unwrap());
static IMPORT_MAP: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<script[^>]*type\s*=\s*["']importmap["'][^>]*>(.*?)</script>"#).unwrap()
});
static JS_FROM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?:\bimport|\bexport)\s*(?:[\w*{}\s,$]*?\bfrom\s*)?["']([^"'\n]+)["']"#).unwrap()
});
static JS_DYNAMIC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"\bimport\s*\(\s*["']([^"'\n]+)["']\s*\)"#).unwrap());
static CSS_URL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"url\(\s*["']?([^"')]+)["']?\s*\)|@import\s+["']([^"']+)["']"#).unwrap()
});

/// What marks a page as a static build's (see `client/sluurp.js`).
const STATIC_META: &str = "<meta name=\"sluurp-static\">";

/// Paths that are the server's, not the app's files.
fn server_only(path: &str) -> bool {
    ["/api/", "/_sluurp/", "/_/api"]
        .iter()
        .any(|p| path.starts_with(p))
        || path == "/api"
}

/// Where the client loads an island from (as `sluurp-islands.js` does).
fn island_url(name: &str) -> String {
    if let Some(rest) = name.strip_prefix("sluurp/") {
        format!("/sluurp-island-{rest}.js")
    } else if name.starts_with('/') || name.starts_with('.') || name.contains("://") {
        name.to_string()
    } else {
        format!("/islands/{name}.js")
    }
}

fn is_typescript(path: &str) -> bool {
    [".ts", ".tsx", ".jsx", ".mts"]
        .iter()
        .any(|e| path.ends_with(e))
}

/// The file a path is written to, under `out`.
fn file_for(out: &Path, path: &str, html: bool) -> PathBuf {
    let decoded = crate::bundles::percent_decoded(path);
    let rel = decoded.trim_start_matches('/');
    let last = rel.rsplit('/').next().unwrap_or("");
    let rel = if html && (rel.is_empty() || rel.ends_with('/') || !last.contains('.')) {
        format!(
            "{}{}index.html",
            rel,
            if rel.is_empty() || rel.ends_with('/') {
                ""
            } else {
                "/"
            }
        )
    } else if !html && is_typescript(rel) {
        format!("{rel}.js")
    } else {
        rel.to_string()
    };
    rel.split('/')
        .filter(|p| crate::api::plain_segment(p))
        .fold(out.to_path_buf(), |dir, p| dir.join(p))
}

/// A crawl of the app at `origin`, from `seeds`, written to `out`.
pub async fn build(origin: &str, seeds: &[String], out: &Path, base: &str) -> Result<Built> {
    let origin = Url::parse(origin)?;
    let client = reqwest::Client::new();
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    // Jekyll, which GitHub Pages runs unless told not to, drops `_`-folders.
    std::fs::write(out.join(".nojekyll"), "")?;

    let mut queue: VecDeque<String> = seeds.iter().cloned().collect();
    let mut seen: BTreeSet<String> = queue.iter().cloned().collect();
    // Every import map's bare names, for what a module imports by name.
    let mut imports: BTreeMap<String, String> = BTreeMap::new();
    // Text files written, and the literal references in each to a module
    // that is saved under another name.
    let mut written: Vec<(PathBuf, String)> = Vec::new();
    let mut built = Built::default();

    let resolve = |from: &Url,
                   spec: &str,
                   imports: &BTreeMap<String, String>,
                   module: bool|
     -> Option<String> {
        let spec = spec.trim();
        if spec.is_empty()
            || spec.starts_with('#')
            || spec.starts_with("data:")
            || spec.starts_with("mailto:")
            || spec.starts_with("javascript:")
        {
            return None;
        }
        let spec =
            if !module || spec.starts_with('/') || spec.starts_with('.') || spec.contains("://") {
                spec.to_string()
            } else {
                // A bare name: through the import map, the longest prefix first.
                imports.get(spec).cloned().or_else(|| {
                    imports
                        .iter()
                        .filter(|(k, _)| k.ends_with('/') && spec.starts_with(k.as_str()))
                        .max_by_key(|(k, _)| k.len())
                        .map(|(k, v)| format!("{v}{}", &spec[k.len()..]))
                })?
            };
        let url = from.join(&spec).ok()?;
        (url.origin() == origin.origin()).then(|| url.path().to_string())
    };

    while let Some(path) = queue.pop_front() {
        if server_only(&path) {
            continue;
        }
        let url = origin.join(&path)?;
        // A page as a browser asks for one; a Markdown page's source as a
        // tool does, so it is the Markdown that is written.
        let accept = if path.ends_with(".md") {
            "text/markdown, */*"
        } else {
            "text/html, */*;q=0.8"
        };
        let res = client
            .get(url.clone())
            .header("accept", accept)
            .send()
            .await?;
        let status = res.status().as_u16();
        if !res.status().is_success() {
            built.missing.push((path, status));
            continue;
        }
        let kind = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .to_ascii_lowercase();
        let bytes = res.bytes().await?;
        let html = kind.starts_with("text/html");
        let js = kind.contains("javascript");
        let css = kind.starts_with("text/css");
        let file = file_for(out, &path, html);
        if let Some(dir) = file.parent() {
            std::fs::create_dir_all(dir)?;
        }
        std::fs::write(&file, &bytes)?;
        built.bytes += bytes.len() as u64;
        if html {
            built.pages += 1
        } else {
            built.files += 1
        }

        let mut found: Vec<String> = Vec::new();
        if html || js || css {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            if html {
                for map in IMPORT_MAP.captures_iter(&text) {
                    if let Ok(value) = serde_json::from_str::<serde_json::Value>(&map[1]) {
                        let mut targets = Vec::new();
                        if let Some(o) = value["imports"].as_object() {
                            for (k, v) in o {
                                if let Some(v) = v.as_str() {
                                    imports.entry(k.clone()).or_insert_with(|| v.to_string());
                                    targets.push(v.to_string());
                                }
                            }
                        }
                        if let Some(scopes) = value["scopes"].as_object() {
                            for entries in scopes.values().filter_map(|s| s.as_object()) {
                                targets.extend(
                                    entries
                                        .values()
                                        .filter_map(|v| v.as_str().map(String::from)),
                                );
                            }
                        }
                        // Folders (`d3-force/`) are reached through what imports them.
                        found.extend(targets.into_iter().filter(|t| !t.ends_with('/')));
                    }
                }
                let mut islands: BTreeSet<String> = ISLAND
                    .captures_iter(&text)
                    .map(|c| c[1].to_string())
                    .collect();
                found.extend(islands.iter().map(|n| island_url(n)));
                islands.extend(REACT_ISLAND.captures_iter(&text).map(|c| c[1].to_string()));
                found.extend(
                    ATTR.captures_iter(&text)
                        .map(|c| c[1].to_string())
                        .filter(|v| !islands.contains(v)),
                );
            } else if js {
                found.extend(JS_FROM.captures_iter(&text).map(|c| c[1].to_string()));
                found.extend(JS_DYNAMIC.captures_iter(&text).map(|c| c[1].to_string()));
            } else {
                found.extend(
                    CSS_URL
                        .captures_iter(&CSS_COMMENT.replace_all(&text, ""))
                        .filter_map(|c| c.get(1).or(c.get(2)).map(|m| m.as_str().to_string())),
                );
            }
            if html || js || css {
                written.push((file.clone(), text));
            }
        }
        for spec in found {
            if let Some(next) = resolve(&url, &spec, &imports, js)
                && seen.insert(next.clone())
            {
                queue.push_back(next);
            }
        }
    }

    // Modules compiled from TypeScript were written as `….tsx.js`. Each
    // page's import map sends the one name to the other: an import map
    // remaps a path as well as a bare name, so every way a module is
    // reached — imported, imported later, an island loaded — is covered,
    // and no module's text is touched.
    let renamed: BTreeMap<String, String> = seen
        .iter()
        .filter(|p| is_typescript(p))
        .map(|p| (p.clone(), format!("{p}.js")))
        .collect();
    let base = based(base);
    for (file, text) in &written {
        let is_html = file.extension().is_some_and(|e| e == "html");
        let is_css = file.extension().is_some_and(|e| e == "css");
        let mut changed = text.clone();
        // Said to the client, which then opens no socket: there is no
        // server to reach, and every refused attempt is a console error
        // the page cannot silence.
        if is_html
            && !changed.contains(STATIC_META)
            && let Some(at) = changed.find("</head>")
        {
            changed.insert_str(at, STATIC_META);
        }
        if is_html && !renamed.is_empty() {
            changed = IMPORT_MAP
                .replace(&changed, |c: &regex::Captures| {
                    let whole = &c[0];
                    let Ok(mut map) = serde_json::from_str::<serde_json::Value>(&c[1]) else {
                        return whole.to_string();
                    };
                    if !map["imports"].is_object() {
                        map["imports"] = serde_json::json!({});
                    }
                    for (from, to) in &renamed {
                        map["imports"][from] = serde_json::Value::String(to.clone());
                    }
                    // An import map does not chain: `sluurp/kit/x.ts`, through
                    // the folder `sluurp/kit/`, becomes `/kit/x.ts`
                    // and is not looked up again. So each folder that holds a
                    // renamed module gets that module's own name too, at the
                    // top and in every scope; and what the map names directly
                    // is pointed at the new name.
                    let fix = |entries: &mut serde_json::Map<String, serde_json::Value>| {
                        let folders: Vec<(String, String)> = entries
                            .iter()
                            .filter(|(k, v)| {
                                k.ends_with('/') && v.as_str().is_some_and(|v| v.ends_with('/'))
                            })
                            .map(|(k, v)| (k.clone(), v.as_str().unwrap_or("").to_string()))
                            .collect();
                        for (key, folder) in folders {
                            for (from, to) in renamed
                                .iter()
                                .filter(|(from, _)| from.starts_with(folder.as_str()))
                            {
                                entries
                                    .entry(format!("{key}{}", &from[folder.len()..]))
                                    .or_insert_with(|| serde_json::Value::String(to.clone()));
                            }
                        }
                        for v in entries.values_mut() {
                            if let Some(to) = v.as_str().and_then(|s| renamed.get(s)) {
                                *v = serde_json::Value::String(to.clone());
                            }
                        }
                    };
                    if let Some(o) = map["imports"].as_object_mut() {
                        fix(o);
                    }
                    if let Some(scopes) = map["scopes"].as_object_mut() {
                        for entries in scopes.values_mut().filter_map(|s| s.as_object_mut()) {
                            fix(entries);
                        }
                    }
                    whole.replace(&c[1], &map.to_string())
                })
                .into_owned();
        }
        if let Some(base) = &base {
            if is_html {
                changed = rebase_html(&changed, base, &seen);
            } else if is_css {
                changed = rebase_css(&changed, base);
            }
        }
        if changed != *text {
            std::fs::write(file, &changed)?;
        }
    }
    Ok(built)
}

/// `--base` as a folder: `/repo/`, or nothing for the root.
fn based(base: &str) -> Option<String> {
    let trimmed = base.trim().trim_matches('/');
    (!trimmed.is_empty()).then(|| format!("/{trimmed}/"))
}

/// A path named from the root, under the base; anything else as it is.
fn under(base: &str, path: &str) -> Option<String> {
    (path.starts_with('/') && !path.starts_with("//") && !path.starts_with(base))
        .then(|| format!("{base}{}", &path[1..]))
}

/// A page, moved under the base: its links, scripts, stylesheets and
/// islands, and its import map — whose values move, and which gains an
/// entry for each of the root's folders and files the crawl found, so that
/// an import from the root lands under the base. An import map's more
/// specific entries win, so what it named already still does.
fn rebase_html(text: &str, base: &str, seen: &BTreeSet<String>) -> String {
    let text = ATTR.replace_all(text, |c: &regex::Captures| {
        let (whole, value) = (&c[0], &c[1]);
        match under(base, value) {
            Some(moved) => whole.replacen(value, &moved, 1),
            None => whole.to_string(),
        }
    });
    IMPORT_MAP
        .replace_all(&text, |c: &regex::Captures| {
            let whole = &c[0];
            let Ok(mut map) = serde_json::from_str::<serde_json::Value>(&c[1]) else {
                return whole.to_string();
            };
            // A key that is a path is also asked for from under the base —
            // `./host.tsx`, imported by a module that is there now — so it
            // is kept, and named there too.
            let move_values = |entries: &mut serde_json::Map<String, serde_json::Value>| {
                for v in entries.values_mut() {
                    if let Some(moved) = v.as_str().and_then(|s| under(base, s)) {
                        *v = serde_json::Value::String(moved);
                    }
                }
                let twins: Vec<(String, serde_json::Value)> = entries
                    .iter()
                    .filter_map(|(k, v)| under(base, k).map(|k| (k, v.clone())))
                    .collect();
                for (k, v) in twins {
                    entries.entry(k).or_insert(v);
                }
            };
            if !map["imports"].is_object() {
                map["imports"] = serde_json::json!({});
            }
            if let Some(o) = map["imports"].as_object_mut() {
                move_values(o);
                for path in seen.iter().filter(|p| p.len() > 1) {
                    let key = match path[1..].split_once('/') {
                        Some((folder, _)) => format!("/{folder}/"),
                        None => path.clone(),
                    };
                    if let Some(moved) = under(base, &key) {
                        o.entry(key).or_insert(serde_json::Value::String(moved));
                    }
                }
            }
            if let Some(scopes) = map["scopes"].as_object_mut() {
                for entries in scopes.values_mut().filter_map(|s| s.as_object_mut()) {
                    move_values(entries);
                }
            }
            whole.replace(&c[1], &map.to_string())
        })
        .into_owned()
}

/// A stylesheet's `url(/…)` and `@import "/…"`, under the base.
fn rebase_css(text: &str, base: &str) -> String {
    CSS_URL
        .replace_all(text, |c: &regex::Captures| {
            let whole = &c[0];
            match c
                .get(1)
                .or(c.get(2))
                .and_then(|m| under(base, m.as_str()).map(|moved| (m.as_str().to_string(), moved)))
            {
                Some((value, moved)) => whole.replacen(&value, &moved, 1),
                None => whole.to_string(),
            }
        })
        .into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn where_each_answer_is_written() {
        let out = Path::new("dist");
        assert_eq!(file_for(out, "/", true), out.join("index.html"));
        assert_eq!(
            file_for(out, "/docs/sync", true),
            out.join("docs").join("sync").join("index.html")
        );
        assert_eq!(
            file_for(out, "/todos/", true),
            out.join("todos").join("index.html")
        );
        assert_eq!(file_for(out, "/site.css", false), out.join("site.css"));
        assert_eq!(
            file_for(out, "/islands/x.tsx", false),
            out.join("islands").join("x.tsx.js")
        );
        assert_eq!(
            island_url("chart-playground"),
            "/islands/chart-playground.js"
        );
        assert_eq!(
            island_url("/todos/islands/todos.tsx"),
            "/todos/islands/todos.tsx"
        );
        assert_eq!(island_url("sluurp/pages"), "/sluurp-island-pages.js");
    }

    #[test]
    fn a_base_moves_what_is_named_from_the_root() {
        assert_eq!(based("sluurp"), Some("/sluurp/".to_string()));
        assert_eq!(based("/"), None);
        let seen: BTreeSet<String> = ["/islands/a.tsx", "/sluurp.js", "/"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let page = r##"<a href="/docs">d</a> <a href="https://x.dev/y">x</a> <img src="//cdn/x.png"> <a href="#top">t</a>
<script type="importmap">{"imports":{"sluurp":"/sluurp.js","/islands/a.tsx":"/islands/a.tsx.js"}}</script>"##;
        let moved = rebase_html(page, "/sluurp/", &seen);
        assert!(moved.contains(r#"href="/sluurp/docs""#), "{moved}");
        assert!(
            moved.contains(r#"href="https://x.dev/y""#)
                && moved.contains(r#"src="//cdn/x.png""#)
                && moved.contains(r##"href="#top""##)
        );
        let map: serde_json::Value =
            serde_json::from_str(&IMPORT_MAP.captures(&moved).unwrap()[1]).unwrap();
        assert_eq!(map["imports"]["sluurp"], "/sluurp/sluurp.js");
        assert_eq!(map["imports"]["/islands/a.tsx"], "/sluurp/islands/a.tsx.js");
        assert_eq!(
            map["imports"]["/sluurp/islands/a.tsx"],
            "/sluurp/islands/a.tsx.js"
        );
        assert_eq!(map["imports"]["/islands/"], "/sluurp/islands/");
        assert_eq!(map["imports"]["/sluurp.js"], "/sluurp/sluurp.js");
        assert_eq!(
            rebase_css(
                r#"a{background:url(/img/a.png)} @import "/_/tw.css";"#,
                "/b/"
            ),
            r#"a{background:url(/b/img/a.png)} @import "/b/_/tw.css";"#
        );
    }
}
