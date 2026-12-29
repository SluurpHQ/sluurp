//! An app's own tests, run in a browser: `tests/**/*.test.{ts,tsx,js}` in
//! the app, declared with `sluurp/test`'s `test()`. The admin's Tests screen
//! runs them; `sluurp test` drives that screen in a headless browser and
//! reads what it reports here.

use axum::Json;
use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

/// `GET /_/tests`: the app's test files, as the browser imports them.
pub async fn files(ctx: crate::api::Ctx, State(state): State<crate::api::AppState>) -> Response {
    if let Err(err) = ctx.require_superuser("running tests") {
        return err.into_response();
    }
    let Some(root) = state.public_dir.clone() else {
        return Json(json!({ "files": [] })).into_response();
    };
    let mut found = Vec::new();
    let mut stack = vec![root.clone()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else { continue };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if path.is_dir() {
                if !name.starts_with('.') && !["node_modules", "vendor", "dist", "target"].contains(&name.as_str()) {
                    stack.push(path);
                }
            } else if [".test.ts", ".test.tsx", ".test.js", ".test.jsx"].iter().any(|x| name.ends_with(x))
                && let Ok(rel) = path.strip_prefix(&root)
            {
                found.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    found.sort();
    Json(json!({ "files": found })).into_response()
}

/// What each run said, by its id: kept for `sluurp test` to read.
static RUNS: LazyLock<Mutex<HashMap<String, Value>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

#[derive(Deserialize)]
pub struct Said {
    run: String,
    report: Value,
}

/// `POST /_/tests/report`: the Tests screen's results so far, for a run.
pub async fn report(ctx: crate::api::Ctx, Json(said): Json<Said>) -> Response {
    if let Err(err) = ctx.require_superuser("running tests") {
        return err.into_response();
    }
    let mut runs = RUNS.lock().expect("runs");
    // A few at most: each run's report replaces the last one it sent.
    if runs.len() > 32 && !runs.contains_key(&said.run) {
        runs.clear();
    }
    runs.insert(said.run, said.report);
    StatusCode::NO_CONTENT.into_response()
}

#[derive(Deserialize)]
pub struct Which {
    run: String,
}

/// `GET /_/tests/report?run=`: what a run has said so far (for `sluurp test`, from this machine).
pub async fn read(Query(which): Query<Which>) -> Response {
    match RUNS.lock().expect("runs").get(&which.run) {
        Some(report) => Json(report.clone()).into_response(),
        None => (StatusCode::NOT_FOUND, "no such run yet").into_response(),
    }
}
