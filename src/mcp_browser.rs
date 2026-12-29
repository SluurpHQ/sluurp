//! An admin of its own for agents, when nobody has one open: the browser on this machine (Chrome, Edge or
//! Chromium, or `SLUURP_BROWSER`) started headless, signed in as the project's first superuser by a link used
//! once, on the Storyboard. It answers the admin's tools as an open tab does (see `mcp`), and is closed after ten
//! minutes without a call. A person's own admin, opened, takes over from it.

use crate::api::AppState;
use crate::auth::{self, Auth};
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};
use serde_json::json;
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant};

struct Running {
    child: std::process::Child,
    used: Instant,
    _dir: std::path::PathBuf,
}
static RUNNING: LazyLock<Mutex<Option<Running>>> = LazyLock::new(Default::default);
/// Links that sign the headless browser in, used once, for a minute: the session they put in its storage.
static LINKS: LazyLock<Mutex<HashMap<String, (String, Instant)>>> = LazyLock::new(Default::default);
const IDLE: Duration = Duration::from_secs(600);

/// The browser to run: `SLUURP_BROWSER`, else Chrome, Edge or Chromium where they are usually installed.
pub fn browser() -> Option<std::path::PathBuf> {
    if let Ok(p) = std::env::var("SLUURP_BROWSER") {
        return Some(p.into()).filter(|p: &std::path::PathBuf| p.exists());
    }
    let mut places: Vec<std::path::PathBuf> = Vec::new();
    if cfg!(windows) {
        for base in [std::env::var("ProgramFiles").ok(), std::env::var("ProgramFiles(x86)").ok(), std::env::var("LOCALAPPDATA").ok()].into_iter().flatten() {
            places.push(format!(r"{base}\Google\Chrome\Application\chrome.exe").into());
            places.push(format!(r"{base}\Microsoft\Edge\Application\msedge.exe").into());
            places.push(format!(r"{base}\Chromium\Application\chrome.exe").into());
        }
    } else if cfg!(target_os = "macos") {
        for p in ["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge", "/Applications/Chromium.app/Contents/MacOS/Chromium"] {
            places.push(p.into());
        }
    } else {
        for name in ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge"] {
            for dir in ["/usr/bin", "/usr/local/bin", "/snap/bin"] {
                places.push(std::path::Path::new(dir).join(name));
            }
        }
    }
    places.into_iter().find(|p| p.exists())
}

/// Whether one is running (its process still there).
pub fn running() -> bool {
    let mut r = RUNNING.lock().expect("running");
    let alive = r.as_mut().is_some_and(|x| matches!(x.child.try_wait(), Ok(None)));
    if !alive {
        *r = None;
    }
    alive
}

/// A call answered by it: it stays open ten minutes more.
pub fn touch() {
    if let Some(r) = RUNNING.lock().expect("running").as_mut() {
        r.used = Instant::now();
    }
}

/// Start one, signed in to `project` as its first superuser, at `origin` (where this server is reached).
pub async fn start(state: &AppState, origin: &str, project: &str) -> Result<(), String> {
    if running() {
        return Ok(());
    }
    let exe = browser().ok_or("no Chrome, Edge or Chromium on this machine (or set SLUURP_BROWSER)")?;
    let db = state.projects.get(project).await.map_err(|e| e.to_string())?;
    let query = crate::storage::ListQuery { per_page: 1, sort: Some("created_at".into()), ..Default::default() };
    let first = db.list_records(auth::SUPERUSERS, &query, &Auth::superuser()).await.map_err(|e| e.to_string())?;
    let record = first.items.first().cloned().ok_or("no superuser in this project yet")?;
    let id = record.get("id").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let email = record.get("email").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let token_key = db.token_key(auth::SUPERUSERS, &id).await.map_err(|e| e.to_string())?.ok_or("the superuser has no key")?;
    let secret = db.jwt_secret().await.map_err(|e| e.to_string())?;
    let token = auth::issue_token(&auth::signing_key(&secret, &token_key), auth::SUPERUSERS, &id, &email).map_err(|e| e.to_string())?;
    let session = json!({ "key": crate::mcp_browser::storage_key(project), "value": { "token": token, "record": record } }).to_string();
    let code: String = (0..24).map(|_| format!("{:02x}", rand::random::<u8>())).collect();
    LINKS.lock().expect("links").insert(code.clone(), (session, Instant::now()));
    sweep();
    let dir = std::env::temp_dir().join(format!("sluurp-agent-browser-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let child = std::process::Command::new(&exe)
        .args([
            "--headless=new",
            "--disable-gpu",
            "--no-first-run",
            "--no-default-browser-check",
            "--window-size=1440,900",
            &format!("--user-data-dir={}", dir.display()),
            &format!("{origin}/_/agent-login?code={code}"),
        ])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .map_err(|e| format!("could not start {}: {e}", exe.display()))?;
    // Its id kept beside its profile, for a later Sluurp to close it if this one ends without doing so.
    let _ = std::fs::write(dir.join("browser.pid"), child.id().to_string());
    *RUNNING.lock().expect("running") = Some(Running { child, used: Instant::now(), _dir: dir });
    tracing::info!(browser = %exe.display(), "an admin opened headless for agents");
    // Closed once idle: looked at each minute.
    tokio::spawn(async {
        loop {
            tokio::time::sleep(Duration::from_secs(60)).await;
            let mut r = RUNNING.lock().expect("running");
            let idle = r.as_ref().map(|x| x.used.elapsed() > IDLE);
            match idle {
                None => break,
                Some(true) => {
                    if let Some(mut x) = r.take() {
                        let _ = x.child.kill();
                    }
                    tracing::info!("the agents' headless admin closed, idle");
                    break;
                }
                Some(false) => {}
            }
        }
    });
    Ok(())
}

/// Headless admins left by a Sluurp that is no longer running (stopped without closing them): closed, their
/// profiles taken away.
fn sweep() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else { return };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().to_string();
        let Some(owner) = name.strip_prefix("sluurp-agent-browser-").and_then(|p| p.parse::<u32>().ok()) else { continue };
        if owner == std::process::id() || alive(owner) {
            continue;
        }
        if let Some(pid) = std::fs::read_to_string(e.path().join("browser.pid")).ok().and_then(|p| p.trim().parse::<u32>().ok()) {
            kill_tree(pid);
        }
        let _ = std::fs::remove_dir_all(e.path());
    }
}

fn alive(pid: u32) -> bool {
    if cfg!(windows) {
        std::process::Command::new("tasklist").args(["/FI", &format!("PID eq {pid}"), "/NH"]).output().is_ok_and(|o| String::from_utf8_lossy(&o.stdout).contains(&pid.to_string()))
    } else {
        std::path::Path::new(&format!("/proc/{pid}")).exists() || std::process::Command::new("kill").args(["-0", &pid.to_string()]).status().is_ok_and(|s| s.success())
    }
}

fn kill_tree(pid: u32) {
    if cfg!(windows) {
        let _ = std::process::Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]).output();
    } else {
        let _ = std::process::Command::new("kill").args(["-9", &pid.to_string()]).status();
    }
}

/// Where the admin keeps its session for a project (as `ui/store.ts` `adminKey`).
pub fn storage_key(project: &str) -> String {
    format!("sluurp.admin.auth.{project}")
}

/// `GET /_/agent-login?code=`: the headless browser's way in, once: its session kept, the Storyboard opened.
pub async fn login(State(_state): State<AppState>, Query(q): Query<HashMap<String, String>>) -> Response {
    let taken = q.get("code").and_then(|c| LINKS.lock().expect("links").remove(c));
    let Some((session, at)) = taken.filter(|(_, at)| at.elapsed() < Duration::from_secs(60)) else {
        return (StatusCode::NOT_FOUND, "no such link").into_response();
    };
    let _ = at;
    let session = session.replace("</", "<\\/");
    Html(format!(r#"<!doctype html><meta charset="utf-8"><title>Signing in</title><script>
const s = {session};
localStorage.setItem(s.key, JSON.stringify(s.value));
location.replace("/_/#/storyboard");
</script>"#)).into_response()
}
