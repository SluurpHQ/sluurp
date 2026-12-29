//! Signing in with an external provider.
//!
//! Authorization Code with PKCE, against Google, GitHub, Microsoft, GitLab, or
//! any OpenID Connect provider a company points us at — which is what "our
//! SSO" usually turns out to mean.
//!
//! ```text
//! GET  /api/collections/users/oauth/google?redirect=/           -> the provider
//! GET  /api/oauth/callback/google?code=…&state=…                -> back here
//!      -> /#token=…                                             -> the app
//! ```
//!
//! # Why PKCE even with a client secret
//!
//! The secret proves the *server* is us. PKCE proves the request that comes
//! back is the same one that went out. An authorization code that leaks — from
//! a browser history, a referrer header, a shared machine — is useless without
//! the verifier, which never left this process. It costs two hashes.
//!
//! # State is stored, not signed
//!
//! The state carries nothing: it is a random key into a row holding the
//! verifier and the return address. That row is deleted when it is used, so a
//! replayed callback fails rather than logging someone in twice, and it is in
//! the database rather than in memory because the callback may arrive at a
//! different node than the one that started the flow.
//!
//! # Linking
//!
//! An account is matched to a local record by the provider's own account id,
//! which never changes. On a first sign-in there is no such link yet, so the
//! verified email address is used to find an existing user — and only the
//! verified one. Treating an unverified address as proof of identity is how
//! account takeover works: anyone who can claim `you@example.com` at a sloppy
//! provider would inherit your account here. A provider that will not say
//! whether an address is verified gets a new account instead, which is
//! inconvenient exactly once and safe every time.

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

/// How long a sign-in may stay in flight.
///
/// Long enough to read a consent screen and find a password manager, short
/// enough that an abandoned attempt is not a lasting foothold.
pub const STATE_TTL_SECONDS: i64 = 600;

/// Everything needed to talk to one provider.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Provider {
    pub name: String,
    pub client_id: String,
    pub client_secret: String,
    #[serde(default)]
    pub auth_url: String,
    #[serde(default)]
    pub token_url: String,
    #[serde(default)]
    pub userinfo_url: String,
    #[serde(default)]
    pub scopes: Vec<String>,
    /// Which auth collection an account signs in to.
    #[serde(default = "default_collection")]
    pub collection: String,
    /// Where the browser may be sent afterwards. Empty means same-origin only.
    #[serde(default)]
    pub redirect_uris: Vec<String>,
    /// Match a first-time sign-in to an existing user by verified email.
    #[serde(default = "yes")]
    pub link_by_verified_email: bool,
    /// Create a local record when no account matches. Off means only people
    /// who already have an account may use the provider, which is what an
    /// internal tool usually wants.
    #[serde(default = "yes")]
    pub create_accounts: bool,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Values written into a new account alongside what the provider said.
    ///
    /// An app's own user collection may require fields a provider knows
    /// nothing about — an organisation, a role, a tenant. Without somewhere to
    /// put them, signing in with Google would simply fail on a schema the
    /// provider never agreed to.
    #[serde(default)]
    pub defaults: std::collections::HashMap<String, Value>,
}

fn default_collection() -> String {
    "users".into()
}

fn yes() -> bool {
    true
}

impl Provider {
    /// Fill in the endpoints for a provider we already know.
    ///
    /// A preset is a convenience, not a requirement: anything not listed is
    /// configured by giving the three URLs, which is what makes "our company
    /// SSO" a matter of settings rather than of code.
    pub fn apply_preset(&mut self) {
        let (auth, token, userinfo, scopes) = match self.name.as_str() {
            "google" => (
                "https://accounts.google.com/o/oauth2/v2/auth",
                "https://oauth2.googleapis.com/token",
                "https://openidconnect.googleapis.com/v1/userinfo",
                vec!["openid", "email", "profile"],
            ),
            "github" => (
                "https://github.com/login/oauth/authorize",
                "https://github.com/login/oauth/access_token",
                "https://api.github.com/user",
                vec!["read:user", "user:email"],
            ),
            "microsoft" => (
                "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
                "https://login.microsoftonline.com/common/oauth2/v2.0/token",
                "https://graph.microsoft.com/oidc/userinfo",
                vec!["openid", "email", "profile"],
            ),
            "gitlab" => (
                "https://gitlab.com/oauth/authorize",
                "https://gitlab.com/oauth/token",
                "https://gitlab.com/api/v4/user",
                vec!["read_user"],
            ),
            _ => ("", "", "", vec![]),
        };

        if self.auth_url.is_empty() {
            self.auth_url = auth.into();
        }
        if self.token_url.is_empty() {
            self.token_url = token.into();
        }
        if self.userinfo_url.is_empty() {
            self.userinfo_url = userinfo.into();
        }
        if self.scopes.is_empty() {
            self.scopes = scopes.into_iter().map(String::from).collect();
        }
    }

    pub fn validate(&self) -> Result<()> {
        if !valid_name(&self.name) {
            return Err(Error::bad(
                "a provider name may hold letters, digits, underscores and dashes",
            ));
        }
        if self.client_id.is_empty() {
            return Err(Error::bad("a provider needs a client_id"));
        }
        for (label, url) in [
            ("auth_url", &self.auth_url),
            ("token_url", &self.token_url),
            ("userinfo_url", &self.userinfo_url),
        ] {
            if url.is_empty() {
                return Err(Error::bad(format!(
                    "{} has no {label}; give one, or use a known provider name",
                    self.name
                )));
            }
            // Secrets and authorization codes travel over these.
            if !url.starts_with("https://") && !is_loopback(url) {
                return Err(Error::bad(format!("{label} must be https")));
            }
        }
        Ok(())
    }

    /// What may be shown without handing out the secret.
    pub fn public(&self) -> Value {
        serde_json::json!({
            "name": self.name,
            "collection": self.collection,
            "enabled": self.enabled,
            "scopes": self.scopes,
            "client_id": self.client_id,
            // Not secret: where a sign-in may return besides this site (an app's `myapp://auth`).
            "redirect_uris": self.redirect_uris,
        })
    }
}

/// Loopback is allowed without TLS so a provider's own test server, or a
/// self-hosted one behind a proxy, can be used from a laptop.
fn is_loopback(url: &str) -> bool {
    url.starts_with("http://localhost")
        || url.starts_with("http://127.0.0.1")
        || url.starts_with("http://[::1]")
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 40
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

/// When a sign-in started at `now` stops being usable.
///
/// Parsed and re-formatted rather than compared as strings: RFC 3339 sorts
/// lexicographically only when the offsets match, and "now" arrives as UTC
/// while a stored value need not.
pub fn expires_at(now: &str, seconds: i64) -> String {
    match time::OffsetDateTime::parse(now, &time::format_description::well_known::Rfc3339) {
        Ok(at) => (at + time::Duration::seconds(seconds))
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap_or_else(|_| now.to_string()),
        // An unparseable clock is a bug elsewhere; an already-expired state is
        // the safe way to fail.
        Err(_) => now.to_string(),
    }
}

/// A sign-in in flight.
#[derive(Debug, Clone)]
pub struct Pending {
    pub state: String,
    pub provider: String,
    pub collection: String,
    pub verifier: String,
    pub redirect: String,
}

/// The PKCE pair: a secret kept here, and the challenge sent to the provider.
pub fn pkce(verifier: &str) -> String {
    let digest = Sha256::digest(verifier.as_bytes());
    base64url(&digest)
}

/// Base64 without padding, as the PKCE and JWT specifications use.
pub fn base64url(bytes: &[u8]) -> String {
    const ALPHABET: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [
            chunk[0],
            *chunk.get(1).unwrap_or(&0),
            *chunk.get(2).unwrap_or(&0),
        ];
        let n = u32::from(b[0]) << 16 | u32::from(b[1]) << 8 | u32::from(b[2]);
        let indices = [n >> 18 & 63, n >> 12 & 63, n >> 6 & 63, n & 63];
        for (i, index) in indices.iter().enumerate() {
            // A chunk of one byte encodes to two characters, of two to three.
            if i <= chunk.len() {
                out.push(ALPHABET[*index as usize] as char);
            }
        }
    }
    out
}

/// Build the URL the browser is sent to.
pub fn authorize_url(provider: &Provider, state: &str, challenge: &str, callback: &str) -> String {
    let mut url = format!(
        "{}?response_type=code&client_id={}&redirect_uri={}&state={}\
         &code_challenge={}&code_challenge_method=S256",
        provider.auth_url,
        encode(&provider.client_id),
        encode(callback),
        encode(state),
        encode(challenge),
    );
    if !provider.scopes.is_empty() {
        url.push_str(&format!("&scope={}", encode(&provider.scopes.join(" "))));
    }
    url
}

/// Percent-encode everything that is not unreserved.
///
/// Deliberately strict: a client id or a return address that happens to hold a
/// `&` must not be able to add a parameter to the request.
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.as_bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(*byte as char)
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

/// Where the browser may be sent once the sign-in is done.
///
/// Without this an attacker appends their own address and the token lands on
/// their site — the whole flow handing over exactly what it exists to protect.
/// A relative path is always fine because it cannot leave this origin.
pub fn allowed_redirect(provider: &Provider, wanted: &str, origin: &str) -> Result<String> {
    if wanted.is_empty() {
        return Ok("/".into());
    }
    // A path, not a URL. `//evil.example` is a protocol-relative URL wearing a
    // path's clothes, which is the usual way this check is slipped.
    if wanted.starts_with('/') && !wanted.starts_with("//") {
        return Ok(wanted.to_string());
    }
    if provider
        .redirect_uris
        .iter()
        .any(|allowed| allowed == wanted)
    {
        return Ok(wanted.to_string());
    }
    if !origin.is_empty() && wanted.starts_with(origin) {
        return Ok(wanted.to_string());
    }
    Err(Error::bad(format!(
        "{wanted} is not a permitted return address for {}",
        provider.name
    )))
}

/// What a provider told us about the person signing in.
#[derive(Debug, Clone)]
pub struct Account {
    pub id: String,
    pub email: Option<String>,
    pub email_verified: bool,
    pub name: Option<String>,
}

/// Read an account out of a userinfo response.
///
/// Providers disagree about spelling, so the common ones are handled by name
/// rather than by hoping for OpenID Connect claims that GitHub does not send.
pub fn read_account(provider: &str, body: &Value) -> Result<Account> {
    let text = |keys: &[&str]| -> Option<String> {
        keys.iter().find_map(|key| {
            body.get(*key).and_then(|v| match v {
                Value::String(s) if !s.is_empty() => Some(s.clone()),
                Value::Number(n) => Some(n.to_string()),
                _ => None,
            })
        })
    };

    let id = text(&["sub", "id", "oid", "user_id"])
        .ok_or_else(|| Error::bad(format!("{provider} did not say who signed in")))?;
    let email = text(&["email", "mail", "userPrincipalName"]);

    // GitHub's user endpoint carries no verification flag; its verified
    // addresses live behind a second request, so an address from it is treated
    // as unverified rather than assumed.
    let email_verified = match body.get("email_verified").or(body.get("verified_email")) {
        Some(Value::Bool(verified)) => *verified,
        Some(Value::String(s)) => s == "true",
        _ => false,
    };

    Ok(Account {
        id,
        email,
        email_verified,
        name: text(&["name", "display_name", "displayName", "login"]),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn provider() -> Provider {
        Provider {
            name: "google".into(),
            client_id: "client".into(),
            client_secret: "secret".into(),
            auth_url: String::new(),
            token_url: String::new(),
            userinfo_url: String::new(),
            scopes: vec![],
            collection: "users".into(),
            redirect_uris: vec![],
            link_by_verified_email: true,
            create_accounts: true,
            enabled: true,
            defaults: Default::default(),
        }
    }

    #[test]
    fn a_preset_fills_in_what_was_left_out() {
        let mut p = provider();
        p.apply_preset();
        assert!(p.auth_url.contains("accounts.google.com"));
        assert!(p.scopes.contains(&"email".to_string()));
        assert!(p.validate().is_ok());
    }

    #[test]
    fn a_preset_never_overrides_what_was_given() {
        // A company's own Google-shaped endpoint must win over the preset.
        let mut p = provider();
        p.auth_url = "https://sso.example.com/authorize".into();
        p.apply_preset();
        assert_eq!(p.auth_url, "https://sso.example.com/authorize");
    }

    #[test]
    fn an_unknown_provider_must_be_configured_in_full() {
        let mut p = provider();
        p.name = "acme-sso".into();
        p.apply_preset();
        assert!(p.validate().is_err(), "an unknown provider needs its URLs");

        p.auth_url = "https://sso.acme.test/authorize".into();
        p.token_url = "https://sso.acme.test/token".into();
        p.userinfo_url = "https://sso.acme.test/userinfo".into();
        assert!(p.validate().is_ok());
    }

    #[test]
    fn plain_http_is_refused_except_on_loopback() {
        let mut p = provider();
        p.name = "acme".into();
        p.auth_url = "http://sso.acme.test/authorize".into();
        p.token_url = "https://sso.acme.test/token".into();
        p.userinfo_url = "https://sso.acme.test/userinfo".into();
        // A client secret and an authorization code travel over these.
        assert!(p.validate().is_err());

        p.auth_url = "http://127.0.0.1:9000/authorize".into();
        p.token_url = "http://127.0.0.1:9000/token".into();
        p.userinfo_url = "http://127.0.0.1:9000/userinfo".into();
        assert!(p.validate().is_ok(), "a local test server should work");
    }

    #[test]
    fn the_secret_is_never_in_the_public_view() {
        let mut p = provider();
        p.apply_preset();
        assert!(!p.public().to_string().contains("secret"));
    }

    #[test]
    fn the_challenge_is_the_hash_of_the_verifier() {
        // The example from RFC 7636, which is the only way to know the
        // encoding is right rather than merely self-consistent.
        let verifier = "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk";
        assert_eq!(
            pkce(verifier),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn base64url_has_no_padding_and_no_awkward_characters() {
        assert_eq!(base64url(b"a"), "YQ");
        assert_eq!(base64url(b"ab"), "YWI");
        assert_eq!(base64url(b"abc"), "YWJj");
        assert_eq!(base64url(&[251, 255]), "-_8");
    }

    #[test]
    fn a_return_address_cannot_be_anywhere() {
        let mut p = provider();
        p.apply_preset();
        let origin = "https://school.example.com";

        assert_eq!(allowed_redirect(&p, "", origin).unwrap(), "/");
        assert_eq!(allowed_redirect(&p, "/after", origin).unwrap(), "/after");
        assert!(allowed_redirect(&p, "https://school.example.com/x", origin).is_ok());

        // The attack this exists to stop: the token lands on their site.
        assert!(allowed_redirect(&p, "https://evil.example/steal", origin).is_err());
        // A protocol-relative URL is not a path, however much it looks like one.
        assert!(allowed_redirect(&p, "//evil.example/steal", origin).is_err());

        p.redirect_uris = vec!["https://other.example/done".into()];
        assert!(allowed_redirect(&p, "https://other.example/done", origin).is_ok());
    }

    #[test]
    fn an_authorize_url_escapes_what_goes_into_it() {
        let mut p = provider();
        p.client_id = "id&scope=evil".into();
        p.apply_preset();
        let url = authorize_url(&p, "st&ate", "chal", "https://x.test/cb?a=b");
        // A client id holding an ampersand must not become another parameter.
        assert!(url.contains("client_id=id%26scope%3Devil"), "{url}");
        assert!(url.contains("state=st%26ate"), "{url}");
        assert!(
            url.contains("redirect_uri=https%3A%2F%2Fx.test%2Fcb%3Fa%3Db"),
            "{url}"
        );
    }

    #[test]
    fn accounts_are_read_from_each_providers_spelling() {
        let google = read_account(
            "google",
            &json!({ "sub": "1", "email": "a@b.test", "email_verified": true, "name": "Ada" }),
        )
        .unwrap();
        assert_eq!(google.id, "1");
        assert!(google.email_verified);

        // GitHub numbers its ids and calls the flag something else.
        let github = read_account(
            "github",
            &json!({ "id": 42, "email": "a@b.test", "login": "ada" }),
        )
        .unwrap();
        assert_eq!(github.id, "42");
        assert_eq!(github.name.as_deref(), Some("ada"));
        // No flag means unverified, not "probably fine".
        assert!(!github.email_verified);

        assert!(read_account("nobody", &json!({ "email": "a@b.test" })).is_err());
    }
}
