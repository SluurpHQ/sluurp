//! Bringing a live database up to a schema file: `sluurp schema plan` and
//! `sluurp schema apply`.
//!
//! An import creates what is missing and skips what is there, so a project
//! that already has a `drafts` collection never learns that a release gave
//! drafts a `binned` field — the app asks for the field and the database has
//! never heard of it. This compares the file with the database and says,
//! collection by collection, what would change; then applies what is safe.
//!
//! # What is safe
//!
//! - A collection that is not there: created.
//! - A field that is not there: added. Its rows have it empty.
//! - A field whose details changed — a choice's values, a relation's filter,
//!   whether it is required: changed. The column is the same column.
//! - Rules and indexes: set as the file says. Plan shows them first, because
//!   a rule is who may read what.
//!
//! # What is not
//!
//! - A field in the database that the file no longer has. Dropping it
//!   drops what every row holds in it, so it is kept unless `--drop` is
//!   given, and plan says so either way.
//! - A field whose type changed. The storage refuses it rather than guess
//!   what a text field's values mean as numbers; plan shows it, and apply
//!   stops before touching anything.
//!
//! Collections the database has and the file does not — the tables pages
//! make, a collection made in the dashboard — are left alone and listed.

use crate::error::{Error, Result};
use crate::schema::{CollectionPatch, Field, NewCollection};
use crate::storage::Storage;
use serde_json::{Value, json};

/// What would change for one collection.
#[derive(Debug, Default)]
pub struct Change {
    pub collection: String,
    pub create: bool,
    pub added: Vec<String>,
    pub changed: Vec<String>,
    /// In the database, not in the file: dropped only with `--drop`.
    pub only_here: Vec<String>,
    /// Same name, different type: not something apply does.
    pub retyped: Vec<String>,
    pub rules: bool,
    pub indexes: bool,
}

impl Change {
    fn is_empty(&self) -> bool {
        !self.create
            && self.added.is_empty()
            && self.changed.is_empty()
            && self.only_here.is_empty()
            && self.retyped.is_empty()
            && !self.rules
            && !self.indexes
    }
}

#[derive(Debug, Default)]
pub struct Plan {
    pub changes: Vec<Change>,
    /// In the database, not in the file, and not touched.
    pub untouched: Vec<String>,
}

fn same(a: &Field, b: &Field) -> bool {
    serde_json::to_value(a).ok() == serde_json::to_value(b).ok()
}

/// What differs between two versions of a field: `cascade_delete false → true`.
fn differences(have: &Field, want: &Field) -> String {
    let (Ok(Value::Object(a)), Ok(Value::Object(b))) =
        (serde_json::to_value(have), serde_json::to_value(want))
    else {
        return String::new();
    };
    let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
    keys.sort();
    keys.dedup();
    keys.into_iter()
        .filter(|k| a.get(*k) != b.get(*k))
        .map(|k| {
            let show =
                |v: Option<&Value>| v.map(|v| v.to_string()).unwrap_or_else(|| "unset".into());
            format!("{k} {} → {}", show(a.get(k)), show(b.get(k)))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// Compare a schema file's collections with what the database has.
pub async fn plan(db: &dyn Storage, wanted: &[NewCollection]) -> Result<Plan> {
    let mut out = Plan::default();
    for new in wanted {
        let mut change = Change {
            collection: new.name.clone(),
            ..Default::default()
        };
        match db.get_collection(&new.name).await {
            Err(Error::NotFound(_)) => change.create = true,
            Err(e) => return Err(e),
            Ok(have) => {
                for field in &new.schema {
                    match have.schema.iter().find(|f| f.name == field.name) {
                        None => change.added.push(field.name.clone()),
                        Some(existing) if existing.field_type != field.field_type => {
                            change.retyped.push(field.name.clone())
                        }
                        Some(existing) if !same(existing, field) => change.changed.push(format!(
                            "{}: {}",
                            field.name,
                            differences(existing, field)
                        )),
                        Some(_) => {}
                    }
                }
                for field in &have.schema {
                    if !new.schema.iter().any(|f| f.name == field.name) {
                        change.only_here.push(field.name.clone());
                    }
                }
                // The rules, the carried columns' rules, and whether history is kept.
                change.rules = serde_json::to_value(&have.rules).ok()
                    != serde_json::to_value(&new.rules).ok()
                    || serde_json::to_value(&have.carried).ok()
                        != serde_json::to_value(&new.carried).ok()
                    || have.history != new.history;
                change.indexes = serde_json::to_value(&have.indexes).ok()
                    != serde_json::to_value(&new.indexes).ok();
            }
        }
        if !change.is_empty() {
            out.changes.push(change);
        }
    }
    let named: Vec<&str> = wanted.iter().map(|c| c.name.as_str()).collect();
    out.untouched = db
        .list_collections()
        .await?
        .into_iter()
        .map(|c| c.name)
        .filter(|n| !n.starts_with('_') && !named.contains(&n.as_str()))
        .collect();
    Ok(out)
}

/// Apply a plan: everything safe, and dropped fields only when asked.
pub async fn apply(db: &dyn Storage, wanted: Vec<NewCollection>, drop: bool) -> Result<Plan> {
    let planned = plan(db, &wanted).await?;
    let retyped: Vec<String> = planned
        .changes
        .iter()
        .flat_map(|c| {
            c.retyped
                .iter()
                .map(move |f| format!("{}.{f}", c.collection))
        })
        .collect();
    if !retyped.is_empty() {
        return Err(Error::bad(format!(
            "these fields changed type, which is not done in place: {} — add a new field and move the values instead",
            retyped.join(", ")
        )));
    }
    for new in wanted {
        let Some(change) = planned.changes.iter().find(|c| c.collection == new.name) else {
            continue;
        };
        if change.create {
            // A plugin's own (`_forms`) is managed, as Sluurp's are.
            if crate::schema::is_managed(&new.name) { db.create_managed_collection(new).await?; } else { db.create_collection(new).await?; }
            continue;
        }
        // The file's fields, and — unless dropping — the database's own that
        // the file does not have, kept where they were.
        let have = db.get_collection(&new.name).await?;
        let mut schema = new.schema.clone();
        if !drop {
            for field in have
                .schema
                .iter()
                .filter(|f| change.only_here.contains(&f.name))
            {
                schema.push(field.clone());
            }
        }
        db.update_collection(
            &new.name,
            CollectionPatch {
                history: Some(new.history),
                schema: Some(schema),
                rules: Some(new.rules.clone()),
                carried: Some(new.carried.clone()),
                indexes: Some(new.indexes.clone()),
            },
        )
        .await?;
    }
    Ok(planned)
}

/// A plan as somebody reads it in a terminal.
pub fn describe(plan: &Plan, drop: bool) -> String {
    let mut out = String::new();
    if plan.changes.is_empty() {
        out.push_str("The database already matches the file.\n");
    }
    for c in &plan.changes {
        out.push_str(&format!("\n{}\n", c.collection));
        if c.create {
            out.push_str("  + created\n");
            continue;
        }
        for f in &c.added {
            out.push_str(&format!("  + {f}\n"));
        }
        for f in &c.changed {
            out.push_str(&format!("  ~ {f}\n"));
        }
        for f in &c.only_here {
            if drop {
                out.push_str(&format!(
                    "  - {f}   dropped, with what every row holds in it\n"
                ));
            } else {
                out.push_str(&format!(
                    "  ? {f}   not in the file; kept (--drop to remove it and its data)\n"
                ));
            }
        }
        for f in &c.retyped {
            out.push_str(&format!("  ! {f}   changed type; not done in place\n"));
        }
        if c.rules {
            out.push_str("  ~ rules\n");
        }
        if c.indexes {
            out.push_str("  ~ indexes\n");
        }
    }
    if !plan.untouched.is_empty() {
        out.push_str(&format!(
            "\nNot in the file, left as they are: {}\n",
            plan.untouched.join(", ")
        ));
    }
    out
}

/// The plan as JSON, for a script or the dashboard.
pub fn as_json(plan: &Plan) -> Value {
    json!({
        "changes": plan.changes.iter().map(|c| json!({
            "collection": c.collection,
            "create": c.create,
            "added": c.added,
            "changed": c.changed,
            "onlyHere": c.only_here,
            "retyped": c.retyped,
            "rules": c.rules,
            "indexes": c.indexes,
        })).collect::<Vec<_>>(),
        "untouched": plan.untouched,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage::sqlite::SqliteStore;

    fn doc(json: &str) -> Vec<NewCollection> {
        serde_json::from_str::<Value>(json)
            .ok()
            .and_then(|v| serde_json::from_value(v["collections"].clone()).ok())
            .unwrap()
    }

    #[tokio::test]
    async fn adds_what_is_new_and_keeps_what_is_only_in_the_database() {
        let db = SqliteStore::open_in_memory(crate::sys::Sys::production()).unwrap();
        db.migrate().await.unwrap();
        let first = doc(
            r#"{"collections":[{"name":"drafts","schema":[{"name":"subject","type":"text"},{"name":"old","type":"text"}]}]}"#,
        );
        apply(&db, first, false).await.unwrap();

        let next = doc(
            r#"{"collections":[{"name":"drafts","schema":[{"name":"subject","type":"text"},{"name":"binned","type":"date"}]},{"name":"notes","schema":[{"name":"body","type":"text"}]}]}"#,
        );
        let p = plan(&db, &next).await.unwrap();
        let drafts = p.changes.iter().find(|c| c.collection == "drafts").unwrap();
        assert_eq!(drafts.added, vec!["binned"]);
        assert_eq!(drafts.only_here, vec!["old"]);
        assert!(
            p.changes
                .iter()
                .any(|c| c.collection == "notes" && c.create)
        );

        apply(&db, next.clone(), false).await.unwrap();
        let have = db.get_collection("drafts").await.unwrap();
        let names: Vec<&str> = have.schema.iter().map(|f| f.name.as_str()).collect();
        assert!(
            names.contains(&"binned") && names.contains(&"old"),
            "{names:?}"
        );
        assert!(db.get_collection("notes").await.is_ok());

        // Asked to, it drops.
        apply(&db, next.clone(), true).await.unwrap();
        let have = db.get_collection("drafts").await.unwrap();
        assert!(!have.schema.iter().any(|f| f.name == "old"));
        assert!(plan(&db, &next).await.unwrap().changes.is_empty());
    }

    #[tokio::test]
    async fn a_changed_type_stops_the_apply() {
        let db = SqliteStore::open_in_memory(crate::sys::Sys::production()).unwrap();
        db.migrate().await.unwrap();
        apply(
            &db,
            doc(r#"{"collections":[{"name":"t","schema":[{"name":"n","type":"text"}]}]}"#),
            false,
        )
        .await
        .unwrap();
        let err = apply(
            &db,
            doc(r#"{"collections":[{"name":"t","schema":[{"name":"n","type":"number"}]}]}"#),
            false,
        )
        .await
        .unwrap_err();
        assert!(err.to_string().contains("changed type"), "{err}");
    }
}
