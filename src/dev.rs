//! While developing: what went wrong in server code, told to the pages open on the host (its hot reload client
//! shows it), files changed, and the names the browser's modules are imported by.

use std::path::Path;
use tokio::sync::broadcast;

/// file watcher reports. A no-op everywhere else.
pub(crate) fn strip_verbatim(path: std::path::PathBuf) -> std::path::PathBuf {
    let text = path.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(plain) => std::path::PathBuf::from(plain),
        None => path,
    }
}

/// Every bare specifier the binary serves.
///
/// One definition, because two would drift and the drift is invisible until
/// a page loads a component that imports something the map does not have.
/// The dashboard needs the same map as an application: it is built out of
/// the same library, and the library says `import … from "sluurp/cn"`.
pub fn standard_imports() -> serde_json::Map<String, serde_json::Value> {
    let mut imports = serde_json::Map::new();
    for (name, url) in [
        ("sluurp", "/sluurp.js"),
        ("sluurp/live", "/sluurp-live.js"),
        ("@sluurp/twist/signals", "/sluurp-reactive.js"),
        ("@sluurp/client", "/sluurp.js"),
    ] {
        imports.insert(name.into(), serde_json::Value::String(url.into()));
    }
    imports
}

/// The map as a tag, for a page the dev layer does not touch.
pub fn import_map_tag() -> String {
    import_map_tag_scoped(&Default::default(), &Default::default())
}

/// Whether this process serves `/_sluurp/hot.js`: set when the route is
/// registered, so a page that asks for the script only does so when there
/// is one — the dashboard, which nothing injects into, reads it.
pub static HOT_SERVED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// The import map, with an app's own entries over the standard ones.
///
/// The app's entries win, so a project can point "sluurp" at a vendored
/// copy if it wants to.
/// The import map, with an app's `scopes` too: what a vendored package
/// imports by bare name, resolved inside its own folder (see `npm_source`).
pub fn import_map_tag_scoped(
    extra: &serde_json::Map<String, serde_json::Value>,
    scopes: &serde_json::Map<String, serde_json::Value>,
) -> String {
    format!(
        r#"<script type="importmap">{}</script>"#,
        import_map_value(extra, scopes)
    )
}

/// The import map a page gets, as a value: Sluurp's names, the app's, and
/// their scopes (see `import_map_tag_scoped`).
pub fn import_map_value(
    extra: &serde_json::Map<String, serde_json::Value>,
    scopes: &serde_json::Map<String, serde_json::Value>,
) -> serde_json::Value {
    let mut imports = standard_imports();
    for (k, v) in extra {
        imports.insert(k.clone(), v.clone());
    }
    let all = scopes;
    if all.is_empty() {
        serde_json::json!({ "imports": imports })
    } else {
        serde_json::json!({ "imports": imports, "scopes": all })
    }
}

pub fn import_map_tag_with(extra: &serde_json::Map<String, serde_json::Value>) -> String {
    import_map_tag_scoped(extra, &Default::default())
}

/// Put markup at the top of `<head>`, or at the top of the document.
///
/// The import map has to precede any module that uses a bare specifier, so
/// it goes as early as the document allows.
pub fn at_head(html: &str, injected: &str) -> String {
    // After a page's own import map: a module script or a preload before it
    // makes the browser refuse the map, and every bare import then fails.
    if let Some(map) = html
        .find("type=\"importmap\"")
        .or_else(|| html.find("type='importmap'"))
        && let Some(end) = html[map..].find("</script>")
    {
        let cut = map + end + "</script>".len();
        return format!("{}{injected}{}", &html[..cut], &html[cut..]);
    }
    match html.find("<head>") {
        Some(at) => {
            let cut = at + "<head>".len();
            format!("{}{injected}{}", &html[..cut], &html[cut..])
        }
        None => format!("{injected}{html}"),
    }
}

/// Does a page declare its own import map?
pub fn has_import_map(html: &str) -> bool {
    html.contains("type=\"importmap\"") || html.contains("type='importmap'")
}

/// Read `importmap.json` from the served directory, if present.
///
/// The file is a plain import map — `{"imports": {"vue": "..."}}` — so it can
/// be lifted from a CDN's suggestion unchanged, and a bare `{...}` of imports
/// is accepted too.
/// An app's own `importmap.json`, for what resolves bare names without a page (see `worker`).
pub fn app_import_map(root: &Path) -> serde_json::Map<String, serde_json::Value> {
    plugin_clients(root)
}

/// Each installed plugin's browser code (`plugins/<name>/client/index.ts`): `plugin:<name>`, and `sluurp/<name>`
/// as well, since some plugins were once part of Sluurp (`sluurp/pages`); with a slash, its other files (a plugin
/// with no index has only those: `sluurp/studio/frames.js`).
fn plugin_clients(root: &Path) -> serde_json::Map<String, serde_json::Value> {
    let mut out = serde_json::Map::new();
    for e in crate::vfs::read_dir(&root.join("plugins")) {
        let name = e.file_name().to_string_lossy().to_string();
        let client = e.path().join("client");
        if !crate::vfs::is_dir(&client) || !crate::plugin_calls::active(root, &name) {
            continue;
        }
        let indexed = ["index.ts", "index.tsx", "index.js"].iter().any(|f| crate::vfs::is_file(&client.join(f)));
        for key in [format!("plugin:{name}"), format!("sluurp/{name}")] {
            // At its version, as the page's own modules import it: one module, whichever way it is reached.
            if indexed {
                out.insert(key.clone(), serde_json::Value::String(format!("/plugins/{name}/client/index.js")));
            }
            out.insert(format!("{key}/"), serde_json::Value::String(format!("/plugins/{name}/client/")));
        }
    }
    out
}

/// The browser code of the plugins of the app served at `/`, by name, for the admin's own page: what its screens
/// and extensions import (`sluurp/blocks`).
pub fn served_plugin_clients() -> serde_json::Map<String, serde_json::Value> {
    let root = ROOTS.lock().ok().and_then(|r| r.iter().find(|(p, _)| p.is_empty()).map(|(_, d)| d.clone()));
    root.map(|r| plugin_clients(&r)).unwrap_or_default()
}

/// The directories being served, by where they are served: `""` for the
/// app at `/`, `/todos` for one mounted there. For the dev server's own
/// copies of their files, and for an editor's link to one.
static ROOTS: std::sync::LazyLock<std::sync::Mutex<Vec<(String, std::path::PathBuf)>>> =
    std::sync::LazyLock::new(|| std::sync::Mutex::new(Vec::new()));

pub fn served(prefix: &str, dir: &Path) {
    let dir = dir
        .canonicalize()
        .map(strip_verbatim)
        .unwrap_or_else(|_| dir.to_path_buf());
    if let Ok(mut roots) = ROOTS.lock() {
        roots.retain(|(p, _)| p != prefix);
        roots.push((prefix.to_string(), dir));
        // The longest first, so `/todos/x` is the mount's and not the root's.
        roots.sort_by_key(|(p, _)| std::cmp::Reverse(p.len()));
    }
}

/// A served URL path's file on disk: `/todos/routes/index.tsx` in the app
/// mounted at `/todos`, `/routes/index.tsx` in the one at `/`.
pub fn on_disk(url: &str) -> Option<std::path::PathBuf> {
    let roots = ROOTS.lock().ok()?;
    let (prefix, dir) = roots
        .iter()
        .find(|(p, _)| p.is_empty() || url.starts_with(&format!("{p}/")))?;
    let rel = url.strip_prefix(prefix.as_str())?.trim_start_matches('/');
    if !rel.is_empty() && !rel.split('/').all(crate::api::plain_segment) {
        return None;
    }
    Some(dir.join(rel))
}

/// Something that went wrong while developing, told to every open page by
/// its dev server: what, where it came from (`function`, `hook`, `job`,
/// `agent`, `page`), and where in the source, when that is known. `fatal`
/// takes the page over with the overlay; anything else is counted in its
/// corner, to be opened when wanted.
#[derive(Debug, Clone, serde::Serialize)]
pub struct Problem {
    pub origin: String,
    pub message: String,
    /// The file as served (`/functions/grade.ts`), for the overlay to fetch.
    pub file: Option<String>,
    /// And where it is on disk, for an editor to open.
    pub path: Option<String>,
    pub line: u32,
    pub column: u32,
    pub fatal: bool,
}

static PROBLEMS: std::sync::LazyLock<broadcast::Sender<String>> =
    std::sync::LazyLock::new(|| broadcast::channel(64).0);

/// Tell the pages open on this dev server that something went wrong. Only
/// while developing; nothing is kept, and a page opened later hears nothing.
pub fn problem(mut problem: Problem) {
    if !HOT_SERVED.load(std::sync::atomic::Ordering::Relaxed) || !cfg!(debug_assertions) {
        return;
    }
    // A file named as the app has it (`functions/grade.ts`): where the dev
    // server serves its copy, and where it is on disk.
    if let Some(file) = problem.file.take() {
        let url = if file.starts_with('/') {
            file
        } else {
            format!("/{file}")
        };
        problem.path = on_disk(&url).map(|p| p.to_string_lossy().replace('\\', "/"));
        problem.file = Some(url);
    }
    tracing::debug!(origin = %problem.origin, "{}", problem.message);
    if let Ok(text) = serde_json::to_string(&problem) {
        let _ = PROBLEMS.send(text);
    }
}

/// Each problem as it is told, as JSON: for the host, which sends it to the pages open on it.
pub fn problems() -> broadcast::Receiver<String> {
    PROBLEMS.subscribe()
}

/// Files of an app changed (the host watches them): its stylesheet made again when next asked, and said where the
/// server's output is read.
pub fn files_changed(paths: &[String]) {
    crate::tailwind::serve::changed();
    crate::term::updated(paths);
}

#[cfg(test)]
mod at_head_tests {
    #[test]
    fn what_is_injected_comes_after_a_pages_import_map() {
        let html =
            r#"<html><head><script type="importmap">{}</script><title>x</title></head></html>"#;
        let out = super::at_head(html, "<script type=\"module\" src=\"/h.js\"></script>");
        assert!(
            out.find("importmap").unwrap() < out.find("/h.js").unwrap(),
            "{out}"
        );
    }
}
