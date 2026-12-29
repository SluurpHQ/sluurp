//! Test and demo data, shipped in the app bundle.
//!
//! Files under `seeds/` are applied in filename order, so they are numbered:
//!
//! ```text
//! seeds/
//!   01_schema.json     collections and fixed rows
//!   02_pupils.js       generated volume
//! ```
//!
//! A `.json` seed is an import document — the same shape `sluurp import`
//! takes. A `.js` seed is a function that runs in the sandbox and creates
//! whatever it likes, which is what makes generating three hundred pupils
//! bearable.
//!
//! Putting them in the bundle means the data that makes an app demonstrable
//! travels with the app, is reviewed with it, and can be rolled back with it.
//!
//! # Why this refuses to run on production by default
//!
//! Seeding is the one operation here that exists to *invent* data. Running it
//! against real records is not a mistake anyone makes twice, and not one the
//! machine should make easy. A channel whose name suggests production is
//! refused unless the caller insists, which is cheap to type and impossible
//! to do by accident.

use crate::api::ImportDoc;
use crate::auth::Auth;
use crate::error::{Error, Result};
use crate::functions;
use crate::storage::Storage;
use serde::Serialize;
use serde_json::{Value, json};
use std::sync::Arc;

/// Where seeds live inside a bundle.
pub const DIRECTORY: &str = "seeds";

/// Channel names taken to mean "real data lives here".
const PROTECTED: [&str; 4] = ["prod", "production", "live", "main"];

pub fn is_protected(channel: &str) -> bool {
    PROTECTED.contains(&channel.to_ascii_lowercase().as_str())
}

#[derive(Debug, Serialize)]
pub struct Applied {
    pub file: String,
    pub outcome: Value,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub channel: String,
    pub project: String,
    pub applied: Vec<Applied>,
}

/// Seed files in a bundle, in the order they should run.
pub async fn files(control: &dyn Storage, channel: &str) -> Result<Vec<String>> {
    let channels = control.channels().await?;
    let Some(bundle) = channels.get(channel) else {
        return Err(Error::NotFound(format!("channel {channel:?}")));
    };

    let mut paths: Vec<String> = control
        .bundle_paths(bundle)
        .await?
        .into_iter()
        .filter(|p| {
            p.starts_with(&format!("{DIRECTORY}/")) && (p.ends_with(".json") || p.ends_with(".js"))
        })
        .collect();
    // Filename order is the contract: numbering is how a seed says it depends
    // on an earlier one.
    paths.sort();
    Ok(paths)
}

/// Apply every seed in the app's bundle to the app's project.
pub async fn run(
    db: Arc<dyn Storage>,
    control: Arc<dyn Storage>,
    channel: &str,
    project: &str,
    force: bool,
) -> Result<Report> {
    if is_protected(channel) && !force {
        return Err(Error::Forbidden(format!(
            "{channel} looks like production, so seeding is refused; pass --force if it really is not"
        )));
    }

    let paths = files(control.as_ref(), channel).await?;
    if paths.is_empty() {
        return Err(Error::NotFound(format!(
            "no {DIRECTORY}/ files in the bundle {channel} serves"
        )));
    }

    let channels = control.channels().await?;
    let bundle = channels
        .get(channel)
        .cloned()
        .ok_or_else(|| Error::NotFound(format!("channel {channel:?}")))?;

    let mut applied = Vec::new();
    for path in paths {
        let bytes = control
            .bundle_file(&bundle, &path)
            .await?
            .ok_or_else(|| Error::NotFound(format!("{path} vanished from the bundle")))?;
        let source = String::from_utf8(bytes)
            .map_err(|_| Error::bad(format!("{path} is not valid UTF-8")))?;

        let outcome = if path.ends_with(".json") {
            let doc: ImportDoc =
                serde_json::from_str(&source).map_err(|e| Error::bad(format!("{path}: {e}")))?;
            crate::api::apply_import(db.as_ref(), doc).await?
        } else {
            // A JS seed runs as a superuser: it is inventing fixtures, which
            // is exactly the work rules exist to prevent an ordinary caller
            // from doing.
            functions::invoke(
                db.clone(),
                source,
                functions::Invocation {
                    params: None,
                    path: None,
                    ip: None,
                    app_root: None,
                    http: None,
                    headers: None,
                    name: path.clone(),
                    method: "POST".into(),
                    query: Value::Null,
                    body: json!({ "project": project }),
                    auth: Auth::superuser(),
                    project: project.to_string(),
                    mail: None,
                },
            )
            .await?
            .body
        };

        applied.push(Applied {
            file: path,
            outcome,
        });
    }

    Ok(Report {
        channel: channel.to_string(),
        project: project.to_string(),
        applied,
    })
}
