//! `"use server"`: a function written in a page, run on the server.
//!
//! ```ts
//! export async function addTodo(title: string) {
//!   "use server";
//!   return server.collection("todos").create({ title, done: false });
//! }
//! ```
//!
//! The page calls `addTodo("milk")` as it would any function. When the file
//! is served to the browser, the body is not in it: it is replaced by a call
//! to `/api/rpc`, which finds the function in the same file, as written, and
//! runs it in the functions sandbox (see `functions`) — as the caller, so
//! every collection rule still applies, and with `server` as the request's
//! context. What the body uses never reaches the browser; the directive is
//! the boundary, as Solid's is.
//!
//! Who may call it: anybody — it acts as the caller, so every collection's
//! rules still decide what it may read and write — unless the function says otherwise
//! with a second directive in the collection rule language —
//! `"allow: @request.auth.staff = true"`.
//!
//! Its arguments are checked against its parameters' types before it runs
//! (see `ts_schema`): `order(o: Order)` called with what is not an `Order`
//! is answered 400, saying which part is wrong, and the body never runs. A
//! `Date` may come as an ISO string and is handed over a `Date`; a plain JSON
//! call (a form's, a hand-written one) may send `"3"` for a number.
//!
//! What it may use: its arguments, `server`, and the web platform's globals.
//! It runs on its own, not with the rest of its file, so a name from the
//! file's imports is not there — the one thing to know when writing one.

use oxc::allocator::Allocator;
use oxc::ast::ast::{Declaration, Function, Statement};
use oxc::parser::Parser;
use oxc::span::SourceType;

/// sluurp/serial's `parse` and `stringify`, for what a call carries both ways.
pub const SERIAL: &str = include_str!("../client/sluurp-serial.js");

/// The directive that marks one.
pub const DIRECTIVE: &str = "use server";

/// The rule when a function names none: anybody. It acts as its caller, so
/// the collections' rules are what hold, as they do for a page.
pub const DEFAULT_RULE: &str = "";

/// The directive that makes a whole route a page the browser takes over.
pub const CLIENT: &str = "use client";

/// Whether a file begins with `"use client"`: a route rendered on the server
/// and then taken over, whole, by the browser — which is sent the file, its
/// `"use server"` bodies left out.
pub fn uses_client(source: &str) -> bool {
    if !source.contains(CLIENT) {
        return false;
    }
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::tsx()).parse();
    parsed
        .program
        .directives
        .iter()
        .any(|d| d.directive == CLIENT)
}

/// One server function, as written.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub name: String,
    /// The parameter list, parentheses included.
    pub params: String,
    /// The body, braces included.
    pub body: String,
    /// Where the body is in the file, to replace it for the browser.
    pub body_at: (usize, usize),
    pub rule: String,
    /// Each parameter's name, JSON Schema and whether it must be given.
    pub checks: serde_json::Value,
    /// Its doc comment (`/** … */` just above it), as words: what a model is told the function does.
    pub doc: String,
}

impl Found {
    /// Its arguments as one object by the parameters' names: what the API's description and a model's tool
    /// call give (see `arguments`).
    pub fn input_schema(&self) -> serde_json::Value {
        let mut props = serde_json::Map::new();
        let mut required = Vec::new();
        for p in self.checks.as_array().into_iter().flatten() {
            let name = p["name"].as_str().unwrap_or_default().to_string();
            if p["required"] == true {
                required.push(serde_json::Value::String(name.clone()));
            }
            props.insert(name, p["schema"].clone());
        }
        let mut s = serde_json::json!({ "type": "object", "properties": props });
        if !required.is_empty() {
            s["required"] = serde_json::Value::Array(required);
        }
        s
    }
}

/// The doc comment just above `at`, if there is one, as plain words.
fn doc_before(source: &str, at: usize) -> String {
    let before = source[..at].trim_end();
    let before = before.strip_suffix("export").map(str::trim_end).unwrap_or(before);
    let before = before.strip_suffix("async").map(str::trim_end).unwrap_or(before);
    let Some(body) = before.strip_suffix("*/") else { return String::new() };
    let Some(open) = body.rfind("/**") else { return String::new() };
    body[open + 3..]
        .lines()
        .map(|l| l.trim().trim_start_matches('*').trim())
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether a file may have any, cheaply, before parsing it: the directive
/// as a statement of its own, quoted and first on its line or just after a
/// `{`. Not words in a string that mention it (`"Mark it \"use server\""`),
/// which only cost a parse, but sent the file down the server's path.
/// `find` is what decides; this only saves parsing files that can't have any.
pub fn maybe(source: &str) -> bool {
    let mut from = 0;
    while let Some(at) = source[from..].find(DIRECTIVE) {
        let start = from + at;
        from = start + DIRECTIVE.len();
        let (Some(open), Some(close)) = (
            source[..start].chars().next_back(),
            source[from..].chars().next(),
        ) else {
            continue;
        };
        if !matches!(open, '"' | '\'') || close != open {
            continue;
        }
        let before = &source[..start - 1];
        let line = before.rsplit('\n').next().unwrap_or(before).trim_end();
        if line.is_empty() || line.ends_with('{') {
            return true;
        }
    }
    false
}

/// Every server function in a file.
pub fn find(source: &str) -> Vec<Found> {
    found(source, false)
}

/// Every exported function of a file that is server code as a whole (`tools/`): the directive not needed.
pub fn find_exported(source: &str) -> Vec<Found> {
    found(source, true)
}

fn found(source: &str, exported: bool) -> Vec<Found> {
    let allocator = Allocator::default();
    let parsed = Parser::new(&allocator, source, SourceType::tsx()).parse();
    if !parsed.diagnostics.is_empty() {
        return Vec::new();
    }
    let types = crate::ts_schema::Types::of(&parsed.program.body);
    let mut out = Vec::new();
    for statement in &parsed.program.body {
        let function: Option<&Function> = match statement {
            Statement::FunctionDeclaration(f) if !exported => Some(&**f),
            Statement::ExportDeclaration(e) => match &e.declaration {
                Declaration::FunctionDeclaration(f) => Some(&**f),
                _ => None,
            },
            _ => None,
        };
        let Some(f) = function else { continue };
        let (Some(id), Some(body)) = (&f.id, &f.body) else {
            continue;
        };
        let said: Vec<&str> = body
            .directives
            .iter()
            .map(|d| d.directive.as_str())
            .collect();
        if !exported && !said.contains(&DIRECTIVE) {
            continue;
        }
        let rule = said
            .iter()
            .find_map(|d| d.strip_prefix("allow:"))
            .map(|r| r.trim().to_string())
            .unwrap_or_else(|| DEFAULT_RULE.to_string());
        let params = f.params.span;
        let span = body.span;
        let starts = match statement {
            Statement::ExportDeclaration(e) => e.span.start,
            _ => f.span.start,
        } as usize;
        out.push(Found {
            name: id.name.to_string(),
            params: source[params.start as usize..params.end as usize].to_string(),
            body: source[span.start as usize..span.end as usize].to_string(),
            body_at: (span.start as usize, span.end as usize),
            rule,
            checks: serde_json::Value::Array(types.params(&f.params)),
            doc: doc_before(source, starts),
        });
    }
    out
}

/// The file as the browser gets it: each server function's body a call.
pub fn for_browser(source: &str, path: &str) -> String {
    let mut found = find(source);
    if found.is_empty() {
        return source.to_string();
    }
    found.sort_by_key(|f| std::cmp::Reverse(f.body_at.0));
    let mut out = source.to_string();
    for f in &found {
        // As many lines as the body had, so every line below keeps its
        // number and the source map still points where it should.
        let call = format!(
            "{{ return __sluurp_rpc({}, {}, Array.prototype.slice.call(arguments));{} }}",
            json(path),
            json(&f.name),
            "\n".repeat(f.body.matches('\n').count())
        );
        out.replace_range(f.body_at.0..f.body_at.1, &call);
    }
    // Which function each is, for an assistant given it as a tool (`sluurp/ai`): after everything, so no
    // line moves; the declarations are hoisted.
    if !out.ends_with('\n') {
        out.push('\n');
    }
    for f in &found {
        out.push_str(&format!("try {{ Object.defineProperty({0}, \"__sluurpServer\", {{ value: {{ path: {1}, name: {2} }} }}); }} catch {{}} ", f.name, json(path), json(&f.name)));
    }
    // First line, so every other line keeps its number for the source map.
    format!("import {{ call as __sluurp_rpc }} from \"@sluurp/client/rpc\"; {out}")
}

/// What a server function's result may hold beyond plain values:
///
/// - `server.live(collection, { filter, sort, expand })`: rows that stay
///   current. Sent as a mark; the browser keeps them current over its sync
///   connection, re-read from the database as the caller, under the
///   collection's rules (see `sync`). The function does not keep running: what
///   is live is always the database's, never a session's.
/// - Promises anywhere in it, settled before it is sent.
pub const LIVE: &str = "const live = (collection, options = {}) => ({ __sluurpLive: { collection, ...options } });\n\
const settled = async (v) => {\n\
  if (v && typeof v.then === \"function\") return settled(await v);\n\
  if (Array.isArray(v)) return Promise.all(v.map(settled));\n\
  if (v && Object.getPrototypeOf(v) === Object.prototype && !v.__sluurpLive) {\n\
    const out = {};\n\
    for (const [k, x] of Object.entries(v)) out[k] = await settled(x);\n\
    return out;\n\
  }\n\
  return v;\n\
};";

/// Arguments checked against schemas from `ts_schema`, in the sandbox: what
/// is wrong, by where, or the arguments as the function gets them — a date
/// string a `Date`, and, when `loose`, `"3"` a number and `"on"` a boolean.
pub const CHECK: &str = r#"const kindOf = (v) => v === null ? "null" : Array.isArray(v) ? "a list" : v instanceof Date ? "a date" : typeof v === "object" ? "an object" : typeof v === "string" ? "text" : `a ${typeof v}`;
const said = (s) => s.enum ? s.enum.map((v) => JSON.stringify(v)).join(" or ") : "const" in s ? JSON.stringify(s.const) : s.anyOf ? s.anyOf.map(said).join(" or ") : s.format === "date-time" ? "a date" : s.type === "array" ? "a list" : s.type === "object" ? "an object" : s.type === "string" ? "text" : s.type ? `a ${s.type}` : "something else";
function check(v, s, at, wrong, loose) {
  const no = () => { wrong.push({ path: at, expected: said(s), got: kindOf(v) }); return v; };
  if (!s || typeof s !== "object") return v;
  if (s.anyOf) {
    for (const o of s.anyOf) { const w = []; const r = check(v, o, at, w, loose); if (!w.length) return r; }
    return no();
  }
  if (s.allOf) { for (const o of s.allOf) v = check(v, o, at, wrong, loose); return v; }
  if (s.not) return no();
  if (s.enum) {
    if (s.enum.includes(v)) return v;
    if (loose && typeof v === "string") { const m = s.enum.find((e) => String(e) === v); if (m !== undefined) return m; }
    return no();
  }
  if ("const" in s) return v === s.const || (loose && typeof v === "string" && String(s.const) === v) ? s.const : no();
  switch (s.type) {
    case "string":
      if (s.format === "date-time") {
        if (v instanceof Date && !isNaN(v)) return v;
        if ((typeof v === "string" || typeof v === "number") && !isNaN(new Date(v))) return new Date(v);
        return no();
      }
      return typeof v === "string" ? v : no();
    case "number":
    case "integer": {
      if (loose && typeof v === "string" && v.trim() !== "" && !isNaN(Number(v))) v = Number(v);
      return typeof v === "number" && Number.isFinite(v) && (s.type === "number" || Number.isInteger(v)) ? v : no();
    }
    case "boolean":
      if (loose && typeof v === "string" && ["true", "on", "false", ""].includes(v)) return v === "true" || v === "on";
      return typeof v === "boolean" ? v : no();
    case "null": return v === null ? v : no();
    case "array": {
      if (!Array.isArray(v)) return no();
      const pre = s.prefixItems || [];
      if (v.length < (s.minItems ?? 0) || v.length > (s.maxItems ?? Infinity)) return no();
      return v.map((x, i) => check(x, i < pre.length ? pre[i] : s.items, `${at}[${i}]`, wrong, loose));
    }
    case "object": {
      if (!v || typeof v !== "object" || Array.isArray(v) || v instanceof Date) return no();
      const out = { ...v };
      for (const k of s.required || []) if (v[k] === undefined) wrong.push({ path: `${at}.${k}`, expected: said(s.properties?.[k] || {}), got: "nothing" });
      for (const [k, x] of Object.entries(v)) {
        const p = s.properties?.[k] ?? (typeof s.additionalProperties === "object" ? s.additionalProperties : null);
        if (p && x !== undefined) out[k] = check(x, p, `${at}.${k}`, wrong, loose);
      }
      return out;
    }
  }
  return v;
}
function checked(fn, params, args, loose) {
  const wrong = [];
  const out = params.map((p, i) => {
    const v = args[i];
    if (v === undefined || (loose && v === null && !p.required)) {
      if (p.required) wrong.push({ path: p.name, expected: said(p.schema), got: "nothing" });
      return undefined;
    }
    return check(v, p.schema, p.name, wrong, loose);
  });
  if (!wrong.length) return { args: [...out, ...args.slice(params.length)] };
  const message = `${fn}: ` + wrong.map((w) => `${w.path} should be ${w.expected}, not ${w.got}`).join("; ");
  return { wrong: { status: 400, body: { status: 400, message, data: { errors: wrong } } } };
}"#;

/// The module the sandbox runs for one call: the function, alone, with
/// `server` bound to the request's context and the call's arguments.
pub fn module(f: &Found) -> String {
    // A call from `sluurp/rpc` says `serial`: its arguments are a sluurp/serial
    // string, and so is the answer. One written by hand sends a JSON array.
    format!(
        "{SERIAL}\n{CHECK}\nexport const rule = {rule};\nexport const method = \"POST\";\n\
         {LIVE}\n\
         export default async function (ctx) {{\n\
         const server = Object.assign(Object.create(ctx), {{ live }});\n\
         const rich = ctx.body?.serial === true;\n\
         const given = rich && typeof ctx.body.args === \"string\" ? parse(ctx.body.args) : ctx.body?.args;\n\
         const sure = checked({fname}, {checks}, Array.isArray(given) ? given : [], !rich);\n\
         if (sure.wrong) return sure.wrong;\n\
         const args = sure.args;\n\
         const out = await settled(await (async function {name}{params} {body}).apply(null, args));\n\
         return rich ? {{ serial: stringify(out) }} : out;\n\
         }}\n",
        rule = json(&f.rule),
        fname = json(&f.name),
        checks = f.checks,
        name = f.name,
        params = f.params,
        body = f.body,
    )
}

/// Every server function of the app in `dir`, by the file it is written in (a path from `dir`): what the
/// API's description lists (see `openapi`). Not in `node_modules`, `vendor` or what Sluurp keeps (`_`).
pub fn all_in(dir: &std::path::Path) -> Vec<(String, Found)> {
    fn walk(root: &std::path::Path, dir: &std::path::Path, depth: usize, out: &mut Vec<(String, Found)>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        let mut entries: Vec<_> = entries.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let name = e.file_name().to_string_lossy().to_string();
            if name.starts_with('.') || name.starts_with('_') || name == "node_modules" || name == "vendor" {
                continue;
            }
            let path = e.path();
            if path.is_dir() {
                if depth < 8 {
                    walk(root, &path, depth + 1, out);
                }
                continue;
            }
            let Some(rel) = path.strip_prefix(root).ok().map(|r| r.to_string_lossy().replace('\\', "/")) else { continue };
            if checked_path(&rel).is_none() {
                continue;
            }
            let Ok(source) = std::fs::read_to_string(&path) else { continue };
            if !maybe(&source) {
                continue;
            }
            out.extend(find(&source).into_iter().map(|f| (rel.clone(), f)));
        }
    }
    let mut out = Vec::new();
    walk(dir, dir, 0, &mut out);
    out
}

/// A call's arguments as the function takes them: a JSON array as it is, or an object by the parameters'
/// names (`{ "o": {…}, "when": "…" }`), which is how the API's description shows each function.
pub fn arguments(f: &Found, given: serde_json::Value) -> serde_json::Value {
    match given {
        serde_json::Value::Object(mut by_name) => serde_json::Value::Array(
            f.checks
                .as_array()
                .map(|ps| ps.iter().map(|p| by_name.remove(p["name"].as_str().unwrap_or("")).unwrap_or(serde_json::Value::Null)).collect())
                .unwrap_or_default(),
        ),
        serde_json::Value::Null => serde_json::Value::Array(Vec::new()),
        other => other,
    }
}

/// A file path from a call, checked: a page of the app, never outside it.
pub fn checked_path(path: &str) -> Option<String> {
    let path = path.trim_start_matches('/');
    let ok = !path.is_empty()
        && path.len() <= 256
        && !path
            .split('/')
            .any(|p| p.is_empty() || p == "." || p == "..")
        && [".ts", ".tsx", ".js", ".jsx"]
            .iter()
            .any(|e| path.ends_with(e))
        && path
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-".contains(c));
    ok.then(|| path.to_string())
}

fn json(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| "\"\"".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maybe_is_the_directive_not_words_about_it() {
        assert!(maybe("export async function f() {\n  \"use server\";\n}"));
        assert!(maybe("function f() { 'use server'; return 1 }"));
        assert!(!maybe(
            "const text = \"Mark a function \\\"use server\\\" and call it\";"
        ));
        assert!(!maybe("// write \"use server\" in the body"));
        assert!(!maybe("const said = 'use server';"));
    }

    const PAGE: &str = r#"import { secret } from "./x";
export async function addTodo(title: string) {
  "use server";
  return server.collection("todos").create({ title });
}
async function onlyStaff(n: number) {
  "use server";
  "allow: @request.auth.staff = true";
  return n * 2;
}
export function plain() { return 1; }
"#;

    #[test]
    fn server_functions_are_found_with_their_rules() {
        let found = find(PAGE);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].name, "addTodo");
        assert_eq!(found[0].rule, DEFAULT_RULE);
        assert!(uses_client(
            "// a page\n\"use client\";\nexport default () => null;"
        ));
        assert!(!uses_client("export default () => \"use client\";"));
        assert_eq!(found[0].params, "(title: string)");
        assert_eq!(found[1].rule, "@request.auth.staff = true");
    }

    #[test]
    fn the_browser_never_sees_a_body() {
        let out = for_browser(PAGE, "pages/todo.tsx");
        assert!(!out.contains("server.collection"), "{out}");
        assert!(!out.contains("n * 2"), "{out}");
        assert!(
            out.contains(r#"__sluurp_rpc("pages/todo.tsx", "addTodo""#),
            "{out}"
        );
        assert!(out.contains("export function plain() { return 1; }"));
        // Each stub says which function it is: an assistant given it as a tool (sluurp/ai).
        assert!(out.contains(r#"Object.defineProperty(addTodo, "__sluurpServer", { value: { path: "pages/todo.tsx", name: "addTodo" } })"#), "{out}");
        // One line more, at the end: which function each stub is.
        assert_eq!(
            out.lines().count(),
            PAGE.lines().count() + 1,
            "lines keep their numbers"
        );
    }

    #[test]
    fn only_a_page_of_the_app_may_be_named() {
        assert_eq!(
            checked_path("/pages/todo.tsx").as_deref(),
            Some("pages/todo.tsx")
        );
        assert!(checked_path("../secret.ts").is_none());
        assert!(checked_path("pages/../../x.ts").is_none());
        assert!(checked_path("schema.json").is_none());
    }
}
