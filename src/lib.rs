//! Sluurp: collections, a REST API and an admin UI over an embedded
//! database, in one binary.

// Long types (`Arc<RwLock<HashMap<…>>>`) are written out where they are used
// rather than hidden behind an alias read once: allowed, the one lint that is.
#![allow(clippy::type_complexity)]

pub mod acl;
pub mod cli;
pub mod create;
pub mod ltx;
pub mod native_plugins;
pub mod swarm;
pub mod admin;
pub mod agents;
pub mod model;
pub mod api;
pub mod app_mcp;
pub mod app_migrations;
pub mod mcp;
pub mod config;
pub mod connections;
pub mod xml;
pub mod mcp_oauth;
pub mod mcp_browser;
pub mod apps;
pub mod app_links;
pub mod auth;
pub mod backups;
pub mod backup_ltx;
pub mod bench;
pub mod bundles;
pub mod cluster;
pub mod compile;
pub mod crons;
pub mod css_min;
pub mod css_modules;
pub mod desktop;
pub mod dev;
pub mod e2e;
pub mod edge;
pub mod security;
pub mod env;
pub mod error;
pub mod etag;
pub mod events;
pub mod files;
pub mod functions;
pub mod git_source;
pub mod gitsync;
pub mod glob;
pub mod highlight;
pub mod hooks;
pub mod help;
pub mod i18n;
pub mod i18n_check;
pub mod inline_schema;
pub mod invites;
pub mod expand;
pub mod ldap;
pub mod design_marks;
pub mod design_source;
pub mod app_files;
pub mod app_tests;
pub mod coverage;
pub mod page_shots;
pub mod photos;
pub mod illustrate;
pub mod tasks;
pub mod workflows;
pub mod streams;
pub mod linking;
pub mod links;
pub mod openapi;
pub mod lint;
pub mod live;
pub mod log_archive;
pub mod log_query;
pub mod mail;
pub mod markdown_pages;
pub mod media;
pub mod messages;
pub mod metrics;
pub mod mounts;
pub mod oauth;
pub mod projects;
pub mod proxy;
pub mod quota;
pub mod ratelimit;
pub mod guard;
pub mod realtime;
pub mod relay;
pub mod routes;
pub mod rpc;
pub mod offsite;
pub mod s3;
pub mod schema;
pub mod schema_sync;
pub mod seeds;
pub mod semantic;
pub mod server_link;
pub mod static_site;
pub mod storage;
pub mod subtle;
pub mod term;
pub mod wasm;
pub mod plugins;
pub mod plugin_calls;
pub mod plugin_registry;
pub mod changelog;
pub mod sync;
pub mod sys;
pub mod tailwind;
pub mod totp;
pub mod transpile;
pub mod ts_schema;
pub mod watch;
pub mod tsconfig_paths;
pub mod app_types;
pub mod vfs;
pub mod webapi;
pub mod worker;
pub mod ws;

use api::AppState;
use axum::Router;
use axum::routing::get;
use std::path::PathBuf;
use tower_http::cors::CorsLayer;
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;
use tower_http::trace::TraceLayer;

/// How the server is assembled, beyond the data it serves.
#[derive(Debug, Clone)]
pub struct Config {
    /// A directory of static files to serve at `/`, for hosting the frontend
    /// of the app this Sluurp instance backs. Absent means `/` redirects to
    /// the admin UI.
    pub public_dir: Option<PathBuf>,
    /// More frontends, each at `/<name>/`, over the same project. See
    /// `mounts`.
    pub mounts: Vec<(String, PathBuf)>,
    /// Serve whichever bundle this channel points at, instead of a directory.
    /// The pointer is read per request, so a promotion or rollback takes
    /// effect without a restart.
    pub channel: Option<String>,
    /// Route by hostname to whichever app claims it. Combines with `channel`,
    /// which then acts as the fallback for unclaimed hostnames.
    pub multi_app: bool,
    /// Watch that directory and update open pages as files change.
    pub hot_reload: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            public_dir: None,
            mounts: Vec::new(),
            channel: None,
            multi_app: false,
            hot_reload: true,
        }
    }
}

/// Holds the file watcher for as long as the server runs; dropping it stops
/// hot reload.
pub struct Running {
    pub router: Router,
}

/// The complete application: API, admin UI, an optional frontend, and the
/// layers around them.
pub fn app(state: AppState, config: Config) -> Router {
    serve(state, config).router
}

/// Build the application, returning the file watcher alongside it so the
/// caller can keep it alive.
pub fn serve(state: AppState, config: Config) -> Running {
    // The finished router, for what renders by asking the server itself.
    let router_cell = state.router.clone();
    // Views, functions and hooks fall back to this directory when no bundle
    // has them, which is what makes `serve --public app` a usable dev loop.
    let state = state
        .serving(config.public_dir.clone().filter(|d| d.is_dir()))
        .mounting(
            config
                .mounts
                .iter()
                .filter(|(_, dir)| dir.is_dir())
                .map(|(name, dir)| mounts::Mount {
                    name: name.clone(),
                    dir: dir.clone(),
                })
                .collect(),
        );
    let metrics = state.metrics.clone();
    let limiter = state.limiter.clone();
    let public = config.public_dir.clone().filter(|d| d.is_dir());
    // A served bundle is immutable, so hot reload only applies to a directory.
    let hot_reload = config.hot_reload && config.channel.is_none() && !config.multi_app;
    // Developing: what goes wrong in server code is told to the pages open on the host (see `dev`).
    dev::HOT_SERVED.store(hot_reload, std::sync::atomic::Ordering::Relaxed);
    if let Some(dir) = public.as_deref() {
        dev::served("", dir);
    }
    for m in state.mounts.iter() {
        dev::served(&format!("/{}", m.name), &m.dir);
    }
    // No app: no plugins to read.
    if public.is_none() {
        crate::vfs::loaded();
    }
    // The app's agents, at work in its project (see `agents`).
    if let Some(dir) = public.as_deref()
        && tokio::runtime::Handle::try_current().is_ok()
    {
        APP_READY.send_replace(false);
        // The app's data model first — `schema.json` inside the app or
        // beside it, added to and never taken from, as `sluurp schema apply`
        // does — so `serve --public` is all an app needs; then its agents,
        // whose collections are there by then.
        // And each mounted app's, whose data is in the same project.
        let mounted: Vec<(String, std::path::PathBuf)> = state
            .mounts
            .iter()
            .map(|m| (m.name.clone(), m.dir.clone()))
            .collect();
        crate::events::start_listening(&state.hub);
        let (state, dir) = (state.clone(), dir.to_path_buf());
        tokio::spawn(async move {
            let apps: Vec<_> = std::iter::once((String::new(), dir.clone())).chain(mounted.iter().cloned()).collect();
            ready_apps(&state.projects, &apps).await;
            if let Some(node) = crate::swarm::files::node() {
                let mut models = std::collections::BTreeMap::new();
                models.insert(String::new(), model_code(&dir, ""));
                for (name, other) in &mounted {
                    models.insert(name.clone(), model_code(other, name));
                }
                node.report(models).await;
            }
            apply_app_schema(&state, &dir, "").await;
            for (name, other) in &mounted {
                apply_app_schema(&state, other, name).await;
            }
            // Its collections, and its plugins', are there: what waited for them goes on.
            APP_READY.send_replace(true);
            agents::start(&state, crate::projects::DEFAULT_PROJECT, &dir);
            for (name, other) in &mounted {
                agents::start_for(&state, crate::projects::DEFAULT_PROJECT, other, name);
            }
            // The jobs that ask to run as the server starts, now that the
            // collections they write are there.
            crons::run_at_start(&state).await;
        });
    }
    // The scheduler, with the apps' folders known, so their `jobs/` are found.
    if tokio::runtime::Handle::try_current().is_ok() {
        crons::spawn(state.clone());
        tasks::start(state.clone());
    }
    let channel_state = api::ChannelState {
        projects: state.projects.clone(),
        apps: state.apps.clone(),
        channel: config.channel.clone().unwrap_or_default(),
    };
    // Kept, because the page layer needs the same state the API does: a
    // page runs a module with a database handle and the caller's identity.
    let for_pages = state.clone();
    let mut router = api::router(state).merge(admin::router());

    if config.channel.is_some() || config.multi_app {
        match &config.channel {
            Some(channel) => {
                tracing::info!(channel = %channel, "serving this channel by default")
            }
            None => tracing::info!("serving registered apps by hostname"),
        }
        let bundle_routes = Router::new()
            .route("/", get(api::serve_bundle_root))
            .route("/{*path}", get(api::serve_bundle))
            .with_state(channel_state);
        let router = router
            .merge(bundle_routes)
            .layer(axum::middleware::from_fn_with_state(
                limiter.clone(),
                ratelimit::enforce,
            ))
            .layer(axum::middleware::from_fn_with_state(
                metrics.clone(),
                metrics::track,
            ))
            // Scanners shut out before anything runs (and before the log).
            .layer(axum::middleware::from_fn(guard::layer))
            .layer(CorsLayer::permissive())
            .layer(TraceLayer::new_for_http());
        let _ = router_cell.set(router.clone());
        return Running { router };
    }

    // Each mounted frontend: its files, its TypeScript, its pages' import map
    // and name, and its server code kept from download — what the frontend at
    // `/` gets, under `/<name>/`. See `mounts`.
    for mount in for_pages.mounts.iter() {
        let dir = &mount.dir;
        tracing::info!(path = %dir.display(), at = %format!("/{}/", mount.name), "serving frontend");
        let index = dir.join("index.html");
        let files = Router::new()
            .fallback_service(ServeDir::new(dir).fallback(ServeFile::new(index)))
            // The app's stored plugins' files, from memory (see `vfs`).
            .layer(axum::middleware::from_fn_with_state((dir.to_path_buf(), format!("/{}", mount.name)), crate::vfs::serve_files))
            .layer(axum::middleware::from_fn(missing_files))
            .layer(axum::middleware::from_fn_with_state((dir.to_path_buf(), format!("/{}", mount.name)), unknown_pages))
            .layer(axum::middleware::from_fn(hide_dotfiles))
            .layer(SetResponseHeaderLayer::overriding(
                axum::http::header::CACHE_CONTROL,
                axum::http::HeaderValue::from_static("no-cache"),
            ))
            // Its own server-rendered pages, as the app at `/` has: `routes/`
            // of this directory, under `/<name>/`.
            .layer(axum::middleware::from_fn_with_state(
                for_pages.clone(),
                routes::layer,
            ))
            .layer(axum::middleware::from_fn_with_state(
                dir.to_path_buf(),
                refuse_server_code,
            ))
            // Every request here is this app's, whether or not the page said
            // so (see `mounts`): its routes, functions and pages are looked
            // for in its directory.
            .layer(axum::middleware::from_fn_with_state(
                mount.name.clone(),
                |axum::extract::State(name): axum::extract::State<String>,
                 mut request: axum::extract::Request,
                 next: axum::middleware::Next| async move {
                    if !request.headers().contains_key(mounts::HEADER)
                        && let Ok(value) = axum::http::HeaderValue::from_str(&name)
                    {
                        request.headers_mut().insert(mounts::HEADER, value);
                    }
                    next.run(request).await
                },
            ));
        router = router.nest_service(&format!("/{}", mount.name), files);
    }
    if !for_pages.mounts.is_empty() {
        let names: Vec<String> = for_pages.mounts.iter().map(|m| m.name.clone()).collect();
        router = router.layer(axum::middleware::from_fn(move |request, next| {
            to_trailing_slash(names.clone(), request, next)
        }));
    }

    router = match &public {
        Some(dir) => {
            tracing::info!(path = %dir.display(), "serving frontend at /");
            // The directory's i18n.json and the project's translations,
            // kept in step while it is served.
            tokio::spawn(i18n::keep_in_step(
                dir.clone(),
                for_pages.projects.clone(),
                for_pages.hub.clone(),
                String::new(),
            ));
            // Unknown paths fall back to the frontend's index so that a
            // single-page app can own its own routing.
            let index = dir.join("index.html");
            // An address no page has: the app's index only if it does not route by `#/` (only the
            // files' fallback, never the API or the mounts beside it).
            let service = Router::new()
                .fallback_service(ServeDir::new(dir).fallback(ServeFile::new(index)))
                .layer(axum::middleware::from_fn_with_state((dir.clone(), String::new()), unknown_pages))
                // The app's stored plugins' files, from memory (see `vfs`).
                .layer(axum::middleware::from_fn_with_state((dir.clone(), String::new()), crate::vfs::serve_files));
            router
                .fallback_service(service)
                // A missing module is a 404, not the app's page: `missing_files`.
                .layer(axum::middleware::from_fn(missing_files))
                // Dotfiles stay on disk: see `hide_dotfiles`.
                .layer(axum::middleware::from_fn(hide_dotfiles))
                // `--public` is the development loop, and a browser that
                // caches a module heuristically turns an edit into a mystery:
                // the file on disk is new, the server serves the new one, and
                // the page runs the old one because nothing told it not to.
                // `no-cache` still allows a conditional request, so an
                // unchanged file is answered with a 304 and no body.
                // Only where nothing said otherwise: a layer over the router
                // is over its routes too, and overriding made the libraries'
                // bundle and every module named by its content (`deps`,
                // `versions`) ask again on every reload, for nothing.
                // Inside the default below, which would otherwise have spoken first.
                .layer(SetResponseHeaderLayer::if_not_present(
                    axum::http::header::CACHE_CONTROL,
                    axum::http::HeaderValue::from_static("no-cache"),
                ))
                // A page, when one claims this path.
                //
                // Above the static service and above the single-page app's
                // catch-all, because those never decline: the order has to be
                // "a page if there is one, otherwise the files". Below the
                // HTML injection, so a rendered page gets the import map and
                // the islands runtime exactly as a static one does — which is
                // what lets a server-rendered page carry islands at all.
                .layer(axum::middleware::from_fn_with_state(
                    for_pages.clone(),
                    routes::layer,
                ))
                // Outside everything that reads a file: functions, views,
                // hooks, routes and jobs are the server's code, never a
                // download, and that includes the TypeScript layer compiling
                // one for the browser. See `bundles::SERVER_ONLY`.
                .layer(axum::middleware::from_fn_with_state(
                    dir.to_path_buf(),
                    refuse_server_code,
                ))
        }
        None => router
            .route("/", get(admin::root_redirect))
            .fallback(admin::not_found),
    };

    // Every app's translations — the one at `/`, each mounted one, the
    // dashboard — its file with what translators have published over it.
    // Outside the apps' own layers, so `/<mount>/i18n.json` and
    // `/_/i18n.json` are answered here too. See `i18n`.
    let router = router.layer(axum::middleware::from_fn_with_state(
        for_pages.clone(),
        i18n::serve_file,
    ));
    // Scripts and stylesheets with a fingerprint, and a 304 when the
    // browser already holds them. Outside every app's own layers, so
    // compiled modules, Sluurp's client and the dashboard's all get one.
    // A worker's modules with their bare imports resolved, as the page's
    // import map would; inside the fingerprint, so it is of what is sent.
    let router = router.layer(axum::middleware::from_fn_with_state(
        public.clone().map(std::sync::Arc::new),
        worker::layer,
    ));
    // Stylesheets minified in a release build, inside the ETag, so it is of what is sent.
    let router = router.layer(axum::middleware::from_fn(css_min::layer));
    let router = router.layer(axum::middleware::from_fn(etag::revalidate));
    // Headers every browser should get (see `security_headers`).
    let router = router.layer(axum::middleware::from_fn(security_headers));
    // Android's and Apple's app association files, from `apps.json` (see `app_links`).
    let router = router.layer(axum::middleware::from_fn_with_state(
        public.clone().map(std::sync::Arc::new),
        app_links::layer,
    ));
    let router = router.layer(axum::middleware::from_fn(until_ready));
    // Paths `proxy.json` sends to another server: outside everything, so a
    // path it names is the target's even where Sluurp has a route of its own.
    let router = router.layer(axum::middleware::from_fn_with_state(
        public.clone().map(std::sync::Arc::new),
        proxy::layer,
    ));
    // A mounted app's file and its rows kept in step too, and — in a debug
    // build run from its own tree, where the dashboard is read off disk —
    // the dashboard's.
    for mount in for_pages.mounts.iter() {
        tokio::spawn(i18n::keep_in_step(
            mount.dir.clone(),
            for_pages.projects.clone(),
            for_pages.hub.clone(),
            mount.name.clone(),
        ));
    }
    if cfg!(debug_assertions) {
        let admin = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("admin");
        if admin.join(i18n::FILE).is_file() {
            tokio::spawn(i18n::keep_in_step(
                admin,
                for_pages.projects.clone(),
                for_pages.hub.clone(),
                i18n::ADMIN.to_string(),
            ));
        }
    }

    let router = router
        // Inside the metrics layer, so a refused request is still counted
        // and logged: a flood of 429s is exactly what somebody looks for.
        .layer(axum::middleware::from_fn_with_state(
            limiter.clone(),
            ratelimit::enforce,
        ))
        .layer(axum::middleware::from_fn_with_state(
            metrics.clone(),
            metrics::track,
        ))
        // Scanners shut out before anything runs (and before the log).
        .layer(axum::middleware::from_fn(guard::layer))
        // The admin UI is same-origin, but app frontends served from elsewhere
        // are the normal case for a BaaS, so permissive CORS is the useful
        // default. Once deployments matter this becomes configurable.
        .layer(CorsLayer::permissive())
        // Compressed on the way out, outermost so it sees every response
        // whichever route produced it.
        //
        // This is the largest single saving available and it costs a line:
        // the client modules are 165 KB of JavaScript and 48 KB gzipped,
        // and the generated stylesheet compresses about as well. Brotli when
        // the browser offers it, gzip otherwise — decided per request from
        // `accept-encoding`, so nothing has to be stored twice.
        //
        // Minifying would come *after* this rather than instead of it, and
        // the interesting part is that it would still be worth it: the
        // comments in this codebase are long prose, which gzip cannot dedupe
        // away, so stripping them takes the compressed size down by a
        // further 40%.
        .layer(tower_http::compression::CompressionLayer::new())
        .layer(TraceLayer::new_for_http());

    let _ = router_cell.set(router.clone());
    // Each app's libraries bundled as the server starts, not at the first page.
    // Nothing is written into an app's folder: its editor reads Sluurp's packages (@sluurp/client, @sluurp/react) from
    // node_modules, as it reads any package's types (`sluurp types` still makes them for a folder that asks).
    if hot_reload {
        if let Some(own) = tsconfig_paths::own_tree() {
            tsconfig_paths::ensure(&own, "./tsconfig.paths.json");
            // Kept current: a module added to client/, or a name to the map.
            std::thread::spawn(move || {
                loop {
                    tsconfig_paths::write(&own);
                    std::thread::sleep(std::time::Duration::from_secs(2));
                }
            });
        }
    }
    Running {
        router,

    }
}

/// `/reports` to `/reports/`: a mounted frontend's pages refer to their
/// files relatively, and `./app.tsx` read from `/reports` is `/app.tsx`.
async fn to_trailing_slash(
    names: Vec<String>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let path = request.uri().path();
    if let Some(name) = path.strip_prefix('/')
        && names.iter().any(|n| n == name)
    {
        let query = request
            .uri()
            .query()
            .map(|q| format!("?{q}"))
            .unwrap_or_default();
        return axum::response::IntoResponse::into_response(axum::response::Redirect::permanent(
            &format!("{path}/{query}"),
        ));
    }
    next.run(request).await
}

/// 404 for a request inside an app's server-only directories.
async fn refuse_server_code(
    axum::extract::State(dir): axum::extract::State<std::path::PathBuf>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::response::IntoResponse;
    let path = request.uri().path().to_string();
    if bundles::is_server_only(&path) && !client_route(&dir, &path) {
        return axum::http::StatusCode::NOT_FOUND.into_response();
    }
    let code = transpile::is_typescript(&path) || transpile::is_javascript(&path);
    // A module of the app's with server functions, asked for as a file: sent as the app's bundles have it, each
    // `"use server"` body a call, never the body itself.
    if code && matches!(*request.method(), axum::http::Method::GET | axum::http::Method::HEAD) {
        let rel = path.trim_start_matches('/');
        let safe = !rel.split('/').any(|p| p.is_empty() || p == "." || p == ".." || p.contains('%') || p.contains('\\'));
        if safe && let Ok(source) = std::fs::read_to_string(dir.join(rel)) && rpc::maybe(&source) {
            return (
                [(axum::http::header::CONTENT_TYPE, "text/javascript; charset=utf-8"), (axum::http::header::CACHE_CONTROL, "no-cache")],
                rpc::for_browser(&source, rel),
            )
                .into_response();
        }
    }
    let mut response = next.run(request).await;
    // TypeScript is code, not the MPEG video `.ts` also names.
    if transpile::is_typescript(&path) && response.status().is_success() {
        response.headers_mut().insert(axum::http::header::CONTENT_TYPE, axum::http::HeaderValue::from_static("text/javascript; charset=utf-8"));
    }
    response
}

/// A route that begins with `"use client"` is the one file under the
/// server's own directories the browser may have: it asked to be, and its
/// `"use server"` bodies are left out of what it is sent (see `rpc`).
fn client_route(dir: &std::path::Path, path: &str) -> bool {
    let rel = path.trim_start_matches('/');
    let Some(rest) = rel.strip_prefix("routes/") else {
        return false;
    };
    if rest
        .split('/')
        .any(|p| p.is_empty() || p == "." || p == ".." || p.contains('%'))
        || ![".tsx", ".ts", ".jsx", ".js"]
            .iter()
            .any(|e| rest.ends_with(e))
    {
        return false;
    }
    std::fs::read_to_string(dir.join(rel)).is_ok_and(|s| rpc::uses_client(&s))
}

/// Apply the served app's `schema.json` (inside its directory, else beside
/// it) to the default project: new collections and fields added, nothing
/// dropped. Said in the log when it changes something; a file that is not
/// an import document is said too, and otherwise left alone.
/// Whether the app's schema and its plugins' migrations are applied, as the server starts: until then the API waits
/// (`until_ready`), so a request the moment the server listens finds the collections it names.
static APP_READY: std::sync::LazyLock<tokio::sync::watch::Sender<bool>> = std::sync::LazyLock::new(|| tokio::sync::watch::channel(true).0);

/// A request to the API held until the app's collections are there (`APP_READY`); the health check answers at once.
/// A minute is the most anybody waits: then 503, to be asked again (a swarm's node waiting for the leader to make
/// the data model its code is for, during an upgrade, never answers against the model before it).
async fn until_ready(request: axum::extract::Request, next: axum::middleware::Next) -> axum::response::Response {
    use axum::response::IntoResponse;
    let path = request.uri().path();
    // In a swarm, a node whose code is not for the agreed data model (older than it, mid-upgrade) serves no API:
    // old code never writes to a migrated database. Requests reach it only directly; DNS leaves it out.
    if path.starts_with("/api/") && path != "/api/health" && APP_READY.borrow().clone()
        && let Some(node) = crate::swarm::files::node()
        && !node.in_step(node.identity.id)
    {
        return (
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            [(axum::http::header::RETRY_AFTER, "5")],
            axum::Json(serde_json::json!({ "status": 503, "message": "this server's code is not for the data model the swarm agreed: it is being upgraded" })),
        )
            .into_response();
    }
    // The changelog is a file, not data: readable while the data model is made, for the page to show what is new.
    if !*APP_READY.borrow() && path.starts_with("/api/") && path != "/api/health" && path != "/api/app/changelog" {
        let mut ready = APP_READY.subscribe();
        if !matches!(tokio::time::timeout(std::time::Duration::from_secs(60), ready.wait_for(|r| *r)).await, Ok(Ok(_))) {
            return (
                axum::http::StatusCode::SERVICE_UNAVAILABLE,
                [(axum::http::header::RETRY_AFTER, "5")],
                axum::Json(serde_json::json!({ "status": 503, "message": "this server is not ready yet: its data model is being made" })),
            )
                .into_response();
        }
    }
    next.run(request).await
}

/// The apps' plugins made ready, as a server does before the host bundles them: taken from the store (on every node of
/// a swarm alike) before their migrations run.
/// `sluurp build` does the same (`prepare`), so it bundles what the server would.
pub async fn ready_apps(projects: &crate::projects::Projects, apps: &[(String, PathBuf)]) {
    if let Ok(db) = projects.get(crate::projects::DEFAULT_PROJECT).await {
        for (name, root) in apps {
            if let Err(e) = crate::plugin_registry::take_in(root, name, db.clone()).await {
                tracing::warn!(app = %name, "the app's plugins: {e:#}");
            }
        }
    }
    crate::vfs::loaded();
}

pub async fn apply_app_schema(state: &api::AppState, dir: &std::path::Path, app: &str) {
    // In a swarm the leader alone changes the data model, and its changes reach every node through the log; a
    // follower waits until the leader has made the model its own code is for (see `model_code`), so it never
    // serves code against a model it does not know. One with newer code waits for the leader to take it.
    let Some(node) = crate::swarm::files::node() else { return run_app_schema(state, dir, app).await.unwrap_or(()) };
    let code = model_code(dir, app);
    let key = format!("migrated@{app}");
    let mut said = false;
    loop {
        // Leading, and writing: caught up with the log, followed by a majority.
        if crate::swarm::data::leading() {
            if run_app_schema(state, dir, app).await.is_some() {
                if let Err(e) = node.write(crate::swarm::Request::Set { key: key.clone(), value: serde_json::json!(code) }).await {
                    tracing::error!("the data model could not be agreed: {e:#}");
                }
            }
            return;
        }
        if node.store.machine().config.get(&key).and_then(|v| v.as_str()) == Some(code.as_str()) {
            return;
        }
        if !said {
            tracing::info!(app, "waiting for the leader to make the data model this code is for");
            said = true;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
}

/// What an app's data model is made from, as one fingerprint: its `schema.json`, its routes (which may say their
/// own data), its migrations and its plugins'. Nodes with the same fingerprint expect the same model.
pub fn model_code(dir: &std::path::Path, app: &str) -> String {
    use sha2::Digest;
    let mut h = sha2::Sha256::new();
    let mut folders: Vec<PathBuf> = plugin_migrations_of(dir).into_iter().map(|(d, _)| d).collect();
    folders.extend(migrations_of(dir, app).map(|(d, _)| d));
    folders.push(dir.join(routes::DIRECTORY));
    let mut files: Vec<PathBuf> = [dir.join("schema.json"), dir.parent().map(|p| p.join("schema.json")).unwrap_or_default()].into_iter().filter(|f| f.is_file()).take(1).collect();
    while let Some(d) = folders.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            if e.path().is_dir() {
                folders.push(e.path());
            } else {
                files.push(e.path());
            }
        }
    }
    // Named from the app's folder (`../` beside it), so the same app in folders of other names agrees.
    let name = |f: &PathBuf| match (f.strip_prefix(dir), dir.parent().and_then(|p| f.strip_prefix(p).ok())) {
        (Ok(inside), _) => inside.to_string_lossy().replace('\\', "/"),
        (_, Some(beside)) => format!("../{}", beside.to_string_lossy().replace('\\', "/")),
        _ => f.to_string_lossy().replace('\\', "/"),
    };
    let mut named: Vec<(String, PathBuf)> = files.into_iter().map(|f| (name(&f), f)).collect();
    named.sort();
    for (name, f) in named {
        h.update(name.as_bytes());
        h.update(std::fs::read(&f).unwrap_or_default());
    }
    data_encoding::HEXLOWER.encode(&h.finalize()[..16])
}

/// The app's data model made: its `schema.json`, its plugins' packages checked, then its migrations. `None` when
/// they stopped on an error.
async fn run_app_schema(state: &api::AppState, dir: &std::path::Path, app: &str) -> Option<()> {
    apply_schema_file(state, dir).await;
    // What its plugins name in "deps" and its package.json does not: said, as importing them would fail.
    let plugins = plugin_registry::deps_of(dir);
    if !plugins.is_empty() {
        match plugin_registry::missing_packages(dir, &plugins) {
            Ok(specs) => {
                for spec in specs {
                    tracing::warn!("a plugin needs {spec}: `sluurp bun add {spec}` adds it");
                }
            }
            Err(e) => tracing::warn!("the plugins' packages: {e}"),
        }
    }
    // Then its migrations, if it has them (see `app_migrations`): its plugins' first, which the app's
    // may build on, then its own, inside the app or beside it — shared by the apps in one repository,
    // and run once for them all.
    let mut all = plugin_migrations_of(dir);
    all.extend(migrations_of(dir, app));
    if all.is_empty() {
        return Some(());
    }
    let db = match state.projects.get(crate::projects::DEFAULT_PROJECT).await {
        Ok(db) => db,
        Err(e) => {
            tracing::error!("migrations not run: {e}");
            return None;
        }
    };
    for (migrations, key) in all {
        let snapshot = backups::new_dir(&state.projects, &state.sys, "migration")
            .1
            .join(format!("{}.db", crate::projects::DEFAULT_PROJECT));
        match app_migrations::run(db.clone(), &key, &migrations, &state.sys, false, Some(snapshot), Some(dir)).await {
            Ok(report) if !report.applied.is_empty() => {
                tracing::info!(applied = ?report.applied, of = %key, "migrations run")
            }
            Ok(_) => {}
            Err(e) => {
                tracing::error!("migrations stopped ({key}): {e}");
                return None;
            }
        }
    }
    move_payments(db.as_ref()).await;
    move_pins(db.as_ref()).await;
    Some(())
}

/// Whether a table of before is in this database (one made after it never had it).
async fn old_table(db: &dyn storage::Storage, name: &str) -> bool {
    db.sql_rows("SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1", vec![serde_json::json!(name)]).await.is_ok_and(|r| !r.is_empty())
}

/// Payments kept by Sluurp before the payments plugin, moved once into its ledger where an app has the plugin.
async fn move_payments(db: &dyn storage::Storage) {
    if db.get_collection("_payments").await.is_err() || !old_table(db, "__payments").await {
        return;
    }
    let steps = vec![
        (
            "INSERT OR IGNORE INTO \"_payments\" (id, created_at, updated_at, payee, account, invoice, amount_cents, currency, date, method, \
               description, purpose, provider, provider_id, status, by, ref) \
             SELECT id, created_at, created_at, issuer, account, invoice, amount_cents, currency, date, method, reference, purpose, provider, \
               provider_id, status, created_by, ref FROM __payments"
                .to_string(),
            vec![],
        ),
        ("DELETE FROM __payments".to_string(), vec![]),
    ];
    if let Err(e) = db.sql_batch(steps).await {
        tracing::warn!("payments not moved to the payments plugin: {e}");
    }
}

/// Pins kept by Sluurp before the pins plugin, moved once into its collection where an app has the plugin.
async fn move_pins(db: &dyn storage::Storage) {
    if db.get_collection("_pins").await.is_err() || !old_table(db, "__pins").await {
        return;
    }
    let steps = vec![
        (
            "INSERT OR IGNORE INTO \"_pins\" (id, created_at, updated_at, person, kind, ref, position, folder, label, icon) \
             SELECT lower(hex(randomblob(8))), created_at, created_at, person, kind, ref, position, folder, label, icon FROM __pins WHERE pinned = 1 OR kind = '_'"
                .to_string(),
            vec![],
        ),
        ("DELETE FROM __pins".to_string(), vec![]),
    ];
    if let Err(e) = db.sql_batch(steps).await {
        tracing::warn!("pins not moved to the pins plugin: {e}");
    }
}

/// Each plugin's migrations, `plugins/<name>/migrations/`, recorded under `plugin:<name>`.
pub fn plugin_migrations_of(dir: &std::path::Path) -> Vec<(PathBuf, String)> {
    let entries: Vec<_> = crate::vfs::read_dir(&dir.join("plugins"))
        .into_iter()
        .filter(|e| e.is_dir() && crate::plugin_calls::active(dir, &e.file_name().to_string_lossy()))
        .collect();
    // Each installed plugin's collections are managed (`_<plugin>…`), whether or not it has migrations.
    for e in &entries {
        crate::schema::allow_plugin(&e.file_name().to_string_lossy());
    }
    let mut out: Vec<(PathBuf, String)> = entries
        .into_iter()
        .filter(|e| crate::vfs::is_dir(&e.path().join("migrations")))
        .map(|e| (e.path().join("migrations"), format!("plugin:{}", e.file_name().to_string_lossy())))
        .collect();
    out.sort();
    out
}

/// Where an app's migrations are, and what they are recorded under: its own
/// `migrations/` (under its name), or one beside it, shared by the apps of
/// one repository (under `shared`, so it runs once for them all).
pub fn migrations_of(dir: &std::path::Path, app: &str) -> Option<(PathBuf, String)> {
    if dir.join("migrations").is_dir() {
        Some((dir.join("migrations"), app.to_string()))
    } else {
        dir.parent()
            .map(|p| p.join("migrations"))
            .filter(|m| m.is_dir())
            .map(|m| (m, "shared".to_string()))
    }
}

/// An app's `schema.json`: its collections.
async fn apply_schema_file(state: &api::AppState, dir: &std::path::Path) {
    let mut collections = Vec::new();
    let mut from = Vec::new();
    if let Some(file) = [
        dir.join("schema.json"),
        dir.parent()
            .map(|p| p.join("schema.json"))
            .unwrap_or_default(),
    ]
    .into_iter()
    .find(|f| f.is_file())
    {
        match std::fs::read_to_string(&file)
            .map_err(|e| e.to_string())
            .and_then(|t| serde_json::from_str::<api::ImportDoc>(&t).map_err(|e| e.to_string()))
        {
            Ok(doc) => collections.extend(doc.collections),
            Err(e) => tracing::warn!(file = %file.display(), "not applied: {e}"),
        }
        from.push(file.display().to_string());
    }
    // And what a route says of its own data (see `inline_schema`).
    let mut routes = Vec::new();
    let mut stack = vec![dir.join(routes::DIRECTORY)];
    while let Some(d) = stack.pop() {
        for entry in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            let p = entry.path();
            if p.is_dir() {
                stack.push(p);
            } else if p
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e, "tsx" | "ts" | "jsx" | "js"))
            {
                routes.push(p);
            }
        }
    }
    routes.sort();
    for file in routes {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        let said = inline_schema::collections(&text, &file.to_string_lossy());
        if said.is_empty() {
            continue;
        }
        match serde_json::from_value::<api::ImportDoc>(serde_json::json!({ "collections": said })) {
            Ok(doc) => collections.extend(doc.collections),
            Err(e) => tracing::warn!(file = %file.display(), "schema not applied: {e}"),
        }
        from.push(file.display().to_string());
    }
    if collections.is_empty() {
        return;
    }
    let file = from.join(", ");
    let db = match state.projects.get(crate::projects::DEFAULT_PROJECT).await {
        Ok(db) => db,
        Err(e) => return tracing::warn!("schema not applied: {e}"),
    };
    match schema_sync::apply(db.as_ref(), collections, false).await {
        Ok(plan) => {
            if !plan.changes.is_empty() {
                let said = schema_sync::describe(&plan, false);
                tracing::info!(file = %file, "schema applied\n{said}");
            }
        }
        Err(e) => tracing::warn!(file = %file, "schema not applied: {e}"),
    }
}

/// A served folder's dotfiles are not served: `.env`, `.git/`, an editor's
/// settings — what sits beside an app's files without being one. A path
/// with any segment starting with a dot is answered 404, as if it were not
/// there, except `/.well-known/`, which the web expects to find (certificate
/// challenges, app links). Caddy leaves this to a `hide` list; a secret in a
/// `.env` should not depend on somebody remembering to write one.
/// A file asked for by name that is not there is not there: a 404, not the
/// app's `index.html`, which is for a single-page app's own routes. Otherwise
/// a module deleted while a page had it answers 200 with HTML, the browser
/// cannot run it, and the error names the wrong thing.
/// What a browser is told on every response, as MDN's guide to web attacks
/// advises, where it cannot break an app:
///
/// - `X-Content-Type-Options: nosniff`: a file is what its type says, so an
///   upload served as a picture is never run as a script;
/// - `Referrer-Policy: strict-origin-when-cross-origin`: another site learns
///   which site a visitor came from, never the page (with its ids);
/// - `X-Frame-Options: SAMEORIGIN` for the admin: nobody else's page can lay
///   it under theirs and have an administrator click through it
///   (clickjacking). An app's own pages may be framed, as an app decides.
///
/// Set only where the response did not already say otherwise.
async fn security_headers(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    use axum::http::{HeaderValue, header};
    // Over HTTPS, directly or behind a proxy that says so.
    let https = request.uri().scheme_str() == Some("https")
        || request
            .headers()
            .get("x-forwarded-proto")
            .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"https"));
    let path = request.uri().path().to_string();
    let mut response = next.run(request).await;
    let html = response
        .headers()
        .get(header::CONTENT_TYPE)
        .is_some_and(|v| v.as_bytes().starts_with(b"text/html"));
    let headers = response.headers_mut();
    // Where a page may connect, said to the browser (Chrome's connection allowlists; see `connections`).
    if html {
        for (name, value) in crate::connections::headers_for(&path) {
            if let Ok(v) = HeaderValue::from_str(&value) {
                headers.entry(name).or_insert(v);
            }
        }
    }
    headers
        .entry(header::X_CONTENT_TYPE_OPTIONS)
        .or_insert(HeaderValue::from_static("nosniff"));
    headers
        .entry(header::REFERRER_POLICY)
        .or_insert(HeaderValue::from_static("strict-origin-when-cross-origin"));
    // No page is framed by another site — the admin, or an app's — so none
    // can be laid under a decoy and clicked through (clickjacking). A page
    // that means to be embedded says so with a header of its own.
    if html {
        headers
            .entry(header::X_FRAME_OPTIONS)
            .or_insert(HeaderValue::from_static("SAMEORIGIN"));
        headers
            .entry(header::CONTENT_SECURITY_POLICY)
            .or_insert(HeaderValue::from_static("frame-ancestors 'self'"));
    }
    // Once reached over HTTPS, only ever over HTTPS: a network in between
    // cannot turn the next visit back into plain HTTP.
    if https {
        headers
            .entry(header::STRICT_TRANSPORT_SECURITY)
            .or_insert(HeaderValue::from_static("max-age=31536000"));
    }
    response
}

/// An address that is neither a file nor a route: the app's `index.html`
/// as before, so an app that routes by path shows its own page there; a 404
/// when the app routes by `#/` (it listens for `hashchange`), since it has
/// nothing at `/unicorn` and showing its home there hides the typo.
async fn unknown_pages(
    axum::extract::State((dir, mount)): axum::extract::State<(PathBuf, String)>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    // Within a mount, the path past its `/<name>`.
    let full = request.uri().path().to_string();
    let path = match full.strip_prefix(mount.as_str()) {
        Some(rest) if !mount.is_empty() => if rest.is_empty() { "/".to_string() } else { rest.to_string() },
        _ => full.clone(),
    };
    let page = request.method() == axum::http::Method::GET
        && path != "/"
        && !path.rsplit('/').next().unwrap_or("").contains('.');
    let missing = page && !dir.join(path.trim_start_matches('/')).exists();
    if missing && routes_by_hash(&dir) {
        return axum::response::IntoResponse::into_response((
            axum::http::StatusCode::NOT_FOUND,
            axum::response::Html(routes::plain_document("Page not found", &routes::not_found_body(&full))),
        ));
    }
    next.run(request).await
}

/// Whether an app's own code routes by `#/`, looked at once a minute at most.
fn routes_by_hash(dir: &std::path::Path) -> bool {
    use std::collections::HashMap;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};
    static SEEN: std::sync::LazyLock<Mutex<HashMap<PathBuf, (Instant, bool)>>> = std::sync::LazyLock::new(Default::default);
    if let Some((at, yes)) = SEEN.lock().unwrap().get(dir)
        && at.elapsed() < Duration::from_secs(60)
    {
        return *yes;
    }
    fn look(dir: &std::path::Path, depth: u8) -> bool {
        let Ok(entries) = std::fs::read_dir(dir) else { return false };
        entries.flatten().any(|e| {
            let name = e.file_name().to_string_lossy().to_string();
            let path = e.path();
            if path.is_dir() {
                // Sluurp's own copies, packages, vendored code and plugins are not the app's routing.
                depth < 6 && !name.starts_with(['.', '_']) && !["node_modules", "vendor", "plugins", "admin", "dist"].contains(&name.as_str()) && look(&path, depth + 1)
            } else {
                [".ts", ".tsx", ".js", ".jsx", ".mjs", ".vue", ".svelte"].iter().any(|x| name.ends_with(x))
                    && std::fs::read_to_string(&path).is_ok_and(|text| text.contains("hashchange"))
            }
        })
    }
    let yes = look(dir, 0);
    SEEN.lock().unwrap().insert(dir.to_path_buf(), (Instant::now(), yes));
    yes
}

async fn missing_files(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    const FILES: [&str; 19] = [
        "js", "mjs", "ts", "tsx", "jsx", "mts", "css", "json", "map", "wasm", "png", "jpg", "jpeg",
        "gif", "svg", "webp", "ico", "woff", "woff2",
    ];
    let named = request
        .uri()
        .path()
        .rsplit('/')
        .next()
        .and_then(|last| last.rsplit_once('.'))
        .is_some_and(|(_, ext)| FILES.contains(&ext.to_ascii_lowercase().as_str()));
    let response = next.run(request).await;
    let html = response
        .headers()
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.starts_with("text/html"));
    if named && html {
        return axum::response::IntoResponse::into_response(axum::http::StatusCode::NOT_FOUND);
    }
    response
}

async fn hide_dotfiles(
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> axum::response::Response {
    let path = request.uri().path();
    // Decoded, so `%2eenv` is not a way round it.
    let decoded = crate::bundles::percent_decoded(path);
    let hidden = decoded
        .split(['/', '\\'])
        .enumerate()
        // `.modules` is vendored code (see `npm_source`), meant to be served.
        .any(|(i, part)| {
            part.starts_with('.') && !(i == 1 && part == ".well-known") && part != ".modules"
        });
    if hidden {
        return axum::response::IntoResponse::into_response(axum::http::StatusCode::NOT_FOUND);
    }
    next.run(request).await
}
