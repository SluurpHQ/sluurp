//! An app from a git repository:
//! `sluurp serve --public https://github.com/owner/repo`.
//!
//! The repository is cloned into the current directory, as `git clone`
//! would (`./repo`), one commit deep, and served from there. Run again, the
//! clone is brought up to the latest commit instead; if it cannot be —
//! offline, or changes made in it — what is there is served, with a
//! warning. It is the `git` on this machine that does the work, so whatever
//! it can reach — a private repository through `gh auth` or a credential
//! manager, an SSH key — Sluurp can too.
//!
//! A full URL, as a repository's page or `git clone` has it:
//!
//! * `https://github.com/owner/repo` (GitHub, GitLab or Codeberg), with
//!   `.git` or without, a folder inside it after it (`…/repo/reports`) or
//!   as the site links to one (`…/tree/main/reports`);
//! * `git@github.com:owner/repo.git`, or any `https://…` or `ssh://…`
//!   URL ending in `.git`;
//!
//! and a branch or tag at the end (`…/repo@v2`). Without a folder, the
//! repository is the app, or its `app/` if the repository is not one itself.

use anyhow::{Context, Result, bail};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Where an app is, in a repository.
#[derive(Debug, PartialEq, Eq)]
pub struct Source {
    /// What `git clone` is given.
    pub url: String,
    /// The folder it is cloned into, as `git clone` names it.
    pub name: String,
    /// A folder inside the repository, if one was said.
    pub path: Option<String>,
    /// A branch or tag, if one was said.
    pub reference: Option<String>,
}

/// A git address, or `None` for anything else (a folder on disk).
pub fn parse(spec: &str) -> Option<Source> {
    // A branch or tag at the end: after the last `/`, and not an SSH user.
    let (body, reference) = match spec.rsplit_once('@') {
        Some((body, r))
            if !r.is_empty()
                && !r.contains('/')
                && !r.contains(':')
                && !body.is_empty()
                && !body.ends_with("git") =>
        {
            (body, Some(r.to_string()))
        }
        _ => (spec, None),
    };
    for host in [
        "https://github.com/",
        "https://gitlab.com/",
        "https://codeberg.org/",
    ] {
        if let Some(rest) = body.strip_prefix(host) {
            // `…/tree/<branch>/<folder>`, as the site links to a folder.
            let parts: Vec<&str> = rest.trim_end_matches('/').split('/').collect();
            if parts.len() >= 4 && (parts[2] == "tree" || parts[2] == "-") {
                let skip = if parts[2] == "-" { 4 } else { 3 };
                if parts.len() > skip {
                    let reference = reference.or_else(|| Some(parts[skip].to_string()));
                    let path = parts
                        .get(skip + 1..)
                        .map(|p| p.join("/"))
                        .filter(|p| !p.is_empty());
                    return owner_repo(
                        host,
                        &format!(
                            "{}/{}{}",
                            parts[0],
                            parts[1],
                            path.map(|p| format!("/{p}")).unwrap_or_default()
                        ),
                        reference,
                    );
                }
            }
            return owner_repo(host, rest, reference);
        }
    }
    let looks_like_git = body.starts_with("git@")
        || body.starts_with("git://")
        || body.starts_with("ssh://")
        || ((body.starts_with("https://") || body.starts_with("http://"))
            && body.ends_with(".git"));
    if looks_like_git {
        let name = body
            .rsplit(['/', ':'])
            .next()?
            .trim_end_matches(".git")
            .to_string();
        return (!name.is_empty()).then(|| Source {
            url: body.to_string(),
            name,
            path: None,
            reference,
        });
    }
    None
}

fn owner_repo(base: &str, rest: &str, reference: Option<String>) -> Option<Source> {
    let mut parts = rest.trim_matches('/').splitn(3, '/');
    let owner = parts.next().filter(|s| !s.is_empty())?;
    let repo = parts
        .next()
        .filter(|s| !s.is_empty())?
        .trim_end_matches(".git");
    let path = parts
        .next()
        .map(|p| p.trim_matches('/').to_string())
        .filter(|p| !p.is_empty());
    Some(Source {
        url: format!("{base}{owner}/{repo}.git"),
        name: repo.to_string(),
        path,
        reference,
    })
}

fn git(args: &[&str], dir: Option<&Path>) -> Result<String> {
    let mut command = Command::new("git");
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    let out = command
        .args(args)
        .output()
        .context("running git: is it installed?")?;
    if !out.status.success() {
        bail!(
            "git {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Whether a folder is an app Sluurp serves.
fn is_app(dir: &Path) -> bool {
    ["index.html", "routes"]
        .iter()
        .any(|f| dir.join(f).exists())
}

/// Clone `source` into `into` (or bring its clone up to date), and say
/// which folder in it is the app.
pub fn fetch(source: &Source, into: &Path) -> Result<PathBuf> {
    let dir = into.join(&source.name);
    if dir.join(".git").exists() {
        let origin = git(&["remote", "get-url", "origin"], Some(&dir)).unwrap_or_default();
        let same = |a: &str| {
            a.trim_end_matches(".git")
                .trim_end_matches('/')
                .to_ascii_lowercase()
        };
        if same(&origin) != same(&source.url) {
            bail!(
                "{} is a clone of {origin}, not {}; move it, or serve it as a folder",
                dir.display(),
                source.url
            );
        }
        // One commit deep, as it was cloned: the latest, fetched, and moved
        // to — unless something was changed here, which is kept.
        let what = source.reference.as_deref().unwrap_or("HEAD");
        let updated = git(&["status", "--porcelain"], Some(&dir)).and_then(|changed| {
            if !changed.is_empty() {
                bail!("it has changes of its own");
            }
            git(
                &["fetch", "--quiet", "--depth", "1", "origin", what],
                Some(&dir),
            )?;
            git(&["reset", "--quiet", "--hard", "FETCH_HEAD"], Some(&dir)).map(|_| ())
        });
        match updated {
            Ok(()) => tracing::info!(repo = %source.url, dir = %dir.display(), "up to date"),
            Err(e) => tracing::warn!("serving {} as it is: {e}", dir.display()),
        }
    } else {
        if dir.exists()
            && std::fs::read_dir(&dir)
                .map(|mut d| d.next().is_some())
                .unwrap_or(false)
        {
            bail!(
                "{} exists and is not a clone of {}",
                dir.display(),
                source.url
            );
        }
        tracing::info!(repo = %source.url, dir = %dir.display(), "cloning");
        let target = dir.to_string_lossy().into_owned();
        let mut args = vec!["clone", "--quiet", "--depth", "1"];
        if let Some(r) = &source.reference {
            args.extend(["--branch", r.as_str()]);
        }
        args.extend([source.url.as_str(), target.as_str()]);
        git(&args, None)?;
    }
    let app = match &source.path {
        Some(path) => dir.join(path),
        None if !is_app(&dir) && is_app(&dir.join("app")) => dir.join("app"),
        None => dir,
    };
    if !app.is_dir() {
        bail!("{} is not a folder in {}", app.display(), source.url);
    }
    Ok(app)
}

/// `--public`'s value as a folder: a git address fetched into `into`, a
/// folder as it is.
pub fn resolve(value: &str, into: &Path) -> Result<PathBuf> {
    match parse(value) {
        Some(source) => fetch(&source, into),
        None => Ok(PathBuf::from(value)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn s(url: &str, name: &str, path: Option<&str>, reference: Option<&str>) -> Option<Source> {
        Some(Source {
            url: url.into(),
            name: name.into(),
            path: path.map(Into::into),
            reference: reference.map(Into::into),
        })
    }

    #[test]
    fn what_counts_as_a_git_address() {
        assert_eq!(
            parse("https://github.com/acme/school-app"),
            s(
                "https://github.com/acme/school-app.git",
                "school-app",
                None,
                None
            )
        );
        assert_eq!(
            parse("https://github.com/acme/school-app/reports@v2"),
            s(
                "https://github.com/acme/school-app.git",
                "school-app",
                Some("reports"),
                Some("v2")
            )
        );
        assert_eq!(
            parse("https://github.com/SluurpHQ/sluurp.git"),
            s(
                "https://github.com/SluurpHQ/sluurp.git",
                "sluurp",
                None,
                None
            )
        );
        assert_eq!(
            parse("https://github.com/SluurpHQ/sluurp/tree/main/website"),
            s(
                "https://github.com/SluurpHQ/sluurp.git",
                "sluurp",
                Some("website"),
                Some("main")
            )
        );
        assert_eq!(
            parse("https://gitlab.com/group/app"),
            s("https://gitlab.com/group/app.git", "app", None, None)
        );
        // Shorthands are not addresses: one form to learn.
        assert_eq!(parse("github:da-z/app"), None);
        assert_eq!(
            parse("git@github.com:da-z/app.git"),
            s("git@github.com:da-z/app.git", "app", None, None)
        );
        // Folders on disk are folders.
        assert_eq!(parse("website"), None);
        assert_eq!(parse("examples/todos/app"), None);
        assert_eq!(parse("./app"), None);
        assert_eq!(parse("C:\\apps\\site"), None);
    }
}
