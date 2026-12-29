//! Which files are code, and how they are served.
//!
//! Code is compiled by Bun, not here: server code as written, its types erased and its JSX made React's in the
//! host's workers (host/runtime/script-worker.ts), and an app's pages bundled by Bun as it serves them. What is
//! left here is what the core still decides itself: which names are code, and how a sealed plugin's module,
//! compiled already, is sent.

use std::path::Path;

/// Whether a path names TypeScript or JSX: what Bun compiles rather than runs as written.
///
/// `.jsx` is in the list even though it has no types, because its JSX still has to be compiled — the extension
/// says which syntax the parser should expect.
pub fn is_typescript(path: &str) -> bool {
    let path = path.split(['?', '#']).next().unwrap_or(path);
    [".ts", ".mts", ".cts", ".tsx", ".jsx"]
        .iter()
        .any(|extension| path.ends_with(extension))
        // A declaration file has no runtime meaning at all.
        && !path.ends_with(".d.ts")
}

/// The TypeScript file that may stand in for a `.js` one.
///
/// Server code is addressed as `views/register.js` and friends everywhere, so an app writing `views/register.ts`
/// is found by asking for the `.js` and falling back to this.
pub fn ts_twin(path: &str) -> Option<String> {
    path.strip_suffix(".js").map(|stem| format!("{stem}.ts"))
}

pub fn is_javascript(path: &str) -> bool {
    let path = path.split(['?', '#']).next().unwrap_or(path);
    [".js", ".mjs", ".cjs"]
        .iter()
        .any(|extension| path.ends_with(extension))
}

/// Should what is served be made for production (minified, `import.meta.env.PROD`)?
///
/// Tied to the build profile rather than to a flag, because the two audiences are different people: whoever is
/// running a debug build is reading the source, and whoever is running a release build is loading it over a
/// network. Except where hot reload is served: that is somebody developing, with a release binary as the browser
/// tests run it.
pub fn minifying() -> bool {
    !cfg!(debug_assertions) && !crate::dev::HOT_SERVED.load(std::sync::atomic::Ordering::Relaxed)
}

/// A module compiled already (a sealed plugin's), as it is sent: its `import.meta.glob` calls and
/// `import.meta.env` filled in.
pub fn served_compiled(root: &Path, path: &str, js: String) -> String {
    let js = crate::glob::expand(&js, root, path);
    crate::env::fill(&js, root, minifying())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_declaration_file_is_not_typescript() {
        assert!(!is_typescript("thing.d.ts"));
        assert!(is_typescript("thing.ts"));
    }

    #[test]
    fn jsx_counts_whether_or_not_it_carries_types() {
        assert!(is_typescript("thing.tsx"));
        assert!(is_typescript("thing.jsx"));
    }

    #[test]
    fn a_query_string_does_not_hide_the_extension() {
        assert!(is_typescript("thing.ts?v=123"));
        assert!(is_javascript("thing.js?v=123"));
    }
}
