//! Sync: a browser keeps local copies of *shapes* — a collection, narrowed by
//! a filter — that the server keeps current, over one WebSocket.
//!
//! ```text
//! → { "t": "sub",   "id": "s1", "collection": "grades", "filter": "class = \"4A\"" }
//! ← { "t": "snapshot", "id": "s1", "rows": [ … ] }
//! ← { "t": "upsert",   "id": "s1", "row": { … } }      a row entered or changed
//! ← { "t": "delete",   "id": "s1", "key": "…" }        a row left the shape
//! → { "t": "unsub", "id": "s1" }
//! ```
//!
//! As Electric and Phoenix.Sync do, but for Sluurp's collections, and with
//! one difference that makes a client's own shapes safe: every row reaches a
//! client through the collection's rules, as that client — the list rule and
//! the fields' visibility — so a shape is only ever a narrowing of what its
//! client may read anyway.
//!
//! How changes find their shapes: the connection watches the realtime hub
//! for the collections it has shapes of. A change to a record is not taken
//! at its word but read again, now, as the client, against each shape's
//! filter: in the shape, it is sent (again); out of it, and the client had it,
//! a delete is sent. Reading again makes every notice the same idempotent
//! "look at this record", so one that arrives during a snapshot, or late,
//! can never put an older row back.
//!
//! A shape with `expand` (`"pupil,pupil.class"`) has each row's related
//! records embedded, as a list request has them (see `expand`), and keeps
//! them current: the connection notes which records each row shows, and a
//! change to one of them, in whatever collection, sends the rows that show
//! it again. So a list of grades shows the pupil's new name when the pupil
//! is renamed, without the grade having changed — which Supabase's realtime,
//! sending only the changed table's row, leaves the client to work out.
//!
//! A shape with `limit` is a window: the first rows in its sort order, kept
//! full. A change that touches it reads the window again and sends only the
//! difference (a row that came in, changed or fell out), and `{ "t": "more",
//! "id", "limit" }` makes it longer, sending the rows it adds. Each message
//! about a window says whether there are rows past it (`more`).
//!
//! A shape with `asOf` is the collection as it stood then (see `history`):
//! a snapshot and nothing after it, since the past does not change.
//!
//! A reconnecting client subscribes again and gets a fresh snapshot, which it
//! reconciles with what it has (see `client/sluurp-sync.ts`).

use crate::api::{AppState, Ctx};
use crate::realtime::Action;
use crate::storage::{ListQuery, Record};
use axum::extract::State;
use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::response::Response;
use futures::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

/// The most rows a shape may hold: a shape is a working set, not an export.
const MOST: usize = 20_000;

#[derive(Deserialize)]
struct Incoming {
    t: String,
    #[serde(default)]
    id: String,
    #[serde(default)]
    collection: String,
    #[serde(default)]
    filter: String,
    #[serde(default)]
    sort: String,
    #[serde(default, rename = "asOf")]
    as_of: String,
    #[serde(default)]
    expand: String,
    /// The first this many rows only: a window (0 for all of them).
    #[serde(default)]
    limit: usize,
}

/// One shape a connection holds, and the rows the client has of it.
struct Shape {
    collection: String,
    filter: String,
    sort: String,
    /// A window's length; 0 for every row.
    limit: usize,
    /// Whether rows lie past the window.
    more: bool,
    keys: HashSet<String>,
    /// What each row embeds, with the collections it comes from; and, by row,
    /// the related records it shows, whose changes send it again.
    expand: Option<crate::expand::Resolved>,
    expand_paths: String,
    shows: HashMap<String, HashSet<(String, String)>>,
}

impl Shape {
    /// Note what a row shows, as it was just sent.
    fn noted(&mut self, key: &str, row: Option<&Record>) {
        match (row, &self.expand) {
            (Some(row), Some(paths)) => {
                let mut deps = HashSet::new();
                crate::expand::depends_on(row, paths, &mut deps);
                self.shows.insert(key.to_string(), deps);
            }
            _ => {
                self.shows.remove(key);
            }
        }
    }

    /// The rows that show this record, embedded.
    fn showing(&self, collection: &str, record: &Record) -> Vec<String> {
        self.shows
            .iter()
            .filter(|(_, deps)| crate::expand::touches(deps, collection, record))
            .map(|(k, _)| k.clone())
            .collect()
    }
}

/// `GET /api/sync`: the WebSocket a browser syncs its shapes over.
pub async fn socket(
    State(state): State<AppState>,
    ctx: Ctx,
    upgrade: WebSocketUpgrade,
) -> Response {
    upgrade.on_upgrade(move |socket| serve(socket, state, ctx))
}

async fn serve(socket: WebSocket, state: AppState, ctx: Ctx) {
    let (mut sink, mut stream) = socket.split();
    // Every collection of the project, filtered here by the shapes held:
    // one subscription however many shapes come and go.
    let (hub_id, mut changes) =
        ctx.hub
            .subscribe(ctx.project.clone(), Vec::new(), ctx.auth.clone());
    let mut shapes: HashMap<String, Shape> = HashMap::new();
    let _ = &state;
    let watched = Watched::open(&ctx);

    loop {
        tokio::select! {
            message = stream.next() => {
                let Some(Ok(message)) = message else { break };
                let text = match message {
                    Message::Text(t) => t.to_string(),
                    Message::Close(_) => break,
                    _ => continue,
                };
                let Ok(incoming) = serde_json::from_str::<Incoming>(&text) else {
                    let _ = send(&mut sink, json!({ "t": "error", "message": "not a sync message" })).await;
                    continue;
                };
                match incoming.t.as_str() {
                    "sub" => {
                        match snapshot(&ctx, &incoming).await {
                            Ok((rows, expand, more)) => {
                                let keys = rows.iter().filter_map(|r| r.get("id").and_then(|v| v.as_str()).map(str::to_string)).collect();
                                // The past is a snapshot and no more: nothing follows it.
                                if incoming.as_of.trim().is_empty() {
                                    let mut shape = Shape {
                                        collection: incoming.collection.clone(),
                                        filter: incoming.filter.clone(),
                                        sort: incoming.sort.clone(),
                                        limit: incoming.limit.min(MOST),
                                        more,
                                        keys,
                                        expand,
                                        expand_paths: incoming.expand.clone(),
                                        shows: HashMap::new(),
                                    };
                                    for row in &rows {
                                        if let Some(key) = row.get("id").and_then(|v| v.as_str()) {
                                            shape.noted(key, Some(row));
                                        }
                                    }
                                    watched.held(&incoming, shape.keys.len());
                                    shapes.insert(incoming.id.clone(), shape);
                                }
                                if send(&mut sink, json!({ "t": "snapshot", "id": incoming.id, "rows": rows, "more": more })).await.is_err() {
                                    break;
                                }
                            }
                            Err(e) => {
                                let _ = send(&mut sink, json!({ "t": "error", "id": incoming.id, "message": e.to_string() })).await;
                            }
                        }
                    }
                    "unsub" => {
                        shapes.remove(&incoming.id);
                        watched.dropped(&incoming.id);
                    }
                    // A window made longer: the rows it adds.
                    "more" => {
                        let Some(shape) = shapes.get_mut(&incoming.id) else { continue };
                        if shape.limit == 0 {
                            continue;
                        }
                        shape.limit = incoming.limit.clamp(shape.limit, MOST);
                        let started = std::time::Instant::now();
                        let out = refill(&ctx, &incoming.id, shape, None).await;
                        watched.worked(&incoming.id, started.elapsed(), out.len(), shape.keys.len(), shape.limit);
                        let mut gone = false;
                        for message in out {
                            if send(&mut sink, message).await.is_err() {
                                gone = true;
                                break;
                            }
                        }
                        if gone {
                            break;
                        }
                    }
                    "ping" => {
                        let _ = send(&mut sink, json!({ "t": "pong" })).await;
                    }
                    _ => {}
                }
            }
            change = changes.recv() => {
                let Some(change) = change else { break };
                let Some(key) = change.record.get("id").and_then(|v| v.as_str()).map(str::to_string) else { continue };
                let mut out = Vec::new();
                for (id, shape) in shapes.iter_mut() {
                    let started = std::time::Instant::now();
                    let before = out.len();
                    // The record itself, in a shape of its collection: as it is
                    // now, as this client, in this shape — or not.
                    let mut again: Vec<String> = Vec::new();
                    // A window: read again if the record is in it or would be, and only what differs sent.
                    if shape.limit > 0 && shape.collection == change.collection {
                        let touches = shape.keys.contains(&key)
                            || (change.action != Action::Delete && current(&ctx, shape, &key).await.is_some());
                        if touches {
                            out.extend(refill(&ctx, id, shape, Some(&key)).await);
                        }
                    } else if shape.collection == change.collection {
                        let now = if change.action == Action::Delete { None } else { current(&ctx, shape, &key).await };
                        shape.noted(&key, now.as_ref());
                        match now {
                            Some(row) => {
                                shape.keys.insert(key.clone());
                                out.push(json!({ "t": "upsert", "id": id, "row": row }));
                            }
                            None if shape.keys.remove(&key) => out.push(json!({ "t": "delete", "id": id, "key": key })),
                            None => {}
                        }
                    }
                    // A record rows of this shape show, embedded: those rows again.
                    if shape.expand.is_some() {
                        again.extend(shape.showing(&change.collection, &change.record).into_iter().filter(|k| k != &key || shape.collection != change.collection));
                    }
                    // All of them read at once, not one by one: a pupil shown by
                    // three hundred marks is one read of the marks, not three hundred.
                    let mut fresh = current_many(&ctx, shape, &again).await;
                    for row_key in again {
                        let now = fresh.remove(&row_key);
                        shape.noted(&row_key, now.as_ref());
                        match now {
                            Some(row) => out.push(json!({ "t": "upsert", "id": id, "row": row })),
                            None if shape.keys.remove(&row_key) => out.push(json!({ "t": "delete", "id": id, "key": row_key })),
                            None => {}
                        }
                    }
                    if shape.collection == change.collection || out.len() > before {
                        watched.worked(id, started.elapsed(), out.len() - before, shape.keys.len(), shape.limit);
                    }
                }
                for message in out {
                    if send(&mut sink, message).await.is_err() {
                        ctx.hub.unsubscribe(hub_id);
                        return;
                    }
                }
            }
        }
    }
    ctx.hub.unsubscribe(hub_id);
}

/* ------------------------------------------------ what the admin sees */

/// A shape as the inspector shows it: what it asks for, how much it holds,
/// and what keeping it current has cost.
#[derive(Clone, Default)]
struct Held {
    collection: String,
    filter: String,
    sort: String,
    expand: String,
    limit: usize,
    rows: usize,
    sent: u64,
    changes: u64,
    busy: std::time::Duration,
    slowest: std::time::Duration,
}

/// A connection as the inspector shows it.
struct Watching {
    project: String,
    auth: crate::auth::Auth,
    since: u64,
    shapes: std::collections::BTreeMap<String, Held>,
}

static WATCHING: std::sync::LazyLock<std::sync::Mutex<HashMap<u64, Watching>>> =
    std::sync::LazyLock::new(Default::default);
static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// A connection in the inspector's list while it is open: gone from it when dropped.
struct Watched(u64);

impl Watched {
    fn open(ctx: &Ctx) -> Self {
        let id = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let since = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or_default();
        if let Ok(mut all) = WATCHING.lock() {
            all.insert(
                id,
                Watching { project: ctx.project.clone(), auth: ctx.auth.clone(), since, shapes: Default::default() },
            );
        }
        Watched(id)
    }

    fn with(&self, f: impl FnOnce(&mut Watching)) {
        if let Ok(mut all) = WATCHING.lock()
            && let Some(w) = all.get_mut(&self.0)
        {
            f(w);
        }
    }

    fn held(&self, sub: &Incoming, rows: usize) {
        self.with(|w| {
            w.shapes.insert(
                sub.id.clone(),
                Held {
                    collection: sub.collection.clone(),
                    filter: sub.filter.clone(),
                    sort: sub.sort.clone(),
                    expand: sub.expand.clone(),
                    limit: sub.limit.min(MOST),
                    rows,
                    sent: 1,
                    ..Default::default()
                },
            );
        });
    }

    fn dropped(&self, shape: &str) {
        self.with(|w| {
            w.shapes.remove(shape);
        });
    }

    fn worked(&self, shape: &str, took: std::time::Duration, sent: usize, rows: usize, limit: usize) {
        self.with(|w| {
            if let Some(h) = w.shapes.get_mut(shape) {
                h.changes += 1;
                h.busy += took;
                h.slowest = h.slowest.max(took);
                h.sent += sent as u64;
                h.rows = rows;
                h.limit = limit;
            }
        });
    }
}

impl Drop for Watched {
    fn drop(&mut self) {
        if let Ok(mut all) = WATCHING.lock() {
            all.remove(&self.0);
        }
    }
}

/// `GET /api/sync/connections`: every sync connection to this project, its
/// shapes, what each holds and costs, and how the database reads each
/// (a shape read by going through its whole table, or sorted without an
/// index, is pointed out). Superusers only.
pub async fn connections(ctx: Ctx) -> crate::error::Result<axum::Json<Value>> {
    ctx.require_superuser("looking at sync connections")?;
    let now: Vec<(u64, u64, crate::auth::Auth, Vec<(String, Held)>)> = WATCHING
        .lock()
        .map(|all| {
            all.iter()
                .filter(|(_, w)| w.project == ctx.project)
                .map(|(id, w)| (*id, w.since, w.auth.clone(), w.shapes.iter().map(|(k, h)| (k.clone(), h.clone())).collect()))
                .collect()
        })
        .unwrap_or_default();
    let mut plans: HashMap<(Option<String>, String, String, String, usize), Vec<String>> = HashMap::new();
    let mut out = Vec::new();
    for (id, since, auth, held) in now {
        let mut shapes = Vec::new();
        for (key, h) in held {
            let which = (auth.id.clone(), h.collection.clone(), h.filter.clone(), h.sort.clone(), h.limit);
            if !plans.contains_key(&which) {
                let query = ListQuery {
                    filter: (!h.filter.trim().is_empty()).then(|| h.filter.clone()),
                    sort: (!h.sort.trim().is_empty()).then(|| h.sort.clone()),
                    per_page: if h.limit > 0 { h.limit as u32 } else { ListQuery::MAX_PER_PAGE },
                    ..Default::default()
                };
                let plan = ctx.db.list_plan(&h.collection, &query, &auth).await.unwrap_or_default();
                plans.insert(which.clone(), plan);
            }
            let plan = plans[&which].clone();
            let scans = plan.iter().any(|l| l.starts_with("SCAN ") && !l.contains(" USING "));
            let sorts = plan.iter().any(|l| l.contains("TEMP B-TREE FOR ORDER BY"));
            shapes.push(json!({
                "id": key,
                "collection": h.collection,
                "filter": h.filter,
                "sort": h.sort,
                "expand": h.expand,
                "limit": h.limit,
                "rows": h.rows,
                "sent": h.sent,
                "changes": h.changes,
                "busyMs": h.busy.as_secs_f64() * 1000.0,
                "slowestMs": h.slowest.as_secs_f64() * 1000.0,
                "plan": plan,
                "scans": scans,
                "sortsInMemory": sorts,
            }));
        }
        out.push(json!({
            "id": id,
            "since": since,
            "who": auth.email.clone().or(auth.id.clone()),
            "superuser": auth.superuser,
            "shapes": shapes,
        }));
    }
    out.sort_by_key(|c| std::cmp::Reverse(c["since"].as_u64().unwrap_or_default()));
    Ok(axum::Json(json!({ "connections": out })))
}

async fn send(
    sink: &mut futures::stream::SplitSink<WebSocket, Message>,
    message: Value,
) -> Result<(), axum::Error> {
    sink.send(Message::Text(message.to_string().into())).await
}

/// Every row of a shape (or its window), as the client may read them,
/// related records embedded when it asks; what it embeds, resolved; and
/// whether rows lie past the window.
async fn snapshot(
    ctx: &Ctx,
    sub: &Incoming,
) -> crate::error::Result<(Vec<Record>, Option<crate::expand::Resolved>, bool)> {
    if sub.id.is_empty() || sub.collection.is_empty() {
        return Err(crate::error::Error::bad(
            "a shape needs an id and a collection",
        ));
    }
    let (mut rows, more) = read_rows(
        ctx,
        &sub.collection,
        &sub.filter,
        &sub.sort,
        &sub.as_of,
        sub.limit.min(MOST),
    )
    .await?;
    if sub.expand.trim().is_empty() {
        return Ok((rows, None, more));
    }
    let paths = crate::expand::resolve(ctx.db.as_ref(), &sub.collection, &sub.expand).await?;
    crate::expand::expand(
        ctx.db.as_ref(),
        &sub.collection,
        &mut rows,
        &sub.expand,
        &ctx.auth,
    )
    .await?;
    Ok((rows, Some(paths), more))
}

/// A shape's rows as they are, in its order, a page at a time: all of them,
/// or the first `limit`, and whether there are more past those.
async fn read_rows(
    ctx: &Ctx,
    collection: &str,
    filter: &str,
    sort: &str,
    as_of: &str,
    limit: usize,
) -> crate::error::Result<(Vec<Record>, bool)> {
    let mut rows = Vec::new();
    for page in 1.. {
        let query = ListQuery {
            page,
            per_page: ListQuery::MAX_PER_PAGE,
            filter: (!filter.trim().is_empty()).then(|| filter.to_string()),
            sort: (!sort.trim().is_empty()).then(|| sort.to_string()),
            as_of: (!as_of.trim().is_empty()).then(|| as_of.to_string()),
            ..Default::default()
        };
        let got = ctx.db.list_records(collection, &query, &ctx.auth).await?;
        let done = got.items.len() < ListQuery::MAX_PER_PAGE as usize;
        rows.extend(got.items);
        if limit > 0 && rows.len() > limit {
            rows.truncate(limit);
            return Ok((rows, true));
        }
        if rows.len() > MOST {
            return Err(crate::error::Error::bad(format!(
                "{collection}: more than {MOST} rows; narrow it with a filter, or give it a limit"
            )));
        }
        if done {
            break;
        }
    }
    Ok((rows, false))
}

/// A window read again: what came into it (and `changed`, if still in it)
/// sent, what fell out of it deleted, and whether rows lie past it, if that changed.
async fn refill(ctx: &Ctx, id: &str, shape: &mut Shape, changed: Option<&str>) -> Vec<Value> {
    let Ok((mut rows, more)) =
        read_rows(ctx, &shape.collection, &shape.filter, &shape.sort, "", shape.limit).await
    else {
        return Vec::new();
    };
    if shape.expand.is_some()
        && crate::expand::expand(
            ctx.db.as_ref(),
            &shape.collection,
            &mut rows,
            &shape.expand_paths,
            &ctx.auth,
        )
        .await
        .is_err()
    {
        return Vec::new();
    }
    let mut out = Vec::new();
    let now: HashSet<String> = rows
        .iter()
        .filter_map(|r| r.get("id").and_then(Value::as_str).map(str::to_string))
        .collect();
    for gone in shape.keys.difference(&now).cloned().collect::<Vec<_>>() {
        shape.keys.remove(&gone);
        shape.noted(&gone, None);
        out.push(json!({ "t": "delete", "id": id, "key": gone }));
    }
    for row in rows {
        let Some(key) = row.get("id").and_then(Value::as_str).map(str::to_string) else { continue };
        if shape.keys.contains(&key) && changed != Some(key.as_str()) {
            continue;
        }
        shape.noted(&key, Some(&row));
        shape.keys.insert(key);
        out.push(json!({ "t": "upsert", "id": id, "row": row }));
    }
    if more != shape.more {
        shape.more = more;
        out.push(json!({ "t": "more", "id": id, "more": more }));
    }
    out
}

/// Records as they stand, those in the shape for this client, by id: in
/// chunks of a few hundred, each one read and one expansion.
async fn current_many(ctx: &Ctx, shape: &Shape, keys: &[String]) -> HashMap<String, Record> {
    let mut out = HashMap::new();
    for chunk in keys.chunks(200) {
        let ids = chunk
            .iter()
            .map(|k| Value::String(k.clone()).to_string())
            .collect::<Vec<_>>()
            .join(", ");
        let filter = if shape.filter.trim().is_empty() {
            format!("id in ({ids})")
        } else {
            format!("id in ({ids}) && ({})", shape.filter)
        };
        let query = ListQuery {
            per_page: ListQuery::MAX_PER_PAGE,
            filter: Some(filter),
            ..Default::default()
        };
        let Ok(page) = ctx
            .db
            .list_records(&shape.collection, &query, &ctx.auth)
            .await
        else {
            continue;
        };
        let mut rows = page.items;
        if shape.expand.is_some()
            && crate::expand::expand(
                ctx.db.as_ref(),
                &shape.collection,
                &mut rows,
                &shape.expand_paths,
                &ctx.auth,
            )
            .await
            .is_err()
        {
            continue;
        }
        for row in rows {
            if let Some(id) = row.get("id").and_then(Value::as_str) {
                out.insert(id.to_string(), row);
            }
        }
    }
    out
}

/// A record as it stands, if it is in the shape for this client.
async fn current(ctx: &Ctx, shape: &Shape, key: &str) -> Option<Record> {
    let key = key.replace('"', "");
    let filter = if shape.filter.trim().is_empty() {
        format!("id = \"{key}\"")
    } else {
        format!("id = \"{key}\" && ({})", shape.filter)
    };
    let query = ListQuery {
        per_page: 1,
        filter: Some(filter),
        ..Default::default()
    };
    let mut row = ctx
        .db
        .list_records(&shape.collection, &query, &ctx.auth)
        .await
        .ok()?
        .items
        .into_iter()
        .next()?;
    if shape.expand.is_some() {
        let mut rows = [row];
        crate::expand::expand(
            ctx.db.as_ref(),
            &shape.collection,
            &mut rows,
            &shape.expand_paths,
            &ctx.auth,
        )
        .await
        .ok()?;
        [row] = rows;
    }
    Some(row)
}
