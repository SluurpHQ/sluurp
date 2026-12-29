//! Signing an agent in with OAuth, as MCP has it, so no key is copied by hand: Claude Code (or any client)
//! finds where to sign in (`/.well-known/…`), registers itself, sends the person to `/oauth/authorize`, where a
//! superuser signed in to the admin allows it (reading only, or reading and writing), and changes the code it
//! gets back, with its PKCE verifier, for a key at `/oauth/token`. The key is an MCP key like any other: listed
//! in AI → Agents under the client's name, removed there.

use crate::api::{AppState, Ctx};
use crate::error::{Error, Result};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::Json;
use serde_json::{Value, json};
use sha2::Digest;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// Registered clients, by id: their name and where they may be sent back to.
const CLIENTS_SETTING: &str = "mcp.clients";

/// A code given out, waiting to be changed for a key (ten minutes at most).
struct Code {
    client: String,
    redirect: String,
    challenge: String,
    scope: String,
    project: String,
    until: std::time::Instant,
}
static CODES: LazyLock<Mutex<HashMap<String, Code>>> = LazyLock::new(Default::default);

fn random(n: usize) -> String {
    (0..n).map(|_| format!("{:02x}", rand::random::<u8>())).collect()
}

/// Where this server is, as the client reached it.
pub fn origin(headers: &HeaderMap) -> String {
    let host = headers.get("x-forwarded-host").or_else(|| headers.get(axum::http::header::HOST)).and_then(|v| v.to_str().ok()).unwrap_or("localhost");
    let scheme = headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()).unwrap_or(if host.starts_with("localhost") || host.starts_with("127.") { "http" } else { "https" });
    format!("{scheme}://{host}")
}

/// `GET /.well-known/oauth-protected-resource`: where `/mcp`'s keys come from.
pub async fn resource(headers: HeaderMap) -> Json<Value> {
    let o = origin(&headers);
    Json(json!({ "resource": format!("{o}/mcp"), "authorization_servers": [o], "bearer_methods_supported": ["header"] }))
}

/// `GET /.well-known/oauth-authorization-server`: how to sign in.
pub async fn metadata(headers: HeaderMap) -> Json<Value> {
    let o = origin(&headers);
    Json(json!({
        "issuer": o,
        "authorization_endpoint": format!("{o}/oauth/authorize"),
        "token_endpoint": format!("{o}/oauth/token"),
        "registration_endpoint": format!("{o}/oauth/register"),
        "response_types_supported": ["code"],
        "grant_types_supported": ["authorization_code"],
        "code_challenge_methods_supported": ["S256"],
        "token_endpoint_auth_methods_supported": ["none"],
        "scopes_supported": ["read", "write"],
    }))
}

/// `POST /oauth/register`: a client says who it is and where it may be sent back to (RFC 7591).
pub async fn register(State(state): State<AppState>, Json(body): Json<Value>) -> Result<Response> {
    let redirects: Vec<String> = body["redirect_uris"].as_array().into_iter().flatten().filter_map(|u| u.as_str().map(str::to_string)).collect();
    // Back to the client's own machine, or an https address: never a plain http one elsewhere.
    if redirects.is_empty() || !redirects.iter().all(|u| u.starts_with("https://") || u.starts_with("http://localhost") || u.starts_with("http://127.0.0.1")) {
        return Err(Error::bad("redirect_uris: localhost or https addresses"));
    }
    let control = state.projects.get(crate::projects::DEFAULT_PROJECT).await?;
    let mut clients: HashMap<String, Value> = control.setting(CLIENTS_SETTING).await?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let id = format!("mcp_{}", random(12));
    let name = body["client_name"].as_str().unwrap_or("An agent").chars().take(80).collect::<String>();
    clients.insert(id.clone(), json!({ "name": name, "redirect_uris": redirects }));
    control.put_setting(CLIENTS_SETTING, &serde_json::to_string(&clients).unwrap_or_default()).await?;
    Ok((StatusCode::CREATED, Json(json!({ "client_id": id, "client_name": name, "redirect_uris": redirects, "token_endpoint_auth_method": "none", "grant_types": ["authorization_code"], "response_types": ["code"] }))).into_response())
}

async fn client(state: &AppState, id: &str) -> Result<Value> {
    let control = state.projects.get(crate::projects::DEFAULT_PROJECT).await?;
    let clients: HashMap<String, Value> = control.setting(CLIENTS_SETTING).await?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    clients.get(id).cloned().ok_or_else(|| Error::bad("an unknown client: register it first"))
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// `GET /oauth/authorize`: the page where a superuser allows the agent, in the admin's look.
pub async fn authorize(State(state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let get = |k: &str| q.get(k).cloned().unwrap_or_default();
    let c = match client(&state, &get("client_id")).await {
        Ok(c) => c,
        Err(e) => return (StatusCode::BAD_REQUEST, e.to_string()).into_response(),
    };
    let redirect = get("redirect_uri");
    if !c["redirect_uris"].as_array().is_some_and(|l| l.iter().any(|u| u == redirect.as_str())) {
        return (StatusCode::BAD_REQUEST, "redirect_uri is not one the client registered").into_response();
    }
    if get("code_challenge").is_empty() || get("code_challenge_method") != "S256" {
        return (StatusCode::BAD_REQUEST, "PKCE (S256) is required").into_response();
    }
    let name = escape(c["name"].as_str().unwrap_or("An agent"));
    let asked = serde_json::to_string(&q).unwrap_or_default().replace("</", "<\\/");
    Html(format!(r#"<!doctype html><html class="dark"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1"><title>Allow {name}</title>
<link rel="stylesheet" href="/_/tw.css"><link rel="stylesheet" href="/_/tw-admin.css"><link rel="stylesheet" href="/_/theme.css">
<style>body{{background:var(--background);color:var(--foreground);font:14px/1.5 var(--sans,system-ui)}}</style></head>
<body class="grid min-h-svh place-items-center p-4">
<main class="flex w-full max-w-sm flex-col gap-4 rounded-xl border bg-card p-6">
  <h1 class="text-lg font-semibold">Allow {name}?</h1>
  <p id="said" class="text-sm text-muted-foreground">It will work on this app as you: read and change its components, look at them, and use the admin's screens.</p>
  <label class="flex items-center gap-2 text-sm"><input type="radio" name="scope" value="write" checked> Read and write</label>
  <label class="flex items-center gap-2 text-sm"><input type="radio" name="scope" value="read"> Read only: it looks, and changes nothing</label>
  <div class="flex gap-2">
    <button id="allow" class="inline-flex h-9 items-center rounded-md bg-primary px-4 text-sm font-medium text-primary-foreground">Allow</button>
    <button id="deny" class="inline-flex h-9 items-center rounded-md border px-4 text-sm">Deny</button>
  </div>
</main>
<script type="module">
const asked = {asked};
const back = (params) => {{ const u = new URL(asked.redirect_uri); for (const [k, v] of Object.entries(params)) u.searchParams.set(k, v); if (asked.state) u.searchParams.set("state", asked.state); location.href = u.href; }};
// The admin's sign-in, kept in this browser: a superuser's, for the default project.
const kept = (() => {{ try {{ return JSON.parse(localStorage.getItem("sluurp.admin.auth.default") || "null"); }} catch {{ return null; }} }})();
if (!kept?.token) {{
  document.getElementById("said").innerHTML = 'Sign in to the <a class="underline" href="/_/">admin</a> first, then come back to this page.';
  document.getElementById("allow").disabled = true;
}}
document.getElementById("deny").onclick = () => back({{ error: "access_denied" }});
document.getElementById("allow").onclick = async () => {{
  const scope = document.querySelector('input[name=scope]:checked').value;
  const r = await fetch("/api/admin/mcp/authorize", {{ method: "POST", headers: {{ Authorization: kept.token, "Content-Type": "application/json" }}, body: JSON.stringify({{ ...asked, scope }}) }});
  if (!r.ok) {{ document.getElementById("said").textContent = "Not allowed: " + await r.text(); return; }}
  back({{ code: (await r.json()).code }});
}};
</script></body></html>"#)).into_response()
}

/// `POST /api/admin/mcp/authorize`: a superuser allows a client; a code for it, once.
pub async fn approve(State(state): State<AppState>, ctx: Ctx, Json(body): Json<Value>) -> Result<Json<Value>> {
    ctx.require_superuser("allowing an agent")?;
    let get = |k: &str| body[k].as_str().unwrap_or("").to_string();
    let c = client(&state, &get("client_id")).await?;
    let redirect = get("redirect_uri");
    if !c["redirect_uris"].as_array().is_some_and(|l| l.iter().any(|u| u == redirect.as_str())) {
        return Err(Error::bad("redirect_uri is not one the client registered"));
    }
    let code = random(24);
    CODES.lock().expect("codes").insert(code.clone(), Code {
        client: get("client_id"),
        redirect,
        challenge: get("code_challenge"),
        scope: if get("scope") == "read" { "read".into() } else { "write".into() },
        project: ctx.project.clone(),
        until: std::time::Instant::now() + std::time::Duration::from_secs(600),
    });
    Ok(Json(json!({ "code": code })))
}

/// `POST /oauth/token`: a code and its PKCE verifier changed for a key, once.
pub async fn token(State(state): State<AppState>, axum::Form(form): axum::Form<HashMap<String, String>>) -> Response {
    let fail = |e: &str| (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response();
    if form.get("grant_type").map(String::as_str) != Some("authorization_code") {
        return fail("unsupported_grant_type");
    }
    let Some(code) = form.get("code").and_then(|c| CODES.lock().expect("codes").remove(c)) else {
        return fail("invalid_grant");
    };
    let verifier = form.get("code_verifier").cloned().unwrap_or_default();
    let challenge = base64::Engine::encode(&base64::engine::general_purpose::URL_SAFE_NO_PAD, sha2::Sha256::digest(verifier.as_bytes()));
    if code.until < std::time::Instant::now()
        || challenge != code.challenge
        || form.get("client_id").is_some_and(|c| *c != code.client)
        || form.get("redirect_uri").is_some_and(|r| *r != code.redirect)
    {
        return fail("invalid_grant");
    }
    let name = client(&state, &code.client).await.ok().and_then(|c| c["name"].as_str().map(str::to_string)).unwrap_or_else(|| "An agent".into());
    match crate::mcp::issue_key(&state, &name, &code.scope, &code.project).await {
        Ok(key) => Json(json!({ "access_token": key, "token_type": "Bearer", "scope": code.scope })).into_response(),
        Err(e) => e.into_response(),
    }
}
