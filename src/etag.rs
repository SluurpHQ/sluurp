//! Asking again, answered cheaply: a script or stylesheet sent with a
//! fingerprint, and "not modified" when the browser already has it.
//!
//! Sluurp's modules are sent `no-cache` — revalidate on every use — which is
//! right, because they are compiled from files that change under a running
//! server. But `no-cache` only saves anything when the response gives the
//! browser something to revalidate *with*, and a compiled `.tsx` or one of
//! Sluurp's own client modules came with neither an ETag nor a date. So
//! "revalidate" meant "download again": every visit fetched every module in
//! full — a hundred and more for a large app, well over a
//! megabyte — to find out it had not changed.
//!
//! This layer gives every successful script and stylesheet a fingerprint of
//! its bytes, and answers a request that already holds that fingerprint with
//! a 304 and no body. The work of making the response is still done (it is
//! what is fingerprinted), but what crosses the network — the part that is
//! slow on a school's connection — is a few hundred bytes.
//!
//! Left alone: anything but a GET, the API (which says for itself what may
//! be kept, but for its words, `/api/i18n`), a response that already has a validator, a streamed response
//! of another kind, and pages — a document is always sent whole, because
//! the import map in it must be current.

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};

/// The most a response may weigh to be fingerprinted; larger is sent as it is.
const LARGEST: usize = 32 * 1024 * 1024;

pub async fn revalidate(request: Request<Body>, next: Next) -> Response {
    // The API says for itself what may be kept — but for its words, which
    // every page asks for (145 kB), and which a person is sent again only
    // when they changed: the same bytes, the same tag, whoever asks.
    let path = request.uri().path();
    if request.method() != Method::GET || (path.starts_with("/api/") && path != "/api/i18n") {
        return next.run(request).await;
    }
    let held = request
        .headers()
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(str::to_string);
    let response = next.run(request).await;
    if response.status() != StatusCode::OK || response.headers().contains_key(header::ETAG) {
        return response;
    }
    let kind = response
        .headers()
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    // Scripts, stylesheets, and JSON — an app's words (`i18n.json`), a
    // library's (`i18n.json`): asked for on every visit, and seldom changed.
    if !(kind.starts_with("text/javascript")
        || kind.starts_with("application/javascript")
        || kind.starts_with("text/css")
        || kind.starts_with("application/json"))
    {
        return response;
    }

    let (mut parts, body) = response.into_parts();
    let Ok(bytes) = axum::body::to_bytes(body, LARGEST).await else {
        return StatusCode::INTERNAL_SERVER_ERROR.into_response();
    };
    let tag = fingerprint(&bytes);
    if let Ok(value) = header::HeaderValue::from_str(&tag) {
        parts.headers.insert(header::ETAG, value);
    }
    if held.as_deref().is_some_and(|held| matches(held, &tag)) {
        parts.status = StatusCode::NOT_MODIFIED;
        parts.headers.remove(header::CONTENT_LENGTH);
        return Response::from_parts(parts, Body::empty());
    }
    Response::from_parts(parts, Body::from(bytes))
}

/// A strong validator for these exact bytes.
fn fingerprint(bytes: &[u8]) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    bytes.hash(&mut h);
    format!("\"{:016x}-{:x}\"", h.finish(), bytes.len())
}

/// Whether an `If-None-Match` names this tag: one of a list, weak or strong
/// (a proxy may have weakened it), or `*`.
fn matches(held: &str, tag: &str) -> bool {
    held.split(',')
        .map(|t| t.trim().trim_start_matches("W/"))
        .any(|t| t == "*" || t == tag)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_held_tag_is_found_however_it_is_written() {
        let tag = fingerprint(b"export const a = 1;");
        assert!(matches(&tag, &tag));
        assert!(matches(&format!("W/{tag}"), &tag), "weakened by a proxy");
        assert!(
            matches(&format!("\"other\", {tag}"), &tag),
            "one of several"
        );
        assert!(matches("*", &tag));
        assert!(!matches("\"other\"", &tag));
        assert_ne!(fingerprint(b"a"), fingerprint(b"b"));
    }
}
