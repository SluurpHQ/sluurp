//! Serving the generated stylesheet.
//!
//! The same shape as everything else here: the output is a function of the
//! inputs' bytes, so it is cached by their hash. A request that finds the
//! hash unchanged returns the cached sheet without touching the generator; a
//! browser that already has it gets a 304 without touching the cache.
//!
//! # Why the hash and not a timestamp
//!
//! A timestamp says a file was written, not that it changed — `git checkout`
//! rewrites every file it touches, and a save with no edit is the commonest
//! action in an editor. Hashing means a rebuild happens when the classes
//! change and not when somebody presses Ctrl-S.

use super::Sheet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

/// What has been generated, and from what.
#[derive(Default)]
pub struct Cache {
    current: Mutex<Option<Entry>>,
    /// The last sheet for a set of directories, and when it was made: while
    /// nothing in them has changed it is the answer, with no file read.
    /// Reading and hashing every file of three apps and the kit to find
    /// that out took 600 ms a request in a debug build — on every reload,
    /// twice (the sheet and its groups), before the page could render.
    walked: Mutex<Option<(Vec<PathBuf>, u64, std::time::Instant, Arc<Sheet>)>>,
}

/// Changes to the served files, counted by the hot reload watcher.
static CHANGES: AtomicU64 = AtomicU64::new(0);
/// Whether a watcher counts them; without one, the files are looked at
/// again after a moment.
static WATCHED: AtomicBool = AtomicBool::new(false);

/// What to build again when a file changes: the sheet for the directories
/// being served, made off the request's path (see `changed`).
static AGAIN: Mutex<Option<(Arc<Cache>, Vec<PathBuf>)>> = Mutex::new(None);
/// A build going on, and whether another change came during it.
static BUILDING: AtomicBool = AtomicBool::new(false);
static MORE: AtomicBool = AtomicBool::new(false);

/// The sheet for these directories, recreated whenever one of their files
/// changes — at once, in the background — rather than by the first request
/// after: a page loaded just after an edit waited 400–600ms for it.
pub fn keep_ready(cache: &Arc<Cache>, dirs: &[&Path]) {
    if let Ok(mut again) = AGAIN.lock()
        && again.is_none()
    {
        *again = Some((
            cache.clone(),
            dirs.iter().map(|d| d.to_path_buf()).collect(),
        ));
    }
}

/// A served file changed (from the watcher, see `dev`).
pub fn changed() {
    CHANGES.fetch_add(1, Ordering::Relaxed);
    let Some((cache, dirs)) = AGAIN.lock().ok().and_then(|a| a.clone()) else {
        return;
    };
    MORE.store(true, Ordering::Relaxed);
    if BUILDING.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        // Again while changes came during the last build: a save of several
        // files is one sheet, not one each.
        while MORE.swap(false, Ordering::AcqRel) {
            let refs: Vec<&Path> = dirs.iter().map(PathBuf::as_path).collect();
            cache.sheet_for_dirs(&refs);
        }
        BUILDING.store(false, Ordering::Release);
    });
}

/// How many changes the watcher has seen: what is computed from the
/// files (a sheet, a module's version) holds while this does not move.
pub fn generation() -> u64 {
    CHANGES.load(Ordering::Relaxed)
}

/// A watcher is counting changes.
pub fn watched() {
    WATCHED.store(true, Ordering::Relaxed);
}

/// Whether a watcher counts changes, so `generation` alone says when what was computed is stale.
pub fn is_watched() -> bool {
    WATCHED.load(Ordering::Relaxed)
}

struct Entry {
    fingerprint: u64,
    sheet: Arc<Sheet>,
}

/// Extensions worth scanning.
///
/// `.ts` and `.tsx` are here although the binary does not serve them: an
/// application may build them elsewhere and deploy the result, and its
/// classes still have to end up in the stylesheet. Reading a file the server
/// will never serve costs one read and saves a missing style.
const SCANNED: &[&str] = &[
    "js", "mjs", "jsx", "ts", "tsx", "html", "htm", "svelte", "vue", "md", "css",
];

/// Is this path worth reading for class names?
///
/// For a bundle, whose files are rows rather than directory entries.
pub fn is_scannable(path: &str) -> bool {
    path.rsplit_once('.')
        .is_some_and(|(_, ext)| SCANNED.contains(&ext))
}

/// Directories never worth walking into.
const SKIPPED: &[&str] = &[
    "node_modules",
    ".git",
    "dist",
    "build",
    "target",
    ".variants",
    // Vendored packages: their own styles, not the app's classes.
    "vendor",
];

impl Cache {
    /// The stylesheet for a directory, generated if its contents changed.
    pub fn sheet_for_dir(&self, dir: &Path) -> Arc<Sheet> {
        let files = collect(dir);
        self.build(files.iter().map(|(_, text)| text.as_str()).collect())
    }

    /// The stylesheet for several directories at once: every frontend a
    /// process serves.
    pub fn sheet_for_dirs(&self, dirs: &[&Path]) -> Arc<Sheet> {
        let key: Vec<PathBuf> = dirs.iter().map(|d| d.to_path_buf()).collect();
        let now = CHANGES.load(Ordering::Relaxed);
        if let Ok(walked) = self.walked.lock()
            && let Some((dirs, changes, at, sheet)) = walked.as_ref()
            && *dirs == key
            && *changes == now
            && (WATCHED.load(Ordering::Relaxed) || at.elapsed() < std::time::Duration::from_secs(2))
        {
            return sheet.clone();
        }
        let files: Vec<_> = dirs.iter().flat_map(|dir| collect(dir)).collect();
        let sheet = self.build(files.iter().map(|(_, text)| text.as_str()).collect());
        if let Ok(mut walked) = self.walked.lock() {
            *walked = Some((key, now, std::time::Instant::now(), sheet.clone()));
        }
        sheet
    }

    /// The stylesheet for an explicit set of sources — a published bundle,
    /// whose files are in the database rather than on disk.
    pub fn sheet_for_sources<'a>(&self, sources: impl IntoIterator<Item = &'a str>) -> Arc<Sheet> {
        self.build(sources.into_iter().collect())
    }

    /// The application's sources: the classes the app uses, and no others.
    fn build(&self, sources: Vec<&str>) -> Arc<Sheet> {
        self.sheet_for(fingerprint(sources.iter().copied()), || super::generate_from(sources.iter().copied()))
    }

    fn sheet_for(&self, fingerprint: u64, build: impl FnOnce() -> Sheet) -> Arc<Sheet> {
        {
            let current = self.current.lock().expect("tailwind cache");
            if let Some(entry) = current.as_ref()
                && entry.fingerprint == fingerprint
            {
                return entry.sheet.clone();
            }
        }
        // Generated outside the lock: it is fast, but not so fast that every
        // other request should wait behind the first one after an edit.
        let sheet = Arc::new(build());
        let mut current = self.current.lock().expect("tailwind cache");
        *current = Some(Entry {
            fingerprint,
            sheet: sheet.clone(),
        });
        sheet
    }
}

/// A hash of every scanned file's contents.
///
/// Order-independent by construction — each file's hash is combined with
/// exclusive-or — because a directory walk does not promise an order and a
/// stylesheet that regenerates on every request is a cache that is not one.
fn fingerprint<'a>(sources: impl IntoIterator<Item = &'a str>) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut combined = 0u64;
    for source in sources {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        source.hash(&mut hasher);
        combined ^= hasher.finish();
    }
    combined
}

/// Read every scannable file under a directory.
/// An app's stylesheet as the browser gets it: `@theme`, `@utility`,
/// `@custom-variant`, `@apply` and `@variant` written out as plain CSS, with
/// what every stylesheet of the app declares in force (see `custom`).
/// `None` for a stylesheet with none of them, which is served as it is.
pub fn expand_stylesheet(root: &Path, css: &str) -> Option<String> {
    if ![
        "@theme",
        "@utility",
        "@custom-variant",
        "@apply",
        "@variant",
    ]
    .iter()
    .any(|d| css.contains(d))
    {
        return None;
    }
    let mut declared = super::custom::Custom::sluurp();
    for (path, text) in collect(root) {
        if path.extension().is_some_and(|e| e == "css") {
            super::custom::read(&text, &mut declared);
        }
    }
    super::custom::expand(css, &declared)
}

fn collect(dir: &Path) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    walk(dir, &mut found, 0);
    // What the app's stylesheets import from its packages (`@import "shadcn/tailwind.css"`, its variants and
    // utilities), read as a bundler finds it: node_modules is not walked, so followed from the import.
    let mut seen: std::collections::HashSet<PathBuf> = found.iter().map(|(p, _)| p.clone()).collect();
    let mut queue: Vec<(PathBuf, String)> = found.iter().filter(|(p, _)| p.extension().is_some_and(|e| e == "css")).cloned().collect();
    while let Some((from, text)) = queue.pop() {
        for spec in css_imports(&text) {
            let Some(file) = resolve_css(dir, &from, &spec) else { continue };
            if !seen.insert(file.clone()) {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(&file) {
                queue.push((file.clone(), text.clone()));
                found.push((file, text));
            }
        }
    }
    // What the app's stylesheets name with `@source` (a package's folder: Tailwind skips node_modules unless told),
    // from where each stylesheet is, as Tailwind reads it.
    let sheets: Vec<(PathBuf, String)> = found.iter().filter(|(p, _)| p.extension().is_some_and(|e| e == "css")).cloned().collect();
    for (from, text) in sheets {
        for spec in css_sources(&text) {
            let Some(base) = from.parent() else { continue };
            let target = base.join(&spec);
            let mut more = Vec::new();
            if target.is_dir() {
                walk(&target, &mut more, 0);
            } else if target.is_file() && let Ok(text) = std::fs::read_to_string(&target) {
                more.push((target, text));
            }
            for (path, text) in more {
                if seen.insert(path.clone()) {
                    found.push((path, text));
                }
            }
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    found
}

/// The paths a stylesheet names with `@source "…"` (not `@source not …`, nor `@source inline(…)`).
fn css_sources(css: &str) -> Vec<String> {
    static SOURCE: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r#"@source\s+["']([^"']+)["']"#).expect("regex"));
    SOURCE.captures_iter(css).map(|c| c[1].to_string()).collect()
}

/// The files a stylesheet `@import`s, as written: `@import "x";`, `@import url("x")`, with a layer or not.
fn css_imports(css: &str) -> Vec<String> {
    static IMPORT: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"@import\s+(?:url\(\s*)?["']([^"']+)["']"#).expect("regex")
    });
    IMPORT.captures_iter(css).map(|c| c[1].to_string()).collect()
}

/// Where an imported stylesheet is: beside the importing one (`./x.css`), or in a package of the app, by its
/// `exports` (`shadcn/tailwind.css` is shadcn's `./dist/tailwind.css`), its `style`, or the path as written.
/// `tailwindcss` itself is never found: Updraft is the engine, it is not installed.
fn resolve_css(app: &Path, from: &Path, spec: &str) -> Option<PathBuf> {
    if spec.starts_with("http:") || spec.starts_with("https:") || spec.starts_with('/') {
        return None;
    }
    if spec.starts_with('.') {
        let file = from.parent()?.join(spec);
        return file.is_file().then_some(file);
    }
    let parts: Vec<&str> = spec.splitn(if spec.starts_with('@') { 3 } else { 2 }, '/').collect();
    let (name, sub) = if spec.starts_with('@') {
        (format!("{}/{}", parts.first()?, parts.get(1)?), parts.get(2).copied())
    } else {
        (parts.first()?.to_string(), parts.get(1).copied())
    };
    let package = app.join("node_modules").join(&name);
    let manifest: serde_json::Value = std::fs::read_to_string(package.join("package.json")).ok().and_then(|t| serde_json::from_str(&t).ok())?;
    let key = sub.map(|s| format!("./{s}")).unwrap_or_else(|| ".".into());
    let pick = |v: &serde_json::Value| -> Option<String> {
        match v {
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Object(m) => ["style", "default", "import"].iter().find_map(|k| m.get(*k)?.as_str().map(String::from)),
            _ => None,
        }
    };
    let target = manifest.get("exports").and_then(|e| e.get(&key)).and_then(pick)
        .or_else(|| (key == ".").then(|| manifest.get("style").and_then(|s| s.as_str()).map(String::from)).flatten())
        .unwrap_or_else(|| sub.unwrap_or("").to_string());
    let file = package.join(target.trim_start_matches("./"));
    (file.is_file() && file.extension().is_some_and(|e| e == "css")).then_some(file)
}

/// A source's text: read again only when its time or size changed, as Tailwind's scanner skips an unchanged file.
fn read(path: &Path, entry: &std::fs::DirEntry) -> Option<String> {
    type Read = std::sync::Mutex<std::collections::HashMap<PathBuf, (std::time::SystemTime, u64, String)>>;
    static READ: std::sync::OnceLock<Read> = std::sync::OnceLock::new();
    let read = READ.get_or_init(Default::default);
    let meta = entry.metadata().ok()?;
    let stamp = meta.modified().ok();
    if let Some(stamp) = stamp
        && let Some((at, len, text)) = read.lock().ok()?.get(path)
        && *at == stamp
        && *len == meta.len()
    {
        return Some(text.clone());
    }
    let text = std::fs::read_to_string(path).ok()?;
    if let Some(stamp) = stamp
        && let Ok(mut read) = read.lock()
    {
        read.insert(path.to_path_buf(), (stamp, meta.len(), text.clone()));
    }
    Some(text)
}

fn walk(dir: &Path, found: &mut Vec<(PathBuf, String)>, depth: usize) {
    // A guard rather than a limit anybody should reach: a symlink loop in a
    // served directory should not hang the server on a stylesheet request.
    if depth > 12 {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name.starts_with('.') && name != ".well-known" {
            continue;
        }
        if path.is_dir() {
            if SKIPPED.contains(&name.as_ref()) {
                continue;
            }
            walk(&path, found, depth + 1);
            continue;
        }
        let scannable = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| SCANNED.contains(&e));
        if !scannable {
            continue;
        }
        // A file that is not UTF-8 is not source, and a file too large to be
        // source is not worth scanning for class names.
        if entry.metadata().map(|m| m.len()).unwrap_or(0) > 4 * 1024 * 1024 {
            continue;
        }
        if let Some(text) = read(&path, &entry) {
            found.push((path, text));
        }
    }
}

/// The client's conflict table, as a JavaScript module.
///
/// Sent as a module rather than JSON so that `cn` can import it directly and
/// the browser caches it the same way it caches everything else.
pub fn groups_module(sheet: &Sheet) -> String {
    let mut out = String::with_capacity(sheet.groups.len() * 24 + 256);
    out.push_str(
        "// Generated by Sluurp: which utilities conflict with which, reduced\n\
         // to the classes this project actually uses.\n\
         export const GROUPS = {\n",
    );
    for (class, group) in &sheet.groups {
        out.push_str(&format!("  {}: {},\n", quote(class), quote(group)));
    }
    out.push_str("};\n");
    out
}

fn quote(value: &str) -> String {
    format!("\"{}\"", value.replace('\\', "\\\\").replace('"', "\\\""))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fingerprint_does_not_depend_on_order() {
        // A directory walk promises no order, and a fingerprint that changed
        // with it would rebuild on every request.
        assert_eq!(fingerprint(["a", "b", "c"]), fingerprint(["c", "a", "b"]));
        assert_ne!(fingerprint(["a", "b"]), fingerprint(["a", "b", "c"]));
    }

    #[test]
    fn a_package_named_by_source_is_scanned() {
        // Skipped as node_modules is, a package's classes are made once a stylesheet names it with `@source`.
        let dir = std::env::temp_dir().join(format!("sluurp-source-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("node_modules/pkg/client")).unwrap();
        std::fs::write(dir.join("node_modules/pkg/client/x.tsx"), "<b className=\"mr-7\" />").unwrap();
        std::fs::write(dir.join("page.tsx"), "<b className=\"ml-3\" />").unwrap();
        let without = Cache::default().sheet_for_dir(&dir);
        assert!(without.css.contains(".ml-3") && !without.css.contains(".mr-7"));
        std::fs::write(dir.join("styles.css"), "@source \"./node_modules/pkg\";\n").unwrap();
        let with = Cache::default().sheet_for_dir(&dir);
        assert!(with.css.contains(".mr-7"), "the package was not scanned");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unchanged_directory_is_not_regenerated() {
        let cache = Cache::default();
        let first = cache.sheet_for_sources(["class=\"flex\""]);
        let again = cache.sheet_for_sources(["class=\"flex\""]);
        assert!(Arc::ptr_eq(&first, &again), "regenerated for no reason");

        let changed = cache.sheet_for_sources(["class=\"grid\""]);
        assert!(!Arc::ptr_eq(&first, &changed));
        assert!(changed.css.contains(".grid"));
    }

    #[test]
    fn the_groups_module_is_valid_javascript() {
        let sheet = super::super::generate_from(["class=\"p-2 p-4 w-1/2\""]);
        let module = groups_module(&sheet);
        assert!(module.contains("export const GROUPS = {"));
        assert!(module.contains("\"p-2\": \"p\""), "{module}");
        // A class name containing a slash must survive being quoted.
        assert!(module.contains("\"w-1/2\""), "{module}");
    }
}

#[cfg(test)]
mod what_the_apps_use {
    /// Every class the example app and Sluurp's own client write that the
    /// engine cannot render: `cargo test --lib unresolved -- --ignored --nocapture`.
    /// A diagnostic rather than a gate — the scanner also picks up words that
    /// only look like classes — so it prints, and does not fail.
    #[test]
    #[ignore]
    fn unresolved_classes_in_the_apps() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let files: Vec<_> = ["../sluurp-website", "client", "ui"]
            .iter()
            .flat_map(|dir| super::collect(&root.join(dir)))
            .collect();
        let sheet = super::super::generate_from(files.iter().map(|(_, text)| text.as_str()));
        for class in &sheet.unknown {
            println!("UNRESOLVED	{class}");
        }
    }
}
