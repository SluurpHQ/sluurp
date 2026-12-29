//! Search by meaning: `GET /api/collections/{c}/records?near=<words>`.
//!
//! The rows the caller may list (their filter too) come back closest first,
//! each with its `_score` (1 is the same). Compared on the collection's
//! searchable fields, or on `on=title,body`.
//!
//! Zero config. A row's vector is made the first time it is needed and
//! kept, with a hash of the words it was made from, in a side table of
//! sqlite-vector's (`__vectors_<dimension>`); a row whose words have changed
//! since is recreated. With an
//! embeddings model set up in the AI settings the vectors are its, and near
//! means near in meaning; without one they are made from the words and
//! their pieces, so "museum trips" still finds "Museum trip — 4B", only not
//! "excursion".
//!
//! sqlite-vector (Apache-2.0, native/sqlite-vector) is compiled in and set
//! up on the connection that searches, only: vectors are BLOBs in an
//! ordinary table, scanned exactly with SIMD kernels.

use crate::auth::Auth;
use crate::error::{Error, Result};
use crate::storage::{ListQuery, Page, Record, Storage};
use serde_json::{Value, json};
use std::collections::HashMap;

unsafe extern "C" {
    fn sqlite3_vector_init(
        db: *mut rusqlite::ffi::sqlite3,
        err: *mut *mut std::os::raw::c_char,
        api: *const rusqlite::ffi::sqlite3_api_routines,
    ) -> std::os::raw::c_int;
}

/// sqlite-vector on this connection: its functions, and its own table in
/// the database. A no-op once done (it asks `vector_version()` first).
pub fn set_up(conn: &rusqlite::Connection) -> Result<()> {
    let rc = unsafe { sqlite3_vector_init(conn.handle(), std::ptr::null_mut(), std::ptr::null()) };
    if rc != 0 {
        return Err(Error::Other(anyhow::anyhow!(
            "setting up sqlite-vector: code {rc}"
        )));
    }
    Ok(())
}

/// The words' own vector: each word and each three-letter piece of it
/// hashed into one of 256 places, then made unit length.
const WORDS: usize = 256;
pub fn words_vector(text: &str) -> Vec<f32> {
    let mut v = vec![0f32; WORDS];
    let mut add = |piece: &str, weight: f32| {
        let mut h: u32 = 0x811c9dc5;
        for b in piece.bytes() {
            h = (h ^ u32::from(b)).wrapping_mul(0x01000193);
        }
        v[(h as usize) % WORDS] += if h & 0x8000_0000 == 0 {
            weight
        } else {
            -weight
        };
    };
    for word in text
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() > 1)
    {
        add(word, 1.0);
        let padded: Vec<char> = format!(" {word} ").chars().collect();
        for piece in padded.windows(3) {
            add(&piece.iter().collect::<String>(), 0.5);
        }
    }
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm > 0.0 {
        v.iter_mut().for_each(|x| *x /= norm);
    }
    v
}

/// Vectors for texts, and what made them: the embeddings model, else words.
async fn vectors(
    db: &dyn Storage,
    texts: &[String],
    query: bool,
) -> Result<(String, Vec<Vec<f32>>)> {
    if !texts.is_empty()
        && let Some(made) = crate::model::embed(db, texts, query).await?
    {
        return Ok(made);
    }
    Ok((
        "words".into(),
        texts.iter().map(|t| words_vector(t)).collect(),
    ))
}

const MOST_ROWS: u32 = 5000;

/// The rows `auth` may list, closest in meaning to `near` first.
pub async fn near(
    db: &dyn Storage,
    collection: &str,
    query: &ListQuery,
    near: &str,
    on: Option<&str>,
    auth: &Auth,
) -> Result<Page> {
    let coll = db.get_collection(collection).await?;
    let fields: Vec<String> = match on.map(str::trim).filter(|o| !o.is_empty()) {
        Some(on) => on
            .split(',')
            .map(|f| f.trim().to_string())
            .filter(|f| coll.schema.iter().any(|x| &x.name == f))
            .collect(),
        None => {
            let searchable: Vec<String> = coll.searchable().into_iter().map(String::from).collect();
            if searchable.is_empty() {
                coll.schema
                    .iter()
                    .filter(|f| {
                        matches!(
                            f.field_type,
                            crate::schema::FieldType::Text
                                | crate::schema::FieldType::Email
                                | crate::schema::FieldType::Url
                        )
                    })
                    .map(|f| f.name.clone())
                    .collect()
            } else {
                searchable
            }
        }
    };
    if fields.is_empty() {
        return Err(Error::bad(
            "no text fields to search by meaning: name them with on=",
        ));
    }

    // Every row the caller may list, their filter applied: the scan is over
    // the vectors, and only these are answered.
    let mut rows: Vec<Record> = vec![];
    for page in 1.. {
        let got = db
            .list_records(
                collection,
                &ListQuery {
                    page,
                    per_page: 500,
                    filter: query.filter.clone(),
                    sort: None,
                    // Words narrow it too: hybrid search, each part's score kept.
                    search: query.search.clone(),
                    as_of: None,
                    skip_total: false,
                },
                auth,
            )
            .await?;
        let done = got.items.len() < 500 || rows.len() + got.items.len() >= MOST_ROWS as usize;
        rows.extend(got.items);
        if done {
            break;
        }
    }

    let texts: Vec<(String, String)> = rows
        .iter()
        .filter_map(|r| {
            Some((
                r.get("id")?.as_str()?.to_string(),
                text_of_fields(r, &fields),
            ))
        })
        .collect();
    let scored = rank(db, collection, &fields.join(","), &texts, near).await?;

    let mut by_id: HashMap<String, Record> = rows
        .into_iter()
        .filter_map(|r| Some((r.get("id")?.as_str()?.to_string(), r)))
        .collect();
    let per_page = query.per_page.clamp(1, 500);
    let skip = (query.page.max(1) - 1) * per_page;
    let mut found: Vec<Record> = vec![];
    for (id, score) in scored {
        if let Some(mut record) = by_id.remove(&id) {
            // Closest first: `_score` is the likeness; it and any words found are in `_scores`.
            let mut scores = match record.remove("_scores") {
                Some(Value::Object(m)) => m,
                _ => serde_json::Map::new(),
            };
            scores.insert("near".into(), json!(score));
            record.insert("_scores".into(), Value::Object(scores));
            record.insert("_score".into(), json!(score));
            found.push(record);
        }
    }
    let total = found.len() as u32;
    let items = found
        .into_iter()
        .skip(skip as usize)
        .take(per_page as usize)
        .collect();
    Ok(Page {
        page: query.page.max(1),
        per_page,
        total_items: i64::from(total),
        total_pages: i64::from(total.div_ceil(per_page)),
        items,
    })
}

/// A record's words on these fields, one line each.
fn text_of_fields(r: &Record, fields: &[String]) -> String {
    fields
        .iter()
        .filter_map(|f| r.get(f))
        .map(|v| {
            v.as_str()
                .map(String::from)
                .unwrap_or_else(|| v.to_string())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Rows, given as `(id, words)`, ranked by how close their words are to
/// `near`, closest first, with a score (1 is the same). Their vectors are kept
/// under `space` and `key` — a collection and its fields, or anything else
/// with ids, such as a feed's posts — made for rows that have none or whose
/// words have changed. Only the rows given are answered.
pub async fn rank(
    db: &dyn Storage,
    space: &str,
    key: &str,
    rows: &[(String, String)],
    near: &str,
) -> Result<Vec<(String, f64)>> {
    let (kind, asked) = vectors(db, &[near.to_string()], true).await?;
    let dimension = asked[0].len();
    let table = format!("__vectors_{dimension}");
    db.sql_script(&format!(
        "CREATE TABLE IF NOT EXISTS {table} (collection TEXT NOT NULL, record TEXT NOT NULL, fields TEXT NOT NULL, kind TEXT NOT NULL, updated_at TEXT NOT NULL, embedding BLOB NOT NULL, UNIQUE (collection, record, fields, kind))"
    ))
    .await?;

    // What a vector was made from, as a hash: recreated when the words
    // change, whatever the row's clock says.
    let digest = |text: &str| {
        let mut h: u64 = 0xcbf29ce484222325;
        for b in text.bytes() {
            h = (h ^ u64::from(b)).wrapping_mul(0x100000001b3);
        }
        format!("{h:016x}")
    };
    let kept: HashMap<String, String> = db
        .sql_rows(&format!("SELECT record, updated_at FROM {table} WHERE collection = ? AND fields = ? AND kind = ?"), vec![json!(space), json!(key), json!(kind)])
        .await?
        .into_iter()
        .filter_map(|r| Some((r.get("record")?.as_str()?.to_string(), r.get("updated_at")?.as_str()?.to_string())))
        .collect();
    let stale: Vec<&(String, String)> = rows
        .iter()
        .filter(|(id, text)| kept.get(id) != Some(&digest(text)))
        .collect();
    for chunk in stale.chunks(64) {
        let texts: Vec<String> = chunk.iter().map(|(_, t)| t.clone()).collect();
        let (made_by, made) = vectors(db, &texts, false).await?;
        if made_by != kind {
            break;
        }
        let statements = chunk
            .iter()
            .zip(made)
            .map(|((id, text), v)| {
                (
                    format!("INSERT INTO {table} (collection, record, fields, kind, updated_at, embedding) VALUES (?, ?, ?, ?, ?, vector_as_f32(?)) ON CONFLICT (collection, record, fields, kind) DO UPDATE SET updated_at = excluded.updated_at, embedding = excluded.embedding"),
                    vec![json!(space), json!(id), json!(key), json!(kind), json!(digest(text)), json!(json!(v).to_string())],
                )
            })
            .collect();
        db.vector_steps(statements).await?;
    }

    // The scan: exact, cosine, over this space's vectors of this kind; only
    // the rows given are answered.
    let given: std::collections::HashSet<&str> = rows.iter().map(|(id, _)| id.as_str()).collect();
    let scored = db
        .vector_steps(vec![
            (format!("SELECT vector_init('{table}', 'embedding', 'type=FLOAT32,dimension={dimension},distance=COSINE')"), vec![]),
            (
                format!(
                    "SELECT v.record AS record, s.distance AS distance FROM {table} AS v JOIN vector_full_scan('{table}', 'embedding', vector_as_f32(?)) AS s ON v.rowid = s.rowid WHERE v.collection = ? AND v.fields = ? AND v.kind = ? ORDER BY s.distance"
                ),
                vec![json!(json!(asked[0]).to_string()), json!(space), json!(key), json!(kind)],
            ),
        ])
        .await?;
    Ok(scored
        .into_iter()
        .filter_map(|r| {
            let id = r.get("record")?.as_str()?.to_string();
            let distance = r.get("distance")?.as_f64()?;
            given
                .contains(id.as_str())
                .then(|| (id, ((1.0 - distance) * 1000.0).round() / 1000.0))
        })
        .collect())
}
