//! The files phones read to trust an app with this site: Android's
//! `/.well-known/assetlinks.json` and Apple's
//! `/.well-known/apple-app-site-association`, for passkeys and app links.
//!
//! Said in `apps.json`, beside the app's `index.html`:
//!
//! ```json
//! {
//!   "android": { "com.example.notes": "95:D1:97:…:73:81" },
//!   "ios": ["ABCDE12345.com.example.notes"]
//! }
//! ```
//!
//! An Android package names its signing key's SHA-256, or a list of them; an
//! iOS app is its team id and bundle id. Sluurp writes both files from that.
//! A file of the same name in the app's own `.well-known/` folder wins.

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const FILE: &str = "apps.json";
const ANDROID: &str = "/.well-known/assetlinks.json";
const APPLE: &str = "/.well-known/apple-app-site-association";

/// Android's Digital Asset Links statement list for what `apps.json` says.
pub fn assetlinks(apps: &Value) -> Value {
    let mut out = Vec::new();
    if let Some(android) = apps["android"].as_object() {
        for (package, keys) in android {
            let keys: Vec<&str> = match keys {
                Value::String(k) => vec![k.as_str()],
                Value::Array(a) => a.iter().filter_map(Value::as_str).collect(),
                _ => vec![],
            };
            out.push(json!({
                "relation": [
                    "delegate_permission/common.handle_all_urls",
                    "delegate_permission/common.get_login_creds"
                ],
                "target": {
                    "namespace": "android_app",
                    "package_name": package,
                    "sha256_cert_fingerprints": keys.iter().map(|k| k.to_ascii_uppercase()).collect::<Vec<_>>()
                }
            }));
        }
    }
    Value::Array(out)
}

/// Apple's app site association for what `apps.json` says.
pub fn apple(apps: &Value) -> Value {
    let ids: Vec<&str> = apps["ios"]
        .as_array()
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    json!({
        "webcredentials": { "apps": ids },
        "applinks": { "details": [{ "appIDs": ids, "components": [{ "/": "*" }] }] }
    })
}

/// The file for `path`, when the app has an `apps.json` and no file of its own there.
pub fn answer(root: &Path, path: &str) -> Option<Value> {
    if path != ANDROID && path != APPLE {
        return None;
    }
    if root.join(path.trim_start_matches('/')).is_file() {
        return None;
    }
    let apps: Value = serde_json::from_str(&std::fs::read_to_string(root.join(FILE)).ok()?).ok()?;
    // No file for a platform `apps.json` does not name.
    let platform = if path == ANDROID { "android" } else { "ios" };
    if apps[platform].is_null() {
        return None;
    }
    Some(if path == ANDROID { assetlinks(&apps) } else { apple(&apps) })
}

pub async fn layer(State(root): State<Option<Arc<PathBuf>>>, request: Request, next: Next) -> Response {
    if let Some(root) = root
        && request.method() == axum::http::Method::GET
        && let Some(body) = answer(&root, request.uri().path())
    {
        return axum::Json(body).into_response();
    }
    next.run(request).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_from_apps_json_unless_the_app_has_its_own() {
        let dir = std::env::temp_dir().join(format!("sluurp-app-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(answer(&dir, ANDROID).is_none());
        std::fs::write(
            dir.join(FILE),
            r#"{"android": {"com.example.notes": "aa:bb", "com.example.other": ["CC:DD", "EE:FF"]}, "ios": ["T1.com.example.notes"]}"#,
        )
        .unwrap();
        let links = answer(&dir, ANDROID).unwrap();
        assert_eq!(links.as_array().unwrap().len(), 2);
        assert_eq!(links[0]["target"]["package_name"], "com.example.notes");
        assert_eq!(links[0]["target"]["sha256_cert_fingerprints"], json!(["AA:BB"]));
        assert_eq!(links[1]["target"]["sha256_cert_fingerprints"], json!(["CC:DD", "EE:FF"]));
        assert_eq!(links[0]["relation"][1], "delegate_permission/common.get_login_creds");
        let apple = answer(&dir, APPLE).unwrap();
        assert_eq!(apple["webcredentials"]["apps"], json!(["T1.com.example.notes"]));
        assert_eq!(apple["applinks"]["details"][0]["appIDs"], json!(["T1.com.example.notes"]));
        assert!(answer(&dir, "/.well-known/other").is_none());
        std::fs::create_dir_all(dir.join(".well-known")).unwrap();
        std::fs::write(dir.join(".well-known/assetlinks.json"), "[]").unwrap();
        assert!(answer(&dir, ANDROID).is_none());
        assert!(answer(&dir, APPLE).is_some());
        std::fs::write(dir.join(FILE), r#"{"android": {"a.b": "AA"}}"#).unwrap();
        assert!(answer(&dir, APPLE).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
