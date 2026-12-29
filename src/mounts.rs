//! Several frontends from one process, each at its own path.
//!
//! ```text
//! sluurp serve --public ./school \
//!              --public reports=./reports
//! ```
//!
//! serves the app at `/` and the reports at `/reports/`: two frontends over
//! one project, so one database, one set of rules, one set of people — and,
//! being one origin, one sign-in. A school's staff app and its reporting
//! screens are two apps to write and one thing to run.
//!
//! # Each is an app of its own
//!
//! A mounted frontend gets what the one at `/` gets: TypeScript compiled as
//! it is served, the import map with its own `importmap.json` and vendored
//! packages, hot reload, and server code of its own — functions, views,
//! hooks and jobs in its own directory.
//!
//! The server needs to know which app a request comes from, and an API call
//! goes to `/api/…` whichever app made it. So each app's pages carry
//! `<meta name="sluurp-app" content="reports">`, and the browser client
//! sends it back as `X-Sluurp-App` on every call: a function or a view is
//! then looked for in the app that asked.
//!
//! # Paths
//!
//! An app mounted at `/reports/` must refer to its own files relatively —
//! `./app.tsx`, not `/app.tsx` — which is also what makes it movable. The
//! import map is the exception, and is rewritten: an entry the app wrote as
//! `/vendor/…` is served as `/reports/vendor/…`.
//!
//! Not yet per app: the translations table, which the app at `/` keeps in
//! step with its `i18n.json` (a mounted app's file is served as written), and
//! server-rendered `routes/`, which are the root app's.

use std::path::PathBuf;

/// The request header naming the app a call comes from.
pub const HEADER: &str = "x-sluurp-app";

/// One frontend mounted at `/<name>/`.
#[derive(Debug, Clone)]
pub struct Mount {
    pub name: String,
    pub dir: PathBuf,
}

/// Paths the server itself answers at the root, which no app may take.
const RESERVED: [&str; 8] = [
    "api",
    "_",
    "_sluurp",
    "kit",
    "vendor",
    "assets",
    "i18n.json",
    "favicon.ico",
];

/// Whether `name` can be a mount: a plain path segment, not one of ours.
pub fn check_name(name: &str) -> anyhow::Result<()> {
    let plain = !name.is_empty()
        && name.len() <= 40
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !name.starts_with('-');
    if !plain {
        anyhow::bail!(
            "a frontend's name is a path segment: lower case, digits and -, like `reports`"
        );
    }
    if RESERVED.contains(&name) || name.starts_with("sluurp") {
        anyhow::bail!("{name:?} is a path the server answers itself; pick another name");
    }
    Ok(())
}

/// The app a request names: the `X-Sluurp-App` header, or `?app=` where a
/// header cannot be set — a WebSocket handshake, an `EventSource`.
pub fn named(headers: &axum::http::HeaderMap, query: Option<&str>) -> Option<String> {
    headers
        .get(HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string)
        .or_else(|| {
            query?.split('&').find_map(|pair| {
                let (k, v) = pair.split_once('=')?;
                (k == "app").then(|| v.to_string())
            })
        })
        .filter(|v| !v.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_is_a_plain_path_segment_the_server_does_not_use() {
        assert!(check_name("reports").is_ok());
        assert!(check_name("staff-app2").is_ok());
        for bad in [
            "",
            "Reports",
            "a/b",
            "..",
            "api",
            "_",
            "sluurp-ui",
            "-x",
            "kit",
        ] {
            assert!(check_name(bad).is_err(), "{bad:?} was accepted");
        }
    }
}
