//! TypeScript types as JSON Schema, read from the file they are written in,
//! as typia does at build time — but read, never compiled:
//!
//! ```ts
//! type Size = "s" | "m" | "l";
//! interface Order { item: string; size: Size; count: number; note?: string }
//! export async function order(o: Order, when?: Date) { "use server"; … }
//! ```
//!
//! What it knows: `string`, `number`, `boolean`, `null`, literals, unions,
//! arrays and tuples, object types and `interface`s (optional members,
//! `extends`), `Record<string, T>`, `Partial<T>`, `Date`, and the `type`s and
//! `interface`s of the same file, however deep. Anything else — a type from
//! another file, a generic, `any` — is `{}`: anything goes, as it did before.
//! A schema is only as strict as what it could read.

use std::collections::HashMap;

use oxc::ast::ast::{
    Declaration, FormalParameters, PropertyKey, Statement, TSInterfaceDeclaration, TSLiteral,
    TSSignature, TSTupleElement, TSType, TSTypeName,
};
use serde_json::{Map, Value, json};

/// The `type`s and `interface`s a file declares, by name.
pub struct Types<'s, 'a> {
    aliases: HashMap<&'s str, &'s TSType<'a>>,
    interfaces: HashMap<&'s str, &'s TSInterfaceDeclaration<'a>>,
}

impl<'s, 'a> Types<'s, 'a> {
    pub fn of(body: &'s [Statement<'a>]) -> Self {
        let mut t = Types { aliases: HashMap::new(), interfaces: HashMap::new() };
        for s in body {
            let d = match s {
                Statement::ExportDeclaration(e) => Some(&e.declaration),
                s => s.as_declaration(),
            };
            match d {
                Some(Declaration::TSTypeAliasDeclaration(a)) if a.type_parameters.is_none() => {
                    t.aliases.insert(a.id.name.as_str(), &a.type_annotation);
                }
                Some(Declaration::TSInterfaceDeclaration(i)) if i.type_parameters.is_none() => {
                    t.interfaces.insert(i.id.name.as_str(), i);
                }
                _ => {}
            }
        }
        t
    }

    /// One parameter list: each parameter's name, schema and whether it must be given.
    pub fn params(&self, params: &FormalParameters<'a>) -> Vec<Value> {
        params
            .items
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let name = p.pattern.get_identifier_name().map(|n| n.to_string()).unwrap_or_else(|| format!("arg{}", i + 1));
                let (schema, maybe) = match &p.type_annotation {
                    Some(t) => self.schema_of(&t.type_annotation, 0),
                    None => (json!({}), true),
                };
                let required = !p.optional && p.initializer.is_none() && !maybe;
                json!({ "name": name, "schema": schema, "required": required })
            })
            .collect()
    }

    /// A type's schema, and whether `undefined` is one of its values.
    fn schema_of(&self, t: &TSType<'a>, depth: usize) -> (Value, bool) {
        if depth > 24 {
            return (json!({}), false);
        }
        let d = depth + 1;
        let schema = match t {
            TSType::TSStringKeyword(_) => json!({ "type": "string" }),
            TSType::TSNumberKeyword(_) => json!({ "type": "number" }),
            TSType::TSBooleanKeyword(_) => json!({ "type": "boolean" }),
            TSType::TSNullKeyword(_) => json!({ "type": "null" }),
            TSType::TSUndefinedKeyword(_) | TSType::TSVoidKeyword(_) => return (json!({ "not": {} }), true),
            TSType::TSLiteralType(l) => match &l.literal {
                TSLiteral::StringLiteral(s) => json!({ "const": s.value.as_str() }),
                TSLiteral::NumericLiteral(n) => json!({ "const": n.value }),
                TSLiteral::BooleanLiteral(b) => json!({ "const": b.value }),
                _ => json!({}),
            },
            TSType::TSParenthesizedType(p) => return self.schema_of(&p.type_annotation, d),
            TSType::TSUnionType(u) => {
                let mut maybe = false;
                let mut any = Vec::new();
                for t in &u.types {
                    let (s, m) = self.schema_of(t, d);
                    maybe |= m;
                    if s == json!({}) {
                        return (s, maybe);
                    }
                    if s != json!({ "not": {} }) {
                        any.push(s);
                    }
                }
                // `"a" | "b"` reads better, and checks the same, as one enum.
                let schema = if any.len() > 1 && any.iter().all(|s| s.as_object().is_some_and(|o| o.len() == 1 && o.contains_key("const"))) {
                    json!({ "enum": any.iter().map(|s| s["const"].clone()).collect::<Vec<_>>() })
                } else if any.len() == 1 {
                    any.pop().unwrap()
                } else {
                    json!({ "anyOf": any })
                };
                return (schema, maybe);
            }
            TSType::TSIntersectionType(i) => {
                let all: Vec<Value> = i.types.iter().map(|t| self.schema_of(t, d).0).filter(|s| *s != json!({})).collect();
                match all.len() {
                    0 => json!({}),
                    1 => all.into_iter().next().unwrap(),
                    _ => json!({ "allOf": all }),
                }
            }
            TSType::TSArrayType(a) => json!({ "type": "array", "items": self.schema_of(&a.element_type, d).0 }),
            TSType::TSTypeOperatorType(o) => return self.schema_of(&o.type_annotation, d),
            TSType::TSTupleType(t) => {
                let mut items = Vec::new();
                let mut least = 0;
                let mut rest = None;
                for (i, el) in t.element_types.iter().enumerate() {
                    match el {
                        TSTupleElement::TSOptionalType(o) => items.push(self.schema_of(&o.type_annotation, d).0),
                        TSTupleElement::TSRestType(r) => rest = Some(self.schema_of(&r.type_annotation, d).0["items"].clone()),
                        el => {
                            items.push(self.schema_of(el.to_ts_type(), d).0);
                            least = i + 1;
                        }
                    }
                }
                let mut s = json!({ "type": "array", "prefixItems": items, "minItems": least });
                match rest {
                    Some(r) if !r.is_null() => s["items"] = r,
                    Some(_) => {}
                    None => s["maxItems"] = json!(t.element_types.len()),
                }
                s
            }
            TSType::TSTypeLiteral(l) => self.object(&l.members, d),
            TSType::TSTypeReference(r) => {
                let TSTypeName::IdentifierReference(id) = &r.type_name else {
                    return (json!({}), false);
                };
                let args: Vec<&TSType<'a>> = r.type_arguments.iter().flat_map(|a| a.params.iter()).collect();
                match (id.name.as_str(), args.as_slice()) {
                    ("Date", []) => json!({ "type": "string", "format": "date-time" }),
                    ("Array" | "ReadonlyArray", [t]) => json!({ "type": "array", "items": self.schema_of(t, d).0 }),
                    ("Record", [k, v]) => {
                        let (keys, _) = self.schema_of(k, d);
                        let values = self.schema_of(v, d).0;
                        match keys.get("enum").and_then(Value::as_array) {
                            Some(keys) => {
                                let props: Map<String, Value> = keys.iter().filter_map(|k| Some((k.as_str()?.to_string(), values.clone()))).collect();
                                json!({ "type": "object", "properties": props, "required": props.keys().collect::<Vec<_>>() })
                            }
                            None => json!({ "type": "object", "additionalProperties": values }),
                        }
                    }
                    ("Partial", [t]) => {
                        let mut s = self.schema_of(t, d).0;
                        if let Some(o) = s.as_object_mut() {
                            o.remove("required");
                        }
                        s
                    }
                    ("Readonly" | "NonNullable", [t]) => return self.schema_of(t, d),
                    (name, []) => {
                        if let Some(t) = self.aliases.get(name) {
                            return self.schema_of(t, d);
                        }
                        match self.interfaces.get(name) {
                            Some(i) => self.interface(i, d),
                            None => json!({}),
                        }
                    }
                    _ => json!({}),
                }
            }
            _ => json!({}),
        };
        (schema, false)
    }

    fn interface(&self, i: &TSInterfaceDeclaration<'a>, d: usize) -> Value {
        let mut s = self.object(&i.body.body, d);
        for e in &i.extends {
            let TSTypeName::IdentifierReference(id) = &e.type_name else { continue };
            let base = match (self.interfaces.get(id.name.as_str()), self.aliases.get(id.name.as_str())) {
                (Some(b), _) => self.interface(b, d + 1),
                (_, Some(t)) => self.schema_of(t, d + 1).0,
                _ => continue,
            };
            merge(&mut s, &base);
        }
        s
    }

    fn object(&self, members: &[TSSignature<'a>], d: usize) -> Value {
        let mut props = Map::new();
        let mut required = Vec::new();
        let mut extra = None;
        for m in members {
            match m {
                TSSignature::TSPropertySignature(p) => {
                    let key = match &p.key {
                        PropertyKey::StaticIdentifier(id) => id.name.to_string(),
                        PropertyKey::StringLiteral(s) => s.value.to_string(),
                        _ => continue,
                    };
                    let (schema, maybe) = p.type_annotation.as_ref().map_or((json!({}), true), |t| self.schema_of(&t.type_annotation, d));
                    if !p.optional && !maybe {
                        required.push(json!(key));
                    }
                    props.insert(key, schema);
                }
                TSSignature::TSIndexSignature(i) => extra = Some(self.schema_of(&i.type_annotation.type_annotation, d).0),
                _ => {}
            }
        }
        let mut s = json!({ "type": "object", "properties": props });
        if !required.is_empty() {
            s["required"] = Value::Array(required);
        }
        if let Some(x) = extra {
            s["additionalProperties"] = x;
        }
        s
    }
}

/// The calls that are given their type argument's schema, as typia's are at build time: `schemaOf<T>()` and
/// `mock<T>()` (from `sluurp/schema`) get it first, `ctx.ai<T>(system, prompt)` third, the shape the
/// model's answer is asked for and checked against. Only when the file can say what `T` is (`{}` is no help).
const GIVEN: &[&str] = &["schemaOf", "mock", "ai"];

fn callee_name<'a>(e: &'a oxc::ast::ast::Expression) -> Option<&'a str> {
    match e {
        oxc::ast::ast::Expression::Identifier(id) => Some(id.name.as_str()),
        oxc::ast::ast::Expression::StaticMemberExpression(m) => Some(m.property.name.as_str()),
        _ => None,
    }
.filter(|n| GIVEN.contains(n))
}

/// `source` (the file at `path`, as written) with each such call given its type argument's schema, the rest of the
/// file untouched, as Bun is then handed it to compile (host/runtime/given.ts): `None` when no call is given one.
pub fn given(source: &str, path: &str) -> Option<String> {
    if !GIVEN.iter().any(|n| source.contains(&format!("{n}<"))) {
        return None;
    }
    use oxc::ast_visit::{Visit, walk};
    use oxc::span::GetSpan;
    let allocator = oxc::allocator::Allocator::default();
    let kind = oxc::span::SourceType::from_path(path).unwrap_or_else(|_| oxc::span::SourceType::tsx());
    let parsed = oxc::parser::Parser::new(&allocator, source, kind).parse();
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    // Where each schema goes, as text: (offset, what is inserted there).
    struct Find<'s, 'a> { types: &'s Types<'s, 'a>, source: &'s str, out: Vec<(usize, String)> }
    impl<'s, 'a> Visit<'a> for Find<'s, 'a> {
        fn visit_call_expression(&mut self, c: &oxc::ast::ast::CallExpression<'a>) {
            if let Some(name) = callee_name(&c.callee)
                && let Some(args) = c.type_arguments.as_ref()
                && let Some(t) = args.params.first()
            {
                let (schema, _) = self.types.schema_of(t, 0);
                if schema != json!({}) {
                    let value = format!("JSON.parse({})", serde_json::to_string(&schema.to_string()).expect("a string"));
                    if name == "ai" {
                        // (system, prompt, schema): the schema third, unless one is given.
                        if c.arguments.len() == 2 {
                            self.out.push((c.arguments[1].span().end as usize, format!(", {value}")));
                        }
                    } else if let Some(open) = self.source[args.span.end as usize..].find('(') {
                        // First, before what the call is given.
                        let at = args.span.end as usize + open + 1;
                        self.out.push((at, if c.arguments.is_empty() { value } else { format!("{value}, ") }));
                    }
                }
            }
            walk::walk_call_expression(self, c);
        }
    }
    let types = Types::of(&parsed.program.body);
    let mut find = Find { types: &types, source, out: Vec::new() };
    find.visit_program(&parsed.program);
    if find.out.is_empty() {
        return None;
    }
    let mut out = source.to_string();
    find.out.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    for (at, text) in find.out {
        out.insert_str(at, &text);
    }
    Some(out)
}

/// JSON as a model writes it, read leniently: in a code fence, with words around it, with a comma before a
/// closing bracket. `None` when there is no JSON in it.
pub fn lenient_json(text: &str) -> Option<Value> {
    let t = text.trim();
    let t = t.strip_prefix("```json").or_else(|| t.strip_prefix("```")).unwrap_or(t);
    let t = t.strip_suffix("```").unwrap_or(t).trim();
    if let Ok(v) = serde_json::from_str(t) {
        return Some(v);
    }
    let start = t.find(['{', '['])?;
    let close = if t[start..].starts_with('{') { '}' } else { ']' };
    let end = t.rfind(close)?;
    let inner = t.get(start..=end)?;
    serde_json::from_str(inner).ok().or_else(|| {
        // A comma before a closing bracket, outside strings.
        let mut out = String::with_capacity(inner.len());
        let (mut quoted, mut escaped) = (false, false);
        let chars: Vec<char> = inner.chars().collect();
        for (i, &c) in chars.iter().enumerate() {
            if quoted {
                if escaped {
                    escaped = false;
                } else if c == '\\' {
                    escaped = true;
                } else if c == '"' {
                    quoted = false;
                }
            } else if c == '"' {
                quoted = true;
            } else if c == ',' && chars[i + 1..].iter().find(|c| !c.is_whitespace()).is_some_and(|n| *n == '}' || *n == ']') {
                continue;
            }
            out.push(c);
        }
        serde_json::from_str(&out).ok()
    })
}

/// A value made to fit a schema where it plainly means to (`"3"` for a number, `"true"` for a boolean, one
/// value where a list is asked for), and what still does not fit, by where: the model's answer checked.
pub fn fit(v: Value, s: &Value, at: &str, wrong: &mut Vec<String>) -> Value {
    let no = |wrong: &mut Vec<String>, v: &Value| wrong.push(format!("{} should be {}, not {}", if at.is_empty() { "the answer" } else { at }, said(s), kind(v)));
    if let Some(any) = s["anyOf"].as_array() {
        for o in any {
            let mut w = Vec::new();
            let r = fit(v.clone(), o, at, &mut w);
            if w.is_empty() { return r; }
        }
        no(wrong, &v);
        return v;
    }
    if let Some(e) = s["enum"].as_array() {
        if e.contains(&v) { return v; }
        if let Some(m) = e.iter().find(|x| v.as_str().is_some_and(|t| x.as_str().is_some_and(|x| x.eq_ignore_ascii_case(t)) || x.to_string() == t)) { return m.clone(); }
        no(wrong, &v);
        return v;
    }
    if let Some(c) = s.get("const") {
        if &v != c { no(wrong, &v); }
        return c.clone();
    }
    match s["type"].as_str() {
        Some("string") => match v {
            Value::String(_) => v,
            Value::Number(n) => Value::String(n.to_string()),
            other => { no(wrong, &other); other }
        },
        Some(t @ ("number" | "integer")) => {
            let n = match &v { Value::Number(n) => n.as_f64(), Value::String(t) => t.trim().parse::<f64>().ok(), _ => None };
            match n {
                Some(n) if n.is_finite() && (t == "number" || n.fract() == 0.0) => json!(n),
                _ => { no(wrong, &v); v }
            }
        }
        Some("boolean") => match &v {
            Value::Bool(_) => v,
            Value::String(t) if t.eq_ignore_ascii_case("true") || t.eq_ignore_ascii_case("false") => Value::Bool(t.eq_ignore_ascii_case("true")),
            _ => { no(wrong, &v); v }
        },
        Some("null") => { if !v.is_null() { no(wrong, &v); } v }
        Some("array") => {
            let list = match v { Value::Array(a) => a, Value::Null => { no(wrong, &Value::Null); return Value::Null; } one => vec![one] };
            let pre = s["prefixItems"].as_array().cloned().unwrap_or_default();
            Value::Array(list.into_iter().enumerate().map(|(i, x)| fit(x, pre.get(i).unwrap_or(&s["items"]), &format!("{at}[{i}]"), wrong)).collect())
        }
        Some("object") => {
            let Value::Object(mut o) = v else { no(wrong, &v); return v; };
            for r in s["required"].as_array().into_iter().flatten().filter_map(Value::as_str) {
                if !o.contains_key(r) || o[r].is_null() && s["properties"][r]["type"] != "null" {
                    wrong.push(format!("{} is missing", if at.is_empty() { r.to_string() } else { format!("{at}.{r}") }));
                }
            }
            for (k, x) in o.iter_mut() {
                let p = s["properties"].get(k).or_else(|| s.get("additionalProperties").filter(|a| a.is_object()));
                if let Some(p) = p {
                    let here = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
                    *x = fit(x.take(), p, &here, wrong);
                }
            }
            Value::Object(o)
        }
        _ => v,
    }
}
fn kind(v: &Value) -> &'static str {
    match v { Value::Null => "nothing", Value::Bool(_) => "a boolean", Value::Number(_) => "a number", Value::String(_) => "text", Value::Array(_) => "a list", Value::Object(_) => "an object" }
}
fn said(s: &Value) -> String {
    if let Some(e) = s["enum"].as_array() { return e.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(" or "); }
    if let Some(a) = s["anyOf"].as_array() { return a.iter().map(said).collect::<Vec<_>>().join(" or "); }
    match s["type"].as_str() { Some("string") => "text".into(), Some("array") => "a list".into(), Some("object") => "an object".into(), Some(t) => format!("a {t}"), None => "something".into() }
}

/// A base's members into an object schema that extends it; its own win.
fn merge(into: &mut Value, base: &Value) {
    if let (Some(mine), Some(theirs)) = (into["properties"].as_object().cloned(), base["properties"].as_object()) {
        let mut all = theirs.clone();
        all.extend(mine);
        into["properties"] = Value::Object(all);
    }
    let mut required: Vec<Value> = base["required"].as_array().cloned().unwrap_or_default();
    for r in into["required"].as_array().cloned().unwrap_or_default() {
        if !required.contains(&r) {
            required.push(r);
        }
    }
    if !required.is_empty() {
        into["required"] = Value::Array(required);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxc::allocator::Allocator;
    use oxc::parser::Parser;
    use oxc::span::SourceType;

    fn params_of(source: &str) -> Vec<Value> {
        let allocator = Allocator::default();
        let parsed = Parser::new(&allocator, source, SourceType::tsx()).parse();
        let types = Types::of(&parsed.program.body);
        let f = parsed.program.body.iter().find_map(|s| match s {
            Statement::FunctionDeclaration(f) => Some(f),
            Statement::ExportDeclaration(e) => match &e.declaration {
                Declaration::FunctionDeclaration(f) => Some(f),
                _ => None,
            },
            _ => None,
        });
        types.params(&f.unwrap().params)
    }

    #[test]
    fn a_files_own_types_become_schemas() {
        let got = params_of(
            r#"type Size = "s" | "m" | "l";
interface Base { id: string }
export interface Order extends Base { size: Size; count: number; note?: string; tags: string[]; at: Date | null }
export async function order(o: Order, when?: Date, n = 2, x: unknown, pair: [number, string?]) { "use server"; }"#,
        );
        assert_eq!(got[0]["name"], "o");
        assert_eq!(got[0]["required"], true);
        let o = &got[0]["schema"];
        assert_eq!(o["properties"]["size"], json!({ "enum": ["s", "m", "l"] }));
        assert_eq!(o["properties"]["id"], json!({ "type": "string" }));
        assert_eq!(o["required"], json!(["id", "size", "count", "tags", "at"]));
        assert_eq!(o["properties"]["at"]["anyOf"][1], json!({ "type": "null" }));
        assert_eq!(got[1]["required"], false);
        assert_eq!(got[1]["schema"]["format"], "date-time");
        assert_eq!(got[2]["required"], false);
        assert_eq!(got[3]["schema"], json!({}));
        assert_eq!(got[4]["schema"]["prefixItems"].as_array().unwrap().len(), 2);
        assert_eq!(got[4]["schema"]["minItems"], 1);
    }

    #[test]
    fn a_type_argument_is_given_as_its_schema() {
        let out = given(r#"type Pet = { name: string; kind: "cat" | "dog" };
const a = schemaOf<Pet>();
const b = mock<Pet>(3);
const c = ctx.ai<Pet>("You name pets.", "One pet");
const d = other<Pet>();"#, "t.ts").unwrap();
        assert!(out.contains(r#"schemaOf<Pet>(JSON.parse("#), "{out}");
        assert!(out.contains(r#"mock<Pet>(JSON.parse("#) && out.contains("), 3)"), "{out}");
        assert!(out.contains(r#"ai<Pet>("You name pets.", "One pet", JSON.parse("#), "{out}");
        assert!(out.contains("other<Pet>()"), "{out}");
        // The rest of the file as written: its lines where they were.
        assert_eq!(out.lines().count(), 5);
        assert!(given("const n = 1;", "t.ts").is_none());
    }

    #[test]
    fn a_models_answer_is_read_leniently_and_fitted() {
        assert_eq!(lenient_json("Sure! ```json\n{\"a\": [1, 2,], }\n```"), Some(json!({ "a": [1, 2] })));
        assert_eq!(lenient_json(r#"Here it is: {"a": "x,}"} thanks"#), Some(json!({ "a": "x,}" })));
        assert_eq!(lenient_json("no json here"), None);
        let schema = json!({ "type": "object", "required": ["n", "size"], "properties": {
            "n": { "type": "integer" }, "size": { "enum": ["s", "m"] }, "tags": { "type": "array", "items": { "type": "string" } } } });
        let mut wrong = Vec::new();
        assert_eq!(fit(json!({ "n": "3", "size": "M", "tags": "one" }), &schema, "", &mut wrong), json!({ "n": 3.0, "size": "m", "tags": ["one"] }));
        assert!(wrong.is_empty(), "{wrong:?}");
        fit(json!({ "n": "lots" }), &schema, "", &mut wrong);
        assert_eq!(wrong, vec!["size is missing", "n should be a integer, not text"]);
    }

    #[test]
    fn what_cannot_be_read_takes_anything() {
        let got = params_of("import type { T } from './t'; function f(a: T, b: Map<string, number>, c: string | T, d?: string | undefined) {}");
        assert_eq!(got[0]["schema"], json!({}));
        assert_eq!(got[1]["schema"], json!({}));
        assert_eq!(got[2]["schema"], json!({}));
        assert_eq!(got[3]["schema"], json!({ "type": "string" }));
        assert_eq!(got[3]["required"], false);
    }
}
