//! How much a project may store, and how much it is storing.
//!
//! A byte budget is one of the few things an application genuinely cannot
//! enforce for itself. A rule cannot express it — a rule sees one row, and
//! this is a fact about every file in the project at once. A hook cannot
//! either: hooks run before the write and cannot see the bytes, which arrive
//! as a multipart body the server is already holding. So it belongs here,
//! checked on the one path where bytes land on disk.
//!
//! # The ledger
//!
//! Usage is read from a `_files` table rather than by walking the directory.
//! Walking costs one `stat` per file on every upload, which is fine for a
//! demo and useless for a project with fifty thousand of them. A row per
//! stored file makes the total one indexed sum, gives the same answer on
//! every node — the directory is shared, a per-process cache is not — and is
//! the same table a file browser needs.
//!
//! The ledger is a record of what is on disk, not a second source of truth
//! about it. Where the two disagree — a file removed by hand, a directory
//! restored from a backup — the disk is right and the ledger is stale. It
//! stays stale until something writes to that place again, which is a known
//! and deliberate limit: rebuilding it means walking the directory, and the
//! whole point of the ledger is not doing that on the upload path.
//!
//! # Per person
//!
//! A project's budget says how big it may grow; it does not say who fills
//! it, and one pupil's holiday videos can use a school's whole allowance.
//! So each person has an allowance too: the project's default, set by an
//! administrator, or one set for them. Every upload is checked against both
//! — the project's and its uploader's — and counted against the person who
//! made it: a file in a field, a picture that went out with a post, a page's
//! cover. A superuser's own uploads count only against the project.
//!
//! # What counts
//!
//! Files somebody uploaded. Not derived images: a resized avatar is the
//! server's decision, cached at its discretion and discardable at any moment,
//! and charging somebody for a thumbnail they did not ask for would make the
//! number impossible to reason about. A cache that grows without bound is a
//! separate problem with a separate answer.

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};

/// Where a project's budget is kept, in its own settings.
///
/// In the project rather than in the control plane so that it travels with
/// the data: a project copied to another server arrives with its budget, and
/// a project restored from a backup is not silently unlimited.
pub const SETTING: &str = "storage_quota";
/// Where the default allowance for each person is kept; unset, none.
pub const PERSON_SETTING: &str = "storage_quota.person";
/// Allowances for groups of people: `[{ "rule": "@request.auth.roles ~ \"staff\"", "quota": 5368709120 }]`,
/// in order, the first whose rule the uploader passes deciding.
pub const RULES_SETTING: &str = "storage_quota.rules";

/// An allowance for everybody a rule describes, in the rules' language
/// over the person (`@request.auth.roles ~ "staff"`, `@request.auth.org = "a1"`).
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct GroupAllowance {
    pub rule: String,
    pub quota: u64,
}

/// The group allowances, in order.
pub async fn group_allowances(db: &dyn crate::storage::Storage) -> Result<Vec<GroupAllowance>> {
    Ok(db
        .setting(RULES_SETTING)
        .await?
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or_default())
}

/// One stored file, as the ledger knows it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredFile {
    pub id: String,
    pub collection: String,
    pub record: String,
    pub field: String,
    pub name: String,
    pub bytes: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_type: Option<String>,
    pub created_at: String,
    /// Who uploaded it: whose allowance it counts against. Empty for a file
    /// from before files had owners, or put there by a superuser's key.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub owner: String,
    /// The SHA-256 of its bytes, in hex: an upload of the same bytes and type shares them.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sha256: String,
}

/// What a project is using, and what it is allowed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Usage {
    pub used: u64,
    /// `None` means no budget has been set, which means no limit.
    pub quota: Option<u64>,
}

impl Usage {
    /// Bytes still available, or `None` when there is no ceiling.
    pub fn remaining(&self) -> Option<u64> {
        self.quota.map(|q| q.saturating_sub(self.used))
    }

    /// Is there room for this much more?
    pub fn admits(&self, adding: u64) -> bool {
        match self.quota {
            None => true,
            Some(limit) => self.used.saturating_add(adding) <= limit,
        }
    }

    /// How full, 0.0 to 1.0. `None` without a ceiling, because a fraction of
    /// nothing is not a number anybody should be shown.
    pub fn fraction(&self) -> Option<f64> {
        match self.quota {
            None | Some(0) => None,
            Some(limit) => Some((self.used as f64 / limit as f64).min(1.0)),
        }
    }

    /// Why a write of this size is refused, in words for the person making
    /// it.
    ///
    /// Says what is left rather than what the limit is: somebody who has just
    /// been refused wants to know what would fit, and the limit alone makes
    /// them do the subtraction.
    pub fn refusal(&self, adding: u64) -> Option<Error> {
        if self.admits(adding) {
            return None;
        }
        let left = self.remaining().unwrap_or(0);
        Some(Error::bad(format!(
            "not enough storage left: {} needed, {} available",
            human(adding),
            human(left)
        )))
    }
}

/// What a person is allowed: theirs, if one was set; else the first group
/// allowance whose rule they pass; else the default.
pub async fn allowance(
    db: &dyn crate::storage::Storage,
    auth: &crate::auth::Auth,
) -> Result<Option<u64>> {
    let Some(person) = auth.id.as_deref() else {
        return default_allowance(db).await;
    };
    if let Some((_, bytes)) = db
        .person_quotas()
        .await?
        .into_iter()
        .find(|(p, _)| p == person)
    {
        return Ok(Some(bytes));
    }
    for group in group_allowances(db).await? {
        if db
            .check_rule(group.rule.clone(), auth.clone())
            .await
            .unwrap_or(false)
        {
            return Ok(Some(group.quota));
        }
    }
    default_allowance(db).await
}

/// The allowance of anybody not given their own.
pub async fn default_allowance(db: &dyn crate::storage::Storage) -> Result<Option<u64>> {
    // As with the project's: a value that will not parse is no limit rather
    // than a limit of nothing.
    Ok(db
        .setting(PERSON_SETTING)
        .await?
        .and_then(|v| v.parse::<u64>().ok()))
}

/// What the caller has uploaded and may, or `None` for a caller who is not
/// a person: a superuser's key, or nobody.
pub async fn mine(ctx: &crate::api::Ctx) -> Result<Option<Usage>> {
    let Some(person) = ctx.auth.id.as_deref().filter(|_| !ctx.auth.superuser) else {
        return Ok(None);
    };
    Ok(Some(Usage {
        used: ctx.db.bytes_of(person).await?,
        quota: allowance(ctx.db.as_ref(), &ctx.auth).await?,
    }))
}

/// May the caller store this many more bytes, where `replacing` of theirs
/// are about to go? The project's budget first, then their own; either one
/// refuses in words that say what would still fit.
pub async fn check(ctx: &crate::api::Ctx, adding: u64, replacing: u64) -> Result<()> {
    let project = Usage {
        used: ctx.db.files_total().await?,
        quota: ctx.db.storage_quota().await?,
    };
    let project = Usage {
        used: project.used.saturating_sub(replacing),
        ..project
    };
    if let Some(refusal) = project.refusal(adding) {
        return Err(refusal);
    }
    if let Some(own) = mine(ctx).await? {
        let own = Usage {
            used: own.used.saturating_sub(replacing),
            ..own
        };
        if !own.admits(adding) {
            return Err(Error::bad(format!(
                "not enough of your storage left: {} needed, {} available",
                human(adding),
                human(own.remaining().unwrap_or(0))
            )));
        }
    }
    Ok(())
}

/// A byte count as somebody would say it.
///
/// Binary units, because this is storage and the numbers it is compared
/// against — a 32 MiB upload ceiling, a 250 MB allowance typed by an
/// administrator — are written that way too.
pub fn human(bytes: u64) -> String {
    const UNITS: [(&str, u64); 4] = [
        ("GB", 1024 * 1024 * 1024),
        ("MB", 1024 * 1024),
        ("KB", 1024),
        ("B", 1),
    ];
    for (unit, size) in UNITS {
        if bytes >= size {
            let value = bytes as f64 / size as f64;
            // One decimal below ten, none above: "1.5 MB" is useful, "247.3
            // MB" is three digits of noise.
            return if value < 10.0 && size > 1 {
                format!("{value:.1} {unit}")
            } else {
                format!("{} {unit}", value.round() as u64)
            };
        }
    }
    "0 B".to_string()
}

/// Read a budget written by an administrator.
///
/// Accepts a plain number of bytes or a number with a unit, because the
/// alternative is an administrator typing 262144000 and getting it wrong.
/// An empty value means no limit, which is how a limit is removed.
pub fn parse(raw: &str) -> Result<Option<u64>> {
    let text = raw.trim();
    if text.is_empty()
        || text.eq_ignore_ascii_case("none")
        || text.eq_ignore_ascii_case("unlimited")
    {
        return Ok(None);
    }

    let digits: String = text
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .collect();
    let unit = text[digits.len()..].trim().to_ascii_uppercase();
    let value: f64 = digits
        .parse()
        .map_err(|_| Error::bad(format!("{text:?} is not a size")))?;

    let scale: u64 = match unit.as_str() {
        "" | "B" => 1,
        "K" | "KB" | "KIB" => 1024,
        "M" | "MB" | "MIB" => 1024 * 1024,
        "G" | "GB" | "GIB" => 1024 * 1024 * 1024,
        "T" | "TB" | "TIB" => 1024_u64.pow(4),
        other => return Err(Error::bad(format!("unknown size unit {other:?}"))),
    };

    if value < 0.0 {
        return Err(Error::bad("a storage allowance cannot be negative"));
    }
    Ok(Some((value * scale as f64) as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn usage(used: u64, quota: Option<u64>) -> Usage {
        Usage { used, quota }
    }

    #[test]
    fn no_budget_means_no_limit() {
        let free = usage(9_000_000_000, None);
        assert!(free.admits(1_000_000));
        assert_eq!(free.remaining(), None);
        // Not "100% full" and not "0% full": a fraction of nothing is not a
        // number to show anybody.
        assert_eq!(free.fraction(), None);
        assert!(free.refusal(1_000_000).is_none());
    }

    #[test]
    fn a_write_that_exactly_fills_it_is_allowed() {
        let nearly = usage(900, Some(1000));
        assert!(nearly.admits(100));
        assert!(!nearly.admits(101));
        assert_eq!(nearly.remaining(), Some(100));
    }

    #[test]
    fn being_over_the_limit_already_does_not_wrap_around() {
        // Lowering an allowance below what is stored is an ordinary thing for
        // an administrator to do, and `used - quota` underflows if nobody
        // thought about it.
        let over = usage(2000, Some(1000));
        assert_eq!(over.remaining(), Some(0));
        assert!(!over.admits(1));
        assert_eq!(over.fraction(), Some(1.0));
    }

    #[test]
    fn a_refusal_says_what_would_fit() {
        let full = usage(900, Some(1000));
        let message = full.refusal(5000).expect("should refuse").to_string();
        // The limit alone makes the reader do the subtraction.
        assert!(message.contains("100 B"), "{message}");
        assert!(message.contains("4.9 KB"), "{message}");
    }

    #[test]
    fn sizes_read_the_way_people_write_them() {
        assert_eq!(human(0), "0 B");
        assert_eq!(human(512), "512 B");
        assert_eq!(human(1536), "1.5 KB");
        assert_eq!(human(250 * 1024 * 1024), "250 MB");
        // One decimal below ten, none above.
        assert_eq!(human(1024 * 1024 * 1024 * 3 / 2), "1.5 GB");
    }

    #[test]
    fn an_allowance_may_be_typed_with_a_unit() {
        assert_eq!(parse("250MB").unwrap(), Some(250 * 1024 * 1024));
        assert_eq!(parse(" 2 gb ").unwrap(), Some(2 * 1024 * 1024 * 1024));
        assert_eq!(parse("1048576").unwrap(), Some(1048576));
        assert_eq!(parse("1.5 MB").unwrap(), Some(1024 * 1024 * 3 / 2));
    }

    #[test]
    fn an_empty_allowance_removes_the_limit() {
        assert_eq!(parse("").unwrap(), None);
        assert_eq!(parse("  ").unwrap(), None);
        assert_eq!(parse("unlimited").unwrap(), None);
    }

    #[test]
    fn nonsense_is_refused_rather_than_guessed_at() {
        assert!(parse("lots").is_err());
        assert!(parse("10 parsecs").is_err());
    }
}
