//! `import.meta.env`, as Vite has it: `MODE`, `DEV` and `PROD`, and the
//! values of the served app's `.env` files whose names start `PUBLIC_`.
//!
//! Only those: a `.env` holds secrets as often as not, and whatever is put
//! here is sent to every browser. `.env` is read first, then
//! `.env.development` or `.env.production`, then `PUBLIC_` variables of the
//! server's own environment, each over the one before. Filled in as the
//! module is served; an edit to a `.env` file reloads the page.

use std::collections::BTreeMap;
use std::path::Path;

fn parse(text: &str, into: &mut BTreeMap<String, String>) {
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let line = line.strip_prefix("export ").unwrap_or(line);
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if !key.starts_with("PUBLIC_") {
            continue;
        }
        let value = value.trim();
        let value = if value.len() >= 2
            && (value.starts_with('"') && value.ends_with('"')
                || value.starts_with('\'') && value.ends_with('\''))
        {
            value[1..value.len() - 1].to_string()
        } else {
            // A comment after an unquoted value is not part of it.
            value.split(" #").next().unwrap_or(value).trim().to_string()
        };
        into.insert(key.to_string(), value);
    }
}

/// The object `import.meta.env` is, as JavaScript.
pub fn object(root: &Path, production: bool) -> String {
    // The environment chosen, else as the module is served: minified for production or not.
    let named = crate::config::chosen().unwrap_or_else(|| if production { "production".into() } else { "development".into() });
    let mode = named.as_str();
    let mut values = BTreeMap::new();
    for name in [".env".to_string(), format!(".env.{mode}"), ".env.local".into(), format!(".env.{mode}.local")] {
        if let Ok(text) = std::fs::read_to_string(root.join(name)) {
            parse(&text, &mut values);
        }
    }
    for (key, value) in std::env::vars() {
        if key.starts_with("PUBLIC_") {
            values.insert(key, value);
        }
    }
    let mut fields = vec![
        format!("MODE: {}", serde_json::to_string(mode).unwrap_or_default()),
        format!("DEV: {}", !production),
        format!("PROD: {production}"),
    ];
    for (key, value) in values {
        fields.push(format!(
            "{key}: {}",
            serde_json::to_string(&value).unwrap_or_default()
        ));
    }
    format!("Object.freeze({{ {} }})", fields.join(", "))
}

/// Where `import.meta.env` is read, found by the parser: the same words in a
/// string or a comment are not it (a lab card named "import.meta.env" had
/// the object written into its name, and the page did not parse).
#[derive(Default)]
struct Reads(Vec<(usize, usize)>);

impl<'a> oxc::ast_visit::Visit<'a> for Reads {
    fn visit_static_member_expression(&mut self, it: &oxc::ast::ast::StaticMemberExpression<'a>) {
        if it.property.name == "env"
            && matches!(&it.object, oxc::ast::ast::Expression::ImportMeta(_))
        {
            self.0.push((it.span.start as usize, it.span.end as usize));
            return;
        }
        oxc::ast_visit::walk::walk_static_member_expression(self, it);
    }
}

/// A served module with `import.meta.env` filled in, on the same line.
pub fn fill(js: &str, root: &Path, production: bool) -> String {
    use oxc::ast_visit::Visit;
    if !js.contains("import.meta.env") {
        return js.to_string();
    }
    let allocator = oxc::allocator::Allocator::default();
    let parsed = oxc::parser::Parser::new(&allocator, js, oxc::span::SourceType::mjs()).parse();
    if !parsed.diagnostics.is_empty() {
        return js.to_string();
    }
    let mut reads = Reads::default();
    reads.visit_program(&parsed.program);
    let value = format!("({})", object(root, production));
    let mut out = js.to_string();
    for (start, end) in reads.0.into_iter().rev() {
        out.replace_range(start..end, &value);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_public_values_are_sent_and_the_mode_wins_over_the_base() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("sluurp-env-{nanos}"));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join(".env"),
            "# the app\nPUBLIC_NAME=\"Example School\"\nPUBLIC_API=/api # here\nSECRET_KEY=hunter2\n",
        )
        .unwrap();
        std::fs::write(
            root.join(".env.development"),
            "PUBLIC_API=http://localhost\n",
        )
        .unwrap();
        let out = fill(
            "const e = import.meta.env; const n = import.meta.env.PUBLIC_NAME; const s = \"import.meta.env\";\n",
            &root,
            false,
        );
        assert!(out.contains("const s = \"import.meta.env\";"), "{out}");
        assert!(
            out.contains("MODE: \"development\", DEV: true, PROD: false"),
            "{out}"
        );
        assert!(out.contains("PUBLIC_NAME: \"Example School\""), "{out}");
        assert!(out.contains("PUBLIC_API: \"http://localhost\""), "{out}");
        assert!(!out.contains("hunter2"), "{out}");
        assert!(out.contains("})).PUBLIC_NAME;"), "{out}");
        assert_eq!(out.lines().count(), 1);
        let prod = fill("import.meta.env.PUBLIC_API", &root, true);
        assert!(prod.contains("PUBLIC_API: \"/api\""), "{prod}");
        let _ = std::fs::remove_dir_all(root);
    }
}
