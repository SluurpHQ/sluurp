//! S3-compatible object storage, for uploaded files (and offsite backups, see `offsite`).
//!
//! Files are kept on the disk beside the database, which is right for one
//! server and wrong for two: the second one does not have what the first was
//! sent. With a bucket configured, every upload is also put in the bucket, and
//! a file this server does not have on disk is fetched from the bucket the
//! first time it is asked for. The bucket is then where the files are; the
//! directory is a cache of it, which image transforms keep working against.
//!
//! Any S3-compatible service will do — AWS, Cloudflare R2, MinIO, Backblaze,
//! Wasabi — configured from the environment, because credentials belong
//! there rather than in a project's settings:
//!
//! ```text
//! SLUURP_S3_BUCKET=school-files
//! SLUURP_S3_ENDPOINT=https://<account>.r2.cloudflarestorage.com   # default: AWS
//! SLUURP_S3_REGION=auto                                          # default: us-east-1
//! SLUURP_S3_ACCESS_KEY_ID=...
//! SLUURP_S3_SECRET_ACCESS_KEY=...
//! SLUURP_S3_VIRTUAL_HOSTED=1   # bucket.endpoint/key rather than endpoint/bucket/key
//! ```
//!
//! Requests are signed with AWS Signature Version 4, here, in a page of code:
//! an SDK for three calls would be most of a megabyte of dependencies.

use crate::error::{Error, Result};
use sha2::{Digest, Sha256};
use std::sync::OnceLock;

#[derive(Debug, Clone)]
pub struct Bucket {
    pub endpoint: String,
    pub bucket: String,
    pub region: String,
    pub access_key: String,
    pub secret_key: String,
    pub virtual_hosted: bool,
}

/// The bucket from the environment, if one is configured.
pub fn configured() -> Option<&'static Bucket> {
    static BUCKET: OnceLock<Option<Bucket>> = OnceLock::new();
    BUCKET
        .get_or_init(|| {
            let var = |k: &str| std::env::var(k).ok().filter(|v| !v.trim().is_empty());
            let bucket = var("SLUURP_S3_BUCKET")?;
            let region = var("SLUURP_S3_REGION").unwrap_or_else(|| "us-east-1".into());
            let endpoint = var("SLUURP_S3_ENDPOINT").unwrap_or_else(|| format!("https://s3.{region}.amazonaws.com"));
            let found = Bucket {
                endpoint: endpoint.trim_end_matches('/').to_string(),
                bucket,
                region,
                access_key: var("SLUURP_S3_ACCESS_KEY_ID").or_else(|| var("AWS_ACCESS_KEY_ID")).unwrap_or_default(),
                secret_key: var("SLUURP_S3_SECRET_ACCESS_KEY").or_else(|| var("AWS_SECRET_ACCESS_KEY")).unwrap_or_default(),
                virtual_hosted: var("SLUURP_S3_VIRTUAL_HOSTED").is_some_and(|v| v != "0"),
            };
            tracing::info!(bucket = %found.bucket, endpoint = %found.endpoint, "uploaded files are kept in S3");
            Some(found)
        })
        .as_ref()
}

fn hex(bytes: &[u8]) -> String {
    data_encoding::HEXLOWER.encode(bytes)
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    crate::webapi::hmac_sha256(key, data)
}

/// RFC 3986 encoding, as SigV4 wants it; `/` kept in a path.
fn encode(text: &str, path: bool) -> String {
    let mut out = String::new();
    for b in text.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b'/' if path => out.push('/'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// The `Authorization` header for one request. `headers` are lower-case
/// names with their values, and must include `host`, `x-amz-date` and
/// `x-amz-content-sha256`.
pub fn authorization(
    bucket: &Bucket,
    method: &str,
    path: &str,
    query: &str,
    headers: &[(String, String)],
    payload_hash: &str,
    date: &str,
) -> String {
    let mut sorted: Vec<&(String, String)> = headers.iter().collect();
    sorted.sort_by(|a, b| a.0.cmp(&b.0));
    let canonical_headers: String = sorted
        .iter()
        .map(|(k, v)| format!("{k}:{}\n", v.trim()))
        .collect();
    let signed_headers = sorted
        .iter()
        .map(|(k, _)| k.as_str())
        .collect::<Vec<_>>()
        .join(";");
    let canonical = format!(
        "{method}\n{}\n{query}\n{canonical_headers}\n{signed_headers}\n{payload_hash}",
        encode(path, true)
    );
    let day = &date[..8];
    let scope = format!("{day}/{}/s3/aws4_request", bucket.region);
    let to_sign = format!(
        "AWS4-HMAC-SHA256\n{date}\n{scope}\n{}",
        hex(&Sha256::digest(canonical.as_bytes()))
    );
    let key = hmac(
        &hmac(
            &hmac(
                &hmac(
                    format!("AWS4{}", bucket.secret_key).as_bytes(),
                    day.as_bytes(),
                ),
                bucket.region.as_bytes(),
            ),
            b"s3",
        ),
        b"aws4_request",
    );
    let signature = hex(&hmac(&key, to_sign.as_bytes()));
    format!(
        "AWS4-HMAC-SHA256 Credential={}/{scope}, SignedHeaders={signed_headers}, Signature={signature}",
        bucket.access_key
    )
}

impl Bucket {
    /// The URL of a key, and the host and path that were signed.
    fn locate(&self, key: &str) -> (String, String, String) {
        let rest = self
            .endpoint
            .split_once("://")
            .map(|(_, r)| r)
            .unwrap_or(&self.endpoint);
        let scheme = if self.endpoint.starts_with("http://") {
            "http"
        } else {
            "https"
        };
        let key = key.trim_start_matches('/');
        if self.virtual_hosted {
            let host = format!("{}.{rest}", self.bucket);
            let path = format!("/{key}");
            (
                format!("{scheme}://{host}{}", encode(&path, true)),
                host,
                path,
            )
        } else {
            // The bucket itself (for a listing) is `/bucket`, not `/bucket/`.
            let path = if key.is_empty() { format!("/{}", self.bucket) } else { format!("/{}/{key}", self.bucket) };
            (
                format!("{scheme}://{rest}{}", encode(&path, true)),
                rest.to_string(),
                path,
            )
        }
    }

    async fn send(
        &self,
        method: reqwest::Method,
        key: &str,
        body: Vec<u8>,
        content_type: Option<&str>,
    ) -> Result<reqwest::Response> {
        self.send_query(method, key, &[], body, content_type).await
    }

    /// One signed request, with a query (`?list-type=2&prefix=…`) when it has one.
    async fn send_query(
        &self,
        method: reqwest::Method,
        key: &str,
        query: &[(&str, &str)],
        body: Vec<u8>,
        content_type: Option<&str>,
    ) -> Result<reqwest::Response> {
        let (mut url, host, path) = self.locate(key);
        let query = canonical_query(query);
        if !query.is_empty() {
            url = format!("{url}?{query}");
        }
        let date = amz_date(std::time::SystemTime::now());
        let payload = hex(&Sha256::digest(&body));
        let mut headers = vec![
            ("host".to_string(), host),
            ("x-amz-content-sha256".to_string(), payload.clone()),
            ("x-amz-date".to_string(), date.clone()),
        ];
        if let Some(t) = content_type {
            headers.push(("content-type".to_string(), t.to_string()));
        }
        let auth = authorization(self, method.as_str(), &path, &query, &headers, &payload, &date);
        let mut request = client().request(method, url).header("authorization", auth);
        // A body sent is given a minute, and more for a big one (at least 256 KB a second); an answer
        // read, as long as its bytes keep coming.
        if !body.is_empty() {
            request = request.timeout(std::time::Duration::from_secs(60 + body.len() as u64 / 262_144));
        }
        for (k, v) in headers.iter().filter(|(k, _)| k != "host") {
            request = request.header(k, v);
        }
        request
            .body(body)
            .send()
            .await
            .map_err(|e| Error::Other(anyhow::anyhow!("S3: {e}")))
    }

    /// Every key under `prefix`, with its size: ListObjectsV2, a thousand at a time.
    pub async fn list(&self, prefix: &str) -> Result<Vec<(String, u64)>> {
        let mut out = Vec::new();
        let mut token: Option<String> = None;
        loop {
            let mut query = vec![("list-type", "2"), ("prefix", prefix)];
            if let Some(t) = &token {
                query.push(("continuation-token", t));
            }
            let response = self.send_query(reqwest::Method::GET, "", &query, Vec::new(), None).await?;
            let status = response.status();
            let text = response.text().await.map_err(|e| Error::Other(anyhow::anyhow!("S3: {e}")))?;
            if !status.is_success() {
                return Err(Error::Other(anyhow::anyhow!("S3 refused to list {prefix}: {status} {}", error_of(&text))));
            }
            let doc = roxmltree::Document::parse(&text).map_err(|e| Error::Other(anyhow::anyhow!("S3 listing: {e}")))?;
            let child = |n: roxmltree::Node, name: &str| n.children().find(|c| c.has_tag_name(name)).and_then(|c| c.text()).map(str::to_string);
            for item in doc.root_element().children().filter(|n| n.has_tag_name("Contents")) {
                if let Some(key) = child(item, "Key") {
                    out.push((key, child(item, "Size").and_then(|s| s.parse().ok()).unwrap_or(0)));
                }
            }
            let truncated = child(doc.root_element(), "IsTruncated").is_some_and(|t| t == "true");
            token = child(doc.root_element(), "NextContinuationToken");
            if !truncated || token.is_none() {
                return Ok(out);
            }
        }
    }

    /// The object as it arrives, for one too big to hold whole; `None` when there is no such key.
    pub async fn get_stream(&self, key: &str) -> Result<Option<reqwest::Response>> {
        let response = self.send(reqwest::Method::GET, key, Vec::new(), None).await?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !response.status().is_success() {
            return Err(Error::Other(anyhow::anyhow!("S3 refused {key}: {}", response.status())));
        }
        Ok(Some(response))
    }

    /// A multipart upload begun: its id.
    pub async fn start_multipart(&self, key: &str) -> Result<String> {
        let response = self.send_query(reqwest::Method::POST, key, &[("uploads", "")], Vec::new(), None).await?;
        let status = response.status();
        let text = response.text().await.map_err(|e| Error::Other(anyhow::anyhow!("S3: {e}")))?;
        if !status.is_success() {
            return Err(Error::Other(anyhow::anyhow!("S3 refused to begin {key}: {status} {}", error_of(&text))));
        }
        let doc = roxmltree::Document::parse(&text).map_err(|e| Error::Other(anyhow::anyhow!("S3: {e}")))?;
        doc.descendants()
            .find(|n| n.has_tag_name("UploadId"))
            .and_then(|n| n.text())
            .map(str::to_string)
            .ok_or_else(|| Error::Other(anyhow::anyhow!("S3 began {key} without an upload id")))
    }

    /// Part `number` (from 1) of an upload: its ETag, which completing it names.
    pub async fn upload_part(&self, key: &str, upload: &str, number: u32, body: Vec<u8>) -> Result<String> {
        let n = number.to_string();
        let response = self.send_query(reqwest::Method::PUT, key, &[("partNumber", &n), ("uploadId", upload)], body, None).await?;
        if !response.status().is_success() {
            let status = response.status();
            return Err(Error::Other(anyhow::anyhow!("S3 refused part {number} of {key}: {status} {}", error_of(&response.text().await.unwrap_or_default()))));
        }
        response
            .headers()
            .get("etag")
            .and_then(|v| v.to_str().ok())
            .map(str::to_string)
            .ok_or_else(|| Error::Other(anyhow::anyhow!("S3 took part {number} of {key} without an ETag")))
    }

    /// The parts put together as the object.
    pub async fn complete_multipart(&self, key: &str, upload: &str, etags: &[String]) -> Result<()> {
        let mut body = String::from("<CompleteMultipartUpload>");
        for (i, etag) in etags.iter().enumerate() {
            body.push_str(&format!("<Part><PartNumber>{}</PartNumber><ETag>{}</ETag></Part>", i + 1, etag.replace('&', "&amp;").replace('"', "&quot;")));
        }
        body.push_str("</CompleteMultipartUpload>");
        let response = self.send_query(reqwest::Method::POST, key, &[("uploadId", upload)], body.into_bytes(), Some("application/xml")).await?;
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        // S3 can answer 200 and say in the body that it failed.
        if !status.is_success() || text.contains("<Error>") {
            return Err(Error::Other(anyhow::anyhow!("S3 refused to complete {key}: {status} {}", error_of(&text))));
        }
        Ok(())
    }

    /// An upload given up: its parts are not kept.
    pub async fn abort_multipart(&self, key: &str, upload: &str) -> Result<()> {
        self.send_query(reqwest::Method::DELETE, key, &[("uploadId", upload)], Vec::new(), None).await?;
        Ok(())
    }

    pub async fn put(&self, key: &str, body: Vec<u8>, content_type: Option<&str>) -> Result<()> {
        let response = self
            .send(reqwest::Method::PUT, key, body, content_type)
            .await?;
        if !response.status().is_success() {
            return Err(Error::Other(anyhow::anyhow!(
                "S3 refused {key}: {} {}",
                response.status(),
                response.text().await.unwrap_or_default()
            )));
        }
        Ok(())
    }

    /// The object, or `None` when the bucket has no such key.
    pub async fn get(&self, key: &str) -> Result<Option<Vec<u8>>> {
        let response = self
            .send(reqwest::Method::GET, key, Vec::new(), None)
            .await?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Ok(None);
        }
        if !response.status().is_success() {
            return Err(Error::Other(anyhow::anyhow!(
                "S3 refused {key}: {}",
                response.status()
            )));
        }
        Ok(Some(
            response
                .bytes()
                .await
                .map_err(|e| Error::Other(anyhow::anyhow!("S3: {e}")))?
                .to_vec(),
        ))
    }

    pub async fn delete(&self, key: &str) -> Result<()> {
        let response = self
            .send(reqwest::Method::DELETE, key, Vec::new(), None)
            .await?;
        // Gone already is what deleting wanted.
        if !response.status().is_success() && response.status() != reqwest::StatusCode::NOT_FOUND {
            return Err(Error::Other(anyhow::anyhow!(
                "S3 refused to delete {key}: {}",
                response.status()
            )));
        }
        Ok(())
    }
}

/// `20130524T000000Z`: the time as SigV4 writes it.
fn amz_date(at: std::time::SystemTime) -> String {
    let secs = at
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0) as i64;
    let (days, rest) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Howard Hinnant's days-to-civil.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}{month:02}{day:02}T{:02}{:02}{:02}Z",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// A query as SigV4 signs it and the URL carries it: each name and value encoded, sorted by name.
pub fn canonical_query(query: &[(&str, &str)]) -> String {
    let mut pairs: Vec<(String, String)> = query.iter().map(|(k, v)| (encode(k, false), encode(v, false))).collect();
    pairs.sort();
    pairs.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
}

/// What an S3 error body says: its code and message, not the whole document.
fn error_of(body: &str) -> String {
    let Ok(doc) = roxmltree::Document::parse(body) else { return body.chars().take(200).collect() };
    let text = |name: &str| doc.descendants().find(|n| n.has_tag_name(name)).and_then(|n| n.text()).unwrap_or("").to_string();
    format!("{} {}", text("Code"), text("Message")).trim().to_string()
}

/// A request's whole time is set per request (by its size); a stalled answer is given up after two
/// minutes without a byte.
fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .connect_timeout(std::time::Duration::from_secs(30))
            .read_timeout(std::time::Duration::from_secs(120))
            .build()
            .expect("an HTTP client builds")
    })
}

/// Where one field's file is kept in the bucket.
pub fn key(project: &str, collection: &str, record: &str, field: &str, name: &str) -> String {
    format!("{project}/{collection}/{record}/{field}/{name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_as_sigv4_writes_them() {
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_369_353_600);
        assert_eq!(amz_date(at), "20130524T000000Z");
    }

    /// The worked example in AWS's own SigV4 documentation for S3: a GET of
    /// `test.txt` with a range, and the signature it gives.
    #[test]
    fn signs_as_aws_documents() {
        let bucket = Bucket {
            endpoint: "https://s3.amazonaws.com".into(),
            bucket: "examplebucket".into(),
            region: "us-east-1".into(),
            access_key: "AKIAIOSFODNN7EXAMPLE".into(),
            secret_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".into(),
            virtual_hosted: true,
        };
        let empty = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let headers = vec![
            (
                "host".to_string(),
                "examplebucket.s3.amazonaws.com".to_string(),
            ),
            ("range".to_string(), "bytes=0-9".to_string()),
            ("x-amz-content-sha256".to_string(), empty.to_string()),
            ("x-amz-date".to_string(), "20130524T000000Z".to_string()),
        ];
        let auth = authorization(
            &bucket,
            "GET",
            "/test.txt",
            "",
            &headers,
            empty,
            "20130524T000000Z",
        );
        assert!(
            auth.ends_with(
                "Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"
            ),
            "{auth}"
        );
    }
}
