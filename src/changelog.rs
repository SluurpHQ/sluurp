//! Versions and what changed in them, from a `CHANGELOG.md`.
//!
//! An app says its version by writing its changelog, as Keep a Changelog
//! lays one out: a `## [1.2.0] - 2026-09-29` heading for each version,
//! newest first, then `### Added`, `### Fixed` and the like, each a list.
//! The newest version heading is the app's version; there is no second
//! place to keep it in step with. `## [Unreleased]` is kept for what's
//! coming, and isn't a version.
//!
//! Sluurp's own is `CHANGELOG.md` in its source, built into the binary.
//!
//! Pages get both as `app` and `sluurp` (`{{ app.version }}` in Markdown,
//! `state.app.version` in a layout), and `GET /api/app/changelog` and
//! `GET /api/sluurp/changelog` give them as data, for the kit's `Version`
//! and `Changelog` components.

use serde_json::{Value, json};

/// Sluurp's own changelog, from its source.
pub const SLUURP: &str = include_str!("../CHANGELOG.md");

/// A changelog as data: its version, and each entry with its sections.
pub fn parse(text: &str) -> Value {
    let mut entries: Vec<Value> = Vec::new();
    let mut body_start: Option<usize> = None;
    for line in text.lines() {
        let trimmed = line.trim_end();
        if let Some(head) = trimmed.strip_prefix("## ") {
            let head = head.trim();
            let (name, date) = match head.split_once(" - ").or_else(|| head.split_once(" – ")) {
                Some((n, d)) => (n.trim(), d.trim()),
                None => (head, ""),
            };
            let name = name.trim_matches(|c| c == '[' || c == ']').trim_start_matches(['v', 'V']);
            let unreleased = name.eq_ignore_ascii_case("unreleased");
            entries.push(json!({ "version": if unreleased { Value::Null } else { json!(name) }, "date": date, "sections": [] }));
            body_start.get_or_insert(0);
            continue;
        }
        let Some(entry) = entries.last_mut() else { continue };
        if let Some(title) = trimmed.strip_prefix("### ") {
            entry["sections"].as_array_mut().expect("sections").push(json!({ "title": title.trim(), "items": [] }));
            continue;
        }
        let item = trimmed.trim_start().strip_prefix("- ").or_else(|| trimmed.trim_start().strip_prefix("* "));
        if let Some(item) = item {
            let sections = entry["sections"].as_array_mut().expect("sections");
            if sections.is_empty() {
                sections.push(json!({ "title": "", "items": [] }));
            }
            sections.last_mut().expect("a section")["items"].as_array_mut().expect("items").push(json!(item.trim()));
        } else if !trimmed.trim().is_empty()
            && let Some(item) = entry["sections"].as_array_mut().and_then(|s| s.last_mut()).and_then(|s| s["items"].as_array_mut()).and_then(|i| i.last_mut())
        {
            // A list item carried on to the next line.
            *item = json!(format!("{} {}", item.as_str().unwrap_or(""), trimmed.trim()));
        }
    }
    let version = entries.iter().find_map(|e| e["version"].as_str().map(str::to_string));
    json!({ "version": version, "entries": entries, "markdown": body(text) })
}

/// The changelog's entries as Markdown, without its title and preamble: to
/// put inside another page.
fn body(text: &str) -> String {
    let from = match text.find("\n## ") {
        Some(at) => &text[at + 1..],
        None if text.starts_with("## ") => text,
        None => return String::new(),
    };
    // `## [1.2.0] - 2026-09-29` read as a person would say it: `## v1.2.0 · 2026-09-29`.
    from.lines()
        .map(|line| match line.strip_prefix("## ") {
            Some(head) => {
                let (name, date) = head.split_once(" - ").map(|(n, d)| (n, Some(d))).unwrap_or((head, None));
                let name = name.trim().trim_matches(|c| c == '[' || c == ']');
                let name = if name.chars().next().is_some_and(|c| c.is_ascii_digit()) { format!("v{name}") } else { name.to_string() };
                match date {
                    Some(d) => format!("## {name} · {}", d.trim()),
                    None => format!("## {name}"),
                }
            }
            None => line.to_string(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Sluurp's changelog as data, computed once.
pub fn sluurp() -> &'static Value {
    static PARSED: std::sync::LazyLock<Value> = std::sync::LazyLock::new(|| {
        let mut out = parse(SLUURP);
        // The binary's own version is what runs, whatever the file says.
        out["version"] = json!(env!("CARGO_PKG_VERSION"));
        out
    });
    &PARSED
}

/// An app's changelog as data: `{ version: null, entries: [] }` for an app without one.
pub async fn app(ctx: &crate::api::Ctx) -> Value {
    match crate::api::app_file(ctx, "CHANGELOG.md").await {
        Some(text) => parse(&text),
        None => json!({ "version": null, "entries": [], "markdown": "" }),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_changelog_says_its_version_and_what_changed() {
        let text = "# Changelog\n\nAll notable changes.\n\n## [Unreleased]\n### Added\n- Soon\n\n## [1.2.0] - 2026-09-29\n### Added\n- Form actions\n- Plugins, for\n  file types\n### Fixed\n- A leak\n\n## 1.1.0\n- Plain list\n";
        let out = super::parse(text);
        assert_eq!(out["version"], "1.2.0");
        let e = &out["entries"];
        assert_eq!(e[0]["version"], serde_json::Value::Null);
        assert_eq!(e[1]["date"], "2026-09-29");
        assert_eq!(e[1]["sections"][0]["items"], serde_json::json!(["Form actions", "Plugins, for file types"]));
        assert_eq!(e[1]["sections"][1]["title"], "Fixed");
        assert_eq!(e[2]["version"], "1.1.0");
        assert_eq!(e[2]["sections"][0]["items"][0], "Plain list");
        let md = out["markdown"].as_str().unwrap();
        assert!(md.starts_with("## Unreleased"), "{md}");
        assert!(md.contains("## v1.2.0 · 2026-09-29") && md.contains("## v1.1.0\n"), "{md}");
        assert_eq!(super::sluurp()["version"], env!("CARGO_PKG_VERSION"));
    }
}
