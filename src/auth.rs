//! Identity: password hashing, bearer tokens, and the caller's resolved
//! identity as seen by API rules.

use crate::error::{Error, Result};
use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use jsonwebtoken::{Algorithm, DecodingKey, EncodingKey, Header, Validation, decode, encode};
use rusqlite::types::Value as SqlValue;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// The built-in auth collection holding administrators. It is created during
/// migration and is not listed as a user collection.
pub const SUPERUSERS: &str = "_superusers";

pub const MIN_PASSWORD: usize = 8;

/// Two weeks: long enough that people are not signing in constantly, short
/// enough that a leaked token is not useful indefinitely.
pub const TOKEN_TTL_SECS: u64 = 60 * 60 * 24 * 14;

/// Who is making the request. The default is an anonymous caller, which is
/// what every rule sees until a valid token arrives.
#[derive(Clone, Debug, Default)]
pub struct Auth {
    pub id: Option<String>,
    pub collection: Option<String>,
    pub email: Option<String>,
    pub superuser: bool,
    /// Why, when the caller said: kept with every change this request makes
    /// to a collection that keeps its history (`X-Sluurp-Reason`).
    pub reason: Option<String>,
    /// Who writes when no person does, for `created_by` and `updated_by`: a migration
    /// (`migration:V2`); `system` when this says nothing either.
    pub actor: Option<String>,
}

impl Auth {
    pub fn anonymous() -> Self {
        Auth::default()
    }

    pub fn superuser() -> Self {
        Auth {
            superuser: true,
            ..Default::default()
        }
    }

    pub fn is_authenticated(&self) -> bool {
        self.id.is_some()
    }

    /// The `@request.auth.*` values a rule can reference.
    ///
    /// An anonymous caller resolves every one of these to NULL rather than to
    /// a missing key, so `@request.auth.id = author` is simply false for them
    /// instead of being an error.
    pub fn context(&self) -> crate::storage::filter::Context {
        use crate::storage::filter::Ref;
        let text = |v: &Option<String>| v.clone().map(SqlValue::Text).unwrap_or(SqlValue::Null);
        HashMap::from([
            ("@request.auth.id".to_string(), Ref::One(text(&self.id))),
            (
                "@request.auth.collection".to_string(),
                Ref::One(text(&self.collection)),
            ),
            (
                "@request.auth.email".to_string(),
                Ref::One(text(&self.email)),
            ),
            (
                "@request.auth.superuser".to_string(),
                Ref::One(SqlValue::Integer(self.superuser as i64)),
            ),
        ])
    }
}

pub fn hash_password(password: &str) -> Result<String> {
    if password.len() < MIN_PASSWORD {
        return Err(Error::bad(format!(
            "password must be at least {MIN_PASSWORD} characters"
        )));
    }
    // Inside an import: a password the document gives several people is hashed once (Argon2 is slow on purpose),
    // all of them sharing it, which whoever wrote the document knows already.
    if let Ok(Some(known)) = SAME_PASSWORDS.try_with(|m| m.borrow().get(password).cloned()) {
        return Ok(known);
    }
    let hash = hash_any(password)?;
    let _ = SAME_PASSWORDS.try_with(|m| m.borrow_mut().insert(password.to_string(), hash.clone()));
    Ok(hash)
}

tokio::task_local! {
    /// The passwords an import has hashed so far, by their text: set for the length of one import document.
    pub static SAME_PASSWORDS: std::cell::RefCell<std::collections::HashMap<String, String>>;
}

/// An Argon2id hash of any text, with no rule about its length: for what
/// server code keeps (`Sluurp.password`).
pub fn hash_any(password: &str) -> Result<String> {
    // password-hash 0.6 renders the salt from the system RNG itself.
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|h| h.to_string())
        .map_err(|e| Error::Other(anyhow::anyhow!("hashing password: {e}")))
}

/// Constant-time verification. A malformed stored hash is a failure, never a
/// pass.
pub fn verify_password(password: &str, stored: &str) -> bool {
    match PasswordHash::new(stored) {
        Ok(parsed) => Argon2::default()
            .verify_password(password.as_bytes(), &parsed)
            .is_ok(),
        Err(_) => false,
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Claims {
    /// Record id.
    pub sub: String,
    /// Collection the record belongs to.
    pub col: String,
    pub email: String,
    pub exp: u64,
    pub iat: u64,
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The key a record's tokens are signed with.
///
/// Combining the project secret with the record's own `token_key` means a
/// password change — which rotates the key — invalidates every token already
/// issued for that record, without keeping a revocation list.
pub fn signing_key(project_secret: &str, token_key: &str) -> String {
    format!("{project_secret}.{token_key}")
}

pub fn issue_token(secret: &str, collection: &str, id: &str, email: &str) -> Result<String> {
    issue_token_for(secret, collection, id, email, TOKEN_TTL_SECS)
}

/// The same, for a token that should not last as long as a session.
///
/// A token is a token: nothing in it says how it was come by, which is
/// deliberate — a shorter life is the only thing that distinguishes one, and
/// a claim saying "this one is special" would be a claim every other part of
/// the server had to remember to read.
pub fn issue_token_for(
    secret: &str,
    collection: &str,
    id: &str,
    email: &str,
    ttl_secs: u64,
) -> Result<String> {
    let iat = now_secs();
    let claims = Claims {
        sub: id.to_string(),
        col: collection.to_string(),
        email: email.to_string(),
        iat,
        exp: iat + ttl_secs,
    };
    encode(
        &Header::new(Algorithm::HS256),
        &claims,
        &EncodingKey::from_secret(secret.as_bytes()),
    )
    .map_err(|e| Error::Other(anyhow::anyhow!("issuing token: {e}")))
}

/// Read a token's claims *without* checking the signature.
///
/// Only used to learn which record a token refers to, so its `token_key` can
/// be looked up and the signature then verified properly. The result must
/// never be trusted on its own.
pub fn peek_claims(token: &str) -> Result<Claims> {
    jsonwebtoken::dangerous::insecure_decode_claims::<Claims>(token)
        .map_err(|_| Error::Unauthorized("malformed token".into()))
}

pub fn parse_token(secret: &str, token: &str) -> Result<Claims> {
    let mut validation = Validation::new(Algorithm::HS256);
    validation.validate_exp = true;
    decode::<Claims>(
        token,
        &DecodingKey::from_secret(secret.as_bytes()),
        &validation,
    )
    .map(|data| data.claims)
    .map_err(|_| Error::Unauthorized("invalid or expired token".into()))
}

/// Pull a bearer token out of an Authorization header value.
///
/// Both `Bearer <t>` and a bare `<t>` are accepted, since plenty of clients
/// send the raw token and rejecting them buys nothing. Elasticsearch
/// clients send `ApiKey <t>`, or `Basic` with the token as the password.
pub fn token_from_header(value: &str) -> String {
    if let Some(basic) = value.strip_prefix("Basic ") {
        use base64::Engine;
        let decoded = base64::engine::general_purpose::STANDARD
            .decode(basic.trim())
            .ok()
            .and_then(|b| String::from_utf8(b).ok())
            .unwrap_or_default();
        return decoded.split_once(':').map(|(_, p)| p.trim().to_string()).unwrap_or_default();
    }
    value
        .strip_prefix("Bearer ")
        .or_else(|| value.strip_prefix("bearer "))
        .or_else(|| value.strip_prefix("ApiKey "))
        .unwrap_or(value)
        .trim()
        .to_string()
}
