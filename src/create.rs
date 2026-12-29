//! `sluurp create my-app`: a new app in a folder of its own, as `bun create vite` makes one. Its pages drawn on the
//! server (`routes/`), a page in Markdown, a list kept live (a client component calling `"use server"` functions), an
//! endpoint (`functions/`), a collection (`schema.json`) and the kit's first components; then its packages installed,
//! with the Bun this executable is.

use anyhow::{Context, Result, bail};
use rust_embed::RustEmbed;
use std::io::Write;
use std::path::Path;

#[derive(RustEmbed)]
#[folder = "templates/default"]
struct Default;

/// The app made in `name` (asked for when not given), its packages installed unless `install` is false.
pub fn create(name: Option<String>, install: bool) -> Result<()> {
    let name = match name {
        Some(n) => n,
        None => ask("Project name", "my-app")?,
    };
    let dir = Path::new(&name);
    let slug = dir.file_name().and_then(|n| n.to_str()).unwrap_or("my-app").to_lowercase().replace(|c: char| !c.is_ascii_alphanumeric() && c != '-', "-");
    if dir.exists() && std::fs::read_dir(dir).map(|mut d| d.next().is_some()).unwrap_or(true) {
        bail!("{} is not empty: pick another name", dir.display());
    }
    let title = title_of(&slug);
    for file in Default::iter() {
        let bytes = Default::get(&file).context("a template file")?.data;
        // Stored without its dot, so packing the executable keeps it.
        let path = if file == "gitignore" { ".gitignore".to_string() } else { file.to_string() };
        let at = dir.join(&path);
        std::fs::create_dir_all(at.parent().unwrap_or(dir))?;
        match std::str::from_utf8(&bytes) {
            Ok(text) => std::fs::write(&at, text.replace("{{name}}", &slug).replace("{{title}}", &title))?,
            Err(_) => std::fs::write(&at, &bytes)?,
        }
    }
    println!("Made {} in {}", title, dir.display());
    if install {
        println!("Installing its packages…");
        let exe = std::env::current_exe().context("this executable's path")?;
        let status = std::process::Command::new(exe).args(["bun", "install"]).current_dir(dir).status().context("bun install")?;
        if !status.success() {
            println!("The packages were not installed: run `sluurp bun install` in {} when you are online.", dir.display());
        }
    }
    println!("\nNext:\n  cd {}\n  sluurp serve --public .\n\nThen open http://127.0.0.1:8090 (the admin is at /_/).", dir.display());
    Ok(())
}

/// `my-app` as a person reads it: `My app`.
fn title_of(slug: &str) -> String {
    let spaced = slug.replace(['-', '_'], " ");
    let mut c = spaced.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

/// A question on the terminal, with what Enter takes.
fn ask(question: &str, default: &str) -> Result<String> {
    print!("{question} ({default}): ");
    std::io::stdout().flush()?;
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    let line = line.trim();
    Ok(if line.is_empty() { default.to_string() } else { line.to_string() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_app_has_its_pages_its_list_and_its_name() {
        let root = std::env::temp_dir().join(format!("sluurp-create-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let app = root.join("shop-front");
        create(Some(app.to_string_lossy().into_owned()), false).unwrap();
        for f in ["package.json", ".gitignore", "schema.json", "routes/_layout.js", "routes/index.tsx", "routes/about.md", "routes/todos.tsx", "components/todos.tsx", "functions/hello.ts"] {
            assert!(app.join(f).is_file(), "{f}");
        }
        assert!(std::fs::read_to_string(app.join("package.json")).unwrap().contains("\"name\": \"shop-front\""));
        assert!(std::fs::read_to_string(app.join("routes/_layout.js")).unwrap().contains("Shop front"));
        assert!(create(Some(app.to_string_lossy().into_owned()), false).is_err(), "a folder with files in it is refused");
        let _ = std::fs::remove_dir_all(&root);
    }
}
