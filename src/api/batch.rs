//! `POST /api/batch`: many record writes, all or none — PocketBase's batch API.
//!
//! ```json
//! { "requests": [
//!   { "method": "POST",   "url": "/api/collections/lessons/records", "body": { "title": "Maths" } },
//!   { "method": "PATCH",  "url": "/api/collections/lessons/records/abc123", "body": { "room": "B2" } },
//!   { "method": "DELETE", "url": "/api/collections/lessons/records/def456" }
//! ] }
//! ```
//!
//! The requests run in order, in one transaction, as the caller: each is
//! held to its collection's rules exactly as the same request on its own
//! would be. The answer is each one's status and body, in order; if any
//! fails, none of them happened, and the error names which one it was.
//!
//! As the functions bridge does (see `functions::dispatch`), the transaction
//! is opened on one blocking thread and every write is made there, so all of
//! them land on the connection that holds it. Realtime subscribers and live
//! watchers hear of the changes once they are committed, never before.
//!
//! A `reason` beside the requests is kept with every change they make, in
//! a collection that keeps its history.
//!
//! A collection with a hook is refused: a hook is a script of its own, on
//! another thread, outside this transaction, and it would wait for the write
//! lock the batch holds while the batch waited for it.

use super::{AppState, Ctx, refresh_watchers};
use crate::error::{Error, Result};
use crate::realtime::Action as RtAction;
use axum::Json;
use axum::extract::State;
use serde::Deserialize;
use serde_json::{Value, json};

/// Past this, a batch is a bulk import and belongs in one.
const MOST: usize = 100;

#[derive(Deserialize)]
pub(super) struct Batch {
    requests: Vec<Request>,
    /// Why, for every change in it, where a collection keeps its history.
    #[serde(default)]
    reason: Option<String>,
}

#[derive(Deserialize)]
struct Request {
    method: String,
    url: String,
    #[serde(default)]
    body: Option<crate::storage::Record>,
}

enum Op {
    Create {
        collection: String,
        body: crate::storage::Record,
    },
    Update {
        collection: String,
        id: String,
        body: crate::storage::Record,
    },
    Delete {
        collection: String,
        id: String,
    },
}

impl Op {
    fn collection(&self) -> &str {
        match self {
            Op::Create { collection, .. }
            | Op::Update { collection, .. }
            | Op::Delete { collection, .. } => collection,
        }
    }
}

/// A request as the record route it names: `POST …/records`,
/// `PATCH …/records/{id}` or `DELETE …/records/{id}`.
fn op_of(request: Request) -> Result<Op> {
    let path = request.url.split('?').next().unwrap_or("");
    let rest = path.strip_prefix("/api/collections/").ok_or_else(|| {
        Error::bad(format!(
            "{}: only record routes can be batched",
            request.url
        ))
    })?;
    let parts: Vec<&str> = rest.split('/').collect();
    let named = |s: &str| !s.is_empty();
    match (
        request.method.to_ascii_uppercase().as_str(),
        parts.as_slice(),
    ) {
        ("POST", [collection, "records"]) if named(collection) => Ok(Op::Create {
            collection: collection.to_string(),
            body: request.body.unwrap_or_default(),
        }),
        ("PATCH", [collection, "records", id]) if named(collection) && named(id) => {
            Ok(Op::Update {
                collection: collection.to_string(),
                id: id.to_string(),
                body: request.body.unwrap_or_default(),
            })
        }
        ("DELETE", [collection, "records", id]) if named(collection) && named(id) => {
            Ok(Op::Delete {
                collection: collection.to_string(),
                id: id.to_string(),
            })
        }
        (method, _) => Err(Error::bad(format!(
            "{method} {}: not a record create, update or delete",
            request.url
        ))),
    }
}

/// `error`, said to be about request `index`, its kind (and so its status) kept.
fn about(index: usize, error: Error) -> Error {
    let at = format!("request {index}: ");
    match error {
        Error::NotFound(m) => Error::NotFound(format!("{at}{m}")),
        Error::BadRequest(m) => Error::BadRequest(format!("{at}{m}")),
        Error::Conflict(m) => Error::Conflict(format!("{at}{m}")),
        Error::Unauthorized(m) => Error::Unauthorized(format!("{at}{m}")),
        Error::Forbidden(m) => Error::Forbidden(format!("{at}{m}")),
        other => Error::Other(anyhow::anyhow!("{at}{other}")),
    }
}

pub(super) async fn batch(
    State(state): State<AppState>,
    ctx: Ctx,
    Json(batch): Json<Batch>,
) -> Result<Json<Value>> {
    if batch.requests.is_empty() {
        return Err(Error::bad("a batch needs at least one request"));
    }
    if batch.requests.len() > MOST {
        return Err(Error::bad(format!(
            "a batch holds at most {MOST} requests; this one has {}",
            batch.requests.len()
        )));
    }
    let reason = batch
        .reason
        .clone()
        .map(|r| r.trim().chars().take(500).collect::<String>())
        .filter(|r| !r.is_empty());
    let ops: Vec<Op> = batch
        .requests
        .into_iter()
        .enumerate()
        .map(|(i, r)| op_of(r).map_err(|e| about(i, e)))
        .collect::<Result<_>>()?;
    let mut collections: Vec<String> = ops.iter().map(|o| o.collection().to_string()).collect();
    collections.sort();
    collections.dedup();
    for name in &collections {
        if ctx.hook_source(name).await?.is_some() {
            return Err(Error::bad(format!(
                "{name} has a hook, which runs outside a batch's transaction: write to it one request at a time"
            )));
        }
    }
    // Who may hear of a delete is settled while the row is still there.
    let mut watchers = Vec::new();
    for op in &ops {
        if let Op::Delete { collection, id } = op {
            watchers.push(
                ctx.hub
                    .visible_watchers(ctx.db.as_ref(), &ctx.project, collection, id)
                    .await,
            );
        }
    }

    let (db, mut auth) = (ctx.db.clone(), ctx.auth.clone());
    if reason.is_some() {
        auth.reason = reason;
    }
    let handle = tokio::runtime::Handle::current();
    let steps: Vec<(u16, Value, String, Option<String>, u8)> = {
        let ops: Vec<(String, Option<String>, u8, Option<crate::storage::Record>)> = ops
            .into_iter()
            .map(|op| match op {
                Op::Create { collection, body } => (collection, None, 0, Some(body)),
                Op::Update {
                    collection,
                    id,
                    body,
                } => (collection, Some(id), 1, Some(body)),
                Op::Delete { collection, id } => (collection, Some(id), 2, None),
            })
            .collect();
        tokio::task::spawn_blocking(
            move || -> Result<Vec<(u16, Value, String, Option<String>, u8)>> {
                handle.block_on(db.begin())?;
                let mut done = Vec::new();
                for (i, (collection, id, kind, body)) in ops.into_iter().enumerate() {
                    let step = handle.block_on(async {
                        match (kind, id.as_deref()) {
                            (0, _) => db
                                .create_record(&collection, body.unwrap_or_default(), &auth)
                                .await
                                .map(|r| {
                                    let id =
                                        r.get("id").and_then(|v| v.as_str()).map(str::to_string);
                                    (201, serde_json::to_value(r).unwrap_or(Value::Null), id)
                                }),
                            (1, Some(id)) => db
                                .update_record(&collection, id, body.unwrap_or_default(), &auth)
                                .await
                                .map(|r| {
                                    (
                                        200,
                                        serde_json::to_value(r).unwrap_or(Value::Null),
                                        Some(id.to_string()),
                                    )
                                }),
                            (_, Some(id)) => db
                                .delete_record_binned(&collection, id, &auth)
                                .await
                                .map(|bin| (200, json!({ "bin": bin }), Some(id.to_string()))),
                            _ => Err(Error::bad("a record id is needed")),
                        }
                    });
                    match step {
                        Ok((status, body, id)) => done.push((status, body, collection, id, kind)),
                        Err(e) => {
                            let _ = handle.block_on(db.rollback());
                            return Err(about(i, e));
                        }
                    }
                }
                handle.block_on(db.commit())?;
                Ok(done)
            },
        )
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!("batch task failed: {e}")))??
    };

    // Committed: now the world may hear of it.
    let mut deletes = watchers.into_iter();
    for (_, _, collection, id, kind) in &steps {
        let Some(id) = id else { continue };
        match kind {
            2 => {
                if let Some(w) = deletes.next() {
                    ctx.hub.publish_delete(w, collection, id);
                }
            }
            _ => {
                let action = if *kind == 0 {
                    RtAction::Create
                } else {
                    RtAction::Update
                };
                ctx.hub
                    .publish(ctx.db.as_ref(), &ctx.project, collection, action, id)
                    .await;
            }
        }
    }
    for name in &collections {
        refresh_watchers(&ctx, &state, name).await;
    }
    Ok(Json(Value::Array(
        steps
            .into_iter()
            .map(|(status, body, _, _, _)| json!({ "status": status, "body": body }))
            .collect(),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(method: &str, url: &str) -> Result<Op> {
        op_of(Request {
            method: method.into(),
            url: url.into(),
            body: None,
        })
    }

    #[test]
    fn only_record_writes_are_batched() {
        assert!(matches!(
            op("POST", "/api/collections/lessons/records"),
            Ok(Op::Create { .. })
        ));
        assert!(matches!(
            op("patch", "/api/collections/lessons/records/abc"),
            Ok(Op::Update { .. })
        ));
        assert!(matches!(
            op("DELETE", "/api/collections/lessons/records/abc?x=1"),
            Ok(Op::Delete { .. })
        ));
        assert!(op("GET", "/api/collections/lessons/records").is_err());
        assert!(op("POST", "/api/collections/lessons/records/abc").is_err());
        assert!(op("DELETE", "/api/collections/lessons").is_err());
        assert!(op("POST", "/api/sql").is_err());
    }
}
