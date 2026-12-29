//! What an editor needs to read a Sluurp app as Sluurp does, written into the
//! app as it is served in development: `.sluurp/` with Sluurp's declarations
//! and the client's sources, a `tsconfig.json` naming every `sluurp/…` module
//! and the JSX the compiler uses, and the app's own `tsconfig.json` extending
//! it (made when there is none). Without them an editor (Zed, VS Code) and the
//! agent in it see every `sluurp/…` import as missing and every `class=` as an
//! error; with them, the same types the Hawkeye editor reads.
//!
//! `.sluurp/` is ignored by git (its own `.gitignore`): it is made, not kept.

use std::path::Path;

use rust_embed::RustEmbed;

/// The hand-written declarations (`types/`), shipped in the binary beside the client.
#[derive(RustEmbed)]
#[folder = "types/"]
struct Types;

/// A file written where it is not already the same: an editor watching the
/// folder is not told of a change that is none.
fn put(path: &Path, bytes: &[u8]) {
    if std::fs::read(path).ok().as_deref() == Some(bytes) {
        return;
    }
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Err(e) = std::fs::write(path, bytes) {
        tracing::debug!("{} not written: {e}", path.display());
    }
}

/// `.sluurp/` and `tsconfig.json` in the app at `app`, made or brought up to date.
///
/// Run from Sluurp's own tree (a debug build in its checkout), nothing is copied: the names point at that tree's
/// `types/` and `client/` themselves, so what an editor reads is what Sluurp is now. Otherwise Sluurp's
/// declarations and client come out of the binary into `.sluurp/`, the same files every start.
pub fn write(app: &Path) {
    let dot = app.join(".sluurp");
    put(&dot.join(".gitignore"), b"# Made by Sluurp for editors, not kept.\n*\n");
    if crate::tsconfig_paths::own_tree().is_some() {
        // Copies of before, which nothing points at now.
        for old in ["client", "types", "vendored", "ui"] {
            let _ = std::fs::remove_dir_all(dot.join(old));
        }
    } else {
        copy_from_binary(&dot);
    }
    write_paths(app);
}

/// Sluurp's client, its vendored packages' declarations and its own declarations, out of the binary.
fn copy_from_binary(dot: &Path) {
    for name in crate::admin::ClientAssets::iter() {
        let keep = [".ts", ".tsx", ".js", ".d.ts", ".json"].iter().any(|e| name.ends_with(e)) && !name.contains(".stories.") && !name.contains(".gallery.");
        if !keep {
            continue;
        }
        if let Some(file) = crate::admin::ClientAssets::get(&name) {
            put(&dot.join("client").join(name.as_ref()), &file.data);
        }
    }
    for name in Types::iter() {
        if let Some(file) = Types::get(&name) {
            put(&dot.join("types").join(name.as_ref()), &file.data);
        }
    }
}

/// `to` as a path from `from`, with forward slashes: `../../sluurp`.
fn relative(from: &Path, to: &Path) -> String {
    let clean = |p: &Path| crate::dev::strip_verbatim(p.canonicalize().unwrap_or_else(|_| p.to_path_buf()));
    let (from, to) = (clean(from), clean(to));
    let (a, b): (Vec<_>, Vec<_>) = (from.components().collect(), to.components().collect());
    let same = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let mut parts: Vec<String> = std::iter::repeat_n("..".to_string(), a.len() - same).collect();
    parts.extend(b[same..].iter().map(|c| c.as_os_str().to_string_lossy().to_string()));
    if parts.is_empty() { ".".into() } else { parts.join("/") }
}

/// `.sluurp/tsconfig.json`: every name a page's import map has, where its declarations are; written when what it
/// says changed, so it is kept current by asking again (a plugin given browser code, a package vendored).
pub fn write_paths(app: &Path) {
    let dot = app.join(".sluurp");
    let _ = std::fs::create_dir_all(&dot);
    // Sluurp's names: in its own tree, from there; else from the copies beside this file.
    let (mut paths, base) = match crate::tsconfig_paths::own_tree() {
        Some(tree) => {
            let rel = relative(&dot, &tree);
            let rebased = crate::tsconfig_paths::paths(&tree)
                .into_iter()
                // Sluurp's tree's view of the plugins' repository: an app has its own plugins, below.
                .filter(|(_, targets)| !targets.iter().any(|t| t.contains("sluurp-plugins/")))
                .map(|(name, targets)| (name, targets.into_iter().map(|t| format!("{rel}/{}", t.trim_start_matches("./"))).collect()))
                .collect();
            (rebased, rel)
        }
        None => (crate::tsconfig_paths::paths(&dot), ".".to_string()),
    };
    // Plugins' browser code, by the names the import map gives it (`sluurp/pages`, `plugin:pages`): an app's
    // folders (`plugins/`), its packages (`node_modules/@sluurp-plugins/`, a sealed one's types only), and, in a
    // repository of plugins, the plugins beside each other.
    for (folder, prefix) in [
        (app.join("plugins"), "../plugins/"),
        (app.join("node_modules").join("@sluurp-plugins"), "../node_modules/@sluurp-plugins/"),
        (app.to_path_buf(), "../"),
    ] {
        let Ok(entries) = std::fs::read_dir(&folder) else { continue };
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if prefix != "../plugins/" && (!e.path().join("plugin.json").is_file() || paths.contains_key(&format!("plugin:{name}/*"))) {
                continue;
            }
            let client = e.path().join("client");
            // Its files by path, and the plugin by its name when it has an index (one with none is only files).
            let index = ["index.ts", "index.tsx", "index.js", "index.d.ts"].iter().find(|f| client.join(f).is_file());
            for key in [format!("plugin:{name}"), format!("sluurp/{name}")] {
                if let Some(index) = index {
                    paths.insert(key.clone(), vec![format!("{prefix}{name}/client/{index}")]);
                }
                // A file of its browser code by its name, else any of its files (`plugin:payments/server/provider.ts`).
                paths.insert(format!("{key}/*"), vec![format!("{prefix}{name}/client/*"), format!("{prefix}{name}/*")]);
            }
        }
    }
    // Sluurp's client, as the server answers it (the host writes it into .sluurp/packages while developing).
    paths.insert("@sluurp/client".into(), vec!["./packages/client/index.d.ts".into()]);
    paths.insert("@sluurp/client/*".into(), vec!["./packages/client/*".into()]);
    paths.insert("@sluurp/react".into(), vec!["./packages/react/index.d.ts".into()]);
    let doc = serde_json::json!({
        "//": "Made by Sluurp for editors (src/app_types.rs), from the import map pages get: not to be edited. The app's tsconfig.json extends it.",
        "compilerOptions": {
            "target": "ES2022",
            "module": "ESNext",
            "moduleResolution": "Bundler",
            "lib": ["ES2022", "DOM", "DOM.Iterable"],
            "strict": true,
            "noEmit": true,
            "skipLibCheck": true,
            "isolatedModules": true,
            "jsx": "react-jsx",
            "jsxImportSource": "sluurp/ui",
            "allowImportingTsExtensions": true,
            "paths": paths,
        },
        // The globals a page and server code see without importing them.
        "files": [format!("{base}/types/sluurp-global.d.ts"), format!("{base}/types/sluurp-server.d.ts"), format!("{base}/types/sluurp-extra.d.ts"), format!("{base}/types/vendored.d.ts")],
    });
    put(&dot.join("tsconfig.json"), (serde_json::to_string_pretty(&doc).unwrap_or_default() + "\n").as_bytes());
    // The app's own: made when there is none, given the `extends` when it lacks it. An app with a package.json of
    // its own is Bun's (React, its packages from npm): its tsconfig is its own, as `bun init` made it.
    let own = app.join("tsconfig.json");
    if app.join("package.json").exists() {
        return;
    }
    if !own.exists() {
        put(&own, b"{\n  \"extends\": \"./.sluurp/tsconfig.json\",\n  \"include\": [\"**/*.ts\", \"**/*.tsx\"],\n  \"exclude\": [\".sluurp\", \"vendor\", \"node_modules\"]\n}\n");
    } else {
        crate::tsconfig_paths::ensure(app, "./.sluurp/tsconfig.json");
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_app_gets_what_an_editor_needs() {
        let dir = std::env::temp_dir().join(format!("sluurp-app-types-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        super::write(&dir);
        let config: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join(".sluurp/tsconfig.json")).unwrap()).unwrap();
        let paths = &config["compilerOptions"]["paths"];
        for name in ["sluurp", "@sluurp/twist/signals"] {
            let target = paths[name][0].as_str().unwrap_or_else(|| panic!("{name} missing: {paths}"));
            let file = dir.join(".sluurp").join(target.trim_start_matches("./").trim_end_matches('*'));
            assert!(file.exists(), "{name} points at {target}, which is not there");
        }
        assert!(std::fs::read_to_string(dir.join("tsconfig.json")).unwrap().contains("./.sluurp/tsconfig.json"));
        assert!(std::fs::read_to_string(dir.join(".sluurp/.gitignore")).unwrap().contains('*'));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_plugin_package_is_typed_from_its_declarations() {
        let dir = std::env::temp_dir().join(format!("sluurp-app-types-package-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // A sealed package: its declarations only, a client index and a server module.
        let pkg = dir.join("node_modules/@sluurp-plugins/pay");
        for (file, text) in [("plugin.json", "{\"name\":\"pay\"}"), ("client/index.d.ts", "export {};"), ("server/provider.d.ts", "export {};")] {
            std::fs::create_dir_all(pkg.join(file).parent().unwrap()).unwrap();
            std::fs::write(pkg.join(file), text).unwrap();
        }
        super::write(&dir);
        let config: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(dir.join(".sluurp/tsconfig.json")).unwrap()).unwrap();
        let paths = &config["compilerOptions"]["paths"];
        assert_eq!(paths["plugin:pay"], serde_json::json!(["../node_modules/@sluurp-plugins/pay/client/index.d.ts"]), "{paths}");
        assert_eq!(paths["plugin:pay/*"], serde_json::json!(["../node_modules/@sluurp-plugins/pay/client/*", "../node_modules/@sluurp-plugins/pay/*"]), "{paths}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
