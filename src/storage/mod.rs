pub mod attach;
pub mod filter;
pub mod migrations;
pub mod node;
pub mod sqlite;
pub mod temporal;

use crate::apps::App;
use crate::auth::Auth;
use crate::bundles::{BundleFile, Deployment, Manifest};
use crate::error::Result;
use crate::gitsync::AppSource;
use crate::metrics::Bucket;
use crate::schema::{Collection, NewCollection};
use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::PathBuf;

/// A record is an open map: the schema lives in `__collections`, not in Rust
/// types, because collections are defined at runtime by the user.
pub type Record = serde_json::Map<String, Value>;

/// What a login attempt needs to know about a stored identity.
#[derive(Debug, Clone)]
pub struct AuthLookup {
    pub id: String,
    pub email: String,
    pub password_hash: String,
    pub verified: bool,
    /// Mixed into this record's signing key; rotating it revokes its tokens.
    pub token_key: String,
}

/// One person's authenticator app, as the server knows it.
#[derive(Debug, Clone)]
pub struct TwoFactor {
    /// The identity collection, not an application's profile of it.
    pub collection: String,
    pub record: String,
    /// Base32, as an authenticator app would be told it.
    pub secret: String,
    /// On only once a code from the app has been typed back.
    pub enabled: bool,
    /// The time step of the last code accepted, so none is accepted twice.
    pub last_step: Option<i64>,
}

fn default_page() -> u32 {
    1
}
fn default_per_page() -> u32 {
    30
}

/// A count, total or average of a collection's rows, grouped.
///
/// `group` is up to two fields, each optionally bucketed when it holds a
/// date: `created:month`, `date:day`, `birthday:year`. `op` is `count`,
/// `sum`, `avg`, `min` or `max`; every one but `count` needs a `field`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct AggregateQuery {
    #[serde(default, deserialize_with = "comma_list")]
    pub group: Vec<String>,
    #[serde(default = "count_op")]
    pub op: String,
    #[serde(default)]
    pub field: Option<String>,
    #[serde(default)]
    pub filter: Option<String>,
    /// Only the rows these words find (see `ListQuery::search`).
    #[serde(default)]
    pub search: Option<String>,
    /// As the collection stood then (see `ListQuery::as_of`).
    #[serde(default, rename = "asOf")]
    pub as_of: Option<String>,
    /// `-value` for the largest first (the most used tags), `value` for the smallest; by the groups otherwise.
    #[serde(default)]
    pub sort: Option<String>,
    /// At most so many groups (1000 when unset).
    #[serde(default)]
    pub limit: Option<u32>,
}

fn count_op() -> String {
    "count".into()
}

fn comma_list<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Vec<String>, D::Error> {
    let raw = String::deserialize(d)?;
    Ok(raw
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect())
}

#[derive(Debug, Clone, Deserialize)]
pub struct ListQuery {
    #[serde(default = "default_page")]
    pub page: u32,
    #[serde(default = "default_per_page", rename = "perPage")]
    pub per_page: u32,
    /// Comma separated, `-` prefix for descending: `-created_at,name`.
    #[serde(default)]
    pub sort: Option<String>,
    #[serde(default)]
    pub filter: Option<String>,
    /// Words to find in the collection's searchable fields; see
    /// `Field::searchable`.
    #[serde(default)]
    pub search: Option<String>,
    /// As the collection stood at this date or time, for one that keeps its
    /// history (`2026-06-30`, `2026-06-30T17:00:00Z`).
    #[serde(default, rename = "asOf")]
    pub as_of: Option<String>,
    /// Leave the total uncounted (`totalItems` and `totalPages` are -1): a page of a large list without a
    /// count of everything that matches, which is most of what it costs.
    #[serde(default, rename = "skipTotal")]
    pub skip_total: bool,
}

/// One entry of a document's change log (see `Storage::log_document`).
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct DocumentChange {
    #[serde(default)]
    pub seq: i64,
    pub kind: String,
    pub id: String,
    pub action: String,
    pub at: String,
    pub who: String,
    #[serde(default)]
    pub reason: Option<String>,
    pub row: serde_json::Value,
}

impl Default for ListQuery {
    fn default() -> Self {
        ListQuery {
            page: default_page(),
            per_page: default_per_page(),
            sort: None,
            filter: None,
            search: None,
            as_of: None,
            skip_total: false,
        }
    }
}

impl ListQuery {
    pub const MAX_PER_PAGE: u32 = 500;

    /// Clamp rather than reject: a caller asking for 10_000 rows gets 500,
    /// which is friendlier than a 400 and still bounds memory.
    pub fn normalized(&self) -> (u32, u32) {
        let per_page = self.per_page.clamp(1, Self::MAX_PER_PAGE);
        let page = self.page.max(1);
        (page, per_page)
    }
}

/// One row of `_translations`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranslationRow {
    pub id: String,
    /// Empty for published; a session's id for a draft.
    pub session: String,
    pub key: String,
    pub locale: String,
    pub text: String,
    pub updated_at: String,
    pub updated_by: String,
}

#[derive(Debug, Serialize)]
pub struct Page {
    pub page: u32,
    #[serde(rename = "perPage")]
    pub per_page: u32,
    /// -1 when it was not counted (`skipTotal`).
    #[serde(rename = "totalItems")]
    pub total_items: i64,
    #[serde(rename = "totalPages")]
    pub total_pages: i64,
    pub items: Vec<Record>,
}

/// One project's data. Every method is project-local by construction: the
/// implementation owns a single database, so nothing in the query path can
/// accidentally read across tenants.
///
/// This is also the sharding seam. A project is the unit that moves between
/// nodes, so as long as no query spans two of these, distributing them later
/// is a routing problem rather than a distributed-join problem.
///
/// Record methods take the caller's `Auth` because API rules are enforced in
/// the same SQL that fetches the rows. Filtering after the fact would both
/// break pagination counts and risk a path that forgets to filter at all.
/// A sign-in the callback is completing.
#[derive(Debug, Clone)]
pub struct PendingSignIn {
    pub provider: String,
    pub collection: String,
    pub verifier: String,
    pub redirect: String,
}

tokio::task_local! {
    /// Who writes, for `created_by` and `updated_by`, when no person does and the call's `Auth` doesn't
    /// say: a migration (`migration:V2`) running an import document.
    pub static ACTOR: String;
}

/// The writer to record: the person, else what the call or the task says, else `system`.
pub fn actor_of(auth: &crate::auth::Auth) -> String {
    auth.id.clone().or_else(|| auth.actor.clone()).or_else(|| ACTOR.try_with(Clone::clone).ok()).unwrap_or_else(|| "system".into())
}

#[async_trait]
pub trait Storage: Send + Sync + 'static {
    /// The clock and the ids this database writes with.
    fn sys(&self) -> &crate::sys::Sys;

    /// Bring this database up to the schema this binary expects.
    async fn migrate(&self) -> Result<()>;

    /// Migrations this database has applied, oldest first.
    async fn migration_status(&self) -> Result<Vec<(i64, String, String)>>;

    /// Write a consistent copy of this project to `path`.
    ///
    /// Taken without blocking writers, so it is safe to call on a live
    /// server — which is the point: a snapshot is only useful if taking one
    /// is cheap enough that it happens before every risky change.
    async fn snapshot(&self, path: PathBuf) -> Result<u64>;

    /// Every page of this project's file, in order, as one moment has them: `visit` gets each page's
    /// number and bytes, inside one read transaction, so writers go on and nothing is copied whole
    /// first. Answers the page size. What lets a backup keep only the pages that changed (`backups`).
    async fn read_pages(&self, visit: Box<dyn for<'a> FnMut(u32, &'a [u8]) -> Result<()> + Send>) -> Result<u32>;

    /// Put this project back as a snapshot has it, in place: every page of
    /// the file copied in by SQLite's backup API, in one step, under the
    /// write lock, so a reader sees it as it was or as it is now and never
    /// between. The connections stay open. For undoing what just went wrong
    /// (a migration that failed), not for going back a week: whatever was
    /// written since the snapshot is gone with it.
    async fn restore(&self, from: PathBuf) -> Result<()>;

    /// The file was written by something else (a swarm's leader, its pages applied here): what was kept in memory
    /// from it is read again.
    fn changed_beneath(&self) {}

    /// This project's token signing secret, created during migration.
    async fn jwt_secret(&self) -> Result<String>;

    /// Find an identity by email in an auth collection.
    async fn auth_lookup(&self, collection: &str, email: &str) -> Result<Option<AuthLookup>>;

    /// The signing key component for one record, used to verify a presented
    /// token. `None` when the record or collection does not exist.
    async fn token_key(&self, collection: &str, id: &str) -> Result<Option<String>>;

    /// Remember a link that has been sent, by its token's hash.
    ///
    /// `purpose` is what following it does — `reset` or `signin` — and is
    /// checked when it is spent, so a sign-in link cannot be presented where
    /// a reset is expected or the other way round.
    async fn store_link(
        &self,
        token_hash: &str,
        purpose: &str,
        collection: &str,
        record: &str,
        expires: &str,
    ) -> Result<()>;

    /// Spend a link: who it was for, if it is unused, unexpired and for this
    /// purpose.
    ///
    /// Spending one closes every other open link of the same purpose for the
    /// same person, in the same transaction. Somebody who asked twice and
    /// used the second should not have the first still working in their
    /// inbox.
    async fn take_link(
        &self,
        token_hash: &str,
        purpose: &str,
        now: &str,
    ) -> Result<Option<(String, String)>>;

    /// Who an open link is for, without spending it.
    ///
    /// For the links that are checked against something before they are
    /// used — a sign-in challenge, which is only spent by the right code.
    async fn peek_link(
        &self,
        token_hash: &str,
        purpose: &str,
        now: &str,
    ) -> Result<Option<(String, String)>>;

    /// Count a wrong guess against a link, closing it at `limit`.
    ///
    /// Returns whether it is still open. A few typos are allowed; a run of
    /// guesses is not, and the only way past a closed challenge is to sign in
    /// again from the beginning.
    async fn strike_link(&self, token_hash: &str, limit: i64, now: &str) -> Result<bool>;

    /// Somebody's authenticator app, enabled or still being set up.
    async fn two_factor(&self, collection: &str, record: &str) -> Result<Option<TwoFactor>>;

    /// Store it, replacing whatever was there.
    async fn put_two_factor(&self, factor: &TwoFactor) -> Result<()>;

    /// Forget it: the account is protected by its first factor alone again.
    async fn remove_two_factor(&self, collection: &str, record: &str) -> Result<()>;

    /// Give this record a new signing key, which invalidates every token
    /// already issued for it.
    ///
    /// The same thing a password change does, on its own: for the account
    /// somebody left signed in on a lost phone, where the password is fine
    /// and the sessions are not.
    async fn rotate_token_key(&self, collection: &str, id: &str) -> Result<()>;

    /// Storage operations performed since this store opened.
    ///
    /// Counts trips to the database — connection checkouts — rather than SQL
    /// statements, because that is what contends under load: several
    /// statements inside one operation share a connection, whereas each extra
    /// operation is another checkout and another blocking task.
    ///
    /// Exposed so tests can assert that a request path stays cheap, and so
    /// the admin dashboard has something real to plot.
    fn store_ops(&self) -> u64;

    async fn list_collections(&self) -> Result<Vec<Collection>>;

    /// May this caller set this field, asked without a record?
    ///
    /// For the moment before a row exists — an invitation deciding what an
    /// account will be. A rule naming only the caller answers cleanly; one
    /// naming the record cannot be answered at all here, and says so rather
    /// than guessing, because the two wrong guesses are "grant everything"
    /// and "silently grant nothing".
    async fn may_set_field(&self, collection: &str, field: &str, auth: &Auth) -> Result<bool>;

    /// Every role in use, with how many people hold it.
    ///
    /// Sluurp has no register of roles, on purpose: a role means whatever the
    /// rules that mention it say it means, and a list of approved names the
    /// rules do not consult would be a second source of truth that cannot be
    /// wrong in any useful way. What an editor needs instead is what is
    /// actually out there, so that granting somebody an existing role is a
    /// click and inventing a new one is a deliberate act of typing.
    async fn roles_in_use(&self) -> Result<Vec<(String, u32)>>;

    /// The caller's own record: past the collection's view rule, but not
    /// past its fields' visibility rules.
    ///
    /// Signing in and refreshing a token both have to hand somebody their own
    /// row, and a restrictive view rule would otherwise hide it from the one
    /// person it is about. That is a reason to skip the *row* rule. It is not
    /// a reason to skip the field rules: a column somebody may not see is one
    /// they may not see about themselves either, and every read after this
    /// one will withhold it anyway.
    async fn own_record(&self, collection: &str, id: &str, auth: &Auth) -> Result<Record>;

    /// What this caller may do, collection by collection, action by action.
    ///
    /// Answered by compiling the very rules the write paths compile, so an
    /// answer here and a refusal there cannot disagree: there is one rule,
    /// read twice. See [`crate::acl`].
    async fn permissions(
        &self,
        auth: &Auth,
    ) -> Result<
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, crate::acl::Verdict>>,
    >;
    /// A collection's fields as this caller meets them: each one's type and
    /// shape, and whether they may read it and set it (`allow`, `deny`, or
    /// `conditional` when only the row can say), worked out by the field
    /// rules the reads and writes apply. For views and forms built from the
    /// schema; refused when the caller may neither list nor view the records.
    async fn fields_for(&self, name: &str, auth: &Auth) -> Result<Vec<serde_json::Value>>;
    async fn get_collection(&self, name: &str) -> Result<Collection>;
    async fn create_collection(&self, new: NewCollection) -> Result<Collection>;

    /// Change a collection's fields, rules or indexes.
    async fn update_collection(
        &self,
        name: &str,
        patch: crate::schema::CollectionPatch,
    ) -> Result<Collection>;

    // ---- transactions ----

    /// Open a transaction for the calling thread.
    ///
    /// Thread-bound rather than handle-based: a handle would have to be
    /// carried through every call that might take part, and the one caller
    /// that needs this runs a whole script on a single blocking thread. The
    /// cost is that a transaction cannot be passed to another task, which is
    /// also the only way it could be misused.
    ///
    /// While one is open, every operation on this thread runs inside it —
    /// including reads, which therefore see the transaction's own writes.
    /// A record's past, newest first, as `auth` may see each version: what
    /// changed, by whom, when and why. For a collection that keeps history.
    async fn record_history(
        &self,
        collection: &str,
        id: &str,
        auth: &Auth,
    ) -> Result<Vec<serde_json::Value>>;

    /// One logged version of a record, as `auth` may see it.
    async fn version_of(&self, collection: &str, id: &str, seq: i64, auth: &Auth)
    -> Result<Record>;

    /// The collection's changes after `since`, in order, as `auth` may see
    /// them: `{ changes: […], next }`, `next` to ask from next time.
    async fn changes_since(
        &self,
        collection: &str,
        since: i64,
        limit: u32,
        auth: &Auth,
    ) -> Result<serde_json::Value>;

    /// The change log for what is not a table's rows — a page's versions, say:
    /// under `kind` (by convention `_` and a name), for document `id`, keeping
    /// the newest `keep`. Answers the entry's `seq`.
    async fn log_document(&self, entry: DocumentChange, keep: usize) -> Result<i64>;

    /// A document's log, newest first.
    async fn document_log(&self, kind: &str, id: &str) -> Result<Vec<DocumentChange>>;

    /// A document's log, gone with the document.
    async fn clear_document_log(&self, kind: &str, id: &str) -> Result<()>;

    async fn begin(&self) -> Result<()>;
    async fn commit(&self) -> Result<()>;
    async fn rollback(&self) -> Result<()>;
    fn in_transaction(&self) -> bool;

    /// Create a collection Sluurp owns, whose name an app could not choose.
    async fn create_managed_collection(&self, new: NewCollection) -> Result<Collection>;
    async fn delete_collection(&self, name: &str) -> Result<()>;

    /// A collection under another name, its rows, indexes, search and past
    /// with it. Refused while another collection's relation points at it.
    async fn rename_collection(&self, from: &str, to: &str) -> Result<()>;

    async fn list_records(&self, collection: &str, query: &ListQuery, auth: &Auth) -> Result<Page>;
    /// How the database reads a list, a line per step (`EXPLAIN QUERY PLAN`):
    /// for the sync inspector, which points out a list read by going through
    /// its whole table.
    async fn list_plan(&self, _collection: &str, _query: &ListQuery, _auth: &Auth) -> Result<Vec<String>> {
        Ok(Vec::new())
    }
    async fn get_record(&self, collection: &str, id: &str, auth: &Auth) -> Result<Record>;
    async fn create_record(&self, collection: &str, data: Record, auth: &Auth) -> Result<Record>;
    async fn update_record(
        &self,
        collection: &str,
        id: &str,
        data: Record,
        auth: &Auth,
    ) -> Result<Record>;
    async fn delete_record(&self, collection: &str, id: &str, auth: &Auth) -> Result<()>;
    /// Delete, keeping what went in the bin: answers the bin entry's id,
    /// which `restore_bin` puts back.
    async fn delete_record_binned(&self, collection: &str, id: &str, auth: &Auth)
    -> Result<String>;
    /// Put back what a delete took — the record, its files, what cascaded
    /// and the references it cleared. Only its deleter, or a superuser.
    /// Answers the collection and the record's id.
    async fn restore_bin(&self, bin: &str, auth: &Auth) -> Result<(String, String)>;
    /// What this person deleted (everything, for a superuser), newest first, of one collection or all: each with the
    /// record as it was, to show in a trash and put back.
    async fn bin_list(&self, collection: Option<&str>, auth: &Auth) -> Result<Vec<serde_json::Value>>;

    // ---- the social feed; see `social` ----

    // ---- translations; see `i18n` ----

    /// The published rows, and a session's drafts when one is named.
    async fn translation_rows(&self, session: Option<&str>) -> Result<Vec<TranslationRow>>;
    /// Write entries (key, locale, text), creating or replacing each, in one transaction. `None` text removes it.
    /// Returns each row's id, and what happened to it.
    async fn translation_put(
        &self,
        session: &str,
        entries: Vec<(String, String, Option<String>)>,
        by: &str,
    ) -> Result<Vec<(String, crate::realtime::Action)>>;
    /// Publish a session's drafts and close it, all or nothing. Returns the
    /// published rows written, with what happened to each.
    async fn translation_apply(
        &self,
        session: &str,
        by: &str,
    ) -> Result<Vec<(String, crate::realtime::Action)>>;
    /// Take one draft out of a session, so the entry reads as published
    /// again. Returns the draft's id, if there was one.
    async fn translation_revert(
        &self,
        session: &str,
        key: &str,
        locale: &str,
    ) -> Result<Option<String>>;
    /// Drop a session's drafts and close it. Returns how many went.
    async fn translation_discard(&self, session: &str, by: &str) -> Result<usize>;
    /// Delete every record matching `filter` that the delete rule allows,
    /// as one transaction. Returns how many went.
    async fn delete_where(&self, collection: &str, filter: &str, auth: &Auth) -> Result<usize>;

    // ---- control plane: app bundles and channels ----
    //
    // These live in the database rather than on a node's disk so that a push
    // replicates like any other write and a promotion is one fact the whole
    // cluster agrees on.

    /// Store a bundle. Storing one that already exists is a no-op that
    /// returns the original manifest, since the id is the content hash.
    async fn bundle_push(&self, manifest: Manifest, files: Vec<BundleFile>) -> Result<Manifest>;
    async fn bundle_list(&self) -> Result<Vec<Manifest>>;
    async fn bundle_manifest(&self, id: &str) -> Result<Manifest>;
    /// One file's bytes, or None when the bundle has no such path.
    async fn bundle_file(&self, id: &str, path: &str) -> Result<Option<Vec<u8>>>;
    /// Every path in a bundle, for finding files by convention.
    async fn bundle_paths(&self, id: &str) -> Result<Vec<String>>;

    // Files server code keeps (`Sluurp.files`), by path.
    async fn fs_read(&self, path: &str) -> Result<Option<Vec<u8>>>;
    async fn fs_write(&self, path: &str, data: Vec<u8>) -> Result<()>;
    /// Path, size and modified time of each file under `prefix`.
    async fn fs_list(&self, prefix: &str) -> Result<Vec<(String, i64, String)>>;
    /// The file at `path` and everything under `path/`; how many went.
    async fn fs_remove(&self, path: &str) -> Result<u64>;
    /// Move a file, or everything under a folder; how many moved.
    async fn fs_rename(&self, from: &str, to: &str) -> Result<u64>;

    /// Channel name -> bundle id.
    async fn channels(&self) -> Result<std::collections::BTreeMap<String, String>>;
    /// Move a channel's pointer and record the move.
    async fn set_channel(&self, deployment: Deployment) -> Result<()>;
    /// Deployment history, newest first.
    async fn deployments(&self, channel: Option<&str>, limit: u32) -> Result<Vec<Deployment>>;

    // ---- control plane: apps published from a repository ----

    async fn put_app_source(&self, source: AppSource) -> Result<()>;
    async fn app_source(&self, name: &str) -> Result<Option<AppSource>>;
    async fn app_sources(&self) -> Result<Vec<AppSource>>;
    async fn delete_app_source(&self, name: &str) -> Result<()>;
    /// Note the commit a successful sync landed on.
    async fn record_sync(&self, name: &str, commit: &str, at: &str) -> Result<()>;

    // ---- outgoing mail ----

    /// This project's mail settings, or the default (which sends nothing).
    async fn mail_settings(&self) -> Result<crate::mail::Settings>;
    async fn set_mail_settings(&self, settings: &crate::mail::Settings) -> Result<()>;

    // ---- conversations ----

    // ---- stored files ----

    /// Record a file that has been written to disk, replacing whatever was
    /// in that place before.
    async fn put_file(&self, file: &crate::quota::StoredFile) -> Result<()>;

    /// The file in one place, if there is one.
    async fn file_at(
        &self,
        collection: &str,
        record: &str,
        field: &str,
    ) -> Result<Option<crate::quota::StoredFile>>;

    /// A stored file with these bytes (by their SHA-256) and type, for an upload of the same to share.
    async fn file_like(&self, sha256: &str, content_type: Option<&str>) -> Result<Option<crate::quota::StoredFile>>;

    /// Forget the file in one place, returning how many bytes it held.
    ///
    /// Returns zero when there was nothing there, which is the ordinary case
    /// for a record whose file field was never filled in.
    async fn forget_file(&self, collection: &str, record: &str, field: &str) -> Result<u64>;

    /// Forget every file belonging to a record, for a delete or a cascade.
    async fn forget_record_files(&self, collection: &str, record: &str) -> Result<u64>;

    /// Total bytes stored in this project.
    async fn files_total(&self) -> Result<u64>;

    /// Every stored file, newest first. For a browser and for reconciling.
    async fn files(&self) -> Result<Vec<crate::quota::StoredFile>>;

    /// Read or write this project's storage allowance.
    async fn storage_quota(&self) -> Result<Option<u64>>;
    /// What one person has uploaded, everywhere: files, post media, covers.
    async fn bytes_of(&self, person: &str) -> Result<u64>;
    /// Everyone who has uploaded anything, and how much, most first.
    async fn bytes_by_person(&self) -> Result<Vec<(String, u64)>>;
    /// The people whose allowance is not the default, and theirs.
    async fn person_quotas(&self) -> Result<Vec<(String, u64)>>;
    /// Set one person's allowance; `None` puts them back on the default.
    async fn set_person_quota(&self, person: &str, bytes: Option<u64>) -> Result<()>;
    /// A plugin's file (a page's cover, a picture on a board) under its key, replacing any before it.
    async fn blob_put(&self, plugin: &str, key: &str, owner: &str, content_type: &str, bytes: Vec<u8>, now: &str) -> Result<()>;
    /// Its type and bytes.
    async fn blob(&self, plugin: &str, key: &str) -> Result<Option<(String, Vec<u8>)>>;
    /// Its size, or zero when there is none.
    async fn blob_size(&self, plugin: &str, key: &str) -> Result<u64>;
    /// Gone, and with it every key under `key/` when it ends in `/`.
    async fn blob_delete(&self, plugin: &str, key: &str) -> Result<()>;
    async fn set_storage_quota(&self, bytes: Option<u64>) -> Result<()>;

    // ---- invitations ----

    /// Store an invitation, replacing one with the same id.
    async fn put_invite(&self, invite: &crate::invites::Invite) -> Result<()>;
    async fn invite(&self, id: &str) -> Result<Option<crate::invites::Invite>>;
    /// Every invitation for a collection, newest first.
    async fn invites(&self, collection: &str) -> Result<Vec<crate::invites::Invite>>;
    async fn delete_invite(&self, id: &str) -> Result<()>;
    /// Mark an invitation used, and refuse if somebody already has.
    ///
    /// The check and the write are one statement rather than a read followed
    /// by an update: two people opening the same link at the same moment is
    /// exactly the race an invitation being good *once* has to survive.
    async fn accept_invite(&self, id: &str, now: &str) -> Result<bool>;

    // ---- forms ----


    // ---- oauth ----

    async fn put_oauth_provider(&self, name: &str, settings: &str, now: &str) -> Result<()>;
    async fn oauth_provider(&self, name: &str) -> Result<Option<String>>;
    async fn oauth_providers(&self) -> Result<Vec<String>>;
    async fn delete_oauth_provider(&self, name: &str) -> Result<()>;

    /// Remember a sign-in in flight.
    #[allow(clippy::too_many_arguments)]
    async fn put_oauth_state(
        &self,
        state: &str,
        provider: &str,
        collection: &str,
        verifier: &str,
        redirect: &str,
        now: &str,
        expires: &str,
    ) -> Result<()>;

    /// Take a sign-in back, removing it.
    ///
    /// Consuming rather than reading is what makes a replayed callback fail:
    /// the row is gone the first time it is used.
    async fn take_oauth_state(&self, state: &str, now: &str) -> Result<Option<PendingSignIn>>;

    /// Which local record a provider's account belongs to.
    async fn oauth_identity(
        &self,
        provider: &str,
        external_id: &str,
    ) -> Result<Option<(String, String)>>;

    async fn link_oauth_identity(
        &self,
        provider: &str,
        external_id: &str,
        collection: &str,
        record_id: &str,
        email: Option<&str>,
        now: &str,
    ) -> Result<()>;

    // ---- directories ----

    async fn put_directory(&self, name: &str, settings: &str, now: &str) -> Result<()>;
    async fn directory(&self, name: &str) -> Result<Option<String>>;
    async fn directories(&self) -> Result<Vec<String>>;
    async fn delete_directory(&self, name: &str) -> Result<()>;

    // ---- control plane: nodes ----

    /// Record that a node is alive and where to reach it.
    async fn put_node(&self, id: &str, address: &str, now: &str) -> Result<()>;
    async fn node(&self, id: &str) -> Result<Option<crate::cluster::Node>>;
    async fn nodes(&self) -> Result<Vec<crate::cluster::Node>>;

    // ---- control plane: apps ----

    async fn put_app(&self, app: App) -> Result<()>;
    async fn app(&self, name: &str) -> Result<Option<App>>;
    async fn apps(&self) -> Result<Vec<App>>;
    async fn delete_app(&self, name: &str) -> Result<()>;

    /// Bumped whenever this process changes an app.
    ///
    /// Lets a cache tell "nothing has changed here" from "the TTL expired"
    /// for free, so registering an app takes effect at once locally while a
    /// change made by another node still costs only the TTL.
    fn apps_generation(&self) -> u64;

    // ---- control plane: metrics ----

    /// Store completed per-minute buckets, replacing any already held for the
    /// same minute so a repeated flush is harmless.
    async fn put_metrics(&self, buckets: Vec<Bucket>) -> Result<()>;

    /// Grouped counts and totals over the rows the caller may list: the
    /// list rule and field visibility apply exactly as they do to a listing.
    async fn aggregate_records(
        &self,
        collection: &str,
        query: &AggregateQuery,
        auth: &Auth,
    ) -> Result<serde_json::Value>;

    /// One SQL statement, read-only, for a superuser's console: columns,
    /// rows as JSON values, and whether there were more than `limit`.
    async fn query_readonly(&self, sql: &str, limit: usize) -> Result<serde_json::Value>;

    /// Rows of one statement with bound parameters, as JSON objects. For
    /// Sluurp's own modules over their own tables (billing), never for text
    /// a caller wrote.
    async fn sql_rows(
        &self,
        sql: &str,
        params: Vec<serde_json::Value>,
    ) -> Result<Vec<serde_json::Map<String, serde_json::Value>>>;

    /// Statements for search by meaning, in order, on one connection with
    /// sqlite-vector set up on it, in one transaction: the rows of the last.
    /// Set up only here, so a database that never searches by meaning never
    /// gets the library's own table.
    async fn vector_steps(
        &self,
        steps: Vec<(String, Vec<serde_json::Value>)>,
    ) -> Result<Vec<serde_json::Map<String, serde_json::Value>>>;

    /// Several statements, all or none: one transaction. Answers how many
    /// rows each changed.
    async fn sql_batch(
        &self,
        statements: Vec<(String, Vec<serde_json::Value>)>,
    ) -> Result<Vec<usize>>;

    /// A script of statements as written — an app's `.sql` migration — all
    /// or none: one transaction.
    async fn sql_script(&self, sql: &str) -> Result<()>;

    /// A value from `_settings`, as stored.
    async fn setting(&self, key: &str) -> Result<Option<String>>;

    /// Write a value to `_settings`, replacing what was there.
    async fn put_setting(&self, key: &str, value: &str) -> Result<()>;

    /// Append request logs.
    async fn put_logs(&self, entries: Vec<crate::metrics::LogEntry>) -> Result<()>;

    /// The entries older than `before`, taken out of the database: handed
    /// to the archive (see `log_archive`), not lost.
    async fn take_logs(&self, before: &str) -> Result<Vec<crate::metrics::LogEntry>>;

    /// Newest first, narrowed by the query.
    async fn logs(&self, query: &crate::metrics::LogQuery)
    -> Result<Vec<crate::metrics::LogEntry>>;
    /// Buckets from `since` onwards, oldest first.
    async fn metrics_since(&self, since: i64) -> Result<Vec<Bucket>>;
    /// Discard buckets older than `before`.
    async fn prune_metrics(&self, before: i64) -> Result<()>;

    /// Evaluate a rule that references only `@request.*` terms.
    ///
    /// Used for endpoints, where there is no row to filter — the rule is a
    /// plain yes or no. Referencing a column is an error rather than a silent
    /// pass, since there is nothing for it to mean here.
    async fn check_rule(&self, rule: String, auth: Auth) -> Result<bool>;

    /// Shape of one project, for the admin dashboard.
    async fn project_stats(&self) -> Result<ProjectStats>;
}

/// A count of what a project holds.
#[derive(Debug, Clone, Default, Serialize)]
pub struct ProjectStats {
    pub collections: u32,
    pub records: u64,
    /// Bytes the database itself occupies, from SQLite's own page count.
    #[serde(rename = "databaseBytes")]
    pub database_bytes: u64,
}

