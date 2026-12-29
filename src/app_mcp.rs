//! The app's own MCP server: its sections' tools, for its agents and anybody's.
//!
//! ```ts
//! // tools/messages.ts: the Messages section's tools
//! /** Save a draft in the caller's Drafts, to finish and send later. */
//! export async function saveDraft(to: string[], subject: string, body: string) {
//!   return server.collection("drafts").create({ owner: server.auth.id, to, subject, body });
//! }
//! ```
//!
//! Each file in `tools/` is a section; each function it exports, a tool named `<section>_<function>`, described
//! by its doc comment and its parameters' types (as a `"use server"` function is, see `rpc`). `POST /api/mcp`
//! speaks MCP (JSON-RPC, the Streamable HTTP transport, each answer a JSON body) as the caller: a tool runs as
//! the person asking, so every collection rule holds, and a function may narrow who calls it with
//! `"allow: <rule>"`. The app's assistant uses these tools; so may Claude, Cursor or any MCP client, with the
//! person's token. `tools/` is server code: its files are never served.

use crate::api::Ctx;
use crate::error::{Error, Result};
use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

/// The folder whose files are sections of tools.
pub const DIR: &str = "tools";

/// One tool: its section's file, its function, and how it is described.
pub struct Tool {
    pub path: String,
    pub function: crate::rpc::Found,
    pub name: String,
}

impl Tool {
    pub fn described(&self) -> Value {
        let description = if self.function.doc.is_empty() { self.function.name.clone() } else { self.function.doc.clone() };
        json!({ "name": self.name, "description": description, "inputSchema": self.function.input_schema() })
    }
}

/// The app's sections' files: `tools/*.ts`, from the folder being served or the deployed bundle.
async fn files(ctx: &Ctx) -> Vec<String> {
    let mut out: Vec<String> = if let Some(dir) = ctx.public_dir.as_ref() {
        std::fs::read_dir(dir.join(DIR))
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(|n| format!("{DIR}/{n}")))
            .collect()
    } else if let (Some(app), Ok(control)) = (ctx.app.as_ref(), ctx.projects.control().await) {
        crate::bundles::channel_paths(control.as_ref(), &app.channel).await.unwrap_or_default()
    } else {
        Vec::new()
    };
    out.retain(|p| {
        p.strip_prefix(&format!("{DIR}/")).is_some_and(|n| !n.contains('/'))
            && [".ts", ".tsx", ".js", ".jsx"].iter().any(|x| p.ends_with(x))
            && crate::rpc::checked_path(p).is_some()
    });
    out.sort();
    out
}

/// Every tool the app's sections offer.
pub async fn tools(ctx: &Ctx) -> Vec<Tool> {
    let mut out = Vec::new();
    for path in files(ctx).await {
        let Some(source) = crate::api::app_file(ctx, &path).await else { continue };
        let section = path.trim_start_matches(&format!("{DIR}/")).split('.').next().unwrap_or("").replace(|c: char| !c.is_ascii_alphanumeric() && c != '_', "_");
        for function in crate::rpc::find_exported(&source) {
            let name = format!("{section}_{}", function.name);
            out.push(Tool { path: path.clone(), function, name });
        }
    }
    out
}

/// A tool run as the caller: its answer, or what went wrong.
pub async fn call(ctx: &Ctx, name: &str, input: Value) -> Result<Value> {
    let tool = tools(ctx).await.into_iter().find(|t| t.name == name).ok_or_else(|| Error::NotFound(format!("tool {name:?}")))?;
    let args = crate::rpc::arguments(&tool.function, input);
    crate::api::run_server_function_found(ctx, &tool.function, args).await
}

/// `POST /api/mcp`.
pub async fn endpoint(ctx: Ctx, Json(body): Json<Value>) -> Response {
    let one = |msg: Value| {
        let ctx = &ctx;
        async move {
            let id = msg.get("id").cloned()?;
            let params = &msg["params"];
            let result: std::result::Result<Value, (i64, String)> = match msg["method"].as_str().unwrap_or("") {
                "initialize" => Ok(json!({
                    "protocolVersion": params["protocolVersion"].as_str().unwrap_or("2025-06-18"),
                    "capabilities": { "tools": { "listChanged": false } },
                    "serverInfo": { "name": "app", "version": env!("CARGO_PKG_VERSION") },
                })),
                "ping" => Ok(json!({})),
                "tools/list" => Ok(json!({ "tools": tools(ctx).await.iter().map(Tool::described).collect::<Vec<_>>() })),
                "tools/call" => {
                    let name = params["name"].as_str().unwrap_or("");
                    let input = params.get("arguments").cloned().unwrap_or(json!({}));
                    Ok(match call(ctx, name, input).await {
                        Ok(v) => json!({ "content": [{ "type": "text", "text": if let Value::String(s) = &v { s.clone() } else { v.to_string() } }], "structuredContent": if v.is_object() { v } else { json!({ "result": v }) } }),
                        Err(e) => json!({ "content": [{ "type": "text", "text": e.to_string() }], "isError": true }),
                    })
                }
                other => Err((-32601, format!("no method {other}"))),
            };
            Some(match result {
                Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
                Err((code, message)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }),
            })
        }
    };
    match body {
        Value::Array(batch) => {
            let mut out = Vec::new();
            for m in batch {
                out.extend(one(m).await);
            }
            if out.is_empty() { StatusCode::ACCEPTED.into_response() } else { Json(Value::Array(out)).into_response() }
        }
        m => match one(m).await {
            Some(answer) => Json(answer).into_response(),
            // A notification (`notifications/initialized`): nothing to answer.
            None => StatusCode::ACCEPTED.into_response(),
        },
    }
}
