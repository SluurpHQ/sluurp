//! Sluurp's own browser files, compiled into the binary, for the admin's stylesheet: the classes they use.

use axum::Router;
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::get;
use rust_embed::RustEmbed;

/// The browser files.
#[derive(RustEmbed)]
#[folder = "client/"]
pub(crate) struct ClientAssets;

/// The source of every client module the binary ships, for the stylesheet generator.
pub fn client_sources() -> Vec<String> {
    ClientAssets::iter()
        .filter(|name| name.ends_with(".js") || name.ends_with(".ts") || name.ends_with(".tsx"))
        .filter_map(|name| ClientAssets::get(&name))
        .filter_map(|file| String::from_utf8(file.data.into_owned()).ok())
        .collect()
}

pub fn router() -> Router {
    Router::new().route("/_/tw-admin-groups.js", get(admin_groups))
}

/// The classes of Sluurp's own browser files. Made once in a release build.
fn admin_sheet() -> std::sync::Arc<crate::tailwind::Sheet> {
    static SHEET: std::sync::OnceLock<std::sync::Arc<crate::tailwind::Sheet>> =
        std::sync::OnceLock::new();
    if !cfg!(debug_assertions) {
        return SHEET
            .get_or_init(|| {
                std::sync::Arc::new(crate::tailwind::generate_from(
                    client_sources().iter().map(String::as_str),
                ))
            })
            .clone();
    }
    // Developing, the sources change under it: recreated only when they
    // have, not on every request (it takes the better part of a second, and
    // the Playground's frame asks for it as it opens).
    static LAST: std::sync::Mutex<Option<(u64, std::sync::Arc<crate::tailwind::Sheet>)>> =
        std::sync::Mutex::new(None);
    let sources: Vec<String> = client_sources();
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        sources.hash(&mut h);
        h.finish()
    };
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((k, sheet)) = last.as_ref() {
        if *k == key {
            return sheet.clone();
        }
    }
    let sheet = std::sync::Arc::new(crate::tailwind::generate_from(
        sources.iter().map(String::as_str),
    ));
    *last = Some((key, sheet.clone()));
    sheet
}

/// `/_/tw-admin.css`, loaded after the app's `/_/tw.css`: one sheet for the
/// admin's classes and the app's together, so it orders every rule itself.
/// Without the app's, a repeated `.hidden` here came after the app's
/// `@sm:flex` and hid what an app component shows when wide; without the
/// rules the app's sheet already had, an app's `dark:bg-input/30` came
/// before the admin's `bg-transparent` and lost to it.
pub fn admin_stylesheet(app: &crate::tailwind::Sheet) -> Response {
    static LAST: std::sync::Mutex<Option<(u64, std::sync::Arc<String>)>> = std::sync::Mutex::new(None);
    let admin = admin_sheet();
    let key = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        app.css.hash(&mut h);
        admin.css.hash(&mut h);
        h.finish()
    };
    let css = {
        let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
        match last.as_ref() {
            Some((k, css)) if *k == key => css.clone(),
            _ => {
                let css = std::sync::Arc::new(crate::tailwind::combined(&admin, app).css);
                *last = Some((key, css.clone()));
                css
            }
        }
    };
    (
        [
            (axum::http::header::CONTENT_TYPE, "text/css; charset=utf-8"),
            (axum::http::header::CACHE_CONTROL, "no-cache"),
        ],
        css.as_str().to_string(),
    )
        .into_response()
}

#[cfg(test)]
mod combined_sheet {
    #[test]
    fn an_app_class_and_an_admin_class_are_ordered_as_one_sheet() {
        let app = crate::tailwind::generate_from(["class=\"dark:bg-red-500 hidden sm:flex\""]);
        let admin = crate::tailwind::generate_from(["class=\"bg-transparent hidden\""]);
        let css = crate::tailwind::combined(&admin, &app).css;
        // The plain rule before the conditional one, whichever sheet each came from.
        assert!(css.find(".bg-transparent {").unwrap() < css.find(".dark\\:bg-red-500:where(").unwrap(), "{css}");
        assert!(css.find(".hidden {").unwrap() < css.find(".sm\\:flex {").unwrap(), "{css}");
    }
}

/// Which of the admin's classes conflict, for `cn` on the admin's pages.
///
/// An app's `/_/tw-groups.js` knows the classes of that app's sheet, and the
/// admin renders with far more: a kit component's own class and the one it is
/// given (`relative` and `absolute`) must be told apart or both stay, and the
/// wrong one can win. The admin's import map points `/_/tw-groups.js` here.
async fn admin_groups() -> Response {
    (
        [
            (
                axum::http::header::CONTENT_TYPE,
                "text/javascript; charset=utf-8",
            ),
            (axum::http::header::CACHE_CONTROL, "no-cache"),
        ],
        crate::tailwind::serve::groups_module(&admin_sheet()),
    )
        .into_response()
}

/// A browser file of Sluurp's, as text.
pub fn client_source(name: &str) -> Option<String> {
    ClientAssets::get(name).map(|f| String::from_utf8_lossy(&f.data).into_owned())
}

/// Sent when no frontend is mounted at `/`.
pub async fn root_redirect() -> Redirect {
    Redirect::temporary("/_/")
}

pub async fn not_found(uri: Uri) -> Response {
    (
        StatusCode::NOT_FOUND,
        axum::Json(serde_json::json!({
            "status": 404,
            "message": format!("no route for {uri}"),
        })),
    )
        .into_response()
}
