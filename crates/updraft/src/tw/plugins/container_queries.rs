//! `@tailwindcss/container-queries` 0.1.1.

use std::cmp::Ordering;
use std::sync::LazyLock;

use regex::Regex;

use super::{call, o, plugin as make, s};
use crate::tw::js::{J, arg, native};
use crate::tw::utils::js_parse_float;

static NUMERIC: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d+\.\d+|\d+|\.\d+)\D+").unwrap());

/// Compares labels as `localeCompare(…, 'en', { numeric: true })` does: digit runs by value, letters case-insensitively
/// first.
fn locale_compare(a: &str, z: &str) -> Ordering {
    fn parts(s: &str) -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = Vec::new();
        for c in s.chars() {
            let d = c.is_ascii_digit();
            match out.last_mut() {
                Some((pd, p)) if *pd == d => p.push(c),
                _ => out.push((d, c.to_string())),
            }
        }
        out
    }
    let (pa, pz) = (parts(a), parts(z));
    for (x, y) in pa.iter().zip(&pz) {
        let ord = match (x.0, y.0) {
            (true, true) => {
                x.1.parse::<f64>()
                    .unwrap_or(0.0)
                    .partial_cmp(&y.1.parse::<f64>().unwrap_or(0.0))
                    .unwrap_or(Ordering::Equal)
            }
            _ => x.1.to_lowercase().cmp(&y.1.to_lowercase()),
        };
        if ord != Ordering::Equal {
            return ord;
        }
    }
    pa.len().cmp(&pz.len()).then_with(|| z.cmp(a))
}

pub fn plugin() -> J {
    let containers = o(vec![
        ("xs", s("20rem")),
        ("sm", s("24rem")),
        ("md", s("28rem")),
        ("lg", s("32rem")),
        ("xl", s("36rem")),
        ("2xl", s("42rem")),
        ("3xl", s("48rem")),
        ("4xl", s("56rem")),
        ("5xl", s("64rem")),
        ("6xl", s("72rem")),
        ("7xl", s("80rem")),
    ]);
    make(
        |api| {
            let values = call(api, "theme", &[s("containers")])?;
            let values = if values.is_nullish() {
                o(vec![])
            } else {
                values
            };
            let container = native(|_, args| {
                Ok(o(vec![
                    ("container-type", arg(args, 0)),
                    ("container-name", arg(args, 1).get("modifier")),
                ]))
            });
            call(
                api,
                "matchUtilities",
                &[
                    o(vec![("@container", container)]),
                    o(vec![
                        (
                            "values",
                            o(vec![("DEFAULT", s("inline-size")), ("normal", s("normal"))]),
                        ),
                        ("modifiers", s("any")),
                    ]),
                ],
            )?;
            let variant = native(|_, args| {
                let value = match arg(args, 0) {
                    J::Undefined => String::new(),
                    v => v.to_js_string(),
                };
                let modifier = arg(args, 1).get("modifier");
                if !NUMERIC.is_match(&value) {
                    return Ok(J::Arr(Vec::new()));
                }
                let m = if modifier.is_nullish() {
                    String::new()
                } else {
                    modifier.to_js_string()
                };
                Ok(J::Str(format!("@container {m} (min-width: {value})")))
            });
            let sort = native(|_, args| {
                let (av, zv) = (arg(args, 0), arg(args, 1));
                let a = js_parse_float(&av.get("value").to_js_string());
                let z = js_parse_float(&zv.get("value").to_js_string());
                if a - z != 0.0 {
                    return Ok(J::Num(a - z));
                }
                let label = |v: &J| {
                    let m = v.get("modifier");
                    if m.is_nullish() {
                        String::new()
                    } else {
                        m.to_js_string()
                    }
                };
                let (al, zl) = (label(&av), label(&zv));
                if al.is_empty() && !zl.is_empty() {
                    return Ok(J::Num(1.0));
                }
                if !al.is_empty() && zl.is_empty() {
                    return Ok(J::Num(-1.0));
                }
                Ok(J::Num(match locale_compare(&al, &zl) {
                    Ordering::Less => -1.0,
                    Ordering::Equal => 0.0,
                    Ordering::Greater => 1.0,
                }))
            });
            call(
                api,
                "matchVariant",
                &[s("@"), variant, o(vec![("values", values), ("sort", sort)])],
            )?;
            Ok(())
        },
        o(vec![("theme", o(vec![("containers", containers)]))]),
    )
}
