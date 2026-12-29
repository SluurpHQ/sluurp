//! The Marketplace's API over a registry in a folder: the catalog with a release's listing and changelog, its README
//! and pictures checked against the index, installing (the plugin's own route answering at once), an update told
//! when a newer release is out, updating, removing, and none of it for anybody but a superuser.

use crate::harness::Server;
use serde_json::json;
use std::path::Path;

fn write(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

/// The plugin `hello` at `version`, its changelog saying `said`, released into the registry.
fn release(reg: &Path, version: &str, said: &str) {
    let dir = reg.join("hello");
    write(&dir.join("plugin.json"), &json!({
        "name": "hello", "version": version, "description": "Says hello.", "kind": "example", "category": "developer",
        "license": "MIT", "commercial": "free", "routes": [{ "base": "/api/hello" }],
    }).to_string());
    write(&dir.join("functions/api.ts"), &format!("export const rule = \"\";\nexport default () => ({{ hello: \"{version}\" }});\n"));
    write(&dir.join("README.md"), "# Hello\n\nIt says hello.\n");
    let log = std::fs::read_to_string(dir.join("CHANGELOG.md")).unwrap_or_else(|_| "# Changelog\n".into());
    write(&dir.join("CHANGELOG.md"), &log.replacen("# Changelog\n", &format!("# Changelog\n\n## {version}\n\n- {said}\n"), 1));
    std::fs::create_dir_all(dir.join("media")).unwrap();
    std::fs::write(dir.join("media/shot.png"), b"\x89PNG\r\n\x1a\nnot really").unwrap();
    sluurp::plugin_registry::release(reg, "hello").unwrap();
}

#[tokio::test]
async fn plugins_are_found_read_about_installed_updated_and_removed() {
    let root = std::env::temp_dir().join(format!("sluurp-marketplace-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (reg, app) = (root.join("registry"), root.join("app"));
    std::fs::create_dir_all(&reg).unwrap();
    write(&app.join("index.html"), "<!doctype html><title>app</title>");
    std::fs::create_dir_all(app.join("plugins")).unwrap();
    release(&reg, "1.0.0", "First.");
    // The registry this app takes plugins from, besides Sluurp's own (not read here: no network in a test).
    // The registry the app takes plugins from, in its package.json.
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("package.json"), json!({ "private": true, "sluurp": { "registries": [reg.to_string_lossy().replace('\\', "/")] } }).to_string()).unwrap();

    let s = Server::start_serving(&app).await;
    let admin = s.admin();
    let (status, _) = s.anon().get("/api/plugins").await;
    assert!(status == 401 || status == 403, "{status}");

    let (status, catalog) = admin.get("/api/plugins").await;
    assert_eq!(status, 200, "{catalog}");
    let hello = catalog["plugins"].as_array().unwrap().iter().find(|p| p["name"] == "hello").cloned().expect("hello listed");
    assert_eq!(hello["latest"], "1.0.0");
    assert_eq!(hello["commercial"], "free");
    assert_eq!(hello["versions"][0]["changelog"], "- First.");
    assert_eq!(hello["media"], json!(["media/shot.png"]));
    assert!(hello["installed"].is_null());

    // A release's README and its pictures, as the index lists them.
    let http = reqwest::Client::new();
    let got = http.get(format!("{}/api/plugins/hello/1.0.0/media/shot.png", s.base)).bearer_auth(s.admin_token()).send().await.unwrap();
    assert_eq!(got.status(), 200);
    assert_eq!(got.headers()["content-type"], "image/png");
    let readme = http.get(format!("{}/api/plugins/hello/1.0.0/README.md", s.base)).bearer_auth(s.admin_token()).send().await.unwrap();
    assert!(readme.text().await.unwrap().contains("It says hello"));
    let (status, _) = admin.get("/api/plugins/hello/1.0.0/functions/../../index.json").await;
    assert_ne!(status, 200);

    let spec = format!("{}:hello", reg.to_str().unwrap().replace('\\', "/"));
    let (status, after) = admin.post("/api/plugins/install", &json!({ "specs": [format!("{spec}@^1.0.0")] })).await;
    assert_eq!(status, 200, "{after}");
    let (status, said) = s.anon().get("/api/hello").await;
    assert_eq!((status, said["hello"].as_str()), (200, Some("1.0.0")), "its route answers once installed");

    release(&reg, "1.1.0", "Louder.");
    let (_, catalog) = admin.get("/api/plugins?fresh=1").await;
    let hello = catalog["plugins"].as_array().unwrap().iter().find(|p| p["name"] == "hello").cloned().unwrap();
    assert_eq!((hello["installed"].as_str(), hello["latest"].as_str(), hello["update"].as_bool()), (Some("1.0.0"), Some("1.1.0"), Some(true)));

    let (status, after) = admin.post("/api/plugins/install", &json!({ "specs": [format!("{spec}@^1.1.0")] })).await;
    assert_eq!(status, 200, "{after}");
    assert_eq!(s.anon().get("/api/hello").await.1["hello"], "1.1.0");

    let (status, after) = admin.post("/api/plugins/remove", &json!({ "names": ["hello"] })).await;
    assert_eq!(status, 200, "{after}");
    assert!(after["plugins"].as_array().unwrap().iter().find(|p| p["name"] == "hello").unwrap()["installed"].is_null());
    assert_eq!(s.anon().get("/api/hello").await.0, 404);
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn a_library_comes_with_what_needs_it_and_never_alone() {
    let root = std::env::temp_dir().join(format!("sluurp-library-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (reg, app) = (root.join("registry"), root.join("app"));
    for (name, kind, deps) in [("shared", "library", json!({})), ("greet", "feature", json!({ "shared": "^1.0.0" }))] {
        let dir = reg.join(name);
        write(&dir.join("plugin.json"), &json!({ "name": name, "version": "1.0.0", "description": name, "kind": kind, "license": "MIT", "commercial": "free", "deps": deps }).to_string());
        write(&dir.join("functions/api.ts"), "export const rule = \"\";\nexport default () => ({});\n");
        write(&dir.join("CHANGELOG.md"), "# Changelog\n\n## 1.0.0\n\n- First.\n");
        sluurp::plugin_registry::release(&reg, name).unwrap();
    }
    write(&app.join("index.html"), "<!doctype html><title>app</title>");
    std::fs::create_dir_all(app.join("plugins")).unwrap();
    std::fs::write(app.join("package.json"), json!({ "private": true, "sluurp": { "registries": [reg.to_string_lossy().replace('\\', "/")] } }).to_string()).unwrap();
    let s = Server::start_serving(&app).await;
    let admin = s.admin();
    let at = reg.to_str().unwrap().replace('\\', "/");

    let (status, said) = admin.post("/api/plugins/install", &json!({ "specs": [format!("{at}:shared@^1.0.0")] })).await;
    assert_eq!(status, 400, "{said}");
    assert!(said["message"].as_str().unwrap_or("").contains("library"), "{said}");

    let (status, after) = admin.post("/api/plugins/install", &json!({ "specs": [format!("{at}:greet@^1.0.0")] })).await;
    assert_eq!(status, 200, "{after}");
    let installed = |name: &str| after["plugins"].as_array().unwrap().iter().find(|p| p["name"] == name).unwrap()["installed"].clone();
    assert_eq!((installed("greet"), installed("shared")), (json!("1.0.0"), json!("1.0.0")), "the library came with it");
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn sluurp_test_brings_the_library_its_plugin_requires() {
    // `sluurp test` on a plugin of a repository whose library is not beside it (the store needing storefront):
    // the app made for the run installs the library, as the plugin needing it would bring it.
    let root = std::env::temp_dir().join(format!("sluurp-test-library-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (reg, repo, data) = (root.join("registry"), root.join("plugins-pro"), root.join("data"));
    write(&reg.join("shelfkit/plugin.json"), &json!({ "name": "shelfkit", "version": "1.0.0", "description": "shelfkit", "kind": "library", "license": "MIT", "commercial": "free" }).to_string());
    write(&reg.join("shelfkit/functions/api.ts"), "export const rule = \"\";\nexport default () => ({});\n");
    write(&reg.join("shelfkit/CHANGELOG.md"), "# Changelog\n\n## 1.0.0\n\n- First.\n");
    sluurp::plugin_registry::release(&reg, "shelfkit").unwrap();
    let at = reg.to_str().unwrap().replace('\\', "/");
    write(&repo.join("shop/plugin.json"), &json!({ "name": "shop", "version": "0.1.0", "description": "shop", "deps": { "shelfkit": "^1.0.0" } }).to_string());
    write(&repo.join("shop/functions/api.ts"), "export const rule = \"\";\nexport default () => ({});\n");
    write(&repo.join("shop/tests/shop.test.ts"), "");
    // The registry the run's app takes plugins from (Sluurp's own, read too, has no `shelfkit`).
    write(&data.join("app/package.json"), &json!({ "private": true, "sluurp": { "registries": [at] } }).to_string());

    let sys = sluurp::sys::Sys::production();
    let app = sluurp::cli::plugin_test_app(&repo.join("shop"), &data, &sys).await.expect("the app is made, its library with it").expect("a plugin's folder");
    assert!(app.join("plugins/shop/plugin.json").is_file());
    let projects = sluurp::projects::Projects::on_disk(data.clone(), sys);
    sluurp::vfs::serve(&app, "", projects.get(sluurp::projects::DEFAULT_PROJECT).await.unwrap()).await.unwrap();
    let lock = sluurp::plugin_registry::read_lock(&app);
    sluurp::vfs::forget(&app);
    assert_eq!(lock.get("shelfkit").map(|v| v["version"].clone()), Some(json!("1.0.0")), "{lock:?}");
    let _ = std::fs::remove_dir_all(&root);
}

#[tokio::test]
async fn a_folder_plugin_taken_in_brings_what_it_requires_at_its_range_raised() {
    // A deploy bringing a folder plugin that now needs a newer library (the store raised to storefront ^0.2): the
    // library moves to a version the range allows, not left where it was.
    let root = std::env::temp_dir().join(format!("sluurp-folder-deps-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (reg, shop, data, app) = (root.join("registry"), root.join("shop"), root.join("data"), root.join("app"));
    let release = |version: &str| {
        write(&reg.join("shelfkit/plugin.json"), &json!({ "name": "shelfkit", "version": version, "description": "shelfkit", "kind": "library", "license": "MIT", "commercial": "free" }).to_string());
        write(&reg.join("shelfkit/functions/api.ts"), "export const rule = \"\";\nexport default () => ({});\n");
        let log = std::fs::read_to_string(reg.join("shelfkit/CHANGELOG.md")).unwrap_or_else(|_| "# Changelog\n".into());
        write(&reg.join("shelfkit/CHANGELOG.md"), &log.replacen("# Changelog\n", &format!("# Changelog\n\n## {version}\n\n- Out.\n"), 1));
        sluurp::plugin_registry::release(&reg, "shelfkit").unwrap();
    };
    release("1.0.0");
    let needs = |range: &str| write(&shop.join("plugin.json"), &json!({ "name": "shop", "version": "0.1.0", "description": "shop", "deps": { "shelfkit": range } }).to_string());
    needs("^1.0.0");
    write(&shop.join("functions/api.ts"), "export const rule = \"\";\nexport default () => ({});\n");
    write(&app.join("index.html"), "<!doctype html><title>app</title>");
    let at = reg.to_str().unwrap().replace('\\', "/");
    write(&app.join("package.json"), &json!({ "private": true, "sluurp": { "registries": [at], "plugins": { "shop": format!("file:{}", shop.to_string_lossy().replace('\\', "/")) } } }).to_string());

    let projects = sluurp::projects::Projects::on_disk(data.clone(), sluurp::sys::Sys::production());
    let db = projects.get(sluurp::projects::DEFAULT_PROJECT).await.unwrap();
    let library = |app: &Path| sluurp::plugin_registry::read_lock(app).get("shelfkit").map(|v| v["version"].clone());
    sluurp::plugin_registry::take_in(&app, "", db.clone()).await.unwrap();
    assert_eq!(library(&app), Some(json!("1.0.0")), "brought with the folder");

    release("2.0.0");
    needs("^2.0.0");
    sluurp::plugin_registry::take_in(&app, "", db.clone()).await.unwrap();
    assert_eq!(library(&app), Some(json!("2.0.0")), "moved to what the raised range allows");
    sluurp::vfs::forget(&app);
    let _ = std::fs::remove_dir_all(&root);
}

/// The plugin `hello` as a package at `version`, in a folder of its own.
fn package(root: &Path, version: &str) -> String {
    let dir = root.join(format!("hello-{version}"));
    write(&dir.join("package.json"), &json!({ "name": "@sluurp-plugins/hello", "version": version }).to_string());
    write(&dir.join("plugin.json"), &json!({ "name": "hello", "version": version, "description": "Says hello.", "routes": [{ "base": "/api/hello" }] }).to_string());
    write(&dir.join("functions/api.ts"), &format!("export const rule = \"\";\nexport default () => ({{ hello: \"{version}\" }});\n"));
    format!("file:{}", dir.to_string_lossy().replace('\\', "/"))
}

#[tokio::test]
async fn a_newer_package_replaces_the_plugin_stored() {
    let root = std::env::temp_dir().join(format!("sluurp-plugin-package-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let app = root.join("app");
    write(&app.join("index.html"), "<!doctype html><title>app</title>");
    // As a deploy brings it: its package.json, and its packages installed (`sluurp build` packs them).
    let deploy = |version: &str| {
        let spec = package(&root, version);
        write(&app.join("package.json"), &json!({ "name": "app", "private": true, "dependencies": { "@sluurp-plugins/hello": spec } }).to_string());
        let _ = std::fs::remove_file(app.join("bun.lock"));
        let done = std::process::Command::new("bun").args(["install", "--no-progress"]).current_dir(&app).output().unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
    };
    deploy("1.0.0");

    let s = Server::start_serving(&app).await;
    // Once the store has it: plugins are taken in as the server starts, in the background.
    let said = |s: &Server| {
        let anon = s.anon();
        async move {
            for _ in 0..80 {
                if let Some(v) = anon.get("/api/hello").await.1["hello"].as_str() {
                    return Some(v.to_string());
                }
                tokio::time::sleep(std::time::Duration::from_millis(250)).await;
            }
            None
        }
    };
    assert_eq!(said(&s).await.as_deref(), Some("1.0.0"), "taken into the store as the server starts");

    // A deploy bringing the package at a newer version: the stored one is replaced, not kept.
    deploy("2.0.0");
    sluurp::plugin_registry::install_locked(&app).await.unwrap();
    assert_eq!(said(&s).await.as_deref(), Some("2.0.0"));
    let _ = std::fs::remove_dir_all(&root);
}
