//! What Sluurp itself says, in the reader's language.
//!
//! An app's words live in its own `i18n.json`; Sluurp's — an error from the
//! server, a line in the dashboard — live in `messages.json` beside this
//! file, the same shape: `{"key": {"en": "…", "fr": "…"}}`, `{name}` for
//! what is filled in. English is what a key falls back to.
//!
//! The language is the request's: `Accept-Language`, which the client sets
//! to the app's own locale rather than leaving it to the browser's, so a
//! parent reading the app in French is refused in French.

use serde_json::Value;
use std::collections::HashMap;
use std::sync::OnceLock;

pub const LOCALES: &[&str] = &["en", "fr", "ro", "de"];

type Table = HashMap<String, HashMap<String, String>>;

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        let raw: HashMap<String, Value> =
            serde_json::from_str(include_str!("messages.json")).unwrap_or_default();
        raw.into_iter()
            .filter_map(|(k, v)| {
                let Value::Object(m) = v else { return None };
                Some((
                    k,
                    m.into_iter()
                        .filter_map(|(l, s)| s.as_str().map(|s| (l, s.to_string())))
                        .collect(),
                ))
            })
            .collect()
    })
}

/// The first language of an `Accept-Language` Sluurp speaks; English if none.
pub fn lang_of(accept: Option<&str>) -> &'static str {
    accept
        .unwrap_or("")
        .split(',')
        .filter_map(|part| part.split(';').next())
        .map(|tag| {
            tag.trim()
                .split('-')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
        })
        .find_map(|tag| LOCALES.iter().find(|l| **l == tag).copied())
        .unwrap_or("en")
}

/// A message in `lang`, its `{names}` filled in.
pub fn tr(lang: &str, key: &str, vars: &[(&str, &str)]) -> String {
    let entry = table().get(key);
    let mut out = entry
        .and_then(|e| e.get(lang).or_else(|| e.get("en")))
        .cloned()
        .unwrap_or_else(|| key.to_string());
    for (name, value) in vars {
        out = out.replace(&format!("{{{name}}}"), value);
    }
    out
}

/// An amount of minor units as money: `12,50 €`, `£12.50`, `12,50 lei`.
pub fn money(lang: &str, currency: &str, cents: i64) -> String {
    let sign = if cents < 0 { "-" } else { "" };
    let (whole, part) = (cents.abs() / 100, cents.abs() % 100);
    let sep = if lang == "en" { '.' } else { ',' };
    let group = if lang == "en" { "," } else { "\u{202f}" };
    let digits = whole.to_string();
    let mut grouped = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            grouped.push_str(group);
        }
        grouped.push(c);
    }
    let n = format!("{sign}{grouped}{sep}{part:02}");
    match currency.to_ascii_uppercase().as_str() {
        "EUR" => format!("{n} €"),
        "GBP" => format!("£{n}"),
        "USD" => format!("${n}"),
        "RON" => format!("{n} lei"),
        other => format!("{n} {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_a_language_and_fills_a_message() {
        assert_eq!(lang_of(Some("fr-BE,fr;q=0.9,en;q=0.8")), "fr");
        assert_eq!(lang_of(Some("nl-BE, de;q=0.5")), "de");
        assert_eq!(lang_of(None), "en");
        assert_eq!(tr("fr", "security.password-changed.subject", &[("app", "Acme")]), "Votre mot de passe a été modifié — Acme");
        assert_eq!(tr("xx", "security.unknown", &[]), "unknown");
        assert_eq!(money("fr", "EUR", 123450), "1\u{202f}234,50 €");
        assert_eq!(money("en", "GBP", -1250), "£-12.50");
    }

    #[test]
    fn every_message_is_in_every_language() {
        for (key, entry) in table() {
            if key == "locales" {
                continue;
            }
            for l in LOCALES {
                assert!(entry.contains_key(*l), "{key} has no {l}");
            }
        }
    }
}
