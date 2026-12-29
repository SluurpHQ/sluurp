//! `FOR SYSTEM_TIME AS OF` in the SQL console: SQL:2011's syntax for a
//! system-versioned table, which SQL Server, MariaDB and Db2 speak and SQLite
//! does not.
//!
//! ```sql
//! SELECT student, value FROM grades FOR SYSTEM_TIME AS OF '2026-06-30'
//!  WHERE subject = 'Mathematics'
//! ```
//!
//! Each `<table> FOR SYSTEM_TIME AS OF '<date or time>'` is rewritten, before
//! SQLite sees it, into a subquery over the change log (`__changes`) that
//! rebuilds the table's rows as they stood — each record's last logged row
//! by then, not one deleted by then — under the table's own name, so the rest
//! of the query reads as if nothing had happened. A plain SELECT, so the
//! console stays read-only; and the live tables are untouched, so plain SQL
//! still reads the latest data. For a collection that keeps its history.

use crate::error::{Error, Result};
use crate::schema::Collection;
use std::sync::LazyLock;

static AS_OF: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(
        r#"(?i)("[A-Za-z_][\w]*"|\b[A-Za-z_][\w]*)\s+FOR\s+SYSTEM_TIME\s+AS\s+OF\s+'([^']+)'"#,
    )
    .expect("a fixed pattern")
});

/// `sql` with every `FOR SYSTEM_TIME AS OF` made into what SQLite reads.
pub fn rewrite(sql: &str, collections: &[Collection]) -> Result<String> {
    let mut failure = None;
    let out = AS_OF.replace_all(sql, |c: &regex::Captures| {
        let table = c[1].trim_matches('"').to_string();
        let at = &c[2];
        match subquery(&table, at, collections) {
            Ok(s) => s,
            Err(e) => {
                failure.get_or_insert(e);
                c[0].to_string()
            }
        }
    });
    match failure {
        Some(e) => Err(e),
        None => Ok(out.into_owned()),
    }
}

fn subquery(table: &str, at: &str, collections: &[Collection]) -> Result<String> {
    let coll = collections
        .iter()
        .find(|c| c.table_name() == table || c.name == table)
        .ok_or_else(|| Error::bad(format!("{table}: no collection is kept in it")))?;
    if !coll.history {
        return Err(Error::bad(format!(
            "{}: it does not keep its history, so it has no past to ask for",
            coll.name
        )));
    }
    let ms = super::sqlite::millis_of(at).ok_or_else(|| {
        Error::bad(format!(
            "AS OF '{at}': not a date (2026-06-30) or a time (2026-06-30T17:00:00Z)"
        ))
    })?;
    let mut columns = vec![
        "id".to_string(),
        "created_at".to_string(),
        "updated_at".to_string(),
    ];
    columns.extend(coll.schema.iter().map(|f| f.name.clone()));
    let picked = columns
        .iter()
        .map(|c| format!("json_extract(row, '$.\"{c}\"') AS \"{c}\""))
        .collect::<Vec<_>>()
        .join(", ");
    let name = coll.name.replace('\'', "''");
    Ok(format!(
        "(SELECT {picked} FROM __changes WHERE seq IN \
         (SELECT MAX(seq) FROM __changes WHERE collection = '{name}' AND at_ms <= {ms} GROUP BY record) \
         AND row IS NOT NULL) AS \"{}\"",
        coll.table_name()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grades(history: bool) -> Collection {
        serde_json::from_value(serde_json::json!({
            "id": "g", "name": "grades", "schema": [{ "name": "value", "type": "number" }],
            "history": history, "created_at": "", "updated_at": ""
        }))
        .unwrap()
    }

    #[test]
    fn a_table_as_of_a_date_becomes_its_rows_then() {
        let sql = "SELECT value FROM grades FOR SYSTEM_TIME AS OF '2026-06-30' WHERE value > 5";
        let out = rewrite(sql, &[grades(true)]).unwrap();
        assert!(
            out.starts_with("SELECT value FROM (SELECT json_extract(row, '$.\"id\"') AS \"id\""),
            "{out}"
        );
        assert!(
            out.contains("collection = 'grades' AND at_ms <= 1782777600000"),
            "{out}"
        );
        assert!(out.ends_with(") AS \"grades\" WHERE value > 5"), "{out}");
        // Nothing to rewrite: as written.
        assert_eq!(rewrite("SELECT 1", &[]).unwrap(), "SELECT 1");
    }

    #[test]
    fn what_has_no_past_says_so() {
        assert!(
            rewrite(
                "SELECT * FROM grades FOR SYSTEM_TIME AS OF '2026-06-30'",
                &[grades(false)]
            )
            .is_err()
        );
        assert!(
            rewrite(
                "SELECT * FROM nothing FOR SYSTEM_TIME AS OF '2026-06-30'",
                &[]
            )
            .is_err()
        );
        assert!(
            rewrite(
                "SELECT * FROM grades FOR SYSTEM_TIME AS OF 'soon'",
                &[grades(true)]
            )
            .is_err()
        );
    }
}
