//! The command line: what `sluurp` does when it is run (src/main.rs runs it).

use anyhow::Context;
use clap::{Parser, Subcommand};
use crate::api::{self, AppState};
use crate::projects::{DEFAULT_PROJECT, Projects};
use crate::sys::Sys;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Parser)]
#[command(name = "sluurp", version, about = "An open source backend in one file", disable_version_flag = true)]
struct Cli {
    /// Print the version: `-v` or `--version`.
    #[arg(short = 'v', long = "version", action = clap::ArgAction::Version)]
    version: Option<bool>,

    /// Directory holding one SQLite file per project.
    #[arg(long, global = true, default_value = "sluurp_data")]
    dir: PathBuf,

    /// Where a compiled app should listen.
    ///
    /// Left out, it takes 127.0.0.1 and the first free port from 8080 — so
    /// running the binary serves it to the machine it is on and nowhere
    /// else. Reaching it from elsewhere means saying so:
    ///
    ///     ./myapp --listen 0.0.0.0:8080
    ///
    /// Which is the right way round. Exposing something is a decision, and a
    /// default that made it for you is a default nobody remembers agreeing
    /// to.
    #[arg(long, global = true)]
    listen: Option<String>,

    /// The port to listen on, keeping the address's host: `--port 3000`.
    #[arg(long, global = true)]
    port: Option<u16>,

    /// The host to listen on, keeping the address's port: `--host 0.0.0.0`
    /// to be reached from other machines.
    #[arg(long, global = true)]
    host: Option<String>,

    /// Do not open a browser, or a window, when a compiled app starts.
    #[arg(long, global = true)]
    no_browser: bool,

    /// Show a compiled app in a browser rather than in a window of its own.
    #[arg(long, global = true)]
    browser: bool,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum PluginCommand {
    /// Install plugins and what they require: `peppol`, `peppol@^1`, `owner/repo:name@1.2.0`.
    Add { specs: Vec<String> },
    /// Install what the app's package.json names and this server's store does not have yet (a checkout, a new server).
    Install,
    /// Take plugins out, and what only they needed; refused while another needs one, unless --force.
    Remove {
        names: Vec<String>,
        #[arg(long)]
        force: bool,
    },
    /// Each plugin (or those named) to the newest version its range allows.
    Update { names: Vec<String> },
    /// What is installed, and what the registries have.
    List,
    /// The registries this app takes plugins from besides Sluurp's own: `add owner/repo`, `remove owner/repo`.
    Registry {
        /// add, remove or list.
        action: String,
        repo: Option<String>,
    },
    /// Make a plugin's folder in a registry checkout of your own.
    New {
        name: String,
        #[arg(long, default_value = ".")]
        registry: PathBuf,
    },
    /// Release a plugin from a registry checkout: its version and checksums in index.json, committed and tagged.
    /// A commercial plugin (a price, or sealed) is released from its source folder, sealed: --source DIR.
    Release {
        name: String,
        #[arg(long, default_value = ".")]
        registry: PathBuf,
        #[arg(long)]
        source: Option<PathBuf>,
    },
}

#[derive(Subcommand)]
enum ClusterCommand {
    /// Make a new cluster of this node alone, and print the token other nodes join with (`sluurp serve
    /// --join <token>`). The cluster is made when the server next starts.
    Init {
        /// Where other nodes reach this one's cluster port: `host:port` (7946 unless said).
        #[arg(long = "cluster-addr")]
        cluster_addr: String,
        /// Where the cluster port listens, when not the same (`0.0.0.0:7946` behind NAT or in a container).
        #[arg(long = "cluster-listen")]
        cluster_listen: Option<String>,
        /// This node's name; the machine's by default.
        #[arg(long)]
        name: Option<String>,
        /// What fails together with this node (a rack, a data centre, a cloud zone).
        #[arg(long, default_value = "")]
        zone: String,
    },
    /// The nodes, their roles, and how far behind each is, from the server running on this data directory.
    Status,
    /// A join token for this cluster, now.
    Token,
    /// This node takes the lead from the current leader, now: before that one is restarted (a rolling deploy).
    Lead,
    /// This node leaves the cluster, handing the lead on first if it has it; then it can be stopped. Its
    /// data folder stays as it was.
    Leave,
    /// A new release takes over from the node running on this data directory, with no downtime and no write
    /// lost: a fresh data folder joins (copying the data), `--start` starts the release on it, it takes the lead
    /// and makes its data model, then the old node leaves and `--stop-old` stops it. A failure before the
    /// handover rolls back: the new node is taken out and `--stop` stops it.
    Upgrade {
        /// The new node's data folder: fresh.
        #[arg(long)]
        next: std::path::PathBuf,
        /// Where the new node's cluster port is reached: `host:port`.
        #[arg(long = "cluster-addr")]
        cluster_addr: String,
        /// Where the new node takes web requests: `host:port`.
        #[arg(long)]
        web: String,
        /// Shell command that starts the new release on `--next` (`sluurp --dir <next> serve ...`, a systemd unit).
        #[arg(long)]
        start: String,
        /// Shell command that stops the new release, for a rollback.
        #[arg(long)]
        stop: Option<String>,
        /// Shell command that stops the old node once it has left.
        #[arg(long = "stop-old")]
        stop_old: Option<String>,
        /// A path the new release must answer (2xx) once it leads.
        #[arg(long, default_value = "/api/health")]
        check: String,
        /// The new node's name; the machine's by default.
        #[arg(long)]
        name: Option<String>,
        /// How long each step may take, in seconds.
        #[arg(long, default_value_t = 300)]
        timeout: u64,
    },
}

#[derive(Subcommand)]
enum EnvCommand {
    /// Encrypt each `DEC(value)` in .env files into `ENC(…)`, in place.
    Encrypt { files: Vec<PathBuf> },
    /// One value encrypted, printed as `ENC(…)` to paste into a .env file.
    Enc { value: String },
    /// One `ENC(…)` value opened with this machine's master key, printed.
    Dec { value: String },
    /// After a new SLUURP_MASTER_KEY (the old one as SLUURP_MASTER_KEY_OLD): every ENC(…) made with the
    /// old key encrypted again with the new one, in these .env files and in the values the admin keeps.
    Rotate { files: Vec<PathBuf> },
}

#[derive(Subcommand)]
enum OutboundCommand {
    /// The rules, each script's learned hosts, and whether Only these is on.
    List,
    /// Add rules (`@@||api.stripe.com^`, `||ads.example.com^`, …).
    Add { rules: Vec<String> },
    /// Take rules away, as written.
    Remove { rules: Vec<String> },
    /// Only these on or off: each script may then reach only the hosts it was seen reaching, or a rule allows.
    Only { on: String },
    /// Whether a script may fetch a host now, and why.
    Check { host: String, #[arg(long, default_value = "")] script: String },
}

#[derive(Subcommand)]
enum Command {
    /// A new app in a folder of its own: pages, a live list, an endpoint, a collection, the kit; its packages installed.
    Create {
        /// Its folder (asked for when left out).
        name: Option<String>,
        /// Leave its packages to install later (`sluurp bun install`).
        #[arg(long)]
        no_install: bool,
    },
    /// Start the HTTP server and admin UI.
    Serve {
        #[arg(long, default_value = "127.0.0.1:8090")]
        addr: String,
        /// A frontend to serve: `DIR` at `/`, or `NAME=DIR` at `/NAME/`.
        ///
        /// Repeatable, so one process serves several frontends over the
        /// same project: `--public app --public reports=reports` serves the
        /// app at `/` and the reports at `/reports/`, with one database,
        /// one set of users and one sign-in between them.
        ///
        /// A repository's URL works too, a folder in it after it and a branch
        /// at the end (`https://github.com/owner/repo/app@v2`): it is cloned
        /// into the current folder, one commit deep, or its clone brought up
        /// to date, and served.
        #[arg(long)]
        public: Vec<String>,
        /// Serve whichever bundle this channel points at, instead of a
        /// directory. Promotions and rollbacks take effect without a restart.
        #[arg(long)]
        channel: Option<String>,
        /// Serve every registered app, choosing by the request's hostname.
        #[arg(long)]
        apps: bool,
        /// Do not watch the frontend directory for changes.
        #[arg(long)]
        no_hot_reload: bool,
        /// Sign the admin in as the first superuser, without a password, from
        /// this machine only. For development; never on a server others reach.
        #[arg(long)]
        admin_auto_login: bool,
        /// A host server code's `fetch` may reach though it is on this machine
        /// or the private network: `localhost`, `db.internal`, or
        /// `*.internal` for every name under it. Repeat it, or give several
        /// separated by commas. `SLUURP_FETCH_ALLOW` says the same.
        #[arg(long = "fetch-allow", value_delimiter = ',')]
        fetch_allow: Vec<String>,
        /// Which environment this is — development, test, acc, production, or
        /// any name — for the app's `.env.<name>` files and its settings in
        /// the admin. `SLUURP_ENV` says the same. Without either: development
        /// while developing, production otherwise.
        #[arg(long)]
        env: Option<String>,
        /// Where other nodes can reach this one, as a URL.
        ///
        /// A live view is stateful: its session belongs to the node that made
        /// it. Behind a load balancer, give each node an address here and a
        /// request that lands on the wrong one is passed along rather than
        /// refused. Without it, each node keeps its own sessions and the
        /// balancer must be configured for cookie affinity.
        #[arg(long)]
        advertise: Option<String>,
        /// A name for this node. Defaults to a random one per process.
        #[arg(long)]
        node_id: Option<String>,
        /// Listen for events over UDP: each datagram a map of name, data and
        /// app, in JSON, MessagePack or CBOR (see `sluurp emit`). Given with
        /// no address, 127.0.0.1:9900 — this machine only.
        #[arg(long, num_args = 0..=1, default_missing_value = crate::events::DEFAULT_UDP)]
        events: Option<String>,
        /// Use another SQLite database where it is, as NAME=PATH: each of
        /// its tables a collection, NAME_table, read and written in place.
        /// Nothing is added to the file. May be given more than once.
        #[arg(long, value_name = "NAME=PATH")]
        attach: Vec<String>,
        /// Join a cluster with the token `sluurp cluster init` printed, the first time this data directory
        /// starts; later starts are in the cluster already. `SLUURP_JOIN` says the same.
        #[arg(long, env = "SLUURP_JOIN")]
        join: Option<String>,
        /// Where other nodes reach this node's cluster port, when joining: `host:port`.
        #[arg(long = "cluster-addr", env = "SLUURP_CLUSTER_ADDR")]
        cluster_addr: Option<String>,
        /// Where the cluster port listens, when not the same as --cluster-addr.
        #[arg(long = "cluster-listen", env = "SLUURP_CLUSTER_LISTEN")]
        cluster_listen: Option<String>,
        /// What fails together with this node, when joining.
        #[arg(long, env = "SLUURP_ZONE", default_value = "")]
        zone: String,
        /// In a swarm: answer DNS on this UDP address with the nodes that take requests now, for a
        /// load balancer in front (Caddy's `dynamic a`, HAProxy, Traefik). `SLUURP_DNS` says the same.
        #[arg(long, env = "SLUURP_DNS")]
        dns: Option<String>,
    },
    /// Build the app as static files, for GitHub Pages or any file host:
    /// pages rendered on the server, islands still alive in the browser. Takes
    /// `--public` as `serve` does; what needs the server (the API, sync,
    /// server functions) is left out.
    Static {
        /// The frontend at `/`, and others as NAME=DIR, as for `serve`: a
        /// folder, or a repository's URL.
        #[arg(long)]
        public: Vec<String>,
        /// Where the files go.
        #[arg(long, default_value = "dist")]
        out: PathBuf,
        /// The folder the site is served from, when not the root: `/<repo>/`
        /// for a project's GitHub Pages.
        #[arg(long, default_value = "/")]
        base: String,
        /// Read the app from a server already running it (the Bun host's, which
        /// renders its pages) instead of one started here.
        #[arg(long, hide = true)]
        from: Option<String>,
    },
    /// Run an app's migrations (its `migrations/`, or the one beside it), as
    /// the server does when it starts; `--plan` only says what would run.
    Migrate {
        /// The app: a folder, or a repository's URL, as for `serve --public`.
        public: String,
        /// Say what would run, and run nothing.
        #[arg(long)]
        plan: bool,
        /// The database already has what the files up to this version make
        /// (V14): record them as run, without running them; later ones run.
        #[arg(long, value_name = "VERSION")]
        baseline: Option<String>,
        /// Say what ran: when, how long it took, how, by which Sluurp, its
        /// checksum, and whether its file changed since. Runs nothing.
        #[arg(long)]
        history: bool,
    },
    /// Put a backup back, with the server stopped: `sluurp restore latest`,
    /// or a backup's name as the Backups screen shows it. What was there is
    /// kept first as a backup of its own. Migrations bring an older one up to
    /// date when the server starts.
    Restore {
        /// The backup's name, or `latest`.
        backup: String,
        /// Only this project; every project in the backup when left out.
        #[arg(long)]
        project: Option<String>,
        /// Fetch it from offsite first (`latest`: the newest there), as on a new machine: the settings
        /// from the data directory, or SLUURP_OFFSITE_* when there is none yet.
        #[arg(long)]
        from_offsite: bool,
    },
    /// Say an event to a running server that listens for them
    /// (`serve --events`): `sluurp emit order.paid '{"id": 7}'`.
    Emit {
        /// Its name: letters, digits and . _ : -
        name: String,
        /// Its data, as JSON. Nothing is null.
        data: Option<String>,
        /// Only this app hears it: a mounted one's name, or "" for the one at `/`.
        #[arg(long)]
        app: Option<String>,
        /// Where the server listens.
        #[arg(long, default_value = crate::events::DEFAULT_UDP)]
        to: String,
    },
    /// Build a single binary that serves an app.
    ///
    /// The app's files are appended to a copy of this executable, which then
    /// serves them when it is run. Nothing has to be installed to run the
    /// result, and nothing has to be installed to make one.
    Compile {
        /// Directory holding the app.
        source: PathBuf,
        /// Where to write the binary. Defaults to the app directory's name.
        #[arg(long)]
        out: Option<PathBuf>,
        /// An import document to apply the first time the binary is run.
        ///
        /// An app is not only its files. Compiling the frontend of something
        /// with a data model produces a binary that serves a page and then
        /// answers every request with "collection not found" — which is what
        /// happened the first time this was tried on a real app. Defaults to
        /// `schema.json` beside the app directory, or inside it.
        #[arg(long)]
        schema: Option<PathBuf>,
    },
    /// Save the app as a new version (a bundle), ready to deploy to a channel.
    ///
    /// A bundle is the app's files as they are now, kept inside Sluurp and never changed afterwards; its
    /// name comes from its content, so the same files always make the same bundle.
    ///
    /// A release, as Sluurp does it: `push` the app as a version, `deploy` it to staging, try it there,
    /// `promote` staging to production, and `rollback` production if something is wrong. A server serves
    /// a channel with `serve --channel production`, or each app's on its own hostname with `serve --apps`
    /// (`sluurp app add`), and changes to whatever the channel points at without a restart.
    ///
    /// sluurp push ./app --label v1.4 --deploy staging
    Push {
        /// Directory holding the built frontend.
        ///
        /// Named `source` rather than `dir` on purpose: a positional sharing
        /// an id with the global `--dir` silently overrides it, which quietly
        /// sends the whole data directory somewhere unexpected.
        source: PathBuf,
        /// A name for people: a version or a commit, shown by `sluurp bundles`.
        #[arg(long)]
        label: Option<String>,
        /// Deploy it to this channel straight away (staging, say).
        #[arg(long)]
        deploy: Option<String>,
    },
    /// List the saved versions (bundles), and which one each channel serves.
    Bundles,
    /// Run an app's tests (tests/*.test.tsx) in a headless browser: Chrome,
    /// Edge or Chromium, whichever this machine has; no Node needed.
    Test {
        /// The app: a folder, as `serve --public` takes it.
        #[arg(long, default_value = ".")]
        public: String,
        /// Only the tests whose name has this.
        #[arg(long)]
        grep: Option<String>,
        /// The browser to run them in, when it is not found by itself (or SLUURP_BROWSER).
        #[arg(long)]
        browser_path: Option<PathBuf>,
        /// Keep the run's data folder afterwards, to look at.
        #[arg(long)]
        keep: bool,
        /// Seconds the whole run may take.
        #[arg(long, default_value_t = 600)]
        timeout: u64,
        /// Which lines of the app's code the tests ran: a table, and coverage/lcov.info.
        #[arg(long)]
        coverage: bool,
    },
    /// Connect a git repository so its app can be published from it.
    App {
        #[command(subcommand)]
        command: AppCommand,
    },
    /// Back up every project now, into a dated folder under snapshots/.
    ///
    /// Only what changed since the previous backup is written; each backup still restores whole by
    /// itself (sluurp restore). The first is the whole database. With --offsite, every backup not
    /// offsite yet is then copied there, encrypted (Backups → Offsite, or SLUURP_OFFSITE_*).
    Backup {
        #[command(subcommand)]
        command: Option<BackupCommand>,
        /// Copy it offsite too, with any backup not copied yet.
        #[arg(long)]
        offsite: bool,
    },
    /// Fold several backups into one, as squashing commits does: every backup from FROM up to TO is
    /// removed but TO, which keeps what it restores and now stands alone.
    ///
    /// sluurp squash 2026-09-01T02-00-00Z-scheduled 2026-09-30T02-00-00Z-scheduled
    Squash {
        /// The oldest backup to fold in, named as the Backups screen names it.
        from: String,
        /// The backup they fold into, which is kept.
        to: String,
    },
    /// Copy this server's data into another data directory, for a staging server on a copy of production.
    ///
    /// Every project's database, copied whole while this server keeps running. This server's data is only
    /// read, never written, so no migration runs on it. Not its swarm: the copy is a server of its own.
    ///
    /// sluurp --dir data clone data-staging --replace
    Clone {
        /// The data directory to copy into: a new one, or a previous copy with --replace.
        to: PathBuf,
        /// Replace what is there (a previous copy).
        #[arg(long)]
        replace: bool,
    },
    /// Serve a saved version (bundle) on a channel: staging, say, to try it before production.
    ///
    /// Every project is snapshotted first, so data can be put back too (`sluurp restore`): the app's
    /// migrations run when the new version starts, and rolling back the code does not undo them.
    ///
    /// A release, as Sluurp does it: `push` the app as a version, `deploy` it to staging, try it there,
    /// `promote` staging to production, and `rollback` production if something is wrong. A server serves
    /// a channel with `serve --channel production`, or each app's on its own hostname with `serve --apps`
    /// (`sluurp app add`), and changes to whatever the channel points at without a restart.
    ///
    /// sluurp deploy staging 8aac0f2e322bc4ae
    Deploy {
        /// The channel to change: staging, production, any name.
        channel: String,
        /// The bundle's id, as `sluurp push` and `sluurp bundles` show it.
        bundle: String,
        /// Skip the automatic snapshot taken before the change.
        #[arg(long)]
        no_snapshot: bool,
    },
    /// Serve on one channel exactly what another serves: staging's version on production, once tried.
    ///
    /// Nothing is built or copied, so production gets the very version tried on staging, at once.
    ///
    /// A release, as Sluurp does it: `push` the app as a version, `deploy` it to staging, try it there,
    /// `promote` staging to production, and `rollback` production if something is wrong. A server serves
    /// a channel with `serve --channel production`, or each app's on its own hostname with `serve --apps`
    /// (`sluurp app add`), and changes to whatever the channel points at without a restart.
    ///
    /// sluurp promote staging production
    Promote {
        /// The channel whose version is copied (staging).
        from: String,
        /// The channel that serves it from now on (production).
        to: String,
        /// Skip the automatic snapshot taken before the change.
        #[arg(long)]
        no_snapshot: bool,
    },
    /// Put a channel back on the version it served before the last deploy or promote.
    ///
    /// The code goes back at once; data does not (migrations that ran stay run). To put data back as
    /// well, `sluurp restore` the snapshot the deploy took.
    ///
    /// sluurp rollback production
    Rollback {
        /// The channel to put back (production).
        channel: String,
    },
    /// Write the editor types an app gets (`.sluurp/`, its tsconfig to extend) into a folder that is not served:
    /// a plugins repository, say. Its tsconfig.json says `"extends": "./.sluurp/tsconfig.json"`.
    Types {
        #[arg(default_value = ".")]
        dir: PathBuf,
    },
    /// Print the stylesheet for the classes in these files (or standard input), as the server
    /// would serve it: preflight, the theme, then the utilities. `--css` adds an app stylesheet,
    /// whose `@theme`, `@utility` and `@custom-variant` apply, written out after.
    Tailwind {
        files: Vec<PathBuf>,
        #[arg(long)]
        css: Option<PathBuf>,
    },
    /// Create an administrator, or reset an existing one's password.
    Superuser {
        email: String,
        /// Left out, it is asked for in the terminal, shown as stars.
        password: Option<String>,
        #[arg(long, default_value = DEFAULT_PROJECT)]
        project: String,
    },
    /// What server code may fetch: the outbound rules, written as AdGuard's filters
    /// (`||ads.example.com^` blocks, `@@||api.stripe.com^` allows, `$script=name`, `$important`, `/regex/`),
    /// and Only these (each script only its own hosts).
    Outbound {
        #[command(subcommand)]
        command: OutboundCommand,
        #[arg(long, default_value = DEFAULT_PROJECT, global = true)]
        project: String,
    },
    /// Configuration secrets: `ENC(…)` values in .env files, encrypted with the master key
    /// (`SLUURP_MASTER_KEY`), and key rotation.
    Env {
        #[command(subcommand)]
        command: EnvCommand,
        #[arg(long, default_value = DEFAULT_PROJECT, global = true)]
        project: String,
    },
    /// Swarms: many servers acting as one (see docs/swarm.md).
    Cluster {
        #[command(subcommand)]
        command: ClusterCommand,
    },
    /// Plugins: installed into an app from a registry (sluurp.org's, or your own), versioned by git tags,
    /// checked by their checksums, with what each requires.
    Plugin {
        #[command(subcommand)]
        command: PluginCommand,
        /// The app's folder.
        #[arg(long, default_value = ".", global = true)]
        app: PathBuf,
    },
    /// Show which schema migrations a project has applied.
    Migrations {
        #[arg(long, default_value = DEFAULT_PROJECT)]
        project: String,
    },
    /// Compare a schema file with a project's database, or bring the
    /// database up to it: new collections and fields added, changed ones
    /// changed, nothing dropped unless asked.
    Schema {
        #[command(subcommand)]
        command: SchemaCommand,
    },
    /// The apps' plugins made ready in this process, as a server makes them (see `ready_apps`): for `sluurp build`.
    #[command(hide = true)]
    Prepare {
        #[arg(long)]
        public: Vec<String>,
    },
    /// Load a schema + seed document into a project.
    Import {
        /// Path to a JSON document with `collections` and optional `records`.
        file: PathBuf,
        #[arg(long, default_value = DEFAULT_PROJECT)]
        project: String,
        /// The app it is for: its plugins take the sections named for them (`pages`, `conversations`, `feeds`).
        #[arg(long)]
        public: Option<PathBuf>,
    },
    /// List the keys in an app's i18n.json that nothing mentions.
    I18n {
        #[arg(long, default_value = ".")]
        app: PathBuf,
        /// More files whose strings count as mentions: a schema, seed data.
        #[arg(long)]
        also: Vec<PathBuf>,
        /// Remove the unused keys from i18n.json.
        #[arg(long)]
        prune: bool,
    },
    /// How fast collections are on this machine: writes, reads, filtered
    /// lists and aggregates through the storage layer, in a fresh data
    /// directory thrown away afterwards. Per second, and the median and 99th
    /// percentile of one operation.
    Bench {
        /// How many rows to write, and read among.
        #[arg(long, default_value_t = 10_000)]
        rows: usize,
        /// The report as JSON, for a page to show.
        #[arg(long)]
        json: bool,
        /// Write the JSON report to this file as well.
        #[arg(long)]
        out: Option<PathBuf>,
    },
    /// Sluurp's caches: this data directory's production bundles. `info` (the default) says where
    /// and how big; `clear` empties them. npm's and pnpm's are never touched.
    Cache {
        /// `info` or `clear`.
        #[arg(default_value = "info")]
        action: String,
    },
}

/// Everything `app add` takes.
#[derive(clap::Args)]
struct AppAdd {
    /// Name for this app.
    name: String,
    /// Project holding this app's data. Requests arriving on its hostname
    /// can reach no other.
    #[arg(long, default_value = DEFAULT_PROJECT)]
    project: String,
    /// Hostname this app answers on, for serving several from one process.
    #[arg(long)]
    host: Option<String>,
    /// Repository URL, or a local path. Omit for an app you deploy by hand.
    #[arg(long)]
    repo: Option<String>,
    #[arg(long, default_value = "main")]
    branch: String,
    /// Subdirectory holding the app, if it is not the repository root.
    #[arg(long, default_value = "")]
    subdir: String,
    /// Channel a sync deploys to. Defaults to the branch name, which is
    /// what makes a branch a preview environment.
    #[arg(long)]
    channel: Option<String>,
    /// Access token for a private repository.
    #[arg(long)]
    token: Option<String>,
    /// Shared secret a webhook must present.
    #[arg(long)]
    webhook_secret: Option<String>,
    /// Who may open an account: open, invite or closed.
    ///
    /// Defaults to `invite`, so an app that has not decided does not turn
    /// out to have been taking public sign-ups.
    #[arg(long, default_value = "invite")]
    signups: String,
}

#[derive(Subcommand)]
enum SchemaCommand {
    /// Say what `apply` would change, and change nothing.
    Plan {
        /// A schema document: `{ "collections": [...] }`, as `import` takes.
        file: PathBuf,
        #[arg(long, default_value = DEFAULT_PROJECT)]
        project: String,
        /// The plan as JSON.
        #[arg(long)]
        json: bool,
    },
    /// Bring the database up to the file.
    Apply {
        file: PathBuf,
        #[arg(long, default_value = DEFAULT_PROJECT)]
        project: String,
        /// Also drop fields the file no longer has — and what every row
        /// holds in them.
        #[arg(long)]
        drop: bool,
    },
}

#[derive(Subcommand)]
enum BackupCommand {
    /// The backups here, newest first; with --offsite, the ones offsite.
    List {
        #[arg(long)]
        offsite: bool,
    },
    /// Read a backup back (every one when no name is given) and check each page; with --offsite, every
    /// object offsite read back, opened and checked against what its manifest says.
    Verify {
        /// A backup's name, or `latest`.
        name: Option<String>,
        #[arg(long)]
        offsite: bool,
    },
    /// Bring an offsite backup here, into snapshots/, to restore with `sluurp restore NAME`.
    Fetch {
        /// The backup's name, or `latest`.
        name: String,
    },
}

#[derive(Subcommand)]
enum AppCommand {
    /// Register an app, or update one. Binds it to a project and a channel,
    /// and optionally to a hostname.
    ///
    /// Boxed: this carries a dozen arguments and its siblings carry one or
    /// none, so inline it would set the size of the enum everywhere.
    Add(Box<AppAdd>),
    /// List connected repositories.
    List,
    /// Fetch, bundle and deploy the current commit.
    Sync { name: String },
    /// Apply the bundle's seeds/ files to this app's project.
    Seed {
        name: String,
        /// Seed a channel whose name suggests production.
        #[arg(long)]
        force: bool,
    },
    /// Disconnect a repository. Bundles it produced are kept.
    Remove { name: String },
}

/// Sluurp, as the command line says: `serve`, `cluster init`, `superuser`… The binary runs it with its own
/// arguments (src/main.rs); a host that starts Sluurp in its process (Bun) runs it with the ones it was given.
pub fn run<I, T>(args: I) -> anyhow::Result<()>
where
    I: IntoIterator<Item = T>,
    T: Into<std::ffi::OsString> + Clone,
{
    std::sync::LazyLock::force(&crate::term::STARTED);
    let cli = Cli::parse_from(args);
    if let Some(Command::Tailwind { files, css }) = &cli.command {
        return tailwind_command(files, css.as_deref());
    }
    if let Some(Command::Types { dir }) = &cli.command {
        crate::app_types::write(dir);
        println!("{}", dir.join(".sluurp").display());
        return Ok(());
    }
    // A benchmark's output is its table; what the server says while it works
    // (a project opened, migrations applied) is only in the way.
    // So is any other command's: it prints what it did, and the projects it opens on the way (fifty
    // migrations checked) are only in the way. Warnings and errors still show.
    let quiet = !matches!(cli.command, None | Some(Command::Serve { .. } | Command::Migrate { .. } | Command::Test { .. }));
    // A test run's output is its results: the server it starts says only what failed.
    let testing = matches!(cli.command, Some(Command::Test { .. }));
    let _log_guard = logging(if testing {
        "error"
    } else if quiet {
        "warn"
    } else {
        "sluurp=info,tower_http=warn"
    });

    let sys = Sys::production();

    // A compiled binary run with no arguments is somebody double-clicking an
    // application. It gets the app inside it, on localhost, shown in a window
    // of its own where this build can render one — and a data directory the
    // platform chose, because a file run from a Downloads folder should not
    // leave a database there.
    let embedded = crate::compile::embedded().context("reading this executable")?;
    if let Some(payload) = embedded.filter(|_| cli.command.is_none()) {
        return run_app(payload, cli, sys);
    }

    raise_open_files();
    tokio::runtime::Runtime::new()?.block_on(run_server(cli, sys))
}

/// A compiled app: served on a thread of its own when it is to be shown in a
/// window, since the window must have the main thread, and here when not.
fn run_app(payload: Vec<u8>, mut cli: Cli, sys: Sys) -> anyhow::Result<()> {
    if cli.host.is_some() || cli.port.is_some() {
        cli.listen = Some(with_host_port(cli.listen.as_deref().unwrap_or("127.0.0.1:8080"), cli.host.as_deref(), cli.port));
    }
    let windowed = crate::desktop::available() && !cli.no_browser && !cli.browser;
    if !windowed {
        return tokio::runtime::Runtime::new()?.block_on(run_embedded(
            payload,
            cli.dir,
            cli.listen,
            cli.no_browser,
            sys,
            None,
        ));
    }
    let name = crate::compile::own_name();
    let (tell, when_ready) = std::sync::mpsc::channel::<String>();
    let serving = std::thread::Builder::new()
        .name("sluurp".into())
        .spawn(move || {
            let served = tokio::runtime::Runtime::new()
                .map_err(anyhow::Error::from)
                .and_then(|rt| {
                    rt.block_on(run_embedded(
                        payload,
                        cli.dir,
                        cli.listen,
                        true,
                        sys,
                        Some(tell),
                    ))
                });
            if let Err(error) = served {
                eprintln!("{error:?}");
                std::process::exit(1);
            }
        })?;
    // Where it landed, once it is listening. A server that died before
    // saying so has already printed why.
    let Ok(url) = when_ready.recv() else {
        let _ = serving.join();
        return Ok(());
    };
    if let Err(error) = crate::desktop::show(&name, &url) {
        // No window on this machine after all: the browser, as before.
        tracing::debug!("no window: {error}");
        open_browser(&url);
        let _ = serving.join();
    }
    Ok(())
}

async fn run_server(cli: Cli, sys: Sys) -> anyhow::Result<()> {
    let projects = Arc::new(Projects::on_disk(cli.dir.clone(), sys.clone()));
    crate::config::set_key_dir(&cli.dir);

    let Some(command) = cli.command else {
        // No app inside and nothing asked for. Clap's own help is the most
        // useful thing to say.
        use clap::CommandFactory;
        Cli::command().print_help()?;
        println!();
        return Ok(());
    };

    match command {
        Command::Cluster { command } => {
            match command {
                ClusterCommand::Init { cluster_addr, cluster_listen, name, zone } => {
                    let token = crate::swarm::init(&cli.dir, &cluster_addr, cluster_listen.as_deref(), name.as_deref(), &zone)?;
                    println!("A cluster is made; it starts with the server (sluurp serve). Other nodes join with:\n\n  sluurp serve --join {token} --cluster-addr <their host>:7946\n");
                }
                ClusterCommand::Status => {
                    let s = crate::swarm::ask(&cli.dir, "status").await?;
                    println!("cluster {}  leader {}  term {}  log {}", s["cluster"].as_str().unwrap_or(""), s["leader"].as_str().unwrap_or("none"), s["term"], s["log"]);
                    for n in s["nodes"].as_array().into_iter().flatten() {
                        let behind = n["behind"].as_u64().map(|b| format!("{b} behind")).unwrap_or_default();
                        let waiting = if n["waiting"] == true { "  waiting for the leader's data model" } else { "" };
                        let older = if n["sqlite_behind"] == true { "  runs an older SQLite: not a voter until it is upgraded" } else { "" };
                        println!(
                            "  {:<16} {:<22} {:<8} {:<10} {:<9} {:<9} {}{}{}{}",
                            n["name"].as_str().unwrap_or(""),
                            n["addr"].as_str().unwrap_or(""),
                            n["role"].as_str().unwrap_or(""),
                            n["zone"].as_str().unwrap_or(""),
                            n["version"].as_str().unwrap_or(""),
                            n["sqlite"].as_str().unwrap_or(""),
                            behind,
                            waiting,
                            older,
                            if n["me"] == true { "  (this node)" } else { "" }
                        );
                    }
                    for (project, nodes) in s["drifted"].as_object().into_iter().flatten() {
                        let names: Vec<&str> = nodes.as_array().into_iter().flatten().filter_map(|n| n.as_str()).collect();
                        println!("  ! {project}: the copy on {} differs from the leader's", names.join(", "));
                    }
                }
                ClusterCommand::Token => println!("{}", crate::swarm::ask(&cli.dir, "token").await?["token"].as_str().unwrap_or("")),
                ClusterCommand::Lead => {
                    crate::swarm::order(&cli.dir, "lead").await?;
                    println!("this node leads");
                }
                ClusterCommand::Upgrade { next, cluster_addr, web, start, stop, stop_old, check, name, timeout } => {
                    crate::swarm::upgrade::run(crate::swarm::upgrade::Upgrade {
                        old: cli.dir.clone(),
                        next,
                        cluster_addr,
                        web,
                        name,
                        check,
                        start,
                        stop,
                        stop_old,
                        timeout: std::time::Duration::from_secs(timeout),
                    })
                    .await?;
                }
                ClusterCommand::Leave => {
                    crate::swarm::order(&cli.dir, "leave").await?;
                    println!("this node left the cluster; it can be stopped");
                }
            }
            return Ok(());
        }
        Command::Create { name, no_install } => crate::create::create(name, !no_install),
        Command::Serve {
            addr,
            public,
            channel,
            apps,
            no_hot_reload,
            admin_auto_login,
            fetch_allow,
            env,
            advertise,
            node_id,
            events,
            attach,
            join,
            cluster_addr,
            cluster_listen,
            zone,
            dns,
        } => {
            // One server per data folder: two would share one node's identity, swarm log and databases.
            let _held = hold_data_dir(&cli.dir)?;
            let addr = with_host_port(&addr, cli.host.as_deref(), cli.port);
            if let Some(token) = join.filter(|_| !crate::swarm::configured(&cli.dir)) {
                let addr = cluster_addr.clone().context("--join needs --cluster-addr: where other nodes reach this one (host:7946)")?;
                crate::swarm::join(&cli.dir, &token, &addr, cluster_listen.as_deref(), node_id.as_deref(), &zone).await?;
                eprintln!("joined the cluster");
            }
            if crate::swarm::configured(&cli.dir) {
                let node = crate::swarm::Node::start(&cli.dir).await?;
                // Where this node takes requests: its advertised address, else where it listens (Bun's
                // address when Bun is in front; its cluster address's host when it listens everywhere).
                let addr = std::env::var("SLUURP_FRONT").unwrap_or_else(|_| addr.clone());
                let web = advertise
                    .as_deref()
                    .map(|a| a.trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/').to_string())
                    .unwrap_or_else(|| match addr.rsplit_once(':') {
                        Some(("0.0.0.0" | "[::]", port)) => format!("{}:{port}", node.identity.addr.rsplit_once(':').map(|(h, _)| h).unwrap_or("127.0.0.1")),
                        _ => addr.clone(),
                    });
                node.announce_web(web);
                if let Some(listen) = dns {
                    let serving = node.clone();
                    tokio::spawn(async move {
                        if let Err(e) = crate::swarm::dns::serve(serving, &listen).await {
                            tracing::error!("DNS for the swarm stopped: {e:#}");
                        }
                    });
                }
                let _ = crate::swarm::NODE.set(node);
            }
            crate::webapi::allow_hosts(fetch_allow);
            if let Some(env) = env {
                crate::config::set_name(&env);
            }
            if admin_auto_login {
                crate::api::ADMIN_AUTO_LOGIN.store(true, std::sync::atomic::Ordering::Relaxed);
                eprintln!("WARNING: --admin-auto-login is on: the admin signs in as the first superuser, with no password, for anyone on this machine. Never use it on a server others can reach.");
            }
            let attach = attach
                .iter()
                .map(|a| {
                    let (name, path) = a
                        .split_once('=')
                        .with_context(|| format!("--attach {a:?} is not NAME=PATH"))?;
                    Ok((
                        name.to_string(),
                        std::fs::canonicalize(path).with_context(|| format!("--attach: {path}"))?,
                    ))
                })
                .collect::<anyhow::Result<Vec<_>>>()?;
            if !attach.is_empty() {
                crate::storage::attach::set(attach)?;
            }
            if let Some(at) = events {
                let at = at.trim_start_matches("udp://");
                crate::events::listen_on(at.parse().with_context(|| {
                    format!("--events {at:?} is not an address like 127.0.0.1:9900")
                })?);
            }
            serve(
                addr,
                public,
                channel,
                apps,
                !no_hot_reload,
                advertise,
                node_id,
                projects,
                sys,
            )
            .await
        }
        Command::Compile {
            source,
            out,
            schema,
        } => compile(source, out, schema),
        Command::Prepare { public } => {
            let (root, mut apps) = frontends(&public)?;
            apps.extend(root.map(|r| (String::new(), r)));
            crate::ready_apps(&projects, &apps).await;
            Ok(())
        }
        Command::I18n { app, also, prune } => {
            let report = crate::i18n_check::check(&app, &also)?;
            for key in &report.unused {
                println!("{key}");
            }
            println!(
                "{} of {} keys unused, across {} files",
                report.unused.len(),
                report.total,
                report.files
            );
            if report.dynamic > 0 {
                println!(
                    "note: {} strings are built at run time; a key they build from data may be listed",
                    report.dynamic
                );
            }
            if prune && !report.unused.is_empty() {
                crate::i18n_check::prune(&app, &report.unused)?;
                println!("removed {} keys from i18n.json", report.unused.len());
            }
            Ok(())
        }
        Command::Restore { backup, project, from_offsite } => {
            let backup = if from_offsite {
                let remote = crate::offsite::Remote::open(&crate::offsite::settings_on_disk(&cli.dir), false).await?;
                let (name, projects) = crate::offsite::fetch(&remote, &cli.dir.join("snapshots"), &backup).await?;
                println!("fetched {name} ({}) from offsite", projects.join(", "));
                name
            } else {
                backup
            };
            let restored = crate::backups::restore(&cli.dir, &backup, project.as_deref())?;
            println!(
                "restored {} from {backup}; start the server to bring it up to date",
                restored.join(", ")
            );
            Ok(())
        }
        Command::Static { public, out, base, from } => {
            // One set of files, module by module, as a crawl finds them:
            // not bundled halfway through it.
            // SAFETY: set before any thread reads the environment.
            unsafe { std::env::set_var("SLUURP_BUNDLE", "0") };
            // A static site needs no licence: the server built from says nothing about one.
            // SAFETY: as above.
            unsafe { std::env::set_var("SLUURP_STATIC_BUILD", "1") };
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
            let origin = match &from {
                Some(o) => o.trim_end_matches('/').to_string(),
                None => format!("http://{}", listener.local_addr()?),
            };
            let (dir, mounts) = frontends(&public)?;
            // `/` and each mounted app; and the Pages' stylesheet, which a
            // page adds from code when it shows one, where no crawl sees it.
            let mut seeds = vec!["/".to_string(), "/_/typeset.css".to_string()];
            seeds.extend(mounts.iter().map(|(name, _)| format!("/{name}/")));
            let server = if from.is_none() {
                Some(tokio::spawn(serve_on(
                    listener, dir, mounts, None, false, false, None, None, projects, sys,
                )))
            } else {
                None
            };
            // Ready when it answers.
            let client = reqwest::Client::new();
            let mut ready = false;
            for _ in 0..300 {
                if client.get(&origin).send().await.is_ok() {
                    ready = true;
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(100)).await;
            }
            if !ready {
                anyhow::bail!("the app did not start");
            }
            let built = crate::static_site::build(&origin, &seeds, &out, &base).await?;
            if let Some(server) = server {
                server.abort();
            }
            println!(
                "{} pages and {} files, {:.1} MB, in {}",
                built.pages,
                built.files,
                built.bytes as f64 / 1_048_576.0,
                out.display()
            );
            // The Pages stylesheet is asked for in case the app shows Pages; not there is fine.
            for (path, status) in built.missing.iter().filter(|(p, _)| p != "/_/typeset.css") {
                println!("  not there: {path} ({status})");
            }
            Ok(())
        }
        Command::Migrate { public, plan, baseline, history } => {
            let dir = crate::git_source::resolve(&public, &std::env::current_dir()?)?;
            let Some((migrations, key)) = crate::migrations_of(&dir, "") else {
                anyhow::bail!(
                    "{} has no migrations/ folder, and there is none beside it",
                    dir.display()
                );
            };
            let db = projects.get(DEFAULT_PROJECT).await?;
            crate::plugin_registry::take_in(&dir, "", db.clone()).await?;
            if history {
                let rows = crate::app_migrations::history(db, &key).await?;
                if rows.is_empty() {
                    println!("{}: nothing has run", migrations.display());
                }
                for r in rows {
                    let text = |k: &str| r[k].as_str().unwrap_or("").to_string();
                    let took = r["took_ms"].as_i64().map(|ms| format!("{ms} ms")).unwrap_or_default();
                    let sum: String = text("checksum").chars().take(12).collect();
                    let changed = r["changed"].as_str().map(|at| format!("  file changed since, seen {at}")).unwrap_or_default();
                    println!("{:<34} {:<26} {:<9} {:>8}  {:<8} {sum}{changed}", text("file"), text("applied"), text("how"), took, text("sluurp"));
                }
                return Ok(());
            }
            if let Some(upto) = baseline {
                let recorded = crate::app_migrations::baseline(db.clone(), &key, &migrations, &sys, &upto).await?;
                if recorded.is_empty() {
                    println!("{}: nothing to record", migrations.display());
                }
                for file in recorded {
                    println!("recorded as run: {file}");
                }
                if plan {
                    return Ok(());
                }
            }
            // The plugins' own first, as the server's start runs them: the app's may write to their sections.
            if !plan {
                for (plugin_dir, plugin_key) in crate::plugin_migrations_of(&dir) {
                    crate::app_migrations::run(db.clone(), &plugin_key, &plugin_dir, &sys, false, None, Some(&dir)).await?;
                }
            }
            let snapshot = crate::backups::new_dir(&projects, &sys, "migration")
                .1
                .join(format!("{DEFAULT_PROJECT}.db"));
            let report =
                crate::app_migrations::run(db, &key, &migrations, &sys, plan, Some(snapshot), Some(&dir))
                    .await?;
            if let Some(path) = &report.snapshot {
                println!("snapshot: {}", path.display());
            }
            let (said, list) = if plan {
                ("to run", report.pending)
            } else {
                ("ran", report.applied)
            };
            if list.is_empty() {
                println!("{}: nothing {said}", migrations.display());
            }
            for file in list {
                println!("{said}: {file}");
            }
            for file in report.changed {
                println!("changed since it ran, skipped: {file}");
            }
            Ok(())
        }
        Command::Emit {
            name,
            data,
            app,
            to,
        } => {
            if !crate::events::valid_name(&name) {
                anyhow::bail!("{name:?} is not an event's name: letters, digits and . _ : -");
            }
            let data: serde_json::Value = match data {
                Some(text) => {
                    serde_json::from_str(&text).with_context(|| format!("{text:?} is not JSON"))?
                }
                None => serde_json::Value::Null,
            };
            let mut said = serde_json::json!({ "name": name, "data": data });
            if let Some(app) = app {
                said["app"] = serde_json::Value::String(app);
            }
            let to = to.trim_start_matches("udp://");
            let socket = std::net::UdpSocket::bind("127.0.0.1:0")
                .or_else(|_| std::net::UdpSocket::bind("0.0.0.0:0"))?;
            socket
                .send_to(said.to_string().as_bytes(), to)
                .with_context(|| format!("sending to {to}"))?;
            println!("said {name} to {to}");
            Ok(())
        }
        Command::Bench { rows, json, out } => {
            let report = crate::bench::run(rows.max(100)).await?;
            let text = serde_json::to_string_pretty(&report)?;
            if let Some(out) = out {
                std::fs::write(
                    &out,
                    format!(
                        "{text}
"
                    ),
                )
                .with_context(|| format!("writing {}", out.display()))?;
            }
            if json {
                println!("{text}");
            } else {
                print!("{}", crate::bench::table(&report));
            }
            Ok(())
        }
        Command::Cache { action } => {
            let caches = [("production bundles", projects.bundles_dir())];
            for (what, dir) in caches {
                let Some(dir) = dir else { continue };
                let (files, bytes) = size_of(&dir);
                match action.as_str() {
                    "info" => println!(
                        "{what}: {} ({files} files, {})",
                        dir.display(),
                        human_bytes(bytes)
                    ),
                    "clear" => {
                        if dir.exists() {
                            std::fs::remove_dir_all(&dir)
                                .with_context(|| format!("clearing {}", dir.display()))?;
                        }
                        println!(
                            "{what}: cleared {} ({files} files, {})",
                            dir.display(),
                            human_bytes(bytes)
                        );
                    }
                    other => anyhow::bail!("unknown cache action {other:?}: info or clear"),
                }
            }
            Ok(())
        }
        Command::Push {
            source,
            label,
            deploy,
        } => push(source, label, deploy, projects, sys).await,
        Command::Bundles => bundles(projects).await,
        Command::App { command } => app(command, projects, sys).await,
        Command::Squash { from, to } => {
            let all: Vec<String> = crate::backups::list(&projects)?.into_iter().map(|b| b.name).collect();
            for name in [&from, &to] {
                anyhow::ensure!(all.contains(name), "no backup {name}: sluurp restore lists them as the Backups screen does");
            }
            let range = |n: &String| crate::backup_ltx::order(n) >= crate::backup_ltx::order(&from) && crate::backup_ltx::order(n) < crate::backup_ltx::order(&to);
            let folded = crate::backups::squash(&projects, &to, &all.iter().filter(|n| range(n)).cloned().collect::<Vec<_>>())?;
            println!("{} folded into {to}", match folded.len() { 1 => "1 backup".to_string(), n => format!("{n} backups") });
            Ok(())
        }
        Command::Backup { command: None, offsite } => {
            let taken = snapshot_all(&projects, &sys, "manual").await?;
            println!("snapshot written to {}", taken.display());
            if offsite {
                let copied = crate::offsite::copy_now(&projects, &sys).await?;
                println!("offsite: {}", copied.summary());
            }
            Ok(())
        }
        Command::Backup { command: Some(command), .. } => backup_command(command, &cli.dir, projects).await,
        Command::Clone { to, replace } => clone_data(&cli.dir, &to, replace),
        Command::Deploy {
            channel,
            bundle,
            no_snapshot,
        } => move_channel(&channel, Some(&bundle), None, !no_snapshot, projects, sys).await,
        Command::Promote {
            from,
            to,
            no_snapshot,
        } => move_channel(&to, None, Some(&from), !no_snapshot, projects, sys).await,
        Command::Rollback { channel } => rollback(&channel, projects, sys).await,
        Command::Import { file, project, public } => import(file, project, public, projects).await,
        Command::Schema { command } => schema(command, projects).await,
        Command::Migrations { project } => migrations(project, projects).await,
        Command::Test { public, grep, browser_path, keep, timeout, coverage } => run_tests(public, grep, browser_path, keep, timeout, coverage, cli.no_browser, sys).await,
        Command::Tailwind { .. } | Command::Types { .. } => unreachable!("handled before the projects open"),
        Command::Superuser {
            email,
            password,
            project,
        } => {
            let password = match password {
                Some(p) => p,
                None => {
                    let first = ask_secret("Password: ")?;
                    if first.chars().count() < 8 {
                        anyhow::bail!("the password needs at least 8 characters");
                    }
                    if ask_secret("Again: ")? != first {
                        anyhow::bail!("the two passwords differ");
                    }
                    first
                }
            };
            superuser(email, password, project, projects).await
        }
        Command::Outbound { command, project } => outbound(command, project, projects).await,
        Command::Env { command, project } => env_command(command, project, projects).await,
        Command::Plugin { command, app } => {
            use crate::plugin_registry as reg;
            if matches!(command, PluginCommand::Add { .. } | PluginCommand::Install | PluginCommand::Remove { .. } | PluginCommand::Update { .. } | PluginCommand::Registry { .. }) {
                crate::swarm::plugins::local_changes_allowed(&cli.dir)?;
            }
            // The app's plugins are kept in the server's store (see `vfs`): this data folder's.
            crate::vfs::serve(&app, "", projects.get(crate::projects::DEFAULT_PROJECT).await?).await?;
            match command {
                PluginCommand::Add { specs } => reg::add(&app, &specs).await,
                PluginCommand::Install => reg::install_locked(&app).await.map(|_| ()),
                PluginCommand::Remove { names, force } => reg::remove(&app, &names, force).await,
                PluginCommand::Update { names } => reg::update(&app, &names).await,
                PluginCommand::List => reg::list(&app).await,
                PluginCommand::Registry { action, repo } => match action.as_str() {
                    "add" => reg::registry(&app, repo.as_deref(), None).await,
                    "remove" => reg::registry(&app, None, repo.as_deref()).await,
                    _ => reg::registry(&app, None, None).await,
                },
                PluginCommand::New { name, registry } => reg::new(&registry, &name),
                PluginCommand::Release { name, registry, source: _ } => {
                    reg::release(&registry, &name)
                }
            }
        }
    }
}

/// In a swarm: what a project keeps in memory read again when the leader's pages land here, its open projects
/// migrated as this node starts writing, and record changes told to this node's realtime subscribers.
fn swarm_hooks(state: &AppState, projects: &Arc<Projects>) {
    if let Some(node) = crate::swarm::NODE.get() {
        crate::swarm::bus::install(node.clone(), state.rooms.clone());
    }
    let p = projects.clone();
    let _ = crate::swarm::data::RELOAD.set(Arc::new(move |project: String| {
        let p = p.clone();
        Box::pin(async move {
            if let Ok(db) = p.get(&project).await {
                db.changed_beneath();
            }
        })
    }));
    let p = projects.clone();
    let _ = crate::swarm::data::LED.set(Arc::new(move || {
        let p = p.clone();
        Box::pin(async move { p.migrate_open().await })
    }));
    let (hub, p) = (state.hub.clone(), projects.clone());
    let (hub2, p2) = (hub.clone(), p.clone());
    let _ = crate::swarm::data::WATCHERS.set(Arc::new(move |project: String, collection: String, id: String| {
        let (hub, p) = (hub2.clone(), p2.clone());
        Box::pin(async move {
            match p.get(&project).await {
                Ok(db) => hub.visible_watchers(db.as_ref(), &project, &collection, &id).await,
                Err(_) => Vec::new(),
            }
        })
    }));
    let _ = crate::swarm::data::ANNOUNCE.set(Arc::new(move |project: &str, collection: &str, id: &str, deleted: Option<Vec<u64>>| {
        if let Some(watchers) = deleted {
            hub.publish_delete(watchers, collection, id);
            return;
        }
        let (hub, p, project, collection, id) = (hub.clone(), p.clone(), project.to_string(), collection.to_string(), id.to_string());
        tokio::spawn(async move {
            if let Ok(db) = p.get(&project).await {
                hub.publish(db.as_ref(), &project, &collection, crate::realtime::Action::Update, &id).await;
            }
        });
    }));
}

/// Keep this node's registration fresh while it runs.
///
/// A row that stops being written is a node that stopped answering, which is
/// how the rest of the swarm learns not to forward to it.
fn spawn_heartbeat(node: Arc<crate::cluster::Identity>, projects: Arc<Projects>, sys: Sys) {
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_secs(
            crate::cluster::HEARTBEAT_SECONDS,
        ));
        loop {
            ticker.tick().await;
            let Ok(control) = projects.control().await else {
                continue;
            };
            let now = sys.clock.now();
            if let Err(e) = crate::cluster::heartbeat(control.as_ref(), &node, &now).await {
                tracing::warn!(error = %e, "could not record this node's heartbeat");
            }
        }
    });
}

/// `--public` values: at most one directory for `/`, and any number of
/// `name=dir` mounted at `/name/`.
/// The frontend at `/`, and the ones mounted by name.
type Frontends = (Option<PathBuf>, Vec<(String, PathBuf)>);

fn frontends(values: &[String]) -> anyhow::Result<Frontends> {
    let mut root = None;
    let mut mounts = Vec::new();
    // A folder, or a git address cloned into this one (see `git_source`).
    let here = std::env::current_dir()?;
    let folder = |value: &str| crate::git_source::resolve(value, &here);
    for value in values {
        // `NAME=` only when what is before the `=` could be a name: a URL
        // may have one of its own.
        let named = value
            .split_once('=')
            .filter(|(name, _)| !name.contains(['/', ':', '\\']));
        match named {
            Some((name, dir)) => {
                crate::mounts::check_name(name)?;
                if mounts.iter().any(|(n, _): &(String, PathBuf)| n == name) {
                    anyhow::bail!("two frontends are both called {name:?}");
                }
                mounts.push((name.to_string(), folder(dir)?));
            }
            None if root.is_none() => root = Some(folder(value)?),
            None => anyhow::bail!(
                "only one frontend can be at /; give the others a name: --public NAME=DIR"
            ),
        }
    }
    Ok((root, mounts))
}

#[allow(clippy::too_many_arguments)]
/// The data folder held for as long as this server runs: an exclusive lock on `.sluurp.lock` in it, which the system
/// lets go when the process ends, however it ends. A second server on the same folder stops here.
fn hold_data_dir(dir: &std::path::Path) -> anyhow::Result<std::fs::File> {
    std::fs::create_dir_all(dir)?;
    let file = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join(".sluurp.lock"))?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => anyhow::bail!(
            "{} is in use by another Sluurp server: each server, and each node of a swarm, needs a data folder of its own (--dir)",
            dir.display()
        ),
        Err(std::fs::TryLockError::Error(e)) => Err(e.into()),
    }
}

async fn serve(
    addr: String,
    public: Vec<String>,
    channel: Option<String>,
    multi_app: bool,
    hot_reload: bool,
    advertise: Option<String>,
    node_id: Option<String>,
    projects: Arc<Projects>,
    sys: Sys,
) -> anyhow::Result<()> {
    let listener = listen_on(&addr).await?;

    let (public, mounts) = frontends(&public)?;
    if let Some(dir) = &public {
        crate::config::set_root(dir);
    }
    serve_on(
        listener, public, mounts, channel, multi_app, hot_reload, advertise, node_id, projects, sys,
    )
    .await
}

/// Serve on a listener somebody else has already bound.
#[allow(clippy::too_many_arguments)]
async fn serve_on(
    listener: tokio::net::TcpListener,
    public: Option<PathBuf>,
    mounts: Vec<(String, PathBuf)>,
    channel: Option<String>,
    multi_app: bool,
    hot_reload: bool,
    advertise: Option<String>,
    node_id: Option<String>,
    projects: Arc<Projects>,
    sys: Sys,
) -> anyhow::Result<()> {
    // Touch the default project at boot so a fresh install has something to
    // show rather than erroring on first request.
    projects
        .get(DEFAULT_PROJECT)
        .await
        .context("opening the default project")?;

    let has_frontend =
        public.as_ref().is_some_and(|d| d.is_dir()) || channel.is_some() || multi_app;
    let node = node_id.unwrap_or_else(|| sys.ids.new_id());
    let address = advertise.unwrap_or_default();
    let state = AppState::new(projects.clone(), sys.clone()).at(node.clone(), address.clone());

    crate::metrics::spawn_flusher(state.metrics.clone(), projects.clone());
    crate::watch::spawn(state.metrics.clone(), projects.clone(), sys.clone());
    if let Ok(db) = state.projects.get(crate::projects::DEFAULT_PROJECT).await {
        crate::connections::load(db.as_ref()).await;
        // No administrator yet: the code that makes one from another computer, in the log for whoever runs it.
        let query = crate::storage::ListQuery::default();
        if db.list_records(crate::auth::SUPERUSERS, &query, &crate::auth::Auth::superuser()).await.is_ok_and(|l| l.total_items == 0) {
            tracing::warn!(
                "no administrator yet. Make one at /_/ with the setup code {}, or here: sluurp superuser <email>",
                *crate::api::SETUP_CODE
            );
        }
    }
    // The scheduler starts in `serve`, once the served apps are known.
    crate::live::spawn_sweeper(state.live.clone());
    if crate::swarm::NODE.get().is_some() {
        swarm_hooks(&state, &projects);
    }

    if address.is_empty() {
        tracing::info!(node = %node, "this node keeps its own live sessions");
    } else {
        tracing::info!(node = %node, address = %address, "announcing this node");
        spawn_heartbeat(state.node.clone(), projects.clone(), sys.clone());
    }
    crate::relay::start();
    // Held for the process lifetime: dropping it stops the file watcher.
    let running = crate::serve(
        state,
        crate::Config {
            public_dir: public,
            mounts,
            channel: channel.clone(),
            multi_app,
            hot_reload,
        },
    );

    let local = listener.local_addr()?;
    crate::term::ready(local, has_frontend, hot_reload);
    let router = running.router.layer(axum::middleware::from_fn(crate::swarm::forward_writes));
    // The same router for a host in this process (Bun's HTTP server in front, see `edge`).
    crate::edge::install(router.clone());
    axum::serve(listener, router.into_make_service_with_connect_info::<std::net::SocketAddr>())
    .await
    .context("server error")?;
    Ok(())
}

async fn push(
    source: PathBuf,
    label: Option<String>,
    deploy: Option<String>,
    projects: Arc<Projects>,
    sys: Sys,
) -> anyhow::Result<()> {
    let control = projects.control().await?;
    let manifest = crate::bundles::push(control.as_ref(), &source, label, sys.clock.now()).await?;
    println!(
        "bundle {}  {} files, {} KiB{}",
        manifest.id,
        manifest.files,
        manifest.bytes / 1024,
        manifest
            .label
            .as_deref()
            .map(|l| format!("  [{l}]"))
            .unwrap_or_default()
    );

    if let Some(channel) = deploy {
        let d = crate::bundles::deploy(
            control.as_ref(),
            &channel,
            &manifest.id,
            "deploy",
            sys.clock.now(),
        )
        .await?;
        println!("{} now serves {}", d.channel, d.bundle);
    }
    Ok(())
}

async fn bundles(projects: Arc<Projects>) -> anyhow::Result<()> {
    let control = projects.control().await?;
    let channels = control.channels().await?;

    println!("channels");
    if channels.is_empty() {
        println!("  (none yet)");
    }
    for (name, bundle) in &channels {
        println!("  {name:<12} {bundle}");
    }

    println!(
        "
bundles"
    );
    for m in control.bundle_list().await? {
        let serving: Vec<&str> = channels
            .iter()
            .filter(|(_, b)| *b == &m.id)
            .map(|(n, _)| n.as_str())
            .collect();
        println!(
            "  {}  {:>4} files  {:>6} KiB  {}{}",
            m.id,
            m.files,
            m.bytes / 1024,
            m.label.as_deref().unwrap_or("-"),
            if serving.is_empty() {
                String::new()
            } else {
                format!("   <- {}", serving.join(", "))
            }
        );
    }
    Ok(())
}

/// Copy every project, including the control plane, into one directory.
///
/// Taken before a channel moves, because a rollback returns the *code* to an
/// earlier version but cannot un-run whatever that release did to the data.
async fn app(command: AppCommand, projects: Arc<Projects>, sys: Sys) -> anyhow::Result<()> {
    use crate::gitsync::AppSource;

    let control = projects.control().await?;
    match command {
        AppCommand::Add(add) => {
            let AppAdd {
                name,
                project,
                host,
                repo,
                branch,
                subdir,
                channel,
                token,
                webhook_secret,
                signups,
            } = *add;
            let channel = channel.unwrap_or_else(|| branch.clone());
            control
                .put_app(crate::apps::App {
                    name: name.clone(),
                    project: project.clone(),
                    channel: channel.clone(),
                    host: host.clone(),
                    signups: crate::invites::Signups::parse(&signups),
                    created_at: sys.clock.now(),
                })
                .await?;

            if let Some(repo) = &repo {
                control
                    .put_app_source(AppSource {
                        name: name.clone(),
                        repo: repo.clone(),
                        branch: branch.clone(),
                        subdir,
                        channel: channel.clone(),
                        token,
                        webhook_secret,
                        last_commit: None,
                        last_synced: None,
                        created_at: sys.clock.now(),
                    })
                    .await?;
            }

            println!("{name}: project {project}, channel {channel}");
            match &host {
                Some(host) => println!("  serving on {host}; requests there reach only {project}"),
                None => println!("  no hostname; reachable as the server's default app"),
            }
            match &repo {
                Some(repo) => {
                    println!("  from {repo} ({branch}) — `sluurp app sync {name}` to publish")
                }
                None => println!("  deploy with `sluurp push <dir> --deploy {channel}`"),
            }
        }
        AppCommand::List => {
            let sources: std::collections::HashMap<String, _> = control
                .app_sources()
                .await?
                .into_iter()
                .map(|s| (s.name.clone(), s))
                .collect();
            for app in control.apps().await? {
                println!(
                    "{:<16} project {:<12} channel {:<10} {}",
                    app.name,
                    app.project,
                    app.channel,
                    app.host.as_deref().unwrap_or("(no host)")
                );
                if let Some(source) = sources.get(&app.name) {
                    let synced = match (&source.last_commit, &source.last_synced) {
                        (Some(c), Some(at)) => format!("{} at {at}", &c[..7.min(c.len())]),
                        _ => "never".to_string(),
                    };
                    println!(
                        "{:<16}   {} ({}) — last synced {synced}",
                        "", source.repo, source.branch
                    );
                }
            }
        }
        AppCommand::Sync { name } => {
            let report = crate::gitsync::sync(control.as_ref(), &name, sys.clock.now()).await?;
            println!(
                "{} @ {}  ->  bundle {}",
                report.app,
                &report.commit[..7.min(report.commit.len())],
                report.bundle
            );
            if report.deployed {
                println!("{} now serves it", report.channel);
            } else {
                println!(
                    "{} already served this exact content; nothing changed",
                    report.channel
                );
            }
        }
        AppCommand::Seed { name, force } => {
            let app = control
                .app(&name)
                .await?
                .ok_or_else(|| anyhow::anyhow!("no app called {name:?}"))?;
            let db = projects.get(&app.project).await?;
            let report =
                crate::seeds::run(db, control.clone(), &app.channel, &app.project, force).await?;
            println!(
                "seeded {} into project {} from channel {}",
                report.applied.len(),
                report.project,
                report.channel
            );
            for applied in &report.applied {
                println!("  {}", applied.file);
            }
        }
        AppCommand::Remove { name } => {
            // The source may not exist for a hand-deployed app.
            let _ = control.delete_app_source(&name).await;
            control.delete_app(&name).await?;
            println!("{name} removed; its bundles and project are untouched");
        }
    }
    Ok(())
}

/// `sluurp backup list|verify|fetch`, here or offsite.
async fn backup_command(command: BackupCommand, data: &std::path::Path, projects: Arc<Projects>) -> anyhow::Result<()> {
    let remote = || async move { crate::offsite::Remote::open(&crate::offsite::settings_on_disk(data), false).await };
    let root = projects.snapshots_dir();
    match command {
        BackupCommand::List { offsite: false } => {
            for b in crate::backups::list(&projects)? {
                println!("{:<44} {:>10}  {}", b.name, human_bytes(b.bytes), b.projects.join(", "));
            }
        }
        BackupCommand::List { offsite: true } => {
            let remote = match remote().await {
                Err(crate::error::Error::NotFound(e)) => {
                    println!("{e}");
                    return Ok(());
                }
                r => r?,
            };
            for m in remote.manifests().await?.iter().rev() {
                let here = if root.join(&m.backup).is_dir() { "" } else { "  (not here)" };
                let projects: Vec<&str> = m.projects.iter().map(|p| p.name.as_str()).collect();
                println!("{:<44} {:>10}  {}{here}", m.backup, human_bytes(m.projects.iter().map(|p| p.bytes).sum()), projects.join(", "));
            }
        }
        BackupCommand::Verify { name, offsite: false } => {
            let all = crate::backups::list(&projects)?;
            let chosen: Vec<_> = match name.as_deref() {
                None => all.iter().collect(),
                Some("latest") => all.first().into_iter().collect(),
                Some(n) => all.iter().filter(|b| b.name == n).collect(),
            };
            anyhow::ensure!(!chosen.is_empty(), "no such backup here");
            let mut bad = 0;
            for b in chosen {
                for p in &b.projects {
                    // A whole database is read back as SQLite reads it; pages against their hashes.
                    let whole = root.join(&b.name).join(format!("{p}.db"));
                    let checked = if whole.is_file() {
                        rusqlite::Connection::open_with_flags(&whole, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                            .and_then(|c| c.query_row("PRAGMA quick_check", [], |r| r.get::<_, String>(0)))
                            .map_err(|e| e.to_string())
                            .and_then(|said| if said == "ok" { Ok(()) } else { Err(said) })
                    } else {
                        crate::backup_ltx::verify(&root, &b.name, p).map_err(|e| e.to_string())
                    };
                    match checked {
                        Ok(()) => println!("{} {p}: whole", b.name),
                        Err(e) => {
                            bad += 1;
                            println!("{} {p}: {e}", b.name);
                        }
                    }
                }
            }
            anyhow::ensure!(bad == 0, "{bad} damaged");
        }
        BackupCommand::Verify { name, offsite: true } => {
            let checked = crate::offsite::verify(&remote().await?, name.as_deref()).await?;
            println!("{}", checked.summary());
            anyhow::ensure!(checked.problems.is_empty(), "the offsite backups are not all whole");
        }
        BackupCommand::Fetch { name } => {
            let (name, projects) = crate::offsite::fetch(&remote().await?, &root, &name).await?;
            println!("fetched {name} ({}): sluurp restore {name} puts it back, with the server stopped", projects.join(", "));
        }
    }
    Ok(())
}

async fn snapshot_all(
    projects: &Arc<Projects>,
    sys: &Sys,
    reason: &str,
) -> anyhow::Result<PathBuf> {
    let taken = crate::backups::take(projects, sys, reason).await?;
    for project in &taken.projects {
        println!("  {project}");
    }
    Ok(projects.snapshots_dir().join(&taken.name))
}

/// Every project's database in `from`, copied into `to` with `VACUUM INTO`: opened read-only, so the
/// server using `from` keeps running and nothing there changes (no migration, no WAL switch).
fn clone_data(from: &Path, to: &Path, replace: bool) -> anyhow::Result<()> {
    anyhow::ensure!(from.is_dir(), "no data directory at {}", from.display());
    // Both absolute the same way: canonicalize writes \\?\C:\… on Windows, which never starts like C:\….
    let (from_full, to_full) = (std::path::absolute(from)?, std::path::absolute(to)?);
    anyhow::ensure!(!to_full.starts_with(&from_full) && !from_full.starts_with(&to_full), "{} and {} overlap: copy into a directory of its own", from.display(), to.display());
    // A server replaced (a staging server cloned again) is still itself: its install id stays, and with it what the
    // store gave it.
    let mut kept_id = None;
    if to.exists() && std::fs::read_dir(to)?.next().is_some() {
        anyhow::ensure!(replace, "{} is not empty: --replace to replace it", to.display());
        kept_id = std::fs::read_to_string(to.join("install-id")).ok();
        std::fs::remove_dir_all(to).with_context(|| format!("removing {} (is a server using it?)", to.display()))?;
    }
    std::fs::create_dir_all(to)?;
    if let Some(id) = kept_id {
        std::fs::write(to.join("install-id"), id)?;
    }
    let mut copied = Vec::new();
    for entry in std::fs::read_dir(from)? {
        let path = entry?.path();
        if path.extension().is_none_or(|e| e != "db") {
            continue;
        }
        let name = path.file_name().unwrap_or_default().to_owned();
        let source = rusqlite::Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX)
            .with_context(|| format!("opening {}", path.display()))?;
        source.busy_timeout(std::time::Duration::from_secs(10))?;
        let target = to.join(&name);
        source
            .execute(&format!("VACUUM INTO '{}'", target.to_string_lossy().replace('\'', "''")), [])
            .with_context(|| format!("copying {}", path.display()))?;
        copied.push((name.to_string_lossy().trim_end_matches(".db").to_string(), std::fs::metadata(&target).map(|m| m.len()).unwrap_or(0)));
    }
    anyhow::ensure!(!copied.is_empty(), "no projects in {}", from.display());
    copied.sort();
    for (project, bytes) in &copied {
        println!("  {project:<20} {:>8} KiB", bytes / 1024);
    }
    println!("{} copied into {}, a server of its own: start one there with sluurp --dir {} serve", if copied.len() == 1 { "1 project".to_string() } else { format!("{} projects", copied.len()) }, to.display(), to.display());
    Ok(())
}

async fn move_channel(
    channel: &str,
    bundle: Option<&str>,
    from: Option<&str>,
    snapshot: bool,
    projects: Arc<Projects>,
    sys: Sys,
) -> anyhow::Result<()> {
    if snapshot {
        println!("snapshot before changing {channel}:");
        let dir = snapshot_all(&projects, &sys, channel).await?;
        println!("  -> {}", dir.display());
    }
    let control = projects.control().await?;
    let deployment = match (bundle, from) {
        (Some(b), _) => {
            crate::bundles::deploy(control.as_ref(), channel, b, "deploy", sys.clock.now()).await?
        }
        (None, Some(f)) => {
            crate::bundles::promote(control.as_ref(), f, channel, sys.clock.now()).await?
        }
        _ => anyhow::bail!("expected a bundle or a source channel"),
    };
    match &deployment.previous {
        Some(prev) => println!(
            "{} now serves {} (was {prev}; `sluurp rollback {}` to go back)",
            deployment.channel, deployment.bundle, deployment.channel
        ),
        None => println!("{} now serves {}", deployment.channel, deployment.bundle),
    }
    Ok(())
}

async fn rollback(channel: &str, projects: Arc<Projects>, sys: Sys) -> anyhow::Result<()> {
    let control = projects.control().await?;
    let d = crate::bundles::rollback(control.as_ref(), channel, sys.clock.now()).await?;
    println!("{} rolled back to {}", d.channel, d.bundle);
    Ok(())
}

/// A browser that can run headless: the one asked for, then the usual places.
fn find_browser(asked: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(b) = asked.or_else(|| std::env::var_os("SLUURP_BROWSER").map(PathBuf::from)) {
        return Some(b);
    }
    let mut places: Vec<PathBuf> = Vec::new();
    if cfg!(windows) {
        for base in ["PROGRAMFILES", "PROGRAMFILES(X86)", "LOCALAPPDATA"] {
            if let Some(dir) = std::env::var_os(base) {
                let dir = PathBuf::from(dir);
                places.push(dir.join(r"Google\Chrome\Application\chrome.exe"));
                places.push(dir.join(r"Microsoft\Edge\Application\msedge.exe"));
                places.push(dir.join(r"Chromium\Application\chrome.exe"));
            }
        }
    } else if cfg!(target_os = "macos") {
        places.push("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".into());
        places.push("/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge".into());
        places.push("/Applications/Chromium.app/Contents/MacOS/Chromium".into());
    }
    for name in ["google-chrome", "google-chrome-stable", "chromium", "chromium-browser", "microsoft-edge", "msedge"] {
        if let Some(path) = std::env::var_os("PATH") {
            for dir in std::env::split_paths(&path) {
                places.push(dir.join(name));
            }
        }
    }
    places.into_iter().find(|p| p.is_file())
}

/// A GET on this machine, answered as its status and body; none when nothing answers.
async fn local_get(port: u16, path: &str) -> Option<(u16, String)> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.ok()?;
    let ask = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(ask.as_bytes()).await.ok()?;
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.ok()?;
    let text = String::from_utf8_lossy(&raw).to_string();
    let status = text.split_whitespace().nth(1)?.parse().ok()?;
    let (head, body) = text.split_once("\r\n\r\n")?;
    // Chunked: the pieces joined.
    let body = if head.to_ascii_lowercase().contains("transfer-encoding: chunked") {
        let mut out = String::new();
        let mut rest = body;
        while let Some((size, after)) = rest.split_once("\r\n") {
            let n = usize::from_str_radix(size.trim(), 16).unwrap_or(0);
            if n == 0 || after.len() < n {
                break;
            }
            out.push_str(&after[..n]);
            rest = after[n..].trim_start_matches("\r\n");
        }
        out
    } else {
        body.to_string()
    };
    Some((status, body))
}

/// `sluurp test`: the app served on a fresh database, its Tests screen opened
/// in a headless browser, and what it reports printed as it comes.
#[allow(clippy::too_many_arguments)]
/// The plugin a folder is, when it is one: no page of its own, and functions, migrations or tests of a plugin.
fn plugin_under_test(dir: &Path) -> Option<String> {
    let looks = ["functions", "migrations", "tests"].iter().any(|f| dir.join(f).is_dir());
    (dir.is_dir() && looks && !dir.join("index.html").exists() && !dir.join("routes").is_dir())
        .then(|| std::fs::canonicalize(dir).ok()?.file_name()?.to_str().map(str::to_string))
        .flatten()
}

/// `sluurp test`'s app for a plugin's folder (None when `public` is not one), made in `data`: the plugin, what it
/// requires from the repository beside it, and the rest (libraries among them) installed from the registries.
pub async fn plugin_test_app(public: &Path, data: &Path, sys: &Sys) -> anyhow::Result<Option<PathBuf>> {
    let Some(name) = plugin_under_test(public) else { return Ok(None) };
    let app = data.join("app");
    copy_dir(public, &app.join("plugins").join(&name))?;
    // What it requires, from the repository beside it (billing-be needs billing), and what those require;
    // what is not there (a Pro plugin needing a public one) installed from the index.
    let mut wanted = vec![public.to_path_buf()];
    let mut fetched = Vec::new();
    while let Some(dir) = wanted.pop() {
        let manifest: serde_json::Value = std::fs::read_to_string(dir.join("plugin.json")).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
        for (key, req) in crate::plugin_registry::split_deps(&manifest).0 {
            let needed = crate::plugin_registry::dep_name(&key).0.to_string();
            let (from, to) = (dir.with_file_name(&needed), app.join("plugins").join(&needed));
            if !from.join("plugin.json").is_file() {
                fetched.push(format!("{key}@{}", req.as_str().unwrap_or("*")));
                continue;
            }
            if !to.exists() {
                copy_dir(&from, &to)?;
                wanted.push(from);
            }
        }
    }
    if !fetched.is_empty() {
        // Into this data folder's store, as `sluurp plugin add` installs: the app's store reachable first,
        // and let go of before the app's server takes the folder.
        let projects = Projects::on_disk(data.to_path_buf(), sys.clone());
        crate::vfs::serve(&app, "", projects.get(DEFAULT_PROJECT).await?).await?;
        let added = crate::plugin_registry::add_required(&app, &fetched).await;
        crate::vfs::forget(&app);
        added?;
    }
    // The packages they name, added as an install would.
    crate::plugin_registry::add_packages(&app, &crate::plugin_registry::missing_packages(&app, &crate::plugin_registry::deps_of(&app))?)?;
    std::fs::write(app.join("index.html"), format!("<!doctype html><title>{name}</title>"))?;
    Ok(Some(app))
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            copy_dir(&path, &to.join(entry.file_name()))?;
        } else {
            std::fs::copy(&path, to.join(entry.file_name()))?;
        }
    }
    Ok(())
}

/// With `--no-browser`, no browser is started: the run's address is printed, to open in one's own.
#[allow(clippy::too_many_arguments)]
async fn run_tests(public: String, grep: Option<String>, browser: Option<PathBuf>, keep: bool, timeout: u64, coverage: bool, no_browser: bool, sys: Sys) -> anyhow::Result<()> {
    if no_browser && coverage {
        anyhow::bail!("--coverage drives the browser it starts: it cannot be used with --no-browser");
    }
    let exe = if no_browser {
        None
    } else {
        Some(find_browser(browser).context("no Chrome, Edge or Chromium found; name one with --browser-path or SLUURP_BROWSER, or open the tests yourself with --no-browser")?)
    };
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let data = std::env::temp_dir().join(format!("sluurp-test-{}-{stamp}", std::process::id()));
    std::fs::create_dir_all(&data)?;
    // A superuser for the run, whose admin the browser opens signed in (from this machine only).
    let password: String = (0..24).map(|_| char::from(b'a' + (rand::random::<u8>() % 26))).collect();
    {
        use crate::auth::{Auth, SUPERUSERS};
        let projects = Projects::on_disk(data.clone(), sys.clone());
        let db = projects.get(DEFAULT_PROJECT).await?;
        let mut data = crate::storage::Record::new();
        data.insert("email".into(), serde_json::Value::String("tests@sluurp.local".into()));
        data.insert("password".into(), serde_json::Value::String(password));
        data.insert("verified".into(), serde_json::Value::Bool(true));
        db.create_record(SUPERUSERS, data, &Auth::superuser()).await?;
    }
    let _ = sys;

    // Two ports of this machine's: the host's in front (the app's pages, its bundles, the test runner) and the
    // core's behind it.
    let free = || -> std::io::Result<u16> { Ok(browser_port()?.local_addr()?.port()) };
    let (front, port) = (free()?, free()?);
    // A plugin's folder (in a plugins repository: functions, migrations, tests, no page of its own) is tested
    // installed in an app made for the run.
    let public = match plugin_test_app(Path::new(&public), &data, &sys).await? {
        Some(app) => app.to_string_lossy().to_string(),
        None => public,
    };
    let (public_dir, _) = frontends(&[public.clone()])?;
    let app_dir = public_dir.clone();
    // The app served as `sluurp serve` serves it, Bun in front: this same executable, in a process of its own.
    let mut server = std::process::Command::new(std::env::current_exe().context("this executable's path")?)
        .args(["serve", "--dir"])
        .arg(&data)
        .args(["--public", &public, "--addr", &format!("127.0.0.1:{port}"), "--front", &front.to_string(), "--admin-auto-login", "--no-hot-reload"])
        .stdout(std::process::Stdio::null())
        .spawn()
        .context("starting the app's server")?;
    for _ in 0..600 {
        if matches!(local_get(front, "/api/health").await, Some((200, _))) {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }

    // The test files asked for once before the browser comes: the first load of a
    // library they import bundles the libraries again, and the pages open then
    // are reloaded, mid-test. Done now, it is done before any test starts.
    if let Some(dir) = &app_dir {
        let mut stack = vec![dir.clone()];
        let mut asked = false;
        while let Some(d) = stack.pop() {
            let Ok(entries) = std::fs::read_dir(&d) else { continue };
            for entry in entries.flatten() {
                let path = entry.path();
                let name = entry.file_name().to_string_lossy().to_string();
                if path.is_dir() {
                    if !name.starts_with('.') && !["node_modules", "vendor", "dist", "target"].contains(&name.as_str()) {
                        stack.push(path);
                    }
                } else if name.contains(".test.")
                    && let Ok(rel) = path.strip_prefix(dir)
                {
                    let _ = local_get(front, &format!("/{}", rel.to_string_lossy().replace('\\', "/"))).await;
                    asked = true;
                }
            }
        }
        if asked {
            tokio::time::sleep(std::time::Duration::from_millis(2500)).await;
        }
    }

    let run = format!("{stamp:x}");
    let grep = grep.map(|g| format!("&grep={}", g.replace(' ', "%20"))).unwrap_or_default();
    let url = format!("http://127.0.0.1:{front}/_/?run={run}{grep}#/tests");
    let profile = data.join("browser");
    let mut child = match &exe {
        Some(exe) => {
            let child = std::process::Command::new(exe)
                .args(["--headless=new", "--disable-gpu", "--no-first-run", "--no-default-browser-check", "--window-size=1280,900"])
                .arg(format!("--user-data-dir={}", profile.display()))
                // Measuring: opened blank and driven over DevTools, so coverage is on before the page loads.
                .args(if coverage { vec!["--remote-debugging-port=0".to_string(), "about:blank".to_string()] } else { vec![url.clone()] })
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .with_context(|| format!("starting {}", exe.display()))?;
            println!("Running tests in {}", exe.display());
            Some(child)
        }
        None => {
            println!("Open {url} in a browser on this machine to run the tests");
            None
        }
    };
    let mut cdp = None;
    if coverage {
        let mut c = crate::coverage::Cdp::connect(&profile).await?;
        c.cover_page(&url).await?;
        cdp = Some(c);
    }

    let started = std::time::Instant::now();
    let mut printed = 0usize;
    let mut outcome: Option<(usize, usize, usize)> = None;
    while started.elapsed().as_secs() < timeout {
        tokio::time::sleep(std::time::Duration::from_millis(400)).await;
        let Some((200, body)) = local_get(port, &format!("/_/tests/report?run={run}")).await else { continue };
        let Ok(report) = serde_json::from_str::<serde_json::Value>(&body) else { continue };
        let results = report["results"].as_array().cloned().unwrap_or_default();
        for r in results.iter().skip(printed) {
            let title = r["title"].as_array().map(|t| t.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join(" › ")).unwrap_or_default();
            let ms = r["ms"].as_f64().unwrap_or(0.0).round();
            match r["status"].as_str() {
                Some("passed") => println!("  ✓ {} › {title} ({ms} ms)", r["file"].as_str().unwrap_or("")),
                Some("skipped") => println!("  - {} › {title} (skipped)", r["file"].as_str().unwrap_or("")),
                _ => println!("  ✗ {} › {title} ({ms} ms)\n      {}", r["file"].as_str().unwrap_or(""), r["error"].as_str().unwrap_or("").replace('\n', "\n      ")),
            }
        }
        printed = results.len();
        if report["done"].as_bool() == Some(true) {
            let count = |s: &str| results.iter().filter(|r| r["status"].as_str() == Some(s)).count();
            outcome = Some((count("passed"), count("failed"), count("skipped")));
            break;
        }
    }
    if let Some(c) = cdp.as_mut() {
        match c.take().await {
            Ok(scripts) => report_coverage(front, &scripts, app_dir.as_deref()).await,
            Err(e) => eprintln!("no coverage: {e}"),
        }
    }
    if let Some(child) = child.as_mut() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let _ = server.kill();
    let _ = server.wait();
    if !keep {
        let _ = std::fs::remove_dir_all(&data);
    } else {
        println!("Kept the run's data in {}", data.display());
    }
    match outcome {
        Some((passed, 0, skipped)) => {
            println!("{passed} passed{}", if skipped > 0 { format!(", {skipped} skipped") } else { String::new() });
            Ok(())
        }
        Some((passed, failed, _)) => anyhow::bail!("{failed} failed, {passed} passed"),
        None if printed == 0 => anyhow::bail!("the tests did not start in {timeout} s"),
        None => anyhow::bail!("the tests did not finish in {timeout} s"),
    }
}

/// The app's own modules among what ran, by source line: a table, and coverage/lcov.info.
async fn report_coverage(port: u16, scripts: &[serde_json::Value], app: Option<&std::path::Path>) {
    let mut files = std::collections::BTreeMap::new();
    for script in scripts {
        let Some(url) = script["url"].as_str() else { continue };
        let Some(path) = url.strip_prefix(&format!("http://127.0.0.1:{port}")) else { continue };
        let bare = path.split('?').next().unwrap_or(path);
        // The app's code only: not Sluurp's, the libraries, the admin or the tests themselves.
        let theirs = bare.starts_with("/_/") || bare.starts_with("/_sluurp") || bare.starts_with("/kit/") || bare.starts_with("/sluurp") || bare.contains(".test.");
        if theirs || !(bare.ends_with(".tsx") || bare.ends_with(".ts") || bare.ends_with(".jsx") || bare.ends_with(".js")) {
            continue;
        }
        let Some((200, js)) = local_get(port, path).await else { continue };
        let functions = script["functions"].as_array().cloned().unwrap_or_default();
        if let Some((source, lines)) = crate::coverage::lines_of(&js, &functions) {
            // Named as written (islands/price.tsx), from the source map; else as served.
            let named = source.trim_start_matches('/').to_string();
            let file = if named.is_empty() { bare.trim_start_matches('/').to_string() } else { named };
            let merged: &mut crate::coverage::Lines = files.entry(file).or_default();
            for (l, n) in lines {
                let e = merged.entry(l).or_insert(0);
                *e = (*e).max(n);
            }
        }
    }
    // Pages rendered on the server run there, not in the browser: listed as such when nothing measured them.
    let _ = app;
    if files.is_empty() {
        println!("Coverage: none of the app's own modules ran in the browser.");
        return;
    }
    println!("\nCoverage (lines run in the browser):");
    let (mut all, mut hit) = (0usize, 0usize);
    for (file, lines) in &files {
        let h = lines.values().filter(|n| **n > 0).count();
        all += lines.len();
        hit += h;
        println!("  {:>5.1}%  {file}  ({h}/{})", 100.0 * h as f64 / lines.len().max(1) as f64, lines.len());
    }
    println!("  {:>5.1}%  all  ({hit}/{all})", 100.0 * hit as f64 / all.max(1) as f64);
    let _ = std::fs::create_dir_all("coverage");
    if std::fs::write("coverage/lcov.info", crate::coverage::lcov(&files)).is_ok() {
        println!("  written to coverage/lcov.info");
    }
}

/// `sluurp outbound`: the outbound rules of a project, as Settings shows them.
async fn env_command(command: EnvCommand, project: String, projects: Arc<Projects>) -> anyhow::Result<()> {
    match command {
        EnvCommand::Enc { value } => println!("{}", crate::config::encrypt(&value)?),
        EnvCommand::Dec { value } => {
            let value = value.trim();
            let value = if value.starts_with("ENC(") { value.to_string() } else { format!("ENC({value})") };
            println!("{}", crate::config::decrypt(&value)?);
        }
        EnvCommand::Encrypt { files } => {
            for file in files {
                let text = std::fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
                let (out, n) = crate::config::encrypt_file(&text)?;
                if n > 0 {
                    std::fs::write(&file, out)?;
                }
                println!("{}: {n} encrypted", file.display());
            }
        }
        EnvCommand::Rotate { files } => {
            for file in files {
                let text = std::fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
                let mut n = 0;
                let mut out = String::new();
                for line in text.split_inclusive('\n') {
                    let new = match line.split_once('=') {
                        Some((k, v)) if v.trim().starts_with("ENC(") => match crate::config::reencrypt(v.trim())? {
                            Some(e) => {
                                n += 1;
                                format!("{k}={e}{}", if line.ends_with('\n') { "\n" } else { "" })
                            }
                            None => line.to_string(),
                        },
                        _ => line.to_string(),
                    };
                    out.push_str(&new);
                }
                if n > 0 {
                    std::fs::write(&file, out)?;
                }
                println!("{}: {n} encrypted again", file.display());
            }
            let n = crate::config::rotate_kept(projects.get(&project).await?.as_ref()).await?;
            println!("kept by the admin: {n} encrypted again");
        }
    }
    Ok(())
}

async fn outbound(command: OutboundCommand, project: String, projects: Arc<Projects>) -> anyhow::Result<()> {
    use serde_json::json;
    use crate::webapi::{LOCKED_SETTING, RULES_SETTING, SEEN_SETTING};
    let db = projects.get(&project).await?;
    match command {
        OutboundCommand::List => {
            let rules = db.setting(RULES_SETTING).await?.unwrap_or_default();
            let only = db.setting(LOCKED_SETTING).await?.as_deref() == Some("1");
            println!("Only these: {}", if only { "on" } else { "off" });
            println!("Rules:");
            for l in rules.lines().filter(|l| !l.trim().is_empty()) {
                println!("  {l}");
            }
            println!("Learned:");
            let seen: std::collections::BTreeMap<String, Vec<String>> = db.setting(SEEN_SETTING).await?.and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
            for (who, hosts) in seen {
                println!("  {who}: {}", hosts.join(", "));
            }
        }
        OutboundCommand::Add { rules } => crate::app_migrations::apply_outbound(db.as_ref(), &json!({ "add": rules })).await?,
        OutboundCommand::Remove { rules } => crate::app_migrations::apply_outbound(db.as_ref(), &json!({ "remove": rules })).await?,
        OutboundCommand::Only { on } => {
            let on = matches!(on.as_str(), "on" | "true" | "yes" | "1");
            crate::app_migrations::apply_outbound(db.as_ref(), &json!({ "only": on })).await?;
            println!("Only these: {}", if on { "on" } else { "off" });
        }
        OutboundCommand::Check { host, script } => {
            let rules = db.setting(RULES_SETTING).await?.unwrap_or_default();
            println!("{}", match crate::webapi::verdict(&rules, &script, &host) {
                Some(true) => "allowed by a rule",
                Some(false) => "blocked by a rule",
                None => "no rule: learned hosts and Only these decide",
            });
        }
    }
    Ok(())
}

fn tailwind_command(files: &[PathBuf], css: Option<&Path>) -> anyhow::Result<()> {
    use crate::tailwind::{custom, generate_from};
    use std::io::Read;
    let mut sources = Vec::new();
    for file in files {
        sources.push(std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?);
    }
    if files.is_empty() {
        let mut input = String::new();
        std::io::stdin().read_to_string(&mut input)?;
        sources.push(input);
    }
    let app_css = match css {
        Some(path) => std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?,
        None => String::new(),
    };
    sources.push(app_css.clone());
    let sheet = generate_from(sources.iter().map(String::as_str));
    print!("{}", sheet.css);
    print!("{}", custom::expand(&app_css, &sheet.declared).unwrap_or(app_css));
    Ok(())
}

/// A secret typed in the terminal, a star shown for each character.
fn ask_secret(prompt: &str) -> anyhow::Result<String> {
    use crossterm::event::{Event, KeyCode, KeyEventKind, KeyModifiers, read};
    use std::io::Write;
    let mut out = std::io::stderr();
    write!(out, "{prompt}")?;
    out.flush()?;
    crossterm::terminal::enable_raw_mode()?;
    let mut secret = String::new();
    let result = loop {
        match read() {
            Ok(Event::Key(k)) if k.kind != KeyEventKind::Release => match k.code {
                KeyCode::Enter => break Ok(()),
                KeyCode::Char('c') if k.modifiers.contains(KeyModifiers::CONTROL) => break Err(anyhow::anyhow!("cancelled")),
                KeyCode::Backspace => {
                    if secret.pop().is_some() {
                        let _ = write!(out, "\x08 \x08");
                    }
                }
                KeyCode::Char(c) => {
                    secret.push(c);
                    let _ = write!(out, "*");
                }
                _ => {}
            },
            Ok(_) => {}
            Err(e) => break Err(e.into()),
        }
        let _ = out.flush();
    };
    crossterm::terminal::disable_raw_mode()?;
    writeln!(out)?;
    result.map(|_| secret)
}

async fn superuser(
    email: String,
    password: String,
    project: String,
    projects: Arc<Projects>,
) -> anyhow::Result<()> {
    use serde_json::Value;
    use crate::auth::{Auth, SUPERUSERS};
    use crate::storage::Record;

    let db = projects.get(&project).await?;
    let admin = Auth::superuser();

    let mut data = Record::new();
    data.insert("email".into(), Value::String(email.clone()));
    data.insert("password".into(), Value::String(password));

    match db.auth_lookup(SUPERUSERS, &email).await? {
        Some(existing) => {
            db.update_record(SUPERUSERS, &existing.id, data, &admin)
                .await?;
            println!("updated superuser {email} in project {project}");
        }
        None => {
            data.insert("verified".into(), Value::Bool(true));
            db.create_record(SUPERUSERS, data, &admin).await?;
            println!("created superuser {email} in project {project}");
        }
    }
    Ok(())
}

async fn migrations(project: String, projects: Arc<Projects>) -> anyhow::Result<()> {
    // Opening a project migrates it, so by the time this prints the database
    // is already current.
    let db = projects.get(&project).await?;
    let applied = db.migration_status().await?;

    println!("project {project}: {} migrations applied", applied.len());
    for (version, name, at) in &applied {
        println!("  {version:>4}  {name:<28} {at}");
    }
    let latest = crate::storage::migrations::latest_version();
    match applied.last().map(|(v, _, _)| *v).unwrap_or(0) {
        current if current == latest => println!("up to date (schema version {latest})"),
        current => println!("at {current}, this binary knows up to {latest}"),
    }
    Ok(())
}

async fn schema(command: SchemaCommand, projects: Arc<Projects>) -> anyhow::Result<()> {
    let read = |file: &PathBuf| -> anyhow::Result<Vec<crate::schema::NewCollection>> {
        let text =
            std::fs::read_to_string(file).with_context(|| format!("reading {}", file.display()))?;
        let doc: api::ImportDoc =
            serde_json::from_str(&text).with_context(|| format!("parsing {}", file.display()))?;
        Ok(doc.collections)
    };
    match command {
        SchemaCommand::Plan {
            file,
            project,
            json,
        } => {
            let db = projects.get(&project).await?;
            let plan = crate::schema_sync::plan(db.as_ref(), &read(&file)?).await?;
            if json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&crate::schema_sync::as_json(&plan))?
                );
            } else {
                print!("{}", crate::schema_sync::describe(&plan, false));
            }
        }
        SchemaCommand::Apply {
            file,
            project,
            drop,
        } => {
            let db = projects.get(&project).await?;
            let plan = crate::schema_sync::apply(db.as_ref(), read(&file)?, drop).await?;
            print!("{}", crate::schema_sync::describe(&plan, drop));
            if !plan.changes.is_empty() {
                println!(
                    "
Applied."
                );
            }
        }
    }
    Ok(())
}

async fn import(file: PathBuf, project: String, public: Option<PathBuf>, projects: Arc<Projects>) -> anyhow::Result<()> {
    let text =
        std::fs::read_to_string(&file).with_context(|| format!("reading {}", file.display()))?;
    let doc: serde_json::Value =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", file.display()))?;

    let db = projects.get(&project).await?;
    // The app's plugins' collections are made first, as the server's start makes them, so their sections land.
    if let Some(root) = &public {
        crate::plugin_registry::take_in(root, "", db.clone()).await?;
        for (dir, key) in crate::plugin_migrations_of(root) {
            crate::app_migrations::run(db.clone(), &key, &dir, &crate::sys::Sys::production(), false, None, Some(root)).await?;
        }
    }
    let report = api::import_with_plugins(db, public.as_deref(), doc).await?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}

/// Build a binary that serves `source`.
fn compile(source: PathBuf, out: Option<PathBuf>, schema: Option<PathBuf>) -> anyhow::Result<()> {
    let source = source
        .canonicalize()
        .with_context(|| format!("{} does not exist", source.display()))?;

    let name = source
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "app".into());
    let out = out.unwrap_or_else(|| {
        let mut path = PathBuf::from(&name);
        if cfg!(windows) {
            path.set_extension("exe");
        }
        path
    });

    let mut entries = crate::compile::collect(&source)?;
    let files = entries.len();

    // Explicit, then beside the directory, then inside it. Beside comes
    // first because that is where a data model naturally lives: it belongs
    // to the app rather than to its frontend, and serving it would be wrong.
    let schema = schema
        .or_else(|| beside(&source, "schema.json"))
        .filter(|path| path.is_file());

    if let Some(path) = &schema {
        let contents =
            std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
        // Parsed now rather than on somebody's first run, when the only
        // thing to do about it would be to refuse to start.
        serde_json::from_slice::<api::ImportDoc>(&contents)
            .with_context(|| format!("{} is not an import document", path.display()))?;
        entries.push(crate::compile::Entry {
            path: crate::compile::SCHEMA.into(),
            contents,
        });
    }

    let payload = crate::compile::pack(&entries);
    crate::compile::write_binary(&payload, &out)?;

    let total = std::fs::metadata(&out)?.len();
    println!(
        "{} — {files} files, {:.1} MB",
        out.display(),
        total as f64 / 1_048_576.0
    );
    match &schema {
        Some(path) => println!("schema: {} (applied on first run)", path.display()),
        None => println!("no schema packed; the database starts empty"),
    }
    Ok(())
}

/// A file next to a directory, or inside it.
fn beside(source: &Path, name: &str) -> Option<PathBuf> {
    let outside = source.parent().map(|parent| parent.join(name));
    outside
        .filter(|path| path.is_file())
        .or_else(|| Some(source.join(name)))
}

/// `host:port` with either part replaced; an IPv6 host gets its brackets.
fn with_host_port(addr: &str, host: Option<&str>, port: Option<u16>) -> String {
    let (h, p) = addr.rsplit_once(':').unwrap_or((addr, "8090"));
    let h = host.map(|h| if h.contains(':') && !h.starts_with('[') { format!("[{h}]") } else { h.to_string() }).unwrap_or_else(|| h.to_string());
    format!("{h}:{}", port.map(|p| p.to_string()).unwrap_or_else(|| p.to_string()))
}

/// Serve the app inside this binary.
async fn run_embedded(
    payload: Vec<u8>,
    dir: PathBuf,
    listen: Option<String>,
    no_browser: bool,
    sys: Sys,
    // Told the address once it is listening, when a window is waiting for it.
    ready: Option<std::sync::mpsc::Sender<String>>,
) -> anyhow::Result<()> {
    let name = crate::compile::own_name();

    // `--dir` is global and has a default, so it cannot be told apart from
    // nothing at all here. A compiled app therefore uses the platform's
    // directory unless the default was changed.
    let data = if dir == *"sluurp_data" {
        crate::compile::data_directory(&name)
    } else {
        dir
    };
    std::fs::create_dir_all(&data).with_context(|| format!("creating {}", data.display()))?;

    let app = crate::compile::extract(&payload, &data)?;
    let projects = Arc::new(Projects::on_disk(data.clone(), sys.clone()));

    if let Some(schema) = crate::compile::schema_of(&payload)? {
        apply_schema_once(&schema, &projects).await?;
    }

    let (listener, addr) = match listen {
        Some(addr) => {
            let listener = listen_on(&addr).await?;
            let bound = listener.local_addr()?;
            (listener, bound)
        }
        None => bind_somewhere().await?,
    };

    // `0.0.0.0` is not somewhere a browser can go. Whoever asked for it is
    // exposing the app deliberately and knows which address they mean.
    let shown = if addr.ip().is_unspecified() {
        format!("127.0.0.1:{}", addr.port())
    } else {
        addr.to_string()
    };
    let url = format!("http://{shown}/");

    tracing::info!(app = %name, data = %data.display(), "serving");
    println!("{name} is running at {url}");
    println!("Press Ctrl-C to stop.");

    if addr.ip().is_unspecified() {
        println!("Reachable from other machines on this network.");
    }
    match &ready {
        Some(tell) => {
            let _ = tell.send(url.clone());
        }
        None if !no_browser => open_browser(&url),
        None => {}
    }
    serve_on(
        listener,
        Some(app),
        Vec::new(),
        None,
        false,
        // Nothing is being edited inside a compiled binary, so nothing needs
        // watching — and the watcher would be watching a cache directory.
        false,
        None,
        None,
        projects,
        sys,
    )
    .await
}

/// Apply the packed schema, but only to a database that has none.
///
/// The check is for collections rather than a marker, because that is the
/// question being asked: an app whose data model is already there must not
/// have seed rows written over what somebody has since done with them. A
/// second run is a person reopening their application, not a fresh install.
async fn apply_schema_once(schema: &str, projects: &Arc<Projects>) -> anyhow::Result<()> {
    let db = projects
        .get(DEFAULT_PROJECT)
        .await
        .context("opening the default project")?;

    // Collections the app could have made, which is not the same as any
    // collections at all: a fresh database already has the managed ones, so
    // asking whether the list is empty answers "no" on the very first run
    // and the schema is never applied. The binary then serves a frontend
    // that 404s on every request, which is exactly the failure this was
    // added to fix — wearing a different hat.
    let existing = db.list_collections().await?;
    if existing.iter().any(|c| !c.name.starts_with('_')) {
        return Ok(());
    }

    let doc: api::ImportDoc =
        serde_json::from_str(schema).context("the embedded schema is not an import document")?;
    // The cause is included rather than wrapped away. "applying the embedded
    // schema" on its own says which step failed and nothing about why, and
    // the person reading it cannot open the file to look — it is inside the
    // binary.
    let report = api::apply_import(db.as_ref(), doc)
        .await
        .map_err(|error| anyhow::anyhow!("applying the embedded schema: {error}"))?;
    tracing::info!("applied the app's schema on first run");
    tracing::debug!("{}", serde_json::to_string(&report).unwrap_or_default());
    Ok(())
}

/// The first port that will have us, starting at 8080.
///
/// A fixed port is wrong for something people may run twice, and a random one
/// is wrong for something they may bookmark. So: the expected port when it is
/// free, the next one when it is not — and the address is printed either way,
/// because a second copy silently landing somewhere else looks exactly like
/// the first one having failed.
async fn bind_somewhere() -> anyhow::Result<(tokio::net::TcpListener, std::net::SocketAddr)> {
    for port in 8080..8100 {
        let candidate = format!("127.0.0.1:{port}");
        if let Ok(listener) = tokio::net::TcpListener::bind(&candidate).await {
            let addr = listener.local_addr()?;
            return Ok((listener, addr));
        }
    }
    // Twenty in use is unusual enough that asking the operating system to
    // choose is better than refusing to start.
    let listener = browser_port().context("binding a port")?;
    listener.set_nonblocking(true)?;
    let listener = tokio::net::TcpListener::from_std(listener)?;
    let addr = listener.local_addr()?;
    Ok((listener, addr))
}

/// The Fetch standard's "bad ports": browsers and `fetch` refuse them (6000, 10080…).
const BAD_PORTS: &[u16] = &[
    1, 7, 9, 11, 13, 15, 17, 19, 20, 21, 22, 23, 25, 37, 42, 43, 53, 69, 77, 79, 87, 95, 101, 102, 103, 104, 109, 110, 111, 113, 115, 117,
    119, 123, 135, 137, 139, 143, 161, 179, 389, 427, 465, 512, 513, 514, 515, 526, 530, 531, 532, 540, 548, 554, 556, 563, 587, 601, 636,
    989, 990, 993, 995, 1719, 1720, 1723, 2049, 3659, 4045, 4190, 5060, 5061, 6000, 6566, 6665, 6666, 6667, 6668, 6669, 6679, 6697, 10080,
];

/// A port of this machine's, chosen by the system, that a browser will open: where the system's range reaches below
/// 49152 (Windows with Docker or WSL), its pick can be one browsers refuse, which is held while another is taken.
fn browser_port() -> std::io::Result<std::net::TcpListener> {
    let mut held = Vec::new();
    loop {
        let listener = std::net::TcpListener::bind("127.0.0.1:0")?;
        if !BAD_PORTS.contains(&listener.local_addr()?.port()) {
            return Ok(listener);
        }
        held.push(listener);
    }
}

/// Show the app to whoever started it.
///
/// Best effort on purpose: a machine with no browser, or no desktop at all,
/// is a machine where the printed URL is the answer. Failing to open one is
/// not a reason to refuse to serve.
fn open_browser(url: &str) {
    let opened = if cfg!(target_os = "windows") {
        std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .spawn()
    } else if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).spawn()
    } else {
        std::process::Command::new("xdg-open").arg(url).spawn()
    };

    if let Err(error) = opened {
        tracing::debug!("could not open a browser: {error}");
    }
}

/// How many files a folder holds, and how many bytes.
fn size_of(dir: &std::path::Path) -> (u64, u64) {
    let mut stack = vec![dir.to_path_buf()];
    let (mut files, mut bytes) = (0, 0);
    while let Some(d) = stack.pop() {
        let Ok(read) = std::fs::read_dir(&d) else {
            continue;
        };
        for entry in read.flatten() {
            match entry.metadata() {
                Ok(m) if m.is_dir() => stack.push(entry.path()),
                Ok(m) => {
                    files += 1;
                    bytes += m.len();
                }
                Err(_) => {}
            }
        }
    }
    (files, bytes)
}

pub(crate) fn human_bytes(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
        b if b >= 1 << 10 => format!("{:.1} KB", b as f64 / 1024.0),
        b => format!("{b} B"),
    }
}

/// A listening socket with room for a burst of new connections: the
/// default backlog of 128 drops them when thousands arrive at once.
async fn listen_on(addr: &str) -> anyhow::Result<tokio::net::TcpListener> {
    let at = tokio::net::lookup_host(addr)
        .await
        .with_context(|| format!("binding {addr}"))?
        .next()
        .with_context(|| format!("binding {addr}: no address"))?;
    let socket = if at.is_ipv4() {
        tokio::net::TcpSocket::new_v4()?
    } else {
        tokio::net::TcpSocket::new_v6()?
    };
    #[cfg(unix)]
    socket.set_reuseaddr(true)?;
    socket.bind(at).with_context(|| format!("binding {addr}"))?;
    Ok(socket.listen(8192)?)
}

/// Every connection is an open file, and Linux allows a process 1024 unless
/// told otherwise: the wall at a thousand clients. The hard limit is
/// usually far higher, and a process may raise its own soft limit to it.
fn raise_open_files() {
    #[cfg(unix)]
    unsafe {
        let mut limit = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        if libc::getrlimit(libc::RLIMIT_NOFILE, &mut limit) == 0 && limit.rlim_cur < limit.rlim_max {
            // macOS refuses more than OPEN_MAX for the soft limit.
            #[cfg(target_os = "macos")]
            let want = limit.rlim_max.min(10240);
            #[cfg(not(target_os = "macos"))]
            let want = limit.rlim_max;
            limit.rlim_cur = want;
            libc::setrlimit(libc::RLIMIT_NOFILE, &limit);
        }
    }
}

/// Where the server's log goes.
///
/// To the console, for a person: what happened, without a line per request.
/// With `SLUURP_LOG_FORMAT=json`, the console gets JSON lines instead, one
/// object an event, for a container's log collector. With `SLUURP_LOG_FILE`,
/// JSON lines also go to that file, a new one each day and the last 14 kept,
/// for Grafana (Loki), Splunk, Datadog or the ELK stack to read. Both carry
/// every request as an event of its own (`target: "sluurp::http"`).
///
/// `RUST_LOG` still says how much, as it did.
fn logging(default: &str) -> Option<tracing_appender::non_blocking::WorkerGuard> {
    use tracing_subscriber::{EnvFilter, Layer, layer::SubscriberExt, util::SubscriberInitExt};
    let wanted = || EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new(default));
    let json_console = std::env::var("SLUURP_LOG_FORMAT").is_ok_and(|f| f.eq_ignore_ascii_case("json"));
    let console = if json_console {
        tracing_subscriber::fmt::layer().json().flatten_event(true).with_current_span(false).with_filter(wanted().add_directive("sluurp::http=info".parse().expect("a directive"))).boxed()
    } else {
        // Coloured for a terminal; plain in a file, a pipe or a service's journal.
        let ansi = std::io::IsTerminal::is_terminal(&std::io::stdout()) && std::env::var_os("NO_COLOR").is_none();
        tracing_subscriber::fmt::layer().with_ansi(ansi).with_filter(wanted().add_directive("sluurp::http=off".parse().expect("a directive"))).boxed()
    };
    let (file, guard) = match std::env::var_os("SLUURP_LOG_FILE").filter(|v| !v.is_empty()).map(PathBuf::from) {
        Some(path) => {
            let dir = path.parent().filter(|d| !d.as_os_str().is_empty()).map(PathBuf::from).unwrap_or_else(|| PathBuf::from("."));
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "sluurp.log".into());
            let _ = std::fs::create_dir_all(&dir);
            match tracing_appender::rolling::Builder::new()
                .rotation(tracing_appender::rolling::Rotation::DAILY)
                .filename_prefix(name)
                .max_log_files(14)
                .build(&dir)
            {
                Ok(appender) => {
                    let (writer, guard) = tracing_appender::non_blocking(appender);
                    let layer = tracing_subscriber::fmt::layer()
                        .json()
                        .flatten_event(true)
                        .with_current_span(false)
                        .with_ansi(false)
                        .with_writer(writer)
                        .with_filter(wanted().add_directive("sluurp::http=info".parse().expect("a directive")));
                    (Some(layer.boxed()), Some(guard))
                }
                Err(e) => {
                    eprintln!("SLUURP_LOG_FILE: can't write logs to {}: {e}", dir.display());
                    (None, None)
                }
            }
        }
        None => (None, None),
    };
    tracing_subscriber::registry().with(console).with(file).init();
    guard
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clone_replaced_keeps_its_own_install_id() {
        let root = std::env::temp_dir().join(format!("sluurp-clone-{}", std::process::id()));
        let (from, to) = (root.join("from"), root.join("to"));
        std::fs::create_dir_all(&from).unwrap();
        rusqlite::Connection::open(from.join("default.db")).unwrap().execute_batch("CREATE TABLE t (x); INSERT INTO t VALUES (1);").unwrap();
        std::fs::write(from.join("install-id"), "production-id").unwrap();
        clone_data(&from, &to, false).unwrap();
        assert!(!to.join("install-id").exists(), "a new clone is a server of its own");
        std::fs::write(to.join("install-id"), "staging-id").unwrap();
        clone_data(&from, &to, true).unwrap();
        assert_eq!(std::fs::read_to_string(to.join("install-id")).unwrap(), "staging-id");
        assert!(to.join("default.db").exists());
        let _ = std::fs::remove_dir_all(&root);
    }
}
