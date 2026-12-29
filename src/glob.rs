//! `import.meta.glob`, as Vite has it: every file of the app matching a
//! pattern, as an object of modules keyed by path.
//!
//! ```ts
//! const lazy = import.meta.glob("./widgets/*.tsx");          // { "./widgets/a.tsx": () => import(…) }
//! const now = import.meta.glob("./widgets/*.tsx", { eager: true });       // { "./widgets/a.tsx": module }
//! const one = import.meta.glob("./i18n/*.json", { eager: true, import: "default" });
//! ```
//!
//! Expanded as a module is served, since there is no build: the call is
//! replaced by the object, on its own line, so every line below keeps its
//! number; an eager glob's imports go at the end, where an `import` is as
//! good as at the top. Patterns take `*`, `**`, `?` and `{a,b}`, relative to
//! the module or from the served root (`/…`); one starting `!` leaves out
//! what it matches. The module never lists itself.
//!
//! In development the module tells the page its patterns, so a file added
//! or deleted that one matches swaps the module in again (see `hot`).

use oxc::allocator::Allocator;
use oxc::ast::ast::{Argument, CallExpression, Expression, ObjectPropertyKind, PropertyKey};
use oxc::ast_visit::{Visit, walk};
use oxc::parser::Parser;
use oxc::span::SourceType;
use std::path::Path;

struct Call {
    start: usize,
    end: usize,
    patterns: Vec<String>,
    eager: bool,
    import: Option<String>,
    query: Option<String>,
}

#[derive(Default)]
struct Found {
    calls: Vec<Call>,
}

fn string(e: &Expression) -> Option<String> {
    match e {
        Expression::StringLiteral(s) => Some(s.value.to_string()),
        Expression::TemplateLiteral(t) if t.expressions.is_empty() => t
            .quasis
            .first()
            .and_then(|q| q.value.cooked.as_ref())
            .map(|c| c.to_string()),
        _ => None,
    }
}

impl<'a> Visit<'a> for Found {
    fn visit_call_expression(&mut self, it: &CallExpression<'a>) {
        if let Expression::StaticMemberExpression(m) = &it.callee
            && m.property.name == "glob"
            && matches!(&m.object, Expression::ImportMeta(_))
        {
            let patterns: Option<Vec<String>> = match it.arguments.first() {
                Some(Argument::ArrayExpression(a)) => a
                    .elements
                    .iter()
                    .map(|e| e.as_expression().and_then(string))
                    .collect(),
                Some(a) => a.as_expression().and_then(string).map(|s| vec![s]),
                None => None,
            };
            let mut eager = false;
            let mut import = None;
            let mut query = None;
            if let Some(Argument::ObjectExpression(o)) = it.arguments.get(1) {
                for p in &o.properties {
                    let ObjectPropertyKind::ObjectProperty(p) = p else {
                        continue;
                    };
                    let PropertyKey::StaticIdentifier(k) = &p.key else {
                        continue;
                    };
                    match k.name.as_str() {
                        "eager" => {
                            eager = matches!(&p.value, Expression::BooleanLiteral(b) if b.value)
                        }
                        "import" => import = string(&p.value),
                        "query" => query = string(&p.value),
                        _ => {}
                    }
                }
            }
            if let Some(patterns) = patterns {
                self.calls.push(Call {
                    start: it.span.start as usize,
                    end: it.span.end as usize,
                    patterns,
                    eager,
                    import,
                    query,
                });
                return;
            }
        }
        walk::walk_call_expression(self, it);
    }
}

/// A pattern as a regular expression over paths from the served root, each
/// starting `/`.
pub fn regex_of(pattern: &str) -> String {
    let mut out = String::from("^");
    let chars: Vec<char> = pattern.chars().collect();
    let mut i = 0;
    let mut braces = 0;
    while i < chars.len() {
        let c = chars[i];
        match c {
            '*' if chars.get(i + 1) == Some(&'*') => {
                // `**/` is any number of folders, none included.
                if chars.get(i + 2) == Some(&'/') {
                    out.push_str("(?:[^/]+/)*");
                    i += 3;
                } else {
                    out.push_str(".*");
                    i += 2;
                }
                continue;
            }
            '*' => out.push_str("[^/]*"),
            '?' => out.push_str("[^/]"),
            '{' => {
                braces += 1;
                out.push_str("(?:");
            }
            '}' if braces > 0 => {
                braces -= 1;
                out.push(')');
            }
            ',' if braces > 0 => out.push('|'),
            c if "\\.+()|[]^$".contains(c) => {
                out.push('\\');
                out.push(c);
            }
            c => out.push(c),
        }
        i += 1;
    }
    out.push('$');
    out
}

/// `pattern` as imported by the module at `at`, from the served root.
fn absolute(at: &str, pattern: &str) -> String {
    if pattern.starts_with('/') {
        return pattern.to_string();
    }
    let mut parts: Vec<&str> = at.split('/').filter(|s| !s.is_empty()).collect();
    parts.pop();
    for part in pattern.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p),
        }
    }
    format!("/{}", parts.join("/"))
}

/// A path from the root as the module at `at` names it: `./x`, `../x`.
fn relative(at: &str, path: &str) -> String {
    let from: Vec<&str> = at.split('/').filter(|s| !s.is_empty()).collect();
    let from = &from[..from.len().saturating_sub(1)];
    let to: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let up = from.len() - common;
    let rest = to[common..].join("/");
    if up == 0 {
        format!("./{rest}")
    } else {
        format!("{}{rest}", "../".repeat(up))
    }
}

/// Every file under `root`, as paths from it — skipping hidden folders and
/// `node_modules`, and no deeper than the pattern's fixed start requires.
fn files(root: &Path, start: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack = vec![root.join(start.trim_start_matches('/'))];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name == "node_modules" {
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if let Ok(rel) = path.strip_prefix(root) {
                out.push(format!("/{}", rel.to_string_lossy().replace('\\', "/")));
            }
        }
        if out.len() > 5000 {
            break;
        }
    }
    out.sort();
    out
}

/// The folder a pattern's matches are all under: what comes before its first wildcard.
fn fixed_start(pattern: &str) -> String {
    let cut = pattern.find(['*', '?', '{']).unwrap_or(pattern.len());
    pattern[..cut]
        .rsplit_once('/')
        .map(|(d, _)| d.to_string())
        .unwrap_or_default()
}

/// Expand every `import.meta.glob(…)` in a served module; `at` is its path
/// from the root, `root` the folder served. The module as it was when it
/// has none.
pub fn expand(js: &str, root: &Path, at: &str) -> String {
    if !js.contains("import.meta.glob") {
        return js.to_string();
    }
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, js, SourceType::mjs()).parse();
    if !parsed.diagnostics.is_empty() {
        return js.to_string();
    }
    let mut found = Found::default();
    found.visit_program(&parsed.program);
    if found.calls.is_empty() {
        return js.to_string();
    }

    let mut hoisted = String::new();
    let mut edits: Vec<(usize, usize, String)> = Vec::new();
    for (n, call) in found.calls.iter().enumerate() {
        let (keep, drop): (Vec<&String>, Vec<&String>) =
            call.patterns.iter().partition(|p| !p.starts_with('!'));
        let keep: Vec<String> = keep.iter().map(|p| absolute(at, p)).collect();
        let drop: Vec<regex::Regex> = drop
            .iter()
            .filter_map(|p| regex::Regex::new(&regex_of(&absolute(at, &p[1..]))).ok())
            .collect();
        let mut matched: Vec<String> = Vec::new();
        for pattern in &keep {
            let source = regex_of(pattern);
            let Ok(re) = regex::Regex::new(&source) else {
                continue;
            };
            for file in files(root, &fixed_start(pattern)) {
                if file != at
                    && re.is_match(&file)
                    && !drop.iter().any(|d| d.is_match(&file))
                    && !matched.contains(&file)
                {
                    matched.push(file);
                }
            }
        }
        matched.sort();
        let entries: Vec<String> = matched
            .iter()
            .enumerate()
            .map(|(i, file)| {
                // Keyed as written: relative when the pattern was.
                let key = if call.patterns.iter().any(|p| p.starts_with('/')) {
                    file.clone()
                } else {
                    relative(at, file)
                };
                // `query: "?raw"`: each file as its text, keyed as it is named.
                let from = format!("{key}{}", call.query.as_deref().unwrap_or(""));
                let spec = serde_json::to_string(&from).unwrap_or_default();
                let named = serde_json::to_string(&key).unwrap_or_default();
                let value = if call.eager {
                    let local = format!("__sluurp_glob_{n}_{i}");
                    match &call.import {
                        Some(name) if name == "default" => {
                            hoisted.push_str(&format!("import {local} from {spec};"))
                        }
                        Some(name) => hoisted
                            .push_str(&format!("import {{ {name} as {local} }} from {spec};")),
                        None => hoisted.push_str(&format!("import * as {local} from {spec};")),
                    }
                    local
                } else {
                    match &call.import {
                        Some(name) => format!(
                            "() => import({spec}).then((m) => m[{}])",
                            serde_json::to_string(name).unwrap_or_default()
                        ),
                        None => format!("() => import({spec})"),
                    }
                };
                format!("{named}: {value}")
            })
            .collect();
        edits.push((
            call.start,
            call.end,
            format!("Object.freeze({{ {} }})", entries.join(", ")),
        ));
    }

    let mut out = js.to_string();
    for (start, end, text) in edits.into_iter().rev() {
        out.replace_range(start..end, &text);
    }
    // At the end, before the source map, which stays the last line.
    let tail = format!("\n{hoisted}\n");
    match out.rfind("\n//# sourceMappingURL=") {
        Some(at) => out.insert_str(at, &tail),
        None => out.push_str(&tail),
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app() -> std::path::PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(
            format!("sluurp-glob-{nanos}-{:?}", std::thread::current().id())
                .replace(['(', ')'], ""),
        );
        for f in [
            "widgets/a.tsx",
            "widgets/b.tsx",
            "widgets/deep/c.tsx",
            "widgets/skip.ts",
            "main.ts",
        ] {
            let p = dir.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, "export default 1;").unwrap();
        }
        dir
    }

    #[test]
    fn patterns_match_as_vites_do() {
        let re = |p: &str| regex::Regex::new(&regex_of(p)).unwrap();
        assert!(re("/w/*.tsx").is_match("/w/a.tsx"));
        assert!(!re("/w/*.tsx").is_match("/w/d/a.tsx"));
        assert!(re("/w/**/*.tsx").is_match("/w/a.tsx"));
        assert!(re("/w/**/*.tsx").is_match("/w/d/e/a.tsx"));
        assert!(re("/w/*.{ts,tsx}").is_match("/w/a.ts"));
        assert_eq!(relative("/a/b/main.ts", "/a/c/x.ts"), "../c/x.ts");
        assert_eq!(absolute("/a/main.ts", "./w/*.ts"), "/a/w/*.ts");
    }

    #[test]
    fn a_lazy_glob_is_an_object_of_imports_on_the_same_line() {
        let dir = app();
        let js = "const all = import.meta.glob(\"./widgets/*.tsx\");\nconst after = 1;\n";
        let out = expand(js, &dir, "/main.ts");
        assert!(out.starts_with("const all = Object.freeze({ \"./widgets/a.tsx\": () => import(\"./widgets/a.tsx\"), \"./widgets/b.tsx\": () => import(\"./widgets/b.tsx\") });\nconst after"), "{out}");
        assert!(
            !out.contains("__sluurp_hmr"),
            "{out}"
        );
    }

    #[test]
    fn an_eager_glob_imports_at_the_end_and_can_take_one_export() {
        let dir = app();
        let js = "const all = import.meta.glob([\"./widgets/**/*.tsx\", \"!./widgets/b.tsx\"], { eager: true, import: \"default\" });\n";
        let out = expand(js, &dir, "/main.ts");
        assert!(out.contains("{ \"./widgets/a.tsx\": __sluurp_glob_0_0, \"./widgets/deep/c.tsx\": __sluurp_glob_0_1 }"), "{out}");
        assert!(
            out.contains("import __sluurp_glob_0_0 from \"./widgets/a.tsx\";"),
            "{out}"
        );
        assert!(!out.contains("b.tsx\""), "{out}");
    }

    #[test]
    fn a_glob_can_ask_for_text() {
        let dir = app();
        let out = expand(
            "const t = import.meta.glob(\"./widgets/*.ts\", { query: \"?raw\", import: \"default\", eager: true });\n",
            &dir,
            "/main.ts",
        );
        assert!(
            out.contains("{ \"./widgets/skip.ts\": __sluurp_glob_0_0 }"),
            "{out}"
        );
        assert!(
            out.contains("import __sluurp_glob_0_0 from \"./widgets/skip.ts?raw\";"),
            "{out}"
        );
    }

    #[test]
    fn nothing_to_expand_is_nothing_done() {
        assert_eq!(
            expand("const x = 1;\n", Path::new("."), "/a.ts"),
            "const x = 1;\n"
        );
    }
}
