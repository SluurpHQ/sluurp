//! Tailwind's theme (`theme.ts`): the `--*` variables in the order they were declared, with their options.

use std::cell::Cell;

use indexmap::IndexMap;

use super::utils::{escape, unescape};
use crate::css::Node;

pub const NONE: u32 = 0;
pub const INLINE: u32 = 1 << 0;
pub const REFERENCE: u32 = 1 << 1;
pub const DEFAULT: u32 = 1 << 2;
pub const STATIC: u32 = 1 << 3;
pub const USED: u32 = 1 << 4;

pub struct ThemeValue {
    pub value: String,
    pub options: Cell<u32>,
    /// The declaration it came from, for source maps.
    pub src: Option<crate::css::Loc>,
}

#[derive(Default)]
pub struct Theme {
    pub prefix: Option<String>,
    pub values: IndexMap<String, ThemeValue>,
    pub keyframes: Vec<Node>,
}

const IGNORED: &[(&str, &[&str])] = &[
    ("--font", &["--font-weight", "--font-size"]),
    ("--inset", &["--inset-shadow", "--inset-ring"]),
    (
        "--text",
        &[
            "--text-color",
            "--text-decoration-color",
            "--text-decoration-thickness",
            "--text-indent",
            "--text-shadow",
            "--text-underline-offset",
        ],
    ),
    (
        "--grid-column",
        &["--grid-column-start", "--grid-column-end"],
    ),
    ("--grid-row", &["--grid-row-start", "--grid-row-end"]),
];

fn ignored_for(namespace: &str) -> &'static [&'static str] {
    IGNORED
        .iter()
        .find(|(n, _)| *n == namespace)
        .map(|(_, v)| *v)
        .unwrap_or(&[])
}

fn is_ignored_theme_key(key: &str, namespace: &str) -> bool {
    ignored_for(namespace)
        .iter()
        .any(|i| key == *i || key.starts_with(&format!("{i}-")))
}

impl Theme {
    pub fn add(
        &mut self,
        key: &str,
        value: &str,
        options: u32,
        src: Option<crate::css::Loc>,
    ) -> Result<(), String> {
        if let Some(namespace) = key.strip_suffix("-*") {
            if value != "initial" {
                return Err(format!(
                    "Invalid theme value `{value}` for namespace `{key}`"
                ));
            }
            if key == "--*" {
                self.values.clear();
            } else {
                self.clear_namespace(namespace, NONE);
            }
        }
        if options & DEFAULT != 0
            && let Some(existing) = self.values.get(key)
            && existing.options.get() & DEFAULT == 0
        {
            return Ok(());
        }
        if value == "initial" {
            self.values.shift_remove(key);
        } else {
            match self.values.get_mut(key) {
                Some(v) => {
                    v.value = value.to_string();
                    v.options.set(options);
                    v.src = src;
                }
                None => {
                    self.values.insert(
                        key.to_string(),
                        ThemeValue {
                            value: value.to_string(),
                            options: Cell::new(options),
                            src,
                        },
                    );
                }
            }
        }
        Ok(())
    }

    pub fn keys_in_namespaces(&self, keys: &[&str]) -> Vec<String> {
        let mut out = Vec::new();
        for ns in keys {
            let prefix = format!("{ns}-");
            for key in self.values.keys() {
                if !key.starts_with(&prefix) || key[2..].contains("--") {
                    continue;
                }
                if is_ignored_theme_key(key, ns) {
                    continue;
                }
                out.push(key[prefix.len()..].to_string());
            }
        }
        out
    }

    pub fn get(&self, keys: &[&str]) -> Option<String> {
        for k in keys {
            if let Some(v) = self.values.get(*k) {
                return Some(v.value.clone());
            }
        }
        None
    }

    pub fn has_default(&self, key: &str) -> bool {
        self.get_options(key) & DEFAULT == DEFAULT
    }

    pub fn get_options(&self, key: &str) -> u32 {
        let key = unescape(&self.unprefix_key(key));
        self.values
            .get(&key)
            .map(|v| v.options.get())
            .unwrap_or(NONE)
    }

    pub fn entries(&self) -> Vec<(String, &ThemeValue)> {
        self.values
            .iter()
            .map(|(k, v)| (self.prefix_key(k), v))
            .collect()
    }

    pub fn prefix_key(&self, key: &str) -> String {
        match &self.prefix {
            Some(p) => format!("--{p}-{}", &key[2..]),
            None => key.to_string(),
        }
    }

    fn unprefix_key(&self, key: &str) -> String {
        match &self.prefix {
            Some(p) => format!("--{}", key.get(3 + p.len()..).unwrap_or("")),
            None => key.to_string(),
        }
    }

    pub fn clear_namespace(&mut self, namespace: &str, clear_options: u32) {
        let ignored = ignored_for(namespace);
        let keys: Vec<String> = self.values.keys().cloned().collect();
        'outer: for key in keys {
            if key.starts_with(namespace) {
                if clear_options != NONE {
                    let options = self.get_options(&key);
                    if options & clear_options != clear_options {
                        continue;
                    }
                }
                for i in ignored {
                    if key.starts_with(i) {
                        continue 'outer;
                    }
                }
                self.values.shift_remove(&key);
            }
        }
    }

    fn resolve_key(&self, candidate_value: Option<&str>, keys: &[&str]) -> Option<String> {
        for ns in keys {
            let mut key = match candidate_value {
                Some(v) => format!("{ns}-{v}"),
                None => ns.to_string(),
            };
            if !self.values.contains_key(&key) {
                match candidate_value {
                    Some(v) if v.contains('.') => {
                        key = format!("{ns}-{}", v.replace('.', "_"));
                        if !self.values.contains_key(&key) {
                            continue;
                        }
                    }
                    _ => continue,
                }
            }
            if is_ignored_theme_key(&key, ns) {
                continue;
            }
            return Some(key);
        }
        None
    }

    fn var(&self, key: &str) -> Option<String> {
        let value = self.values.get(key)?;
        let fallback = if value.options.get() & REFERENCE != 0 {
            Some(value.value.clone())
        } else {
            None
        };
        Some(format!(
            "var({}{})",
            escape(&self.prefix_key(key)),
            fallback.map(|f| format!(", {f}")).unwrap_or_default()
        ))
    }

    pub fn mark_used_variable(&self, key: &str) -> bool {
        let key = unescape(&self.unprefix_key(key));
        let Some(value) = self.values.get(&key) else {
            return false;
        };
        let used = value.options.get() & USED != 0;
        value.options.set(value.options.get() | USED);
        !used
    }

    pub fn resolve(
        &self,
        candidate_value: Option<&str>,
        keys: &[&str],
        options: u32,
    ) -> Option<String> {
        let key = self.resolve_key(candidate_value, keys)?;
        let value = &self.values[&key];
        if (options | value.options.get()) & INLINE != 0 {
            return Some(value.value.clone());
        }
        self.var(&key)
    }

    pub fn resolve_value(&self, candidate_value: Option<&str>, keys: &[&str]) -> Option<String> {
        let key = self.resolve_key(candidate_value, keys)?;
        Some(self.values[&key].value.clone())
    }

    pub fn resolve_with(
        &self,
        candidate_value: &str,
        keys: &[&str],
        nested: &[&str],
    ) -> Option<(String, Vec<(String, String)>)> {
        let key = self.resolve_key(Some(candidate_value), keys)?;
        let mut extra = Vec::new();
        for name in nested {
            let nested_key = format!("{key}{name}");
            let Some(v) = self.values.get(&nested_key) else {
                continue;
            };
            if v.options.get() & INLINE != 0 {
                extra.push((name.to_string(), v.value.clone()));
            } else {
                extra.push((name.to_string(), self.var(&nested_key).unwrap()));
            }
        }
        let value = &self.values[&key];
        if value.options.get() & INLINE != 0 {
            return Some((value.value.clone(), extra));
        }
        Some((self.var(&key).unwrap(), extra))
    }

    /// Returns a namespace's values, with `None` for the bare namespace.
    pub fn namespace(&self, namespace: &str) -> IndexMap<Option<String>, String> {
        let mut values = IndexMap::new();
        let prefix = format!("{namespace}-");
        for (key, v) in &self.values {
            if key == namespace {
                values.insert(None, v.value.clone());
            } else if key.starts_with(&format!("{prefix}-")) {
                values.insert(Some(key[namespace.len()..].to_string()), v.value.clone());
            } else if key.starts_with(&prefix) {
                values.insert(Some(key[prefix.len()..].to_string()), v.value.clone());
            }
        }
        values
    }

    pub fn add_keyframes(&mut self, node: Node) {
        self.keyframes.push(node);
    }
}
