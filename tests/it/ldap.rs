//! User federation against a directory.
//!
//! The directory is a fake, injected through the same seam the clock uses. An
//! LDAP server is a large thing to stand up in a test, and what is worth
//! testing — which account a sign-in lands on, what is written back, who is
//! refused — does not need a real one. The LDAP wire protocol itself is the
//! `ldap3` crate's business; the escaping that protects it has its own tests
//! beside the code.

use crate::harness::{Server, USER_PASSWORD};
use serde_json::{Value, json};
use sluurp::ldap::{Client, Directory, Entry, Outcome};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

/// One account as the fake holds it: what it knows and what it belongs to.
#[derive(Clone, Default)]
struct Person {
    password: String,
    attributes: HashMap<String, Vec<String>>,
    groups: Vec<String>,
}

/// How a test describes an account: login, password, attributes, groups.
type Described<'a> = (&'a str, &'a str, &'a [(&'a str, &'a str)], &'a [&'a str]);

/// A directory holding a handful of accounts.
#[derive(Default)]
struct FakeDirectory {
    people: Mutex<HashMap<String, Person>>,
    /// Filters the server was asked for, to prove the login was escaped.
    searched: Mutex<Vec<String>>,
    /// Entries created through `provisioning: directory`.
    created: Mutex<Vec<String>>,
}

impl FakeDirectory {
    fn with(people: &[Described]) -> Arc<FakeDirectory> {
        let fake = FakeDirectory::default();
        for (login, password, attributes, groups) in people {
            fake.people.lock().unwrap().insert(
                login.to_string(),
                Person {
                    password: password.to_string(),
                    attributes: attributes
                        .iter()
                        .map(|(k, v)| (k.to_string(), vec![v.to_string()]))
                        .collect(),
                    groups: groups.iter().map(|g| g.to_string()).collect(),
                },
            );
        }
        Arc::new(fake)
    }
}

#[async_trait::async_trait]
impl Client for FakeDirectory {
    async fn authenticate(
        &self,
        directory: &Directory,
        login: &str,
        password: &str,
    ) -> sluurp::error::Result<Outcome> {
        // Record what the filter looked like: this is where an unescaped
        // login would show up.
        self.searched
            .lock()
            .unwrap()
            .push(directory.filter_for(login));

        let people = self.people.lock().unwrap();
        // The fake matches on the login only, which stands in for the search;
        // the real filter is exercised by the escaping tests.
        let Some(person) = people.get(login) else {
            return Ok(Outcome::Unknown);
        };
        if person.password != password || password.is_empty() {
            return Ok(Outcome::Rejected);
        }
        Ok(Outcome::Authenticated(Entry {
            dn: format!("uid={login},{}", directory.user_base),
            attributes: person.attributes.clone(),
            groups: person.groups.clone(),
        }))
    }

    async fn create(
        &self,
        directory: &Directory,
        login: &str,
        password: &str,
        fields: &serde_json::Map<String, Value>,
    ) -> sluurp::error::Result<Entry> {
        let email = fields
            .get("email")
            .and_then(|v| v.as_str())
            .unwrap_or(login)
            .to_string();
        self.people.lock().unwrap().insert(
            login.to_string(),
            Person {
                password: password.to_string(),
                attributes: HashMap::from([("mail".into(), vec![email.clone()])]),
                groups: vec![],
            },
        );

        let dn = format!("uid={login},{}", directory.create_base);
        self.created.lock().unwrap().push(dn.clone());
        Ok(Entry {
            dn,
            attributes: HashMap::from([("mail".into(), vec![email])]),
            groups: vec![],
        })
    }
}

async fn server_with(fake: Arc<FakeDirectory>) -> Server {
    Server::start_with_sys(sluurp::sys::Sys::deterministic().with_directory(fake)).await
}

fn settings(extra: Value) -> Value {
    let mut base = json!({
        "name": "corp",
        "url": "ldaps://ldap.example.com",
        "bind_dn": "cn=sluurp,dc=example,dc=com",
        "bind_password": "service-secret",
        "user_base": "ou=people,dc=example,dc=com",
        "collection": "users",
        "attributes": { "email": "mail", "first_name": "givenName", "family_name": "sn" },
        "defaults": { "org": "springfieldes" }
    });
    for (key, value) in extra.as_object().unwrap() {
        base[key] = value.clone();
    }
    base
}

async fn configure(s: &Server, value: &Value) {
    let (status, body) = s.admin().post("/api/directories", value).await;
    assert_eq!(status, 200, "{body}");
}

#[tokio::test]
async fn a_directory_account_signs_in_and_is_mirrored() {
    let fake = FakeDirectory::with(&[(
        "ada@example.com",
        "directory-password",
        &[
            ("mail", "ada@example.com"),
            ("givenName", "Ada"),
            ("sn", "Lovelace"),
        ],
        &[],
    )]);
    let s = server_with(fake).await;
    s.seed_school().await;
    configure(&s, &settings(json!({}))).await;

    let (status, body) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": "ada@example.com", "password": "directory-password" }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert!(body["token"].is_string());
    assert_eq!(body["record"]["first_name"], "Ada");
    assert_eq!(body["record"]["family_name"], "Lovelace");
    // A field the directory knows nothing about, supplied by the settings.
    assert_eq!(body["record"]["org"], "springfieldes");

    // The mirrored record is an ordinary one, so the rest of the app works.
    let client = s.client_with_token(body["token"].as_str().unwrap());
    let (status, _) = client.get("/api/collections/absences/records").await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn the_directory_password_is_never_stored_here() {
    let fake = FakeDirectory::with(&[(
        "ada@example.com",
        "directory-password",
        &[("mail", "ada@example.com")],
        &[],
    )]);
    let s = server_with(fake).await;
    s.seed_school().await;
    configure(&s, &settings(json!({}))).await;

    s.anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": "ada@example.com", "password": "directory-password" }),
        )
        .await;

    // A copy of this database must not carry the company's passwords.
    let (_, page) = s
        .admin()
        .get("/api/collections/users/records?filter=email%20%3D%20%22ada%40example.com%22")
        .await;
    assert_eq!(page["totalItems"], 1);
    assert!(
        !page.to_string().contains("directory-password"),
        "the directory password was stored: {page}"
    );

    // And the mirrored record has no password that works instead of the
    // directory's.
    let (status, _) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": "ada@example.com", "password": "" }),
        )
        .await;
    assert_eq!(status, 401);
}

#[tokio::test]
async fn a_wrong_password_is_refused_rather_than_falling_back() {
    // Edna has a local password from before the company moved to LDAP. Once
    // the directory holds her account, that old password must stop working —
    // otherwise revoking someone in LDAP would not revoke them here.
    let fake = FakeDirectory::with(&[(
        "edna@springfield.k12.us",
        "new-directory-password",
        &[("mail", "edna@springfield.k12.us")],
        &[],
    )]);
    let s = server_with(fake).await;
    s.seed_school().await;
    configure(&s, &settings(json!({}))).await;

    let (status, _) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": "edna@springfield.k12.us", "password": USER_PASSWORD }),
        )
        .await;
    assert_eq!(status, 401, "a stale local password outlived the directory");

    let (status, body) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({
                "identity": "edna@springfield.k12.us",
                "password": "new-directory-password"
            }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    // The same account, not a second one wearing her address.
    assert_eq!(body["record"]["id"], "ednakrabappel");
}

#[tokio::test]
async fn an_account_the_directory_does_not_have_still_signs_in_locally() {
    let fake = FakeDirectory::with(&[("someone@example.com", "x", &[], &[])]);
    let s = server_with(fake).await;
    s.seed_school().await;
    configure(&s, &settings(json!({}))).await;

    // Lisa is not in the directory, so the local password path still runs.
    let (status, body) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": "lisa@springfield.k12.us", "password": USER_PASSWORD }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
}

#[tokio::test]
async fn the_directory_is_authoritative_about_what_it_knows() {
    let fake = FakeDirectory::with(&[(
        "edna@springfield.k12.us",
        "pw",
        &[
            ("mail", "edna@springfield.k12.us"),
            ("givenName", "Edna"),
            ("sn", "Krabappel-Flanders"),
        ],
        &[],
    )]);
    let s = server_with(fake).await;
    s.seed_school().await;
    configure(&s, &settings(json!({}))).await;

    let (_, body) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": "edna@springfield.k12.us", "password": "pw" }),
        )
        .await;

    // She married. The directory knows; this copy learns on the next sign-in
    // rather than waiting for somebody to notice.
    assert_eq!(body["record"]["family_name"], "Krabappel-Flanders");
    let (_, stored) = s
        .admin()
        .get("/api/collections/users/records/ednakrabappel")
        .await;
    assert_eq!(stored["family_name"], "Krabappel-Flanders");
}

#[tokio::test]
async fn groups_become_this_apps_roles() {
    let fake = FakeDirectory::with(&[(
        "head@example.com",
        "pw",
        &[("mail", "head@example.com")],
        &["CN=Teachers,OU=Groups,DC=example,DC=com"],
    )]);
    let s = server_with(fake).await;
    s.seed_school().await;
    configure(
        &s,
        &settings(json!({
            "group_map": {
                "cn=teachers,ou=groups,dc=example,dc=com": { "roles": ["teacher"] },
                "cn=admins,ou=groups,dc=example,dc=com": { "roles": ["admin"] }
            }
        })),
    )
    .await;

    let (status, body) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": "head@example.com", "password": "pw" }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    // Matched despite the directory's own capitalisation.
    assert_eq!(body["record"]["roles"], json!(["teacher"]));
}

#[tokio::test]
async fn provisioning_none_verifies_the_password_but_admits_nobody_new() {
    let fake = FakeDirectory::with(&[(
        "stranger@example.com",
        "pw",
        &[("mail", "stranger@example.com")],
        &[],
    )]);
    let s = server_with(fake).await;
    s.seed_school().await;
    configure(&s, &settings(json!({ "provisioning": "none" }))).await;

    let (status, body) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": "stranger@example.com", "password": "pw" }),
        )
        .await;
    // The password was right and they still may not in — which somebody
    // decided on purpose, so it is said plainly rather than as a bad password.
    assert_eq!(status, 403, "{body}");

    let (_, page) = s
        .admin()
        .get("/api/collections/users/records?perPage=200")
        .await;
    assert!(!page.to_string().contains("stranger@example.com"));
}

#[tokio::test]
async fn an_account_can_be_created_in_the_directory_itself() {
    let fake = FakeDirectory::with(&[]);
    let s = server_with(fake.clone()).await;
    s.seed_school().await;
    configure(
        &s,
        &settings(json!({
            "provisioning": "directory",
            "create_base": "ou=people,dc=example,dc=com"
        })),
    )
    .await;

    let (status, body) = s
        .admin()
        .post(
            "/api/directories/corp/accounts",
            &json!({
                "login": "newcomer@example.com",
                "password": "first-password",
                "fields": { "email": "newcomer@example.com" }
            }),
        )
        .await;
    assert_eq!(status, 201, "{body}");
    assert!(body["dn"].as_str().unwrap().contains("ou=people"), "{body}");

    // It exists there, so it can sign in — which is the point of putting it
    // there rather than here.
    let (status, signed_in) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": "newcomer@example.com", "password": "first-password" }),
        )
        .await;
    assert_eq!(status, 200, "{signed_in}");
    assert_eq!(fake.created.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn creating_in_the_directory_is_refused_when_that_is_not_the_arrangement() {
    let fake = FakeDirectory::with(&[]);
    let s = server_with(fake).await;
    configure(&s, &settings(json!({ "provisioning": "mirror" }))).await;

    let (status, _) = s
        .admin()
        .post(
            "/api/directories/corp/accounts",
            &json!({ "login": "x@example.com", "password": "pw" }),
        )
        .await;
    assert_eq!(status, 400);
}

#[tokio::test]
async fn a_login_is_escaped_before_it_reaches_a_filter() {
    let fake = FakeDirectory::with(&[]);
    let s = server_with(fake.clone()).await;
    s.seed_school().await;
    configure(&s, &settings(json!({}))).await;

    s.anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": "*)(uid=*", "password": "anything" }),
        )
        .await;

    let searched = fake.searched.lock().unwrap().clone();
    assert_eq!(searched.len(), 1, "the directory was not searched");
    // A filter matching every account, followed by a bind against whichever
    // came back first, is the attack this prevents.
    assert!(!searched[0].contains("*)("), "{}", searched[0]);
    assert!(searched[0].contains("\\2a"), "{}", searched[0]);
}

#[tokio::test]
async fn the_service_password_is_write_only() {
    let fake =
        FakeDirectory::with(&[("ada@example.com", "pw", &[("mail", "ada@example.com")], &[])]);
    let s = server_with(fake).await;
    s.seed_school().await;
    configure(&s, &settings(json!({}))).await;

    let (status, listed) = s.admin().get("/api/directories").await;
    assert_eq!(status, 200);
    assert!(!listed.to_string().contains("service-secret"), "{listed}");

    // Saving without one keeps the stored password rather than clearing it.
    let mut without = settings(json!({}));
    without["bind_password"] = json!("");
    configure(&s, &without).await;

    let (_, stored) = s.admin().get("/api/directories").await;
    assert_eq!(stored["items"][0]["name"], "corp");

    let (status, _) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": "ada@example.com", "password": "pw" }),
        )
        .await;
    assert_eq!(status, 200, "the service password was lost on an edit");
}

#[tokio::test]
async fn only_an_administrator_may_configure_a_directory() {
    let fake = FakeDirectory::with(&[]);
    let s = server_with(fake).await;
    s.seed_school().await;

    let edna = s
        .login("users", "edna@springfield.k12.us", USER_PASSWORD)
        .await;
    let (status, _) = edna.post("/api/directories", &settings(json!({}))).await;
    assert!(status >= 400, "a teacher configured a directory");

    let (status, _) = edna.get("/api/directories").await;
    assert!(status >= 400, "a teacher read the directory settings");
}

#[tokio::test]
async fn a_disabled_directory_is_not_consulted() {
    let fake = FakeDirectory::with(&[(
        "edna@springfield.k12.us",
        "directory-password",
        &[("mail", "edna@springfield.k12.us")],
        &[],
    )]);
    let s = server_with(fake).await;
    s.seed_school().await;
    configure(&s, &settings(json!({ "enabled": false }))).await;

    // The local password works again, because nothing is federating now.
    let (status, _) = s
        .anon()
        .post(
            "/api/collections/users/auth-with-password",
            &json!({ "identity": "edna@springfield.k12.us", "password": USER_PASSWORD }),
        )
        .await;
    assert_eq!(status, 200);
}

/// The directory is a first factor like a password: a record with a second
/// factor is asked for it, not signed straight in.
#[tokio::test]
async fn a_directory_sign_in_still_asks_for_the_second_factor() {
    let fake = FakeDirectory::with(&[(
        "ada@example.com",
        "directory-password",
        &[
            ("mail", "ada@example.com"),
            ("givenName", "Ada"),
            ("sn", "Lovelace"),
        ],
        &[],
    )]);
    let s = server_with(fake).await;
    s.seed_school().await;
    configure(&s, &settings(json!({}))).await;
    let sign_in = || async {
        s.anon()
            .post(
                "/api/collections/users/auth-with-password",
                &json!({ "identity": "ada@example.com", "password": "directory-password" }),
            )
            .await
    };

    let (status, first) = sign_in().await;
    assert_eq!(status, 200, "{first}");
    enroll(&s, first["token"].as_str().unwrap()).await;

    let (status, again) = sign_in().await;
    assert_eq!(status, 200, "{again}");
    assert_eq!(again["mfaRequired"], true, "{again}");
    assert!(
        again.get("token").is_none(),
        "no session before the code: {again}"
    );
}

/// The code an authenticator shows at the deterministic clock's start.
fn code_now(secret: &str) -> String {
    let bytes = sluurp::totp::decode(secret).expect("a base32 secret");
    sluurp::totp::code_at(&bytes, sluurp::totp::step_of(1_767_225_600))
}

/// Turn a second factor on for whoever holds `token`.
async fn enroll(s: &Server, token: &str) {
    let me = s.client_with_token(token);
    let (status, body) = me
        .post("/api/collections/users/2fa/setup", &json!({}))
        .await;
    assert_eq!(status, 200, "{body}");
    let secret = body["secret"].as_str().unwrap().to_string();
    let (status, body) = me
        .post(
            "/api/collections/users/2fa/enable",
            &json!({ "code": code_now(&secret) }),
        )
        .await;
    assert_eq!(status, 204, "{body}");
}
