//! Help: each installed plugin's own docs (`docs/*.md` in its folder), read where the app keeps its plugins, for the
//! people in the admin (its Help) and for agents (the MCP's `help`). The same pages a plugin's Marketplace listing shows.
use std::path::Path;

use serde_json::{Value, json};

use crate::error::{Error, Result};

include!(concat!(env!("OUT_DIR"), "/core_docs.rs"));

/// What Sluurp's own docs are listed under, as a plugin's are under its name.
pub const CORE: &str = "sluurp";

/// Sluurp's own docs, a topic per section of sluurp.org's (`section` in a page's front matter), in the site's order;
/// a section it does not list comes after, a page with none under More, as on the site.
fn core_topics() -> Vec<Value> {
    let mut sections: Vec<(usize, String, Vec<Value>)> = Vec::new();
    for (slug, text) in CORE_DOCS {
        let text = text.replace("\r\n", "\n");
        let (front, body) = crate::markdown_pages::split(&text);
        let order = front["order"].as_i64().unwrap_or(99);
        let section = front["section"].as_str().unwrap_or("More").to_string();
        let title = if *slug == "index" { "Welcome to Sluurp".to_string() } else { title_of(&front, body, slug) };
        let page = json!({ "page": slug, "title": title, "description": front["description"], "order": order });
        match sections.iter_mut().find(|s| s.1 == section) {
            Some(s) => s.2.push(page),
            None => sections.push((CORE_SECTIONS.iter().position(|n| *n == section).unwrap_or(usize::MAX), section, vec![page])),
        }
    }
    sections.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
    sections
        .into_iter()
        .map(|(_, section, mut pages)| {
            pages.sort_by(|a, b| a["order"].as_i64().cmp(&b["order"].as_i64()).then_with(|| a["title"].as_str().cmp(&b["title"].as_str())));
            json!({ "plugin": CORE, "title": section, "pages": pages })
        })
        .collect()
}

/// One of Sluurp's own pages: its links to other docs kept inside Help, the rest (and its pictures) on sluurp.org.
fn core_page(page: &str) -> Result<Value> {
    let text = CORE_DOCS.iter().find(|(slug, _)| *slug == page).map(|(_, t)| t.replace("\r\n", "\n")).ok_or_else(|| Error::NotFound(format!("Sluurp's docs have no page {page}")))?;
    let (front, body) = crate::markdown_pages::split(&text);
    static DOC_LINK: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\]\(/docs(?:/([a-z0-9/-]+))?(?:#[^)]*)?\)").expect("regex"));
    static SITE_LINK: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\]\(/").expect("regex"));
    let linked = DOC_LINK.replace_all(body, |c: &regex::Captures| match c.get(1) {
        Some(slug) => format!("](#/help/{CORE}/{})", slug.as_str().replace('/', "-")),
        None => "](#/help)".to_string(),
    });
    let linked = SITE_LINK.replace_all(&linked, "](https://sluurp.org/");
    let site = |src: &str| src.starts_with("https://sluurp.org/").then(|| src.to_string());
    Ok(json!({
        "plugin": CORE,
        "page": page,
        "title": title_of(&front, body, page),
        "description": front["description"],
        // Its islands are the website's code: there to try, on the page as sluurp.org has it.
        "html": islands_out(&crate::markdown_pages::to_safe_html(&islands_in(&linked), &site), |_| {
            let path = match page {
                "index" => String::new(),
                _ => page.strip_prefix("learn-").map(|p| format!("/learn/{p}")).unwrap_or_else(|| format!("/{page}")),
            };
            format!("<p><a href=\"https://sluurp.org/docs{path}\">Try this part on sluurp.org</a></p>")
        }),
        "markdown": body.trim_start(),
    }))
}

/// What a page's islands (`<sluurp-island src="name">`) become once its HTML is made safe: a marker paragraph each,
/// which `islands_out` turns into what Help shows there.
fn islands_in(markdown: &str) -> String {
    static ISLAND: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r#"<sluurp-island\b[^>]*?\bsrc="([a-z0-9-]+)"[^>]*>(?:\s*</sluurp-island>)?"#).expect("regex"));
    ISLAND.replace_all(markdown, "\n\nSLUURPHELPISLAND-$1\n\n").into_owned()
}

/// Each island's marker as `shown(name)` makes it.
fn islands_out(html: &str, shown: impl Fn(&str) -> String) -> String {
    static MARK: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"<p>SLUURPHELPISLAND-([a-z0-9-]+)</p>").expect("regex"));
    MARK.replace_all(html, |c: &regex::Captures| shown(&c[1])).into_owned()
}

/// A page's title: its front matter's, else its first heading, else its file's name in words.
fn title_of(front: &Value, body: &str, stem: &str) -> String {
    if let Some(t) = front["title"].as_str().filter(|t| !t.trim().is_empty()) {
        return t.trim().to_string();
    }
    if let Some(h) = body.lines().find_map(|l| l.strip_prefix("# ")) {
        return h.trim().to_string();
    }
    let words = stem.replace(['-', '_'], " ");
    let mut c = words.chars();
    c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
}

/// A plugin's pages, in the order their front matter asks for (`order`), then by title.
fn pages(dir: &Path) -> Vec<Value> {
    let mut out: Vec<Value> = crate::vfs::read_dir(&dir.join("docs"))
        .into_iter()
        .filter(|e| !e.is_dir())
        .filter_map(|e| {
            let stem = e.file_name().to_str()?.strip_suffix(".md")?.to_string();
            let text = crate::vfs::read_to_string(&e.path()).ok()?.replace("\r\n", "\n");
            let (front, body) = crate::markdown_pages::split(&text);
            Some(json!({
                "page": stem,
                "title": title_of(&front, body, &stem),
                "description": front["description"],
                "order": front["order"].as_i64().unwrap_or(1000),
            }))
        })
        .collect();
    out.sort_by(|a, b| a["order"].as_i64().cmp(&b["order"].as_i64()).then_with(|| a["title"].as_str().cmp(&b["title"].as_str())));
    out
}

/// Sluurp's own docs, then every installed plugin that has docs: each with its name, its title and its pages.
pub fn topics(app: Option<&Path>) -> Vec<Value> {
    let mut out = core_topics();
    out.extend(app.map(plugin_topics).unwrap_or_default());
    out
}

fn plugin_topics(app: &Path) -> Vec<Value> {
    let mut out: Vec<Value> = crate::vfs::read_dir(&app.join("plugins"))
        .into_iter()
        .filter(|e| e.is_dir())
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_string();
            let pages = pages(&e.path());
            if pages.is_empty() {
                return None;
            }
            let meta: Value = crate::vfs::read(&e.path().join("plugin.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(Value::Null);
            Some(json!({ "plugin": name, "title": crate::plugin_registry::title_of(&name, &meta), "pages": pages }))
        })
        .collect();
    out.sort_by(|a, b| a["title"].as_str().cmp(&b["title"].as_str()));
    out
}

/// A name a plugin or page can have: nothing that leaves its folder.
fn plain(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// One page: its title and description, as safe HTML (its pictures, beside it in docs/, inlined; nothing that could
/// run) and as the Markdown it was written in, for an agent.
pub fn page(app: Option<&Path>, plugin: &str, page: &str) -> Result<Value> {
    if !plain(plugin) || !plain(page) {
        return Err(Error::bad("a plugin and a page are names: letters, digits, - and _"));
    }
    if plugin == CORE {
        return core_page(page);
    }
    let app = app.ok_or_else(|| Error::NotFound("no app is served here".into()))?;
    let docs = app.join("plugins").join(plugin).join("docs");
    let text = crate::vfs::read_to_string(&docs.join(format!("{page}.md")))
        .map_err(|_| Error::NotFound(format!("{plugin} has no page {page}")))?
        .replace("\r\n", "\n");
    let (front, body) = crate::markdown_pages::split(&text);
    let pictures: std::collections::HashMap<String, String> = crate::markdown_pages::local_pictures(body)
        .into_iter()
        .filter_map(|(rel, kind)| {
            let bytes = crate::vfs::read(&docs.join(&rel)).ok()?;
            Some((rel, format!("data:{kind};base64,{}", base64::Engine::encode(&base64::engine::general_purpose::STANDARD, bytes))))
        })
        .collect();
    Ok(json!({
        "plugin": plugin,
        "page": page,
        "title": title_of(&front, body, page),
        "description": front["description"],
        // Its islands are the plugin's own (its admin extension's `islands`), drawn there by the admin.
        "html": islands_out(&crate::markdown_pages::to_safe_html(&islands_in(body), &|src| pictures.get(src).cloned()), |name| {
            format!("<div data-help-island=\"{name}\"></div>")
        }),
        "markdown": body.trim_start(),
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Sluurp's own docs, as sluurp.org has them: grouped by section, and a link to another page stays in Help.
    #[test]
    fn sluurps_own_docs_are_in_help_with_their_links_inside() {
        let Some((slug, _)) = CORE_DOCS.iter().find(|(_, text)| text.contains("](/docs/")) else {
            eprintln!("no website beside this build: no docs of Sluurp's own to check");
            return;
        };
        let listed = topics(None);
        assert!(listed.iter().all(|t| t["plugin"] == CORE) && !listed.is_empty(), "{listed:?}");
        assert_eq!(listed[0]["title"], CORE_SECTIONS[0], "in the site's order");
        assert!(listed.iter().flat_map(|t| t["pages"].as_array().unwrap()).any(|p| p["page"] == "learn-props"), "a page in a folder too");
        assert!(page(None, CORE, "learn-props").is_ok());
        if let Some((slug, _)) = CORE_DOCS.iter().find(|(_, text)| text.contains("<sluurp-island")) {
            let html = page(None, CORE, slug).unwrap()["html"].as_str().unwrap().to_string();
            assert!(html.contains("Try this part on sluurp.org</a>") && !html.contains("data-help-island"), "the website's islands are tried there: {html}");
        }
        let html = page(None, CORE, slug).unwrap()["html"].as_str().unwrap().to_string();
        assert!(html.contains("href=\"#/help/sluurp/"), "a docs link kept in Help: {html}");
        assert!(!html.contains("href=\"/docs"), "{html}");
    }

    /// An app with two plugins, one with docs: listed in order, read safely, and nothing outside its docs reached.
    #[test]
    fn a_plugins_docs_are_listed_and_read() {
        let app = std::env::temp_dir().join(format!("sluurp-help-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&app);
        let docs = app.join("plugins/notes/docs");
        std::fs::create_dir_all(&docs).unwrap();
        std::fs::create_dir_all(app.join("plugins/bare")).unwrap();
        std::fs::write(app.join("plugins/notes/plugin.json"), r#"{ "name": "notes", "title": "Notes" }"#).unwrap();
        std::fs::write(docs.join("setup.md"), "---\ntitle: Setting it up\norder: 1\n---\n\n# Setting it up\n\nFirst <script>alert(1)</script> this.\n\n![shot](shot.png)\n").unwrap();
        std::fs::write(docs.join("using-it.md"), "# Using it\n\nThen this.\n\n<sluurp-island src=\"note-demo\" client=\"visible\" class=\"my-6 block\"></sluurp-island>\n\nAfter it.\n").unwrap();
        std::fs::write(docs.join("shot.png"), [0x89, 0x50, 0x4e, 0x47]).unwrap();

        let listed = plugin_topics(&app);
        assert_eq!(listed.len(), 1, "only a plugin with docs: {listed:?}");
        assert_eq!(listed[0]["title"], "Notes");
        let titles: Vec<&str> = listed[0]["pages"].as_array().unwrap().iter().map(|p| p["title"].as_str().unwrap()).collect();
        assert_eq!(titles, ["Setting it up", "Using it"]);

        let shown = page(Some(&app), "notes", "setup").unwrap();
        let html = shown["html"].as_str().unwrap();
        assert!(!html.contains("<script"), "{html}");
        assert!(html.contains("data:image/png;base64,"), "its picture inlined: {html}");
        assert!(shown["markdown"].as_str().unwrap().starts_with("# Setting it up"));

        let island = page(Some(&app), "notes", "using-it").unwrap()["html"].as_str().unwrap().to_string();
        assert!(island.contains(r#"<div data-help-island="note-demo"></div>"#), "an island's place, for the admin to draw it: {island}");
        assert!(island.contains("After it.") && !island.contains("sluurp-island"), "{island}");

        assert!(page(Some(&app), "notes", "../plugin").is_err(), "nothing outside its docs");
        assert!(page(Some(&app), "notes", "missing").is_err());
        let _ = std::fs::remove_dir_all(&app);
    }
}
