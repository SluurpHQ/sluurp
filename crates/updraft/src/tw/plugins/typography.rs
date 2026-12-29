//! `@tailwindcss/typography` 0.5.19.

use super::typography_styles::styles;
use super::{call, o, s, with_options};
use crate::tw::js::{J, JObj};
use crate::tw::utils::segment;

/// Returns the pseudo-elements at the end of a selector: each name, and its text with arguments.
fn trailing_pseudos(sel: &str) -> Vec<(String, std::ops::Range<usize>)> {
    // Pseudo-elements from the end, innermost last; stops at anything else.
    let mut out = Vec::new();
    let b = sel.as_bytes();
    let mut end = sel.len();
    loop {
        // Arguments: `(…)` balanced from the end.
        let mut name_end = end;
        if end > 0 && b[end - 1] == b')' {
            let mut depth = 0;
            let mut i = end;
            while i > 0 {
                i -= 1;
                match b[i] {
                    b')' => depth += 1,
                    b'(' => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
            }
            name_end = i;
        }
        let mut start = name_end;
        while start > 0
            && (b[start - 1].is_ascii_alphanumeric()
                || b[start - 1] == b'-'
                || b[start - 1] == b'_')
        {
            start -= 1;
        }
        if start == name_end || start < 2 || &sel[start - 2..start] != "::" {
            break;
        }
        let at = start - 2;
        out.push((sel[at..name_end].to_string(), at..end));
        end = at;
    }
    out
}

/// Moves out the pseudo-elements every selector ends with, as `commonTrailingPseudos` of utils.js does.
fn common_trailing_pseudos(selector: &str) -> (Option<String>, String) {
    let mut parts: Vec<String> = segment(selector, ',');
    let found: Vec<Vec<(String, std::ops::Range<usize>)>> =
        parts.iter().map(|p| trailing_pseudos(p)).collect();
    let columns = found.iter().map(|f| f.len()).max().unwrap_or(0);
    let mut removed: Vec<Vec<std::ops::Range<usize>>> = vec![Vec::new(); parts.len()];
    let mut trailing: Vec<String> = Vec::new();
    for j in 0..columns {
        let row: Vec<(usize, &(String, std::ops::Range<usize>))> = found
            .iter()
            .enumerate()
            .filter_map(|(i, f)| f.get(j).map(|p| (i, p)))
            .collect();
        let first = &row[0].1.0;
        if row.iter().any(|(_, p)| p.0 != *first) {
            break;
        }
        for (i, p) in &row {
            removed[*i].push(p.1.clone());
        }
        let (i, p) = row[0];
        trailing.insert(0, parts[i][p.1.clone()].to_string());
    }
    if trailing.is_empty() {
        return (None, selector.to_string());
    }
    for (part, ranges) in parts.iter_mut().zip(&removed) {
        for r in ranges {
            part.replace_range(r.clone(), "");
        }
    }
    (Some(trailing.concat()), parts.join(","))
}

fn in_where(selector: &str, class_name: &str, modifier: &str) -> String {
    let not = format!("not-{class_name}");
    let prefix = if selector.starts_with('>') {
        if modifier == "DEFAULT" {
            format!(".{class_name} ")
        } else {
            format!(".{class_name}-{modifier} ")
        }
    } else {
        String::new()
    };
    let (trailing, rebuilt) = common_trailing_pseudos(selector);
    match trailing {
        Some(t) => format!(
            ":where({prefix}{rebuilt}):not(:where([class~=\"{not}\"],[class~=\"{not}\"] *)){t}"
        ),
        None => format!(
            ":where({prefix}{selector}):not(:where([class~=\"{not}\"],[class~=\"{not}\"] *))"
        ),
    }
}

/// Merges `source` into `target`, as `merge` of utils.js does.
fn merge(target: &mut JObj, source: &J) {
    for (key, value) in source.entries() {
        match &value {
            J::Arr(items) => {
                let mut arr = match target.get(&key) {
                    Some(J::Arr(a)) => a.clone(),
                    Some(v) if v.truthy() => Vec::new(),
                    _ => Vec::new(),
                };
                for (i, item) in items.iter().enumerate() {
                    while arr.len() <= i {
                        arr.push(J::Undefined);
                    }
                    if let (J::Obj(_), J::Obj(t)) = (item, &arr[i]) {
                        let mut t = t.clone();
                        merge(&mut t, item);
                        arr[i] = J::Obj(t);
                    } else {
                        arr[i] = item.clone();
                    }
                }
                target.set(&key, J::Arr(arr));
            }
            J::Obj(_) => {
                let mut t = match target.get(&key) {
                    Some(J::Obj(t)) => t.clone(),
                    _ => JObj::new(),
                };
                merge(&mut t, &value);
                target.set(&key, J::Obj(t));
            }
            _ => target.set(&key, value),
        }
    }
}

fn config_to_css(config: &J, target: &str, class_name: &str, modifier: &str) -> J {
    let mut merged = JObj::new();
    let css = config.get("css");
    let list = match css {
        J::Arr(a) => a,
        v if v.truthy() => vec![v],
        _ => vec![o(vec![])],
    };
    for c in &list {
        merge(&mut merged, c);
    }
    let mut out = JObj::new();
    for (k, v) in merged.entries() {
        let key = if target == "legacy" || matches!(v, J::Arr(_)) || !matches!(v, J::Obj(_)) {
            k
        } else {
            in_where(&k, class_name, modifier)
        };
        out.set(&key, v);
    }
    J::Obj(out)
}

fn handler(api: &J, options: &J) -> Result<(), String> {
    let class_name = match options.get("className") {
        J::Undefined => "prose".to_string(),
        v => v.to_js_string(),
    };
    let target = match options.get("target") {
        J::Undefined => "modern".to_string(),
        v => v.to_js_string(),
    };
    let modifiers = call(api, "theme", &[s("typography")])?;
    let groups: &[&[&str]] = &[
        &["headings", "h1", "h2", "h3", "h4", "h5", "h6", "th"],
        &["h1"],
        &["h2"],
        &["h3"],
        &["h4"],
        &["h5"],
        &["h6"],
        &["p"],
        &["a"],
        &["blockquote"],
        &["figure"],
        &["figcaption"],
        &["strong"],
        &["em"],
        &["kbd"],
        &["code"],
        &["pre"],
        &["ol"],
        &["ul"],
        &["li"],
        &["dl"],
        &["dt"],
        &["dd"],
        &["table"],
        &["thead"],
        &["tr"],
        &["th"],
        &["td"],
        &["img"],
        &["picture"],
        &["video"],
        &["hr"],
        &["lead", "[class~=\"lead\"]"],
    ];
    for g in groups {
        let name = g[0];
        let selectors: Vec<&str> = if g.len() == 1 {
            vec![name]
        } else {
            g[1..].to_vec()
        };
        let variant = if target == "legacy" {
            J::Arr(selectors.iter().map(|s| J::Str(format!("& {s}"))).collect())
        } else {
            J::Str(format!(
                "& :is({})",
                in_where(&selectors.join(", "), &class_name, "DEFAULT")
            ))
        };
        call(
            api,
            "addVariant",
            &[J::Str(format!("{class_name}-{name}")), variant],
        )?;
    }
    let components: Vec<J> = modifiers
        .keys()
        .into_iter()
        .map(|m| {
            let selector = if m == "DEFAULT" {
                format!(".{class_name}")
            } else {
                format!(".{class_name}-{m}")
            };
            J::Obj(JObj::new().with(
                &selector,
                config_to_css(&modifiers.get(&m), &target, &class_name, &m),
            ))
        })
        .collect();
    call(api, "addComponents", &[J::Arr(components)])?;
    Ok(())
}

pub fn plugin() -> J {
    with_options(handler, |_| {
        o(vec![("theme", o(vec![("typography", styles())]))])
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trailing_pseudo_elements_move_out() {
        assert_eq!(
            common_trailing_pseudos("ol > li::marker"),
            (Some("::marker".into()), "ol > li".into())
        );
        assert_eq!(
            common_trailing_pseudos("a::before, b"),
            (Some("::before".into()), "a, b".into())
        );
        assert_eq!(
            common_trailing_pseudos("a::before, b::after"),
            (None, "a::before, b::after".into())
        );
        assert_eq!(common_trailing_pseudos("p"), (None, "p".into()));
    }

    // The plugin's own tests (index.test.js), on the selectors it makes.
    const NOT: &str = ":not(:where([class~=\"not-prose\"],[class~=\"not-prose\"] *))";

    #[test]
    fn multiple_selectors_with_pseudo_elements() {
        assert_eq!(
            in_where("ol li::before, ul li::before", "prose", "DEFAULT"),
            format!(":where(ol li, ul li){NOT}::before")
        );
    }

    #[test]
    fn lifts_all_common_trailing_pseudo_elements() {
        assert_eq!(
            in_where(
                "ol li::marker::before, ul li::marker::before",
                "prose",
                "DEFAULT"
            ),
            format!(":where(ol li, ul li){NOT}::marker::before")
        );
    }

    #[test]
    fn leaves_differing_pseudo_elements() {
        assert_eq!(
            in_where("ol li::before, ul li::after", "prose", "DEFAULT"),
            format!(":where(ol li::before, ul li::after){NOT}")
        );
    }

    #[test]
    fn lifts_only_the_common_trailing_pseudo_elements() {
        assert_eq!(
            in_where(
                "ol li::scroll-thumb::before, ul li::scroll-track::before",
                "prose",
                "DEFAULT"
            ),
            format!(":where(ol li::scroll-thumb, ul li::scroll-track){NOT}::before")
        );
    }

    #[test]
    fn ignores_common_non_trailing_pseudo_elements() {
        assert_eq!(
            in_where(
                "ol li::before::scroll-thumb, ul li::before::scroll-track",
                "prose",
                "DEFAULT"
            ),
            format!(":where(ol li::before::scroll-thumb, ul li::before::scroll-track){NOT}")
        );
    }

    #[test]
    fn child_selectors_are_scoped_to_the_class() {
        assert_eq!(
            in_where("> :first-child", "prose", "lg"),
            format!(":where(.prose-lg > :first-child){NOT}")
        );
        assert_eq!(
            in_where("> :first-child", "prose", "DEFAULT"),
            format!(":where(.prose > :first-child){NOT}")
        );
    }
}
