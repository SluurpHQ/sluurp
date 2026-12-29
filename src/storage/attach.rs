//! Another SQLite database, used where it is: `sluurp serve --attach
//! shop=./shop.db`.
//!
//! Each of its tables is a collection — `products` in `shop` is
//! `shop_products` — with the same rules, API, sync and admin UI as any
//! other, read and written in place. Nothing is added to that file:
//!
//! * it is `ATTACH`ed to each connection under its name, which is SQLite's
//!   nearest thing to a schema, so its tables and Sluurp's cannot clash;
//! * the collection is a temporary view over the table, with temporary
//!   `INSTEAD OF` triggers that write through to it — made on each
//!   connection as it opens, and gone with it;
//! * a table with no text `id` of its own has its rows' ids kept in
//!   Sluurp's file (`__attached_ids`), beside its rowid; rows written by
//!   something else show their rowid as their id.
//!
//! What Sluurp does not see written it cannot keep: history, search and
//! the recycle bin are for what goes through it.

use crate::error::{Error, Result};
use rusqlite::Connection;
use std::path::PathBuf;
use std::sync::OnceLock;

/// What `--attach` said, set once before any project opens.
static ATTACHED: OnceLock<Vec<(String, PathBuf)>> = OnceLock::new();

/// Attach these databases, as `name` → file, to every project opened from
/// now on.
pub fn set(attached: Vec<(String, PathBuf)>) -> Result<()> {
    for (name, path) in &attached {
        if !valid(name) {
            return Err(Error::bad(format!(
                "{name:?} is not a name to attach under: lowercase letters, digits and _"
            )));
        }
        if !path.is_file() {
            return Err(Error::bad(format!("{} is not a file", path.display())));
        }
    }
    ATTACHED
        .set(attached)
        .map_err(|_| Error::bad("databases are attached once, before the server starts"))
}

fn attached() -> &'static [(String, PathBuf)] {
    ATTACHED.get().map(|v| v.as_slice()).unwrap_or(&[])
}

fn valid(name: &str) -> bool {
    name.chars().next().is_some_and(|c| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

fn quoted(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// One attached table, as a collection sees it.
struct Table {
    /// `shop.products`, as `__attached_ids` names it.
    source: String,
    schema: String,
    table: String,
    collection: String,
    /// Its own text `id`, or else its rowid (with ids kept beside it).
    own_id: bool,
    has_created: bool,
    has_updated: bool,
    /// The columns shown as fields: the field's name, the column's, the type.
    fields: Vec<(String, String, &'static str)>,
}

/// A name as a collection or field has it: `ProductName` is `product_name`,
/// `Order Details` is `order_details`.
fn snake(name: &str) -> String {
    let mut out = String::new();
    let mut prev_lower = false;
    for c in name.chars() {
        if c.is_ascii_uppercase() {
            if prev_lower {
                out.push('_');
            }
            out.push(c.to_ascii_lowercase());
            prev_lower = false;
        } else if c.is_ascii_alphanumeric() {
            out.push(c);
            prev_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        } else {
            if !out.ends_with('_') {
                out.push('_');
            }
            prev_lower = false;
        }
    }
    out.trim_matches('_').to_string()
}

fn field_type(declared: &str) -> &'static str {
    let t = declared.to_ascii_uppercase();
    if t.contains("BOOL") {
        "bool"
    } else if t.contains("INT")
        || ["REAL", "FLOA", "DOUB", "NUM", "DEC"]
            .iter()
            .any(|k| t.contains(k))
    {
        "number"
    } else {
        "text"
    }
}

fn tables(conn: &Connection, schema: &str) -> rusqlite::Result<Vec<Table>> {
    let names: Vec<(String, String)> = conn
        .prepare(&format!("SELECT name, COALESCE(sql, '') FROM {}.sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%' ORDER BY name", quoted(schema)))?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let mut out = Vec::new();
    for (table, sql) in names {
        let collection = format!("{schema}_{}", snake(&table));
        if !valid(&collection) {
            tracing::warn!(
                schema,
                table,
                "not attached: its name is not a collection's"
            );
            continue;
        }
        let columns: Vec<(String, String, i64)> = conn
            .prepare(&format!(
                "SELECT name, type, pk FROM pragma_table_info({}, {})",
                sql_text(&table),
                sql_text(schema)
            ))?
            .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let id = columns.iter().find(|c| c.0 == "id");
        let rowid_alias = id.is_some_and(|c| c.2 == 1 && c.1.eq_ignore_ascii_case("INTEGER"));
        let own_id = id.is_some() && !rowid_alias;
        if !own_id && sql.to_ascii_uppercase().contains("WITHOUT ROWID") {
            tracing::warn!(
                schema,
                table,
                "not attached: no rowid and no text id to know its rows by"
            );
            continue;
        }
        out.push(Table {
            source: format!("{schema}.{table}"),
            schema: schema.to_string(),
            has_created: columns.iter().any(|c| c.0 == "created_at"),
            has_updated: columns.iter().any(|c| c.0 == "updated_at"),
            fields: columns
                .iter()
                .filter(|c| !["id", "created_at", "updated_at"].contains(&c.0.as_str()))
                .filter_map(|c| {
                    let name = snake(&c.0);
                    if valid(&name) && !["id", "created_at", "updated_at"].contains(&name.as_str()) {
                        Some((name, c.0.clone(), field_type(&c.1)))
                    } else {
                        tracing::warn!(
                            schema,
                            table,
                            column = c.0,
                            "column not shown: no field name for it"
                        );
                        None
                    }
                })
                .collect(),
            table,
            collection,
            own_id,
        });
    }
    Ok(out)
}

fn sql_text(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

const IDS: &str = "CREATE TABLE IF NOT EXISTS main.__attached_ids (src TEXT NOT NULL, row INTEGER NOT NULL, id TEXT NOT NULL, PRIMARY KEY (src, row));
     CREATE UNIQUE INDEX IF NOT EXISTS main.__attached_ids_id ON __attached_ids (src, id);";

/// Before a project's pool opens: the table of ids, in its own file.
pub fn prepare(path: &std::path::Path) -> Result<()> {
    if attached().is_empty() {
        return Ok(());
    }
    Connection::open(path)?.execute_batch(IDS)?;
    Ok(())
}

/// On each connection as it opens: the files attached, and each table's
/// view and triggers made.
pub fn on_connect(conn: &Connection) -> rusqlite::Result<()> {
    if attached().is_empty() {
        return Ok(());
    }
    // Made once, before the pool opens (see `prepare`); asked about here
    // rather than created, since a write would wait on whichever connection
    // is migrating. An in-memory database has no before, and one connection.
    let there: bool = conn.query_row(
        "SELECT count(*) FROM main.sqlite_master WHERE name = '__attached_ids'",
        [],
        |r| r.get::<_, i64>(0),
    )? > 0;
    if !there {
        conn.execute_batch(IDS)?;
    }
    for (name, path) in attached() {
        conn.execute(
            "ATTACH DATABASE ?1 AS ?2",
            rusqlite::params![path.to_string_lossy(), name],
        )?;
        for t in tables(conn, name)? {
            conn.execute_batch(&view_sql(&t))?;
        }
    }
    Ok(())
}

fn view_sql(t: &Table) -> String {
    let view = quoted(&crate::schema::table_name_for(&t.collection));
    let real = format!("{}.{}", quoted(&t.schema), quoted(&t.table));
    let src = sql_text(&t.source);
    // The table's own columns, and the fields they are shown as.
    let cols: Vec<String> = t.fields.iter().map(|f| quoted(&f.1)).collect();
    let names: Vec<String> = t.fields.iter().map(|f| quoted(&f.0)).collect();
    let id = if t.own_id {
        "CAST(t.\"id\" AS TEXT)".to_string()
    } else {
        "COALESCE(m.id, CAST(t.rowid AS TEXT))".to_string()
    };
    let join = if t.own_id {
        String::new()
    } else {
        format!(" LEFT JOIN main.__attached_ids m ON m.src = {src} AND m.row = t.rowid")
    };
    let created = if t.has_created { "t.\"created_at\"" } else { "''" };
    let updated = if t.has_updated { "t.\"updated_at\"" } else { "''" };
    let shown: String = cols
        .iter()
        .zip(&names)
        .map(|(c, n)| format!(", t.{c} AS {n}"))
        .collect();
    let key = if t.own_id {
        "\"id\" = OLD.id".to_string()
    } else {
        format!(
            "rowid = COALESCE((SELECT row FROM main.__attached_ids WHERE src = {src} AND id = OLD.id), CAST(OLD.id AS INTEGER))"
        )
    };

    // What an insert writes: the fields, and the system columns the table has.
    let mut into = cols.clone();
    let mut values: Vec<String> = names.iter().map(|n| format!("NEW.{n}")).collect();
    for (has, col) in [
        (t.own_id, "id"),
        (t.has_created, "created_at"),
        (t.has_updated, "updated_at"),
    ] {
        if has {
            into.push(quoted(col));
            values.push(format!("NEW.{}", quoted(col)));
        }
    }
    let remember = if t.own_id {
        String::new()
    } else {
        format!(
            "INSERT INTO main.__attached_ids (src, row, id) VALUES ({src}, last_insert_rowid(), NEW.id);"
        )
    };
    let mut sets: Vec<String> = cols
        .iter()
        .zip(&names)
        .map(|(c, n)| format!("{c} = NEW.{n}"))
        .collect();
    if t.has_updated {
        sets.push("\"updated_at\" = NEW.\"updated_at\"".into());
    }
    let sets = if sets.is_empty() {
        "rowid = rowid".to_string()
    } else {
        sets.join(", ")
    };
    let forget = if t.own_id {
        String::new()
    } else {
        format!("DELETE FROM main.__attached_ids WHERE src = {src} AND id = OLD.id;")
    };
    let name = |kind: &str| quoted(&format!("{kind}_{}", t.collection));
    format!(
        "CREATE TEMP VIEW IF NOT EXISTS {view} AS SELECT {id} AS id, {created} AS created_at, {updated} AS updated_at, '' AS created_by, '' AS updated_by{shown} FROM {real} t{join};
         CREATE TEMP TRIGGER IF NOT EXISTS {ins} INSTEAD OF INSERT ON {view} BEGIN
           INSERT INTO {real} ({into}) VALUES ({values}); {remember}
         END;
         CREATE TEMP TRIGGER IF NOT EXISTS {upd} INSTEAD OF UPDATE ON {view} BEGIN
           UPDATE {real} SET {sets} WHERE {key};
         END;
         CREATE TEMP TRIGGER IF NOT EXISTS {del} INSTEAD OF DELETE ON {view} BEGIN
           DELETE FROM {real} WHERE {key}; {forget}
         END;",
        ins = name("attached_insert"),
        upd = name("attached_update"),
        del = name("attached_delete"),
        into = into.join(", "),
        values = values.join(", "),
    )
}

/// After the migrations: each attached table registered as a collection,
/// if it is not one already. Its rules start empty — superusers only —
/// so attaching a file shows nothing until somebody says who may see it.
pub fn register(conn: &Connection, sys: &crate::sys::Sys) -> Result<()> {
    for (name, _) in attached() {
        for t in tables(conn, name)? {
            let schema: Vec<serde_json::Value> = t
                .fields
                .iter()
                // Not searched: the collection is a view over the file, and a full-text index needs triggers on a table.
                .map(|(n, _, ty)| serde_json::json!({ "name": n, "type": ty, "searchable": false }))
                .collect();
            let now = sys.clock.now();
            let added = conn.execute(
                "INSERT OR IGNORE INTO __collections (id, name, schema, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)",
                rusqlite::params![sys.ids.new_id(), t.collection, serde_json::to_string(&schema).unwrap_or_else(|_| "[]".into()), now],
            )?;
            if added > 0 {
                tracing::info!(collection = t.collection, from = t.source, "attached");
            }
        }
    }
    Ok(())
}
