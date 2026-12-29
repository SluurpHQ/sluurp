//! Signing in with an external provider.
//!
//! The provider is a small server this test runs, so the flow is exercised
//! end to end without reaching the network — and so the awkward cases (a
//! replayed state, a wrong verifier, an unverified email) can actually be
//! produced, which is not true of testing against Google.

use crate::harness::Server;
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

/// A provider that issues codes and answers with whatever profile it is given.
struct FakeProvider {
    pub base: String,
    /// What `/userinfo` returns.
    profile: Arc<Mutex<Value>>,
    /// Every token request it received, for asserting on what we sent.
    exchanges: Arc<Mutex<Vec<String>>>,
}

impl FakeProvider {
    async fn start(profile: Value) -> FakeProvider {
        use axum::extract::{Query, State};
        use axum::routing::{get, post};
        use std::collections::HashMap;

        let issued: Arc<Mutex<Vec<(String, String)>>> = Arc::new(Mutex::new(Vec::new()));
        let profile = Arc::new(Mutex::new(profile));
        let exchanges: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));

        #[derive(Clone)]
        struct St {
            issued: Arc<Mutex<Vec<(String, String)>>>,
            profile: Arc<Mutex<Value>>,
            exchanges: Arc<Mutex<Vec<String>>>,
        }

        let state = St {
            issued: issued.clone(),
            profile: profile.clone(),
            exchanges: exchanges.clone(),
        };

        let app = axum::Router::new()
            // The consent screen, which here just redirects straight back.
            .route(
                "/authorize",
                get(
                    |State(st): State<St>, Query(q): Query<HashMap<String, String>>| async move {
                        let code = format!("code-{}", st.issued.lock().unwrap().len());
                        st.issued.lock().unwrap().push((
                            code.clone(),
                            q.get("code_challenge").cloned().unwrap_or_default(),
                        ));
                        let back = q.get("redirect_uri").cloned().unwrap_or_default();
                        let state = q.get("state").cloned().unwrap_or_default();
                        axum::response::Redirect::temporary(&format!(
                            "{back}?code={code}&state={state}"
                        ))
                    },
                ),
            )
            .route(
                "/token",
                post(|State(st): State<St>, body: String| async move {
                    st.exchanges.lock().unwrap().push(body.clone());

                    let fields: HashMap<String, String> = body
                        .split('&')
                        .filter_map(|pair| pair.split_once('='))
                        .map(|(k, v)| (k.to_string(), percent_decode(v)))
                        .collect();

                    let code = fields.get("code").cloned().unwrap_or_default();
                    let verifier = fields.get("code_verifier").cloned().unwrap_or_default();
                    let issued = st.issued.lock().unwrap().clone();

                    let Some((_, challenge)) = issued.iter().find(|(c, _)| *c == code) else {
                        return axum::Json(json!({ "error": "invalid_grant" }));
                    };
                    // The whole point of PKCE: the code alone is not enough.
                    if sluurp::oauth::pkce(&verifier) != *challenge {
                        return axum::Json(json!({ "error": "invalid_grant" }));
                    }
                    axum::Json(json!({ "access_token": "provider-token", "token_type": "bearer" }))
                }),
            )
            .route(
                "/userinfo",
                get(|State(st): State<St>| async move {
                    axum::Json(st.profile.lock().unwrap().clone())
                }),
            )
            .with_state(state);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });

        FakeProvider {
            base: format!("http://127.0.0.1:{}", addr.port()),
            profile,
            exchanges,
        }
    }

    fn settings(&self, name: &str) -> Value {
        json!({
            "name": name,
            "client_id": "sluurp-test",
            "client_secret": "shhh",
            "auth_url": format!("{}/authorize", self.base),
            "token_url": format!("{}/token", self.base),
            "userinfo_url": format!("{}/userinfo", self.base),
            "scopes": ["openid", "email"],
            "collection": "users",
            "defaults": { "org": "springfieldes" }
        })
    }

    fn set_profile(&self, profile: Value) {
        *self.profile.lock().unwrap() = profile;
    }
}

fn percent_decode(text: &str) -> String {
    let bytes = text.replace('+', " ").into_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(byte) = u8::from_str_radix(
                std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("zz"),
                16,
            )
        {
            out.push(byte);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Walk the whole flow, returning the final URL the browser lands on.
async fn sign_in(s: &Server, provider: &str) -> String {
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();

    let start = client
        .get(format!(
            "{}/api/collections/users/oauth/{provider}?redirect=/done",
            s.base
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(start.status(), 307, "the sign-in did not begin");
    let to_provider = start.headers()["location"].to_str().unwrap().to_string();

    let consent = client.get(&to_provider).send().await.unwrap();
    let back = consent.headers()["location"].to_str().unwrap().to_string();

    let callback = client.get(&back).send().await.unwrap();
    let status = callback.status();
    let landing = callback
        .headers()
        .get("location")
        .map(|v| v.to_str().unwrap().to_string())
        .unwrap_or_default();
    if status != 307 {
        let body = callback.text().await.unwrap_or_default();
        panic!("the callback did not redirect: {status} {body}");
    }
    landing
}

fn token_from(landing: &str) -> String {
    landing
        .split_once("#token=")
        .unwrap_or_else(|| panic!("no token in {landing}"))
        .1
        .to_string()
}

async fn configure(s: &Server, settings: &Value) {
    let (status, body) = s.admin().post("/api/oauth/providers", settings).await;
    assert_eq!(status, 200, "{body}");
}

#[tokio::test]
async fn a_first_sign_in_creates_an_account_and_returns_a_usable_token() {
    let s = Server::start().await;
    s.seed_school().await;
    let provider = FakeProvider::start(json!({
        "sub": "provider-user-1",
        "email": "newcomer@example.test",
        "email_verified": true,
        "name": "New Comer"
    }))
    .await;
    configure(&s, &provider.settings("acme")).await;

    let landing = sign_in(&s, "acme").await;
    assert!(landing.starts_with("/done#token="), "{landing}");

    // The token is the ordinary one, so it works on the ordinary API.
    let token = token_from(&landing);
    let client = s.client_with_token(&token);
    let (status, me) = client.get("/api/collections/users/records").await;
    assert_eq!(status, 200, "{me}");

    let (_, page) = s
        .admin()
        .get("/api/collections/users/records?filter=email%20%3D%20%22newcomer%40example.test%22")
        .await;
    assert_eq!(page["totalItems"], 1, "{page}");
    // Verified because the provider said so, not because we assumed it.
    assert_eq!(page["items"][0]["verified"], true);
}

#[tokio::test]
async fn signing_in_twice_reuses_the_same_account() {
    let s = Server::start().await;
    s.seed_school().await;
    let provider = FakeProvider::start(json!({
        "sub": "provider-user-1",
        "email": "twice@example.test",
        "email_verified": true
    }))
    .await;
    configure(&s, &provider.settings("acme")).await;

    sign_in(&s, "acme").await;
    sign_in(&s, "acme").await;

    let (_, page) = s
        .admin()
        .get("/api/collections/users/records?filter=email%20%3D%20%22twice%40example.test%22")
        .await;
    assert_eq!(
        page["totalItems"], 1,
        "a second sign-in made a second account"
    );
}

#[tokio::test]
async fn a_changed_email_still_reaches_the_same_account() {
    let s = Server::start().await;
    s.seed_school().await;
    let provider = FakeProvider::start(json!({
        "sub": "stable-id",
        "email": "before@example.test",
        "email_verified": true
    }))
    .await;
    configure(&s, &provider.settings("acme")).await;
    sign_in(&s, "acme").await;

    // The person changed their address at the provider. The account id did
    // not, which is exactly why the link is on the id.
    provider.set_profile(json!({
        "sub": "stable-id",
        "email": "after@example.test",
        "email_verified": true
    }));
    sign_in(&s, "acme").await;

    let (_, page) = s
        .admin()
        .get("/api/collections/users/records?perPage=200")
        .await;
    let matching = page["items"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|u| u["email"] == "before@example.test" || u["email"] == "after@example.test")
        .count();
    assert_eq!(matching, 1, "a changed address made a second account");
}

#[tokio::test]
async fn a_verified_address_links_to_an_existing_user() {
    let s = Server::start().await;
    s.seed_school().await;
    let provider = FakeProvider::start(json!({
        "sub": "edna-at-provider",
        "email": "edna@springfield.k12.us",
        "email_verified": true
    }))
    .await;
    configure(&s, &provider.settings("acme")).await;

    let landing = sign_in(&s, "acme").await;
    let token = token_from(&landing);

    // Signed in as Edna herself, not as a new account wearing her address.
    let (_, page) = s
        .admin()
        .get("/api/collections/users/records?filter=email%20%3D%20%22edna%40springfield.k12.us%22")
        .await;
    assert_eq!(page["totalItems"], 1, "{page}");

    let client = s.client_with_token(&token);
    let (status, _) = client.get("/api/collections/absences/records").await;
    assert_eq!(status, 200);
}

#[tokio::test]
async fn an_unverified_address_never_links_to_an_existing_user() {
    let s = Server::start().await;
    s.seed_school().await;
    // The attack: claim someone's address at a provider that does not check.
    let provider = FakeProvider::start(json!({
        "sub": "impostor",
        "email": "edna@springfield.k12.us",
        "email_verified": false
    }))
    .await;
    configure(&s, &provider.settings("acme")).await;

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let start = client
        .get(format!("{}/api/collections/users/oauth/acme", s.base))
        .send()
        .await
        .unwrap();
    let consent = client
        .get(start.headers()["location"].to_str().unwrap())
        .send()
        .await
        .unwrap();
    let callback = client
        .get(consent.headers()["location"].to_str().unwrap())
        .send()
        .await
        .unwrap();

    // Not linked, and not quietly given a near-duplicate account either: the
    // app's own uniqueness on (org, email) refuses it, which is the schema
    // doing exactly the job it was written for.
    assert!(
        callback.status().is_client_error(),
        "an unverified claim to someone else's address was accepted"
    );

    let (_, page) = s
        .admin()
        .get("/api/collections/users/records?filter=email%20%3D%20%22edna%40springfield.k12.us%22&perPage=50")
        .await;
    assert_eq!(page["totalItems"], 1, "{page}");
    assert_eq!(page["items"][0]["id"], "ednakrabappel", "Edna is untouched");
}

#[tokio::test]
async fn a_provider_that_may_not_create_accounts_refuses_a_stranger() {
    let s = Server::start().await;
    s.seed_school().await;
    let provider = FakeProvider::start(json!({
        "sub": "stranger",
        "email": "nobody@example.test",
        "email_verified": true
    }))
    .await;

    let mut settings = provider.settings("acme");
    settings["create_accounts"] = json!(false);
    configure(&s, &settings).await;

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let start = client
        .get(format!("{}/api/collections/users/oauth/acme", s.base))
        .send()
        .await
        .unwrap();
    let consent = client
        .get(start.headers()["location"].to_str().unwrap())
        .send()
        .await
        .unwrap();
    let callback = client
        .get(consent.headers()["location"].to_str().unwrap())
        .send()
        .await
        .unwrap();

    assert_eq!(callback.status(), 403, "a stranger was let in");
    let (_, page) = s
        .admin()
        .get("/api/collections/users/records?perPage=200")
        .await;
    assert!(
        !page.to_string().contains("nobody@example.test"),
        "an account was created anyway"
    );
}

#[tokio::test]
async fn the_request_to_the_provider_carries_pkce() {
    let s = Server::start().await;
    s.seed_school().await;
    let provider = FakeProvider::start(json!({ "sub": "x", "email": "x@example.test" })).await;
    configure(&s, &provider.settings("acme")).await;

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let start = client
        .get(format!("{}/api/collections/users/oauth/acme", s.base))
        .send()
        .await
        .unwrap();
    let url = start.headers()["location"].to_str().unwrap();

    assert!(url.contains("code_challenge="), "{url}");
    assert!(url.contains("code_challenge_method=S256"), "{url}");
    assert!(url.contains("response_type=code"), "{url}");
    // The verifier itself must never leave this process.
    assert!(!url.contains("code_verifier"), "{url}");
}

#[tokio::test]
async fn a_replayed_callback_fails() {
    let s = Server::start().await;
    s.seed_school().await;
    let provider = FakeProvider::start(json!({
        "sub": "replay",
        "email": "replay@example.test",
        "email_verified": true
    }))
    .await;
    configure(&s, &provider.settings("acme")).await;

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();
    let start = client
        .get(format!("{}/api/collections/users/oauth/acme", s.base))
        .send()
        .await
        .unwrap();
    let consent = client
        .get(start.headers()["location"].to_str().unwrap())
        .send()
        .await
        .unwrap();
    let back = consent.headers()["location"].to_str().unwrap().to_string();

    let first = client.get(&back).send().await.unwrap();
    assert_eq!(first.status(), 307, "the first callback should work");

    // The state is consumed, so the same URL in a history or a log is spent.
    let second = client.get(&back).send().await.unwrap();
    assert!(second.status().is_client_error(), "a replay was accepted");
}

#[tokio::test]
async fn a_forged_state_fails() {
    let s = Server::start().await;
    s.seed_school().await;
    let provider = FakeProvider::start(json!({ "sub": "x", "email": "x@example.test" })).await;
    configure(&s, &provider.settings("acme")).await;

    let client = reqwest::Client::new();
    let response = client
        .get(format!(
            "{}/api/oauth/callback/acme?code=anything&state=made-up",
            s.base
        ))
        .send()
        .await
        .unwrap();
    assert!(response.status().is_client_error());
}

#[tokio::test]
async fn the_token_arrives_in_the_fragment_not_the_query() {
    let s = Server::start().await;
    s.seed_school().await;
    let provider = FakeProvider::start(json!({
        "sub": "frag",
        "email": "frag@example.test",
        "email_verified": true
    }))
    .await;
    configure(&s, &provider.settings("acme")).await;

    let landing = sign_in(&s, "acme").await;
    // A query string lands in access logs, referrer headers and history; a
    // fragment is never sent to a server.
    assert!(landing.contains("#token="), "{landing}");
    assert!(!landing.contains("?token="), "{landing}");
}

#[tokio::test]
async fn the_return_address_cannot_be_anywhere() {
    let s = Server::start().await;
    s.seed_school().await;
    let provider = FakeProvider::start(json!({ "sub": "x", "email": "x@example.test" })).await;
    configure(&s, &provider.settings("acme")).await;

    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .unwrap();

    for wanted in [
        "https://evil.example/steal",
        "//evil.example/steal",
        "http://evil.example",
    ] {
        let response = client
            .get(format!(
                "{}/api/collections/users/oauth/acme?redirect={}",
                s.base,
                sluurp::oauth::encode(wanted)
            ))
            .send()
            .await
            .unwrap();
        assert!(
            response.status().is_client_error(),
            "{wanted} was accepted as a return address"
        );
    }
}

#[tokio::test]
async fn a_provider_cannot_be_pointed_at_another_collection() {
    let s = Server::start().await;
    s.seed_school().await;
    let provider = FakeProvider::start(json!({ "sub": "x", "email": "x@example.test" })).await;
    configure(&s, &provider.settings("acme")).await;

    // The provider signs in to `users`; a URL must not redirect that at the
    // administrators' collection.
    let (status, _) = s
        .anon()
        .get("/api/collections/_superusers/oauth/acme")
        .await;
    assert!(status >= 400, "a sign-in was aimed at _superusers");
}

#[tokio::test]
async fn the_client_secret_is_write_only() {
    let s = Server::start().await;
    s.seed_school().await;
    let provider = FakeProvider::start(json!({
        "sub": "secret-check",
        "email": "secret@example.test",
        "email_verified": true
    }))
    .await;
    configure(&s, &provider.settings("acme")).await;

    let (status, listed) = s.admin().get("/api/oauth/providers").await;
    assert_eq!(status, 200);
    assert!(!listed.to_string().contains("shhh"), "{listed}");

    // Saving without a secret keeps the stored one rather than clearing it,
    // so an edit form that cannot show the secret can still save.
    let mut without = provider.settings("acme");
    without["client_secret"] = json!("");
    without["scopes"] = json!(["openid"]);
    configure(&s, &without).await;

    let landing = sign_in(&s, "acme").await;
    assert!(
        landing.contains("#token="),
        "the secret was lost: {landing}"
    );
}

#[tokio::test]
async fn only_an_administrator_may_configure_a_provider() {
    let s = Server::start().await;
    s.seed_school().await;
    let provider = FakeProvider::start(json!({ "sub": "x" })).await;

    let edna = s
        .login(
            "users",
            "edna@springfield.k12.us",
            crate::harness::USER_PASSWORD,
        )
        .await;
    let (status, _) = edna
        .post("/api/oauth/providers", &provider.settings("acme"))
        .await;
    assert!(status >= 400, "a teacher configured a provider");
}

#[tokio::test]
async fn a_disabled_provider_is_not_there() {
    let s = Server::start().await;
    s.seed_school().await;
    let provider = FakeProvider::start(json!({ "sub": "x" })).await;
    let mut settings = provider.settings("acme");
    settings["enabled"] = json!(false);
    configure(&s, &settings).await;

    let (status, _) = s.anon().get("/api/collections/users/oauth/acme").await;
    assert_eq!(status, 404);
}

#[tokio::test]
async fn the_exchange_sends_the_verifier_and_the_secret() {
    let s = Server::start().await;
    s.seed_school().await;
    let provider = FakeProvider::start(json!({
        "sub": "check",
        "email": "check@example.test",
        "email_verified": true
    }))
    .await;
    configure(&s, &provider.settings("acme")).await;

    sign_in(&s, "acme").await;

    let exchanges = provider.exchanges.lock().unwrap().clone();
    assert_eq!(exchanges.len(), 1, "expected one token request");
    let body = &exchanges[0];
    assert!(body.contains("grant_type=authorization_code"), "{body}");
    assert!(body.contains("code_verifier="), "{body}");
    assert!(body.contains("client_secret=shhh"), "{body}");
}

/// A provider is a first factor like a password: a record with a second
/// factor is sent to the page that asks for it, with the challenge in the
/// fragment, and the code then finishes the sign-in.
#[tokio::test]
async fn a_provider_sign_in_still_asks_for_the_second_factor() {
    let clock = Arc::new(sluurp::sys::FixedClock::new("2026-01-01T00:00:00Z"));
    let s = Server::start_with_sys(sluurp::sys::Sys {
        clock: clock.clone(),
        ..sluurp::sys::Sys::deterministic()
    })
    .await;
    s.seed_school().await;
    let provider = FakeProvider::start(json!({
        "sub": "provider-user-2fa",
        "email": "careful@example.test",
        "email_verified": true,
        "name": "Care Ful"
    }))
    .await;
    configure(&s, &provider.settings("acme")).await;

    let first = sign_in(&s, "acme").await;
    let secret = enroll(&s, &token_from(&first)).await;

    let landing = sign_in(&s, "acme").await;
    assert!(
        !landing.contains("#token="),
        "no session before the code: {landing}"
    );
    assert!(
        landing.starts_with("/_/signin?collection=users&redirect=%2Fdone#mfa="),
        "{landing}"
    );
    let ticket = landing.split_once("#mfa=").unwrap().1;
    // A code is good once: the next one, thirty seconds on.
    clock.set("2026-01-01T00:00:30Z");
    let (status, body) = s
        .anon()
        .post(
            "/api/collections/users/2fa/verify",
            &json!({ "ticket": ticket, "code": code_at_oauth(&secret, 1_767_225_630) }),
        )
        .await;
    assert_eq!(status, 200, "{body}");
    assert!(body["token"].is_string());
}

/// The code an authenticator shows at `secs`.
fn code_at_oauth(secret: &str, secs: i64) -> String {
    let bytes = sluurp::totp::decode(secret).expect("a base32 secret");
    sluurp::totp::code_at(&bytes, sluurp::totp::step_of(secs))
}

/// Turn a second factor on for whoever holds `token`.
async fn enroll(s: &Server, token: &str) -> String {
    let me = s.client_with_token(token);
    let (status, body) = me
        .post("/api/collections/users/2fa/setup", &json!({}))
        .await;
    assert_eq!(status, 200, "{body}");
    let secret = body["secret"].as_str().unwrap().to_string();
    let (status, body) = me
        .post(
            "/api/collections/users/2fa/enable",
            &json!({ "code": code_at_oauth(&secret, 1_767_225_600) }),
        )
        .await;
    assert_eq!(status, 204, "{body}");
    secret
}
