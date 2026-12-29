//! `tsconfig.paths.json` for Sluurp's own tree, written by the server: what
//! an editor needs to find every `sluurp/…` name, and every vendored
//! package, that a page's import map gives the browser.
//!
//! Kept by hand, the list in `tsconfig.json` fell behind the import map
//! (nine names missing, `sluurp/later` among them) and every import of those
//! was `any` in the editor. So it is made from the import map itself
//! (`dev::standard_imports`), at the start of a debug build run from its own
//! tree and again whenever `client/` changes: each name at its declarations
//! where they are written by hand (`types/`), else at its source in
//! `client/`; and the vendored packages from the `tsconfig.paths.json`
//! that `sluurp add` writes beside them (Sluurp's `vendored/`, each
//! example's). `tsconfig.json` extends it and lists nothing itself.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Names declared by hand, and where (or served by the host, not in the import map: `sluurp/test`, which `sluurp test`
/// bundles); the rest are found in `client/`.
const TYPED: &[(&str, &str)] = &[
    ("sluurp", "types/sluurp-client.d.ts"),
    ("@sluurp/twist/signals", "types/sluurp-reactive.d.ts"),
    ("sluurp/server", "types/sluurp-server.d.ts"),
    ("sluurp/test", "client/sluurp-test.ts"),
];

/// The source in `client/` of a module served at `url`: `/sluurp-sync.js` is
/// `client/sluurp-sync.ts`; a folder, `/kit/`, is `client/kit/`.
fn source_of(root: &Path, url: &str) -> Option<String> {
    let path = url.trim_start_matches('/');
    let path = match path {
        p if p.starts_with("kit/") => format!("client/{p}"),
        p => format!("client/{p}"),
    };
    if path.ends_with('/') {
        return root.join(&path).is_dir().then_some(path);
    }
    let stem = [".js", ".ts", ".tsx"]
        .iter()
        .find_map(|e| path.strip_suffix(e))
        .unwrap_or(&path);
    [".ts", ".tsx", ".js"]
        .iter()
        .map(|e| format!("{stem}{e}"))
        .find(|p| root.join(p).is_file())
}

/// Every name an editor should know in Sluurp's tree, and where it is.
pub fn paths(root: &Path) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, url) in crate::dev::standard_imports() {
        let Some(url) = url.as_str() else { continue };
        if !name.starts_with("sluurp") || url.starts_with("/sluurp-vendor/") {
            continue;
        }
        if TYPED.iter().any(|(n, _)| *n == name) {
            continue;
        }
        if let Some(source) = source_of(root, url) {
            if name.ends_with('/') {
                out.insert(format!("{name}*"), vec![format!("./{source}*")]);
            } else {
                out.insert(name, vec![format!("./{source}")]);
            }
        }
    }
    for (name, file) in TYPED {
        if root.join(file).is_file() {
            out.insert(name.to_string(), vec![format!("./{file}")]);
        }
    }
    // The plugins Sluurp's own code reaches for (the admin's blocks field: `sluurp/blocks`), from the plugins'
    // repository beside this one when it is checked out there.
    if let Ok(plugins) = std::fs::read_dir(root.join("../sluurp-plugins")) {
        for e in plugins.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            let client = e.path().join("client");
            if !client.is_dir() {
                continue;
            }
            if let Some(index) = ["index.ts", "index.tsx", "index.js"].iter().find(|f| client.join(f).is_file()) {
                out.entry(format!("sluurp/{name}")).or_insert_with(|| vec![format!("../sluurp-plugins/{name}/client/{index}")]);
            }
            out.entry(format!("sluurp/{name}/*")).or_insert_with(|| vec![format!("../sluurp-plugins/{name}/client/*")]);
        }
    }
    out
}

/// `tsconfig.paths.json` written in `root`, if what it says changed.
pub fn write(root: &Path) {
    let file = root.join("tsconfig.paths.json");
    let doc = serde_json::json!({
        "//": [
            "Written by the server (src/tsconfig_paths.rs) from the import map pages get, and the",
            "vendored packages' own tsconfig.paths.json: not to be edited. tsconfig.json extends it."
        ],
        // No baseUrl: every target starts with "./", which resolves from this
        // file on its own (TypeScript 4.1 on) — and TypeScript 7 (tsgo) refuses it.
        "compilerOptions": { "paths": paths(root) },
    });
    let text = serde_json::to_string_pretty(&doc).unwrap_or_default() + "\n";
    if std::fs::read_to_string(&file).ok().as_deref() != Some(text.as_str())
        && let Err(e) = std::fs::write(&file, text)
    {
        tracing::debug!("tsconfig.paths.json not written: {e}");
    }
}

/// `tsconfig.json` in `dir` made to extend `paths_file`: written, with the
/// options a Sluurp app is checked with, when there is none; the `extends`
/// put in, as its first key, when there is one that lacks it. Its text is
/// otherwise left as it is (comments and all: it is JSONC, not JSON).
pub fn ensure(dir: &Path, paths_file: &str) {
    let file = dir.join("tsconfig.json");
    let wanted = format!("\"extends\": \"{paths_file}\"");
    match std::fs::read_to_string(&file) {
        Err(_) => {
            let text = format!(
                "{{\n  {wanted},\n  \"compilerOptions\": {{\n    \"target\": \"ES2022\",\n    \"module\": \"ESNext\",\n    \"moduleResolution\": \"Bundler\",\n    \"lib\": [\"ES2022\", \"DOM\", \"DOM.Iterable\"],\n    \"strict\": true,\n    \"noEmit\": true,\n    \"skipLibCheck\": true,\n    \"isolatedModules\": true,\n    \"jsx\": \"react-jsx\",\n    \"jsxImportSource\": \"sluurp/ui\",\n    \"allowImportingTsExtensions\": true\n  }}\n}}\n"
            );
            let _ = std::fs::write(&file, text);
        }
        Ok(text) if !text.contains(paths_file) => {
            let text = if let Some(at) = text.find("\"extends\"") {
                // Extending something else already: both, as TypeScript 5 allows.
                let rest = &text[at + "\"extends\"".len()..];
                let colon = rest.find(':').map(|c| at + "\"extends\"".len() + c + 1);
                let value = colon.map(|c| (c, text[c..].trim_start()));
                match value {
                    Some((c, v)) if v.starts_with('[') => {
                        let open = c + text[c..].find('[').unwrap_or(0) + 1;
                        format!("{}\"{paths_file}\", {}", &text[..open], &text[open..])
                    }
                    Some((c, v)) if v.starts_with('"') => {
                        let start = c + text[c..].find('"').unwrap_or(0);
                        let end = start + 1 + text[start + 1..].find('"').unwrap_or(0) + 1;
                        format!(
                            "{}[\"{paths_file}\", {}]{}",
                            &text[..start],
                            &text[start..end],
                            &text[end..]
                        )
                    }
                    _ => return,
                }
            } else {
                let Some(open) = text.find('{') else { return };
                format!("{}\n  {wanted},{}", &text[..=open], &text[open + 1..])
            };
            let _ = std::fs::write(&file, text);
        }
        Ok(_) => {}
    }
}

/// Sluurp's own tree, when this is a debug build run from it: where to write.
pub fn own_tree() -> Option<PathBuf> {
    if !cfg!(debug_assertions) {
        return None;
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    (root.join("client").is_dir() && root.join("tsconfig.json").is_file()).then_some(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_name_sluurps_own_code_imports_is_known_to_the_editor() {
        let Some(root) = own_tree() else { return };
        write(&root);
        let paths = paths(&root);
        for name in [
            "sluurp",
            "@sluurp/twist/signals",
            "sluurp/live",
            "sluurp/test",
        ] {
            assert!(
                paths.contains_key(name),
                "{name} missing: {:?}",
                paths.keys().collect::<Vec<_>>()
            );
        }
        assert_eq!(paths["@sluurp/twist/signals"], ["./types/sluurp-reactive.d.ts"]);
        // The blocks plugin, from the plugins' repository beside this one, for the admin's blocks field.
        if root.join("../sluurp-plugins/blocks/client").is_dir() {
            assert_eq!(paths["sluurp/blocks/*"], ["../sluurp-plugins/blocks/client/*"], "{:?}", paths.keys().collect::<Vec<_>>());
        }
    }

    #[test]
    fn a_tsconfig_is_made_or_given_the_extends() {
        let dir = std::env::temp_dir().join(format!("sluurp-tsconfig-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file = dir.join("tsconfig.json");
        let _ = std::fs::remove_file(&file);
        ensure(&dir, "./p.json");
        let made = std::fs::read_to_string(&file).unwrap();
        assert!(made.contains("\"extends\": \"./p.json\"") && made.contains("sluurp/ui"));
        std::fs::write(&file, "{ // mine\n  \"compilerOptions\": {}\n}").unwrap();
        ensure(&dir, "./p.json");
        let given = std::fs::read_to_string(&file).unwrap();
        assert!(
            given.starts_with("{\n  \"extends\": \"./p.json\", // mine"),
            "{given}"
        );
        ensure(&dir, "./p.json");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), given, "once");
        std::fs::write(&file, "{\"extends\": \"./base.json\"}").unwrap();
        ensure(&dir, "./p.json");
        assert_eq!(
            std::fs::read_to_string(&file).unwrap(),
            "{\"extends\": [\"./p.json\", \"./base.json\"]}"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
