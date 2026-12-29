//! Uploads for `file` fields.
//!
//! The column stores a filename; the bytes live on disk under
//! `<data dir>/storage/<project>/<collection>/<record id>/<field>/<name>`.
//!
//! Permission is never decided here. An upload goes through `update_record`
//! and a download through `get_record`, so the collection's update and view
//! rules apply exactly as they do to any other write or read.

use crate::api::Ctx;
use crate::error::{Error, Result};
use crate::schema::FieldType;
use crate::storage::Record;
use axum::Json;
use axum::body::Body;
use axum::extract::{Multipart, Path, Query};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use std::path::PathBuf;

/// Upload ceiling per file. Generous for documents and photos, small enough
/// that a single request cannot exhaust memory.
pub const MAX_UPLOAD_BYTES: usize = 32 * 1024 * 1024;

/// Reduce a browser-supplied filename to something safe to join onto a path.
///
/// Anything outside a conservative charset becomes `_`, every path separator
/// and `..` is discarded by taking the final component only, and the result is
/// length-capped. A name that reduces to nothing gets a neutral default.
/// The name an upload is kept under: its own, with a short random suffix (`note_k3x9q2w1ab.txt`). A file replaced
/// is a new name, so no copy of the old one (another node's, a bucket's, a browser's) is served for it.
fn stored_name(name: &str) -> String {
    const LETTERS: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
    let suffix: String = (0..10).map(|_| LETTERS[rand::random::<u32>() as usize % LETTERS.len()] as char).collect();
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => format!("{stem}_{suffix}.{ext}"),
        _ => format!("{name}_{suffix}"),
    }
}

fn safe_filename(raw: &str) -> String {
    let base = raw
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .trim_matches('.')
        .trim();

    let cleaned: String = base
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-') {
                c
            } else {
                '_'
            }
        })
        .take(96)
        .collect();

    if cleaned.is_empty() || cleaned.chars().all(|c| c == '.') {
        "upload".to_string()
    } else {
        cleaned
    }
}

/// How many characters of the id each directory level takes.
///
/// Two levels of two characters. Ids are base-36, so each level fans out to
/// 1296 ways and the pair to about 1.7 million — roughly six files per leaf
/// at ten million files, which is nothing, while a single level would leave
/// 7700 entries in each and no levels would leave ten million in one.
const SHARD_WIDTH: usize = 2;
const SHARD_DEPTH: usize = 2;

/// Spread one record's directory across a fan of subdirectories.
///
/// # Why this is not a flat directory
///
/// A directory is a data structure with a cost, and every filesystem has a
/// point where it stops being cheap: ext4's htree degrades on `readdir`, XFS
/// slows on insert, and NTFS becomes unusable long before either. A drive
/// with a million files in `storage/<project>/files/` is one `ls` away from
/// hanging a terminal, and a backup tool that stats the directory pays for
/// all of it at once.
///
/// Fanning out on the id fixes this without an index: the path is computed
/// from the id, so finding a file is still one `open` with no lookup, and no
/// directory holds more than a few thousand entries at any believable scale.
/// It is what object stores do.
///
/// # Why the id and not a hash
///
/// A hash would spread more evenly, and would cost a lookup: the bytes would
/// have to be read before their own path was known, and a rename would move
/// the file. Sluurp's ids are already random rather than sequential, so they
/// spread evenly on their own — which is the property that makes this work,
/// and the reason this would be wrong for an auto-incrementing key, where
/// every file written in the same week would land in the same bucket.
fn shards(id: &str) -> Vec<String> {
    // Padded, so a short or hand-written id still produces the same shape of
    // path rather than a shallower one that a later lookup would miss.
    let padded = format!("{id:_<width$}", width = SHARD_WIDTH * SHARD_DEPTH);
    let chars: Vec<char> = padded.chars().collect();
    (0..SHARD_DEPTH)
        .map(|level| {
            chars[level * SHARD_WIDTH..(level + 1) * SHARD_WIDTH]
                .iter()
                .collect()
        })
        .collect()
}

/// Directory holding one field's file for one record.
///
/// Where a file is *written*. Reads go through [`existing_field_dir`], which
/// also knows about the flat layout this replaced.
fn field_dir(ctx: &Ctx, collection: &str, id: &str, field: &str) -> PathBuf {
    let mut path = ctx.projects.files_dir(&ctx.project).join(collection);
    for shard in shards(id) {
        path = path.join(shard);
    }
    path.join(id).join(field)
}

/// The flat layout: `<collection>/<id>/<field>`, as it was before sharding.
fn legacy_field_dir(ctx: &Ctx, collection: &str, id: &str, field: &str) -> PathBuf {
    ctx.projects
        .files_dir(&ctx.project)
        .join(collection)
        .join(id)
        .join(field)
}

/// Where this field's file actually is, whichever layout wrote it.
///
/// Reads and deletes go through here so that sharding is not a migration
/// somebody has to run before their existing files can be opened again. A
/// deployment upgrades, keeps serving what it already has, and writes
/// everything new into the fan.
///
/// The fallback is a `stat` on a path that does not exist, in the case that
/// matters least — a file written before the upgrade. It can be deleted once
/// no deployment holds flat directories, and the way to get there is to move
/// them, not to wait.
fn existing_field_dir(ctx: &Ctx, collection: &str, id: &str, field: &str) -> PathBuf {
    let sharded = field_dir(ctx, collection, id, field);
    if sharded.exists() {
        return sharded;
    }
    let flat = legacy_field_dir(ctx, collection, id, field);
    if flat.exists() { flat } else { sharded }
}

/// Confirm the field exists and is actually a file field.
async fn check_field(ctx: &Ctx, collection: &str, field: &str) -> Result<()> {
    let coll = ctx.db.get_collection(collection).await?;
    match coll.field(field) {
        Some(f) if f.field_type == FieldType::File => Ok(()),
        Some(_) => Err(Error::bad(format!("{field:?} is not a file field"))),
        None => Err(Error::NotFound(format!("field {collection}.{field}"))),
    }
}

pub async fn upload(
    ctx: Ctx,
    Path((collection, id, field)): Path<(String, String, String)>,
    mut multipart: Multipart,
) -> Result<Json<Record>> {
    check_field(&ctx, &collection, &field).await?;

    let mut filename = None;
    let mut bytes = None;
    let mut content_type: Option<String> = None;
    while let Some(part) = multipart
        .next_field()
        .await
        .map_err(|e| Error::bad(format!("malformed upload: {e}")))?
    {
        if part.name() != Some("file") {
            continue;
        }
        filename = part.file_name().map(safe_filename).map(|n| stored_name(&n));
        // Kept for the browser: a list of stored files is much more useful
        // when it can say which of them are images.
        content_type = part.content_type().map(|t| t.to_string());
        let data = part
            .bytes()
            .await
            .map_err(|e| Error::bad(format!("reading upload: {e}")))?;
        if data.len() > MAX_UPLOAD_BYTES {
            return Err(Error::bad(format!(
                "file exceeds the {} MiB limit",
                MAX_UPLOAD_BYTES / 1024 / 1024
            )));
        }
        bytes = Some(data);
        break;
    }

    let (Some(name), Some(data)) = (filename, bytes) else {
        return Err(Error::bad("expected a multipart part named \"file\""));
    };

    // The budget, checked before anything is written and before the rule is
    // evaluated — refusing for space is not a permission question, and
    // running the write first would mean a record pointing at a file that
    // was never stored.
    //
    // Whatever this field already holds is credited back, because it is
    // about to be replaced: re-uploading a photo over a slightly larger one
    // must not be refused by a project that is exactly full, since the net
    // change is negative.
    let replacing = ctx
        .db
        .file_at(&collection, &id, &field)
        .await?
        .map(|f| f.bytes)
        .unwrap_or(0);
    crate::quota::check(&ctx, data.len() as u64, replacing).await?;

    // Record the filename first: this is the step that enforces the update
    // rule, so an upload the caller is not allowed to make never touches disk.
    let mut patch = Record::new();
    patch.insert(field.clone(), Value::String(name.clone()));
    let record = ctx
        .db
        .update_record(&collection, &id, patch, &ctx.auth)
        .await?;

    store(&ctx, &collection, &id, &field, &name, &data, content_type).await?;
    Ok(Json(record))
}

/// A file's bytes kept as the field's (the record already names it): on disk, in the bucket and the swarm when
/// there are, then in the ledger. On failure the field is cleared rather than left pointing at nothing.
async fn store(ctx: &Ctx, collection: &str, id: &str, field: &str, name: &str, data: &[u8], content_type: Option<String>) -> Result<()> {
    let (collection, id, field, name) = (collection.to_string(), id.to_string(), field.to_string(), name.to_string());
    // The file it replaces, out of the bucket and the swarm too: only the disk was cleared before, and every
    // replaced file stayed in both for good.
    if let Ok(Some(old)) = ctx.db.file_at(&collection, &id, &field).await
        && old.name != name
    {
        if let Some(bucket) = crate::s3::configured() {
            let _ = bucket.delete(&crate::s3::key(&ctx.project, &collection, &id, &field, &old.name)).await;
        }
        if let Some(node) = crate::swarm::files::node() {
            let _ = node.forget_file(&crate::s3::key(&ctx.project, &collection, &id, &field, &old.name)).await;
        }
    }
    let sha256 = crate::storage::migrations::sha256_hex(data);
    let same = ctx.db.file_like(&sha256, content_type.as_deref()).await.ok().flatten();
    let dir = field_dir(&ctx, &collection, &id, &field);
    let previous = legacy_field_dir(&ctx, &collection, &id, &field);
    let write = (|| -> std::io::Result<()> {
        // One file per field: clear whatever was there before, including a
        // flat directory from before sharding — otherwise replacing an old
        // file would leave the old bytes on disk for ever.
        if dir.exists() {
            std::fs::remove_dir_all(&dir)?;
        }
        if previous != dir && previous.exists() {
            std::fs::remove_dir_all(&previous)?;
        }
        std::fs::create_dir_all(&dir)?;
        // The same bytes and type stored already: linked, so they are on disk once.
        if let Some(same) = &same
            && std::fs::hard_link(field_dir(ctx, &same.collection, &same.record, &same.field).join(&same.name), dir.join(&name)).is_ok()
        {
            return Ok(());
        }
        std::fs::write(dir.join(&name), data)
    })();
    // Into the bucket as well, when there is one: that is where the file
    // lives, and this directory is only this server's copy of it.
    let write = match (write, crate::s3::configured()) {
        (Ok(()), Some(bucket)) => bucket
            .put(
                &crate::s3::key(&ctx.project, &collection, &id, &field, &name),
                data.to_vec(),
                content_type.as_deref(),
            )
            .await
            .map_err(|e| {
                let _ = std::fs::remove_dir_all(&dir);
                std::io::Error::other(e.to_string())
            }),
        (other, _) => other,
    };
    // In a swarm, on as many nodes as it keeps copies, before the upload is answered.
    let write = match (write, crate::swarm::files::node()) {
        (Ok(()), Some(node)) => node
            .put_file(&crate::s3::key(&ctx.project, &collection, &id, &field, &name), data)
            .await
            .map_err(|e| std::io::Error::other(format!("{e:#}"))),
        (other, _) => other,
    };

    if let Err(e) = write {
        // Put the column back rather than leaving it pointing at nothing.
        let mut revert = Record::new();
        revert.insert(field.clone(), Value::Null);
        let _ = ctx
            .db
            .update_record(&collection, &id, revert, &crate::auth::Auth::superuser())
            .await;
        return Err(Error::Other(anyhow::anyhow!(
            "storing {}: {e}",
            dir.display()
        )));
    }

    // The ledger last, once the bytes are actually there. A row written
    // before the write would charge somebody for a file that does not exist
    // if the disk were full or read-only.
    ctx.db
        .put_file(&crate::quota::StoredFile {
            id: ctx.sys.ids.new_id(),
            collection: collection.clone(),
            record: id.clone(),
            field: field.clone(),
            name: name.clone(),
            bytes: data.len() as u64,
            content_type: content_type.clone(),
            created_at: ctx.sys.clock.now(),
            owner: if ctx.auth.superuser {
                String::new()
            } else {
                ctx.auth.id.clone().unwrap_or_default()
            },
            sha256,
        })
        .await?;

    Ok(())
}

/// `POST /api/collections/{name}/records` as `multipart/form-data`: the record and its files in one request — the
/// fields as JSON in a part named `data`, each file in a part named for its field. So a required file field is
/// there when the record is made (made first and uploaded after, it would be refused). Rules, hooks and realtime
/// as any create; the files kept after it, the record taken back if they cannot be.
pub async fn create_with_files(ctx: Ctx, collection: String, mut multipart: Multipart) -> Result<(axum::http::StatusCode, Json<Record>)> {
    let mut body = Record::new();
    let mut files: Vec<(String, String, Option<String>, axum::body::Bytes)> = Vec::new();
    while let Some(part) = multipart.next_field().await.map_err(|e| Error::bad(format!("malformed upload: {e}")))? {
        let field = part.name().unwrap_or("").to_string();
        if field == "data" {
            let text = part.text().await.map_err(|e| Error::bad(format!("reading the record: {e}")))?;
            let v: Value = serde_json::from_str(&text).map_err(|e| Error::bad(format!("the record is not JSON: {e}")))?;
            body.extend(v.as_object().cloned().ok_or_else(|| Error::bad("the record is a JSON object"))?);
            continue;
        }
        check_field(&ctx, &collection, &field).await?;
        let name = part.file_name().map(safe_filename).map(|n| stored_name(&n)).ok_or_else(|| Error::bad(format!("{field}: a file, with its name")))?;
        let content_type = part.content_type().map(|t| t.to_string());
        let data = part.bytes().await.map_err(|e| Error::bad(format!("reading upload: {e}")))?;
        if data.len() > MAX_UPLOAD_BYTES {
            return Err(Error::bad(format!("file exceeds the {} MiB limit", MAX_UPLOAD_BYTES / 1024 / 1024)));
        }
        files.push((field, name, content_type, data));
    }
    for (field, name, _, _) in &files {
        body.insert(field.clone(), Value::String(name.clone()));
    }
    crate::quota::check(&ctx, files.iter().map(|f| f.3.len() as u64).sum(), 0).await?;
    let (status, Json(record)) = crate::api::create_record(axum::extract::State(ctx.state.clone()), ctx.clone(), Path(collection.clone()), Json(body)).await?;
    let id = record.get("id").and_then(Value::as_str).unwrap_or_default().to_string();
    for (field, name, content_type, data) in &files {
        if let Err(e) = store(&ctx, &collection, &id, field, name, data, content_type.clone()).await {
            let _ = ctx.db.delete_record(&collection, &id, &crate::auth::Auth::superuser()).await;
            return Err(e);
        }
    }
    Ok((status, Json(record)))
}

/// What this project is storing, and what it is allowed.
pub async fn usage_of(ctx: &Ctx) -> Result<crate::quota::Usage> {
    Ok(crate::quota::Usage {
        used: ctx.db.files_total().await?,
        quota: ctx.db.storage_quota().await?,
    })
}

/// How long a browser may reuse a file without asking again.
///
/// A file field holds one file per record and replacing it changes the ETag,
/// so a stale copy is corrected on the next revalidation rather than being
/// served indefinitely. An hour keeps a gallery from re-fetching on every
/// navigation without making a correction take a day to land.
const CACHE_CONTROL: &str = "public, max-age=3600, must-revalidate";

/// `GET /api/files/{collection}/{id}/{field}/info`: what is known of a record's file: its name, size and type, when
/// it was uploaded and by whom (`owner`, a user's id; empty for a superuser's or an older file). Seen by whoever may
/// see the record, as the file itself.
pub async fn info(ctx: Ctx, Path((collection, id, field)): Path<(String, String, String)>) -> Result<Json<Value>> {
    check_field(&ctx, &collection, &field).await?;
    let record = ctx.db.get_record(&collection, &id, &ctx.auth).await?;
    let name = record
        .get(&field)
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::NotFound(format!("no file in {collection}/{id}/{field}")))?;
    let file = ctx.db.file_at(&collection, &id, &field).await?.filter(|f| f.name == name);
    Ok(Json(json!({
        "name": name,
        "bytes": file.as_ref().map(|f| f.bytes),
        "contentType": file.as_ref().and_then(|f| f.content_type.clone()),
        "uploadedAt": file.as_ref().map(|f| f.created_at.clone()),
        "uploadedBy": file.as_ref().map(|f| f.owner.clone()).filter(|o| !o.is_empty()),
    })))
}

pub async fn download(
    ctx: Ctx,
    Path((collection, id, field)): Path<(String, String, String)>,
    Query(query): Query<std::collections::HashMap<String, String>>,
    headers: HeaderMap,
) -> Result<Response> {
    check_field(&ctx, &collection, &field).await?;

    // Reading the record is what applies the view rule; a caller who cannot
    // see the record gets the same 404 they would from the records API. A
    // transform is applied to bytes the caller was already allowed to read.
    let record = ctx.db.get_record(&collection, &id, &ctx.auth).await?;
    let name = record
        .get(&field)
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| Error::NotFound(format!("no file in {collection}/{id}/{field}")))?;

    let path = existing_field_dir(&ctx, &collection, &id, &field).join(safe_filename(name));
    // Not here, but on another node of the swarm: fetched once, and served from disk after.
    if !path.exists()
        && let Some(node) = crate::swarm::files::node()
        && let Some(bytes) = node
            .get_file(&crate::s3::key(&ctx.project, &collection, &id, &field, name))
            .await
            .map_err(|e| Error::Other(anyhow::anyhow!("{e:#}")))?
    {
        let dir = field_dir(&ctx, &collection, &id, &field);
        std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(dir.join(safe_filename(name)), &bytes))
            .map_err(|e| Error::Other(anyhow::anyhow!("caching {collection}/{id}/{field}: {e}")))?;
    }
    // Not here, but in the bucket: another server took the upload, or this
    // one's copy was cleared. Fetched once, and served from disk after.
    if !path.exists()
        && let Some(bucket) = crate::s3::configured()
        && let Some(bytes) = bucket
            .get(&crate::s3::key(
                &ctx.project,
                &collection,
                &id,
                &field,
                name,
            ))
            .await?
    {
        let dir = field_dir(&ctx, &collection, &id, &field);
        std::fs::create_dir_all(&dir)
            .and_then(|_| std::fs::write(dir.join(safe_filename(name)), &bytes))
            .map_err(|e| Error::Other(anyhow::anyhow!("caching {collection}/{id}/{field}: {e}")))?;
    }
    let path = existing_field_dir(&ctx, &collection, &id, &field).join(safe_filename(name));
    let transform = crate::media::Transform::from_query(&query)?;

    // A transform asked of something that is not an image is a mistake worth
    // reporting: silently returning the original would look like it worked.
    let wants_transform = !transform.is_identity();
    if wants_transform && !crate::media::is_image(name) {
        return Err(Error::bad(format!(
            "{name} is not an image, so it cannot be resized or converted"
        )));
    }

    let (bytes, mime, etag) = if wants_transform {
        let rendered = crate::media::render(
            path.clone(),
            ctx.projects.files_dir(&ctx.project),
            transform,
        )
        .await?;
        (rendered.bytes, rendered.mime.to_string(), rendered.etag)
    } else {
        let etag = crate::media::original_etag(&path)?;
        // The body is not read until the revalidation has had its chance, so
        // a 304 costs a `stat` rather than a file read.
        if matches_etag(&headers, &etag) {
            return Ok(not_modified(&etag));
        }
        let bytes = std::fs::read(&path)
            .map_err(|_| Error::NotFound(format!("file {collection}/{id}/{field}")))?;
        let mime = mime_guess::from_path(name).first_or_octet_stream();
        (bytes, mime.as_ref().to_string(), etag)
    };

    if matches_etag(&headers, &etag) {
        return Ok(not_modified(&etag));
    }

    Ok(Response::builder()
        .header(header::CONTENT_TYPE, mime)
        .header(header::ETAG, format!("\"{etag}\""))
        .header(header::CACHE_CONTROL, CACHE_CONTROL)
        // `inline` so a browser can show images directly; the filename is
        // quoted and already sanitised.
        .header(
            header::CONTENT_DISPOSITION,
            format!("inline; filename=\"{name}\""),
        )
        .body(Body::from(bytes))
        .expect("file response is well formed"))
}

/// A stored file's bytes, whoever asks: for a caller that has already
/// decided they may have them — an encrypted file's link, say.
pub async fn bytes_of(
    ctx: &Ctx,
    collection: &str,
    id: &str,
    field: &str,
    name: &str,
) -> Result<Vec<u8>> {
    let path = existing_field_dir(ctx, collection, id, field).join(safe_filename(name));
    if !path.exists()
        && let Some(bucket) = crate::s3::configured()
        && let Some(bytes) = bucket
            .get(&crate::s3::key(&ctx.project, collection, id, field, name))
            .await?
    {
        return Ok(bytes.to_vec());
    }
    std::fs::read(&path).map_err(|_| Error::NotFound(format!("file {collection}/{id}/{field}")))
}

/// Whether the caller already holds these bytes.
fn matches_etag(headers: &HeaderMap, etag: &str) -> bool {
    let Some(value) = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    value
        .split(',')
        .map(|candidate| candidate.trim().trim_start_matches("W/").trim_matches('"'))
        .any(|candidate| candidate == etag || candidate == "*")
}

fn not_modified(etag: &str) -> Response {
    Response::builder()
        .status(StatusCode::NOT_MODIFIED)
        .header(header::ETAG, format!("\"{etag}\""))
        .header(header::CACHE_CONTROL, CACHE_CONTROL)
        .body(Body::empty())
        .expect("not-modified response is well formed")
}

pub async fn remove(
    ctx: Ctx,
    Path((collection, id, field)): Path<(String, String, String)>,
) -> Result<Response> {
    check_field(&ctx, &collection, &field).await?;

    let mut patch = Record::new();
    patch.insert(field.clone(), Value::Null);
    ctx.db
        .update_record(&collection, &id, patch, &ctx.auth)
        .await?;

    release(&ctx, &collection, &id, &field).await?;
    Ok((StatusCode::NO_CONTENT, Json(json!({}))).into_response())
}

/// Give back the bytes and the space one field was holding.
///
/// Both halves, because either alone is a bug with a long fuse: the
/// directory without the ledger row leaves a project paying for a file that
/// is gone, and the ledger row without the directory leaves bytes nothing
/// refers to and nothing will ever clean up.
///
/// Missing in either place is not an error. This runs whenever a file field
/// is cleared, and most of the time there was never a file there.
pub async fn release(ctx: &Ctx, collection: &str, id: &str, field: &str) -> Result<()> {
    if let Some(bucket) = crate::s3::configured()
        && let Some(file) = ctx.db.file_at(collection, id, field).await?
    {
        bucket
            .delete(&crate::s3::key(
                &ctx.project,
                collection,
                id,
                field,
                &file.name,
            ))
            .await?;
    }
    if let Some(node) = crate::swarm::files::node()
        && let Some(file) = ctx.db.file_at(collection, id, field).await?
    {
        node.forget_file(&crate::s3::key(&ctx.project, collection, id, field, &file.name))
            .await
            .map_err(|e| Error::Other(anyhow::anyhow!("{e:#}")))?;
    }
    ctx.db.forget_file(collection, id, field).await?;

    // Both layouts, not whichever one is there: a record written before the
    // upgrade and replaced after it has a directory in each, and removing
    // only one leaves bytes that nothing refers to and nothing will collect.
    for dir in [
        field_dir(ctx, collection, id, field),
        legacy_field_dir(ctx, collection, id, field),
    ] {
        if dir.exists() {
            std::fs::remove_dir_all(&dir)
                .map_err(|e| Error::Other(anyhow::anyhow!("removing {}: {e}", dir.display())))?;
        }
    }
    Ok(())
}

/// Release every file field a patch just emptied.
///
/// A file field is cleared by writing `null` to it like any other column,
/// and until this existed that left the bytes on disk and the space counted
/// against the project for ever. Quotas made the leak visible; it was always
/// a leak.
pub async fn release_cleared(ctx: &Ctx, collection: &str, id: &str, patch: &Record) {
    let Ok(coll) = ctx.db.get_collection(collection).await else {
        return;
    };
    for (name, value) in patch {
        let Some(f) = coll.field(name) else { continue };
        if f.field_type != FieldType::File {
            continue;
        }
        let emptied = match value {
            Value::Null => true,
            Value::String(s) => s.is_empty(),
            _ => false,
        };
        if emptied {
            // Best effort: the record has already been updated and the
            // caller is owed their answer. A row left behind is corrected
            // the next time something is written to that place.
            let _ = release(ctx, collection, id, name).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_is_spread_across_a_fan_of_directories() {
        assert_eq!(shards("126bcct6q5rpacz"), ["12", "6b"]);
        assert_eq!(shards("vzguh4h21xn8ayz"), ["vz", "gu"]);

        // Each level is decided by its own slice of the id, so two records
        // sharing a prefix share the outer directory and part below it. That
        // is the fan working, not a collision.
        assert_eq!(shards("abxxxxxxxxxxxxx")[0], shards("abyyyyyyyyyyyyy")[0]);
        assert_ne!(shards("abxxxxxxxxxxxxx")[1], shards("abyyyyyyyyyyyyy")[1]);
        assert_ne!(shards("abxxxxxxxxxxxxx")[0], shards("acxxxxxxxxxxxxx")[0]);
    }

    #[test]
    fn a_short_id_still_has_the_full_shape() {
        // Padded rather than truncated: a path with fewer levels is a path a
        // later lookup computes differently and does not find.
        assert_eq!(shards("ab").len(), SHARD_DEPTH);
        assert_eq!(shards("").len(), SHARD_DEPTH);
        assert_eq!(shards("a"), ["a_", "__"]);
    }

    #[test]
    fn a_safe_filename_cannot_climb_out_of_its_directory() {
        assert_eq!(safe_filename("../../etc/passwd"), "passwd");
        assert_eq!(safe_filename("C:\\windows\\system32\\cmd.exe"), "cmd.exe");
        assert_eq!(safe_filename("..."), "upload");
        assert_eq!(safe_filename(""), "upload");
    }
}
