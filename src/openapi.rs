//! `GET /api/openapi.json`: the project's REST API as an OpenAPI 3.1
//! document, generated from what is there now — every collection's
//! records, with its fields as a schema and its rules in words; signing in;
//! and the app's own functions. Generated, it cannot drift: a field added
//! is in it at once, and so is a rule changed.
//!
//! For superusers: it describes the whole schema, which is more than any
//! one caller may read. Tools that make clients from OpenAPI
//! (openapi-generator, openapi-typescript) read it as it is.

use crate::api::Ctx;
use crate::error::Result;
use crate::schema::{Collection, Field, FieldType};
use axum::Json;
use serde_json::{json, Map, Value};

/// `GET /api/openapi.json`.
pub async fn handler(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("reading the API's description")?;
    let collections = ctx.db.list_collections().await?;
    let functions = functions(&ctx);
    let mut doc = document(&collections, &functions);
    if let Some(dir) = ctx.public_dir.as_ref() {
        server_functions(&mut doc, &crate::rpc::all_in(dir));
    }
    Ok(Json(doc))
}

/// A function of the app: its name, method, and who may call it.
pub struct Function {
    pub name: String,
    pub method: String,
    pub rule: Option<String>,
}

/// The app's `functions/`: each file's name, and its `method` and `rule`
/// as it exports them (read off the source, since running it to ask would
/// run it).
fn functions(ctx: &Ctx) -> Vec<Function> {
    let Some(dir) = ctx
        .public_dir
        .as_ref()
        .map(|d| d.join(crate::functions::DIRECTORY))
    else {
        return Vec::new();
    };
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let exported = |source: &str, name: &str| -> Option<String> {
        let at = source.find(&format!("export const {name}"))?;
        let rest = &source[at..];
        let open = rest.find(['"', '\'', '`'])?;
        let quote = rest[open..].chars().next()?;
        let close = rest[open + 1..].find(quote)?;
        Some(rest[open + 1..open + 1 + close].to_string())
    };
    let mut out: Vec<Function> = entries
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let file = path.file_name()?.to_str()?.to_string();
            let name = file
                .strip_suffix(".ts")
                .or_else(|| file.strip_suffix(".js"))?
                .to_string();
            if name.starts_with('_') || name.contains('.') {
                return None;
            }
            let source = std::fs::read_to_string(&path).ok()?;
            Some(Function {
                method: exported(&source, "method")
                    .unwrap_or_else(|| "POST".into())
                    .to_uppercase(),
                rule: exported(&source, "rule"),
                name,
            })
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// The app's `"use server"` functions, each at `POST /api/rpc/<file>/<name>`: its arguments by name, as its
/// parameters' types say (see `ts_schema`), checked so when it is called.
pub fn server_functions(doc: &mut Value, found: &[(String, crate::rpc::Found)]) {
    if found.is_empty() {
        return;
    }
    if let Some(tags) = doc["tags"].as_array_mut() {
        tags.push(json!({ "name": "server functions", "description": "The app's \"use server\" functions, called as the page calls them" }));
    }
    let Some(paths) = doc["paths"].as_object_mut() else { return };
    for (file, f) in found {
        let mut props = Map::new();
        let mut required = Vec::new();
        for p in f.checks.as_array().into_iter().flatten() {
            let name = p["name"].as_str().unwrap_or_default().to_string();
            if p["required"] == true {
                required.push(json!(name));
            }
            props.insert(name, p["schema"].clone());
        }
        let mut body = json!({ "type": "object", "properties": props });
        if !required.is_empty() {
            body["required"] = Value::Array(required.clone());
        }
        let rule = (!f.rule.is_empty()).then_some(f.rule.as_str()).unwrap_or("");
        let op = json!({ "post": {
            "tags": ["server functions"],
            "operationId": format!("{}_{}", file.trim_end_matches(|c: char| c != '.').trim_end_matches('.').replace(['/', '-', '.'], "_"), f.name),
            "summary": format!("{} ({file})", f.name),
            "description": format!("{}. Runs as the caller. Arguments that don't match the parameters' types are answered 400.", who(Some(rule))),
            "requestBody": { "required": !required.is_empty(), "content": { "application/json": { "schema": body } } },
            "responses": {
                "200": { "description": "What it returned" },
                "400": { "description": "An argument is not what its parameter says", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Error" } } } },
                "403": { "description": "Its rule refused the caller" }
            }
        } });
        paths.insert(format!("/api/rpc/{file}/{}", f.name), op);
    }
}

/// A rule as a reader should understand it.
fn who(rule: Option<&str>) -> String {
    match rule.map(str::trim) {
        None => "Access rule: superusers only".into(),
        Some("") => "Access rule: anyone".into(),
        Some(r) => format!("Access rule: `{r}`"),
    }
}

/// One field as JSON Schema.
fn field_schema(f: &Field) -> Value {
    let mut s = match f.field_type {
        FieldType::Number => json!({ "type": "number" }),
        FieldType::Bool => json!({ "type": "boolean" }),
        FieldType::Date => json!({ "type": "string", "format": "date-time" }),
        FieldType::Email => json!({ "type": "string", "format": "email" }),
        FieldType::Url => json!({ "type": "string", "format": "uri" }),
        FieldType::Json => json!({}),
        FieldType::Relation => json!({
            "type": "string",
            "description": format!("ID of a {} record", f.relation.as_deref().unwrap_or("related")),
        }),
        FieldType::File => {
            json!({ "type": "string", "description": "File name; upload with multipart/form-data" })
        }
        _ => json!({ "type": "string" }),
    };
    if f.field_type == FieldType::Select && !f.values.is_empty() {
        s["enum"] = json!(f.values);
    }
    s
}

fn schema_name(collection: &str) -> String {
    collection
        .split('_')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let mut c = p.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        })
        .collect::<String>()
}

/// The list parameters with examples in this collection's own words: its relations to expand, a field of it to
/// filter and sort on.
fn list_params_for(c: &Collection, all: &Value) -> Value {
    use crate::schema::FieldType as T;
    let field = |t: &[T]| c.schema.iter().find(|f| t.contains(&f.field_type)).map(|f| f.name.clone());
    let relations: Vec<&str> = c.schema.iter().filter(|f| f.field_type == T::Relation).map(|f| f.name.as_str()).take(2).collect();
    let filter = if let Some(f) = c.schema.iter().find(|f| f.field_type == T::Select && !f.values.is_empty()) {
        format!("{} = \"{}\"", f.name, f.values[0])
    } else if let Some(f) = field(&[T::Bool]) {
        format!("{f} = true")
    } else if let Some(f) = field(&[T::Number]) {
        format!("{f} > 0")
    } else if let Some(f) = field(&[T::Text, T::Email]) {
        format!("{f} ~ \"a\"")
    } else {
        "created_at > \"2026-01-01\"".into()
    };
    let sort = match field(&[T::Text, T::Date, T::Number]) {
        Some(f) => format!("-created_at,{f}"),
        None => "-created_at".into(),
    };
    let mut out = all.clone();
    for p in out.as_array_mut().into_iter().flatten() {
        let said = match p["name"].as_str() {
            Some("filter") => format!("Which records, e.g. `{filter}`"),
            Some("sort") => format!("Comma-separated fields, `-` for descending: `{sort}`"),
            Some("expand") if !relations.is_empty() => format!("Relations to include, e.g. `{}`", relations.join(",")),
            Some("expand") => "Relations to include (this collection has none)".into(),
            _ => continue,
        };
        p["description"] = json!(said);
    }
    out
}

/// The document for these collections and functions.
pub fn document(collections: &[Collection], functions: &[Function]) -> Value {
    let mut paths = Map::new();
    let mut schemas = Map::new();
    let mut tags = Vec::new();

    schemas.insert(
        "Error".into(),
        json!({ "type": "object", "properties": { "status": { "type": "integer" }, "message": { "type": "string" } } }),
    );

    let list_params = json!([
        { "name": "filter", "in": "query", "schema": { "type": "string" }, "description": "Which records, e.g. `status in (\"open\", \"waiting\") && pupil.class.name = \"4A\"`" },
        { "name": "sort", "in": "query", "schema": { "type": "string" }, "description": "Comma-separated fields, `-` for descending: `-created_at,title`" },
        { "name": "page", "in": "query", "schema": { "type": "integer", "minimum": 1 } },
        { "name": "perPage", "in": "query", "schema": { "type": "integer", "minimum": 1, "maximum": 500 } },
        { "name": "search", "in": "query", "schema": { "type": "string" }, "description": "Full-text search" },
        { "name": "expand", "in": "query", "schema": { "type": "string" }, "description": "Relations to include, e.g. `pupil,pupil.class`" },
        { "name": "near", "in": "query", "schema": { "type": "string" }, "description": "Rank by similarity to this text" },
        { "name": "asOf", "in": "query", "schema": { "type": "string" }, "description": "Read as of a date (collections with history)" }
    ]);
    let id_param =
        json!({ "name": "id", "in": "path", "required": true, "schema": { "type": "string" } });
    let errors = json!({
        "400": { "description": "Bad request", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Error" } } } },
        "403": { "description": "Forbidden", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Error" } } } },
        "404": { "description": "Not found", "content": { "application/json": { "schema": { "$ref": "#/components/schemas/Error" } } } }
    });
    let with = |ok: Value| {
        let mut all = errors.as_object().unwrap().clone();
        for (k, v) in ok.as_object().unwrap() {
            all.insert(k.clone(), v.clone());
        }
        Value::Object(all)
    };

    for c in collections
        .iter()
        .filter(|c| !c.name.starts_with('_') || c.name == "_users" || c.name == "_superusers")
    {
        let tag = c.name.clone();
        let kind = if c.is_view() {
            "Read-only view"
        } else if c.carries_identity() {
            "Users who can sign in"
        } else {
            ""
        };
        tags.push(json!({ "name": tag, "description": kind }));
        let name = schema_name(&c.name);

        let mut props = Map::new();
        props.insert("id".into(), json!({ "type": "string", "readOnly": true }));
        props.insert(
            "created_at".into(),
            json!({ "type": "string", "format": "date-time", "readOnly": true }),
        );
        props.insert(
            "updated_at".into(),
            json!({ "type": "string", "format": "date-time", "readOnly": true }),
        );
        for by in ["created_by", "updated_by"] {
            props.insert(by.into(), json!({ "type": "string", "readOnly": true, "description": "The id of who wrote it; empty for the system." }));
        }
        if c.carries_identity() {
            props.insert(
                "email".into(),
                json!({ "type": "string", "format": "email" }),
            );
            props.insert(
                "verified".into(),
                json!({ "type": "boolean", "readOnly": true }),
            );
        }
        let mut input = Map::new();
        let mut required = Vec::new();
        for f in &c.schema {
            props.insert(f.name.clone(), field_schema(f));
            input.insert(f.name.clone(), field_schema(f));
            if f.required {
                required.push(json!(f.name));
            }
        }
        props.insert("expand".into(), json!({ "type": "object", "description": "Related records, when requested with `expand`", "readOnly": true }));
        schemas.insert(
            name.clone(),
            json!({ "type": "object", "properties": props }),
        );
        schemas.insert(
            format!("{name}Page"),
            json!({ "type": "object", "properties": {
                "items": { "type": "array", "items": { "$ref": format!("#/components/schemas/{name}") } },
                "page": { "type": "integer" }, "perPage": { "type": "integer" },
                "totalItems": { "type": "integer" }, "totalPages": { "type": "integer" } } }),
        );
        if !c.is_view() {
            let mut s = json!({ "type": "object", "properties": input });
            if !required.is_empty() {
                s["required"] = Value::Array(required);
            }
            schemas.insert(format!("{name}Input"), s);
        }
        let record = json!({ "$ref": format!("#/components/schemas/{name}") });
        let body = json!({ "required": true, "content": { "application/json": { "schema": { "$ref": format!("#/components/schemas/{name}Input") } } } });
        let rule = |action: &str| {
            who(match action {
                "list" => c.rules.list.as_deref(),
                "view" => c.rules.view.as_deref(),
                "create" => c.rules.create.as_deref(),
                "update" => c.rules.update.as_deref(),
                _ => c.rules.delete.as_deref(),
            })
        };

        let mut list = json!({
            "get": {
                "tags": [tag], "operationId": format!("list_{}", c.name), "summary": "List records",
                "description": rule("list"), "parameters": list_params_for(c, &list_params),
                "responses": with(json!({ "200": { "description": "A page of records", "content": { "application/json": { "schema": { "$ref": format!("#/components/schemas/{name}Page") } } } } }))
            }
        });
        let mut one = json!({
            "get": {
                "tags": [tag], "operationId": format!("get_{}", c.name), "summary": "Get a record",
                "description": rule("view"),
                "parameters": [id_param, { "name": "expand", "in": "query", "schema": { "type": "string" } }],
                "responses": with(json!({ "200": { "description": "The record", "content": { "application/json": { "schema": record } } } }))
            }
        });
        if !c.is_view() {
            list["post"] = json!({
                "tags": [tag], "operationId": format!("create_{}", c.name), "summary": "Create a record",
                "description": rule("create"), "requestBody": body,
                "responses": with(json!({ "201": { "description": "Created", "content": { "application/json": { "schema": record } } } }))
            });
            one["patch"] = json!({
                "tags": [tag], "operationId": format!("update_{}", c.name), "summary": "Update a record",
                "description": rule("update"), "parameters": [id_param], "requestBody": body,
                "responses": with(json!({ "200": { "description": "Updated", "content": { "application/json": { "schema": record } } } }))
            });
            one["delete"] = json!({
                "tags": [tag], "operationId": format!("delete_{}", c.name), "summary": "Delete a record",
                "description": rule("delete"), "parameters": [id_param],
                "responses": with(json!({ "200": { "description": "Deleted" } }))
            });
        }
        paths.insert(format!("/api/collections/{}/records", c.name), list);
        paths.insert(format!("/api/collections/{}/records/{{id}}", c.name), one);
        paths.insert(
            format!("/api/collections/{}/aggregate", c.name),
            json!({ "get": {
                "tags": [tag], "operationId": format!("aggregate_{}", c.name), "summary": "Count and total records",
                "description": rule("list"),
                "parameters": [
                    { "name": "op", "in": "query", "schema": { "type": "string", "enum": ["count", "sum", "avg", "min", "max"] } },
                    { "name": "field", "in": "query", "schema": { "type": "string" } },
                    { "name": "group", "in": "query", "schema": { "type": "string" } },
                    { "name": "filter", "in": "query", "schema": { "type": "string" } }
                ],
                "responses": with(json!({ "200": { "description": "Groups" } }))
            } }),
        );
        if c.carries_identity() {
            paths.insert(
                format!("/api/collections/{}/auth-with-password", c.name),
                json!({ "post": {
                    "tags": [tag], "operationId": format!("sign_in_{}", c.name), "summary": "Sign in with a password",
                    "security": [],
                    "requestBody": { "required": true, "content": { "application/json": { "schema": {
                        "type": "object", "required": ["identity", "password"],
                        "properties": { "identity": { "type": "string", "format": "email" }, "password": { "type": "string", "format": "password" } } } } } },
                    "responses": with(json!({ "200": { "description": "A token and the signed-in record" } }))
                } }),
            );
        }
    }

    if !functions.is_empty() {
        tags.push(json!({ "name": "functions", "description": "The app's own endpoints" }));
    }
    for f in functions {
        let op = json!({
            "tags": ["functions"], "operationId": format!("fn_{}", f.name.replace('-', "_")),
            "summary": format!("Call {}", f.name), "description": who(f.rule.as_deref()),
            "responses": with(json!({ "200": { "description": "The function's result" } }))
        });
        let mut entry = Map::new();
        entry.insert(
            if f.method == "GET" {
                "get".into()
            } else {
                "post".into()
            },
            op,
        );
        paths.insert(format!("/api/fn/{}", f.name), Value::Object(entry));
    }

    json!({
        "openapi": "3.1.0",
        "info": { "title": "Sluurp API", "version": env!("CARGO_PKG_VERSION"),
                  "description": "Generated from the current schema." },
        "servers": [{ "url": "/" }],
        "tags": tags,
        "security": [{ "bearer": [] }],
        "paths": paths,
        "components": {
            "securitySchemes": { "bearer": { "type": "http", "scheme": "bearer", "description": "The token from signing in, sent as `Authorization: <token>`" } },
            "schemas": schemas
        }
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_become_schema_names() {
        assert_eq!(super::schema_name("absence_counts"), "AbsenceCounts");
        assert_eq!(super::schema_name("_users"), "Users");
    }
}
