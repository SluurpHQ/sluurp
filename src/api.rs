//! HTTP surface.
//!
//! Paths are shaped `/api/collections/:name/records`, so the URL says what it
//! addresses and a collection's endpoints are predictable without reading
//! documentation.

mod batch;
mod reset;
mod signin_link;
mod two_factor;
use crate::apps::{App, Registry as AppRegistry};
use crate::auth::{self, Auth};
use crate::error::{Error, Result};
use crate::metrics::Metrics;
use crate::projects::{DEFAULT_PROJECT, Projects};
use crate::realtime::{Action as RtAction, Hub, Subscription};
use crate::schema::{Collection, NewCollection};
use crate::storage::{ListQuery, Page, Record, Storage};
use crate::sys::Sys;
use axum::body::Body;
use axum::extract::{DefaultBodyLimit, FromRequestParts, Path, Query, State};
use axum::http::StatusCode;
use axum::http::header::AUTHORIZATION;
use axum::http::request::Parts;
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::response::{IntoResponse, Redirect, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures::stream::Stream;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::sync::Arc;

#[derive(Clone)]
pub struct AppState {
    pub projects: Arc<Projects>,
    pub sys: Sys,
    pub hub: Arc<Hub>,
    pub metrics: Arc<Metrics>,
    pub limiter: Arc<crate::ratelimit::Limiter>,
    /// Scheduled jobs' recent runs, for the ticker and the dashboard.
    pub crons: Arc<crate::crons::Crons>,
    pub apps: Arc<AppRegistry>,
    pub live: Arc<crate::live::Sessions>,
    /// Who this process is, for sessions that must come back to it.
    pub node: Arc<crate::cluster::Identity>,
    /// Who is in which ephemeral topic, for the sockets.
    pub rooms: Arc<crate::ws::Rooms>,
    /// The directory being served at `/`, when one is.
    ///
    /// Views, functions and hooks normally come out of a bundle, which is
    /// how they roll back with the app that ships them. During development
    /// there is no bundle yet — `sluurp serve --public app` is the loop — so
    /// the same files are read from disk instead. Without this, a live view
    /// could only be tried after publishing it, which is no way to write one.
    pub public_dir: Option<std::path::PathBuf>,
    /// The finished router, set once it is built: server components load
    /// their modules through it, as the browser would (see `server_jsx`).
    pub router: Arc<std::sync::OnceLock<axum::Router>>,
    /// More frontends, each at `/<name>/`; see `mounts`.
    pub mounts: Arc<Vec<crate::mounts::Mount>>,
    /// The generated utility stylesheet, and what it was generated from.
    ///
    /// One per process rather than one per app: the cache holds a single
    /// entry keyed by the fingerprint of its inputs, so two apps would evict
    /// each other. That is a real limit and an acceptable one — the common
    /// deployment serves one frontend — and the fix when it matters is a map
    /// rather than a rethink.
    pub styles: Arc<crate::tailwind::serve::Cache>,
}

impl AppState {
    /// Serve app files from this directory when no bundle has one.
    pub fn serving(mut self, dir: Option<std::path::PathBuf>) -> Self {
        self.public_dir = dir;
        self
    }

    /// Serve these frontends too, each at `/<name>/`.
    pub fn mounting(mut self, mounts: Vec<crate::mounts::Mount>) -> Self {
        self.mounts = Arc::new(mounts);
        self
    }

    /// Announce this node at an address other nodes can reach.
    pub fn at(mut self, id: String, address: String) -> Self {
        self.node = Arc::new(crate::cluster::Identity { id, address });
        self
    }

    pub fn new(projects: Arc<Projects>, sys: Sys) -> Self {
        let sys_id = sys.ids.new_id();
        AppState {
            limiter: {
                crate::guard::keep_in(projects.clone());
                crate::ratelimit::Limiter::new(projects.clone())
            },
            crons: crate::crons::Crons::new(),
            projects,
            sys,
            hub: Hub::new(),
            metrics: Metrics::new(),
            apps: AppRegistry::new(),
            // A node with no address does not accept forwarded requests, so
            // its sessions are its own. A single process needs nothing else.
            node: Arc::new(crate::cluster::Identity {
                id: sys_id,
                address: String::new(),
            }),
            public_dir: None,
            router: Arc::new(std::sync::OnceLock::new()),
            mounts: Arc::new(Vec::new()),
            styles: Arc::new(crate::tailwind::serve::Cache::default()),
            rooms: crate::ws::Rooms::new(),
            live: crate::live::Sessions::new(),
        }
    }
}

/// Header clients send to select a project; falls back to `?project=`, then
/// to the single default project so that simple installs need neither.
pub const PROJECT_HEADER: &str = "x-sluurp-project";

/// The request's project and the identity behind it.
///
/// Both are resolved in one extractor because the token is signed with the
/// project's own secret: a token is only meaningful once the project is known.
#[derive(Clone)]
pub struct Ctx {
    /// Who the request came from: address, location and browser, for the security log.
    pub client: crate::security::Client,
    pub db: Arc<dyn Storage>,
    pub auth: Auth,
    /// Which project this request addresses; needed to locate uploads.
    pub project: String,
    pub projects: Arc<Projects>,
    pub hub: Arc<Hub>,
    /// The live rooms (`page:<id>`…), for what is said in them.
    pub rooms: Arc<crate::ws::Rooms>,
    pub sys: Sys,
    /// The app whose hostname this request arrived on, when one claims it.
    pub app: Option<App>,
    /// The directory being served at `/`, when one is.
    pub public_dir: Option<std::path::PathBuf>,
    /// The mounted frontend the call comes from, when it is one; see
    /// `mounts`.
    pub mount: Option<String>,
    /// The language to answer in: `Accept-Language`, as `messages` reads it.
    pub lang: &'static str,
    /// A request's body that is a file (a picture, any type not JSON or text), for `ctx.blobs.keep`: its type and bytes.
    pub upload: Option<(String, axum::body::Bytes)>,
    /// A request's body of text (JSON, a form, XML) exactly as it came, for what checks a signature over it: `ctx.rawBody`.
    pub raw: Option<String>,
    /// Where a function streams its lines (`ctx.write`), when the caller asked for `application/x-ndjson`.
    pub lines: Option<tokio::sync::mpsc::UnboundedSender<String>>,
    /// The server's state, for writes made as the REST API makes them (`ctx.rest` in a plugin: live views refreshed).
    pub state: AppState,
}

impl std::fmt::Debug for Ctx {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ctx").field("project", &self.project).field("auth", &self.auth.id).finish_non_exhaustive()
    }
}

impl Ctx {
    /// The hook guarding a collection, if the app serving this request ships
    /// one.
    ///
    /// Absent app, absent file and unreadable file all mean the same thing —
    /// no hook — because a collection without one is the ordinary case, not an
    /// error.
    async fn hook_source(&self, collection: &str) -> Result<Option<String>> {
        let Some(path) = crate::hooks::bundle_path(collection) else {
            return Ok(None);
        };
        // Found the way any server file is: on disk before a published
        // bundle, as `.js` or `.ts`.
        Ok(app_source(self, &path).await)
    }

    /// Whether a write to `collection` runs a hook: its own, or the app's
    /// for every collection (`hooks/_all.ts`).
    async fn hooked(&self, collection: &str) -> Result<bool> {
        if self.hook_source(collection).await?.is_some() {
            return Ok(true);
        }
        if let Some(root) = &self.public_dir
            && !crate::plugin_calls::hooks(root, collection).await.is_empty()
        {
            return Ok(true);
        }
        Ok(match crate::hooks::bundle_path("_all") {
            Some(path) => app_source(self, &path).await.is_some(),
            None => false,
        })
    }

    /// Run a write hook, and take the lock that keeps it meaningful.
    ///
    /// The guard is returned rather than dropped here: releasing it before the
    /// write would defeat the point, since the gap it closes is exactly
    /// between the hook's count and the write it guards.
    async fn before_write(
        &self,
        collection: &str,
        event: crate::hooks::Event,
        record: Record,
        previous: Option<Record>,
    ) -> Result<(Record, HookGuard)> {
        // The app's hook for every collection (`hooks/_all.ts`) first, then
        // this collection's own; each sees what the one before returned.
        // The plugins' own come before both.
        let mut sources = match &self.public_dir {
            Some(root) => crate::plugin_calls::hooks(root, collection).await,
            None => Vec::new(),
        };
        if let Some(path) = crate::hooks::bundle_path("_all")
            && let Some(all) = app_source(self, &path).await
        {
            sources.push(all);
        }
        if let Some(own) = self.hook_source(collection).await? {
            sources.push(own);
        }
        if sources.is_empty() {
            return Ok((record, HookGuard::default()));
        }

        let lock = crate::hooks::hold(&self.project, collection).await;
        let mut record = record;
        let mut after = Vec::new();
        for source in sources {
            let decision = crate::hooks::run(
                self.db.clone(),
                source,
                crate::hooks::Context {
                    collection: collection.to_string(),
                    event,
                    record: record.clone(),
                    previous: previous.clone(),
                    auth: self.auth.clone(),
                    app_root: self.public_dir.clone(),
                },
            )
            .await?;
            if let Some(changed) = decision.record {
                record = changed;
            }
            after.extend(decision.after);
        }

        Ok((
            record,
            HookGuard {
                lock: Some(lock),
                after,
                scope: crate::events::scope_of(&self.hub),
                project: self.project.clone(),
                source: format!("hooks/{collection}"),
            },
        ))
    }

    /// Guard for operations no rule governs — schema changes, imports, and
    /// anything that reads across collections.
    pub fn require_superuser(&self, what: &str) -> Result<()> {
        if self.auth.superuser {
            return Ok(());
        }
        Err(Error::Forbidden(format!(
            "{what} requires a superuser token"
        )))
    }
}

/// What `before_write` hands back beside the record: the lock that keeps a
/// hook's check and its write together, and what the hook asked to say
/// once the write has gone through — said by `done`, called when it has.
/// Dropped without `done` (the write failed), it says nothing.
#[derive(Default)]
pub struct HookGuard {
    lock: Option<tokio::sync::OwnedMutexGuard<()>>,
    after: Vec<crate::events::After>,
    scope: usize,
    project: String,
    source: String,
}

impl HookGuard {
    /// The write went through: say what the hook asked to.
    pub fn done(mut self) {
        drop(self.lock.take());
        for said in std::mem::take(&mut self.after) {
            said.say(self.scope, &self.project, &self.source);
        }
    }
}

impl FromRequestParts<AppState> for Ctx {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, state: &AppState) -> Result<Self> {
        // An app claiming this hostname decides the project, and the request
        // does not get a say. Without this, a page served for one app could
        // name another app's project and rely on rules alone to stop it.
        let host = parts
            .headers
            .get(axum::http::header::HOST)
            .and_then(|v| v.to_str().ok());
        let control = state.projects.control().await?;
        let app = state.apps.resolve(control.as_ref(), host).await;

        let project = match &app {
            Some(app) => app.project.clone(),
            None => {
                let from_header = parts
                    .headers
                    .get(PROJECT_HEADER)
                    .and_then(|v| v.to_str().ok())
                    .map(|s| s.to_string());
                let from_query = parts
                    .uri
                    .query()
                    .and_then(|q| url_decode_param(q, "project"));
                from_header
                    .or(from_query)
                    .unwrap_or_else(|| DEFAULT_PROJECT.to_string())
            }
        };

        let db = state.projects.get(&project).await?;

        // A header where one is possible, the query string where it is not:
        // neither `EventSource` nor `WebSocket` lets a browser set headers, so
        // a stream could otherwise only ever be opened anonymously. The token
        // is the same token and is verified the same way; the only cost is
        // that it may reach an access log, which is why the header is
        // preferred whenever the caller can send one.
        let carried = parts
            .headers
            .get(AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .map(auth::token_from_header)
            .filter(|t| !t.is_empty())
            .or_else(|| {
                parts
                    .uri
                    .query()
                    .and_then(|q| url_decode_param(q, "token"))
                    .filter(|t| !t.is_empty())
            });

        let auth = match carried {
            None => Auth::anonymous(),
            Some(raw) => {
                let token = raw.as_str();
                if token.is_empty() {
                    Auth::anonymous()
                } else {
                    // Two steps: read who the token claims to be so its
                    // token_key can be fetched, then verify the signature
                    // against a key derived from it. A rotated key — which a
                    // password change causes — fails verification here.
                    let unverified = auth::peek_claims(token)?;
                    let token_key = db
                        .token_key(&unverified.col, &unverified.sub)
                        .await
                        // A token for a collection this app does not have — a
                        // sign-in another app on this address left in the
                        // browser — is nobody signed in here: said as a 401,
                        // which the client answers by forgetting it, not as
                        // "collection not found" to every write.
                        .map_err(|e| match e {
                            Error::NotFound(_) => Error::Unauthorized(
                                "token is for a collection this app does not have".into(),
                            ),
                            e => e,
                        })?
                        .ok_or_else(|| {
                            Error::Unauthorized(
                                "token refers to a record that no longer exists".into(),
                            )
                        })?;
                    let secret = db.jwt_secret().await?;
                    let claims = auth::parse_token(&auth::signing_key(&secret, &token_key), token)?;
                    Auth {
                        superuser: claims.col == auth::SUPERUSERS,
                        id: Some(claims.sub),
                        collection: Some(claims.col),
                        email: Some(claims.email),
                        reason: None,
                        actor: None,
                    }
                }
            }
        };
        // An administrator acts only from an address the project's list names (see `security::admit_superuser`).
        let client = crate::security::client_of(parts);
        if auth.superuser {
            crate::security::admit_superuser(db.as_ref(), &client).await?;
        }
        // Why this request changes what it changes, said once for all of it.
        let mut auth = auth;
        auth.reason = parts
            .headers
            .get("x-sluurp-reason")
            .and_then(|v| v.to_str().ok())
            .map(crate::routes::decode)
            .map(|r| r.trim().chars().take(500).collect::<String>())
            .filter(|r| !r.is_empty());

        let mount = crate::mounts::named(&parts.headers, parts.uri.query()).filter(|name| {
            name == crate::i18n::ADMIN || state.mounts.iter().any(|m| &m.name == name)
        });
        // The dashboard, as an app being translated: its strings are the
        // server's own, kept in the control project whatever project the
        // dashboard is looking at. Only its superusers speak for it.
        let (db, project) = if mount.as_deref() == Some(crate::i18n::ADMIN) && auth.superuser {
            (
                state.projects.control().await?,
                crate::bundles::CONTROL_PROJECT.to_string(),
            )
        } else {
            (db, project)
        };
        let lang = crate::messages::lang_of(
            parts
                .headers
                .get(axum::http::header::ACCEPT_LANGUAGE)
                .and_then(|v| v.to_str().ok()),
        );
        // What its functions and hooks write is announced as its REST writes are.
        crate::functions::announce_through(&db, &state.hub, &project);
        crate::functions::rooms_through(&db, &state.rooms, &project);
        crate::model::serve(&db, state.public_dir.clone(), &project);
        Ok(Ctx {
            client,
            lang,
            db,
            auth,
            project,
            projects: state.projects.clone(),
            hub: state.hub.clone(),
            rooms: state.rooms.clone(),
            sys: state.sys.clone(),
            app,
            // The app the call comes from: a mounted frontend says which in a
            // header (or `?app=`, where a header cannot go), and its
            // functions, views and hooks are its own.
            public_dir: match &mount {
                Some(name) => state
                    .mounts
                    .iter()
                    .find(|m| &m.name == name)
                    .map(|m| m.dir.clone()),
                None => state.public_dir.clone(),
            },
            mount,
            upload: None,
            raw: None,
            lines: None,
            state: state.clone(),
        })
    }
}

impl Ctx {
    /// A request nobody made: work the scheduler does in a project — a
    /// billing reminder run, say — as a superuser, answering in English
    /// unless the work finds a better language for whom it writes to.
    pub async fn background(state: &AppState, project: &str) -> Result<Ctx> {
        Ok(Ctx {
            client: Default::default(),
            lang: "en",
            db: state.projects.get(project).await?,
            auth: Auth::superuser(),
            project: project.to_string(),
            projects: state.projects.clone(),
            hub: state.hub.clone(),
            rooms: state.rooms.clone(),
            sys: state.sys.clone(),
            app: None,
            public_dir: state.public_dir.clone(),
            mount: None,
            upload: None,
            raw: None,
            lines: None,
            state: state.clone(),
        })
    }
}

/// Minimal query-string lookup. Avoids pulling in a URL crate just to read one
/// optional parameter out of the raw query.
fn url_decode_param(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (k, v) = pair.split_once('=')?;
        (k == key).then(|| v.replace('+', " "))
    })
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/projects", get(list_projects))
        .route("/api/projects/{name}", axum::routing::delete(delete_project))
        .route("/api/admin/tests/scratch", post(tests_scratch))
        .route("/api/superusers/install", post(install_superuser))
        .route(
            "/api/collections/{name}/auth-with-password",
            post(auth_with_password),
        )
        .route("/api/_dev/signin", post(dev_signin))
        .route("/api/_dev/relayout", post(dev_relayout))
        .route("/api/collections/{name}/auth-refresh", post(auth_refresh))
        .route(
            "/api/collections",
            get(list_collections).post(create_collection),
        )
        .route(
            "/api/collections/{name}",
            get(get_collection)
                .patch(update_collection)
                .delete(delete_collection),
        )
        .route("/api/collections/{name}/changes", get(collection_changes))
        .route(
            "/api/collections/{name}/records/{id}/history",
            get(record_history),
        )
        .route(
            "/api/collections/{name}/records/{id}/history/{seq}",
            get(record_version),
        )
        .route(
            "/api/collections/{name}/records/{id}/history/{seq}/restore",
            post(restore_version),
        )
        .route(
            "/api/collections/{name}/records",
            get(list_records).post(create_any),
        )
        .route("/api/collections/{name}/aggregate", get(aggregate_records))
        .route(
            "/api/collections/{name}/records/{id}",
            get(get_record).patch(update_record).delete(delete_record),
        )
        .route(
            "/api/collections/{name}/options/{field}",
            get(relation_options),
        )
        .route(
            "/api/directories",
            get(list_directories).post(save_directory),
        )
        .route(
            "/api/directories/{name}",
            axum::routing::delete(delete_directory),
        )
        .route(
            "/api/directories/{name}/accounts",
            post(create_in_directory),
        )
        .route("/api/oauth/providers", get(list_oauth).post(save_oauth))
        .route(
            "/api/oauth/providers/{name}",
            axum::routing::delete(delete_oauth),
        )
        .route("/api/collections/{name}/oauth/{provider}", get(oauth_start))
        .route("/api/oauth/callback/{provider}", get(oauth_callback))
        .route("/api/acl", get(permissions))
        .route("/api/collections/{name}/fields", get(collection_fields))
        .route("/api/roles", get(roles_in_use))
        .route(
            "/api/collections/{name}/request-password-reset",
            post(reset::request),
        )
        .route(
            "/api/collections/{name}/confirm-password-reset",
            post(reset::confirm),
        )
        // Beside the dashboard's own paths, because `/_/` is Sluurp's and the
        // rest of `/` belongs to the application — which may well have a
        // page called reset-password of its own.
        .route("/_/reset-password", get(reset::page))
        .route(
            "/api/collections/{name}/request-signin-link",
            post(signin_link::request),
        )
        .route(
            "/api/collections/{name}/signin-with-link",
            post(signin_link::confirm),
        )
        .route("/_/signin", get(signin_link::page))
        .route("/api/help", get(help_topics))
        .route("/api/help/{plugin}/{page}", get(help_page))
        .route("/api/collections/{name}/security-log", get(own_security_log))
        .route("/api/collections/{name}/records/{id}/security-log", get(security_log_of))
        .route("/api/collections/{name}/2fa", get(two_factor::status))
        .route("/api/collections/{name}/2fa/setup", post(two_factor::setup))
        .route(
            "/api/collections/{name}/2fa/enable",
            post(two_factor::enable),
        )
        .route(
            "/api/collections/{name}/2fa/disable",
            post(two_factor::disable),
        )
        .route(
            "/api/collections/{name}/2fa/verify",
            post(two_factor::verify),
        )
        .route(
            "/api/collections/{name}/records/{id}/2fa",
            get(two_factor::admin_status).delete(two_factor::admin_reset),
        )
        .route(
            "/api/collections/{name}/records/{id}/impersonate",
            post(impersonate),
        )
        .route(
            "/api/collections/{name}/records/{id}/revoke-tokens",
            post(revoke_tokens),
        )
        .route("/api/import", post(import))
        .route("/api/export", get(export))
        .route("/api/fn/{name}", get(call_function).post(call_function))
        // The Marketplace's: what the registries offer, and the app's plugins installed, updated and taken out.
        .route("/api/plugins", get(plugins_catalog))
        .route("/api/plugins/install", post(plugins_install))
        .route("/api/plugins/remove", post(plugins_remove))
        .route("/api/plugins/update", post(plugins_update))
        .route("/api/plugins/registries", post(plugins_registries))
        .route("/api/plugins/store", post(plugins_store))
        .route("/api/plugins/{name}/{version}/{*path}", get(plugins_file))
        .route("/api/fn/{plugin}/{name}", get(call_plugin_function).post(call_plugin_function).delete(call_plugin_function))
        .route("/api/fn/{plugin}/{name}/{*rest}", get(call_plugin_rest).post(call_plugin_rest).delete(call_plugin_rest))
        // What no route of Sluurp's answers: the plugin whose plugin.json claims it (`"routes"`), its body as large as it says.
        .route("/api/{*rest}", axum::routing::any(plugin_route).layer(DefaultBodyLimit::max(256 * 1024 * 1024)))
        .route("/api/openapi.json", get(crate::openapi::handler))
        .route("/api/mcp", post(crate::app_mcp::endpoint))
        .route("/api/rpc", post(call_server_function))
        .route("/api/rpc/{*call}", post(call_server_function_by_name))
        .route("/api/live/{name}", post(mount_view))
        .route("/api/live/{name}/events", get(view_events))
        .route("/api/live/{name}/event", post(view_event))
        .route(
            "/api/collections/{name}/invites",
            get(list_invites).post(create_invite),
        )
        .route(
            "/api/collections/{name}/invites/{id}",
            axum::routing::delete(revoke_invite),
        )
        .route("/api/collections/{name}/signup", post(sign_up))
        .route("/api/invites/{id}", get(read_invite))
        // The generated utility stylesheet, and the conflict table that goes
        // with it. Under `/_/` with the rest of what the binary provides, so
        // that `/` stays entirely the application's.
        .route("/_/tw.css", get(stylesheet))
        .route("/_/tw-admin.css", get(admin_stylesheet))
        .route("/_/tw-classes.css", get(classes_stylesheet))
        .route("/_/tw-groups.js", get(style_groups))
        .route("/_/tailwind.json", get(tailwind_rules))
        .route("/api/storage", get(storage_usage).post(set_storage_quota))
        .route("/api/fetch-allow", get(get_fetch_allow).put(put_fetch_allow))
        .route("/api/superuser-ips", get(get_superuser_ips).put(put_superuser_ips))
        .route("/api/fetch-scripts", axum::routing::put(put_fetch_scripts))
        .route("/api/fetch-check", get(fetch_check))
        .route("/api/reports/connections", post(crate::connections::report))
        .route("/api/admin/connections", get(crate::connections::get).put(crate::connections::put))
        .route("/api/admin/environment", get(crate::config::show).put(crate::config::set))
        .route("/mcp", axum::routing::post(crate::mcp::endpoint).get(crate::mcp::no_stream))
        .route("/_/mcp-bridge", get(crate::mcp::bridge))
        .route("/_/mcp-bridge/tools", axum::routing::post(crate::mcp::bridge_tools))
        .route("/_/mcp-bridge/answer/{id}", axum::routing::post(crate::mcp::bridge_answer))
        .route("/api/admin/mcp", get(crate::mcp::status))
        .route("/api/admin/mcp/key", axum::routing::post(crate::mcp::new_key).delete(crate::mcp::drop_key))
        .route("/api/admin/mcp/activity", get(crate::mcp::activity))
        .route("/api/admin/tasks", get(task_stats))
        .route("/api/admin/tasks/{id}/retry", post(task_retry))
        .route("/api/admin/tasks/{id}/cancel", post(task_cancel))
        .route("/api/admin/workflows/{id}/cancel", post(run_cancel))
        .route("/api/admin/streams", get(stream_stats))
        .route("/api/admin/queues/overview", get(queues_overview))
        .route("/api/admin/workflows", get(workflow_stats))
        .route("/.well-known/oauth-protected-resource", get(crate::mcp_oauth::resource))
        .route("/.well-known/oauth-protected-resource/mcp", get(crate::mcp_oauth::resource))
        .route("/.well-known/oauth-authorization-server", get(crate::mcp_oauth::metadata))
        .route("/oauth/register", axum::routing::post(crate::mcp_oauth::register))
        .route("/oauth/authorize", get(crate::mcp_oauth::authorize))
        .route("/oauth/token", axum::routing::post(crate::mcp_oauth::token))
        .route("/_/agent-login", get(crate::mcp_browser::login))
        .route("/api/admin/mcp/authorize", axum::routing::post(crate::mcp_oauth::approve))
        .route("/api/admin/mcp/keys", get(crate::mcp::list_keys))
        .route("/api/admin/mcp/keys/{id}", axum::routing::delete(crate::mcp::drop_one))
        .route("/api/admin/mcp/undo/{n}", axum::routing::post(crate::mcp::undo))
        .route("/api/app/changelog", get(app_changelog))
        .route("/api/sluurp/changelog", get(|| async { Json(crate::changelog::sluurp().clone()) }))
        .route(
            "/api/storage/people",
            get(people_storage).put(set_default_allowance),
        )
        .route(
            "/api/storage/people/{id}",
            axum::routing::put(set_person_allowance),
        )
        .route(
            "/api/storage/rules",
            axum::routing::put(set_group_allowances),
        )
        .route("/api/logs", get(list_logs))
        .route("/api/sql", post(run_sql))
        .route("/api/batch", post(batch::batch))
        .route("/api/events/{name}", post(send_event))
        // The admin's own layout, each superuser their own: screens, canvases, what was chosen.
        .route("/api/_/prefs", get(read_prefs).patch(write_prefs))
        // Stories for the admin's Components screen: found by their name.
        .route("/_/stories.json", get(stories))
        .route("/api/dev/files", get(crate::app_files::read).put(crate::app_files::write))
        .route("/_/design-source", get(crate::design_source::source).put(crate::design_source::write))
        .route("/_/design-files", get(crate::design_source::files))
        .route("/_/tests", get(crate::app_tests::files))
        .route("/_/tests/report", get(crate::app_tests::read).post(crate::app_tests::report))
        .route("/api/bin", get(list_bin))
        .route("/api/bin/{id}/restore", post(restore_bin))
        .route("/api/i18n", get(crate::i18n::get_table))
        .route("/api/i18n/export", get(crate::i18n::export))
        .route("/api/i18n/apps", get(crate::i18n::apps))
        .route(
            "/api/i18n/entries",
            axum::routing::put(crate::i18n::put_entry).delete(crate::i18n::revert_entry),
        )
        .route(
            "/api/i18n/sessions",
            get(crate::i18n::list_sessions).post(crate::i18n::create_session),
        )
        .route(
            "/api/i18n/sessions/{id}/apply",
            post(crate::i18n::apply_session),
        )
        .route(
            "/api/i18n/sessions/{id}/discard",
            post(crate::i18n::discard_session),
        )
        .route("/api/backups", get(list_backups).post(take_backup))
        .route(
            "/api/backups/schedule",
            get(read_backup_schedule).put(write_backup_schedule),
        )
        .route("/api/crons", get(list_crons))
        .route("/api/crons/{id}/run", post(run_cron))
        .route("/api/crons/{id}/enabled", axum::routing::put(enable_cron))
        .route("/api/crons/{id}/source", get(cron_source))
        .route("/api/backups/offsite", get(read_offsite).put(write_offsite))
        .route("/api/backups/offsite/list", get(list_offsite))
        .route("/api/backups/offsite/copy", post(copy_offsite))
        .route("/api/backups/offsite/verify", post(verify_offsite))
        .route("/api/backups/offsite/fetch", post(fetch_offsite))
        .route("/api/backups/{name}", axum::routing::delete(delete_backup))
        .route("/api/backups/{name}/{project}", get(download_backup))
        .route(
            "/api/rate-limits",
            get(read_rate_limits).put(write_rate_limits),
        )
        .route(
            "/api/rate-limits/bans/{ip}",
            axum::routing::delete(forgive_scanner),
        )
        .route("/api/storage/files", get(list_stored_files))
        .route(
            "/api/e2e/me",
            get(crate::e2e::mine).put(crate::e2e::set_mine),
        )
        .route("/api/relay/ice", get(crate::relay::ice))
        .route("/api/e2e/keys", get(crate::e2e::public_keys))
        .route(
            "/api/e2e/sealed",
            get(crate::e2e::sealed).post(crate::e2e::seal),
        )
        .route("/api/e2e/sealed/ask", post(crate::e2e::ask))
        .route("/api/e2e/passkeys", axum::routing::post(crate::e2e::add_passkey))
        .route("/api/e2e/passkeys/{credential}", axum::routing::delete(crate::e2e::remove_passkey))
        .route(
            "/api/e2e/devices",
            get(crate::e2e::devices).post(crate::e2e::ask_to_join),
        )
        .route(
            "/api/e2e/devices/{id}",
            post(crate::e2e::let_device_in).delete(crate::e2e::forget_device),
        )
        .route("/api/e2e/links", post(crate::e2e::make_link))
        .route("/api/e2e/links/{token}", get(crate::e2e::link_info))
        .route("/api/e2e/links/{token}/bytes", get(crate::e2e::link_bytes))
        .route("/s/{token}", get(crate::e2e::link_page))
        .route(
            "/api/mail",
            get(read_mail_settings).post(write_mail_settings),
        )
        .route("/api/mail/test", post(test_mail))
        .route("/api/realtime", get(realtime))
        .route("/api/ws", get(websocket))
        .route("/api/sync", get(crate::sync::socket))
        .route("/api/sync/connections", get(crate::sync::connections))
        .route("/api/admin/stats", get(stats))
        .route("/api/admin/live", get(live_stats))
        .route("/api/admin/watches", get(get_watches).put(put_watches))
        .route(
            "/api/admin/channels/{channel}/rollback",
            post(rollback_channel),
        )
        .route(
            "/api/admin/channels/{channel}/deploy/{bundle}",
            post(deploy_channel),
        )
        .route("/api/apps", get(list_apps))
        .route("/api/apps/{name}", axum::routing::patch(update_app))
        .route("/api/apps/{name}/sync", post(sync_app))
        .route("/api/apps/{name}/seed", post(seed_app))
        .route("/api/hooks/git/{name}", post(git_webhook))
        .route(
            "/api/files/token",
            post(file_token),
        )
        .route("/api/files/{collection}/{id}/{field}/info", get(crate::files::info))
        .route(
            "/api/files/{collection}/{id}/{field}",
            get(crate::files::download)
                .post(crate::files::upload)
                .delete(crate::files::remove)
                .layer(DefaultBodyLimit::max(crate::files::MAX_UPLOAD_BYTES)),
        )
        .route("/api/swarm/conflicts", get(swarm_conflicts))
        .layer(axum::middleware::from_fn(read_your_writes))
        .with_state(state)
}

/// In a swarm: a request carrying `X-Sluurp-Seen` waits until this node has what was written then, and
/// every answer carries the newest change this node wrote, for the client to send back. A reader passed
/// to another node than the one it wrote through still reads its own writes.
async fn read_your_writes(request: axum::extract::Request, next: axum::middleware::Next) -> Response {
    if crate::swarm::NODE.get().is_none() {
        return next.run(request).await;
    }
    if let Some(token) = request.headers().get("x-sluurp-seen").and_then(|v| v.to_str().ok()) {
        crate::swarm::data::wait_for(token).await;
    }
    let mut response = next.run(request).await;
    if let Some(token) = crate::swarm::data::seen_token()
        && let Ok(v) = axum::http::HeaderValue::from_str(&token)
    {
        response.headers_mut().insert("x-sluurp-seen", v);
    }
    response
}

/// `GET /api/swarm/conflicts`: changes from other nodes this node could not take as they were.
async fn swarm_conflicts(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("reading the swarm's conflicts")?;
    let Some(node) = crate::swarm::NODE.get() else { return Ok(Json(json!({ "items": [] }))) };
    let data = node.dir.parent().map(std::path::Path::to_path_buf).unwrap_or_default();
    let items = crate::swarm::data::conflicts(&data, &ctx.project).map_err(|e| Error::Other(e))?;
    Ok(Json(json!({ "items": items })))
}

/// Whether the server is up, and whether it has been set up.
///
/// `installed` is here rather than behind its own endpoint because the
/// dashboard already asks this one before anything else, and because the two
/// questions are asked together: a page that cannot reach the server and a
/// page that reaches a server with nobody in it need different things said to
/// them.
///
/// Unauthenticated on purpose, and safe to be: it says that *an*
/// administrator exists, not who, and it is the same fact anyone discovers by
/// watching the install endpoint refuse them.
async fn health(ctx: Ctx) -> Json<Value> {
    let installed = ctx
        .db
        .list_records(auth::SUPERUSERS, &ListQuery::default(), &Auth::superuser())
        .await
        .map(|page| page.total_items > 0)
        // A database that cannot be read is not an empty one. Saying
        // "installed" here fails towards the sign-in form rather than towards
        // offering to create an administrator on a server that has one.
        .unwrap_or(true);

    Json(json!({
        "status": "ok",
        "name": "sluurp",
        "version": env!("CARGO_PKG_VERSION"),
        "installed": installed,
        // A debug build with hot reload on.
        "developing": cfg!(debug_assertions) && crate::dev::HOT_SERVED.load(std::sync::atomic::Ordering::Relaxed),
        // Started with `--admin-auto-login`: the admin may ask to be signed in (see `dev_signin`).
        "autoLogin": ADMIN_AUTO_LOGIN.load(std::sync::atomic::Ordering::Relaxed),
        "preview": { "sites": preview("sites"), "motion": preview("motion") },
    }))
}

/// `DELETE /api/projects/{name}`: the project put away (see `Projects::remove`).
async fn delete_project(State(state): State<AppState>, ctx: Ctx, Path(name): Path<String>) -> Result<Json<Value>> {
    ctx.require_superuser("deleting a project")?;
    let (to, moved) = state.projects.remove(&name).await?;
    Ok(Json(json!({ "deleted": name, "keptAt": to.display().to_string(), "moved": moved })))
}

/// A project for one run of the admin's tests, so what they make never lands in the app's own data: made
/// (migrated, the plugins' collections with it) with an administrator of its own, whose sign-in is answered.
/// The runner deletes it when the run ends. A host bound to an app always answers with that app's project, so
/// there a run has nowhere else to go, and this says so.
async fn tests_scratch(State(state): State<AppState>, ctx: Ctx, headers: axum::http::HeaderMap) -> Result<Json<Value>> {
    ctx.require_superuser("running tests in a project of their own")?;
    let control = state.projects.control().await?;
    let host = headers.get(axum::http::header::HOST).and_then(|v| v.to_str().ok());
    if state.apps.resolve(control.as_ref(), host).await.is_some() {
        return Err(Error::Conflict("this address is bound to an app's project, so its tests run in its data".into()));
    }
    let name = format!("tests_{}", ctx.sys.ids.new_id());
    let db = state.projects.get(&name).await?;
    // The app's model as its own project has it: its plugins' migrations, then its own.
    if let Some(app) = ctx.public_dir.clone() {
        let mut all = crate::plugin_migrations_of(&app);
        all.extend(crate::migrations_of(&app, ctx.mount.as_deref().unwrap_or("")));
        for (dir, key) in all {
            crate::app_migrations::run(db.clone(), &key, &dir, &ctx.sys, false, None, Some(&app)).await.map_err(|e| Error::bad(format!("{key}: {e}")))?;
        }
    }
    let email = "tests@scratch.local".to_string();
    let password = format!("T-{}-{}", ctx.sys.ids.new_id(), ctx.sys.ids.new_id());
    let mut data = Record::new();
    data.insert("email".into(), json!(email));
    data.insert("password".into(), json!(password));
    data.insert("verified".into(), json!(true));
    db.create_record(auth::SUPERUSERS, data, &Auth::superuser()).await?;
    Ok(Json(json!({ "project": name, "email": email, "password": password })))
}

async fn list_projects(State(state): State<AppState>) -> Json<Value> {
    Json(json!({ "items": state.projects.list().await }))
}

// ---------------------------------------------------------------- auth

#[derive(Debug, Deserialize)]
pub struct PasswordLogin {
    /// Called `identity` because an auth collection may one day sign people
    /// in by something other than an address; `email` is accepted as an alias.
    #[serde(default)]
    pub identity: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    pub password: String,
}

async fn auth_with_password(
    ctx: Ctx,
    Path(name): Path<String>,
    Json(body): Json<PasswordLogin>,
) -> Result<Json<Value>> {
    let identity = body
        .identity
        .or(body.email)
        .ok_or_else(|| Error::bad("identity is required"))?;
    // From an address administrators may not act from, a password is not even tried.
    if name == auth::SUPERUSERS {
        crate::security::admit_superuser(ctx.db.as_ref(), &ctx.client).await?;
    }

    // A directory federating this collection is asked first. A company that
    // has moved its accounts into LDAP expects the password there to be the
    // one that works, including for a local record left over from before.
    if let Some(directory) = directory_for(&ctx, &name).await?
        && let Some(record) =
            sign_in_through_directory(&ctx, &directory, &identity, &body.password).await?
    {
        return Ok(Json(record));
    }

    let found = ctx.db.auth_lookup(&name, &identity).await?;

    // Verify against a dummy hash when the account is missing, so that a
    // request for an unknown address costs the same as one for a known one.
    let (record_id, stored) = match &found {
        Some(f) => (Some(f.id.clone()), f.password_hash.as_str()),
        None => (None, DUMMY_HASH.as_str()),
    };
    if !auth::verify_password(&body.password, stored) || record_id.is_none() {
        // A real account with a wrong password: in its owner's log. An unknown address leaves nothing.
        if let Some(id) = &record_id {
            crate::security::record(&ctx, &name, id, "sign-in-failed", "password").await;
        }
        return Err(Error::Unauthorized("invalid credentials".into()));
    }
    let found = found.expect("checked above");
    Ok(Json(
        two_factor::first_factor_passed(&ctx, &name, &found.id, "password").await?,
    ))
}

/// A session for somebody who has proved who they are, however they did.
///
/// The one place a token is handed out after a sign-in, so the second
/// factor is asked for the same way whichever first factor came before it.
/// A session for a signed-in person (`how`: `password`, `oauth:google`, `link`, `two-step`, …), logged.
pub(crate) async fn issue_session(ctx: &Ctx, name: &str, id: &str, how: &str) -> Result<Value> {
    if name == auth::SUPERUSERS {
        crate::security::admit_superuser(ctx.db.as_ref(), &ctx.client).await?;
    }
    crate::security::record(ctx, name, id, "signed-in", how).await;
    let token_key = ctx
        .db
        .token_key(name, id)
        .await?
        .ok_or_else(|| Error::NotFound(format!("record {name}/{id}")))?;
    let secret = ctx.db.jwt_secret().await?;

    // As the identity they are about to hold: the view rule is skipped, so a
    // restrictive one cannot hide somebody from themselves, but their fields'
    // visibility rules apply — and they apply to *them*, which is why the
    // record is read as the person rather than as an administrator.
    let who = Auth {
        id: Some(id.to_string()),
        collection: Some(name.to_string()),
        email: None,
        superuser: false,
        reason: None,
        actor: None,
    };
    let record = ctx.db.own_record(name, id, &who).await?;
    let email = record
        .get("email")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let token = auth::issue_token(&auth::signing_key(&secret, &token_key), name, id, email)?;
    let file_token = file_token_for(&auth::signing_key(&secret, &token_key), name, id, email);
    Ok(json!({ "token": token, "fileToken": file_token, "record": record }))
}

/// `POST /api/_dev/signin`: the first superuser's session, for somebody
/// developing on this machine — so the admin opens signed in, and nobody
/// types, keeps or hands over a password to work on their own server.
///
/// Only where that can mean nothing else: a debug build with hot reload on (a release build
/// answers 404 whatever is asked), a request from this machine by its
/// connection rather than by anything it says, addressed to `localhost` or
/// `127.0.0.1` (so a web page cannot reach it through a name of its own
/// pointed here), not passed on by a proxy, and not sent from another site.
/// Only for a developer, here: a debug build, hot reload on, asked from this
/// machine by a page on it. Anything else is told there is no such route.
fn dev_only(peer: &std::net::SocketAddr, headers: &axum::http::HeaderMap) -> Result<()> {
    let developing = crate::dev::HOT_SERVED.load(std::sync::atomic::Ordering::Relaxed);
    if !cfg!(debug_assertions) || !developing || !from_this_machine(peer, headers) {
        return Err(Error::NotFound("no such route".into()));
    }
    Ok(())
}

/// Asked from this machine by its connection, not by anything it says: a loopback peer, addressed to
/// `localhost` or `127.0.0.1`, not passed on by a proxy (behind one, every request comes from loopback), and
/// not sent by a page of another site.
fn from_this_machine(peer: &std::net::SocketAddr, headers: &axum::http::HeaderMap) -> bool {
    if !peer.ip().is_loopback() {
        return false;
    }
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
    };
    let local = |host: &str| {
        let name = host
            .rsplit_once(':')
            .filter(|(h, p)| !h.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
            .map(|(h, _)| h)
            .unwrap_or(host);
        matches!(name, "localhost" | "127.0.0.1" | "[::1]")
    };
    if !local(header("host"))
        || !header("x-forwarded-for").is_empty()
        || !header("x-real-ip").is_empty()
        || !header("forwarded").is_empty()
    {
        return false;
    }
    let origin = header("origin");
    origin.is_empty() || origin.split_once("://").is_some_and(|(_, host)| local(host))
}

/// The code that lets the first administrator be made from another computer, printed in the server's log at
/// start while there is none: whoever reaches a new server's address first is not made its administrator.
pub static SETUP_CODE: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    const WORDS: &[u8] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
    let n: [u8; 12] = rand::random();
    let code: String = n.iter().map(|b| WORDS[*b as usize % WORDS.len()] as char).collect();
    format!("{}-{}-{}", &code[..4], &code[4..8], &code[8..])
});

/// A relayout a developer made by hand (sluurp/relayout): what they moved and
/// where to, kept in `.sluurp/relayouts/` for whoever improves the layout to read.
async fn dev_relayout(
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    headers: axum::http::HeaderMap,
    Json(body): Json<Value>,
) -> Result<Json<Value>> {
    dev_only(&peer, &headers)?;
    let dir = std::path::Path::new(".sluurp").join("relayouts");
    std::fs::create_dir_all(&dir).map_err(|e| Error::bad(e.to_string()))?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or(0)
        .to_string();
    let file = dir.join(format!("{stamp}.json"));
    std::fs::write(
        &file,
        serde_json::to_string_pretty(&body).unwrap_or_default(),
    )
    .map_err(|e| Error::bad(e.to_string()))?;
    Ok(Json(json!({ "saved": file.to_string_lossy() })))
}

/// Set by `--admin-auto-login`: the admin, opened from this machine, signs in by itself.
pub static ADMIN_AUTO_LOGIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

async fn dev_signin(
    ctx: Ctx,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    headers: axum::http::HeaderMap,
) -> Result<Json<Value>> {
    let not_here = || Error::NotFound("no such route".into());
    // Only when asked for, with `--admin-auto-login`, and only from this machine.
    let asked = ADMIN_AUTO_LOGIN.load(std::sync::atomic::Ordering::Relaxed);
    if !asked || !peer.ip().is_loopback() {
        return Err(not_here());
    }
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
    };
    let local = |host: &str| {
        let name = host
            .rsplit_once(':')
            .filter(|(h, p)| !h.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
            .map(|(h, _)| h)
            .unwrap_or(host);
        matches!(name, "localhost" | "127.0.0.1" | "[::1]")
    };
    if !local(header("host"))
        || !header("x-forwarded-for").is_empty()
        || !header("forwarded").is_empty()
    {
        return Err(not_here());
    }
    let origin = header("origin");
    if !origin.is_empty()
        && !origin
            .split_once("://")
            .is_some_and(|(_, host)| local(host))
    {
        return Err(not_here());
    }
    let query = crate::storage::ListQuery {
        per_page: 1,
        sort: Some("created_at".into()),
        ..Default::default()
    };
    let first = ctx
        .db
        .list_records(auth::SUPERUSERS, &query, &Auth::superuser())
        .await?;
    // A project with nobody in it yet is an answer, not a failure: the
    // dashboard moves on to another project rather than logging an error.
    let Some(id) = first
        .items
        .first()
        .and_then(|r| r.get("id"))
        .and_then(|v| v.as_str())
        .map(String::from)
    else {
        return Ok(Json(
            json!({ "token": null, "reason": "no superuser yet: make one with sluurp superuser" }),
        ));
    };
    Ok(Json(issue_session(&ctx, auth::SUPERUSERS, &id, "development").await?))
}

/// A real argon2 hash of a value nobody knows, computed once.
///
/// Verifying against this when the account does not exist makes a login
/// attempt for an unknown address cost the same as one for a known address,
/// so response timing does not reveal which addresses are registered.
static DUMMY_HASH: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| {
    auth::hash_password("sluurp-timing-equalizer-not-a-real-password")
        .expect("hashing a fixed-length constant cannot fail")
});

async fn auth_refresh(ctx: Ctx, Path(name): Path<String>) -> Result<Json<Value>> {
    let id = ctx
        .auth
        .id
        .clone()
        .ok_or_else(|| Error::Unauthorized("not authenticated".into()))?;
    if ctx.auth.collection.as_deref() != Some(name.as_str()) {
        return Err(Error::Unauthorized(
            "token was issued for a different collection".into(),
        ));
    }

    // Past the view rule, which would otherwise hide somebody from
    // themselves, but not past their fields' visibility rules.
    let record = ctx.db.own_record(&name, &id, &ctx.auth).await?;
    let email = record
        .get("email")
        .and_then(|v| v.as_str())
        .unwrap_or_default();
    let secret = ctx.db.jwt_secret().await?;
    let token_key = ctx
        .db
        .token_key(&name, &id)
        .await?
        .ok_or_else(|| Error::Unauthorized("record no longer exists".into()))?;
    let token = auth::issue_token(&auth::signing_key(&secret, &token_key), &name, &id, email)?;
    let file_token = file_token_for(&auth::signing_key(&secret, &token_key), &name, &id, email);
    Ok(Json(json!({ "token": token, "fileToken": file_token, "record": record })))
}

/// Create the first administrator. Refuses once one exists, so it is safe to
/// leave routed.
async fn install_superuser(
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    headers: axum::http::HeaderMap,
    ctx: Ctx,
    Json(body): Json<Value>,
) -> Result<(StatusCode, Json<Value>)> {
    // From this machine, as is; from anywhere else, with the code the server printed when it started.
    let said = body.get("setupCode").and_then(Value::as_str).unwrap_or("").trim().to_uppercase();
    if !from_this_machine(&peer, &headers) && said != *SETUP_CODE {
        return Err(Error::Forbidden(
            "the setup code is missing or wrong: it is in the server's log, printed when it started".into(),
        ));
    }
    let body: PasswordLogin = serde_json::from_value(body).map_err(|e| Error::bad(e.to_string()))?;
    let existing = ctx
        .db
        .list_records(auth::SUPERUSERS, &ListQuery::default(), &Auth::superuser())
        .await?;
    if existing.total_items > 0 {
        return Err(Error::Forbidden(
            "a superuser already exists; sign in instead".into(),
        ));
    }
    let email = body
        .identity
        .or(body.email)
        .ok_or_else(|| Error::bad("email is required"))?;

    let mut data = Record::new();
    data.insert("email".into(), Value::String(email));
    data.insert("password".into(), Value::String(body.password));
    data.insert("verified".into(), Value::Bool(true));

    let record = ctx
        .db
        .create_record(auth::SUPERUSERS, data, &Auth::superuser())
        .await?;
    Ok((StatusCode::CREATED, Json(json!({ "record": record }))))
}

// ---------------------------------------------------------- collections

#[derive(Debug, Deserialize)]
struct Impersonation {
    /// How long the token should last, in seconds.
    #[serde(default)]
    ttl: Option<u64>,
}

/// A token that is somebody else, for an administrator.
///
/// The dashboard reads as a superuser, and a superuser is exempt from every
/// rule — which makes it the one place that cannot show what a rule does.
/// This is the answer to that: a token for one person, used against the very
/// same API their application calls, so what comes back is what they would
/// get. There is no other way to check a rule that is honest, because any
/// other way is the server explaining itself rather than behaving.
///
/// Short by default, and never longer than an ordinary session. It is a key
/// to somebody's account: the only good reason to hold one is to look at
/// something, and looking does not take a fortnight.
/// How long a file token lasts: an hour, renewed by the client while a page is open; a link copied out of a page
/// opens nothing for long.
pub(crate) const FILE_TOKEN_SECS: u64 = 3600;

/// The file token that goes with a sign-in's answer, so pictures show from the first page.
fn file_token_for(key: &str, collection: &str, id: &str, email: &str) -> Value {
    auth::issue_token_for(key, collection, id, email, FILE_TOKEN_SECS).map(Value::String).unwrap_or(Value::Null)
}

/// `POST /api/files/token`: a short-lived token for the caller, for the addresses a browser fetches without
/// headers — an `<img>`, a download link — as `?token=` (see `fileUrl`). It is the caller's own token, only
/// shorter, so it reads exactly what they may read.
async fn file_token(ctx: Ctx) -> Result<Json<Value>> {
    let (Some(collection), Some(id)) = (ctx.auth.collection.clone(), ctx.auth.id.clone()) else {
        return Err(Error::Unauthorized("sign in for a file token".into()));
    };
    let secret = ctx.db.jwt_secret().await?;
    let token_key = ctx.db.token_key(&collection, &id).await?.ok_or_else(|| Error::Unauthorized("sign in again".into()))?;
    let token = auth::issue_token_for(&auth::signing_key(&secret, &token_key), &collection, &id, ctx.auth.email.as_deref().unwrap_or(""), FILE_TOKEN_SECS)?;
    Ok(Json(json!({ "token": token, "expires_in": FILE_TOKEN_SECS })))
}

async fn impersonate(
    ctx: Ctx,
    Path((name, id)): Path<(String, String)>,
    Json(body): Json<Impersonation>,
) -> Result<Json<Value>> {
    ctx.require_superuser("impersonating somebody")?;
    require_auth_collection(&ctx, &name).await?;

    // Read as a superuser on purpose: the point is to reach an account whose
    // own rules would hide it, and the caller is already the administrator
    // those rules exist to be administered by.
    let record = ctx.db.get_record(&name, &id, &Auth::superuser()).await?;
    let email = record
        .get("email")
        .and_then(|v| v.as_str())
        .unwrap_or_default();

    let ttl = body
        .ttl
        .unwrap_or(DEFAULT_IMPERSONATION_SECS)
        .clamp(60, auth::TOKEN_TTL_SECS);

    let secret = ctx.db.jwt_secret().await?;
    let token_key = ctx
        .db
        .token_key(&name, &id)
        .await?
        .ok_or_else(|| Error::NotFound(format!("record {name}/{id}")))?;
    let token = auth::issue_token_for(
        &auth::signing_key(&secret, &token_key),
        &name,
        &id,
        email,
        ttl,
    )?;

    // Logged, because the useful question about impersonation is never
    // whether it is possible but who did it and to whom.
    tracing::info!(
        collection = %name,
        record = %id,
        by = ?ctx.auth.id,
        "issued an impersonation token"
    );

    Ok(Json(json!({
        "token": token,
        "expires_in": ttl,
        "record": { "id": id, "email": email },
    })))
}

/// An hour: long enough to look at a screen, short enough to forget about.
const DEFAULT_IMPERSONATION_SECS: u64 = 60 * 60;

/// Sign this account out of everywhere.
///
/// Rotating the signing key invalidates every token already issued for the
/// record, which is what a password change does as a side effect. Here it is
/// the whole operation: for the account left signed in on a lost phone, where
/// the password is fine and the sessions are not.
async fn revoke_tokens(ctx: Ctx, Path((name, id)): Path<(String, String)>) -> Result<StatusCode> {
    ctx.require_superuser("revoking somebody's tokens")?;
    require_auth_collection(&ctx, &name).await?;
    ctx.db.rotate_token_key(&name, &id).await?;
    tracing::info!(collection = %name, record = %id, by = ?ctx.auth.id, "revoked tokens");
    Ok(StatusCode::NO_CONTENT)
}

/// The roles that exist, which is to say the ones somebody holds.
///
/// Superuser-only, because it is a census of the people in this project and
/// an ordinary caller has no business counting them.
async fn roles_in_use(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("listing roles")?;
    let items: Vec<Value> = ctx
        .db
        .roles_in_use()
        .await?
        .into_iter()
        .map(|(name, held_by)| json!({ "name": name, "heldBy": held_by }))
        .collect();
    Ok(Json(json!({ "items": items })))
}

/// What the caller may do, everywhere, in one answer.
///
/// One call rather than one per control: a screen that asks per button is a
/// screen that flickers, and a screen that asks on every render is a denial
/// of service it wrote itself. The whole table is small — a handful of
/// collections times five actions — and it changes when the caller does,
/// which is exactly when a client would fetch it again.
///
/// Open to anonymous callers on purpose. What comes back for one is the
/// public surface of the API, which they can discover by asking anyway; what
/// it saves them is finding out by being refused.
async fn permissions(ctx: Ctx) -> Result<Json<Value>> {
    let collections = ctx.db.permissions(&ctx.auth).await?;
    Ok(Json(json!({
        "auth": {
            "id": ctx.auth.id,
            "collection": ctx.auth.collection,
            "superuser": ctx.auth.superuser,
        },
        "collections": collections,
    })))
}

/// A collection's fields as the caller meets them: for views and forms made from the schema.
async fn collection_fields(ctx: Ctx, Path(name): Path<String>) -> Result<Json<Value>> {
    Ok(Json(json!({ "items": ctx.db.fields_for(&name, &ctx.auth).await? })))
}

async fn list_collections(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("listing collections")?;
    Ok(Json(json!({ "items": ctx.db.list_collections().await? })))
}

async fn get_collection(ctx: Ctx, Path(name): Path<String>) -> Result<Json<Collection>> {
    ctx.require_superuser("reading a collection")?;
    Ok(Json(ctx.db.get_collection(&name).await?))
}

async fn create_collection(
    ctx: Ctx,
    Json(body): Json<NewCollection>,
) -> Result<(StatusCode, Json<Collection>)> {
    ctx.require_superuser("creating a collection")?;
    let created = ctx.db.create_collection(body).await?;
    Ok((StatusCode::CREATED, Json(created)))
}

async fn update_collection(
    ctx: Ctx,
    Path(name): Path<String>,
    Json(patch): Json<crate::schema::CollectionPatch>,
) -> Result<Json<crate::schema::Collection>> {
    ctx.require_superuser("changing a collection")?;
    Ok(Json(ctx.db.update_collection(&name, patch).await?))
}

async fn delete_collection(ctx: Ctx, Path(name): Path<String>) -> Result<StatusCode> {
    ctx.require_superuser("deleting a collection")?;
    // Sluurp's own (a form's answers, a page's table) go with what made them, never on their own.
    if crate::schema::is_managed(&name) || name.starts_with('_') {
        return Err(Error::Forbidden(format!("{name} is managed by Sluurp: delete the form, page or feature it belongs to instead")));
    }
    ctx.db.delete_collection(&name).await?;
    Ok(StatusCode::NO_CONTENT)
}

// -------------------------------------------------------------- records

/// Every story file the admin's Components screen can render, as the module
/// to import: the kit's, then each app's own `*.stories.tsx`, wherever it is
/// in the app (the one at `/`, then each mounted at `/<name>/`). Found by
/// the name alone, as the kit's are.
/// Features still being refined, on only where `SLUURP_PREVIEW` names them
/// (`sites,motion`): the local dev server sets it, a deployed server does not.
pub fn preview(feature: &str) -> bool {
    static ON: std::sync::LazyLock<Vec<String>> = std::sync::LazyLock::new(|| {
        std::env::var("SLUURP_PREVIEW")
            .unwrap_or_default()
            .split(',')
            .map(|f| f.trim().to_string())
            .filter(|f| !f.is_empty())
            .collect()
    });
    ON.iter().any(|f| f == feature)
}

async fn stories(State(state): State<AppState>) -> Json<Vec<String>> {
    Json(story_paths(&state))
}

/// Every story file the Storyboard lists: each app's.
pub fn story_paths(state: &AppState) -> Vec<String> {
    let mut found = Vec::new();
    let mut apps: Vec<(String, std::path::PathBuf)> = state
        .public_dir
        .clone()
        .map(|d| ("/".to_string(), d))
        .into_iter()
        .collect();
    apps.extend(
        state
            .mounts
            .iter()
            .map(|m| (format!("/{}/", m.name), m.dir.clone())),
    );
    for (at, dir) in apps {
        let mut mine = vec![];
        walk_stories(&dir, &dir, &mut mine, 0);
        mine.sort();
        found.extend(mine.into_iter().map(|path| format!("{at}{path}")));
    }
    found
}

/// `*.stories.tsx` under `dir`, as paths from `root`: not into what is
/// vendored, installed or hidden, and not deeper than an app goes.
fn walk_stories(
    root: &std::path::Path,
    dir: &std::path::Path,
    out: &mut Vec<String>,
    depth: usize,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "node_modules" || name == "vendor" {
            continue;
        }
        if path.is_dir() {
            if depth < 6 {
                walk_stories(root, &path, out, depth + 1);
            }
        } else if name.ends_with(".stories.tsx")
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

/// `near`: rows closest in meaning to these words first (see `semantic`);
/// `on`: the fields compared, when not the searchable ones.
#[derive(serde::Deserialize, Default)]
struct Near {
    near: Option<String>,
    on: Option<String>,
}

/// `expand=pupil,pupil.class`: related records embedded under `expand`.
#[derive(serde::Deserialize, Default)]
struct Expand {
    expand: Option<String>,
    /// Which fields to return: `name,expand.org.name`.
    fields: Option<String>,
}

async fn list_records(
    ctx: Ctx,
    Path(name): Path<String>,
    Query(query): Query<ListQuery>,
    Query(near): Query<Near>,
    Query(expand): Query<Expand>,
) -> Result<Json<Page>> {
    let mut page = if let Some(words) = near
        .near
        .as_deref()
        .map(str::trim)
        .filter(|w| !w.is_empty())
    {
        crate::semantic::near(
            ctx.db.as_ref(),
            &name,
            &query,
            words,
            near.on.as_deref(),
            &ctx.auth,
        )
        .await?
    } else {
        ctx.db.list_records(&name, &query, &ctx.auth).await?
    };
    if let Some(paths) = expand.expand.as_deref() {
        crate::expand::expand(ctx.db.as_ref(), &name, &mut page.items, paths, &ctx.auth).await?;
    }
    if let Some(fields) = expand.fields.as_deref().filter(|f| !f.trim().is_empty()) {
        for row in &mut page.items {
            crate::expand::pick_record(row, fields)?;
        }
    }
    Ok(Json(page))
}

/// Grouped counts and totals, under the collection's list rule.
async fn aggregate_records(
    ctx: Ctx,
    Path(name): Path<String>,
    Query(query): Query<crate::storage::AggregateQuery>,
) -> Result<Json<Value>> {
    Ok(Json(
        ctx.db.aggregate_records(&name, &query, &ctx.auth).await?,
    ))
}

/// `GET …/records/{id}/history`: a record's past, newest first, each
/// version as the caller may see it — what changed from what to what, who,
/// when, and why (`X-Sluurp-Reason`). For a collection that keeps history.
async fn record_history(ctx: Ctx, Path((name, id)): Path<(String, String)>) -> Result<Json<Value>> {
    let entries = ctx.db.record_history(&name, &id, &ctx.auth).await?;
    Ok(Json(json!({ "items": entries })))
}

/// `GET …/records/{id}/history/{seq}`: one version of a record.
async fn record_version(
    ctx: Ctx,
    Path((name, id, seq)): Path<(String, String, i64)>,
) -> Result<Json<Record>> {
    Ok(Json(ctx.db.version_of(&name, &id, seq, &ctx.auth).await?))
}

/// `POST …/records/{id}/history/{seq}/restore`: the record as that version
/// had it, written as an ordinary update — or, if it has been deleted since,
/// recreated under its id — so the rules, the hooks, the realtime and the
/// log itself see a write like any other.
async fn restore_version(
    State(state): State<AppState>,
    ctx: Ctx,
    Path((name, id, seq)): Path<(String, String, i64)>,
) -> Result<Json<Record>> {
    let mut body = ctx.db.version_of(&name, &id, seq, &ctx.auth).await?;
    for meta in [
        "created_at",
        "updated_at",
        "created_by",
        "updated_by",
        "collectionId",
        "collectionName",
        "expand",
    ] {
        body.remove(meta);
    }
    let exists = ctx.db.get_record(&name, &id, &ctx.auth).await.is_ok();
    if exists {
        body.remove("id");
        update_record(State(state), ctx, Path((name, id)), Json(body)).await
    } else {
        body.insert("id".into(), Value::String(id));
        create_record(State(state), ctx, Path(name), Json(body))
            .await
            .map(|(_, record)| record)
    }
}

#[derive(serde::Deserialize)]
struct ChangesQuery {
    #[serde(default)]
    since: i64,
    #[serde(default = "changes_page")]
    limit: u32,
}

fn changes_page() -> u32 {
    200
}

/// `GET …/changes?since=`: the collection's changes after `since`, in the
/// order they happened, as the caller may see them — what a cache, a live
/// query or a sync follows. `next` is what to ask from next time.
async fn collection_changes(
    ctx: Ctx,
    Path(name): Path<String>,
    Query(query): Query<ChangesQuery>,
) -> Result<Json<Value>> {
    Ok(Json(
        ctx.db
            .changes_since(&name, query.since, query.limit, &ctx.auth)
            .await?,
    ))
}

async fn get_record(
    ctx: Ctx,
    Path((name, id)): Path<(String, String)>,
    Query(expand): Query<Expand>,
) -> Result<Json<Record>> {
    let record = ctx.db.get_record(&name, &id, &ctx.auth).await?;
    let mut rows = [record];
    if let Some(paths) = expand.expand.as_deref() {
        crate::expand::expand(ctx.db.as_ref(), &name, &mut rows, paths, &ctx.auth).await?;
    }
    if let Some(fields) = expand.fields.as_deref().filter(|f| !f.trim().is_empty()) {
        crate::expand::pick_record(&mut rows[0], fields)?;
    }
    let [record] = rows;
    Ok(Json(record))
}

/// A create as JSON, or as `multipart/form-data` with the record's files in the same request (`files::create_with_files`).
async fn create_any(State(state): State<AppState>, ctx: Ctx, Path(name): Path<String>, request: axum::extract::Request) -> Result<(StatusCode, Json<Record>)> {
    use axum::extract::FromRequest;
    let multipart = request.headers().get(axum::http::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).is_some_and(|t| t.starts_with("multipart/form-data"));
    if multipart {
        let parts = axum::extract::Multipart::from_request(request, &state).await.map_err(|e| Error::bad(e.to_string()))?;
        return crate::files::create_with_files(ctx, name, parts).await;
    }
    let Json(body) = Json::<Record>::from_request(request, &state).await.map_err(|e| Error::bad(e.body_text()))?;
    create_record(State(state), ctx, Path(name), Json(body)).await
}

pub(crate) async fn create_record(
    State(state): State<AppState>,
    ctx: Ctx,
    Path(name): Path<String>,
    Json(body): Json<Record>,
) -> Result<(StatusCode, Json<Record>)> {
    let (body, guard) = ctx
        .before_write(&name, crate::hooks::Event::BeforeCreate, body, None)
        .await?;
    let created = ctx.db.create_record(&name, body, &ctx.auth).await?;
    guard.done();
    if let Some(id) = created.get("id").and_then(|v| v.as_str()) {
        ctx.hub
            .publish(ctx.db.as_ref(), &ctx.project, &name, RtAction::Create, id)
            .await;
    }
    refresh_watchers(&ctx, &state, &name).await;
    Ok((StatusCode::CREATED, Json(created)))
}

pub(crate) async fn update_record(
    State(state): State<AppState>,
    ctx: Ctx,
    Path((name, id)): Path<(String, String)>,
    Json(body): Json<Record>,
) -> Result<Json<Record>> {
    // The row as it stands is read before the hook, so a hook can compare what
    // is changing rather than only seeing the patch. Read as the system: a hook reads every row anyway, and a
    // free time to be claimed may be one the writer cannot read yet.
    let previous = match ctx.hooked(&name).await? {
        true => ctx.db.get_record(&name, &id, &crate::auth::Auth::superuser()).await.ok(),
        false => None,
    };
    let (body, guard) = ctx
        .before_write(&name, crate::hooks::Event::BeforeUpdate, body, previous)
        .await?;
    let updated = ctx
        .db
        .update_record(&name, &id, body.clone(), &ctx.auth)
        .await?;
    guard.done();
    // A file field cleared by an ordinary write gives its bytes back. Done
    // after the update so a refused write releases nothing.
    crate::files::release_cleared(&ctx, &name, &id, &body).await;
    // A new password ends every session (its token key is new): the person's open pages are told at once,
    // wherever they are, rather than finding out at their next request.
    if body.contains_key("password") {
        ctx.rooms.send_to(&ctx.project, std::slice::from_ref(&id), crate::ws::Outgoing::Message { message: json!({ "type": "signed-out", "why": "password" }) });
        let by = if ctx.auth.id.as_deref() == Some(id.as_str()) && ctx.auth.collection.as_deref() == Some(name.as_str()) { "owner" } else { "administrator" };
        crate::security::password_changed(&ctx, &name, &id, by).await;
    }
    ctx.hub
        .publish(ctx.db.as_ref(), &ctx.project, &name, RtAction::Update, &id)
        .await;
    refresh_watchers(&ctx, &state, &name).await;
    Ok(Json(updated))
}

pub(crate) async fn delete_record(
    State(state): State<AppState>,
    ctx: Ctx,
    Path((name, id)): Path<(String, String)>,
) -> Result<Json<Value>> {
    // The last administrator stays: without one, the first visitor could make themselves one.
    if name == crate::auth::SUPERUSERS
        && ctx.db.list_records(crate::auth::SUPERUSERS, &ListQuery::default(), &Auth::superuser()).await?.total_items <= 1
    {
        return Err(Error::Forbidden("the last administrator cannot be deleted: add another first".into()));
    }
    // Who may know about this has to be settled while the row still exists.
    let watchers = ctx
        .hub
        .visible_watchers(ctx.db.as_ref(), &ctx.project, &name, &id)
        .await;
    let previous = match ctx.hooked(&name).await? {
        true => ctx.db.get_record(&name, &id, &ctx.auth).await.ok(),
        false => None,
    };
    let (_, guard) = ctx
        .before_write(
            &name,
            crate::hooks::Event::BeforeDelete,
            previous.clone().unwrap_or_default(),
            previous,
        )
        .await?;
    let bin = ctx.db.delete_record_binned(&name, &id, &ctx.auth).await?;
    guard.done();
    ctx.hub.publish_delete(watchers, &name, &id);
    refresh_watchers(&ctx, &state, &name).await;
    // What went is in the bin, and this says where: an Undo is one call.
    Ok(Json(json!({ "bin": bin })))
}

/// `GET /api/bin` (`?collection=photos`): what the caller deleted, newest first, each with the record as it was.
async fn list_bin(ctx: Ctx, Query(query): Query<std::collections::HashMap<String, String>>) -> Result<Json<Value>> {
    let items = ctx.db.bin_list(query.get("collection").map(String::as_str), &ctx.auth).await?;
    Ok(Json(json!({ "items": items })))
}

/// `POST /api/bin/{id}/restore`: put back what a delete took.
async fn restore_bin(
    State(state): State<AppState>,
    ctx: Ctx,
    Path(bin): Path<String>,
) -> Result<Json<Value>> {
    let (collection, record) = ctx.db.restore_bin(&bin, &ctx.auth).await?;
    refresh_watchers(&ctx, &state, &collection).await;
    Ok(Json(json!({ "collection": collection, "id": record })))
}

/// Which rows may be chosen for a relation field.
///
/// The dashboard's picker asks this rather than listing the target collection
/// directly, so a constraint written once in a hook is enforced on save *and*
/// visible while choosing. Without it a user learns what they may do by being
/// refused, which is the worst time to find out.
///
/// A collection with no hook, or a hook with no `candidates`, falls back to an
/// ordinary search: every row is a candidate, which is the honest answer when
/// nothing has said otherwise.
async fn relation_options(
    ctx: Ctx,
    Path((name, field)): Path<(String, String)>,
    Query(query): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Value>> {
    let term = query.get("term").cloned().unwrap_or_default();

    let collection = ctx.db.get_collection(&name).await?;
    let definition = collection
        .schema
        .iter()
        .find(|f| f.name == field)
        .ok_or_else(|| Error::NotFound(format!("field {field:?} of {name}")))?;
    let target = definition
        .relation
        .clone()
        .ok_or_else(|| Error::bad(format!("{field} is not a relation")))?;

    if let Some(source) = ctx.hook_source(&name).await?
        && let Some(value) = crate::hooks::candidates(
            ctx.db.clone(),
            source,
            name.clone(),
            field.clone(),
            term.clone(),
            ctx.auth.clone(),
            ctx.public_dir.clone(),
        )
        .await?
    {
        return Ok(Json(json!({ "items": value, "collection": target })));
    }

    // The fallback: the target collection's own rows, as the caller may see
    // them, matched on its text fields.
    let target_collection = ctx.db.get_collection(&target).await?;
    let needle = term.trim().replace('"', "");
    let filter = if needle.is_empty() {
        String::new()
    } else {
        let mut terms = vec![format!("id ~ \"{needle}\"")];
        for f in &target_collection.schema {
            // A field with a visibility rule is left out of the search, even
            // where this caller could see it. The alternative is a typeahead
            // that answers from a column somebody may not read — which is the
            // same character-at-a-time leak the filter language refuses, only
            // written by the server on their behalf.
            if f.field_type == crate::schema::FieldType::Text && f.visible.is_none() {
                terms.push(format!("{} ~ \"{needle}\"", f.name));
            }
        }
        terms.join(" || ")
    };

    let page = ctx
        .db
        .list_records(
            &target,
            &crate::storage::ListQuery {
                per_page: 20,
                sort: Some("-created_at".into()),
                filter: if filter.is_empty() {
                    None
                } else {
                    Some(filter)
                },
                ..Default::default()
            },
            &ctx.auth,
        )
        .await?;

    let items: Vec<Value> = page
        .items
        .iter()
        .map(|row| {
            json!({
                "value": row.get("id").cloned().unwrap_or(Value::Null),
                "label": label_of(&target_collection, row),
                "hint": row.get("id").cloned().unwrap_or(Value::Null),
            })
        })
        .collect();

    Ok(Json(json!({ "items": items, "collection": target })))
}

/// A human label for a row: its first two text fields, or its id.
fn label_of(collection: &crate::schema::Collection, row: &Record) -> String {
    let named: Vec<String> = collection
        .schema
        .iter()
        .filter(|f| f.field_type == crate::schema::FieldType::Text)
        .filter_map(|f| {
            row.get(&f.name)
                .and_then(|v| v.as_str())
                .map(str::to_string)
        })
        .filter(|s| !s.is_empty())
        .take(2)
        .collect();
    if named.is_empty() {
        row.get("id")
            .and_then(|v| v.as_str())
            .unwrap_or_default()
            .to_string()
    } else {
        named.join(" ")
    }
}

// ------------------------------------------------------------ directories

/// The directory federating a collection, if one does.
async fn directory_for(ctx: &Ctx, collection: &str) -> Result<Option<crate::ldap::Directory>> {
    for stored in ctx.db.directories().await? {
        let Ok(directory) = serde_json::from_str::<crate::ldap::Directory>(&stored) else {
            continue;
        };
        if directory.enabled && directory.collection == collection {
            return Ok(Some(directory));
        }
    }
    Ok(None)
}

/// Try a sign-in against the directory.
///
/// `Ok(None)` means "not this directory's problem" — the account is not there
/// — so the local password path still runs. A wrong password for an account
/// the directory *does* hold is a refusal, not a fallthrough: otherwise a
/// stale local password would outlive the directory revoking it, which is the
/// opposite of what federating is for.
async fn sign_in_through_directory(
    ctx: &Ctx,
    directory: &crate::ldap::Directory,
    identity: &str,
    password: &str,
) -> Result<Option<Value>> {
    use crate::ldap::{Outcome, Provisioning};

    let outcome = ctx
        .sys
        .directory
        .authenticate(directory, identity, password)
        .await?;

    let entry = match outcome {
        Outcome::Authenticated(entry) => entry,
        Outcome::Unknown => return Ok(None),
        Outcome::Rejected => return Err(Error::Unauthorized("invalid credentials".into())),
    };

    let admin = crate::auth::Auth::superuser();
    let fields = directory.record_from(&entry);
    let email = fields
        .get("email")
        .and_then(|v| v.as_str())
        .unwrap_or(identity)
        .to_string();

    // An existing record is found by the address the directory gave, which is
    // the only identifier both sides agree on.
    let existing = ctx
        .db
        .list_records(
            &directory.collection,
            &crate::storage::ListQuery {
                per_page: 1,
                filter: Some(format!("email = \"{}\"", email.replace('"', ""))),
                ..Default::default()
            },
            &admin,
        )
        .await?;

    let record = match existing.items.first() {
        Some(record) => {
            // The directory is authoritative, so what it says is written back:
            // a change of surname or of group membership takes effect on the
            // next sign-in rather than needing anyone to notice.
            let id = record
                .get("id")
                .and_then(|v| v.as_str())
                .ok_or_else(|| Error::Other(anyhow::anyhow!("a record has no id")))?
                .to_string();
            let mut patch = Record::new();
            for (key, value) in &fields {
                if record.get(key) != Some(value) {
                    patch.insert(key.clone(), value.clone());
                }
            }
            if patch.is_empty() {
                record.clone()
            } else {
                ctx.db
                    .update_record(&directory.collection, &id, patch, &admin)
                    .await?
            }
        }
        None if directory.provisioning == Provisioning::None => {
            // The password was right, and this person still may not in. That
            // is a decision somebody made on purpose, so it is said plainly
            // rather than dressed up as a bad password.
            return Err(Error::Forbidden(format!(
                "{} has no account here yet",
                email
            )));
        }
        None => {
            let mut fresh: Record = fields.clone().into_iter().collect();
            fresh.insert("email".into(), Value::String(email.clone()));
            // The directory holds the password. This record must not also
            // hold one that could be used instead, so it gets a long random
            // value nobody ever learns.
            fresh.insert(
                "password".into(),
                Value::String(format!(
                    "{}{}{}",
                    ctx.sys.ids.new_id(),
                    ctx.sys.ids.new_id(),
                    ctx.sys.ids.new_id()
                )),
            );
            ctx.db
                .create_record(&directory.collection, fresh, &admin)
                .await
                .map_err(|e| {
                    Error::bad(format!(
                        "{} could not create an account in {}: {e}. \
                         Give the directory a `defaults` value for it.",
                        directory.name, directory.collection
                    ))
                })?
        }
    };

    let id = record
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| Error::Other(anyhow::anyhow!("the signed-in record has no id")))?;

    // The directory is the first factor, like a password: somebody with a
    // second factor on this record is asked for it here as well, or the
    // directory would be a way round it.
    Ok(Some(
        two_factor::first_factor_passed(ctx, &directory.collection, id, "directory").await?,
    ))
}

async fn list_directories(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("listing directories")?;
    let items: Vec<Value> = ctx
        .db
        .directories()
        .await?
        .iter()
        .filter_map(|s| serde_json::from_str::<crate::ldap::Directory>(s).ok())
        .map(|d| d.public())
        .collect();
    Ok(Json(json!({ "items": items })))
}

async fn save_directory(
    ctx: Ctx,
    Json(mut body): Json<crate::ldap::Directory>,
) -> Result<Json<Value>> {
    ctx.require_superuser("configuring a directory")?;

    // A password left out of an edit keeps the stored one, so a form that
    // cannot show it can still save.
    if body.bind_password.is_empty()
        && let Some(stored) = ctx.db.directory(&body.name).await?
        && let Ok(previous) = serde_json::from_str::<crate::ldap::Directory>(&stored)
    {
        body.bind_password = previous.bind_password;
    }
    body.validate()?;

    let settings = serde_json::to_string(&body)
        .map_err(|e| Error::Other(anyhow::anyhow!("encoding the directory: {e}")))?;
    ctx.db
        .put_directory(&body.name, &settings, &ctx.sys.clock.now())
        .await?;
    Ok(Json(body.public()))
}

async fn delete_directory(ctx: Ctx, Path(name): Path<String>) -> Result<StatusCode> {
    ctx.require_superuser("removing a directory")?;
    ctx.db.delete_directory(&name).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Create an account in the directory itself.
///
/// For a company that wants LDAP to stay the single register of who exists:
/// signing someone up here adds them there, rather than leaving two lists to
/// drift apart.
async fn create_in_directory(
    ctx: Ctx,
    Path(name): Path<String>,
    Json(body): Json<Value>,
) -> Result<(StatusCode, Json<Value>)> {
    ctx.require_superuser("creating an account in a directory")?;

    let stored = ctx
        .db
        .directory(&name)
        .await?
        .ok_or_else(|| Error::NotFound(format!("directory {name:?}")))?;
    let directory: crate::ldap::Directory = serde_json::from_str(&stored).map_err(|e| {
        Error::Other(anyhow::anyhow!(
            "directory {name:?} is stored malformed: {e}"
        ))
    })?;

    if directory.provisioning != crate::ldap::Provisioning::Directory {
        return Err(Error::bad(format!(
            "{name} does not create accounts in the directory; its provisioning is {:?}",
            directory.provisioning
        )));
    }

    let login = body
        .get("login")
        .and_then(|v| v.as_str())
        .ok_or_else(|| Error::bad("login is required"))?;
    let password = body
        .get("password")
        .and_then(|v| v.as_str())
        .ok_or_else(|| Error::bad("password is required"))?;

    let fields = body
        .get("fields")
        .and_then(|v| v.as_object())
        .cloned()
        .unwrap_or_default();

    let entry = ctx
        .sys
        .directory
        .create(&directory, login, password, &fields)
        .await?;

    Ok((
        StatusCode::CREATED,
        Json(json!({ "dn": entry.dn, "login": login })),
    ))
}

// ----------------------------------------------------------------- oauth

/// Read a provider's settings, filling in the endpoints of known ones.
async fn load_provider(ctx: &Ctx, name: &str) -> Result<crate::oauth::Provider> {
    let stored = ctx
        .db
        .oauth_provider(name)
        .await?
        .ok_or_else(|| Error::NotFound(format!("provider {name:?}")))?;
    let mut provider: crate::oauth::Provider = serde_json::from_str(&stored).map_err(|e| {
        Error::Other(anyhow::anyhow!(
            "provider {name:?} is stored malformed: {e}"
        ))
    })?;
    provider.apply_preset();
    if !provider.enabled {
        // Disabled is not a state a signing-in person needs explained.
        return Err(Error::NotFound(format!("provider {name:?}")));
    }
    Ok(provider)
}

async fn list_oauth(ctx: Ctx) -> Result<Json<Value>> {
    // The stored settings carry the client secret, so the list is the public
    // view even for an administrator; the secret is write-only.
    let items: Vec<Value> = ctx
        .db
        .oauth_providers()
        .await?
        .iter()
        .filter_map(|s| serde_json::from_str::<crate::oauth::Provider>(s).ok())
        .map(|mut p| {
            p.apply_preset();
            p.public()
        })
        .collect();
    Ok(Json(json!({ "items": items })))
}

async fn save_oauth(ctx: Ctx, Json(mut body): Json<crate::oauth::Provider>) -> Result<Json<Value>> {
    ctx.require_superuser("configuring a sign-in provider")?;

    // A secret left out of an edit keeps the stored one, so a form that shows
    // everything except the secret can still save.
    if body.client_secret.is_empty()
        && let Some(stored) = ctx.db.oauth_provider(&body.name).await?
        && let Ok(previous) = serde_json::from_str::<crate::oauth::Provider>(&stored)
    {
        body.client_secret = previous.client_secret;
    }

    body.apply_preset();
    body.validate()?;

    let settings = serde_json::to_string(&body)
        .map_err(|e| Error::Other(anyhow::anyhow!("encoding the provider: {e}")))?;
    ctx.db
        .put_oauth_provider(&body.name, &settings, &ctx.sys.clock.now())
        .await?;
    Ok(Json(body.public()))
}

async fn delete_oauth(ctx: Ctx, Path(name): Path<String>) -> Result<StatusCode> {
    ctx.require_superuser("removing a sign-in provider")?;
    ctx.db.delete_oauth_provider(&name).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Where this server's callback lives, as the provider must be told it.
fn callback_url(headers: &axum::http::HeaderMap, provider: &str) -> String {
    format!("{}/api/oauth/callback/{provider}", origin_of(headers))
}

/// The origin this request arrived on.
///
/// Taken from the request rather than configured, so the same binary works on
/// localhost, on a staging host and in production without being told which.
fn origin_of(headers: &axum::http::HeaderMap) -> String {
    let host = headers
        .get(axum::http::header::HOST)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("localhost");
    // A proxy terminating TLS says so; without one, a local host is plain.
    let scheme = headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .unwrap_or(
            if host.starts_with("localhost") || host.starts_with("127.0.0.1") {
                "http"
            } else {
                "https"
            },
        );
    format!("{scheme}://{host}")
}

#[derive(serde::Deserialize)]
struct StartQuery {
    #[serde(default)]
    redirect: String,
    /// Return the URL instead of a redirect, for a page that wants to open a
    /// popup or show the destination first.
    #[serde(default)]
    json: bool,
}

/// Begin a sign-in.
async fn oauth_start(
    ctx: Ctx,
    Path((collection, provider_name)): Path<(String, String)>,
    Query(query): Query<StartQuery>,
    headers: axum::http::HeaderMap,
) -> Result<Response> {
    let provider = load_provider(&ctx, &provider_name).await?;

    // The collection is in the path for readability, but the provider decides
    // it: a URL must not be able to point a Google sign-in at `_superusers`.
    if collection != provider.collection {
        return Err(Error::bad(format!(
            "{provider_name} signs in to {}, not {collection}",
            provider.collection
        )));
    }

    let origin = origin_of(&headers);
    let redirect = crate::oauth::allowed_redirect(&provider, &query.redirect, &origin)?;

    let state = ctx.sys.ids.new_id();
    // Two ids' worth of entropy, so the verifier clears the 43-character
    // minimum the specification sets and is not merely an id.
    let verifier = format!(
        "{}{}{}",
        ctx.sys.ids.new_id(),
        ctx.sys.ids.new_id(),
        ctx.sys.ids.new_id()
    );
    let challenge = crate::oauth::pkce(&verifier);

    let now = ctx.sys.clock.now();
    let expires = crate::oauth::expires_at(&now, crate::oauth::STATE_TTL_SECONDS);
    ctx.db
        .put_oauth_state(
            &state,
            &provider.name,
            &provider.collection,
            &verifier,
            &redirect,
            &now,
            &expires,
        )
        .await?;

    let url = crate::oauth::authorize_url(
        &provider,
        &state,
        &challenge,
        &callback_url(&headers, &provider.name),
    );

    if query.json {
        return Ok(Json(json!({ "url": url })).into_response());
    }
    Ok(Redirect::temporary(&url).into_response())
}

#[derive(serde::Deserialize)]
struct CallbackQuery {
    #[serde(default)]
    code: String,
    #[serde(default)]
    state: String,
    #[serde(default)]
    error: String,
}

/// Finish a sign-in: exchange the code, find or make the account, hand back a
/// token.
async fn oauth_callback(
    ctx: Ctx,
    Path(provider_name): Path<String>,
    Query(query): Query<CallbackQuery>,
    headers: axum::http::HeaderMap,
) -> Result<Response> {
    let now = ctx.sys.clock.now();
    let pending = ctx
        .db
        .take_oauth_state(&query.state, &now)
        .await?
        // An unknown state is an expired one, a replayed one, or one that was
        // never issued. None of those is worth telling apart out loud.
        .ok_or_else(|| Error::bad("this sign-in has expired; start it again"))?;

    if pending.provider != provider_name {
        return Err(Error::bad("this sign-in does not belong to that provider"));
    }
    if !query.error.is_empty() {
        // The provider refused, usually because the person declined.
        return Ok(Redirect::temporary(&format!(
            "{}#error={}",
            pending.redirect,
            crate::oauth::encode(&query.error)
        ))
        .into_response());
    }
    if query.code.is_empty() {
        return Err(Error::bad("the provider sent no authorization code"));
    }

    let provider = load_provider(&ctx, &provider_name).await?;
    let account = exchange(
        &provider,
        &query.code,
        &pending.verifier,
        &callback_url(&headers, &provider_name),
    )
    .await?;

    let record = find_or_create(&ctx, &provider, &account, &now).await?;
    let id = record
        .get("id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| Error::Other(anyhow::anyhow!("the signed-in record has no id")))?;

    // The provider is the first factor. Through the same gate as a password,
    // so a record with a second factor is asked for it here too — otherwise
    // "Sign in with Google" would be the way round it.
    let out = two_factor::first_factor_passed(&ctx, &provider.collection, id, &format!("oauth:{}", provider.name)).await?;
    if let Some(token) = out.get("token").and_then(|v| v.as_str()) {
        // The token goes in the fragment, which browsers do not send to
        // servers: not in a query string, where it would land in access logs,
        // referrer headers and anything that records URLs.
        return Ok(Redirect::temporary(&format!(
            "{}#token={}",
            pending.redirect,
            crate::oauth::encode(token)
        ))
        .into_response());
    }
    let ticket = out.get("ticket").and_then(|v| v.as_str()).ok_or_else(|| {
        Error::Other(anyhow::anyhow!(
            "a sign-in gave neither a session nor a challenge"
        ))
    })?;

    // The six digits are asked for on Sluurp's own sign-in page, which then
    // returns to the application the way a finished sign-in always does. It
    // returns only to a path on this site — so a registered address on
    // another one cannot finish a two-factor sign-in, and is told so rather
    // than being handed a session that skipped the second step.
    let origin = origin_of(&headers);
    let path = if pending.redirect.starts_with('/') && !pending.redirect.starts_with("//") {
        Some(pending.redirect.clone())
    } else if !origin.is_empty() && pending.redirect.starts_with(&origin) {
        Some(format!(
            "/{}",
            pending.redirect[origin.len()..].trim_start_matches('/')
        ))
    } else {
        None
    };
    let Some(path) = path else {
        return Ok(Redirect::temporary(&format!(
            "{}#error={}",
            pending.redirect,
            crate::oauth::encode("two-factor sign-in must return to this site")
        ))
        .into_response());
    };
    Ok(Redirect::temporary(&format!(
        "/_/signin?collection={}&redirect={}#mfa={}",
        crate::oauth::encode(&provider.collection),
        crate::oauth::encode(&path),
        crate::oauth::encode(ticket)
    ))
    .into_response())
}

/// Swap the code for a token, then ask who it belongs to.
async fn exchange(
    provider: &crate::oauth::Provider,
    code: &str,
    verifier: &str,
    callback: &str,
) -> Result<crate::oauth::Account> {
    let http = reqwest::Client::builder()
        // A provider that does not answer must not hold a request open.
        .timeout(std::time::Duration::from_secs(15))
        .build()
        .map_err(|e| Error::Other(anyhow::anyhow!("building the HTTP client: {e}")))?;

    let form = [
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", callback),
        ("client_id", provider.client_id.as_str()),
        ("client_secret", provider.client_secret.as_str()),
        ("code_verifier", verifier),
    ];

    let response = http
        .post(&provider.token_url)
        // GitHub answers form-encoded unless asked otherwise.
        .header(reqwest::header::ACCEPT, "application/json")
        .form(&form)
        .send()
        .await
        .map_err(|e| Error::bad(format!("could not reach {}: {e}", provider.name)))?;

    let status = response.status();
    let body: Value = response
        .json()
        .await
        .map_err(|e| Error::bad(format!("{} sent an unreadable reply: {e}", provider.name)))?;

    if !status.is_success() {
        let described = body
            .get("error_description")
            .or(body.get("error"))
            .and_then(|v| v.as_str())
            .unwrap_or("the provider refused the sign-in");
        return Err(Error::bad(format!("{}: {described}", provider.name)));
    }

    let access = body
        .get("access_token")
        .and_then(|v| v.as_str())
        .ok_or_else(|| Error::bad(format!("{} sent no access token", provider.name)))?;

    let userinfo: Value = http
        .get(&provider.userinfo_url)
        .bearer_auth(access)
        // GitHub rejects a request without one.
        .header(reqwest::header::USER_AGENT, "sluurp")
        .header(reqwest::header::ACCEPT, "application/json")
        .send()
        .await
        .map_err(|e| Error::bad(format!("could not reach {}: {e}", provider.name)))?
        .json()
        .await
        .map_err(|e| Error::bad(format!("{} sent an unreadable profile: {e}", provider.name)))?;

    crate::oauth::read_account(&provider.name, &userinfo)
}

/// Find the local record this account belongs to, or make one.
async fn find_or_create(
    ctx: &Ctx,
    provider: &crate::oauth::Provider,
    account: &crate::oauth::Account,
    now: &str,
) -> Result<Record> {
    let admin = crate::auth::Auth::superuser();

    // The provider's own account id is the durable link: an email address can
    // change hands, an account id does not.
    if let Some((collection, id)) = ctx.db.oauth_identity(&provider.name, &account.id).await?
        && let Ok(record) = ctx.db.get_record(&collection, &id, &admin).await
    {
        return Ok(record);
    }

    // No link yet. A verified address may match an existing user; an
    // unverified one may not, because treating it as proof of identity is how
    // account takeover works.
    if provider.link_by_verified_email
        && account.email_verified
        && let Some(email) = &account.email
    {
        let found = ctx
            .db
            .list_records(
                &provider.collection,
                &crate::storage::ListQuery {
                    per_page: 1,
                    filter: Some(format!("email = \"{}\"", email.replace('"', ""))),
                    ..Default::default()
                },
                &admin,
            )
            .await?;
        if let Some(record) = found.items.first()
            && let Some(id) = record.get("id").and_then(|v| v.as_str())
        {
            ctx.db
                .link_oauth_identity(
                    &provider.name,
                    &account.id,
                    &provider.collection,
                    id,
                    account.email.as_deref(),
                    now,
                )
                .await?;
            return Ok(record.clone());
        }
    }

    if !provider.create_accounts {
        return Err(Error::Forbidden(format!(
            "no account here matches that {} sign-in",
            provider.name
        )));
    }

    // The provider's defaults first, so an app's own required fields — an
    // organisation, a tenant, a role — have values before anything else is
    // written. What the provider actually said wins over them.
    let mut fresh = Record::new();
    for (key, value) in &provider.defaults {
        fresh.insert(key.clone(), value.clone());
    }
    if let Some(email) = &account.email {
        fresh.insert("email".into(), Value::String(email.clone()));
    }
    // Verified by the provider, not by us — and only when the provider said so.
    fresh.insert("verified".into(), Value::Bool(account.email_verified));
    // An auth record needs a password, and this account is not meant to have
    // one: it signs in through the provider. A long random value nobody ever
    // learns is the honest way to say "not by password" to a column that
    // insists on a value — and the person can still set a real one later
    // through a reset, which is the behaviour they would expect.
    fresh.insert(
        "password".into(),
        Value::String(format!(
            "{}{}{}",
            ctx.sys.ids.new_id(),
            ctx.sys.ids.new_id(),
            ctx.sys.ids.new_id()
        )),
    );

    // A display name only where there is somewhere to put it. Guessing at a
    // column and retrying without it would hide whatever else went wrong.
    if let Some(name) = &account.name
        && let Ok(collection) = ctx.db.get_collection(&provider.collection).await
        && collection.field("name").is_some()
    {
        fresh.insert("name".into(), Value::String(name.clone()));
    }

    let created = ctx
        .db
        .create_record(&provider.collection, fresh, &admin)
        .await
        .map_err(|e| {
            // The likeliest cause by far is a required field the provider
            // cannot know about, so the message says where to put one.
            Error::bad(format!(
                "{} could not create an account in {}: {e}.                  Give the provider a `defaults` value for it.",
                provider.name, provider.collection
            ))
        })?;

    if let Some(id) = created.get("id").and_then(|v| v.as_str()) {
        ctx.db
            .link_oauth_identity(
                &provider.name,
                &account.id,
                &provider.collection,
                id,
                account.email.as_deref(),
                now,
            )
            .await?;
    }
    Ok(created)
}

// ------------------------------------------------------------- functions

/// Run a function shipped in the app's bundle.
///
/// The bundle is chosen by the app that owns the request's hostname, so a
/// function always belongs to the app it ran for — and, through the same
/// binding, to that app's project.
async fn call_function(
    ctx: Ctx,
    Path(name): Path<String>,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    method: axum::http::Method,
    Query(query): Query<std::collections::HashMap<String, String>>,
    headers: axum::http::HeaderMap,
    raw: axum::body::Bytes,
) -> Result<Response> {
    let path = crate::functions::bundle_path(&name)?;
    run_function(ctx, name, path, None, None, peer, method, query, headers, raw).await
}

/// A plugin's function: `/api/fn/<plugin>/<name>`, from `plugins/<plugin>/functions/`.
async fn call_plugin_function(
    ctx: Ctx,
    Path((plugin, name)): Path<(String, String)>,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    method: axum::http::Method,
    Query(query): Query<std::collections::HashMap<String, String>>,
    headers: axum::http::HeaderMap,
    raw: axum::body::Bytes,
) -> Result<Response> {
    let path = crate::functions::plugin_path(&plugin, &name)?;
    run_function(ctx, format!("{plugin}/{name}"), path, None, None, peer, method, query, headers, raw).await
}

/// The app's folder plugins go into, for a superuser: none when the server serves a published bundle, which
/// is changed by publishing, not here.
fn plugins_app(ctx: &Ctx) -> Result<std::path::PathBuf> {
    ctx.require_superuser("managing plugins")?;
    ctx.public_dir.clone().ok_or_else(|| Error::bad("plugins are installed into an app served from its folder (sluurp serve --public app)"))
}

/// After plugins changed: what they bring to the database, their migrations, run as the server's start runs them.
/// Their files are already on every node of a swarm: they are rows (see `vfs`).
async fn plugins_changed(ctx: &Ctx, app: &std::path::Path) -> Result<()> {
    for (dir, key) in crate::plugin_migrations_of(app) {
        crate::app_migrations::run(ctx.db.clone(), &key, &dir, &ctx.sys, false, None, Some(app)).await.map_err(|e| Error::bad(format!("{key}: {e}")))?;
    }
    // The model these plugins make, agreed: a node that starts with them waits for it (see `apply_app_schema`).
    if let Some(node) = crate::swarm::files::node() {
        let name = ctx.mount.as_deref().unwrap_or("");
        let code = crate::model_code(app, name);
        node.write(crate::swarm::Request::Set { key: format!("migrated@{name}"), value: json!(code) }).await.map_err(Error::Other)?;
    }
    Ok(())
}

/// `GET /api/plugins` (`?fresh=1` reads the registries again): see `plugin_registry::catalog`.
async fn plugins_catalog(ctx: Ctx, Query(q): Query<std::collections::HashMap<String, String>>) -> Result<Json<Value>> {
    let app = plugins_app(&ctx)?;
    Ok(Json(crate::plugin_registry::catalog(&app, q.contains_key("fresh")).await))
}

/// `GET /api/plugins/<name>/<version>/<path>`: a release's README, picture or short video, checked.
async fn plugins_file(ctx: Ctx, Path((name, version, path)): Path<(String, String, String)>) -> Result<Response> {
    let app = plugins_app(&ctx)?;
    // `…/docs`: the release's docs, as safe HTML for the plugin's page.
    if path == "docs" {
        let html = crate::plugin_registry::docs_html(&app, &name, &version).await.map_err(|e| Error::NotFound(e.to_string()))?;
        return Ok(Json(json!({ "html": html })).into_response());
    }
    let (bytes, kind) = crate::plugin_registry::listing_file(&app, &name, &version, &path).await.map_err(|e| Error::NotFound(e.to_string()))?;
    Ok(([(axum::http::header::CONTENT_TYPE, kind), (axum::http::header::CACHE_CONTROL, "private, max-age=86400")], bytes).into_response())
}

/// `POST /api/plugins/install {"specs": ["peppol", "acme/plugins:invoices@^2"]}`: resolved, checked, installed.
async fn plugins_install(ctx: Ctx, Json(body): Json<Value>) -> Result<Json<Value>> {
    let app = plugins_app(&ctx)?;
    let specs: Vec<String> = body["specs"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_string)).collect();
    if specs.is_empty() {
        return Err(Error::bad("which plugins? {\"specs\": [\"name\"]}"));
    }
    let _one = crate::swarm::plugins::CHANGING.lock().await;
    crate::plugin_registry::add(&app, &specs).await.map_err(|e| Error::bad(e.to_string()))?;
    plugins_changed(&ctx, &app).await?;
    Ok(Json(crate::plugin_registry::catalog(&app, false).await))
}

/// `POST /api/plugins/remove {"names": ["peppol"], "force": false}`: its files, and what only it needed.
async fn plugins_remove(ctx: Ctx, Json(body): Json<Value>) -> Result<Json<Value>> {
    let app = plugins_app(&ctx)?;
    let names: Vec<String> = body["names"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_string)).collect();
    let _one = crate::swarm::plugins::CHANGING.lock().await;
    crate::plugin_registry::remove(&app, &names, body["force"].as_bool().unwrap_or(false)).await.map_err(|e| Error::bad(e.to_string()))?;
    plugins_changed(&ctx, &app).await?;
    Ok(Json(crate::plugin_registry::catalog(&app, false).await))
}

/// `POST /api/plugins/update {"names": []}`: each (or every) plugin to the newest its range allows.
async fn plugins_update(ctx: Ctx, Json(body): Json<Value>) -> Result<Json<Value>> {
    let app = plugins_app(&ctx)?;
    let names: Vec<String> = body["names"].as_array().into_iter().flatten().filter_map(|s| s.as_str().map(str::to_string)).collect();
    let _one = crate::swarm::plugins::CHANGING.lock().await;
    crate::plugin_registry::update(&app, &names).await.map_err(|e| Error::bad(e.to_string()))?;
    plugins_changed(&ctx, &app).await?;
    Ok(Json(crate::plugin_registry::catalog(&app, true).await))
}

/// `POST /api/plugins/store`: removed when Sluurp became MIT open source.
async fn plugins_store(ctx: Ctx, Json(_body): Json<Value>) -> Result<Json<Value>> {
    ctx.require_superuser("plugins store")?;
    Err(Error::NotFound("The commercial plugin store is not available in open-source Sluurp.".into()))
}

/// `POST /api/plugins/registries {"add": "acme/plugins"}` or `{"remove": …}`: where plugins may come from.
async fn plugins_registries(ctx: Ctx, Json(body): Json<Value>) -> Result<Json<Value>> {
    let app = plugins_app(&ctx)?;
    let _one = crate::swarm::plugins::CHANGING.lock().await;
    crate::plugin_registry::registry(&app, body["add"].as_str(), body["remove"].as_str()).await.map_err(|e| Error::bad(e.to_string()))?;
    plugins_changed(&ctx, &app).await?;
    Ok(Json(crate::plugin_registry::catalog(&app, true).await))
}

/// A request a plugin's `routes` claim (see `plugin_calls::route`), to its function, the address after its base its
/// router's; 404 when none does.
async fn plugin_route(
    ctx: Ctx,
    uri: axum::http::Uri,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    method: axum::http::Method,
    Query(query): Query<std::collections::HashMap<String, String>>,
    headers: axum::http::HeaderMap,
    raw: axum::body::Bytes,
) -> Result<Response> {
    let found = ctx.public_dir.as_deref().and_then(|root| crate::plugin_calls::route(root, uri.path()));
    let Some((plugin, function, rest, max)) = found else {
        return Err(Error::NotFound(format!("no route {}", uri.path())));
    };
    if raw.len() > max {
        return Err(Error::BadRequest(format!("{} takes at most {} MB", uri.path(), max / 1024 / 1024)));
    }
    let path = crate::functions::plugin_path(&plugin, &function)?;
    run_function(ctx, format!("{plugin}/{function}"), path, Some(rest), None, peer, method, query, headers, raw).await
}

/// A plugin's function with more address after its name: `/api/fn/forms/form/feedback`, `ctx.params.path` "feedback".
async fn call_plugin_rest(
    ctx: Ctx,
    Path((plugin, name, rest)): Path<(String, String, String)>,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<std::net::SocketAddr>,
    method: axum::http::Method,
    Query(query): Query<std::collections::HashMap<String, String>>,
    headers: axum::http::HeaderMap,
    raw: axum::body::Bytes,
) -> Result<Response> {
    let path = crate::functions::plugin_path(&plugin, &name)?;
    run_function(ctx, format!("{plugin}/{name}"), path, Some(rest), None, peer, method, query, headers, raw).await
}

pub(crate) async fn run_function(
    ctx: Ctx,
    name: String,
    path: String,
    rest: Option<String>,
    params: Option<Value>,
    peer: std::net::SocketAddr,
    method: axum::http::Method,
    query: std::collections::HashMap<String, String>,
    headers: axum::http::HeaderMap,
    raw: axum::body::Bytes,
) -> Result<Response> {
    // JSON as before; XML (or text) as its text, for `Sluurp.XML.parse(ctx.body)`.
    let kind = headers.get(axum::http::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("");
    let kind = kind.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    let mut ctx = ctx;
    let body = if raw.is_empty() {
        None
    } else if !kind.is_empty() && !kind.contains("json") && !kind.contains("xml") && !kind.starts_with("text/") && kind != "application/x-www-form-urlencoded" {
        // A file: kept by Sluurp, never handed to the script; `ctx.upload` says what it is, `ctx.blobs.keep` keeps it.
        ctx.upload = Some((kind.clone(), raw.clone()));
        Some(json!({ "type": kind, "size": raw.len() }))
    } else if kind.contains("xml") || kind.starts_with("text/") || kind.contains("ndjson") || kind == "application/x-www-form-urlencoded" {
        Some(Value::String(String::from_utf8(raw.to_vec()).map_err(|_| Error::bad("the body is not text"))?))
    } else {
        Some(serde_json::from_slice::<Value>(&raw).map_err(|e| Error::bad(format!("the body is not JSON: {e}")))?)
    };
    if ctx.upload.is_none() && !raw.is_empty() {
        ctx.raw = String::from_utf8(raw.to_vec()).ok();
    }
    // Found the way views and hooks are: the directory being served first
    // (the app the call came from, when several are), then the published
    // bundle of the app claiming this hostname.
    let source = app_source(&ctx, &path)
        .await
        .ok_or_else(|| Error::NotFound(format!("function {name:?}")))?;
    // Whose files `ctx.blobs` reaches: the plugin's, or the app's function's own.
    let namespace = crate::functions::blob_space(&name);
    // Asked for lines (`application/x-ndjson`): what the function writes (`ctx.write`) goes out as it is written,
    // its answer last — a long piece of work is seen moving rather than read as stuck.
    let streaming = headers
        .get(axum::http::header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.contains("application/x-ndjson"));
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel::<String>();
    if streaming {
        ctx.lines = Some(tx.clone());
    }

    let invocation = crate::functions::Invocation {
            params,
            ip: crate::security::client_ip(Some(peer.ip()), &headers),
            path: rest,
            // The folder of the app the call came from (a mounted one has its own .env files).
            app_root: ctx.public_dir.clone(),
            http: Some(ctx.clone()),
            // What the request said, by lower-case name; never its credentials.
            headers: Some(Value::Object(
                headers
                    .iter()
                    .filter(|(k, _)| !matches!(k.as_str(), "authorization" | "cookie" | "proxy-authorization"))
                    .filter_map(|(k, v)| v.to_str().ok().map(|v| (k.as_str().to_string(), json!(v))))
                    .collect(),
            )),
            name,
            method: method.to_string(),
            query: serde_json::to_value(query).unwrap_or(Value::Null),
            body: body.unwrap_or(Value::Null),
            auth: ctx.auth.clone(),
            project: ctx.project.clone(),
            mail: crate::functions::Mailing::of(
                &ctx.sys,
                ctx.app.as_ref().and_then(|a| a.host.clone()),
            ),
        };
    if streaming {
        let db = ctx.db.clone();
        tokio::spawn(async move {
            let last = match crate::functions::invoke(db, source, invocation).await {
                Ok(o) if o.status < 400 => o.body,
                Ok(o) => json!({ "type": "error", "status": o.status, "message": o.body["message"].as_str().or(o.body.as_str()).unwrap_or("failed") }),
                Err(e) => json!({ "type": "error", "status": e.status().as_u16(), "message": e.to_string() }),
            };
            let _ = tx.send(format!("{last}\n"));
        });
        use futures::StreamExt;
        let lines = tokio_stream::wrappers::UnboundedReceiverStream::new(rx)
            .map(|line| Ok::<_, std::convert::Infallible>(axum::body::Bytes::from(line)));
        return Ok(Response::builder()
            .header(axum::http::header::CONTENT_TYPE, "application/x-ndjson")
            // Not held back by a proxy until it has a buffer's worth.
            .header("X-Accel-Buffering", "no")
            .header(axum::http::header::CACHE_CONTROL, "no-cache")
            .body(axum::body::Body::from_stream(lines))
            .expect("a stream response"));
    }
    drop(tx);
    let outcome = crate::functions::invoke(ctx.db.clone(), source, invocation).await?;

    let status = StatusCode::from_u16(outcome.status).unwrap_or(StatusCode::OK);
    // `Sluurp.XML.respond(text)`: the answer is XML.
    let mut response = if let Some(key) = outcome.body.get("$blob").and_then(Value::as_str) {
        // `ctx.blobs.answer(key)`: the file itself, as its type, never sniffed into something else.
        let (kind, bytes) = ctx.db.blob(&namespace, key).await?.ok_or_else(|| Error::NotFound("no such file".into()))?;
        (status, [(axum::http::header::CONTENT_TYPE, kind), (axum::http::header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string())], bytes).into_response()
    } else if let Some(xml) = outcome.body.get("$xml").and_then(Value::as_str) {
        (status, [(axum::http::header::CONTENT_TYPE, "application/xml; charset=utf-8")], xml.to_string()).into_response()
    } else if status == StatusCode::NOT_MODIFIED || status == StatusCode::NO_CONTENT {
        status.into_response()
    } else if let (Some(text), true) = (outcome.body.as_str(), outcome.headers.iter().any(|(k, _)| k == "content-type")) {
        // A body of text with its own type (a feed, a page): as it is, not as JSON.
        (status, text.to_string()).into_response()
    } else {
        (status, Json(outcome.body)).into_response()
    };
    // The function's own headers, where they are headers a response may have.
    for (k, v) in &outcome.headers {
        if let (Ok(k), Ok(v)) = (axum::http::HeaderName::from_bytes(k.as_bytes()), axum::http::HeaderValue::from_str(v))
            && !matches!(k.as_str(), "set-cookie" | "content-length" | "transfer-encoding")
        {
            response.headers_mut().insert(k, v);
        }
    }
    Ok(response)
}

/// `POST /api/events/{name}`: say an event from outside (see `events`) —
/// a script, a sensor, another program, `sluurp emit`. The body is decoded to
/// JSON by its Content-Type: JSON, MessagePack or CBOR, other bytes as
/// base64. `?app=` says it to one app only. A superuser's to send.
async fn send_event(
    ctx: Ctx,
    Path(name): Path<String>,
    Query(query): Query<std::collections::HashMap<String, String>>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Result<StatusCode> {
    ctx.require_superuser("sending an event")?;
    let kind = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/json");
    let data = if body.is_empty() {
        Value::Null
    } else {
        crate::events::decode(kind, &body)
    };
    crate::events::emit_to(
        crate::events::scope_of(&ctx.hub),
        &ctx.project,
        query.get("app").map(String::as_str),
        &name,
        data,
    )?;
    Ok(StatusCode::ACCEPTED)
}

/// A call to a `"use server"` function: which page it is written in, its
/// name, and its arguments.
#[derive(Deserialize)]
struct ServerCall {
    path: String,
    name: String,
    /// A JSON array, or — when `serial` — a sluurp/serial string of one.
    #[serde(default)]
    args: Value,
    #[serde(default)]
    serial: bool,
}

/// Run a `"use server"` function (see `rpc`): found in its page as written,
/// run alone in the functions sandbox, as the caller, under its own rule.
/// Run the `"use server"` function `name` of the app file `path` with plain
/// JSON arguments, as the caller: what a form action does (see
/// `routes::act`). Its answer, or why it failed.
pub async fn run_server_function(ctx: &Ctx, path: &str, name: &str, args: Value) -> Result<Value> {
    let missing = || Error::NotFound(format!("server function {name:?}"));
    let path = crate::rpc::checked_path(path).ok_or_else(missing)?;
    let source = app_file(ctx, &path).await.ok_or_else(missing)?;
    let found = crate::rpc::find(&source).into_iter().find(|f| f.name == name).ok_or_else(missing)?;
    run_server_function_found(ctx, &found, args).await
}

/// A server function already found (a `"use server"` one, or a section's tool), run as the caller.
pub async fn run_server_function_found(ctx: &Ctx, found: &crate::rpc::Found, args: Value) -> Result<Value> {
    let name = &found.name;
    // Compiled by the host as written, TSX: a server function is written among client components.
    let module = crate::server_link::named("rpc.tsx", crate::rpc::module(found));
    let outcome = crate::functions::invoke(
        ctx.db.clone(),
        module,
        crate::functions::Invocation {
            params: None,
            path: None,
            ip: None,
            app_root: None,
            http: None,
            headers: None,
            name: name.to_string(),
            method: "POST".into(),
            query: Value::Null,
            body: json!({ "args": args }),
            auth: ctx.auth.clone(),
            project: ctx.project.clone(),
            mail: crate::functions::Mailing::of(&ctx.sys, ctx.app.as_ref().and_then(|a| a.host.clone())),
        },
    )
    .await?;
    if outcome.status >= 400 {
        let said = outcome.body["message"].as_str().or(outcome.body["error"].as_str()).map(str::to_string).unwrap_or_else(|| outcome.body.to_string());
        return Err(Error::bad(said));
    }
    Ok(outcome.body)
}

/// `POST /api/rpc/<file>/<name>`: one server function by its address, its arguments by their names (or a
/// JSON array): as the API's description lists each (see `openapi`).
async fn call_server_function_by_name(ctx: Ctx, axum::extract::Path(call): axum::extract::Path<String>, body: Option<Json<Value>>) -> Result<Response> {
    let missing = || Error::NotFound(format!("server function {call:?}"));
    let (path, name) = call.rsplit_once('/').ok_or_else(missing)?;
    let path = crate::rpc::checked_path(path).ok_or_else(missing)?;
    let source = app_file(&ctx, &path).await.ok_or_else(missing)?;
    let found = crate::rpc::find(&source).into_iter().find(|f| f.name == name).ok_or_else(missing)?;
    let args = crate::rpc::arguments(&found, body.map(|Json(b)| b).unwrap_or(Value::Null));
    call_server_function(ctx, Json(ServerCall { path, name: name.to_string(), args, serial: false })).await
}

async fn call_server_function(ctx: Ctx, Json(call): Json<ServerCall>) -> Result<Response> {
    let missing = || Error::NotFound(format!("server function {:?}", call.name));
    let path = crate::rpc::checked_path(&call.path).ok_or_else(missing)?;
    let source = app_file(&ctx, &path).await.ok_or_else(missing)?;
    let found = crate::rpc::find(&source)
        .into_iter()
        .find(|f| f.name == call.name)
        .ok_or_else(missing)?;
    let module = crate::server_link::named(&path, crate::rpc::module(&found));

    let outcome = crate::functions::invoke(
        ctx.db.clone(),
        module,
        crate::functions::Invocation {
            params: None,
            path: None,
            ip: None,
            app_root: None,
            http: None,
            headers: None,
            name: call.name.clone(),
            method: "POST".into(),
            query: Value::Null,
            body: json!({ "args": call.args, "serial": call.serial }),
            auth: ctx.auth.clone(),
            project: ctx.project.clone(),
            mail: crate::functions::Mailing::of(
                &ctx.sys,
                ctx.app.as_ref().and_then(|a| a.host.clone()),
            ),
        },
    )
    .await?;

    Ok((
        StatusCode::from_u16(outcome.status).unwrap_or(StatusCode::OK),
        Json(outcome.body),
    )
        .into_response())
}

// ------------------------------------------------------------ live views

/// Read a view's source out of the app's bundle.
/// Read an app file from the directory being served, if there is one.
///
/// The path is built from a name that has already been checked, so it cannot
/// climb out of the directory; it is joined rather than formatted for the
/// same reason.
/// One segment of a path asked for from outside, safe to join onto a
/// directory: a plain name. Not empty, `.` or `..`; and nothing a platform
/// reads as more than a name — a backslash is a separator on Windows, and a
/// drive (`C:`) makes a joined path absolute, leaving the directory behind.
pub fn plain_segment(part: &str) -> bool {
    if part.is_empty() || part == "." || part == ".." || part.contains(['\\', ':', '\0']) {
        return false;
    }
    // Windows' devices, which a name opens wherever it is asked for, with
    // an extension or without: `NUL`, `con.txt`, `COM1`. As Go's
    // `filepath.IsLocal` refuses them, and Caddy with it.
    let stem = part
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_ascii_uppercase();
    let device = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || ((stem.starts_with("COM") || stem.starts_with("LPT"))
        && stem.len() == 4
        && stem.as_bytes()[3].is_ascii_digit()
        && stem.as_bytes()[3] != b'0');
    !device
}

#[cfg(test)]
mod plain_segments {
    use super::plain_segment;

    #[test]
    fn a_name_is_plain_and_a_way_out_is_not() {
        for ok in [
            "index.html",
            "a.b.c",
            "sluurp-deps.json",
            "COM0",
            "console.log",
            "nullable.ts",
        ] {
            assert!(plain_segment(ok), "{ok}");
        }
        for bad in [
            "",
            ".",
            "..",
            "..\\..\\secret",
            "C:",
            "C:\\Windows",
            "a\0b",
            "NUL",
            "nul.txt",
            "Con",
            "COM1",
            "lpt9.log",
            "CONIN$",
        ] {
            assert!(!plain_segment(bad), "{bad:?}");
        }
    }
}

fn from_public_dir(ctx: &Ctx, path: &str) -> Option<String> {
    let dir = ctx.public_dir.as_ref()?;
    let mut full = dir.clone();
    for part in path.split('/') {
        if !plain_segment(part) {
            return None;
        }
        full.push(part);
    }
    crate::vfs::read_to_string(&full).ok()
}

async fn view_source(ctx: &Ctx, name: &str) -> Result<(String, String)> {
    let path = crate::live::bundle_path(name)?;
    app_source_from(ctx, &path)
        .await
        .ok_or_else(|| Error::NotFound(format!("view {name:?}")))
}

/// A file out of the running app, whichever way the app is being served.
///
/// The directory being served comes first, when one is, because `--public`
/// is somebody saying *serve this*. It used to come second, behind whatever
/// bundle an app claiming the hostname had published — which meant an app
/// registered on `localhost` silently outranked the files being edited, and
/// every change appeared to do nothing at all.
///
/// A `.js` path that is not there is looked for again as `.ts`, and
/// TypeScript comes back with its types erased, so every caller receives
/// JavaScript whichever the app was written in.
pub async fn app_source_from(ctx: &Ctx, path: &str) -> Option<(String, String)> {
    let candidates = server_candidates(path);
    // An empty channel means "from a directory".
    for candidate in &candidates {
        if let Some(source) = from_dir(ctx, candidate).await {
            // Where it came from, for a live session to read it again: the
            // directory at `/`, or a mount by name.
            let whence = ctx
                .mount
                .as_ref()
                .map(|m| format!("@{m}"))
                .unwrap_or_default();
            return Some((whence, source));
        }
    }

    let app = ctx.app.as_ref()?;
    let control = ctx.projects.control().await.ok()?;
    for candidate in &candidates {
        if let Some(source) =
            from_channel(ctx.db.as_ref(), control.as_ref(), &app.channel, candidate).await
        {
            return Some((app.channel.clone(), source));
        }
    }
    None
}

/// The path asked for, then its TypeScript twin.
fn server_candidates(path: &str) -> Vec<String> {
    std::iter::once(path.to_string())
        .chain(crate::transpile::ts_twin(path))
        .collect()
}

/// A JSON file a server module imports, as it should see it: the app's
/// `i18n.json` with the published translations over it, anything else as
/// written.
async fn linked_json(db: &dyn Storage, path: &str, text: String) -> String {
    if path != crate::i18n::FILE {
        return text;
    }
    match crate::i18n::served(db, "", Some(&text), None).await {
        Ok(table) => table.to_string(),
        Err(_) => text,
    }
}

/// A server file out of a published channel, as JavaScript, its JSON and
/// module imports linked from the same channel (see `server_link`).
async fn from_channel(
    db: &dyn Storage,
    control: &dyn Storage,
    channel: &str,
    path: &str,
) -> Option<String> {
    async fn read(control: &dyn Storage, channel: &str, path: &str) -> Option<String> {
        let bytes = crate::bundles::resolve_exact(control, channel, path)
            .await
            .ok()??;
        String::from_utf8(bytes).ok()
    }
    let raw = read(control, channel, path).await?;
    let reader = move |p: String| -> futures::future::BoxFuture<'_, Option<String>> {
        Box::pin(async move {
            let text = read(control, channel, &p).await?;
            Some(if p.ends_with(".json") {
                linked_json(db, &p, text).await
            } else {
                text
            })
        })
    };
    Some(crate::server_link::link(path, raw, &reader).await)
}

/// A server file out of the directory being served, as JavaScript, its
/// JSON and module imports linked from the same directory.
async fn from_dir(ctx: &Ctx, path: &str) -> Option<String> {
    let raw = from_public_dir(ctx, path)?;
    let reader = move |p: String| -> futures::future::BoxFuture<'_, Option<String>> {
        Box::pin(async move {
            let text = from_public_dir(ctx, &p)?;
            Some(if p.ends_with(".json") {
                linked_json(ctx.db.as_ref(), &p, text).await
            } else {
                text
            })
        })
    };
    Some(crate::server_link::link(path, raw, &reader).await)
}

/// A file of the running app as written: no TypeScript erased, nothing
/// linked. From the directory being served, else from the app's channel.
pub async fn app_file(ctx: &Ctx, path: &str) -> Option<String> {
    if let Some(text) = from_public_dir(ctx, path) {
        return Some(text);
    }
    let app = ctx.app.as_ref()?;
    let control = ctx.projects.control().await.ok()?;
    let bytes = crate::bundles::resolve_exact(control.as_ref(), &app.channel, path)
        .await
        .ok()??;
    String::from_utf8(bytes).ok()
}

/// The same, when only the contents are wanted.
pub async fn app_source(ctx: &Ctx, path: &str) -> Option<String> {
    app_source_from(ctx, path).await.map(|(_, source)| source)
}

/// Render a view for the first time and open a session for it.
/// Re-render every live session following a collection.
///
/// This is what makes a live view live to *other people's* changes rather
/// than only its own: a second tab, a colleague, a script writing through the
/// API all land here.
///
/// Each session is refreshed as the person watching it, so a view shows one
/// reader exactly what the rules let them see — refreshing them all as the
/// writer would leak rows between viewers, which is the obvious way to get
/// this wrong.
async fn refresh_watchers(ctx: &Ctx, state: &AppState, collection: &str) {
    refresh_watchers_of(ctx, state, &[collection.to_string()]);
}

/// Refreshes every session following any of these collections, each once, after the
/// request has been answered: a write never waits on the views that show it.
fn refresh_watchers_of(ctx: &Ctx, state: &AppState, collections: &[String]) {
    let mut ids: Vec<String> = Vec::new();
    for collection in collections {
        for id in state.live.watching(&ctx.project, collection) {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
    }
    if ids.is_empty() {
        return;
    }
    tokio::spawn(refresh_sessions(ctx.clone(), state.clone(), ids));
}

async fn refresh_sessions(ctx: Ctx, state: AppState, ids: Vec<String>) {
    let ctx = &ctx;
    for id in ids {
        // Taken in turn with the session's own events, or a refresh that
        // started before an event could store its older state over the
        // event's newer one.
        let Some(turn) = state.live.turn(&id) else {
            continue;
        };
        let _turn = turn.lock().await;
        let Some((name, channel, project, auth, before, last)) = state.live.snapshot(&id) else {
            continue;
        };

        // The source is read per session because two sessions may be on
        // different channels — a staging tab and a production one.
        let control = match ctx.projects.control().await {
            Ok(control) => control,
            Err(_) => continue,
        };
        let Ok(path) = crate::live::bundle_path(&name) else {
            continue;
        };
        let candidates = server_candidates(&path);
        let source = if channel.is_empty() || channel.starts_with('@') {
            // Served from a directory rather than a bundle, which is what
            // development looks like — the one at `/`, or a mounted one,
            // whichever the session's view came from.
            let mut scoped = ctx.clone();
            scoped.mount = channel.strip_prefix('@').map(str::to_string);
            scoped.public_dir = match &scoped.mount {
                Some(name) => state
                    .mounts
                    .iter()
                    .find(|m| &m.name == name)
                    .map(|m| m.dir.clone()),
                None => state.public_dir.clone(),
            };
            let mut found = None;
            for candidate in &candidates {
                found = from_dir(&scoped, candidate).await;
                if found.is_some() {
                    break;
                }
            }
            match found {
                Some(source) => source,
                None => continue,
            }
        } else {
            let mut found = None;
            for candidate in &candidates {
                found = from_channel(ctx.db.as_ref(), control.as_ref(), &channel, candidate).await;
                if found.is_some() {
                    break;
                }
            }
            match found {
                Some(source) => source,
                None => continue,
            }
        };

        let db = match ctx.projects.get(&project).await {
            Ok(db) => db,
            Err(_) => continue,
        };

        let refreshed = crate::functions::call_view(
            db.clone(),
            source.clone(),
            crate::functions::ViewCall {
            app_root: ctx.public_dir.clone(),
                name: name.clone(),
                step: crate::functions::Step::Refresh,
                state: before.clone(),
                event: String::new(),
                payload: Value::Null,
                auth: auth.clone(),
                project: project.clone(),
                enforce_rule: false,
                request: None,
            },
        )
        .await;
        let Ok(refreshed) = refreshed else {
            // A view that fails to refresh keeps what it had. The alternative
            // is blanking a page because a write elsewhere upset it.
            continue;
        };

        let rendered = crate::functions::call_view(
            db,
            source,
            crate::functions::ViewCall {
            app_root: ctx.public_dir.clone(),
                name: name.clone(),
                step: crate::functions::Step::Render,
                state: refreshed.clone(),
                event: String::new(),
                payload: Value::Null,
                auth,
                project,
                enforce_rule: false,
                request: None,
            },
        )
        .await
        .and_then(|v| crate::live::rendered_from(&v));
        let Ok(rendered) = rendered else {
            continue;
        };

        // Nothing changed for this reader is the common case — a write to a
        // row they cannot see, or to a field this view does not show — and it
        // costs them nothing on the wire.
        let patch = rendered.diff(&last);
        state.live.commit(&id, refreshed, rendered, patch);
    }
}

async fn mount_view(
    State(state): State<AppState>,
    ctx: Ctx,
    Path(name): Path<String>,
    body: axum::body::Bytes,
) -> Result<Response> {
    let (channel, source) = view_source(&ctx, &name).await?;

    // `{ "params": … }`: what the page wants the view to open on — which
    // class, which day. Optional, and as untrusted as an event's payload: the
    // view decides what to do with it, and the rule has already decided who
    // may ask.
    let params = if body.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice::<Value>(&body)
            .map_err(|e| Error::bad(format!("the mount body is not JSON: {e}")))?
            .get("params")
            .cloned()
            .unwrap_or(Value::Null)
    };

    // The rule is checked here and only here: a session that exists has
    // already been admitted, and re-checking per event would let a rule that
    // depends on nothing changing quietly cost a query per keystroke.
    let mounted = crate::functions::call_view(
        ctx.db.clone(),
        source.clone(),
        crate::functions::ViewCall {
            app_root: ctx.public_dir.clone(),
            name: name.clone(),
            step: crate::functions::Step::Mount,
            state: Value::Object(Default::default()),
            event: String::new(),
            payload: params,
            auth: ctx.auth.clone(),
            project: ctx.project.clone(),
            enforce_rule: true,
            request: None,
        },
    )
    .await?;

    let rendered = render_view(&ctx, &name, &source, &mounted).await?;

    // Which collections this view follows. Read once, at mount, because it is
    // a declaration and cannot change while a session is open.
    let watch: Vec<String> = crate::functions::call_view(
        ctx.db.clone(),
        source.clone(),
        crate::functions::ViewCall {
            app_root: ctx.public_dir.clone(),
            name: name.clone(),
            step: crate::functions::Step::Watch,
            state: Value::Array(vec![]),
            event: String::new(),
            payload: Value::Null,
            auth: ctx.auth.clone(),
            project: ctx.project.clone(),
            enforce_rule: false,
            request: None,
        },
    )
    .await
    .ok()
    .and_then(|v| serde_json::from_value(v).ok())
    .unwrap_or_default();

    // The id says which node holds the session, so a request that lands
    // elsewhere can be forwarded without a lookup.
    let id = state.node.session_id(&state.sys.ids.new_id());
    let (patches, inbox) = tokio::sync::mpsc::unbounded_channel();
    state.live.insert(crate::live::Session {
        id: id.clone(),
        view: name.clone(),
        channel,
        project: ctx.project.clone(),
        auth: ctx.auth.clone(),
        watch,
        state: mounted,
        last: rendered.clone(),
        touched: std::time::Instant::now(),
        patches,
        turn: Default::default(),
        inbox: Some(inbox),
    });

    // A load balancer configured for cookie affinity will now keep this tab
    // on this node, and none of the forwarding below will ever run.
    let cookie = format!(
        "{}={}; Path=/; SameSite=Lax",
        crate::cluster::COOKIE,
        state.node.id
    );
    Ok((
        [(axum::http::header::SET_COOKIE, cookie)],
        Json(crate::live::mount_payload(&id, &rendered)),
    )
        .into_response())
}

async fn render_view(
    ctx: &Ctx,
    name: &str,
    source: &str,
    state: &Value,
) -> Result<crate::live::Rendered> {
    let value = crate::functions::call_view(
        ctx.db.clone(),
        source.to_string(),
        crate::functions::ViewCall {
            app_root: ctx.public_dir.clone(),
            name: name.to_string(),
            step: crate::functions::Step::Render,
            state: state.clone(),
            event: String::new(),
            payload: Value::Null,
            auth: ctx.auth.clone(),
            project: ctx.project.clone(),
            enforce_rule: false,
            request: None,
        },
    )
    .await?;
    crate::live::rendered_from(&value)
}

#[derive(Debug, Deserialize, Serialize)]
pub struct ViewEvent {
    pub session: String,
    pub event: String,
    #[serde(default)]
    pub payload: Value,
}

/// Fold an event into a session's state and push whatever changed.
/// Where to send a request whose session belongs elsewhere.
///
/// `Ok(None)` means it is ours and should be handled here.
async fn forward_target(state: &AppState, ctx: &Ctx, session: &str) -> Result<Option<String>> {
    if state.node.owns(session) {
        return Ok(None);
    }
    let Some(node) = crate::cluster::owner_of(session) else {
        return Ok(None);
    };

    let control = ctx.projects.control().await?;
    let now = ctx.sys.clock.now();
    match crate::cluster::address_of(control.as_ref(), node, &now).await? {
        Some(address) => Ok(Some(address)),
        // The owner is gone or never advertised an address. Saying so lets
        // the page start again rather than wait on a node that will not
        // answer.
        None => Err(crate::cluster::unreachable(node)),
    }
}

/// Pass an event to the node that holds its session.
async fn forward_event(
    address: &str,
    name: &str,
    body: &ViewEvent,
    headers: &axum::http::HeaderMap,
) -> Result<Json<Value>> {
    let http = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()
        .map_err(|e| Error::Other(anyhow::anyhow!("building the HTTP client: {e}")))?;

    let mut request = http
        .post(format!("{address}/api/live/{name}/event"))
        .json(body);
    // The caller's own credentials travel with it: the other node checks that
    // the session belongs to them exactly as this one would have.
    if let Some(auth) = headers.get(axum::http::header::AUTHORIZATION) {
        request = request.header(axum::http::header::AUTHORIZATION, auth);
    }

    let response = request
        .send()
        .await
        .map_err(|_| Error::NotFound("the node holding this session did not answer".into()))?;
    let status = response.status();
    let body: Value = response.json().await.unwrap_or(Value::Null);

    if !status.is_success() {
        let message = body
            .get("message")
            .and_then(|v| v.as_str())
            .unwrap_or("the node holding this session refused the event");
        return Err(Error::bad(message.to_string()));
    }
    Ok(Json(body))
}

async fn view_event(
    State(state): State<AppState>,
    ctx: Ctx,
    Path(name): Path<String>,
    headers: axum::http::HeaderMap,
    Json(body): Json<ViewEvent>,
) -> Result<Json<Value>> {
    // Behind a load balancer this may be the wrong node. Passing it on is
    // cheaper than refusing it, and does not depend on the balancer having
    // been configured for affinity.
    if let Some(address) = forward_target(&state, &ctx, &body.session).await? {
        return forward_event(&address, &name, &body, &headers).await;
    }

    // One event at a time per session, from snapshot to commit. See
    // `Session::turn`.
    let Some(turn) = state.live.turn(&body.session) else {
        return Err(Error::NotFound("this session has expired".into()));
    };
    let held = turn.lock().await;
    let Some((view, _channel, _project, auth, current, last)) = state.live.snapshot(&body.session)
    else {
        return Err(Error::NotFound("this session has expired".into()));
    };
    if view != name {
        return Err(Error::bad("that session belongs to a different view"));
    }
    // The session remembers who mounted it, so an event cannot be replayed by
    // someone else who happens to know the id.
    if auth.id != ctx.auth.id || auth.superuser != ctx.auth.superuser {
        return Err(Error::Unauthorized(
            "this session belongs to someone else".into(),
        ));
    }

    let (_, source) = view_source(&ctx, &name).await?;

    let next = crate::functions::call_view(
        ctx.db.clone(),
        source.clone(),
        crate::functions::ViewCall {
            app_root: ctx.public_dir.clone(),
            name: name.clone(),
            step: crate::functions::Step::Handle,
            state: current,
            event: body.event,
            payload: body.payload,
            auth: ctx.auth.clone(),
            project: ctx.project.clone(),
            enforce_rule: false,
            request: None,
        },
    )
    .await?;

    let rendered = render_view(&ctx, &name, &source, &next).await?;
    let patch = rendered.diff(&last);
    let changed = patch.is_some();
    state.live.commit(&body.session, next, rendered, patch);
    // Released before the watchers are refreshed: this session is one of
    // them, and would otherwise wait on itself.
    drop(held);

    // A view writes through its own bridge, not through the REST handlers, so
    // nothing else has heard about it. Every other session following the same
    // collections is told here — which is what makes one tab's mark appear in
    // another's.
    //
    // The session that just handled the event is refreshed too and re-renders
    // to the same thing, so it sends no patch. Excluding it would be an
    // optimisation with a bug in it: an event that writes to a collection the
    // view reads *differently* would then be missed by the tab that caused it.
    refresh_watchers_of(&ctx, &state, &state.live.watch_list(&body.session));

    Ok(Json(json!({ "ok": true, "changed": changed })))
}

/// The stream a mounted view listens on.
async fn view_events(
    State(state): State<AppState>,
    ctx: Ctx,
    Path(name): Path<String>,
    Query(query): Query<std::collections::HashMap<String, String>>,
) -> Result<Response> {
    let session = query
        .get("session")
        .cloned()
        .ok_or_else(|| Error::bad("session is required"))?;

    // The stream has to be held open by the node that owns the session,
    // because that is where the patches are produced. When it lands
    // elsewhere, this node relays it rather than refusing: a redirect would
    // send the browser to an address that may only exist inside the network.
    if let Some(address) = forward_target(&state, &ctx, &session).await? {
        return relay_events(&address, &name, &query).await;
    }

    let receiver = state
        .live
        .take_receiver(&session)
        .ok_or_else(|| Error::NotFound("this session has expired".into()))?;

    let sessions = state.live.clone();
    let stream = async_stream::stream! {
        // Dropping the session when the stream ends is what stops an
        // abandoned tab holding state until the sweeper notices.
        let _guard = crate::live::Attached { id: session.clone(), sessions: sessions.clone() };
        let mut receiver = receiver;

        yield Ok::<SseEvent, std::convert::Infallible>(
            SseEvent::default().event("attached").data(session.clone())
        );

        while let Some(patch) = receiver.recv().await {
            let payload = serde_json::to_string(&patch).unwrap_or_else(|_| "{}".into());
            yield Ok(SseEvent::default().event("patch").data(payload));
        }
    };

    Ok(Sse::new(stream)
        .keep_alive(KeepAlive::default())
        .into_response())
}

/// Pass a patch stream through from the node that owns the session.
///
/// The bytes are relayed untouched: this node is a pipe, not a participant.
/// Closing this end closes the upstream one, so an abandoned tab still frees
/// its session on the node that holds it.
async fn relay_events(
    address: &str,
    name: &str,
    query: &std::collections::HashMap<String, String>,
) -> Result<Response> {
    let mut url = format!("{address}/api/live/{name}/events");
    let mut first = true;
    for (key, value) in query {
        url.push(if first { '?' } else { '&' });
        url.push_str(&format!(
            "{}={}",
            crate::oauth::encode(key),
            crate::oauth::encode(value)
        ));
        first = false;
    }

    let http = reqwest::Client::builder()
        // No timeout: a patch stream is meant to stay open.
        .build()
        .map_err(|e| Error::Other(anyhow::anyhow!("building the HTTP client: {e}")))?;

    let upstream = http
        .get(url)
        .send()
        .await
        .map_err(|_| Error::NotFound("the node holding this session did not answer".into()))?;

    if !upstream.status().is_success() {
        return Err(Error::NotFound("this session has expired".into()));
    }

    let body = Body::from_stream(upstream.bytes_stream());
    Ok(Response::builder()
        .header(axum::http::header::CONTENT_TYPE, "text/event-stream")
        .header(axum::http::header::CACHE_CONTROL, "no-cache")
        .body(body)
        .expect("relayed stream response is well formed"))
}

// ----------------------------------------------------------------- admin

/// `GET /api/admin/watches`: what the server's measures are watched for, and where an alert is mailed (see `watch`).
async fn get_watches(State(state): State<AppState>, ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("reading the watches")?;
    let control = state.projects.control().await?;
    let w: crate::watch::Watches = control.setting(crate::watch::SETTING).await?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    Ok(Json(serde_json::to_value(w).unwrap_or_default()))
}

async fn put_watches(State(state): State<AppState>, ctx: Ctx, Json(body): Json<crate::watch::Watches>) -> Result<Json<Value>> {
    ctx.require_superuser("changing the watches")?;
    let control = state.projects.control().await?;
    control.put_setting(crate::watch::SETTING, &serde_json::to_string(&body).unwrap_or_default()).await?;
    Ok(Json(serde_json::to_value(body).unwrap_or_default()))
}

/// `GET /api/admin/live?since=<unix second>`: the seconds after it, for the dashboard's live charts, and the
/// second it is now on the server (seconds with no requests are not listed: the chart draws them as none).
async fn live_stats(State(state): State<AppState>, ctx: Ctx, Query(q): Query<std::collections::HashMap<String, String>>) -> Result<Json<Value>> {
    ctx.require_superuser("reading server statistics")?;
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let since = q.get("since").and_then(|s| s.parse::<i64>().ok()).unwrap_or(now - 600);
    let seconds: Vec<Value> = state
        .metrics
        .seconds_since(since)
        .iter()
        .map(|b| json!({ "second": b.minute, "requests": b.requests, "errors": b.errors, "avgMs": (b.average_ms() * 10.0).round() / 10.0, "maxMs": b.latency_ms_max }))
        .collect();
    // Asked with `minutes=<unix minute>`: the minutes after it too, the kept ones and those in memory (the
    // current minute's live), for the hours before the seconds reach.
    let minutes: Vec<Value> = match q.get("minutes").and_then(|m| m.parse::<i64>().ok()) {
        None => Vec::new(),
        Some(since_m) => {
            let control = state.projects.control().await?;
            let mut by_minute: std::collections::BTreeMap<i64, crate::metrics::Bucket> = control
                .metrics_since(since_m)
                .await
                .unwrap_or_default()
                .into_iter()
                .filter(|b| b.minute > since_m)
                .map(|b| (b.minute, b))
                .collect();
            for b in state.metrics.buckets().into_iter().filter(|b| b.minute > since_m) {
                by_minute.insert(b.minute, b);
            }
            by_minute
                .values()
                .map(|b| json!({ "minute": b.minute, "requests": b.requests, "errors": b.errors, "avgMs": (b.average_ms() * 10.0).round() / 10.0, "maxMs": b.latency_ms_max }))
                .collect()
        }
    };
    Ok(Json(json!({ "now": now, "seconds": seconds, "minutes": minutes })))
}

/// Everything the dashboard plots, in one request.
async fn stats(State(state): State<AppState>, ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("reading server statistics")?;
    let control = state.projects.control().await?;

    // In-memory buckets are authoritative for the current minute; persisted
    // ones carry the history across restarts. Merging by minute means the
    // overlap resolves to the live value rather than appearing twice.
    let since = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64 / 60)
        .unwrap_or(0)
        - 180;
    let mut by_minute: std::collections::BTreeMap<i64, crate::metrics::Bucket> = control
        .metrics_since(since)
        .await
        .unwrap_or_default()
        .into_iter()
        .map(|b| (b.minute, b))
        .collect();
    for bucket in state.metrics.buckets() {
        by_minute.insert(bucket.minute, bucket);
    }
    let series: Vec<Value> = by_minute
        .values()
        .map(|b| {
            json!({
                "minute": b.minute,
                "requests": b.requests,
                "errors": b.errors,
                "avgMs": (b.average_ms() * 10.0).round() / 10.0,
                "maxMs": b.latency_ms_max,
            })
        })
        .collect();

    let mut projects = Vec::new();
    for name in state.projects.list().await {
        if let Ok(db) = state.projects.get(&name).await {
            let stats = db.project_stats().await.unwrap_or_default();
            projects.push(json!({
                "name": name,
                "collections": stats.collections,
                "records": stats.records,
                "databaseBytes": stats.database_bytes,
                "storeOps": db.store_ops(),
                "uploadBytes": directory_size(&state.projects.files_dir(&name)),
                // From the ledger rather than the directory: this is the
                // number the budget is checked against, and showing a
                // different one beside it would be a puzzle.
                "storedBytes": db.files_total().await.unwrap_or(0),
                "storageQuota": db.storage_quota().await.unwrap_or(None),
            }));
        }
    }

    Ok(Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        "uptimeSeconds": state.metrics.uptime().as_secs(),
        "requests": state.metrics.totals(),
        "routes": state.metrics.routes()
            .into_iter()
            .take(12)
            .map(|(route, count)| json!({ "route": route, "count": count }))
            .collect::<Vec<_>>(),
        "realtime": { "subscribers": state.hub.subscriber_count() },
        "projects": projects,
        "series": series,
        "channels": control.channels().await?,
        "bundles": control.bundle_list().await?,
        "deployments": control.deployments(None, 20).await?,
        "apps": control.app_sources().await?,
        "schemaVersion": crate::storage::migrations::latest_version(),
    })))
}

/// Bytes held under a directory, for the storage figures.
fn directory_size(dir: &std::path::Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(t) if t.is_dir() => directory_size(&entry.path()),
            Ok(_) => entry.metadata().map(|m| m.len()).unwrap_or(0),
            Err(_) => 0,
        })
        .sum()
}

async fn rollback_channel(ctx: Ctx, Path(channel): Path<String>) -> Result<Json<Value>> {
    ctx.require_superuser("rolling a channel back")?;
    let control = ctx.projects.control().await?;
    let deployment =
        crate::bundles::rollback(control.as_ref(), &channel, ctx.sys.clock.now()).await?;
    Ok(Json(
        serde_json::to_value(deployment).unwrap_or(Value::Null),
    ))
}

async fn deploy_channel(
    ctx: Ctx,
    Path((channel, bundle)): Path<(String, String)>,
) -> Result<Json<Value>> {
    ctx.require_superuser("deploying to a channel")?;
    let control = ctx.projects.control().await?;
    let deployment = crate::bundles::deploy(
        control.as_ref(),
        &channel,
        &bundle,
        "deploy from admin",
        ctx.sys.clock.now(),
    )
    .await?;
    Ok(Json(
        serde_json::to_value(deployment).unwrap_or(Value::Null),
    ))
}

// ------------------------------------------------------------------ apps

async fn list_apps(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("listing connected repositories")?;
    let control = ctx.projects.control().await?;
    // Two different things under one name, because they are two views of the
    // same app: `items` is where its code comes from, `registered` is what it
    // is bound to and how it behaves. An app deployed by hand has the second
    // without the first.
    Ok(Json(json!({
        "items": control.app_sources().await?,
        "registered": control.apps().await?,
    })))
}

/// What an app's settings may be changed to.
///
/// Every field optional, and an omitted one is left alone: a dashboard that
/// edits one setting should not have to resend the rest and risk reverting a
/// change somebody else made in between.
#[derive(Debug, Deserialize)]
struct AppSettings {
    #[serde(default)]
    project: Option<String>,
    #[serde(default)]
    channel: Option<String>,
    /// An explicit `null` unbinds the hostname; omitting it keeps it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    host: Option<Option<String>>,
    #[serde(default)]
    signups: Option<String>,
}

async fn update_app(
    State(state): State<AppState>,
    ctx: Ctx,
    Path(name): Path<String>,
    Json(body): Json<AppSettings>,
) -> Result<Json<Value>> {
    ctx.require_superuser("changing an app's settings")?;
    let control = ctx.projects.control().await?;
    let mut app = control
        .app(&name)
        .await?
        .ok_or_else(|| Error::NotFound(format!("app {name:?}")))?;

    if let Some(project) = body.project {
        app.project = project;
    }
    if let Some(channel) = body.channel {
        app.channel = channel;
    }
    if let Some(host) = body.host {
        app.host = host.filter(|h| !h.trim().is_empty());
    }
    if let Some(signups) = body.signups {
        app.signups = crate::invites::Signups::parse(&signups);
    }

    control.put_app(app.clone()).await?;
    // The host map decides which project a request can reach, so a stale one
    // is not merely out of date.
    state.apps.invalidate();
    Ok(Json(json!(app)))
}

/// Apply an app's seeds. Superuser only, and refused on a channel whose name
/// suggests production unless asked twice.
async fn seed_app(
    State(state): State<AppState>,
    ctx: Ctx,
    Path(name): Path<String>,
    Query(query): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<Value>> {
    ctx.require_superuser("seeding an app")?;
    let control = ctx.projects.control().await?;
    let app = control
        .app(&name)
        .await?
        .ok_or_else(|| Error::NotFound(format!("app {name:?}")))?;
    let db = state.projects.get(&app.project).await?;
    let force = query.get("force").is_some_and(|v| v == "true");

    let report = crate::seeds::run(db, control.clone(), &app.channel, &app.project, force).await?;
    Ok(Json(serde_json::to_value(report).unwrap_or(Value::Null)))
}

async fn sync_app(ctx: Ctx, Path(name): Path<String>) -> Result<Json<Value>> {
    ctx.require_superuser("publishing an app")?;
    let control = ctx.projects.control().await?;
    let report = crate::gitsync::sync(control.as_ref(), &name, ctx.sys.clock.now()).await?;
    Ok(Json(serde_json::to_value(report).unwrap_or(Value::Null)))
}

/// Endpoint a git host calls on push.
///
/// Authenticated by the app's own shared secret rather than a Sluurp token,
/// because the caller is GitHub or GitLab and has no account here. The body is
/// read raw so the signature covers exactly what was sent.
async fn git_webhook(
    State(state): State<AppState>,
    Path(name): Path<String>,
    headers: axum::http::HeaderMap,
    body: axum::body::Bytes,
) -> Result<Json<Value>> {
    let control = state.projects.control().await?;
    let source = control
        .app_source(&name)
        .await?
        .ok_or_else(|| Error::NotFound(format!("app {name:?}")))?;

    let Some(secret) = source.webhook_secret.clone() else {
        return Err(Error::Forbidden(format!(
            "{name} has no webhook secret configured"
        )));
    };

    let header = |key: &str| headers.get(key).and_then(|v| v.to_str().ok());
    if !crate::gitsync::webhook_is_authentic(
        &secret,
        &body,
        header("x-hub-signature-256"),
        header("x-gitlab-token"),
    ) {
        // Deliberately terse: a hook that cannot authenticate learns nothing
        // about whether the app exists or why it was refused.
        return Err(Error::Unauthorized("invalid webhook signature".into()));
    }

    let report = crate::gitsync::sync(control.as_ref(), &name, state.sys.clock.now()).await?;
    Ok(Json(serde_json::to_value(report).unwrap_or(Value::Null)))
}

// --------------------------------------------------------------- bundles

/// State for the routes that serve a bundle.
#[derive(Clone)]
pub struct ChannelState {
    pub projects: Arc<Projects>,
    pub apps: Arc<AppRegistry>,
    /// Channel to serve when no app claims the request's hostname. Empty in
    /// multi-app mode with no default.
    pub channel: String,
}

pub async fn serve_bundle_root(
    State(state): State<ChannelState>,
    headers: axum::http::HeaderMap,
) -> Result<Response> {
    bundle_response(&state, &headers, "index.html").await
}

pub async fn serve_bundle(
    State(state): State<ChannelState>,
    headers: axum::http::HeaderMap,
    Path(path): Path<String>,
) -> Result<Response> {
    bundle_response(&state, &headers, &path).await
}

async fn bundle_response(
    state: &ChannelState,
    headers: &axum::http::HeaderMap,
    path: &str,
) -> Result<Response> {
    // Server code is the server's: see `bundles::SERVER_ONLY`.
    if crate::bundles::is_server_only(path) {
        return Err(Error::NotFound(format!("{path} is not served")));
    }
    let control = state.projects.control().await?;

    // One process can serve many apps: the hostname picks which. Falling back
    // to the configured channel keeps single-app serving unchanged.
    let host = headers
        .get(axum::http::header::HOST)
        .and_then(|v| v.to_str().ok());
    let channel = match state.apps.resolve(control.as_ref(), host).await {
        Some(app) => app.channel,
        None if !state.channel.is_empty() => state.channel.clone(),
        None => {
            return Err(Error::NotFound(format!(
                "no app is configured for {:?}",
                host.unwrap_or("this host")
            )));
        }
    };

    let trimmed = path.trim_start_matches('/');

    // The app's translations, with the published table over the file.
    if trimmed == crate::i18n::FILE
        && let Some(bytes) =
            crate::bundles::resolve_exact(control.as_ref(), &channel, trimmed).await?
    {
        let project = state
            .apps
            .resolve(control.as_ref(), host)
            .await
            .map(|a| a.project)
            .unwrap_or_else(|| crate::projects::DEFAULT_PROJECT.to_string());
        let db = state.projects.get(&project).await?;
        let text = String::from_utf8(bytes).unwrap_or_default();
        let table = crate::i18n::served(db.as_ref(), "", Some(&text), None).await?;
        return Ok(Response::builder()
            .header(
                axum::http::header::CONTENT_TYPE,
                "application/json; charset=utf-8",
            )
            .header(axum::http::header::CACHE_CONTROL, "no-cache")
            .body(axum::body::Body::from(table.to_string()))
            .expect("bundle response is well formed"));
    }

    // The channel pointer is read per request, so a promotion or a rollback
    // is visible immediately and needs no restart.
    match crate::bundles::resolve(control.as_ref(), &channel, path).await? {
        Some((content_type, bytes)) => {
            let (content_type, bytes) =
                published_file(control.as_ref(), &channel, content_type, bytes).await;
            Ok(Response::builder()
                .header(axum::http::header::CONTENT_TYPE, content_type)
                .body(axum::body::Body::from(bytes))
                .expect("bundle response is well formed"))
        }
        None => Err(Error::NotFound(format!(
            "channel {channel:?} is not serving anything yet"
        ))),
    }
}

/// A published file as the browser should get it: what `--public` does to
/// a file on disk, done to one out of a bundle.
///
/// A page gets Sluurp's import map, as in development. Code is published built (`sluurp build`), and served as it
/// was published.
async fn published_file(
    control: &dyn Storage,
    channel: &str,
    content_type: String,
    bytes: Vec<u8>,
) -> (String, Vec<u8>) {
    if !content_type.starts_with("text/html") {
        return (content_type, bytes);
    }
    let Ok(html) = String::from_utf8(bytes) else {
        return (content_type, Vec::new());
    };
    if crate::dev::has_import_map(&html) {
        return (content_type, html.into_bytes());
    }
    let _ = (control, channel);
    let tag = crate::dev::import_map_tag_with(&Default::default());
    (content_type, crate::dev::at_head(&html, &tag).into_bytes())
}

// ------------------------------------------------------------- realtime

#[derive(Debug, Deserialize)]
pub struct SubscribeQuery {
    /// Comma-separated collection names; absent means every collection the
    /// caller can see.
    #[serde(default)]
    pub subscribe: Option<String>,
}

async fn realtime(
    ctx: Ctx,
    Query(query): Query<SubscribeQuery>,
) -> Sse<impl Stream<Item = std::result::Result<SseEvent, std::convert::Infallible>>> {
    let collections: Vec<String> = query
        .subscribe
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let (id, rx) = ctx
        .hub
        .subscribe(ctx.project.clone(), collections.clone(), ctx.auth.clone());
    let subscription = Subscription {
        id,
        hub: ctx.hub.clone(),
        rx,
    };

    let stream = async_stream::stream! {
        // Held for the life of the stream; dropping it unsubscribes.
        let mut subscription = subscription;

        yield Ok(SseEvent::default().event("connected").data(
            json!({ "subscribed": collections }).to_string(),
        ));

        while let Some(event) = subscription.rx.recv().await {
            let payload = serde_json::to_string(&event)
                .unwrap_or_else(|_| "{}".to_string());
            yield Ok(SseEvent::default().event("record").data(payload));
        }
    };

    Sse::new(stream).keep_alive(KeepAlive::default())
}

// ----------------------------------------------------------- mail settings

async fn read_mail_settings(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("reading mail settings")?;
    Ok(Json(ctx.db.mail_settings().await?.public()))
}

#[derive(Debug, Deserialize)]
struct MailPatch {
    #[serde(default)]
    host: Option<String>,
    #[serde(default)]
    port: Option<u16>,
    #[serde(default)]
    username: Option<String>,
    /// Omitted keeps whatever is stored, which is how a settings page saves
    /// a form it never showed the password in.
    #[serde(default)]
    password: Option<String>,
    #[serde(default)]
    from: Option<String>,
    #[serde(default, rename = "fromName")]
    from_name: Option<String>,
    #[serde(default, rename = "baseUrl")]
    base_url: Option<String>,
    #[serde(default)]
    tls: Option<bool>,
}

async fn write_mail_settings(ctx: Ctx, Json(body): Json<MailPatch>) -> Result<Json<Value>> {
    ctx.require_superuser("changing mail settings")?;
    let mut settings = ctx.db.mail_settings().await?;

    if let Some(v) = body.host {
        settings.host = v;
    }
    if let Some(v) = body.port {
        settings.port = v;
    }
    if let Some(v) = body.username {
        settings.username = v;
    }
    if let Some(v) = body.password {
        settings.password = v;
    }
    if let Some(v) = body.from {
        settings.from = v;
    }
    if let Some(v) = body.from_name {
        settings.from_name = v;
    }
    if let Some(v) = body.base_url {
        settings.base_url = v;
    }
    if let Some(v) = body.tls {
        settings.tls = v;
    }

    ctx.db.set_mail_settings(&settings).await?;
    Ok(Json(settings.public()))
}

/// Send one to yourself, to find out whether any of this works.
///
/// The only way to know a relay accepts what it has been told to accept is
/// to use it, and finding out from the first real notification means finding
/// out from somebody who did not get one.
async fn test_mail(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("sending a test message")?;
    let settings = ctx.db.mail_settings().await?;
    if !settings.usable() {
        return Err(Error::bad("no mail server is configured"));
    }
    let to = ctx
        .auth
        .email
        .clone()
        .ok_or_else(|| Error::bad("this account has no address to send to"))?;

    ctx.sys
        .mailer
        .send(
            &settings,
            &crate::mail::Letter {
                to: to.clone(),
                subject: "Sluurp test message".into(),
                body: "Mail is configured correctly.
"
                .into(),
                html: None,
            },
        )
        .await?;
    Ok(Json(json!({ "sent": to })))
}

// -------------------------------------------------------------- styles

/// The utility stylesheet for whatever this request is serving.
///
/// Generated from the same files the request would be served, so a class
/// written a second ago works on the next reload with nothing to run — which
/// is the entire point of doing this in the server.
async fn sheet_for(state: &AppState, ctx: &Ctx) -> std::sync::Arc<crate::tailwind::Sheet> {
    // A directory being served is somebody saying *serve this*, and it wins
    // over a published bundle for the same reason it does for views: during
    // development there is no bundle yet, and an app registered on the same
    // hostname would otherwise silently shadow the files being edited.
    // Each frontend its own sheet: the app at `/`, or the mounted one the request names (`X-Sluurp-App`, or
    // `?app=` on a stylesheet's link). One sheet for all mixed their declarations: a mounted example's
    // `@custom-variant dark` (a `.dark` class) turned every `dark:` of the site's off.
    let mounted = ctx.mount.as_deref().and_then(|name| state.mounts.iter().find(|m| m.name == name));
    if state.public_dir.is_some() || mounted.is_some() {
        let dirs: Vec<&std::path::Path> = match mounted {
            Some(m) => vec![m.dir.as_path()],
            None => state.public_dir.iter().map(|d| d.as_path()).collect(),
        };
        // Made again in the background after each change from now on.
        crate::tailwind::serve::keep_ready(&state.styles, &dirs);
        return state.styles.sheet_for_dirs(&dirs);
    }

    if let Some(app) = ctx.app.as_ref()
        && let Ok(control) = ctx.projects.control().await
    {
        {
            let bundle = control
                .channels()
                .await
                .ok()
                .and_then(|channels| channels.get(&app.channel).cloned());
            if let Some(bundle) = bundle {
                let mut sources = Vec::new();
                if let Ok(paths) = control.bundle_paths(&bundle).await {
                    for path in paths {
                        if !crate::tailwind::serve::is_scannable(&path) {
                            continue;
                        }
                        if let Ok(Some(bytes)) = control.bundle_file(&bundle, &path).await
                            && let Ok(text) = String::from_utf8(bytes)
                        {
                            sources.push(text);
                        }
                    }
                }
                return state
                    .styles
                    .sheet_for_sources(sources.iter().map(String::as_str));
            }
        }
    }

    state.styles.sheet_for_sources(std::iter::empty())
}

/// `GET /_/tailwind.json?classes=shadow-sm,shadow-md`: the CSS each class
/// makes, for the Tailwind pages of the admin's Components.
async fn tailwind_rules(Query(q): Query<std::collections::HashMap<String, String>>) -> Json<Value> {
    let classes = q.get("classes").map(String::as_str).unwrap_or_default();
    Json(json!(
        classes
            .split(',')
            .map(str::trim)
            .filter(|c| !c.is_empty())
            .take(200)
            .map(|c| json!({ "class": c, "css": crate::tailwind::rules_for(c) }))
            .collect::<Vec<_>>()
    ))
}

async fn stylesheet(State(state): State<AppState>, mut ctx: Ctx, headers: axum::http::HeaderMap) -> Response {
    // A mounted app's own page links `/_/tw.css` as any page does: which app it is, from the page asking.
    if ctx.mount.is_none()
        && let Some(first) = headers.get(axum::http::header::REFERER).and_then(|r| r.to_str().ok()).and_then(|r| reqwest::Url::parse(r).ok()).and_then(|u| u.path_segments()?.next().map(str::to_string))
        && state.mounts.iter().any(|m| m.name == first)
    {
        ctx.mount = Some(first);
    }
    // In production, the sheet `sluurp build` made where the app's stylesheet packages were (its dist/tw.css).
    let dir = match ctx.mount.as_deref().and_then(|name| state.mounts.iter().find(|m| m.name == name)) {
        Some(m) => Some(m.dir.clone()),
        None => state.public_dir.clone(),
    };
    let built = dir.map(|d| d.join("dist").join("tw.css")).filter(|f| !crate::dev::HOT_SERVED.load(std::sync::atomic::Ordering::Relaxed) && f.is_file());
    let css = match built.and_then(|f| std::fs::read_to_string(f).ok()) {
        Some(css) => css,
        None => sheet_for(&state, &ctx).await.css.clone(),
    };
    (
        [
            (axum::http::header::CONTENT_TYPE, "text/css; charset=utf-8"),
            // Revalidated rather than cached: the file is regenerated when
            // the classes change, and a stylesheet held for an hour is an
            // edit that appears not to work.
            (axum::http::header::CACHE_CONTROL, "no-cache"),
        ],
        css,
    )
        .into_response()
}

async fn admin_stylesheet(State(state): State<AppState>, ctx: Ctx) -> Response {
    crate::admin::admin_stylesheet(&*sheet_for(&state, &ctx).await)
}

/// `GET /_/tw-classes.css?c=bg-orange-500 hover:underline`: the rules of
/// classes chosen as an app runs (see `sluurp/classes`), which its own
/// stylesheet, made from its source, cannot have. Only utilities: no base
/// layer, no theme. A class whose arbitrary value fetches something
/// (`bg-[url(…)]`) is left out, so a shared sheet cannot make its readers'
/// browsers call elsewhere.
async fn classes_stylesheet(
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> Response {
    let asked = q.get("c").map(String::as_str).unwrap_or("");
    let mut css = String::new();
    for class in asked.split_whitespace().take(64) {
        if class.len() > 96
            || class.to_ascii_lowercase().contains("url(")
            || class.contains("@import")
        {
            continue;
        }
        let rules = crate::tailwind::rules_for(class);
        if !rules.is_empty() {
            css.push_str(&rules);
            css.push('\n');
        }
    }
    (
        [
            (axum::http::header::CONTENT_TYPE, "text/css; charset=utf-8"),
            // The same classes are the same rules for as long as this binary runs.
            (axum::http::header::CACHE_CONTROL, "public, max-age=86400"),
        ],
        css,
    )
        .into_response()
}

async fn style_groups(State(state): State<AppState>, ctx: Ctx) -> Response {
    let sheet = sheet_for(&state, &ctx).await;
    (
        [
            (
                axum::http::header::CONTENT_TYPE,
                "text/javascript; charset=utf-8",
            ),
            (axum::http::header::CACHE_CONTROL, "no-cache"),
        ],
        crate::tailwind::serve::groups_module(&sheet),
    )
        .into_response()
}

// --------------------------------------------------------------- storage

/// What this project is storing and what it is allowed.
///
/// Authenticated rather than superuser-only. An application that lets people
/// upload has to be able to say "12 MB of 250 MB used" before they choose a
/// file, and making that an administrator's question would mean every
/// application keeping its own count — which is the thing this exists to
/// stop.
async fn storage_usage(ctx: Ctx) -> Result<Json<Value>> {
    if ctx.auth.id.is_none() {
        return Err(Error::Unauthorized("sign in to see storage".into()));
    }
    let usage = crate::files::usage_of(&ctx).await?;
    Ok(Json(json!({
        "used": usage.used,
        "quota": usage.quota,
        "remaining": usage.remaining(),
        "fraction": usage.fraction(),
        // Formatted here as well as counted, so four clients do not each
        // write their own byte formatter and disagree about 1.5 MB.
        "usedText": crate::quota::human(usage.used),
        "quotaText": usage.quota.map(crate::quota::human),
        // Where the files are, and the room left there: for a superuser.
        "place": ctx.auth.superuser.then(|| {
            let dir = ctx.projects.files_root();
            let (free, total) = disk_space(dir).unzip();
            json!({
                "dir": std::path::absolute(dir).unwrap_or_else(|_| dir.to_path_buf()).display().to_string(),
                "free": free,
                "total": total,
                "freeText": free.map(crate::quota::human),
                "totalText": total.map(crate::quota::human),
                "bucket": crate::s3::configured().map(|b| json!({ "name": b.bucket, "endpoint": b.endpoint })),
            })
        }),
        // The caller's own, for "you have 40 MB of 100 MB" beside an upload.
        "mine": crate::quota::mine(&ctx).await?.map(|u| json!({
            "used": u.used,
            "quota": u.quota,
            "remaining": u.remaining(),
            "fraction": u.fraction(),
            "usedText": crate::quota::human(u.used),
            "quotaText": u.quota.map(crate::quota::human),
        })),
    })))
}

/// `GET /api/app/changelog`: the app's version and changelog, from its
/// `CHANGELOG.md` (see `changelog`). Public, as the file itself would be.
async fn app_changelog(ctx: Ctx) -> Json<Value> {
    Json(crate::changelog::app(&ctx).await)
}

/// `GET /api/fetch-allow`: the hosts server code may fetch though they are
/// not public, one per line.
async fn get_fetch_allow(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("seeing which hosts server code may fetch")?;
    let hosts = ctx.db.setting(crate::webapi::ALLOW_SETTING).await?.unwrap_or_default();
    Ok(Json(json!({ "hosts": hosts, "server": crate::webapi::server_hosts(), "scripts": fetch_scripts(&ctx).await? })))
}

/// Each script's hosts (learned, or allowed), whether only those may be reached, and what was refused.
async fn fetch_scripts(ctx: &Ctx) -> Result<Value> {
    let read = |v: Option<String>, empty: Value| v.and_then(|s| serde_json::from_str::<Value>(&s).ok()).unwrap_or(empty);
    Ok(json!({
        "seen": read(ctx.db.setting(crate::webapi::SEEN_SETTING).await?, json!({})),
        "locked": ctx.db.setting(crate::webapi::LOCKED_SETTING).await?.as_deref() == Some("1"),
        "publicOnly": ctx.db.setting(crate::webapi::PUBLIC_ONLY_SETTING).await?.as_deref() == Some("1"),
        "refused": read(ctx.db.setting(crate::webapi::REFUSED_SETTING).await?, json!([])),
        "rules": ctx.db.setting(crate::webapi::RULES_SETTING).await?.unwrap_or_default(),
        "data": read(ctx.db.setting(crate::webapi::USES_SETTING).await?, json!({})),
    }))
}

/// `PUT /api/fetch-scripts` with `{ "seen": { name: [host] }, "locked": bool }`: each script's hosts as the admin
/// leaves them (one allowed from the refused list is taken off it), and whether only those may be reached.
async fn put_fetch_scripts(ctx: Ctx, Json(body): Json<Value>) -> Result<Json<Value>> {
    ctx.require_superuser("changing which hosts each script may fetch")?;
    if let Some(seen) = body.get("seen").and_then(Value::as_object) {
        let clean: serde_json::Map<String, Value> = seen
            .iter()
            .map(|(who, hosts)| {
                let mut list: Vec<String> = hosts.as_array().into_iter().flatten().filter_map(|h| h.as_str()).map(|h| h.trim().to_ascii_lowercase()).filter(|h| !h.is_empty()).collect();
                list.sort();
                list.dedup();
                (who.clone(), json!(list))
            })
            .filter(|(_, l)| l.as_array().is_some_and(|a| !a.is_empty()))
            .collect();
        ctx.db.put_setting(crate::webapi::SEEN_SETTING, &Value::Object(clean.clone()).to_string()).await?;
        let refused: Vec<Value> = ctx.db.setting(crate::webapi::REFUSED_SETTING).await?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let left: Vec<Value> = refused
            .into_iter()
            .filter(|r| !clean.get(r["who"].as_str().unwrap_or("")).and_then(Value::as_array).is_some_and(|l| l.iter().any(|h| h == &r["host"])))
            .collect();
        ctx.db.put_setting(crate::webapi::REFUSED_SETTING, &Value::Array(left).to_string()).await?;
    }
    if let Some(locked) = body.get("locked").and_then(Value::as_bool) {
        ctx.db.put_setting(crate::webapi::LOCKED_SETTING, if locked { "1" } else { "" }).await?;
    }
    if let Some(only) = body.get("publicOnly").and_then(Value::as_bool) {
        ctx.db.put_setting(crate::webapi::PUBLIC_ONLY_SETTING, if only { "1" } else { "" }).await?;
    }
    // Each script's collections, as the admin leaves them (an allowed one taken off the refused list).
    if let Some(data) = body.get("data").and_then(Value::as_object) {
        ctx.db.put_setting(crate::webapi::USES_SETTING, &Value::Object(data.clone()).to_string()).await?;
        let refused: Vec<Value> = ctx.db.setting(crate::webapi::REFUSED_SETTING).await?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
        let left: Vec<Value> = refused.into_iter().filter(|r| !data.get(r["who"].as_str().unwrap_or("")).and_then(Value::as_array).is_some_and(|l| l.iter().any(|g| g == &r["host"]))).collect();
        ctx.db.put_setting(crate::webapi::REFUSED_SETTING, &Value::Array(left).to_string()).await?;
    }
    if let Some(rules) = body.get("rules").and_then(Value::as_str) {
        ctx.db.put_setting(crate::webapi::RULES_SETTING, rules.trim()).await?;
    }
    Ok(Json(fetch_scripts(&ctx).await?))
}

/// `GET /api/fetch-check?host=&script=`: whether that script may fetch that host now, and why.
async fn fetch_check(ctx: Ctx, Query(q): Query<std::collections::HashMap<String, String>>) -> Result<Json<Value>> {
    ctx.require_superuser("checking outbound rules")?;
    let host = q.get("host").map(|h| h.trim().to_ascii_lowercase()).unwrap_or_default();
    let who = q.get("script").cloned().unwrap_or_default();
    let rules = ctx.db.setting(crate::webapi::RULES_SETTING).await?.unwrap_or_default();
    let said = crate::webapi::verdict(&rules, &who, &host);
    let seen: std::collections::BTreeMap<String, Vec<String>> = ctx.db.setting(crate::webapi::SEEN_SETTING).await?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    let locked = ctx.db.setting(crate::webapi::LOCKED_SETTING).await?.as_deref() == Some("1");
    let known = seen.get(&who).is_some_and(|l| l.iter().any(|h| h == &host));
    let (allowed, why) = match said {
        Some(true) => (true, "allowed by a rule"),
        Some(false) => (false, "blocked by a rule"),
        None if known => (true, "this script has reached it before"),
        None if locked => (false, "Only these is on, and this script has not reached it before"),
        None => (true, "Only these is off: it would be reached, and learned"),
    };
    Ok(Json(json!({ "allowed": allowed, "why": why })))
}

/// `GET /api/superuser-ips`: where administrators may act from (one address or range a line; empty, anywhere), and
/// the caller's own address.
async fn get_superuser_ips(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("seeing where administrators may act from")?;
    let list = ctx.db.setting(crate::security::SUPERUSER_IPS).await?.unwrap_or_default();
    Ok(Json(json!({ "ips": list, "you": ctx.client.ip })))
}

/// `PUT /api/superuser-ips` with `{ "ips": "…" }`. A list that leaves out the caller's own address is refused: nobody
/// locks themselves out (this machine is always let in, the way back for a list gone wrong).
async fn put_superuser_ips(ctx: Ctx, Json(body): Json<Value>) -> Result<Json<Value>> {
    ctx.require_superuser("changing where administrators may act from")?;
    let list = crate::security::address_list(body["ips"].as_str().unwrap_or("")).map_err(Error::bad)?;
    if !crate::security::admits(&list, ctx.client.ip.as_deref()) {
        return Err(Error::bad(format!("the list leaves out your own address ({}): add it, or you could not act here again", ctx.client.ip.as_deref().unwrap_or("unknown"))));
    }
    ctx.db.put_setting(crate::security::SUPERUSER_IPS, &list.join("\n")).await?;
    Ok(Json(json!({ "ips": list.join("\n"), "you": ctx.client.ip })))
}

/// `PUT /api/fetch-allow` with `{ "hosts": "…" }`.
async fn put_fetch_allow(ctx: Ctx, Json(body): Json<Value>) -> Result<Json<Value>> {
    ctx.require_superuser("changing which hosts server code may fetch")?;
    let hosts: Vec<String> = body["hosts"]
        .as_str()
        .unwrap_or("")
        .split(['\n', ','])
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .collect();
    ctx.db.put_setting(crate::webapi::ALLOW_SETTING, &hosts.join("\n")).await?;
    Ok(Json(json!({ "hosts": hosts.join("\n") })))
}

/// Free and total bytes on the disk holding `dir` (or its nearest existing
/// parent); `None` where that can't be asked.
fn disk_space(dir: &std::path::Path) -> Option<(u64, u64)> {
    let dir = dir.ancestors().find(|d| d.exists())?;
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStrExt;
        let path = std::ffi::CString::new(dir.as_os_str().as_bytes()).ok()?;
        let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
        if unsafe { libc::statvfs(path.as_ptr(), &mut stat) } != 0 {
            return None;
        }
        let unit = stat.f_frsize as u64;
        Some((stat.f_bavail as u64 * unit, stat.f_blocks as u64 * unit))
    }
    #[cfg(not(unix))]
    {
        let _ = dir;
        None
    }
}

/// `GET /api/storage/people`: the default allowance, and everybody who has
/// uploaded something or has an allowance of their own.
async fn people_storage(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("seeing what people store")?;
    let default = crate::quota::default_allowance(ctx.db.as_ref()).await?;
    let own = ctx.db.person_quotas().await?;
    let used = ctx.db.bytes_by_person().await?;
    let mut people: Vec<String> = used.iter().map(|(p, _)| p.clone()).collect();
    for (p, _) in &own {
        if !people.contains(p) {
            people.push(p.clone());
        }
    }
    let items: Vec<Value> = people
        .into_iter()
        .map(|person| {
            let bytes = used
                .iter()
                .find(|(p, _)| *p == person)
                .map(|(_, b)| *b)
                .unwrap_or(0);
            let quota = own.iter().find(|(p, _)| *p == person).map(|(_, b)| *b);
            json!({
                "person": person,
                "used": bytes,
                "usedText": crate::quota::human(bytes),
                "quota": quota,
                "quotaText": quota.map(crate::quota::human),
            })
        })
        .collect();
    let rules: Vec<Value> = crate::quota::group_allowances(ctx.db.as_ref())
        .await?
        .into_iter()
        .map(|g| json!({ "rule": g.rule, "quota": g.quota, "quotaText": crate::quota::human(g.quota) }))
        .collect();
    Ok(Json(json!({
        "default": default,
        "defaultText": default.map(crate::quota::human),
        "items": items,
        "rules": rules,
    })))
}

/// `PUT /api/storage/rules`: `{ rules: [{ rule, quota }] }`, allowances for
/// groups, in order; each rule checked as a rule, each size read as the
/// others are.
async fn set_group_allowances(
    ctx: Ctx,
    Json(body): Json<NewGroupAllowances>,
) -> Result<Json<Value>> {
    ctx.require_superuser("changing a storage allowance")?;
    let mut rules = vec![];
    for g in body.rules {
        let rule = g.rule.trim().to_string();
        if rule.is_empty() {
            continue;
        }
        // Compiled now, so a mistake is said here rather than at somebody's upload.
        ctx.db
            .check_rule(rule.clone(), crate::auth::Auth::anonymous())
            .await
            .map_err(|e| Error::bad(format!("{rule}: {e}")))?;
        let Some(quota) = crate::quota::parse(&g.quota)? else {
            return Err(Error::bad(format!("{rule}: a size, such as 5 GB")));
        };
        rules.push(crate::quota::GroupAllowance { rule, quota });
    }
    ctx.db
        .put_setting(
            crate::quota::RULES_SETTING,
            &serde_json::to_string(&rules).unwrap_or_default(),
        )
        .await?;
    people_storage(ctx).await
}

#[derive(Debug, Deserialize)]
struct NewGroupAllowances {
    rules: Vec<NewGroupAllowance>,
}

#[derive(Debug, Deserialize)]
struct NewGroupAllowance {
    rule: String,
    quota: String,
}

/// `PUT /api/storage/people`: `{ quota }`, the allowance of everybody not
/// given their own; empty for none.
async fn set_default_allowance(ctx: Ctx, Json(body): Json<NewQuota>) -> Result<Json<Value>> {
    ctx.require_superuser("changing a storage allowance")?;
    match crate::quota::parse(&body.quota)? {
        Some(bytes) => {
            ctx.db
                .put_setting(crate::quota::PERSON_SETTING, &bytes.to_string())
                .await?
        }
        // Empty reads as none, as a value that will not parse does.
        None => ctx.db.put_setting(crate::quota::PERSON_SETTING, "").await?,
    }
    people_storage(ctx).await
}

/// `PUT /api/storage/people/{id}`: `{ quota }` for one person; empty puts
/// them back on the default.
async fn set_person_allowance(
    ctx: Ctx,
    Path(id): Path<String>,
    Json(body): Json<NewQuota>,
) -> Result<Json<Value>> {
    ctx.require_superuser("changing a storage allowance")?;
    ctx.db
        .set_person_quota(&id, crate::quota::parse(&body.quota)?)
        .await?;
    people_storage(ctx).await
}

#[derive(Debug, Deserialize)]
struct NewQuota {
    /// A number of bytes, or a size with a unit. Empty removes the limit.
    quota: String,
}

/// Recent requests, newest first. A sysadmin's view: every project's.
///
/// What is still in memory is written first, so the list is current rather
/// than up to a minute behind.
async fn list_logs(
    State(state): State<AppState>,
    ctx: Ctx,
    Query(query): Query<crate::metrics::LogQuery>,
) -> Result<Json<Value>> {
    ctx.require_superuser("reading request logs")?;
    let control = ctx.projects.control().await?;
    state
        .metrics
        .flush_logs(control.as_ref(), &ctx.projects.logs_dir())
        .await?;
    let mut items = control.logs(&query).await?;
    // A window reaching back past the database's week: the archived days
    // next, in the same order and shape, as if they had never left.
    let want = query.limit.unwrap_or(100).clamp(1, 500) as usize;
    if items.len() < want {
        let dir = ctx.projects.logs_dir();
        let until = crate::metrics::log_cutoff();
        let mut older = query.clone();
        older.before = items.last().map(|e| e.id).or(query.before);
        let rest = want - items.len();
        items.extend(
            tokio::task::spawn_blocking(move || {
                crate::log_archive::search(&dir, &older, &until, rest)
            })
            .await
            .map_err(|e| Error::Other(e.into()))??,
        );
    }
    Ok(Json(
        json!({ "items": items, "retainDays": crate::metrics::LOG_RETAIN_DAYS }),
    ))
}

#[derive(Debug, Deserialize)]
struct SqlRequest {
    sql: String,
    /// Which project's database. The one the request is for when absent.
    #[serde(default)]
    project: Option<String>,
}

/// One read-only statement against a project's database, for superusers.
///
/// Read-only is enforced by SQLite (`query_only`), not by reading the text;
/// the result is capped at a thousand rows and five seconds.
async fn run_sql(ctx: Ctx, Json(body): Json<SqlRequest>) -> Result<Json<Value>> {
    ctx.require_superuser("running SQL")?;
    let db = match body.project.as_deref().filter(|p| !p.is_empty()) {
        Some(project) => ctx.projects.get(project).await?,
        None => ctx.db.clone(),
    };
    // `FOR SYSTEM_TIME AS OF`, made into what SQLite reads (see `temporal`).
    let sql = if body.sql.to_ascii_uppercase().contains("SYSTEM_TIME") {
        crate::storage::temporal::rewrite(&body.sql, &db.list_collections().await?)?
    } else {
        body.sql.clone()
    };
    Ok(Json(db.query_readonly(&sql, 1000).await?))
}

/// Each queue's tasks by status, how long the oldest pending one has waited, and the stalest heartbeat.
async fn task_stats(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("reading the task queues")?;
    Ok(Json(json!({ "queues": crate::tasks::stats(ctx.db.as_ref()).await? })))
}

/// A dead or cancelled task, run again from its first attempt.
async fn task_retry(ctx: Ctx, Path(id): Path<String>) -> Result<Json<Value>> {
    ctx.require_superuser("retrying a task")?;
    Ok(Json(json!({ "retried": crate::tasks::retry(ctx.db.as_ref(), &id).await? })))
}

#[derive(Deserialize)]
struct OverviewQuery {
    minutes: Option<i64>,
}

/// The Queues screen's overview: a point a minute, now, each runner, each queue, each stream, the
/// workflows' runs by status, and — in a swarm — each node with its name and role.
async fn queues_overview(ctx: Ctx, axum::extract::Query(q): axum::extract::Query<OverviewQuery>) -> Result<Json<Value>> {
    ctx.require_superuser("reading the task queues")?;
    let mut out = crate::tasks::overview(ctx.db.as_ref(), q.minutes.unwrap_or(60).clamp(5, 24 * 60)).await?;
    out["streams"] = crate::streams::stats(ctx.db.as_ref()).await?;
    out["workflows"] = crate::workflows::stats(ctx.db.as_ref()).await?;
    out["nodes"] = match crate::swarm::NODE.get() {
        Some(node) => node.status().await["nodes"].clone(),
        None => json!([{ "id": "0", "name": this_host(), "addr": lan_address(), "role": "leader", "me": true }]),
    };
    Ok(Json(out))
}

/// This machine's name, as its system calls it.
fn this_host() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "this server".into())
}

/// The address others on its network reach this machine at: the one a packet out would leave from (none is sent).
fn lan_address() -> Option<String> {
    let socket = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}

/// Workflow runs by workflow and status.
async fn workflow_stats(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("reading the workflows")?;
    Ok(Json(json!({ "workflows": crate::workflows::stats(ctx.db.as_ref()).await? })))
}

/// Each stream's newest event, how many are kept, and each consumer's place and lag.
async fn stream_stats(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("reading the streams")?;
    Ok(Json(json!({ "streams": crate::streams::stats(ctx.db.as_ref()).await? })))
}

/// A workflow run stopped where it is: not resumed again.
async fn run_cancel(ctx: Ctx, Path(id): Path<String>) -> Result<Json<Value>> {
    ctx.require_superuser("cancelling a workflow run")?;
    Ok(Json(json!({ "cancelled": crate::workflows::cancel(ctx.db.as_ref(), &id).await? })))
}

/// A pending task, not to run.
async fn task_cancel(ctx: Ctx, Path(id): Path<String>) -> Result<Json<Value>> {
    ctx.require_superuser("cancelling a task")?;
    Ok(Json(json!({ "cancelled": crate::tasks::cancel(ctx.db.as_ref(), &id).await? })))
}

async fn list_crons(State(state): State<AppState>, ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("listing scheduled jobs")?;
    Ok(Json(json!({ "items": crate::crons::jobs(&state).await? })))
}

/// A job's code, to read in the dashboard. The built-in backup has none.
async fn cron_source(
    State(state): State<AppState>,
    ctx: Ctx,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    ctx.require_superuser("reading a scheduled job")?;
    let job = crate::crons::jobs(&state)
        .await?
        .into_iter()
        .find(|job| job.id == id)
        .ok_or_else(|| Error::NotFound(format!("job {id}")))?;
    Ok(Json(match job.kind {
        crate::crons::Kind::Function { source, name, .. } => {
            // The file as written — its types and comments — when the app is
            // served from a directory; what the job runs otherwise.
            let written = ctx.public_dir.as_ref().and_then(|dir| {
                ["ts", "tsx", "js"].iter().find_map(|ext| {
                    std::fs::read_to_string(dir.join("jobs").join(format!("{name}.{ext}"))).ok()
                })
            });
            json!({ "name": name, "source": written.unwrap_or(source) })
        }
        crate::crons::Kind::Backup => json!({ "name": job.label, "source": null }),
    }))
}

/// Run a job now. Answers when it has finished, with how it went.
#[derive(Deserialize)]
struct Enabled {
    enabled: bool,
}

/// A scheduled job switched on or off: the backup job by its schedule, any other by the list of those off.
async fn enable_cron(ctx: Ctx, Path(id): Path<String>, Json(want): Json<Enabled>) -> Result<Json<Value>> {
    ctx.require_superuser("switching a scheduled job")?;
    let control = ctx.projects.control().await?;
    if id == crate::crons::BACKUP_JOB {
        let mut plan: crate::crons::BackupSchedule = control
            .setting(crate::crons::BACKUP_SETTING)
            .await?
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_else(crate::crons::BackupSchedule::default_off);
        plan.enabled = want.enabled;
        control.put_setting(crate::crons::BACKUP_SETTING, &serde_json::to_string(&plan).map_err(|e| Error::Other(e.into()))?).await?;
    } else {
        let mut off: Vec<String> = control
            .setting(crate::crons::OFF_SETTING)
            .await?
            .and_then(|raw| serde_json::from_str(&raw).ok())
            .unwrap_or_default();
        off.retain(|x| x != &id);
        if !want.enabled {
            off.push(id.clone());
        }
        control.put_setting(crate::crons::OFF_SETTING, &serde_json::to_string(&off).map_err(|e| Error::Other(e.into()))?).await?;
    }
    Ok(Json(json!({ "id": id, "enabled": want.enabled })))
}

async fn run_cron(
    State(state): State<AppState>,
    ctx: Ctx,
    Path(id): Path<String>,
) -> Result<Json<Value>> {
    ctx.require_superuser("running a scheduled job")?;
    let mut job = crate::crons::jobs(&state)
        .await?
        .into_iter()
        .find(|job| job.id == id)
        .ok_or_else(|| Error::NotFound(format!("job {id}")))?;
    // Run on the project it is asked from: an app's job is the app's code, and a superuser of another project (one a
    // test run made for itself) runs it on that project's data.
    if let crate::crons::Kind::Function { project, .. } = &mut job.kind {
        project.clone_from(&ctx.project);
    }
    Ok(Json(json!(
        crate::crons::run(&state, &job, "manual").await?
    )))
}

async fn read_backup_schedule(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("reading the backup schedule")?;
    let control = ctx.projects.control().await?;
    let stored: Option<crate::crons::BackupSchedule> = control
        .setting(crate::crons::BACKUP_SETTING)
        .await?
        .and_then(|raw| serde_json::from_str(&raw).ok());
    Ok(Json(json!(stored.unwrap_or(
        crate::crons::BackupSchedule {
            enabled: false,
            schedule: "0 3 * * *".into(),
            keep: 7,
        }
    ))))
}

async fn write_backup_schedule(
    ctx: Ctx,
    Json(wanted): Json<crate::crons::BackupSchedule>,
) -> Result<Json<Value>> {
    ctx.require_superuser("changing the backup schedule")?;
    crate::crons::Schedule::parse(&wanted.schedule)?;
    if wanted.keep == 0 || wanted.keep > 365 {
        return Err(Error::bad("keep between 1 and 365 scheduled backups"));
    }
    let control = ctx.projects.control().await?;
    control
        .put_setting(
            crate::crons::BACKUP_SETTING,
            &serde_json::to_string(&wanted).map_err(|e| Error::Other(e.into()))?,
        )
        .await?;
    Ok(Json(json!(wanted)))
}

async fn list_backups(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("listing backups")?;
    // In a swarm: the backups other nodes took are this node's too.
    if let Err(e) = crate::backups::fetch_from_swarm(&ctx.projects).await {
        tracing::warn!("fetching the swarm's backups: {e}");
    }
    Ok(Json(
        json!({ "items": crate::backups::list(&ctx.projects)? }),
    ))
}

async fn take_backup(ctx: Ctx) -> Result<(StatusCode, Json<Value>)> {
    ctx.require_superuser("taking a backup")?;
    let taken = crate::backups::take(&ctx.projects, &ctx.sys, "manual").await?;
    Ok((StatusCode::CREATED, Json(json!(taken))))
}

async fn delete_backup(ctx: Ctx, Path(name): Path<String>) -> Result<StatusCode> {
    ctx.require_superuser("deleting a backup")?;
    crate::backups::delete(&ctx.projects, &name)?;
    Ok(StatusCode::NO_CONTENT)
}

/// One project's copy, as a file to save. Read whole: a backup is a
/// database, and databases this server serves fit comfortably in memory.
async fn download_backup(
    ctx: Ctx,
    Path((name, project)): Path<(String, String)>,
) -> Result<Response> {
    ctx.require_superuser("downloading a backup")?;
    let project = project.trim_end_matches(".db");
    let path = crate::backups::file(&ctx.projects, &name, project)?;
    let bytes = tokio::fs::read(&path)
        .await
        .map_err(|e| Error::Other(anyhow::anyhow!("reading {}: {e}", path.display())))?;
    // A backup kept as pages was put back together for this download alone.
    if path.starts_with(std::env::temp_dir()) {
        let _ = tokio::fs::remove_file(&path).await;
    }
    Ok((
        [
            (
                axum::http::header::CONTENT_TYPE,
                "application/vnd.sqlite3".to_string(),
            ),
            (
                axum::http::header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}-{project}.db\""),
            ),
        ],
        bytes,
    )
        .into_response())
}

// ---------------------------------------------------------- offsite backups

async fn offsite_state(ctx: &Ctx) -> Result<Json<Value>> {
    Ok(Json(json!({
        "settings": crate::offsite::settings(&ctx.projects).await?.public(),
        "status": crate::offsite::status(&ctx.projects).await?,
        "running": crate::offsite::running(),
    })))
}

async fn read_offsite(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("reading the offsite settings")?;
    offsite_state(&ctx).await
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct OffsitePatch {
    enabled: Option<bool>,
    endpoint: Option<String>,
    region: Option<String>,
    bucket: Option<String>,
    prefix: Option<String>,
    access_key_id: Option<String>,
    /// Omitted keeps what is kept, as a form that never showed it saves.
    secret_access_key: Option<String>,
    passphrase: Option<String>,
}

async fn write_offsite(ctx: Ctx, Json(body): Json<OffsitePatch>) -> Result<Json<Value>> {
    ctx.require_superuser("changing the offsite settings")?;
    let mut kept = crate::offsite::kept(&ctx.projects).await?;
    if let Some(v) = body.enabled {
        kept.enabled = v;
    }
    for (field, value) in [
        (&mut kept.endpoint, body.endpoint),
        (&mut kept.region, body.region),
        (&mut kept.bucket, body.bucket),
        (&mut kept.prefix, body.prefix),
        (&mut kept.access_key_id, body.access_key_id),
        (&mut kept.secret_access_key, body.secret_access_key),
        (&mut kept.passphrase, body.passphrase),
    ] {
        if let Some(v) = value {
            *field = v.trim().to_string();
        }
    }
    let sealed = serde_json::to_string(&kept.sealed()?).map_err(|e| Error::Other(e.into()))?;
    ctx.projects.control().await?.put_setting(crate::offsite::SETTING, &sealed).await?;
    offsite_state(&ctx).await
}

/// The bucket, opened for a job that reads it: refused at once when nothing is set up.
async fn offsite_usable(ctx: &Ctx) -> Result<crate::offsite::Settings> {
    let settings = crate::offsite::settings(&ctx.projects).await?;
    if !settings.usable() {
        return Err(Error::bad("offsite backups are not set up: a bucket, its access keys and a passphrase are needed"));
    }
    Ok(settings)
}

#[derive(Debug, Default, Deserialize)]
struct OffsiteJob {
    /// Copying: take a backup first.
    #[serde(default)]
    take: bool,
    /// Checking one backup (and those it reads), or fetching it; `latest` is the newest.
    #[serde(default)]
    name: Option<String>,
}

/// Every backup not offsite yet copied there, a new one taken first with `take`. Runs on after the answer;
/// the screen follows it through `running` and `status`.
async fn copy_offsite(ctx: Ctx, body: Option<Json<OffsiteJob>>) -> Result<(StatusCode, Json<Value>)> {
    ctx.require_superuser("copying backups offsite")?;
    offsite_usable(&ctx).await?;
    let take = body.is_some_and(|b| b.take);
    let busy = crate::offsite::Busy::begin("copying")?;
    let (projects, sys) = (ctx.projects.clone(), ctx.sys.clone());
    tokio::spawn(async move {
        let _busy = busy;
        if take && let Err(e) = crate::backups::take(&projects, &sys, "manual").await {
            let _ = crate::offsite::record(&projects, &sys.clock.now(), "copy", Err(&format!("taking the backup: {e}"))).await;
            return;
        }
        if let Err(e) = crate::offsite::copy_kept(&projects, &sys).await {
            tracing::warn!("copying backups offsite: {e}");
        }
    });
    Ok((StatusCode::ACCEPTED, Json(json!({ "running": "copying" }))))
}

async fn list_offsite(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("listing offsite backups")?;
    let settings = offsite_usable(&ctx).await?;
    let remote = match crate::offsite::Remote::open(&settings, false).await {
        Ok(remote) => remote,
        Err(Error::NotFound(_)) => return Ok(Json(json!({ "items": [] }))),
        Err(e) => return Err(e),
    };
    let mut items: Vec<Value> = remote.manifests().await?.iter().map(|m| m.public()).collect();
    items.reverse();
    Ok(Json(json!({ "items": items })))
}

/// Every offsite backup (or `name`) read back and opened, as `rclone cryptcheck` does; in the background.
async fn verify_offsite(ctx: Ctx, body: Option<Json<OffsiteJob>>) -> Result<(StatusCode, Json<Value>)> {
    ctx.require_superuser("checking offsite backups")?;
    let settings = offsite_usable(&ctx).await?;
    let name = body.and_then(|b| b.0.name);
    let busy = crate::offsite::Busy::begin("checking")?;
    let (projects, sys) = (ctx.projects.clone(), ctx.sys.clone());
    tokio::spawn(async move {
        let _busy = busy;
        let outcome = match crate::offsite::Remote::open(&settings, false).await {
            Ok(remote) => crate::offsite::verify(&remote, name.as_deref()).await,
            Err(e) => Err(e),
        };
        let said = match &outcome {
            Ok(c) if c.problems.is_empty() => Ok(c.summary()),
            Ok(c) => Err(c.summary()),
            Err(e) => Err(e.to_string()),
        };
        let _ = crate::offsite::record(&projects, &sys.clock.now(), "verify", said.as_deref().map_err(|e| e.as_str())).await;
    });
    Ok((StatusCode::ACCEPTED, Json(json!({ "running": "checking" }))))
}

/// An offsite backup brought here, to list and restore (`sluurp restore NAME`, the server stopped) as any
/// other; in the background.
async fn fetch_offsite(ctx: Ctx, Json(body): Json<OffsiteJob>) -> Result<(StatusCode, Json<Value>)> {
    ctx.require_superuser("fetching an offsite backup")?;
    let settings = offsite_usable(&ctx).await?;
    let name = body.name.ok_or_else(|| Error::bad("which backup: a name, or latest"))?;
    if name != "latest" && ctx.projects.snapshots_dir().join(crate::backups::checked(&name)?).exists() {
        return Err(Error::Conflict(format!("a backup {name} is here already")));
    }
    let busy = crate::offsite::Busy::begin("fetching")?;
    let (projects, sys) = (ctx.projects.clone(), ctx.sys.clone());
    tokio::spawn(async move {
        let _busy = busy;
        let outcome = match crate::offsite::Remote::open(&settings, false).await {
            Ok(remote) => crate::offsite::fetch(&remote, &projects.snapshots_dir(), &name).await,
            Err(e) => Err(e),
        };
        let said = match &outcome {
            Ok((name, projects)) => Ok(format!("fetched {name} ({}): sluurp restore {name} puts it back, with the server stopped", projects.join(", "))),
            Err(e) => Err(e.to_string()),
        };
        let _ = crate::offsite::record(&projects, &sys.clock.now(), "fetch", said.as_deref().map_err(|e| e.as_str())).await;
    });
    Ok((StatusCode::ACCEPTED, Json(json!({ "running": "fetching" }))))
}

async fn read_rate_limits(State(state): State<AppState>, ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("reading rate limits")?;
    let limits = state.limiter.get().await;
    let bans: Vec<Value> = crate::guard::guard().bans().into_iter().map(|(ip, left, bans, last)| json!({ "ip": ip, "seconds": left, "bans": bans, "last": last })).collect();
    Ok(Json(json!({
        "enabled": limits.enabled,
        "rules": limits.rules,
        "suggested": crate::ratelimit::Limits::suggested(),
        "scanners": limits.scanners,
        "bans": bans,
    })))
}

/// A client shut out as a scanner let in again.
async fn forgive_scanner(ctx: Ctx, axum::extract::Path(ip): axum::extract::Path<String>) -> Result<Json<Value>> {
    ctx.require_superuser("letting a client in again")?;
    Ok(Json(json!({ "forgiven": crate::guard::guard().forgive(&ip) })))
}

/// Replace the rules. Checked first, stored on the control project, and in
/// force for the next request.
async fn write_rate_limits(
    State(state): State<AppState>,
    ctx: Ctx,
    Json(limits): Json<crate::ratelimit::Limits>,
) -> Result<Json<Value>> {
    ctx.require_superuser("changing rate limits")?;
    limits.validate()?;
    let control = ctx.projects.control().await?;
    control
        .put_setting(
            crate::ratelimit::SETTING,
            &serde_json::to_string(&limits).map_err(|e| Error::Other(e.into()))?,
        )
        .await?;
    state.limiter.set(limits.clone());
    Ok(Json(
        json!({ "enabled": limits.enabled, "rules": limits.rules, "scanners": limits.scanners }),
    ))
}

async fn set_storage_quota(ctx: Ctx, Json(body): Json<NewQuota>) -> Result<Json<Value>> {
    ctx.require_superuser("changing a storage allowance")?;
    let wanted = crate::quota::parse(&body.quota)?;

    // Lowering it below what is already stored is allowed, and deliberately
    // so: it is how an administrator stops a project growing further without
    // deleting anything. Nothing is refused retroactively; the next upload
    // is simply refused.
    ctx.db.set_storage_quota(wanted).await?;
    storage_usage(ctx).await
}

/// Every stored file in this project, newest first.
async fn list_stored_files(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("listing stored files")?;
    Ok(Json(json!({ "items": ctx.db.files().await? })))
}

// ----------------------------------------------------------- invitations

/// The sign-up policy in force for this request.
///
/// From the app claiming the hostname, when one does. With no app there is no
/// product to have a policy, and the default applies — the careful one, so a
/// project reached directly cannot be signed up to by a stranger who guessed
/// the port.
fn signup_policy(ctx: &Ctx) -> crate::invites::Signups {
    ctx.app.as_ref().map(|app| app.signups).unwrap_or_default()
}

#[derive(Debug, Deserialize)]
struct NewInvite {
    email: String,
    /// What the account will carry. Decided here, not at sign-up.
    #[serde(default)]
    fields: std::collections::BTreeMap<String, Value>,
    /// What the person accepting is asked for.
    #[serde(default)]
    collect: Vec<crate::invites::Ask>,
    /// Rows created alongside the account — a custody, a membership.
    #[serde(default)]
    links: Vec<crate::invites::Link>,
    #[serde(default)]
    expires: Option<String>,
}

/// Invite somebody into an auth collection.
///
/// Authenticated rather than superuser-only: inviting a parent is an ordinary
/// thing for a member of staff to do, and making it an administrator's job
/// would mean every application needing an invitation feature of its own
/// again. What the invitation *grants* is the part that needs care, and that
/// is checked against the collection's schema below.
async fn create_invite(
    ctx: Ctx,
    Path(name): Path<String>,
    Json(body): Json<NewInvite>,
) -> Result<(StatusCode, Json<Value>)> {
    let inviter = ctx
        .auth
        .id
        .clone()
        .ok_or_else(|| Error::Unauthorized("sign in to invite somebody".into()))?;
    require_auth_collection(&ctx, &name).await?;

    let invite = crate::invites::Invite {
        id: ctx.sys.ids.new_id(),
        collection: name,
        email: body.email.trim().to_string(),
        fields: body.fields,
        collect: body.collect,
        links: body.links,
        invited_by: Some(inviter),
        expires: body.expires,
        accepted: None,
        created_at: ctx.sys.clock.now(),
    };
    crate::invites::validate(&invite)?;

    // Every field is checked against the collection it is for, so an
    // invitation cannot carry a column that does not exist and fail only when
    // somebody tries to accept it — by which time the person holding the link
    // is the one being told about a mistake they did not make.
    let collection = ctx.db.get_collection(&invite.collection).await?;
    // The effective schema, so an invitation can carry the columns an auth
    // collection gets for free — `roles` above all, which is the one an
    // invitation most often exists to grant.
    let effective = collection.effective_schema();
    let known = |key: &str| effective.iter().any(|f| f.name == key);
    for key in invite.fields.keys() {
        if !known(key) {
            return Err(Error::bad(format!(
                "{:?} has no field {key:?}",
                invite.collection
            )));
        }
    }
    for ask in &invite.collect {
        if !known(&ask.field) {
            return Err(Error::bad(format!(
                "{:?} has no field {:?} to ask for",
                invite.collection, ask.field
            )));
        }
        // A field with a write rule is not one to ask the invitee for. The
        // accepting write runs as the server — it has to, since the account
        // does not exist yet to pass its own rule — so a box on the sign-up
        // page is a way to set a field nobody was ever allowed to set, filled
        // in by the one person the rule was most likely written about.
        if effective
            .iter()
            .any(|f| f.name == ask.field && f.writable.is_some())
        {
            return Err(Error::bad(format!(
                "{:?} cannot be asked of the person accepting: it has a write rule,                  and they would be answering it about themselves",
                ask.field
            )));
        }
    }

    // What an invitation grants, it grants under the rule that governs
    // granting.
    //
    // Inviting is deliberately not an administrator's job — a member of staff
    // inviting a parent is ordinary, and the roles the account gets are the
    // inviter's to decide. But "the inviter's to decide" has to be somebody's
    // decision to make, or an ordinary account becomes an administrator by
    // inviting one and accepting the invitation itself. The rule that decides
    // it is the one already written on the field: whoever may set `roles`
    // directly may grant them here.
    //
    // Not the same as "only roles you hold". Delegating a role one does not
    // have is the *usual* case — a teacher inviting a parent — and a rule
    // that forbade it would forbid the feature.
    if let Some(granted) = invite.fields.get(crate::schema::ROLES)
        && granted.as_array().is_some_and(|items| !items.is_empty())
        && !ctx
            .db
            .may_set_field(&invite.collection, crate::schema::ROLES, &ctx.auth)
            .await?
    {
        return Err(Error::Forbidden(format!(
            "you cannot grant roles in {:?}: its rule for setting them does not              admit you",
            invite.collection
        )));
    }

    // A linked collection that does not exist is caught now rather than when
    // somebody accepts, for the same reason: the person holding the link did
    // not make this mistake and should not be the one to meet it.
    for link in &invite.links {
        ctx.db.get_collection(&link.collection).await?;
    }

    ctx.db.put_invite(&invite).await?;
    Ok((StatusCode::CREATED, Json(json!(invite))))
}

async fn list_invites(ctx: Ctx, Path(name): Path<String>) -> Result<Json<Value>> {
    if ctx.auth.id.is_none() {
        return Err(Error::Unauthorized(
            "sign in to see who has been invited".into(),
        ));
    }
    Ok(Json(json!({ "items": ctx.db.invites(&name).await? })))
}

async fn revoke_invite(ctx: Ctx, Path((_name, id)): Path<(String, String)>) -> Result<StatusCode> {
    if ctx.auth.id.is_none() {
        return Err(Error::Unauthorized(
            "sign in to revoke an invitation".into(),
        ));
    }
    ctx.db.delete_invite(&id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Read an invitation by its id, which is the link.
///
/// Deliberately open: the person this was sent to has no account yet, so
/// requiring one would make the invitation unopenable. What comes back is the
/// address it was sent to and whether it is still good — not the fields, which
/// would tell a link-collector what an account here is worth.
async fn read_invite(ctx: Ctx, Path(id): Path<String>) -> Result<Json<Value>> {
    let invite = ctx
        .db
        .invite(&id)
        .await?
        .ok_or_else(|| Error::NotFound("invitation".into()))?;
    Ok(Json(invite.public(&ctx.sys.clock.now())))
}

#[derive(Debug, Deserialize)]
struct SignUp {
    /// The invitation being accepted, where one is needed.
    #[serde(default)]
    invite: Option<String>,
    #[serde(default)]
    email: Option<String>,
    password: String,
    /// Anything else the new record should carry. Overridden by the
    /// invitation wherever the two disagree.
    #[serde(flatten)]
    rest: Record,
}

/// Open an account.
///
/// One endpoint for both policies, because the difference between them is a
/// setting and not a different act. What it refuses depends on the app:
/// `closed` refuses everyone, `invite` refuses anyone without a live
/// invitation for the address they are claiming, and `open` refuses nobody the
/// collection's own rules would not.
async fn sign_up(
    State(state): State<AppState>,
    ctx: Ctx,
    Path(name): Path<String>,
    Json(body): Json<SignUp>,
) -> Result<(StatusCode, Json<Value>)> {
    use crate::invites::Signups;

    require_auth_collection(&ctx, &name).await?;
    let policy = signup_policy(&ctx);
    if policy == Signups::Closed {
        return Err(Error::Forbidden(
            "this application is not taking new accounts".into(),
        ));
    }

    let now = ctx.sys.clock.now();
    let mut record = body.rest.clone();
    record.remove("invite");

    let accepted = match (policy, &body.invite) {
        (Signups::Open, None) => None,
        (_, Some(id)) => {
            let invite = ctx
                .db
                .invite(id)
                .await?
                .ok_or_else(|| Error::NotFound("invitation".into()))?;
            if invite.collection != name {
                return Err(Error::bad("that invitation is for another collection"));
            }
            if let Some(why) = invite.refusal(&now) {
                return Err(Error::Forbidden(why.into()));
            }
            // An address in the request that disagrees with the invitation is
            // refused rather than quietly corrected: someone typing their own
            // address into a colleague's link should be told, not signed up as
            // the colleague.
            if let Some(claimed) = &body.email
                && !crate::invites::same_address(claimed, &invite.email)
            {
                return Err(Error::Forbidden(
                    "that invitation was sent to a different address".into(),
                ));
            }
            Some(invite)
        }
        (Signups::Invite | Signups::Closed, None) => {
            return Err(Error::Forbidden(
                "accounts here are by invitation; ask an administrator for a link".into(),
            ));
        }
    };

    let email = match &accepted {
        Some(invite) => invite.email.clone(),
        None => body
            .email
            .clone()
            .ok_or_else(|| Error::bad("email is required"))?,
    };
    record.insert("email".into(), json!(email));
    record.insert("password".into(), json!(body.password));

    // What the invitation asked the person for, before anything is written.
    // Refusing here rather than after the account exists is the difference
    // between a form that says what is missing and a half-made account.
    if let Some(invite) = &accepted {
        let wanted = crate::invites::missing(invite, &record);
        if !wanted.is_empty() {
            return Err(Error::bad(format!("still required: {}", wanted.join(", "))));
        }
    }

    // The invitation's fields are applied last, over anything the request
    // said. This is the line that makes the whole arrangement worth having:
    // the roles an account gets are the ones it was offered.
    if let Some(invite) = &accepted {
        for (key, value) in &invite.fields {
            record.insert(key.clone(), value.clone());
        }
        // Claimed before the account exists. If the write then fails the
        // invitation is spent, which is the wrong way round to be wrong in —
        // but two people racing for one link both getting an account is
        // worse, and a spent link can be reissued.
        if !ctx.db.accept_invite(&invite.id, &now).await? {
            return Err(Error::Forbidden(
                "that invitation has already been used".into(),
            ));
        }
    }

    // Written as a superuser, because by construction there is nobody to write
    // it as: the person does not exist yet. The policy above is what stands in
    // for the create rule, which is why it is checked first and not last.
    let created = ctx
        .db
        .create_record(&name, record, &Auth::superuser())
        .await?;

    if let Some(id) = created.get("id").and_then(|v| v.as_str()) {
        ctx.hub
            .publish(ctx.db.as_ref(), &ctx.project, &name, RtAction::Create, id)
            .await;

        // The rows the invitation brings with it: a custody joining a parent
        // to a child who was already in the school's records with no address
        // and no way to sign in. Made here because this is the first moment
        // the account has an id to point at.
        if let Some(invite) = &accepted {
            for link in &invite.links {
                let row: Record = link.resolve(id).into_iter().collect();
                ctx.db
                    .create_record(&link.collection, row, &Auth::superuser())
                    .await?;
            }
        }
    }
    refresh_watchers(&ctx, &state, &name).await;

    // Signed in on the way out. An account that exists but cannot be used
    // until a second request is a sign-up that can fail halfway.
    let found =
        ctx.db.auth_lookup(&name, &email).await?.ok_or_else(|| {
            Error::Other(anyhow::anyhow!("the new account could not be read back"))
        })?;
    let secret = ctx.db.jwt_secret().await?;
    let token = auth::issue_token(
        &auth::signing_key(&secret, &found.token_key),
        &name,
        &found.id,
        &found.email,
    )?;

    Ok((
        StatusCode::CREATED,
        Json(json!({ "token": token, "fileToken": file_token_for(&auth::signing_key(&secret, &found.token_key), &name, &found.id, &found.email), "record": created })),
    ))
}

/// Refuse early for a collection that does not hold accounts.
async fn require_auth_collection(ctx: &Ctx, name: &str) -> Result<()> {
    let collection = ctx.db.get_collection(name).await?;
    if !collection.carries_identity() {
        return Err(Error::bad(format!(
            "{name:?} does not hold accounts, so there is nothing to sign up to"
        )));
    }
    Ok(())
}

// ------------------------------------------------------------ websocket

/// One socket carrying reads, writes and the things worth saying but not
/// storing.
///
/// The SSE stream above already pushes record changes and is the right tool
/// when that is all a page needs — it reconnects by itself and costs nothing
/// to hold open. A chat needs two more things SSE cannot give it: a way to
/// write without a second round trip, and *ephemeral* traffic — who is here,
/// who is typing — which is worth sending and not worth keeping.
///
/// Record events still go through the same hub, so a message written over
/// HTTP by one person reaches the socket of another, and both kinds of client
/// see the same history.
async fn websocket(
    State(state): State<AppState>,
    ctx: Ctx,
    Query(query): Query<SubscribeQuery>,
    upgrade: axum::extract::ws::WebSocketUpgrade,
) -> Response {
    let collections: Vec<String> = query
        .subscribe
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    upgrade.on_upgrade(move |socket| serve_socket(socket, state, ctx, collections))
}

async fn serve_socket(
    socket: axum::extract::ws::WebSocket,
    state: AppState,
    ctx: Ctx,
    collections: Vec<String>,
) {
    use crate::ws::{Incoming, Outgoing};
    use axum::extract::ws::Message;
    use futures::{SinkExt, StreamExt};

    let (mut sink, mut stream) = socket.split();
    let (out, mut outbox) = tokio::sync::mpsc::unbounded_channel::<Outgoing>();
    let id = state.rooms.next_id();
    let member = crate::ws::member_of(&ctx.auth);

    // On the roll from the moment it opens, rather than when it joins a
    // topic. "Is this person in the application" and "is this person reading
    // this conversation" are different questions, and the notification rule
    // asks the first.
    state
        .rooms
        .connected(id, member.clone(), &ctx.project, out.clone());

    // One task owns the write half, so record events, room traffic and
    // replies to this socket's own messages cannot interleave mid-frame.
    let writer = tokio::spawn(async move {
        while let Some(message) = outbox.recv().await {
            let Ok(text) = serde_json::to_string(&message) else {
                continue;
            };
            if sink.send(Message::Text(text.into())).await.is_err() {
                break;
            }
        }
        let _ = sink.close().await;
    });

    // Record changes, filtered per subscriber exactly as the SSE stream is.
    let (subscription_id, mut records) =
        ctx.hub
            .subscribe(ctx.project.clone(), collections, ctx.auth.clone());
    let hub = ctx.hub.clone();
    let record_out = out.clone();
    let pump = tokio::spawn(async move {
        while let Some(event) = records.recv().await {
            if record_out.send(Outgoing::Record { event }).is_err() {
                break;
            }
        }
    });

    let _ = out.send(Outgoing::Ready {
        identity: ctx.auth.id.clone(),
    });

    while let Some(Ok(message)) = stream.next().await {
        let text = match message {
            Message::Text(text) => text.to_string(),
            // A binary frame is not something this protocol has a meaning
            // for; pings and pongs axum answers itself.
            Message::Close(_) => break,
            _ => continue,
        };

        let incoming: Incoming = match serde_json::from_str(&text) {
            Ok(incoming) => incoming,
            Err(e) => {
                // A malformed message closes nothing. A chat that drops the
                // socket because one frame was wrong looks broken while it is
                // working.
                let _ = out.send(Outgoing::Error {
                    message: format!("cannot read that message: {e}"),
                });
                continue;
            }
        };

        if let Err(e) = handle_socket_message(&state, &ctx, id, &member, &out, incoming).await {
            let _ = out.send(Outgoing::Error {
                message: e.to_string(),
            });
        }
    }

    // Everything this socket was holding goes at once: its place in every
    // topic, its subscription, and the two tasks feeding it.
    state.rooms.forget(id);
    hub.unsubscribe(subscription_id);
    drop(out);
    pump.abort();
    let _ = writer.await;
}

async fn handle_socket_message(
    state: &AppState,
    ctx: &Ctx,
    id: u64,
    member: &crate::ws::Member,
    out: &tokio::sync::mpsc::UnboundedSender<crate::ws::Outgoing>,
    incoming: crate::ws::Incoming,
) -> Result<()> {
    use crate::ws::{Incoming, Outgoing};

    match incoming {
        Incoming::Ping => {
            let _ = out.send(Outgoing::Pong);
        }

        Incoming::Join { topic } => {
            authorise_topic(ctx, &topic).await?;
            // A translation link's topic is its session's room.
            let topic = crate::i18n::room_of(&topic);
            state
                .rooms
                .join(&topic, id, member.clone(), &ctx.project, out.clone());
        }

        Incoming::Leave { topic } => state.rooms.leave(&crate::i18n::room_of(&topic), id),

        Incoming::Emit { topic, event, data } => {
            let topic = crate::i18n::room_of(&topic);
            // Being in the room is the permission. It was checked on the way
            // in against the record the topic names, and checking membership
            // here rather than the rule again means a socket cannot type into
            // a room it never joined.
            if !state.rooms.holds(&topic, id) {
                return Err(Error::Forbidden(format!("not in {topic}")));
            }
            state.rooms.emit(
                &topic,
                &ctx.project,
                Outgoing::Emit {
                    topic: topic.clone(),
                    event,
                    from: ctx.auth.id.clone(),
                    data,
                },
            );
        }

        Incoming::Send { collection, data } => {
            // The ordinary write, hooks and create rules included. A socket
            // is a different way in, not a way around.
            let (data, guard) = ctx
                .before_write(&collection, crate::hooks::Event::BeforeCreate, data, None)
                .await?;
            let created = ctx.db.create_record(&collection, data, &ctx.auth).await?;
            guard.done();
            if let Some(record_id) = created.get("id").and_then(|v| v.as_str()) {
                ctx.hub
                    .publish(
                        ctx.db.as_ref(),
                        &ctx.project,
                        &collection,
                        RtAction::Create,
                        record_id,
                    )
                    .await;
            }
            refresh_watchers(ctx, state, &collection).await;
        }
    }

    Ok(())
}

/// May this caller listen to this topic?
///
/// `chats:general` names the `chats` record `general`, and the answer is
/// whether that record can be *viewed*. The rule that already governs the room
/// governs who may watch it, so there is no second policy language to keep in
/// step with the first.
async fn authorise_topic(ctx: &Ctx, topic: &str) -> Result<()> {
    // A translation session's room, where translators say which entry they
    // are on and preview what they type. Not a record of any collection a
    // view rule could name, so the question is asked directly: may this
    // person translate at all.

    // A plugin's room (`rooms/<prefix>.ts`): the plugin says who may be in it.
    if let Some(decided) = crate::plugin_calls::may_join(ctx, topic).await {
        return decided;
    }

    if topic.strip_prefix("i18n:").is_some_and(|id| !id.is_empty()) {
        return crate::i18n::may_join(ctx, topic).await;
    }

    // `todos:*`: the whole collection — cursors over a shared list, who is
    // looking at it. Whoever may list it may be in it; the list rule decides,
    // as it decides what they see of the rows.
    if let Some(collection) = topic.strip_suffix(":*")
        && crate::ws::topic_parts(&format!("{collection}:all")).is_some()
    {
        let one = crate::storage::ListQuery {
            per_page: 1,
            ..Default::default()
        };
        ctx.db.list_records(collection, &one, &ctx.auth).await?;
        return Ok(());
    }

    let Some((collection, id)) = crate::ws::topic_parts(topic) else {
        return Err(Error::bad(
            "a topic is written `collection:id`, `collection:*` or `conversation:id`",
        ));
    };
    ctx.db.get_record(collection, id, &ctx.auth).await?;
    Ok(())
}

// --------------------------------------------------------------- import

/// A whole application's schema and seed data in one document, so an app
/// can be provisioned in a single call.
#[derive(Debug, Deserialize)]
pub struct ImportDoc {
    #[serde(default)]
    pub collections: Vec<NewCollection>,
    /// collection name -> records
    #[serde(default)]
    pub records: std::collections::HashMap<String, Vec<Record>>,
    /// Project settings, by key: `pages.create`, `social.follow`.
    #[serde(default)]
    pub settings: std::collections::BTreeMap<String, String>,
    /// Sections of plugins (`pages`, `feeds`, `conversations`), and comments (`$comment`): the first taken by an
    /// app's plugins before this is applied, so one still here has no plugin to take it.
    #[serde(flatten)]
    pub others: std::collections::BTreeMap<String, Value>,
}


/// This project's collections, in the shape `import` takes.
///
/// The mirror of the import rather than a report about the database: what
/// comes out goes back in, into another project or into this one after
/// something went wrong, and the way to keep that true is for the two to be
/// the same document. So the keys are `NewCollection`'s keys, in declaration
/// order, with every `null` left out — a field absent from an import means
/// "the default", and writing the default down makes a diff between two
/// exports noisier than the difference between two schemas.
///
/// `?only=a,b` narrows it. A schema is usually moved a piece at a time: the
/// collection somebody just got right, into the environment that does not
/// have it yet.
///
/// Records are not here. A schema is a thing to move between environments;
/// the rows are the environment.
#[derive(Serialize)]
struct ExportDoc {
    collections: Vec<crate::schema::NewCollection>,
}

async fn export(
    ctx: Ctx,
    Query(query): Query<std::collections::HashMap<String, String>>,
) -> Result<Json<ExportDoc>> {
    ctx.require_superuser("exporting")?;

    let wanted: Option<Vec<String>> = query.get("only").map(|list| {
        list.split(',')
            .map(|name| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .collect()
    });

    let mut collections: Vec<crate::schema::NewCollection> = Vec::new();
    for collection in ctx.db.list_collections().await? {
        if let Some(only) = &wanted
            && !only.contains(&collection.name)
        {
            continue;
        }
        // The collections Sluurp makes for its own features are left out:
        // they arrive with the feature, and importing one into a project
        // that already has it is at best a no-op and at worst a conflict
        // between two ideas of what it should contain.
        if crate::schema::is_managed(&collection.name) || collection.name == crate::auth::SUPERUSERS
        {
            continue;
        }
        collections.push(export_collection(&collection));
    }

    // Serialised straight from the structs rather than through
    // `serde_json::Value`, because a `Value`'s object is a sorted map: going
    // through one alphabetises the keys, and a schema whose first line is
    // `indexes` is a document nobody can skim.
    Ok(Json(ExportDoc { collections }))
}

/// One collection, as an import would declare it.
///
/// Through `NewCollection` itself rather than a document assembled here: a
/// property added to the import is then a property the export carries, and
/// the pair cannot drift apart without the compiler noticing.
fn export_collection(collection: &crate::schema::Collection) -> crate::schema::NewCollection {
    crate::schema::NewCollection {
        query: None,
        history: Default::default(),
        name: collection.name.clone(),
        collection_type: collection.collection_type,
        schema: collection.schema.clone(),
        indexes: collection.indexes.clone(),
        rules: collection.rules.clone(),
        carried: collection.carried.clone(),
        extends: collection.extends.clone(),
    }
}

/// `POST /api/import`. Sections named for the app's plugins (`pages`, `conversations`) go to each plugin's
/// `migrate.ts` once the records are in, their `$id_` placeholders put in.
async fn import(ctx: Ctx, Json(doc): Json<Value>) -> Result<Json<Value>> {
    ctx.require_superuser("importing")?;
    Ok(Json(import_with_plugins(ctx.db.clone(), ctx.public_dir.as_deref(), doc).await?))
}

/// An import document into a project, for an app at `root` (`--public`): its records first, then the sections its
/// plugins take (`pages`, `conversations`, `feeds`…), each to its plugin's `migrate.ts`, the records' `$id_`
/// placeholders put in. Without an app, a section a plugin would take is refused.
pub async fn import_with_plugins(db: Arc<dyn Storage>, root: Option<&std::path::Path>, mut doc: Value) -> Result<Value> {
    let takes = root.map(crate::plugin_calls::sections).unwrap_or_default();
    let sections: Vec<(String, String, Value)> = match doc.as_object_mut() {
        Some(o) => takes.iter().filter_map(|(key, plugin)| o.remove(key).map(|v| (key.clone(), plugin.clone(), v))).collect(),
        None => Vec::new(),
    };
    let (mut report, ids) = apply_import_value_ids(db.as_ref(), doc).await?;
    for (key, plugin, mut section) in sections {
        resolve_deep(&mut section, &ids);
        let n = section.as_array().map_or(1, Vec::len);
        let root = root.expect("sections come with an app");
        if !Box::pin(crate::plugin_calls::migrate_section(db.clone(), root, &plugin, &key, section)).await? {
            return Err(Error::bad(format!("the {plugin} plugin takes nothing to import (it has no migrate.ts)")));
        }
        report[format!("{key}Created")] = json!(n);
    }
    Ok(report)
}

/// Shared by the HTTP route and the `sluurp import` CLI command.
///
/// Seeding runs as a superuser: an import defines the rules, so it must not be
/// subject to them.
/// `$id_` and a name: a record's id the server makes, named in the document.
fn is_placeholder(text: &str) -> bool {
    text.len() > 4 && text.starts_with("$id_") && !text.contains(char::is_whitespace)
}

/// Put the made ids in for the placeholders in `value`, a string or a list
/// of them; false while one of them is not made yet.
fn resolve(value: &mut Value, ids: &std::collections::HashMap<String, String>) -> bool {
    match value {
        Value::String(s) if is_placeholder(s) => match ids.get(s.as_str()) {
            Some(id) => {
                *s = id.clone();
                true
            }
            None => false,
        },
        // Within other words: several separated by spaces (who may read a record), or in a rule or a
        // filter (`class = "$id_4a"`).
        Value::String(s) if s.contains("$id_") => {
            static PLACEHOLDER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r"\$id_[A-Za-z0-9_]+").expect("a fixed pattern"));
            if PLACEHOLDER.find_iter(s).any(|m| !ids.contains_key(m.as_str())) {
                return false;
            }
            *s = PLACEHOLDER.replace_all(s, |m: &regex::Captures| ids[&m[0]].clone()).into_owned();
            true
        }
        Value::Array(items) => {
            let mut all = true;
            for item in items.iter_mut() {
                all &= resolve(item, ids);
            }
            all
        }
        _ => true,
    }
}

/// An import document as JSON, its `$id_` placeholders resolved wherever they are: the collections and
/// records first, then the rest (conversations, feeds, posts, pages, settings) with the ids those made.
pub async fn apply_import_value(db: &dyn Storage, value: Value) -> Result<Value> {
    Ok(apply_import_value_ids(db, value).await?.0)
}

/// As `apply_import_value`, with the ids its placeholders were given.
pub async fn apply_import_value_ids(db: &dyn Storage, mut value: Value) -> Result<(Value, std::collections::HashMap<String, String>)> {
    let mut rest = serde_json::Map::new();
    if let Some(doc) = value.as_object_mut() {
        for key in ["settings"] {
            if let Some(v) = doc.remove(key) {
                rest.insert(key.into(), v);
            }
        }
    }
    let first: ImportDoc = serde_json::from_value(value).map_err(|e| Error::bad(format!("not an import document: {e}")))?;
    let (mut report, ids) = apply_import_ids(db, first).await?;
    if rest.is_empty() {
        return Ok((report, ids));
    }
    let mut rest = Value::Object(rest);
    resolve_deep(&mut rest, &ids);
    let second: ImportDoc = serde_json::from_value(rest).map_err(|e| Error::bad(format!("not an import document: {e}")))?;
    let (more, _) = apply_import_ids(db, second).await?;
    for (k, v) in more.as_object().into_iter().flatten() {
        if v.as_u64().is_some_and(|n| n > 0) {
            report[k] = v.clone();
        }
    }
    Ok((report, ids))
}

/// Every placeholder in `value`, however deep, put in from `ids`; ones not made are left.
pub(crate) fn resolve_deep(value: &mut Value, ids: &std::collections::HashMap<String, String>) {
    match value {
        Value::Object(o) => o.values_mut().for_each(|v| resolve_deep(v, ids)),
        Value::Array(a) => a.iter_mut().for_each(|v| resolve_deep(v, ids)),
        Value::String(_) => {
            let _ = resolve(value, ids);
        }
        _ => {}
    }
}

pub async fn apply_import(db: &dyn Storage, doc: ImportDoc) -> Result<Value> {
    Ok(apply_import_ids(db, doc).await?.0)
}

async fn apply_import_ids(db: &dyn Storage, doc: ImportDoc) -> Result<(Value, std::collections::HashMap<String, String>)> {
    // A section no plugin took, refused before anything is written.
    if let Some(key) = doc.others.keys().find(|k| !k.starts_with('$') && !k.starts_with("//")) {
        return Err(Error::bad(format!(
            "no plugin of this app takes the section \"{key}\": install the plugin that makes it, or import from an app that has it"
        )));
    }
    let auth = Auth::superuser();
    let mut created_collections = Vec::new();
    let mut skipped = Vec::new();

    // Declaration order matters: a collection must be listed before anything
    // that points at it, and the same order is reused for seeding so that a
    // record's relation targets already exist when it is inserted.
    let order: Vec<String> = doc.collections.iter().map(|c| c.name.clone()).collect();

    for new in doc.collections {
        let name = new.name.clone();
        // A plugin's own (`_forms`), from its migrations: managed, as Sluurp's are.
        let made = if crate::schema::is_managed(&name) { db.create_managed_collection(new).await } else { db.create_collection(new).await };
        match made {
            Ok(c) => created_collections.push(c.name),
            Err(Error::Conflict(_)) => skipped.push(name),
            Err(e) => return Err(e),
        }
    }

    let mut names: Vec<&String> = order
        .iter()
        .filter(|n| doc.records.contains_key(*n))
        .collect();
    // Anything seeded but not declared here (collection already existed) goes
    // last, in a stable order.
    let mut extra: Vec<&String> = doc.records.keys().filter(|n| !order.contains(n)).collect();
    extra.sort();
    names.extend(extra);

    // Records may point at each other both ways — a class at its teacher,
    // the teacher at her class — so no order suits them all. A record whose
    // link names one not made yet is made without its links first, and the
    // links are written once every record exists.
    let mut later: Vec<(String, String, Record)> = Vec::new();
    let mut done: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut inserted = serde_json::Map::new();
    // `"id": "$id_ana"` lets the server make the id, and `"$id_ana"` anywhere
    // else in the document stands for it once it is made.
    let mut ids: std::collections::HashMap<String, String> = std::collections::HashMap::new();
    // Every record in one transaction: one commit on disk for the whole document, not one a row (FULL syncs each
    // commit), and nothing half written when a row is refused. Inside a caller's transaction, part of it.
    let own = !db.in_transaction();
    if own {
        db.begin().await?;
    }
    let written: Result<()> = crate::auth::SAME_PASSWORDS.scope(Default::default(), async {
    for name in names {
        let rows = &doc.records[name];
        let mut count = 0u32;
        let links: Vec<String> = db
            .get_collection(name)
            .await
            .map(|c| {
                c.schema
                    .iter()
                    // Only links to what has not been seeded yet: a link
                    // backwards — a class to its school — is there already.
                    .filter(|f| f.field_type == crate::schema::FieldType::Relation)
                    // And only to what this import is still to fill: a link to
                    // a collection it does not seed (an org already there) is
                    // one to keep, not to hold back.
                    .filter(|f| {
                        f.relation.as_deref().is_some_and(|t| {
                            t != name.as_str() && !done.contains(t) && doc.records.contains_key(t)
                        })
                    })
                    .map(|f| f.name.clone())
                    .collect()
            })
            .unwrap_or_default();
        for given in rows {
            let mut row = given.clone();
            let placeholder = row
                .get("id")
                .and_then(|v| v.as_str())
                .filter(|v| is_placeholder(v))
                .map(str::to_string);
            if placeholder.is_some() {
                row.remove("id");
            }
            // Fields naming a record not made yet wait until every one is.
            let mut waiting = Record::new();
            for (field, value) in row.iter_mut() {
                if !resolve(value, &ids) {
                    waiting.insert(field.clone(), value.clone());
                }
            }
            for field in waiting.keys() {
                row.remove(field);
            }
            let made = |made: &Record, ids: &mut std::collections::HashMap<String, String>, later: &mut Vec<(String, String, Record)>| {
                let id = made.get("id").and_then(|v| v.as_str()).unwrap_or_default().to_string();
                if let Some(p) = &placeholder {
                    ids.insert(p.clone(), id.clone());
                }
                if !waiting.is_empty() {
                    later.push((name.clone(), id, waiting.clone()));
                }
            };
            match db.create_record(name, row.clone(), &auth).await {
                Ok(record) => {
                    count += 1;
                    made(&record, &mut ids, &mut later);
                }
                Err(Error::Conflict(_)) => {}
                Err(e) if e.to_string().contains("which does not exist") && !links.is_empty() => {
                    let mut bare = row.clone();
                    let mut linked = Record::new();
                    for field in &links {
                        if let Some(v) = bare.remove(field) {
                            linked.insert(field.clone(), v);
                        }
                    }
                    match db.create_record(name, bare, &auth).await {
                        Ok(record) => {
                            count += 1;
                            made(&record, &mut ids, &mut later);
                            let id = record
                                .get("id")
                                .and_then(|v| v.as_str())
                                .unwrap_or_default()
                                .to_string();
                            later.push((name.clone(), id, linked));
                        }
                        Err(Error::Conflict(_)) => {}
                        Err(e) => return Err(Error::bad(format!("seeding {name}: {e}"))),
                    }
                }
                Err(e) => return Err(Error::bad(format!("seeding {name}: {e}"))),
            }
        }
        inserted.insert(name.clone(), json!(count));
        done.insert(name.clone());
    }
    for (name, id, mut linked) in later {
        for value in linked.values_mut() {
            if !resolve(value, &ids) {
                return Err(Error::bad(format!(
                    "seeding {name}: {value} names a placeholder no record in the document has as its id"
                )));
            }
        }
        db.update_record(&name, &id, linked, &auth)
            .await
            .map_err(|e| Error::bad(format!("seeding {name}: {e}")))?;
    }
    Ok(())
    })
    .await;
    if own {
        if written.is_ok() {
            db.commit().await?;
        } else {
            let _ = db.rollback().await;
        }
    }
    written?;

    for (key, value) in &doc.settings {
        db.put_setting(key, value).await?;
    }

    Ok((
        json!({
            "collectionsCreated": created_collections,
            "collectionsSkipped": skipped,
            "recordsInserted": inserted,
        }),
        ids,
    ))
}


/// Where a superuser's own admin layout is kept: one `_settings` row each.
fn prefs_key(ctx: &Ctx) -> Result<String> {
    ctx.require_superuser("keeping an admin layout")?;
    Ok(format!(
        "admin.prefs:{}:{}",
        ctx.auth.collection.as_deref().unwrap_or("_superusers"),
        ctx.auth.id.as_deref().unwrap_or("")
    ))
}

/// `GET /api/_/prefs`: this superuser's layout, `{}` when there is none yet.
async fn read_prefs(ctx: Ctx) -> Result<Json<Value>> {
    let key = prefs_key(&ctx)?;
    let stored = ctx.db.setting(&key).await?.unwrap_or_default();
    Ok(Json(serde_json::from_str(&stored).unwrap_or_else(|_| serde_json::json!({}))))
}

/// `PATCH /api/_/prefs`: the keys given replaced (null removes one), the others kept.
async fn write_prefs(ctx: Ctx, Json(body): Json<Value>) -> Result<Json<Value>> {
    let key = prefs_key(&ctx)?;
    let Value::Object(changes) = body else {
        return Err(Error::bad("an object of the keys to keep"));
    };
    let stored = ctx.db.setting(&key).await?.unwrap_or_default();
    let mut all = match serde_json::from_str::<Value>(&stored) {
        Ok(Value::Object(m)) => m,
        _ => serde_json::Map::new(),
    };
    for (k, v) in changes {
        if v.is_null() {
            all.remove(&k);
        } else {
            all.insert(k, v);
        }
    }
    let all = Value::Object(all);
    ctx.db.put_setting(&key, &all.to_string()).await?;
    Ok(Json(all))
}

/// `GET /api/collections/{name}/security-log`: the caller's own account security log, newest first.
async fn own_security_log(ctx: Ctx, Path(name): Path<String>, Query(q): Query<std::collections::HashMap<String, String>>) -> Result<Json<Value>> {
    let id = match (&ctx.auth.id, &ctx.auth.collection) {
        (Some(id), Some(c)) if *c == name => id.clone(),
        _ => return Err(Error::Forbidden("sign in to this collection to read your security log".into())),
    };
    let limit = q.get("limit").and_then(|l| l.parse().ok()).unwrap_or(100);
    Ok(Json(json!({ "items": crate::security::log(&ctx, &name, &id, limit).await? })))
}

/// `GET /api/help`: the installed plugins that have docs, each with its pages (see `help`), for an administrator.
async fn help_topics(ctx: Ctx) -> Result<Json<Value>> {
    ctx.require_superuser("reading the plugins' docs")?;
    let topics = crate::help::topics(ctx.public_dir.as_deref());
    Ok(Json(json!({ "topics": topics })))
}

/// `GET /api/help/{plugin}/{page}`: one page of a plugin's docs, as safe HTML and as its Markdown.
async fn help_page(ctx: Ctx, Path((plugin, page)): Path<(String, String)>) -> Result<Json<Value>> {
    ctx.require_superuser("reading the plugins' docs")?;
    Ok(Json(crate::help::page(ctx.public_dir.as_deref(), &plugin, &page)?))
}

/// `GET /api/collections/{name}/records/{id}/security-log`: anyone's, for an administrator.
async fn security_log_of(ctx: Ctx, Path((name, id)): Path<(String, String)>, Query(q): Query<std::collections::HashMap<String, String>>) -> Result<Json<Value>> {
    ctx.require_superuser("reading somebody's security log")?;
    let limit = q.get("limit").and_then(|l| l.parse().ok()).unwrap_or(100);
    Ok(Json(json!({ "items": crate::security::log(&ctx, &name, &id, limit).await? })))
}
