//! User federation against LDAP and Active Directory.
//!
//! A company whose accounts already live in a directory should not have to
//! copy them somewhere else to use an app. Sluurp verifies the password
//! against the directory, and keeps only as much of the account as the app's
//! own rules and relations need.
//!
//! ```json
//! {
//!   "name": "corp",
//!   "url": "ldaps://ldap.example.com:636",
//!   "bind_dn": "cn=sluurp,ou=services,dc=example,dc=com",
//!   "bind_password": "…",
//!   "user_base": "ou=people,dc=example,dc=com",
//!   "user_filter": "(|(uid={login})(mail={login}))",
//!   "attributes": { "email": "mail", "first_name": "givenName", "family_name": "sn" },
//!   "provisioning": "mirror"
//! }
//! ```
//!
//! # Where a new user ends up
//!
//! `provisioning` decides, because companies genuinely differ:
//!
//! * `mirror` — the directory authenticates; a local record is created to hang
//!   the app's own relations and rules off. No password is stored here.
//! * `directory` — new accounts are written *into* LDAP, so the directory
//!   stays the single register of who exists.
//! * `none` — only people who already have a local record may sign in. An
//!   internal tool usually wants this: the directory says whether the password
//!   is right, and somebody else decides who is allowed in at all.
//!
//! # The password is never stored
//!
//! Verification is a bind as the user's own distinguished name. Nothing is
//! compared locally, nothing is hashed here, and a mirrored record carries no
//! usable password — so a copy of this database does not carry the company's
//! passwords with it.
//!
//! # Injection
//!
//! A login name is interpolated into a search filter, which is exactly the
//! shape of an injection. `(uid={login})` with a login of `*)(uid=*` would
//! match every account. Every value is escaped per RFC 4515 before it goes
//! anywhere near a filter, and the escaping has its own tests.

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

/// Where new accounts are created.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Provisioning {
    /// Create a local record mirroring the directory entry.
    #[default]
    Mirror,
    /// Create the account in the directory itself.
    Directory,
    /// Create nothing; only existing local records may sign in.
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Directory {
    pub name: String,
    /// `ldaps://host:636`, or `ldap://` on a loopback address.
    pub url: String,
    /// The account Sluurp searches as. Empty means an anonymous search, which
    /// some directories allow.
    #[serde(default)]
    pub bind_dn: String,
    #[serde(default)]
    pub bind_password: String,
    pub user_base: String,
    /// `{login}` is replaced with the escaped login name.
    #[serde(default = "default_filter")]
    pub user_filter: String,
    /// Record field to directory attribute.
    #[serde(default = "default_attributes")]
    pub attributes: HashMap<String, String>,
    /// Which auth collection these accounts sign in to.
    #[serde(default = "default_collection")]
    pub collection: String,
    #[serde(default)]
    pub provisioning: Provisioning,
    /// Written into a new record alongside the mapped attributes, for fields
    /// the directory knows nothing about.
    #[serde(default)]
    pub defaults: HashMap<String, Value>,
    /// Directory group to values written on the record.
    ///
    /// `{"cn=teachers,ou=groups,dc=x": {"roles": ["teacher"]}}` — how a
    /// company's existing groups become this app's roles.
    #[serde(default)]
    pub group_map: HashMap<String, HashMap<String, Value>>,
    /// Where an account created with `provisioning: directory` is put.
    #[serde(default)]
    pub create_base: String,
    #[serde(default = "yes")]
    pub enabled: bool,
}

fn default_filter() -> String {
    "(|(uid={login})(mail={login})(sAMAccountName={login}))".into()
}

fn default_attributes() -> HashMap<String, String> {
    HashMap::from([
        ("email".into(), "mail".into()),
        ("first_name".into(), "givenName".into()),
        ("family_name".into(), "sn".into()),
    ])
}

fn default_collection() -> String {
    "users".into()
}

fn yes() -> bool {
    true
}

impl Directory {
    pub fn validate(&self) -> Result<()> {
        if !valid_name(&self.name) {
            return Err(Error::bad(
                "a directory name may hold letters, digits, underscores and dashes",
            ));
        }
        if self.user_base.trim().is_empty() {
            return Err(Error::bad("a directory needs a user_base to search under"));
        }
        if !self.user_filter.contains("{login}") {
            return Err(Error::bad(
                "user_filter must contain {login}, or every sign-in would match the same entry",
            ));
        }
        // A password crosses this connection on every sign-in.
        let plain = self.url.starts_with("ldap://");
        if !self.url.starts_with("ldaps://") && !plain {
            return Err(Error::bad("url must start with ldaps:// or ldap://"));
        }
        if plain && !is_loopback(&self.url) {
            return Err(Error::bad(
                "ldap:// is only allowed to a loopback address; use ldaps:// so the password is not sent in the clear",
            ));
        }
        if self.provisioning == Provisioning::Directory && self.create_base.trim().is_empty() {
            return Err(Error::bad(
                "creating accounts in the directory needs a create_base to put them under",
            ));
        }
        Ok(())
    }

    /// What may be shown without handing out the service account's password.
    pub fn public(&self) -> Value {
        serde_json::json!({
            "name": self.name,
            "url": self.url,
            "bind_dn": self.bind_dn,
            "user_base": self.user_base,
            "user_filter": self.user_filter,
            "attributes": self.attributes,
            "collection": self.collection,
            "provisioning": self.provisioning,
            "group_map": self.group_map,
            "create_base": self.create_base,
            "enabled": self.enabled,
        })
    }

    /// The search filter for one login, with the login safely escaped.
    pub fn filter_for(&self, login: &str) -> String {
        self.user_filter.replace("{login}", &escape_filter(login))
    }

    /// Turn a directory entry into the fields of a local record.
    pub fn record_from(&self, entry: &Entry) -> serde_json::Map<String, Value> {
        let mut out = serde_json::Map::new();

        // Defaults first, so the directory's own values win over them.
        for (key, value) in &self.defaults {
            out.insert(key.clone(), value.clone());
        }
        for (field, attribute) in &self.attributes {
            if let Some(value) = entry.first(attribute) {
                out.insert(field.clone(), Value::String(value.to_string()));
            }
        }

        // Group membership, mapped to whatever this app calls it. Compared
        // case-insensitively because directories are.
        for group in &entry.groups {
            let lowered = group.to_lowercase();
            for (mapped, values) in &self.group_map {
                if mapped.to_lowercase() == lowered {
                    for (key, value) in values {
                        out.insert(key.clone(), value.clone());
                    }
                }
            }
        }

        // The directory says the account exists and the password was right,
        // which is the only meaning "verified" has here.
        out.insert("verified".into(), Value::Bool(true));
        out
    }
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 40
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
}

fn is_loopback(url: &str) -> bool {
    let rest = url.trim_start_matches("ldap://");
    rest.starts_with("localhost") || rest.starts_with("127.0.0.1") || rest.starts_with("[::1]")
}

/// Escape a value for an LDAP search filter, per RFC 4515.
///
/// Without this, a login of `*)(uid=*` turns `(uid={login})` into a filter
/// matching every account in the directory — and the bind that follows would
/// be attempted against whichever one came back first.
pub fn escape_filter(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.as_bytes() {
        match byte {
            b'*' => out.push_str("\\2a"),
            b'(' => out.push_str("\\28"),
            b')' => out.push_str("\\29"),
            b'\\' => out.push_str("\\5c"),
            0 => out.push_str("\\00"),
            // Multi-byte UTF-8 passes through: the specification allows it,
            // and mangling it would break every non-ASCII name.
            other => out.push(*other as char),
        }
    }
    out
}

/// Escape a value used inside a distinguished name, per RFC 4514.
pub fn escape_dn(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for (i, ch) in value.chars().enumerate() {
        let last = i + ch.len_utf8() == value.len();
        match ch {
            '"' | '+' | ',' | ';' | '<' | '>' | '\\' | '=' => {
                out.push('\\');
                out.push(ch);
            }
            // Leading and trailing spaces, and a leading '#', are significant.
            ' ' if i == 0 || last => out.push_str("\\ "),
            '#' if i == 0 => out.push_str("\\#"),
            other => out.push(other),
        }
    }
    out
}

/// One directory entry, reduced to what is used here.
#[derive(Debug, Clone, Default)]
pub struct Entry {
    pub dn: String,
    pub attributes: HashMap<String, Vec<String>>,
    /// Groups this entry belongs to, from `memberOf`.
    pub groups: Vec<String>,
}

impl Entry {
    pub fn first(&self, attribute: &str) -> Option<&str> {
        // Directories are case-insensitive about attribute names; callers
        // should not have to guess whether it is `givenName` or `givenname`.
        self.attributes
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(attribute))
            .and_then(|(_, values)| values.first())
            .map(String::as_str)
    }
}

/// What a sign-in against a directory produced.
#[derive(Debug, Clone)]
pub enum Outcome {
    /// The password was right, and this is who it belongs to.
    Authenticated(Entry),
    /// No such account here. Not the same as a wrong password, and the two
    /// are told apart internally so a fallback can be tried — never to the
    /// caller, who gets the same answer either way.
    Unknown,
    /// The account exists and the password is wrong.
    Rejected,
}

/// Talking to a directory.
///
/// A trait so that tests can supply a directory without one existing: an LDAP
/// server is a large thing to stand up in a test, and the parts worth testing
/// — escaping, mapping, provisioning, what happens when a bind fails — do not
/// need a real one.
#[async_trait::async_trait]
pub trait Client: Send + Sync + 'static {
    async fn authenticate(
        &self,
        directory: &Directory,
        login: &str,
        password: &str,
    ) -> Result<Outcome>;

    /// Create an entry, for `provisioning: directory`.
    async fn create(
        &self,
        directory: &Directory,
        login: &str,
        password: &str,
        fields: &serde_json::Map<String, Value>,
    ) -> Result<Entry>;
}

/// The real one, over LDAP.
pub struct Ldap;

#[async_trait::async_trait]
impl Client for Ldap {
    async fn authenticate(
        &self,
        directory: &Directory,
        login: &str,
        password: &str,
    ) -> Result<Outcome> {
        use ldap3::{LdapConnAsync, Scope, SearchEntry};

        // An empty password binds anonymously at most directories, which would
        // turn a blank field into a successful sign-in.
        if password.is_empty() {
            return Ok(Outcome::Rejected);
        }

        let (connection, mut ldap) = LdapConnAsync::new(&directory.url)
            .await
            .map_err(|e| Error::bad(format!("could not reach {}: {e}", directory.name)))?;
        ldap3::drive!(connection);

        if !directory.bind_dn.is_empty() {
            ldap.simple_bind(&directory.bind_dn, &directory.bind_password)
                .await
                .map_err(|e| Error::bad(format!("{}: {e}", directory.name)))?
                .success()
                .map_err(|_| {
                    Error::Other(anyhow::anyhow!(
                        "{} refused Sluurp's own service account",
                        directory.name
                    ))
                })?;
        }

        let wanted: Vec<&str> = directory
            .attributes
            .values()
            .map(String::as_str)
            .chain(["memberOf", "dn"])
            .collect();

        let (results, _) = ldap
            .search(
                &directory.user_base,
                Scope::Subtree,
                &directory.filter_for(login),
                wanted,
            )
            .await
            .map_err(|e| Error::bad(format!("{}: {e}", directory.name)))?
            .success()
            .map_err(|e| Error::bad(format!("{}: {e}", directory.name)))?;

        let Some(found) = results.into_iter().next() else {
            let _ = ldap.unbind().await;
            return Ok(Outcome::Unknown);
        };
        let found = SearchEntry::construct(found);

        // The password is checked by binding as the user, not by reading
        // anything: a directory need not expose a hash, and comparing one
        // would be the wrong way round even if it did.
        let bound = ldap
            .simple_bind(&found.dn, password)
            .await
            .map_err(|e| Error::bad(format!("{}: {e}", directory.name)))?;
        let accepted = bound.success().is_ok();
        let _ = ldap.unbind().await;

        if !accepted {
            return Ok(Outcome::Rejected);
        }

        let groups = found.attrs.get("memberOf").cloned().unwrap_or_default();
        Ok(Outcome::Authenticated(Entry {
            dn: found.dn,
            attributes: found.attrs,
            groups,
        }))
    }

    async fn create(
        &self,
        directory: &Directory,
        login: &str,
        password: &str,
        fields: &serde_json::Map<String, Value>,
    ) -> Result<Entry> {
        use ldap3::LdapConnAsync;

        let (connection, mut ldap) = LdapConnAsync::new(&directory.url)
            .await
            .map_err(|e| Error::bad(format!("could not reach {}: {e}", directory.name)))?;
        ldap3::drive!(connection);

        ldap.simple_bind(&directory.bind_dn, &directory.bind_password)
            .await
            .map_err(|e| Error::bad(format!("{}: {e}", directory.name)))?
            .success()
            .map_err(|_| {
                Error::Other(anyhow::anyhow!(
                    "{} refused Sluurp's own service account",
                    directory.name
                ))
            })?;

        let dn = format!("uid={},{}", escape_dn(login), directory.create_base);
        let mail = fields
            .get("email")
            .and_then(|v| v.as_str())
            .unwrap_or(login)
            .to_string();
        let surname = fields
            .get("family_name")
            .and_then(|v| v.as_str())
            .unwrap_or(login)
            .to_string();

        let attributes: Vec<(&str, std::collections::HashSet<&str>)> = vec![
            (
                "objectClass",
                ["inetOrgPerson", "organizationalPerson", "person", "top"]
                    .into_iter()
                    .collect(),
            ),
            ("uid", [login].into_iter().collect()),
            ("cn", [login].into_iter().collect()),
            ("sn", [surname.as_str()].into_iter().collect()),
            ("mail", [mail.as_str()].into_iter().collect()),
            ("userPassword", [password].into_iter().collect()),
        ];

        ldap.add(&dn, attributes)
            .await
            .map_err(|e| Error::bad(format!("{}: {e}", directory.name)))?
            .success()
            .map_err(|e| Error::bad(format!("{} refused the new account: {e}", directory.name)))?;
        let _ = ldap.unbind().await;

        Ok(Entry {
            dn,
            attributes: HashMap::from([
                ("uid".into(), vec![login.to_string()]),
                ("mail".into(), vec![mail]),
            ]),
            groups: vec![],
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn directory() -> Directory {
        Directory {
            name: "corp".into(),
            url: "ldaps://ldap.example.com".into(),
            bind_dn: "cn=sluurp,dc=example,dc=com".into(),
            bind_password: "service-secret".into(),
            user_base: "ou=people,dc=example,dc=com".into(),
            user_filter: default_filter(),
            attributes: default_attributes(),
            collection: "users".into(),
            provisioning: Provisioning::Mirror,
            defaults: HashMap::new(),
            group_map: HashMap::new(),
            create_base: String::new(),
            enabled: true,
        }
    }

    #[test]
    fn a_login_cannot_rewrite_the_filter() {
        let d = directory();
        // The attack: a filter matching every account, followed by a bind
        // against whichever came back first.
        let filter = d.filter_for("*)(uid=*");
        assert!(!filter.contains("*)("), "{filter}");
        assert!(filter.contains("\\2a\\29\\28uid=\\2a"), "{filter}");

        // An ordinary login is untouched.
        assert!(d.filter_for("ada").contains("(uid=ada)"));
    }

    #[test]
    fn filter_escaping_follows_the_specification() {
        assert_eq!(escape_filter("a*b"), "a\\2ab");
        assert_eq!(escape_filter("a(b)c"), "a\\28b\\29c");
        assert_eq!(escape_filter("a\\b"), "a\\5cb");
        assert_eq!(escape_filter("plain"), "plain");
    }

    #[test]
    fn dn_escaping_covers_the_significant_characters() {
        assert_eq!(escape_dn("a,b"), "a\\,b");
        assert_eq!(escape_dn("a+b"), "a\\+b");
        assert_eq!(escape_dn(" lead"), "\\ lead");
        assert_eq!(escape_dn("trail "), "trail\\ ");
        assert_eq!(escape_dn("#hash"), "\\#hash");
        assert_eq!(escape_dn("ada"), "ada");
    }

    #[test]
    fn a_plain_connection_is_refused_off_loopback() {
        let mut d = directory();
        d.url = "ldap://ldap.example.com".into();
        // A password crosses this on every sign-in.
        assert!(d.validate().is_err());

        d.url = "ldap://127.0.0.1:3890".into();
        assert!(d.validate().is_ok(), "a local test server should work");
    }

    #[test]
    fn a_filter_without_a_placeholder_is_refused() {
        let mut d = directory();
        d.user_filter = "(objectClass=person)".into();
        // Every sign-in would match the same entry, and the first one would
        // be bound against.
        assert!(d.validate().is_err());
    }

    #[test]
    fn creating_in_the_directory_needs_somewhere_to_put_it() {
        let mut d = directory();
        d.provisioning = Provisioning::Directory;
        assert!(d.validate().is_err());

        d.create_base = "ou=people,dc=example,dc=com".into();
        assert!(d.validate().is_ok());
    }

    #[test]
    fn the_service_password_is_never_in_the_public_view() {
        assert!(!directory().public().to_string().contains("service-secret"));
    }

    #[test]
    fn attributes_map_onto_record_fields() {
        let d = directory();
        let entry = Entry {
            dn: "uid=ada,ou=people,dc=example,dc=com".into(),
            attributes: HashMap::from([
                ("mail".into(), vec!["ada@example.com".into()]),
                ("givenName".into(), vec!["Ada".into()]),
                ("sn".into(), vec!["Lovelace".into()]),
                ("telephoneNumber".into(), vec!["555".into()]),
            ]),
            groups: vec![],
        };

        let record = d.record_from(&entry);
        assert_eq!(record["email"], "ada@example.com");
        assert_eq!(record["first_name"], "Ada");
        assert_eq!(record["family_name"], "Lovelace");
        // Only what was asked for: an attribute nobody mapped is not smuggled
        // into the record.
        assert!(record.get("telephoneNumber").is_none());
        assert_eq!(record["verified"], true);
    }

    #[test]
    fn attribute_names_are_matched_however_they_are_spelled() {
        // Directories are case-insensitive; a mapping written `givenName`
        // must still find `givenname`.
        let d = directory();
        let entry = Entry {
            dn: "uid=ada".into(),
            attributes: HashMap::from([("GIVENNAME".into(), vec!["Ada".into()])]),
            groups: vec![],
        };
        assert_eq!(d.record_from(&entry)["first_name"], "Ada");
    }

    #[test]
    fn groups_become_whatever_this_app_calls_them() {
        let mut d = directory();
        d.group_map = HashMap::from([(
            "cn=teachers,ou=groups,dc=example,dc=com".into(),
            HashMap::from([("roles".into(), json!(["teacher"]))]),
        )]);

        let entry = Entry {
            dn: "uid=edna".into(),
            attributes: HashMap::new(),
            // Directories vary in case, so the comparison does not.
            groups: vec!["CN=Teachers,OU=Groups,DC=example,DC=com".into()],
        };
        assert_eq!(d.record_from(&entry)["roles"], json!(["teacher"]));

        let outsider = Entry {
            groups: vec!["cn=other,dc=example,dc=com".into()],
            ..Default::default()
        };
        assert!(d.record_from(&outsider).get("roles").is_none());
    }

    #[test]
    fn defaults_fill_fields_the_directory_knows_nothing_about() {
        let mut d = directory();
        d.defaults = HashMap::from([
            ("org".into(), json!("springfieldes")),
            ("email".into(), json!("should be overridden")),
        ]);

        let entry = Entry {
            attributes: HashMap::from([("mail".into(), vec!["real@example.com".into()])]),
            ..Default::default()
        };
        let record = d.record_from(&entry);
        assert_eq!(record["org"], "springfieldes");
        // What the directory actually said wins over a default.
        assert_eq!(record["email"], "real@example.com");
    }
}
