//! A data model written in the file that uses it:
//!
//! ```ts
//! export const schema = {
//!   todos: { fields: { title: "text!", done: "bool" }, rules: "" },
//! };
//! ```
//!
//! Read, never run: the value must be a literal — objects, arrays,
//! strings, numbers, booleans — found by parsing the file, as `schema.json`
//! is read by parsing it. Each key is a collection:
//!
//! - `fields`: a field's type (`"text"`, `"bool"`, `"number"`, …, a `!` after
//!   it for required), or the field as `schema.json` has it
//!   (`{ type: "relation", relation: "users" }`);
//! - `rules`: one rule for all five (`""` is anybody), or `{ list, view,
//!   create, update, delete }`; left out, only a superuser may;
//! - anything else (`indexes`, `type: "auth"`, `history`) as `schema.json`
//!   says it.
//!
//! What it makes is an import document's `collections`, applied with the
//! app's `schema.json` when the server starts (see `serve`).

use oxc::allocator::Allocator;
use oxc::ast::ast::{Declaration, Expression, ObjectPropertyKind, PropertyKey, Statement};
use oxc::parser::Parser;
use oxc::span::SourceType;
use serde_json::{Map, Value, json};

/// A literal as JSON; `None` for anything that would have to run.
fn literal(e: &Expression) -> Option<Value> {
    Some(match e {
        Expression::StringLiteral(s) => Value::String(s.value.to_string()),
        Expression::NumericLiteral(n) => json!(n.value),
        Expression::BooleanLiteral(b) => Value::Bool(b.value),
        Expression::NullLiteral(_) => Value::Null,
        Expression::TemplateLiteral(t) if t.expressions.is_empty() => Value::String(
            t.quasis
                .iter()
                .filter_map(|q| q.value.cooked.as_ref().map(|c| c.to_string()))
                .collect(),
        ),
        Expression::ArrayExpression(a) => Value::Array(
            a.elements
                .iter()
                .map(|el| el.as_expression().and_then(literal))
                .collect::<Option<Vec<_>>>()?,
        ),
        Expression::ObjectExpression(o) => {
            let mut map = Map::new();
            for p in &o.properties {
                let ObjectPropertyKind::ObjectProperty(p) = p else {
                    return None;
                };
                let key = match &p.key {
                    PropertyKey::StaticIdentifier(id) => id.name.to_string(),
                    PropertyKey::StringLiteral(s) => s.value.to_string(),
                    _ => return None,
                };
                map.insert(key, literal(&p.value)?);
            }
            Value::Object(map)
        }
        Expression::TSAsExpression(e) => return literal(&e.expression),
        Expression::TSSatisfiesExpression(e) => return literal(&e.expression),
        Expression::ParenthesizedExpression(e) => return literal(&e.expression),
        _ => return None,
    })
}

/// The `export const schema = …` in a file, as written.
fn declared(source: &str, path: &str) -> Option<Value> {
    if !source.contains("schema") {
        return None;
    }
    let allocator = Allocator::default();
    let kind = SourceType::from_path(path).unwrap_or_else(|_| SourceType::tsx());
    let parsed = Parser::new(&allocator, source, kind).parse();
    for statement in &parsed.program.body {
        let Statement::ExportDeclaration(e) = statement else {
            continue;
        };
        let Declaration::VariableDeclaration(v) = &e.declaration else {
            continue;
        };
        for d in &v.declarations {
            if d.id.get_identifier_name().is_some_and(|n| n == "schema")
                && let Some(init) = &d.init
            {
                return literal(init);
            }
        }
    }
    None
}

/// One collection as `schema.json` has it, from how the file says it.
fn collection(name: &str, said: &Value) -> Value {
    let mut out = said.as_object().cloned().unwrap_or_default();
    out.insert("name".into(), Value::String(name.to_string()));
    if let Some(Value::Object(fields)) = out.remove("fields") {
        let fields: Vec<Value> = fields
            .into_iter()
            .map(|(field, how)| match how {
                Value::String(t) => {
                    let required = t.ends_with('!');
                    json!({ "name": field, "type": t.trim_end_matches('!'), "required": required })
                }
                Value::Object(mut o) => {
                    o.insert("name".into(), Value::String(field));
                    Value::Object(o)
                }
                other => json!({ "name": field, "type": other }),
            })
            .collect();
        out.insert("schema".into(), Value::Array(fields));
    }
    if let Some(Value::String(rule)) = out.get("rules").cloned() {
        out.insert(
            "rules".into(),
            json!({ "list": rule, "view": rule, "create": rule, "update": rule, "delete": rule }),
        );
    }
    Value::Object(out)
}

/// The collections a file declares, as an import document's; empty when it
/// declares none, or declares them with something that would have to run.
pub fn collections(source: &str, path: &str) -> Vec<Value> {
    let Some(Value::Object(schema)) = declared(source, path) else {
        return Vec::new();
    };
    schema
        .iter()
        .map(|(name, said)| collection(name, said))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_literal_schema_becomes_collections() {
        let source = r#"
"use client";
export const schema = {
  todos: { fields: { title: "text!", done: "bool", owner: { type: "relation", relation: "users" } }, rules: "" },
  notes: { fields: { body: `text` }, rules: { list: "@request.auth.id != null" }, indexes: [] },
} as const;
export default function Page() { return null; }
"#;
        let got = collections(source, "routes/index.tsx");
        assert_eq!(got.len(), 2);
        assert_eq!(got[0]["name"], "todos");
        assert_eq!(
            got[0]["schema"][0],
            json!({ "name": "title", "type": "text", "required": true })
        );
        assert_eq!(got[0]["schema"][1]["required"], false);
        assert_eq!(got[0]["schema"][2]["relation"], "users");
        assert_eq!(got[0]["rules"]["delete"], "");
        assert_eq!(
            got[1]["rules"],
            json!({ "list": "@request.auth.id != null" })
        );
        // It parses as an import document's collections.
        let doc: crate::api::ImportDoc =
            serde_json::from_value(json!({ "collections": got })).unwrap();
        assert_eq!(doc.collections.len(), 2);
    }

    #[test]
    fn a_schema_that_would_have_to_run_is_not_read() {
        assert!(collections("export const schema = { todos: make() };", "a.ts").is_empty());
        assert!(collections("const schema = { todos: {} };", "a.ts").is_empty());
    }
}
