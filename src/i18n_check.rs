//! Which keys in an app's `i18n.json` nothing mentions.
//!
//! ```text
//! sluurp i18n --app examples/wiki/app --also examples/wiki/schema.json
//! sluurp i18n --app … --prune          # and take them out
//! ```
//!
//! # How a key counts as used
//!
//! A translation table only grows: a page is rewritten, its strings stay, and
//! nobody can tell which of three hundred entries still matter. Checking that
//! needs no running app, because a lookup is nearly always a string literal
//! somewhere in the source — `t("users|title")`, a label in a table, a key in
//! a server view.
//!
//! So every string in the app's code is collected, by parsing it, and a key
//! is used when some string is the key, or the key with a `|suffix`. Strings
//! in the app's other JSON files count too, and in any `--also` file, because
//! a key is often a value from data rather than code: a role, a select
//! option, a field name. `_` and `-` are taken as the same, since a field
//! called `family_name` is looked up as `family-name`.
//!
//! A property read counts as well, so `table.endonym` keeps `endonym`.
//!
//! A lookup built at run time — `` t(`${role}|title`) `` — cannot be followed.
//! Its fixed part still counts (a template starting `` `role.${…}` `` keeps
//! every `role.` key), and how many such lookups there are is reported, so
//! "unused" is read as "nothing here names it", not as proof.

use anyhow::{Result, anyhow};
use oxc::allocator::Allocator;
use oxc::ast::ast::{StaticMemberExpression, StringLiteral, TemplateLiteral};
use oxc::ast_visit::{Visit, walk};
use oxc::parser::Parser;
use oxc::span::SourceType;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

pub struct Report {
    pub unused: Vec<String>,
    pub total: usize,
    /// Template literals whose text could not be read whole.
    pub dynamic: usize,
    pub files: usize,
}

#[derive(Default)]
struct Strings {
    whole: BTreeSet<String>,
    /// The fixed text before the first `${` of each template.
    prefixes: BTreeSet<String>,
    dynamic: usize,
}

impl<'a> Visit<'a> for Strings {
    fn visit_string_literal(&mut self, it: &StringLiteral<'a>) {
        self.whole.insert(it.value.to_string());
    }
    /// `table.endonym`: a key read as a property rather than named in a
    /// string.
    fn visit_static_member_expression(&mut self, it: &StaticMemberExpression<'a>) {
        self.whole.insert(it.property.name.to_string());
        walk::walk_static_member_expression(self, it);
    }
    fn visit_template_literal(&mut self, it: &TemplateLiteral<'a>) {
        if it.expressions.is_empty() {
            if let Some(quasi) = it.quasis.first() {
                self.whole.insert(quasi.value.raw.to_string());
            }
        } else {
            self.dynamic += 1;
            if let Some(first) = it.quasis.first()
                && !first.value.raw.is_empty()
            {
                self.prefixes.insert(first.value.raw.to_string());
            }
        }
        walk::walk_template_literal(self, it);
    }
}

/// `_` and `-` alike, and nothing after a `|`.
fn normal(key: &str) -> String {
    key.split('|').next().unwrap_or(key).replace('_', "-")
}

fn walk_dir(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if path.is_dir() {
            if name != "node_modules" && !name.starts_with('.')
            {
                walk_dir(&path, out);
            }
        } else {
            out.push(path);
        }
    }
}

/// Every JSON string, keys included: a role named as an object key counts.
fn json_strings(value: &serde_json::Value, out: &mut BTreeSet<String>) {
    match value {
        serde_json::Value::String(s) => {
            out.insert(s.clone());
        }
        serde_json::Value::Array(items) => items.iter().for_each(|v| json_strings(v, out)),
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                out.insert(k.clone());
                json_strings(v, out);
            }
        }
        _ => {}
    }
}

fn read_table(app: &Path) -> Result<serde_json::Map<String, serde_json::Value>> {
    let path = app.join("i18n.json");
    let text = std::fs::read_to_string(&path).map_err(|e| anyhow!("{}: {e}", path.display()))?;
    match serde_json::from_str(&text)? {
        serde_json::Value::Object(map) => Ok(map),
        _ => Err(anyhow!("{} is not an object of keys", path.display())),
    }
}

pub fn check(app: &Path, also: &[PathBuf]) -> Result<Report> {
    let table = read_table(app)?;
    let mut files = Vec::new();
    walk_dir(app, &mut files);
    files.extend(also.iter().cloned());

    let mut strings = Strings::default();
    let mut read = 0;
    for file in &files {
        let name = file.to_string_lossy();
        let Ok(text) = std::fs::read_to_string(file) else {
            continue;
        };
        if name.ends_with(".json") {
            if file.file_name().is_some_and(|n| n == "i18n.json") && file.starts_with(app) {
                continue;
            }
            if let Ok(value) = serde_json::from_str(&text) {
                json_strings(&value, &mut strings.whole);
                read += 1;
            }
            continue;
        }
        let source_type = if name.ends_with(".html") {
            // The scripts in a page, parsed as one module each.
            for script in text.split("<script").skip(1) {
                let body = script.split_once('>').map(|(_, b)| b).unwrap_or("");
                let body = body.split("</script>").next().unwrap_or("");
                let allocator = Allocator::default();
                let parsed = Parser::new(&allocator, body, SourceType::mjs()).parse();
                strings.visit_program(&parsed.program);
            }
            read += 1;
            continue;
        } else if let Ok(kind) = SourceType::from_path(file.as_path()) {
            kind
        } else {
            continue;
        };
        let allocator = Allocator::default();
        let parsed = Parser::new(&allocator, &text, source_type).parse();
        strings.visit_program(&parsed.program);
        read += 1;
    }

    let mentioned: BTreeSet<String> = strings.whole.iter().map(|s| normal(s)).collect();
    let prefixes: Vec<String> = strings
        .prefixes
        .iter()
        .map(|p| p.replace('_', "-"))
        .collect();
    let unused = table
        .keys()
        .filter(|key| *key != "locales")
        .filter(|key| {
            let key = normal(key);
            !mentioned.contains(&key) && !prefixes.iter().any(|p| key.starts_with(p.as_str()))
        })
        .cloned()
        .collect();
    Ok(Report {
        unused,
        total: table.len().saturating_sub(1),
        dynamic: strings.dynamic,
        files: read,
    })
}

/// A JSON object's entries in the order the file has them.
///
/// `serde_json`'s own map sorts its keys, and a pruned table rewritten in
/// alphabetical order would be a diff of every line in it.
struct Ordered(Vec<(String, Box<serde_json::value::RawValue>)>);

impl<'de> serde::Deserialize<'de> for Ordered {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Entries;
        impl<'de> serde::de::Visitor<'de> for Entries {
            type Value = Ordered;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object of keys")
            }
            fn visit_map<M: serde::de::MapAccess<'de>>(
                self,
                mut map: M,
            ) -> Result<Ordered, M::Error> {
                let mut out = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    out.push(entry);
                }
                Ok(Ordered(out))
            }
        }
        deserializer.deserialize_map(Entries)
    }
}

/// Take keys out of the table, keeping the rest in their order.
pub fn prune(app: &Path, keys: &[String]) -> Result<()> {
    let path = app.join("i18n.json");
    let Ordered(entries) = serde_json::from_str(&std::fs::read_to_string(&path)?)?;
    let gone: BTreeSet<&String> = keys.iter().collect();
    let mut out = String::from("{\n");
    let kept: Vec<_> = entries.iter().filter(|(k, _)| !gone.contains(k)).collect();
    for (i, (key, value)) in kept.iter().enumerate() {
        // As written: a value's own formatting and key order are kept.
        let value = value.get();
        let comma = if i + 1 < kept.len() { "," } else { "" };
        out.push_str(&format!(
            "  {}: {value}{comma}\n",
            serde_json::to_string(key)?
        ));
    }
    out.push_str("}\n");
    std::fs::write(path, out)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_used_when_something_names_it() {
        let dir = std::env::temp_dir().join(format!("sluurp-i18n-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("i18n.json"),
            r#"{"locales":["en"],"users":{"en":"users"},"family-name":{"en":"x"},
                "role.pupil":{"en":"x"},"teacher":{"en":"x"},"stale":{"en":"x"},"vendored":{"en":"x"}}"#,
        )
        .unwrap();
        std::fs::write(
            dir.join("page.tsx"),
            r#"const a = t("users|title"); const f = "family_name";
               const r = t(`role.${who}`); const n: number = 1; const el = <p>{n}</p>;"#,
        )
        .unwrap();
        let data = dir.join("schema.json");
        std::fs::write(&data, r#"{"roles": ["teacher"]}"#).unwrap();

        // The schema is outside the app in real life; here it is passed
        // explicitly too, which must not count it twice or break anything.
        let report = check(&dir, &[data]).unwrap();
        assert_eq!(
            report.unused,
            vec!["stale".to_string(), "vendored".to_string()]
        );
        assert_eq!(report.dynamic, 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
