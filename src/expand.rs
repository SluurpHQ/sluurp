//! `expand=pupil,pupil.class`: a record's related records, embedded under
//! `expand` beside the ids that name them, so a list of grades comes with
//! each grade's pupil — and that pupil's class — in one request.
//!
//! One query per relation, never one per row: the ids a field holds across
//! every row are asked for together. And each through the related
//! collection's own list rule, as if the caller had listed it: a record they
//! could not read on its own is not handed to them inside another. A related
//! record the rule hides, or that is gone, is simply absent from `expand`;
//! the id is still there.
//!
//! The other way too: `comments_via_post` embeds, as a list, the comments
//! whose `post` is the row. Which of them, in what order and how many is
//! said with the object form, JSON in place of the paths:
//!
//! ```text
//! {"author": true, "comments_via_post": {"sort": "-created_at", "limit": 3, "filter": "hidden = false", "expand": "author"}}
//! ```
//!
//! Each row's are asked for on their own, so a limit is each row's: the
//! three newest comments of every post, not three in all.
//!
//! Which fields come back: `fields=name,expand.org.name` (PocketBase's
//! form; `*` for all at a level), or `"fields": "name"` on a relation in the
//! object form. Picked after the records are read, so a rule or a filter
//! still sees every field.

use crate::auth::Auth;
use crate::error::{Error, Result};
use crate::storage::{ListQuery, Record, Storage};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};

/// How far `a.b.c.d` may go: deep enough for any real screen, short of a
/// request that walks the whole graph.
const DEEPEST: usize = 4;
/// Ids asked for in one query.
const CHUNK: usize = 200;
/// Records a relation the other way embeds per row, when no limit is given; and the most it may.
const BACK_DEFAULT: usize = 100;
const BACK_MOST: usize = 1000;

/// The paths as a tree: `pupil,pupil.class,teacher` → `pupil: {class}, teacher`;
/// and, for a relation the other way, which of its records, in what order, how many.
#[derive(Default, Debug)]
struct Tree {
    below: BTreeMap<String, Tree>,
    filter: Option<String>,
    sort: Option<String>,
    limit: Option<usize>,
    /// The related record's fields to keep, from the object form.
    fields: Option<Vec<String>>,
}

fn valid(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn tree(paths: &str) -> Result<Tree> {
    let paths = paths.trim();
    if paths.starts_with('{') {
        let value: Value = serde_json::from_str(paths)
            .map_err(|e| Error::bad(format!("expand: not a paths list or JSON object: {e}")))?;
        return tree_of(&value, 1);
    }
    let mut root = Tree::default();
    for path in paths.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let parts: Vec<&str> = path.split('.').collect();
        if parts.len() > DEEPEST {
            return Err(Error::bad(format!(
                "expand goes at most {DEEPEST} relations deep: {path:?}"
            )));
        }
        let mut at = &mut root;
        for part in parts {
            if !valid(part) {
                return Err(Error::bad(format!(
                    "expand: {path:?} is not a path of relation fields"
                )));
            }
            at = at.below.entry(part.to_string()).or_default();
        }
    }
    Ok(root)
}

/// The object form: `{"author": true, "comments_via_post": {"sort": …, "limit": …, "filter": …, "expand": …}}`.
fn tree_of(value: &Value, depth: usize) -> Result<Tree> {
    let Value::Object(map) = value else {
        return Err(Error::bad("expand: an object of relation names"));
    };
    if depth > DEEPEST {
        return Err(Error::bad(format!("expand goes at most {DEEPEST} relations deep")));
    }
    let mut root = Tree::default();
    for (name, options) in map {
        if !valid(name) {
            return Err(Error::bad(format!("expand: {name:?} is not a relation field")));
        }
        let mut node = Tree::default();
        match options {
            Value::Bool(false) => continue,
            Value::Bool(true) | Value::Null => {}
            Value::Object(o) => {
                let text = |key: &str| {
                    o.get(key)
                        .and_then(Value::as_str)
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                };
                node.filter = text("filter");
                node.sort = text("sort");
                node.limit = o.get("limit").and_then(Value::as_u64).map(|n| n as usize);
                node.fields = text("fields").map(|f| f.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect());
                node.below = match o.get("expand") {
                    Some(Value::String(paths)) => tree(paths)?.below,
                    Some(inner @ Value::Object(_)) => tree_of(inner, depth + 1)?.below,
                    _ => BTreeMap::new(),
                };
            }
            _ => return Err(Error::bad(format!("expand: {name:?} takes true or an object of options"))),
        }
        root.below.insert(name.clone(), node);
    }
    Ok(root)
}

/// `comments_via_post`: the collection (`comments`) and its field (`post`) pointing back.
fn back(name: &str) -> Option<(&str, &str)> {
    name.split_once("_via_").filter(|(c, f)| !c.is_empty() && !f.is_empty())
}

/// Where a relation named `field` of `collection` goes: its collection, and
/// for one the other way, the field there that points back.
async fn step(db: &dyn Storage, collection: &str, field: &str) -> Result<(String, Option<String>)> {
    if let Some((target, via)) = back(field) {
        let there = db.get_collection(target).await.map_err(|_| {
            Error::bad(format!("expand: {field:?}: there is no collection {target:?}"))
        })?;
        if !there.relations().into_iter().any(|(f, t)| f.name == via && t == collection) {
            return Err(Error::bad(format!(
                "expand: {field:?}: {target}.{via} is not a relation to {collection}"
            )));
        }
        return Ok((target.to_string(), Some(via.to_string())));
    }
    let coll = db.get_collection(collection).await?;
    let target = coll
        .relations()
        .into_iter()
        .find(|(f, _)| f.name == field)
        .map(|(_, t)| t.to_string())
        .ok_or_else(|| Error::bad(format!("expand: {field:?} is not a relation of {collection}")))?;
    Ok((target, None))
}

/// Embed what `paths` names into `rows`, records of `collection`.
pub async fn expand(
    db: &dyn Storage,
    collection: &str,
    rows: &mut [Record],
    paths: &str,
    auth: &Auth,
) -> Result<()> {
    let t = tree(paths)?;
    if t.below.is_empty() || rows.is_empty() {
        return Ok(());
    }
    walk(db, collection, rows, &t, auth).await?;
    let mut spec = vec!["*".to_string(), "expand.*".to_string()];
    picks_of(&t, "expand", &mut spec);
    if spec.len() > 2 {
        let spec = spec.join(",");
        for row in rows.iter_mut() {
            pick_record(row, &spec)?;
        }
    }
    Ok(())
}

/// The object form's `fields`, as `fields=` paths: a relation that names
/// none keeps all of its own and only narrows those below it.
fn picks_of(t: &Tree, at: &str, out: &mut Vec<String>) {
    for (name, node) in &t.below {
        let here = format!("{at}.{name}");
        match &node.fields {
            Some(fields) => out.extend(fields.iter().map(|f| format!("{here}.{f}"))),
            None if node.below.values().any(has_fields) => out.push(format!("{here}.*")),
            None => continue,
        }
        if !node.below.is_empty() {
            out.push(format!("{here}.expand.*"));
            picks_of(node, &format!("{here}.expand"), out);
        }
    }
}

fn has_fields(t: &Tree) -> bool {
    t.fields.is_some() || t.below.values().any(has_fields)
}

/// Which keys to keep at one level: all of them (`*`), or the ones named;
/// a key with more below it is narrowed further.
#[derive(Default, Debug)]
struct Pick {
    all: bool,
    keys: BTreeMap<String, Option<Pick>>,
}

fn pick_tree(spec: &str) -> Result<Pick> {
    let mut root = Pick::default();
    for path in spec.split(',').map(str::trim).filter(|p| !p.is_empty()) {
        let parts: Vec<&str> = path.split('.').collect();
        if parts.len() > 2 * DEEPEST + 1 {
            return Err(Error::bad(format!("fields: {path:?} goes too deep")));
        }
        let mut at = &mut root;
        for (i, part) in parts.iter().enumerate() {
            if *part == "*" {
                at.all = true;
                break;
            }
            if !valid(part) {
                return Err(Error::bad(format!("fields: {path:?} is not a list of field paths")));
            }
            let last = i + 1 == parts.len();
            let slot = at.keys.entry(part.to_string()).or_insert_with(|| Some(Pick::default()));
            if last {
                // The whole value, whatever else was said below it.
                *slot = None;
                break;
            }
            match slot {
                Some(next) => at = next,
                None => break,
            }
        }
    }
    Ok(root)
}

fn pick_value(value: &mut Value, pick: &Pick) {
    match value {
        Value::Array(items) => items.iter_mut().for_each(|v| pick_value(v, pick)),
        Value::Object(map) => {
            if !pick.all {
                map.retain(|k, _| pick.keys.contains_key(k));
            }
            for (k, below) in &pick.keys {
                if let (Some(below), Some(v)) = (below, map.get_mut(k)) {
                    pick_value(v, below);
                }
            }
        }
        _ => {}
    }
}

/// A record cut down to `fields` (`name,expand.org.name`).
pub fn pick_record(row: &mut Record, fields: &str) -> Result<()> {
    let pick = pick_tree(fields)?;
    let mut value = Value::Object(std::mem::take(row).into_iter().collect());
    pick_value(&mut value, &pick);
    if let Value::Object(map) = value {
        *row = map.into_iter().collect();
    }
    Ok(())
}

fn walk<'a>(
    db: &'a dyn Storage,
    collection: &'a str,
    rows: &'a mut [Record],
    tree: &'a Tree,
    auth: &'a Auth,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'a>> {
    Box::pin(async move {
        for (field, below) in &tree.below {
            let (target, via) = step(db, collection, field).await?;
            if let Some(via) = via {
                back_walk(db, &target, &via, field, rows, below, auth).await?;
                continue;
            }
            // Every id the field holds, once.
            let mut ids: Vec<String> = rows
                .iter()
                .filter_map(|r| {
                    r.get(field)
                        .and_then(Value::as_str)
                        .filter(|s| !s.is_empty())
                        .map(str::to_string)
                })
                .collect();
            ids.sort();
            ids.dedup();
            let mut found: Vec<Record> = Vec::new();
            for chunk in ids.chunks(CHUNK) {
                let query = ListQuery {
                    filter: Some(
                        chunk
                            .iter()
                            .map(|id| format!("id = {}", Value::String(id.clone())))
                            .collect::<Vec<_>>()
                            .join(" || "),
                    ),
                    per_page: ListQuery::MAX_PER_PAGE,
                    ..ListQuery::default()
                };
                found.extend(db.list_records(&target, &query, auth).await?.items);
            }
            // Theirs first, deepest first: the pupil's class, then the pupil into the grade.
            if !below.below.is_empty() {
                walk(db, &target, &mut found, below, auth).await?;
            }
            let by_id: HashMap<String, Record> = found
                .into_iter()
                .filter_map(|r| {
                    r.get("id")
                        .and_then(Value::as_str)
                        .map(str::to_string)
                        .map(|id| (id, r))
                })
                .collect();
            for row in rows.iter_mut() {
                let Some(id) = row.get(field).and_then(Value::as_str) else {
                    continue;
                };
                let Some(related) = by_id.get(id) else {
                    continue;
                };
                put(row, field, Value::Object(related.clone()));
            }
        }
        Ok(())
    })
}

/// `comments_via_post`: each row's comments, through their own list rule, a
/// list under `expand` (empty when none), in their order, at most their limit.
async fn back_walk(
    db: &dyn Storage,
    target: &str,
    via: &str,
    field: &str,
    rows: &mut [Record],
    below: &Tree,
    auth: &Auth,
) -> Result<()> {
    let limit = below.limit.unwrap_or(BACK_DEFAULT).clamp(1, BACK_MOST);
    let mut found: Vec<(usize, Record)> = Vec::new();
    for (at, row) in rows.iter().enumerate() {
        let Some(id) = row.get("id").and_then(Value::as_str) else {
            continue;
        };
        let mine = format!("{via} = {}", Value::String(id.to_string()));
        let filter = match &below.filter {
            Some(f) => format!("{mine} && ({f})"),
            None => mine,
        };
        let mut got = 0;
        for page in 1.. {
            let query = ListQuery {
                page,
                per_page: (limit - got).min(ListQuery::MAX_PER_PAGE as usize) as u32,
                filter: Some(filter.clone()),
                sort: below.sort.clone(),
                ..ListQuery::default()
            };
            let items = db.list_records(target, &query, auth).await?.items;
            let full = items.len() == query.per_page as usize;
            got += items.len();
            found.extend(items.into_iter().map(|r| (at, r)));
            if !full || got >= limit {
                break;
            }
        }
    }
    let (owners, mut related): (Vec<usize>, Vec<Record>) = found.into_iter().unzip();
    if !below.below.is_empty() {
        walk(db, target, &mut related, below, auth).await?;
    }
    let mut lists: Vec<Vec<Value>> = vec![Vec::new(); rows.len()];
    for (at, record) in owners.into_iter().zip(related) {
        lists[at].push(Value::Object(record));
    }
    for (row, list) in rows.iter_mut().zip(lists) {
        put(row, field, Value::Array(list));
    }
    Ok(())
}

/// `row.expand[field] = value`.
fn put(row: &mut Record, field: &str, value: Value) {
    match row
        .entry("expand")
        .or_insert_with(|| Value::Object(Default::default()))
    {
        Value::Object(e) => {
            e.insert(field.to_string(), value);
        }
        other => *other = serde_json::json!({ field: value }),
    }
}

/// The paths with each relation's collection named: for sync, which keeps
/// an expanded row current when a record it embeds changes.
#[derive(Debug, Default, Clone)]
pub struct Resolved(pub Vec<Step>);

/// One relation of `Resolved`: the field, the collection it goes to, and,
/// the other way, the field there pointing back.
#[derive(Debug, Clone)]
pub struct Step {
    pub field: String,
    pub target: String,
    pub via: Option<String>,
    pub below: Resolved,
}

/// `paths` for `collection`, each field's target collection found.
pub async fn resolve(db: &dyn Storage, collection: &str, paths: &str) -> Result<Resolved> {
    resolve_tree(db, collection, &tree(paths)?).await
}

fn resolve_tree<'a>(
    db: &'a dyn Storage,
    collection: &'a str,
    t: &'a Tree,
) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Resolved>> + Send + 'a>> {
    Box::pin(async move {
        let mut out = Vec::new();
        for (field, below) in &t.below {
            let (target, via) = step(db, collection, field).await?;
            let deeper = resolve_tree(db, &target, below).await?;
            out.push(Step { field: field.clone(), target, via, below: deeper });
        }
        Ok(Resolved(out))
    })
}

/// Every related record an expanded row shows, as (collection, id): what,
/// changed, means the row is to be sent again. A relation the other way
/// adds `(collection, "\u{1}field=row id")`: a record of that collection
/// whose field is this row, which may be a new one, in the list or now out of it.
pub fn depends_on(
    row: &Record,
    paths: &Resolved,
    out: &mut std::collections::HashSet<(String, String)>,
) {
    for step in &paths.0 {
        if let Some(via) = &step.via {
            if let Some(id) = row.get("id").and_then(Value::as_str) {
                out.insert((step.target.clone(), format!("\u{1}{via}={id}")));
            }
            if let Some(Value::Array(items)) = row.get("expand").and_then(|e| e.get(&step.field)) {
                for item in items {
                    let Value::Object(related) = item else { continue };
                    if let Some(id) = related.get("id").and_then(Value::as_str) {
                        out.insert((step.target.clone(), id.to_string()));
                    }
                    depends_on(related, &step.below, out);
                }
            }
            continue;
        }
        if let Some(id) = row
            .get(&step.field)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        {
            out.insert((step.target.clone(), id.to_string()));
        }
        if let Some(Value::Object(related)) = row.get("expand").and_then(|e| e.get(&step.field)) {
            depends_on(related, &step.below, out);
        }
    }
}

/// Whether a record, changed, is one a row depends on (see `depends_on`).
pub fn touches(deps: &std::collections::HashSet<(String, String)>, collection: &str, record: &Record) -> bool {
    let id = record.get("id").and_then(Value::as_str).unwrap_or_default();
    deps.iter().any(|(c, key)| {
        c == collection
            && (key == id
                || key
                    .strip_prefix('\u{1}')
                    .and_then(|l| l.split_once('='))
                    .is_some_and(|(field, value)| record.get(field).and_then(Value::as_str) == Some(value)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_become_a_tree_and_bad_ones_are_refused() {
        let t = tree("pupil, pupil.class ,teacher").unwrap();
        assert_eq!(t.below.keys().collect::<Vec<_>>(), ["pupil", "teacher"]);
        assert_eq!(t.below["pupil"].below.keys().collect::<Vec<_>>(), ["class"]);
        assert!(tree("a.b.c.d.e").is_err());
        assert!(tree("pupil.").is_err());
        assert!(tree("pupil;drop").is_err());
    }

    #[test]
    fn the_object_form_says_which_how_many_and_in_what_order() {
        let t = tree(r#"{"author": true, "comments_via_post": {"sort": "-created_at", "limit": 3, "filter": "hidden = false", "expand": "author"}}"#).unwrap();
        let c = &t.below["comments_via_post"];
        assert_eq!(c.sort.as_deref(), Some("-created_at"));
        assert_eq!(c.limit, Some(3));
        assert_eq!(c.filter.as_deref(), Some("hidden = false"));
        assert_eq!(c.below.keys().collect::<Vec<_>>(), ["author"]);
        assert!(t.below["author"].below.is_empty());
        assert!(tree(r#"{"a;b": true}"#).is_err());
        assert_eq!(back("comments_via_post"), Some(("comments", "post")));
        assert_eq!(back("author"), None);
    }

    #[test]
    fn fields_pick_at_any_depth() {
        let mut row: Record = serde_json::from_value(serde_json::json!({
            "id": "m1", "name": "Ana", "org": "o1",
            "expand": { "org": { "id": "o1", "name": "Acme", "about": "Robots", "expand": { "country": { "name": "Belgium", "code": "BE" } } },
                        "notes_via_member": [{ "text": "hi", "at": 1 }, { "text": "yo", "at": 2 }] }
        })).unwrap();
        pick_record(&mut row, "name,expand.org.name,expand.org.expand.country.code,expand.notes_via_member.text").unwrap();
        assert_eq!(serde_json::to_value(&row).unwrap(), serde_json::json!({
            "name": "Ana",
            "expand": { "org": { "name": "Acme", "expand": { "country": { "code": "BE" } } },
                        "notes_via_member": [{ "text": "hi" }, { "text": "yo" }] }
        }));
        assert!(pick_record(&mut row, "name;drop").is_err());

        // The object form: org's name only, everything else as it was.
        let t = tree(r#"{"org": {"fields": "name", "expand": "country"}}"#).unwrap();
        let mut spec = vec![];
        picks_of(&t, "expand", &mut spec);
        assert_eq!(spec, ["expand.org.name", "expand.org.expand.*"]);
    }
}
