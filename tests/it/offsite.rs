//! Offsite backups against a local S3 stand-in: copied encrypted, only what is new, never deleted; listed,
//! checked, fetched and restored.

use crate::harness::{Server, USER_PASSWORD};
use axum::body::Bytes;
use axum::extract::State;
use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

const ACCESS: &str = "test-access";
const SECRET: &str = "test-secret-do-not-show";
const PASSPHRASE: &str = "correct horse battery staple";

/// S3 as far as offsite backups use it, and as strict as R2 where R2 is strict: every request's signature
/// checked, HEAD answered 501, a multipart upload's parts all one size but the last.
#[derive(Default)]
struct Stand {
    objects: Mutex<BTreeMap<String, Vec<u8>>>,
    uploads: Mutex<HashMap<String, BTreeMap<u32, Vec<u8>>>>,
    /// Every request, `METHOD key`.
    seen: Mutex<Vec<String>>,
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            out.push(u8::from_str_radix(&text[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

fn signed_rightly(method: &Method, uri: &Uri, headers: &HeaderMap, body: &[u8], query: &[(String, String)]) -> bool {
    let auth = headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("");
    let Some(signed) = auth.split("SignedHeaders=").nth(1).and_then(|s| s.split(',').next()) else { return false };
    let names: Vec<String> = signed.split(';').map(str::to_string).collect();
    let pairs: Vec<(String, String)> = names.iter().map(|n| (n.clone(), headers.get(n.as_str()).and_then(|v| v.to_str().ok()).unwrap_or("").to_string())).collect();
    let payload = headers.get("x-amz-content-sha256").and_then(|v| v.to_str().ok()).unwrap_or("");
    if payload != data_encoding::HEXLOWER.encode(&Sha256::digest(body)) {
        return false;
    }
    let date = headers.get("x-amz-date").and_then(|v| v.to_str().ok()).unwrap_or("");
    let bucket = sluurp::s3::Bucket { endpoint: String::new(), bucket: "backups".into(), region: "auto".into(), access_key: ACCESS.into(), secret_key: SECRET.into(), virtual_hosted: false };
    let q: Vec<(&str, &str)> = query.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
    let expected = sluurp::s3::authorization(&bucket, method.as_str(), &decode(uri.path()), &sluurp::s3::canonical_query(&q), &pairs, payload, date);
    expected == auth
}

fn xml(text: String) -> Response {
    ([("content-type", "application/xml")], text).into_response()
}

async fn answer(State(stand): State<Arc<Stand>>, method: Method, uri: Uri, headers: HeaderMap, body: Bytes) -> Response {
    let query: Vec<(String, String)> = uri
        .query()
        .unwrap_or("")
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (decode(k), decode(v))
        })
        .collect();
    let q = |name: &str| query.iter().find(|(k, _)| k == name).map(|(_, v)| v.clone());
    let path = decode(uri.path());
    let key = path.strip_prefix("/backups").unwrap_or("").trim_start_matches('/').to_string();
    stand.seen.lock().unwrap().push(format!("{method} {key}"));
    if method == Method::HEAD {
        return StatusCode::NOT_IMPLEMENTED.into_response();
    }
    if !signed_rightly(&method, &uri, &headers, &body, &query) {
        return (StatusCode::FORBIDDEN, "<Error><Code>SignatureDoesNotMatch</Code></Error>").into_response();
    }
    match method {
        Method::GET if q("list-type").is_some() => {
            let prefix = q("prefix").unwrap_or_default();
            let after = q("continuation-token").unwrap_or_default();
            let objects = stand.objects.lock().unwrap();
            let all: Vec<(&String, usize)> = objects.iter().filter(|(k, _)| k.starts_with(&prefix) && **k > after).map(|(k, v)| (k, v.len())).collect();
            // Three to a page, so continuing a listing is tried.
            let page = &all[..all.len().min(3)];
            let mut out = String::from("<ListBucketResult>");
            for (k, size) in page {
                out.push_str(&format!("<Contents><Key>{k}</Key><Size>{size}</Size></Contents>"));
            }
            if all.len() > 3 {
                out.push_str(&format!("<IsTruncated>true</IsTruncated><NextContinuationToken>{}</NextContinuationToken>", page[2].0));
            } else {
                out.push_str("<IsTruncated>false</IsTruncated>");
            }
            xml(out + "</ListBucketResult>")
        }
        Method::GET => match stand.objects.lock().unwrap().get(&key) {
            Some(bytes) => bytes.clone().into_response(),
            None => StatusCode::NOT_FOUND.into_response(),
        },
        Method::POST if q("uploads").is_some() => {
            let id = format!("up{}", stand.uploads.lock().unwrap().len() + 1);
            stand.uploads.lock().unwrap().insert(id.clone(), BTreeMap::new());
            xml(format!("<InitiateMultipartUploadResult><UploadId>{id}</UploadId></InitiateMultipartUploadResult>"))
        }
        Method::PUT if q("uploadId").is_some() => {
            let n: u32 = q("partNumber").unwrap().parse().unwrap();
            stand.uploads.lock().unwrap().get_mut(&q("uploadId").unwrap()).unwrap().insert(n, body.to_vec());
            ([("etag", format!("\"etag-{n}\""))], "").into_response()
        }
        Method::POST if q("uploadId").is_some() => {
            let parts = stand.uploads.lock().unwrap().remove(&q("uploadId").unwrap()).unwrap();
            let sizes: Vec<usize> = parts.values().map(Vec::len).collect();
            if sizes[..sizes.len() - 1].iter().any(|s| *s != sizes[0] || *s < 5 << 20) {
                return (StatusCode::BAD_REQUEST, "<Error><Code>InvalidPart</Code></Error>").into_response();
            }
            stand.objects.lock().unwrap().insert(key, parts.into_values().flatten().collect());
            xml("<CompleteMultipartUploadResult/>".into())
        }
        Method::PUT => {
            stand.objects.lock().unwrap().insert(key, body.to_vec());
            StatusCode::OK.into_response()
        }
        Method::DELETE if q("uploadId").is_some() => StatusCode::NO_CONTENT.into_response(),
        _ => StatusCode::METHOD_NOT_ALLOWED.into_response(),
    }
}

async fn stand() -> (Arc<Stand>, String) {
    let stand = Arc::new(Stand::default());
    let app = axum::Router::new().fallback(answer).layer(axum::extract::DefaultBodyLimit::disable()).with_state(stand.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (stand, format!("http://{addr}"))
}

fn keys() {
    let dir = std::env::temp_dir().join(format!("sluurp-offsite-key-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    sluurp::config::set_key_dir(&dir);
}

fn settings(endpoint: &str, prefix: &str) -> sluurp::offsite::Settings {
    sluurp::offsite::Settings {
        enabled: true,
        endpoint: endpoint.into(),
        bucket: "backups".into(),
        prefix: prefix.into(),
        access_key_id: ACCESS.into(),
        secret_access_key: SECRET.into(),
        passphrase: PASSPHRASE.into(),
        ..Default::default()
    }
}

/// Polled until the job the server runs after answering is done: the status then.
async fn settled(admin: &crate::harness::Client) -> Value {
    for _ in 0..600 {
        let (_, state) = admin.get("/api/backups/offsite").await;
        if state["running"].is_null() {
            return state["status"].clone();
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("the offsite job never finished");
}

#[tokio::test]
async fn backups_are_copied_offsite_encrypted_only_what_is_new_and_come_back() {
    keys();
    let (bucket, endpoint) = stand().await;
    let s = Server::start().await;
    s.seed_school().await;
    let admin = s.admin();

    let (status, saved) = admin
        .put("/api/backups/offsite", &json!({ "enabled": true, "endpoint": endpoint, "bucket": "backups", "prefix": "/school/", "accessKeyId": ACCESS, "secretAccessKey": SECRET, "passphrase": PASSPHRASE }))
        .await;
    assert_eq!(status, 200, "{saved}");
    let (_, read) = admin.get("/api/backups/offsite").await;
    for said in [saved.to_string(), read.to_string()] {
        assert!(!said.contains(SECRET) && !said.contains(PASSPHRASE), "secrets never come back out: {said}");
    }
    assert_eq!(read["settings"]["hasSecret"], true);
    assert_eq!(read["settings"]["usable"], true);
    let kept = s.control().await.setting(sluurp::offsite::SETTING).await.unwrap().unwrap();
    assert!(!kept.contains(SECRET) && !kept.contains(PASSPHRASE) && kept.contains("ENC("), "kept encrypted: {kept}");

    // A backup of before LTX (page packs), older than the rest: let go, and no reason to copy nothing else.
    let packs = s.snapshots_dir().join("2020-01-01T00-00-00-000000000Z-manual");
    std::fs::create_dir_all(&packs).unwrap();
    std::fs::write(packs.join("default.index"), b"old").unwrap();
    std::fs::write(packs.join("default.pack"), b"old").unwrap();

    // The first copy: everything.
    let (_, first) = admin.post("/api/backups", &json!({})).await;
    let first = first["name"].as_str().unwrap().to_string();
    assert_eq!(admin.post("/api/backups/offsite/copy", &json!({})).await.0, 202);
    let status = settled(&admin).await;
    assert_eq!(status["copy"]["ok"], true, "{status}");
    assert!(status["last_copied"].is_string(), "{status}");
    assert!(!packs.exists(), "the page packs are let go");

    let objects = bucket.objects.lock().unwrap().clone();
    assert!(objects.contains_key("school/sluurp-offsite.json"));
    assert!(objects.contains_key(&format!("school/{first}/manifest")));
    for (key, bytes) in &objects {
        assert!(key.starts_with("school/"), "{key}");
        assert!(!key.contains("default"), "names say nothing of what they hold: {key}");
        let seen = |text: &[u8]| bytes.windows(text.len()).any(|w| w == text);
        assert!(!seen(b"SQLite format 3") && !seen(b"springfield") && !seen(PASSPHRASE.as_bytes()), "{key} is not encrypted");
    }

    // A small change, then a backup taken and copied in one go: only the pages that changed are sent.
    let (status, made) = admin
        .post("/api/collections/users/records", &json!({ "org": "springfieldes", "email": "ralph@springfield.k12.us", "password": USER_PASSWORD }))
        .await;
    assert_eq!(status, 201, "{made}");
    assert_eq!(admin.post("/api/backups/offsite/copy", &json!({ "take": true })).await.0, 202);
    assert_eq!(settled(&admin).await["copy"]["ok"], true);
    let (_, list) = admin.get("/api/backups/offsite/list").await;
    let items = list["items"].as_array().unwrap();
    assert_eq!(items.len(), 2, "{list}");
    let second = items[0]["name"].as_str().unwrap().to_string();
    assert_eq!(items[1]["name"], first.as_str());
    assert!(items[0]["stored"].as_u64().unwrap() < items[1]["stored"].as_u64().unwrap() / 2, "the second sends little: {list}");
    assert_eq!(items[0]["bytes"], items[1]["bytes"], "and restores whole");

    // Deleting here deletes nothing offsite; copying again sends nothing.
    assert_eq!(admin.delete(&format!("/api/backups/{first}")).await, 204);
    assert_eq!(admin.post("/api/backups/offsite/copy", &json!({})).await.0, 202);
    let status = settled(&admin).await;
    assert_eq!(status["copy"]["message"], "nothing new to copy", "{status}");
    assert_eq!(admin.get("/api/backups/offsite/list").await.1["items"].as_array().unwrap().len(), 2);
    assert!(!bucket.seen.lock().unwrap().iter().any(|r| r.starts_with("DELETE") || r.starts_with("HEAD")), "never a DELETE, nor the HEAD R2 refuses");

    // Checked: whole; then a byte changed in the bucket is found.
    assert_eq!(admin.post("/api/backups/offsite/verify", &json!({})).await.0, 202);
    let status = settled(&admin).await;
    assert_eq!(status["verify"]["ok"], true, "{status}");
    let biggest = objects.iter().max_by_key(|(_, v)| v.len()).map(|(k, _)| k.clone()).unwrap();
    bucket.objects.lock().unwrap().get_mut(&biggest).unwrap()[100] ^= 1;
    assert_eq!(admin.post("/api/backups/offsite/verify", &json!({})).await.0, 202);
    let status = settled(&admin).await;
    assert_eq!(status["verify"]["ok"], false, "{status}");
    assert!(status["verify"]["message"].as_str().unwrap().contains("does not open"), "{status}");
    bucket.objects.lock().unwrap().get_mut(&biggest).unwrap()[100] ^= 1;

    // Fetched: refused while here; once deleted here, it comes back, its pages from the first (deleted here
    // too) read from offsite.
    assert_eq!(admin.post("/api/backups/offsite/fetch", &json!({ "name": second })).await.0, 409);
    assert_eq!(admin.delete(&format!("/api/backups/{second}")).await, 204);
    assert_eq!(admin.post("/api/backups/offsite/fetch", &json!({ "name": second })).await.0, 202);
    let status = settled(&admin).await;
    assert_eq!(status["fetch"]["ok"], true, "{status}");
    let (_, here) = admin.get("/api/backups").await;
    assert!(here["items"].as_array().unwrap().iter().any(|b| b["name"] == second.as_str()), "{here}");
    let (status, db, _) = admin.download(&format!("/api/backups/{second}/default.db")).await;
    assert_eq!(status, 200);
    let copy = std::env::temp_dir().join(format!("sluurp-offsite-fetched-{}.db", std::process::id()));
    std::fs::write(&copy, &db).unwrap();
    let ralph: i64 = rusqlite::Connection::open(&copy).unwrap().query_row("SELECT count(*) FROM _users WHERE email = 'ralph@springfield.k12.us'", [], |r| r.get(0)).unwrap();
    let _ = std::fs::remove_file(&copy);
    assert_eq!(ralph, 1, "the fetched backup has what was written before it");

    // The scheduled backup copies too, when offsite is on.
    let (status, run) = admin.post("/api/crons/backup/run", &json!({})).await;
    assert_eq!(status, 200, "{run}");
    assert!(run["ok"] == true && run["message"].as_str().unwrap().contains("offsite: copied"), "{run}");
    assert_eq!(admin.get("/api/backups/offsite/list").await.1["items"].as_array().unwrap().len(), 3);

    // Another passphrase opens nothing, and says so.
    admin.put("/api/backups/offsite", &json!({ "passphrase": "another one" })).await;
    let (status, refused) = admin.get("/api/backups/offsite/list").await;
    assert_eq!(status, 400, "{refused}");
    assert!(refused.to_string().contains("passphrase does not open"), "{refused}");
}

/// As on a new machine: nothing but the settings (the environment's, there) and the bucket; `sluurp restore
/// latest --from-offsite` is this. Also a backup from before packs (a whole database), big enough to be sent
/// in parts.
#[tokio::test]
async fn a_new_machine_restores_from_offsite_alone() {
    keys();
    let (bucket, endpoint) = stand().await;
    let old = std::env::temp_dir().join(format!("sluurp-offsite-old-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&old);
    let backup = old.join("snapshots").join("2026-10-01T03-00-00Z-scheduled");
    std::fs::create_dir_all(&backup).unwrap();
    {
        let conn = rusqlite::Connection::open(backup.join("default.db")).unwrap();
        conn.execute_batch("CREATE TABLE t (v BLOB)").unwrap();
        // Bytes that do not compress (xorshift): more than one 16 MiB part.
        let mut x = 0x9E37_79B9_7F4A_7C15u64;
        for _ in 0..20 {
            let blob: Vec<u8> = (0..1 << 20)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    x as u8
                })
                .collect();
            conn.execute("INSERT INTO t VALUES (?1)", [blob]).unwrap();
        }
    }
    let remote = sluurp::offsite::Remote::open(&settings(&endpoint, ""), true).await.unwrap();
    let copied = sluurp::offsite::copy(&remote, &old.join("snapshots"), "2026-10-01T03:05:00Z").await.unwrap();
    assert_eq!(copied.backups, vec!["2026-10-01T03-00-00Z-scheduled".to_string()]);
    assert!(bucket.uploads.lock().unwrap().is_empty() && bucket.seen.lock().unwrap().iter().any(|r| r.starts_with("POST")), "sent in parts");

    let fresh = std::env::temp_dir().join(format!("sluurp-offsite-new-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&fresh);
    std::fs::create_dir_all(&fresh).unwrap();
    let remote = sluurp::offsite::Remote::open(&settings(&endpoint, ""), false).await.unwrap();
    assert!(sluurp::offsite::verify(&remote, Some("latest")).await.unwrap().problems.is_empty());
    let (name, projects) = sluurp::offsite::fetch(&remote, &fresh.join("snapshots"), "latest").await.unwrap();
    assert_eq!((name.as_str(), projects), ("2026-10-01T03-00-00Z-scheduled", vec!["default".to_string()]));
    sluurp::backups::restore(&fresh, &name, None).unwrap();
    let restored = std::fs::read(fresh.join("default.db")).unwrap();
    assert_eq!(restored, std::fs::read(backup.join("default.db")).unwrap(), "byte for byte");

    // A bucket with nothing of Sluurp's has no backups, rather than a key made for it.
    let elsewhere = sluurp::offsite::Remote::open(&settings(&endpoint, "elsewhere"), false).await;
    assert!(matches!(elsewhere, Err(sluurp::error::Error::NotFound(_))));
    let _ = std::fs::remove_dir_all(&old);
    let _ = std::fs::remove_dir_all(&fresh);
}
