//! JSON imports in server code.
//!
//! ```ts
//! import table from "../i18n.json" with { type: "json" };
//! ```
//!
//! The same line a page writes, and it means the same thing on the server:
//! the app's own file, parsed. A view and a page can then share a table —
//! translations, a list of subjects, a school's term dates — by importing
//! it, with nothing special handed to one side and not the other.
//!
//! # Inlined, not loaded
//!
//! Server code runs as one module in a fresh QuickJS context per call, with
//! no module loader and no file system, which is most of why it is safe to
//! run. Rather than give it either, the import is resolved when the file is
//! read, the way the file itself was: the statement is replaced by
//! `const table = {...};` holding the JSON. The module that runs has no
//! import left in it to resolve.
//!
//! Only a default import of a relative `.json` path is linked. That is the
//! whole of what a JSON module exports, and a relative path is the only kind
//! that names one of the app's own files. Anything else is left as written,
//! and QuickJS says clearly that it cannot load it.

use oxc::allocator::Allocator;
use oxc::ast::ast::{ImportDeclarationSpecifier, Statement};
use oxc::parser::Parser;
use oxc::span::SourceType;
use std::collections::HashMap;

/// How a module is parsed, by its name: as written, TypeScript and JSX included (server code is no longer compiled
/// before it is read here). A name with no extension of code is TypeScript.
fn source_type(path: &str) -> SourceType {
    SourceType::from_path(path).ok().filter(|_| crate::transpile::is_typescript(path) || crate::transpile::is_javascript(path)).unwrap_or_else(SourceType::ts)
}

/// One `import name from "./x.json"`, by where the statement sits.
struct JsonImport {
    start: usize,
    end: usize,
    local: String,
    path: String,
}

/// The JSON imports in a module, with their paths resolved against `from`.
fn json_imports(source: &str, from: &str) -> Vec<JsonImport> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, source_type(from)).parse();
    let mut found = Vec::new();
    for statement in &parsed.program.body {
        let Statement::ImportDeclaration(import) = statement else {
            continue;
        };
        let specifier = import.source.value.as_str();
        if !specifier.ends_with(".json")
            || !(specifier.starts_with("./") || specifier.starts_with("../"))
        {
            continue;
        }
        let Some(specifiers) = &import.specifiers else {
            continue;
        };
        let [ImportDeclarationSpecifier::ImportDefaultSpecifier(default)] = specifiers.as_slice()
        else {
            continue;
        };
        let Some(path) = resolve(from, specifier) else {
            continue;
        };
        found.push(JsonImport {
            start: import.span.start as usize,
            end: import.span.end as usize,
            local: default.local.name.to_string(),
            path,
        });
    }
    found
}

/// `from`'s directory joined with a relative specifier, or `None` if it
/// climbs out of the app.
pub fn resolve(from: &str, specifier: &str) -> Option<String> {
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for part in specifier.split('/') {
        match part {
            "." | "" => {}
            ".." => {
                parts.pop()?;
            }
            name => parts.push(name),
        }
    }
    Some(parts.join("/"))
}

/// The app modules a module imports or re-exports from: its relative
/// specifiers other than JSON, resolved against `path` and not yet given an
/// extension (see `server_link`).
pub fn modules(source: &str, path: &str) -> Vec<String> {
    module_imports(source, path).into_iter().map(|i| i.resolved).collect()
}

/// One module import of the app's (relative, or a plugin's file): where its specifier is written (quotes included),
/// and what it resolves to.
pub struct ModuleImport {
    pub start: usize,
    pub end: usize,
    pub resolved: String,
}

/// The same as [`modules`], with where each specifier is written, for a linker to write it resolved.
pub fn module_imports(source: &str, path: &str) -> Vec<ModuleImport> {
    if !source.contains("./") && !source.contains("plugin:") {
        return Vec::new();
    }
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, source_type(path)).parse();
    let mut found = Vec::new();
    for statement in &parsed.program.body {
        let literal = match statement {
            Statement::ImportDeclaration(d) => &d.source,
            Statement::ExportAllDeclaration(d) => &d.source,
            Statement::ExportFromDeclaration(d) => &d.source,
            _ => continue,
        };
        let specifier = literal.value.as_str();
        // A plugin's file (`plugin:pages/server/core.ts`): the app's `plugins/pages/server/core.ts`, its range Bun's to
        // check where Bun resolves it; types only are erased.
        if let Some((head, file)) = specifier.strip_prefix("plugin:").and_then(|s| s.split_once('/')) {
            let types = matches!(statement, Statement::ImportDeclaration(d) if d.import_kind.is_type());
            let name = head.split('@').next().unwrap_or(head);
            if !types && !name.is_empty() && !file.split('/').any(|p| p == ".." || p.is_empty()) {
                found.push(ModuleImport { start: literal.span.start as usize, end: literal.span.end as usize, resolved: format!("plugins/{name}/{file}") });
            }
            continue;
        }
        if specifier.ends_with(".json")
            || !(specifier.starts_with("./") || specifier.starts_with("../"))
        {
            continue;
        }
        if let Some(resolved) = resolve(path, specifier) {
            found.push(ModuleImport { start: literal.span.start as usize, end: literal.span.end as usize, resolved });
        }
    }
    found
}

/// The app files a module's JSON imports name, in order.
///
/// The caller reads them, however it reads files, and hands them to
/// [`inline`]. Two steps rather than one taking a reader, so the reading can
/// be whatever the caller already is: a directory, a bundle, a test.
pub fn needs(source: &str, path: &str) -> Vec<String> {
    if !source.contains(".json") {
        return Vec::new();
    }
    json_imports(source, path)
        .into_iter()
        .map(|i| i.path)
        .collect()
}

/// Replace each relative JSON import in `source` (the module at `path`)
/// with the file `files` holds for it.
///
/// A file that is missing or is not JSON leaves its import as written, so
/// the error the module then raises names the file it could not have.
pub fn inline(source: String, path: &str, files: &HashMap<String, String>) -> String {
    if files.is_empty() {
        return source;
    }
    let mut out = source.clone();
    // Last first, so the earlier offsets still hold.
    for import in json_imports(&source, path).into_iter().rev() {
        let Some(text) = files.get(&import.path) else {
            continue;
        };
        let Ok(value) = serde_json::from_str::<serde_json::Value>(text) else {
            continue;
        };
        out.replace_range(
            import.start..import.end,
            &format!("const {} = {};", import.local, value),
        );
    }
    out
}

/// `import pg from "plugin:postgres@^1"` as `const pg = Sluurp.plugin("postgres@^1");`, and named
/// imports as its functions: a plugin is called through the host, never loaded into the sandbox. One naming a file
/// (`plugin:pages/server/core.ts`) is that module, left for Bun to resolve (host/runtime/script-worker.ts), as is
/// an import of types only.
pub fn plugin_imports(source: String, path: &str) -> String {
    if !source.contains("plugin:") {
        return source;
    }
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, &source, source_type(path)).parse();
    let mut edits = Vec::new();
    for statement in &parsed.program.body {
        let Statement::ImportDeclaration(import) = statement else {
            continue;
        };
        let Some(spec) = import.source.value.as_str().strip_prefix("plugin:") else {
            continue;
        };
        if spec.contains('/') || import.import_kind.is_type() {
            continue;
        }
        let target = format!("Sluurp.plugin({})", serde_json::Value::from(spec));
        let mut names = Vec::new();
        let mut lines = Vec::new();
        for s in import.specifiers.iter().flatten() {
            match s {
                ImportDeclarationSpecifier::ImportDefaultSpecifier(d) => lines.push(format!("const {} = {target};", d.local.name)),
                ImportDeclarationSpecifier::ImportNamespaceSpecifier(n) => lines.push(format!("const {} = {target};", n.local.name)),
                ImportDeclarationSpecifier::ImportSpecifier(n) => names.push(format!("{}: {}", n.imported.name(), n.local.name)),
            }
        }
        if !names.is_empty() {
            lines.push(format!("const {{ {} }} = {target};", names.join(", ")));
        }
        edits.push((import.span.start as usize, import.span.end as usize, lines.join(" ")));
    }
    let mut out = source.clone();
    for (start, end, with) in edits.into_iter().rev() {
        out.replace_range(start..end, &with);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plugin_import_becomes_a_call_through_the_host() {
        let out = plugin_imports("import pg, { query as q } from \"plugin:postgres@^1\";\nexport default 1;".into(), "x.ts");
        assert!(out.starts_with("const pg = Sluurp.plugin(\"postgres@^1\"); const { query: q } = Sluurp.plugin(\"postgres@^1\");"), "{out}");
    }

    #[test]
    fn a_plugin_file_and_types_are_imports_still() {
        let source = "import { stored } from \"plugin:pages/server/core.ts\";\nimport type { Provider } from \"plugin:payments/server/provider.ts\";\n";
        assert_eq!(plugin_imports(source.into(), "jobs/x.ts"), source);
        // The file is one of the app's modules; the types are not.
        assert_eq!(modules(source, "jobs/x.ts"), ["plugins/pages/server/core.ts"]);
    }

    #[test]
    fn a_json_import_becomes_the_json() {
        let source = r#"import table from "../i18n.json" with { type: "json" };
import other from "./missing.json";
import { html } from "sluurp/ui";
export const words = table.hello;
"#;
        assert_eq!(
            needs(source, "views/register.js"),
            vec!["i18n.json".to_string(), "views/missing.json".to_string()]
        );
        let files = HashMap::from([(
            "i18n.json".to_string(),
            r#"{"hello": {"en": "Hello"}}"#.to_string(),
        )]);
        let out = inline(source.to_string(), "views/register.js", &files);
        assert!(
            out.contains(r#"const table = {"hello":{"en":"Hello"}};"#),
            "{out}"
        );
        // Missing, and not JSON: left for QuickJS to complain about.
        assert!(
            out.contains(r#"import other from "./missing.json";"#),
            "{out}"
        );
        assert!(
            out.contains(r#"import { html } from "sluurp/ui";"#),
            "{out}"
        );
    }

    #[test]
    fn a_path_cannot_climb_out_of_the_app() {
        assert_eq!(
            resolve("views/a.js", "../i18n.json").as_deref(),
            Some("i18n.json")
        );
        assert_eq!(
            resolve("views/a.js", "./x.json").as_deref(),
            Some("views/x.json")
        );
        assert_eq!(resolve("views/a.js", "../../x.json"), None);
    }
}
