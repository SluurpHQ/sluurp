//! CSS modules, as Vite has them: `import styles from "./card.module.css"`
//! gives an object of the file's class names, each renamed to one of its
//! own — `styles.title` is `"title_3fa9c1"` — and puts the stylesheet on the
//! page. Two components can both have a `.title` and neither restyles the
//! other.
//!
//! Answered as a module when a script imports the file; a `<link>` to it
//! still gets the stylesheet as written. `:global(.x)` leaves `x` as it is.
//! The names come from the file's path, so they stay the same as it is
//! edited: a hot reload swaps the rules and nothing that uses them changes.

use std::collections::BTreeMap;

/// A short name for a path: the same path, the same suffix, every time.
fn suffix(path: &str) -> String {
    // FNV-1a, stable across builds (the std hasher is not promised to be).
    let mut h: u32 = 0x811c9dc5;
    for b in path.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x01000193);
    }
    format!("{:06x}", h & 0xffffff)
}

/// The stylesheet with its classes renamed, and the names it renamed.
pub fn scope(css: &str, path: &str) -> (String, BTreeMap<String, String>) {
    let tail = suffix(path);
    let mut names = BTreeMap::new();
    let mut out = String::with_capacity(css.len() + 64);
    let mut buffer = String::new();
    let chars: Vec<char> = css.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        // Comments and strings pass through whole.
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            let end = (i + 2..chars.len().saturating_sub(1))
                .find(|&j| chars[j] == '*' && chars[j + 1] == '/')
                .map(|j| j + 2)
                .unwrap_or(chars.len());
            buffer.extend(&chars[i..end]);
            i = end;
            continue;
        }
        if c == '"' || c == '\'' {
            let mut j = i + 1;
            while j < chars.len() && chars[j] != c {
                if chars[j] == '\\' {
                    j += 1;
                }
                j += 1;
            }
            let end = (j + 1).min(chars.len());
            buffer.extend(&chars[i..end]);
            i = end;
            continue;
        }
        match c {
            // What comes before a `{` is a selector, or an at-rule's prelude.
            '{' => {
                let prelude = std::mem::take(&mut buffer);
                if prelude.trim_start().starts_with('@') {
                    out.push_str(&prelude);
                } else {
                    out.push_str(&rename(&prelude, &tail, &mut names));
                }
                out.push('{');
            }
            // What ends in `;` or `}` is a declaration: left alone.
            ';' | '}' => {
                out.push_str(&std::mem::take(&mut buffer));
                out.push(c);
            }
            _ => buffer.push(c),
        }
        i += 1;
    }
    out.push_str(&buffer);
    (out, names)
}

/// Every `.class` in a selector renamed, but inside `:global(…)`.
fn rename(selector: &str, tail: &str, names: &mut BTreeMap<String, String>) -> String {
    let mut out = String::with_capacity(selector.len() + 16);
    let chars: Vec<char> = selector.chars().collect();
    let mut i = 0;
    let mut global = 0usize;
    while i < chars.len() {
        if selector[chars[..i].iter().map(|c| c.len_utf8()).sum::<usize>()..]
            .starts_with(":global(")
        {
            global += 1;
            i += ":global(".len();
            continue;
        }
        let c = chars[i];
        // A comment before the selector stays as written.
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            let end = (i + 2..chars.len().saturating_sub(1))
                .find(|&j| chars[j] == '*' && chars[j + 1] == '/')
                .map(|j| j + 2)
                .unwrap_or(chars.len());
            out.extend(&chars[i..end]);
            i = end;
            continue;
        }
        if c == ')' && global > 0 {
            global -= 1;
            i += 1;
            continue;
        }
        if c == '.'
            && chars
                .get(i + 1)
                .is_some_and(|n| n.is_alphabetic() || *n == '_' || *n == '-')
        {
            let start = i + 1;
            let mut end = start;
            while end < chars.len()
                && (chars[end].is_alphanumeric() || chars[end] == '_' || chars[end] == '-')
            {
                end += 1;
            }
            let name: String = chars[start..end].iter().collect();
            out.push('.');
            if global > 0 {
                out.push_str(&name);
            } else {
                let scoped = format!("{name}_{tail}");
                out.push_str(&scoped);
                names.insert(name, scoped);
            }
            i = end;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

/// The module a script gets for `path`: the stylesheet put on the page
/// (replaced, when a new version of the module runs) and the names.
pub fn module(css: &str, path: &str) -> String {
    let (scoped, names) = scope(css, path);
    let css = serde_json::to_string(&scoped).unwrap_or_else(|_| "\"\"".into());
    let id = serde_json::to_string(path).unwrap_or_else(|_| "\"\"".into());
    let names = serde_json::to_string(&names).unwrap_or_else(|_| "{}".into());
    format!(
        "const id = {id};\n\
         let style = document.querySelector(`style[data-sluurp-css=\"${{CSS.escape(id)}}\"]`);\n\
         if (!style) {{ style = document.createElement(\"style\"); style.dataset.sluurpCss = id; document.head.append(style); }}\n\
         style.textContent = {css};\n\
         export default Object.freeze({names});\n"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classes_are_renamed_and_the_rest_left_alone() {
        let css = "/* .note */\n.card { color: #fff; margin: .5em; }\n.card > .title:hover, :global(.dark) .title { content: \".x\"; }\n@media (min-width: 40rem) { .card { padding: 1rem; } }\n";
        let (out, names) = scope(css, "/a.module.css");
        let t = suffix("/a.module.css");
        assert!(
            out.contains(&format!(".card_{t} {{ color: #fff; margin: .5em; }}")),
            "{out}"
        );
        assert!(
            out.contains(&format!(".card_{t} > .title_{t}:hover, .dark .title_{t}")),
            "{out}"
        );
        assert!(out.contains("content: \".x\""), "{out}");
        assert!(out.contains("/* .note */"), "{out}");
        assert!(
            out.contains(&format!("@media (min-width: 40rem) {{ .card_{t} {{")),
            "{out}"
        );
        assert_eq!(names.keys().collect::<Vec<_>>(), ["card", "title"]);
        assert_ne!(suffix("/a.module.css"), suffix("/b.module.css"));
    }
}
