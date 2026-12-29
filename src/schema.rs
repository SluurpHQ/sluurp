use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Field types a collection may declare. Deliberately a small, closed set:
/// every one maps onto a concrete SQLite storage class and a validation rule.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    Text,
    Number,
    Bool,
    Email,
    Url,
    Date,
    Json,
    Select,
    /// A foreign key into another collection, stored as that record's id.
    Relation,
    /// An uploaded file; the column stores the stored filename.
    File,
}

impl FieldType {
    fn sql_type(self) -> &'static str {
        match self {
            FieldType::Number => "REAL",
            FieldType::Bool => "INTEGER",
            _ => "TEXT",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Field {
    pub name: String,
    #[serde(rename = "type")]
    pub field_type: FieldType,
    #[serde(default)]
    pub required: bool,
    #[serde(default)]
    pub unique: bool,
    /// Allowed values, for `select` fields.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub values: Vec<String>,
    /// Target collection, for `relation` fields.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub relation: Option<String>,
    /// For `relation` fields: which records may be chosen, as a filter over
    /// the target's fields — `roles ~ "pupil" && class = "class4b0000000"`
    /// for a pupil of 4B. Checked on every write, so the list a page offers
    /// is a convenience and not the guard; `None` is any record.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    /// For `relation` fields: delete this record when the target goes away.
    /// Otherwise the reference is nulled.
    #[serde(default)]
    pub cascade_delete: bool,
    /// Write once: settable when the record is created, fixed afterwards.
    ///
    /// For the facts a record is *about* rather than the ones it records —
    /// which pupil an absence belongs to, who wrote a message. Changing one
    /// of those does not correct the row, it silently turns it into a row
    /// about somebody else, and every number already counted from it is now
    /// wrong with nothing in the history to say so. The honest correction is
    /// to delete this record and create the right one.
    #[serde(default)]
    pub immutable: bool,
    /// Who may see this field, as an expression in the filter language.
    ///
    /// `None` means everybody who got the row, which is the opposite default
    /// from a collection's rules and deliberately so. A collection rule
    /// guards a door: locked until somebody says otherwise. A field rule
    /// hides part of a room the caller is already standing in, and a server
    /// that defaulted to hiding would answer every existing query with rows
    /// full of holes.
    ///
    /// The expression may name the caller (`@request.auth.roles ~ "staff"`)
    /// or the record (`author = @request.auth.id`) or both. When it names
    /// only the caller it is settled before the query runs and the column is
    /// simply not selected; when it names the record it is decided per row,
    /// in SQL, so a value the caller may not see never leaves SQLite.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<String>,
    /// Who may set this field, as an expression in the filter language.
    ///
    /// `None` means anyone who may write the record at all, for the same
    /// reason `visible` defaults to everybody: the collection's own rules
    /// already decided whether this caller may be here.
    ///
    /// The mirror of `visible`, and it needs to exist separately because the
    /// two are genuinely different questions. A person may read their own
    /// roles and may not grant themselves another; a teacher may read a mark
    /// and only the examiner may set it. A rule naming only the caller is
    /// settled before the write; one naming the record is asked of the row —
    /// the row as it stands for an update, and as written for a create,
    /// which is where the collection's own create rule is asked too.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writable: Option<String>,
    /// Whether this field is in the collection's full-text index, so a list
    /// can be asked `?search=…` over it. Left out, it is when it holds words:
    /// text, email, url and select fields of an app's collections (Sluurp's
    /// own, `_`-named, only when said). `false` keeps a text field out.
    ///
    /// An SQLite FTS5 table beside the collection's own, kept in step by
    /// triggers: a search is one indexed lookup however many rows there are,
    /// and finds `teachers` from `teacher` and `école` from `ecole`. It is
    /// asked in the same query as the rules, so a search sees exactly what a
    /// list would and nothing more.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub searchable: Option<bool>,
}

/// A named index over one or more fields. Composite uniqueness (e.g. one
/// absence per pupil per day) is expressed here rather than per field.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Index {
    pub name: String,
    pub fields: Vec<String>,
    #[serde(default)]
    pub unique: bool,
}

/// Columns every collection carries. Users may not redefine them.
pub const SYSTEM_FIELDS: [&str; 3] = ["id", "created_at", "updated_at"];

/// Who made a record and who changed it last: the signed-in caller's id, filled in by every write
/// (empty for a write by the system). A collection may define either itself (a relation to its people,
/// say): it is then the collection's field, and still filled in when a write leaves it out.
pub const AUDIT_FIELDS: [&str; 2] = ["created_by", "updated_by"];

/// The built-in collection that holds people: an address, a password, and
/// whether the address has been confirmed.
///
/// Everything else about a person belongs to the application that knows it,
/// which is what `extends` is for. A school's idea of a person has a class
/// and a guardian; a shop's has a delivery address; neither belongs in a
/// server, and a server that tried to hold both would be wrong for both.
pub const USERS: &str = "_users";

/// Extra columns an `auth` collection carries.
pub const AUTH_FIELDS: [&str; 3] = ["email", "verified", "roles"];

/// What a person *is* to an application, as a set of names.
///
/// Here rather than in each application because a role is the one fact about
/// a person that every layer needs the same answer to: a rule compiling to
/// SQL, an endpoint deciding what to send, a screen deciding what to render.
/// Three copies of that fact is three chances for them to disagree.
///
/// The names mean nothing to Sluurp — `teacher`, `billing`, `on-call` are all
/// the same to it. Only the application knows what they license, and only the
/// rules say so.
pub const ROLES: &str = "roles";

/// The default write rule for `roles`: nobody but an administrator.
///
/// A grant the applicant can write is not a grant, and a server that let
/// every application decide that by saying nothing would be deciding it for
/// them. A project that wants its staff handing out roles overrides this in
/// the collection's `carried` rules, deliberately and in writing.
pub const SUPERUSER_ONLY: &str = "@request.auth.superuser = true";

/// Columns that exist in the table but are never sent to a client.
pub const SECRET_FIELDS: [&str; 2] = ["password_hash", "token_key"];

/// Names a user may not take for their own field in an auth collection.
pub const AUTH_RESERVED: [&str; 6] = [
    "email",
    "verified",
    ROLES,
    "password",
    "password_hash",
    "token_key",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CollectionType {
    /// Ordinary records.
    #[default]
    Base,
    /// Records that can log in: gains email, password and verified columns
    /// plus the auth endpoints.
    Auth,
    /// Read-only rows a SQL `SELECT` makes (`query`): a report joining
    /// collections, listed, filtered and ruled like any other.
    View,
}

impl CollectionType {
    fn is_base(&self) -> bool {
        matches!(self, CollectionType::Base)
    }
}

/// Who may do what, as filter expressions evaluated per record.
///
/// `None` means nobody but a superuser — the safe default for a new
/// collection. `Some("")` means anyone. Anything else is an expression in the
/// same language as list filters, with `@request.auth.*` available, so
/// `@request.auth.id = author` is a complete ownership rule.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Rules {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub list: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub create: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub update: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub delete: Option<String>,
}

/// The five things a rule can govern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    List,
    View,
    Create,
    Update,
    Delete,
}

impl Action {
    pub fn as_str(self) -> &'static str {
        match self {
            Action::List => "list",
            Action::View => "view",
            Action::Create => "create",
            Action::Update => "update",
            Action::Delete => "delete",
        }
    }
}

impl Rules {
    /// Nothing said at all, which is superuser-only on every action.
    pub fn is_empty(&self) -> bool {
        self.list.is_none()
            && self.view.is_none()
            && self.create.is_none()
            && self.update.is_none()
            && self.delete.is_none()
    }

    pub fn for_action(&self, action: Action) -> &Option<String> {
        match action {
            Action::List => &self.list,
            Action::View => &self.view,
            Action::Create => &self.create,
            Action::Update => &self.update,
            Action::Delete => &self.delete,
        }
    }
}

/// What a collection may say about a column it does not own.
///
/// The address, the verified flag and the roles belong to the identity, so a
/// collection cannot declare them as fields — it would be declaring a second
/// column of the same name. But it is the collection that knows what they
/// mean here: who may read somebody's roles, and above all who may set them.
///
/// Rules only. Nothing in here can change what the column *is*, which is what
/// keeps one person's address the same thing in every application that
/// carries them.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CarriedRules {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub writable: Option<String>,
}

/// Rules for carried columns, by column name.
pub type Carried = std::collections::BTreeMap<String, CarriedRules>;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Collection {
    pub id: String,
    pub name: String,
    #[serde(default, rename = "type")]
    pub collection_type: CollectionType,
    pub schema: Vec<Field>,
    #[serde(default)]
    pub indexes: Vec<Index>,
    #[serde(default)]
    pub rules: Rules,
    /// Rules for the columns this collection carries rather than declares.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub carried: Carried,
    /// The identity collection this one carries the profile for.
    ///
    /// `Some("_users")` means: one row here for one person there, under the
    /// same id, with the address and the password kept once rather than per
    /// application. Sign-in, federation and invitations then work for any
    /// application without each of them reimplementing an account.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extends: Option<String>,
    /// Whether its records keep their past: every change logged, a
    /// record's history readable, and `asOf` lists (see `storage`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub history: bool,
    /// A view's `SELECT`, as written (collection names, not tables).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// A collection as an import declares it — and as an export writes it back.
///
/// Serialisable as well as deserialisable on purpose: an export that built
/// this document by hand would go stale the first time somebody added a
/// property here and did not think of the other place. What is skipped when
/// empty is skipped because an absent key already means the default, and
/// writing the default down makes a diff between two exports noisier than
/// the difference between two schemas.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct NewCollection {
    pub name: String,
    #[serde(
        default,
        rename = "type",
        skip_serializing_if = "CollectionType::is_base"
    )]
    pub collection_type: CollectionType,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub extends: Option<String>,
    /// Keep the records' past (see `Collection::history`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub history: bool,
    /// For a view: the `SELECT` its rows come from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub query: Option<String>,
    #[serde(default)]
    pub schema: Vec<Field>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub indexes: Vec<Index>,
    /// Omitted means superuser-only, which is the safe default.
    #[serde(default, skip_serializing_if = "Rules::is_empty")]
    pub rules: Rules,
    /// Rules for the columns an auth collection carries rather than declares.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub carried: Carried,
}

/// Carried-column rules are only for columns that are actually carried.
///
/// A rule on a name nothing carries would sit in the schema looking like it
/// was doing something, which is the worst way for an authorisation rule to
/// be wrong.
pub fn validate_carried(collection: &Collection, carried: &Carried) -> Result<()> {
    for name in carried.keys() {
        if !collection.carries_identity() {
            return Err(Error::bad(format!(
                "{:?} carries no identity, so it has no {name:?} column to rule on",
                collection.name
            )));
        }
        if !AUTH_FIELDS.contains(&name.as_str()) {
            return Err(Error::bad(format!(
                "{name:?} is not a carried column; declare it as a field instead"
            )));
        }
    }
    Ok(())
}

/// Identifiers are interpolated into DDL, so they are validated to a strict
/// charset rather than quoted-and-hoped. Anything that is not
/// `[a-z_][a-z0-9_]*` is rejected before it reaches SQL.
pub fn validate_ident(kind: &str, name: &str) -> Result<()> {
    if name.is_empty() || name.len() > 64 {
        return Err(Error::bad(format!("{kind} name must be 1-64 characters")));
    }
    let mut chars = name.chars();
    let first = chars.next().unwrap();
    if !(first.is_ascii_lowercase() || first == '_') {
        return Err(Error::bad(format!(
            "{kind} name must start with a lowercase letter or underscore: {name:?}"
        )));
    }
    if !name
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
    {
        return Err(Error::bad(format!(
            "{kind} name may only contain a-z, 0-9 and _: {name:?}"
        )));
    }
    Ok(())
}

impl Collection {
    pub fn table_name(&self) -> String {
        table_name_for(&self.name)
    }

    pub fn is_auth(&self) -> bool {
        self.collection_type == CollectionType::Auth
    }

    /// Whether a row here is a person who can sign in.
    ///
    /// True for an auth collection, which holds its own credentials, and for
    /// one that extends another, whose credentials are the other's. Both
    /// carry an address and a verified flag as far as any reader is
    /// concerned; where those columns physically live is this module's
    /// business and nobody else's.
    pub fn carries_identity(&self) -> bool {
        self.is_auth() || self.extends.is_some()
    }

    /// Where the credentials for a row here are kept: this collection when it
    /// is an auth collection, the extended one when it is a profile.
    pub fn identity_collection(&self) -> Option<&str> {
        match &self.extends {
            Some(other) => Some(other.as_str()),
            None if self.is_auth() => Some(self.name.as_str()),
            None => None,
        }
    }

    /// What to read a record from.
    ///
    /// A profile's own table has no address in it; the view joins one on. It
    /// exists so that filters, sorts and rules go on saying `email` without
    /// knowing which table it is in — and so that adding this feature did not
    /// mean rewriting every query in the storage layer.
    pub fn read_source(&self) -> String {
        if self.is_view() {
            return query_view_name_for(&self.name);
        }
        match self.extends {
            Some(_) => view_name_for(&self.name),
            None => self.table_name(),
        }
    }

    /// Whether its rows are a `SELECT`'s, read and never written.
    pub fn is_view(&self) -> bool {
        self.collection_type == CollectionType::View
    }

    /// The user's schema, preceded by the columns an auth collection gets for
    /// free. Write paths iterate this so `email` and `verified` are validated
    /// exactly like a declared field.
    ///
    /// A carried column's rules come from `carried`, which is how a
    /// collection says who may read or set a column it does not own. The
    /// default for `roles` is the careful one — a grant the applicant can
    /// write is not a grant — and a project that wants its staff to hand out
    /// roles has to say so, because "everybody may" is not a decision to
    /// arrive at by never making it.
    pub fn effective_schema(&self) -> Vec<Field> {
        let mut out = Vec::new();
        if self.carries_identity() {
            let carried = |name: &str, default_writable: Option<&str>| {
                let declared = self.carried.get(name);
                (
                    declared.and_then(|r| r.visible.clone()),
                    declared
                        .and_then(|r| r.writable.clone())
                        .or_else(|| default_writable.map(str::to_string)),
                )
            };
            let plain = |name: &str,
                         field_type: FieldType,
                         required,
                         unique,
                         rules: (Option<String>, Option<String>)| Field {
                name: name.into(),
                field_type,
                required,
                unique,
                values: Vec::new(),
                relation: None,
                filter: None,
                cascade_delete: false,
                immutable: false,
                visible: rules.0,
                writable: rules.1,
                searchable: None,
            };
            out.push(plain(
                "email",
                FieldType::Email,
                true,
                true,
                carried("email", None),
            ));
            out.push(plain(
                ROLES,
                FieldType::Json,
                false,
                false,
                carried(ROLES, Some(SUPERUSER_ONLY)),
            ));
            out.push(plain(
                "verified",
                FieldType::Bool,
                false,
                false,
                carried("verified", None),
            ));
        }
        out.extend(self.schema.iter().cloned());
        out
    }

    /// The names of `effective_schema`, without building the fields.
    pub fn effective_schema_names(&self) -> Vec<&str> {
        let mut out: Vec<&str> = Vec::new();
        if self.carries_identity() {
            out.extend(AUTH_FIELDS);
        }
        out.extend(self.schema.iter().map(|f| f.name.as_str()));
        out
    }

    pub fn field(&self, name: &str) -> Option<&Field> {
        self.schema.iter().find(|f| f.name == name)
    }

    pub fn effective_field(&self, name: &str) -> Option<Field> {
        self.effective_schema().into_iter().find(|f| f.name == name)
    }

    /// Field names plus the system columns — the set a client may sort or
    /// filter on. Used to reject unknown columns before building SQL.
    ///
    /// `password_hash` is deliberately absent: it is a real column, but
    /// allowing it in a filter would let a caller probe it a character at a
    /// time with `~`.
    pub fn known_columns(&self) -> Vec<&str> {
        SYSTEM_FIELDS
            .iter()
            .copied()
            .chain(self.audit_columns())
            .chain(
                if self.carries_identity() {
                    AUTH_FIELDS.as_slice()
                } else {
                    &[]
                }
                .iter()
                .copied(),
            )
            .chain(self.schema.iter().map(|f| f.name.as_str()))
            .collect()
    }

    /// The column definition for one field, as `ADD COLUMN` wants it.
    ///
    /// A column added to a table that already has rows cannot be `NOT NULL`
    /// without a default, and there is no honest default for "the answer
    /// somebody should have given". Required is therefore enforced on write
    /// for a field added later, not by the column — which is the same place
    /// every other validation happens.
    pub fn add_column_sql(table: &str, field: &Field) -> String {
        let mut col = format!("\"{}\" {}", field.name, field.field_type.sql_type());
        if field.unique {
            // SQLite refuses UNIQUE in ADD COLUMN, so it becomes an index.
            col = format!("\"{}\" {}", field.name, field.field_type.sql_type());
        }
        format!("ALTER TABLE \"{table}\" ADD COLUMN {col}")
    }

    /// The audit columns this collection's table carries as Sluurp's own: those it does not define.
    pub fn audit_columns(&self) -> Vec<&'static str> {
        AUDIT_FIELDS.iter().copied().filter(|a| !self.schema.iter().any(|f| f.name == *a)).collect()
    }

    /// Whether `field` (an audit field) is filled in with this caller: Sluurp's own always; the
    /// collection's own when it is text, or a relation to the caller's collection.
    pub fn fills_audit(&self, field: &str, caller_collection: Option<&str>) -> bool {
        match self.schema.iter().find(|f| f.name == field) {
            None => true,
            Some(f) if f.field_type == FieldType::Text => true,
            Some(f) if f.field_type == FieldType::Relation => f.relation.as_deref().is_some_and(|r| Some(r) == caller_collection),
            Some(_) => false,
        }
    }

    pub fn create_table_sql(&self) -> String {
        let mut cols = vec![
            match &self.extends {
                // The profile's id *is* the person's id. A foreign key rather
                // than a convention, so the database will not hold a profile
                // for somebody who does not exist, and removing a person
                // takes their profiles with them wherever they are.
                Some(identity) => format!(
                    "\"id\" TEXT PRIMARY KEY REFERENCES \"{}\"(\"id\") ON DELETE CASCADE",
                    table_name_for(identity)
                ),
                None => "\"id\" TEXT PRIMARY KEY".to_string(),
            },
            "\"created_at\" TEXT NOT NULL".to_string(),
            "\"updated_at\" TEXT NOT NULL".to_string(),
        ];
        for a in self.audit_columns() {
            cols.push(format!("\"{a}\" TEXT NOT NULL DEFAULT 'system'"));
        }
        if self.is_auth() {
            cols.push("\"email\" TEXT NOT NULL UNIQUE".to_string());
            cols.push("\"password_hash\" TEXT NOT NULL".to_string());
            // Mixed into the signing key, so rotating it invalidates every
            // token already issued for this record.
            cols.push("\"token_key\" TEXT NOT NULL DEFAULT ''".to_string());
            cols.push("\"verified\" INTEGER NOT NULL DEFAULT 0".to_string());
            // An empty list, not NULL: "this person has no roles" is an
            // answer, and every reader can handle a list of none without
            // asking whether the column has been filled in yet.
            cols.push(format!("\"{ROLES}\" TEXT NOT NULL DEFAULT '[]'"));
        }
        for f in &self.schema {
            let mut col = format!("\"{}\" {}", f.name, f.field_type.sql_type());
            if f.required {
                col.push_str(" NOT NULL");
            }
            if f.unique {
                col.push_str(" UNIQUE");
            }
            cols.push(col);
        }
        format!(
            "CREATE TABLE IF NOT EXISTS \"{}\" ({})",
            self.table_name(),
            cols.join(", ")
        )
    }

    /// The view a profile collection is read through.
    ///
    /// `SELECT * FROM __v_users` gives a row that looks exactly like the auth
    /// collection this replaced: the profile's own columns with the address
    /// and the verified flag alongside them. Everything above this — filters,
    /// sorts, rules, the dashboard — therefore goes on working unchanged,
    /// which is the whole reason for reading through a view rather than
    /// teaching every query about the join.
    ///
    /// Writes do not go through it. A view over a join is not writable in
    /// SQLite without triggers, and a write that has to be split between two
    /// tables is better split where a reader can see it happening.
    pub fn identity_view_sql(&self) -> Vec<String> {
        let view = view_name_for(&self.name);
        let mut out = vec![format!("DROP VIEW IF EXISTS \"{view}\"")];
        let Some(identity) = &self.extends else {
            return out;
        };
        let carried = AUTH_FIELDS
            .iter()
            .map(|f| format!("identity.\"{f}\""))
            .collect::<Vec<_>>()
            .join(", ");
        out.push(format!(
            "CREATE VIEW \"{view}\" AS SELECT profile.*, {carried}              FROM \"{}\" profile JOIN \"{}\" identity ON identity.\"id\" = profile.\"id\"",
            self.table_name(),
            table_name_for(identity),
        ));
        out
    }

    /// The guard that makes a write-once field write-once in the database.
    ///
    /// The API already refuses an update that changes one, and that is where
    /// the message a person reads comes from. This is the same rule written
    /// where nothing can go around it: a hook holding a transaction, an
    /// import, a migration, a future code path that has not been written yet.
    /// A rule enforced only by the code that remembers to ask is a rule until
    /// somebody forgets.
    ///
    /// `IS NOT` rather than `<>`, because `NULL <> NULL` is NULL and an
    /// unset field being filled in later would slip straight through.
    ///
    /// Always returns the DROP, so a field that stops being write-once stops
    /// being guarded in the same breath.
    pub fn write_once_sql(&self) -> Vec<String> {
        let name = format!("wo_{}", self.name);
        let mut out = vec![format!("DROP TRIGGER IF EXISTS \"{name}\"")];

        let fixed: Vec<&Field> = self.schema.iter().filter(|f| f.immutable).collect();
        if fixed.is_empty() {
            return out;
        }

        // Changed *to something else*. Clearing a field to NULL is not one
        // fact swapped for another, and it is what the server does itself
        // when a relation loses its target and the row is not set to cascade
        // — housekeeping this guard has no business refusing. A caller
        // clearing it is still refused, by the check on the write path,
        // which compares against what is stored rather than guessing at
        // intent from SQL.
        let changed = fixed
            .iter()
            .map(|f| {
                format!(
                    "(NEW.\"{0}\" IS NOT OLD.\"{0}\" AND NEW.\"{0}\" IS NOT NULL)",
                    f.name
                )
            })
            .collect::<Vec<_>>()
            .join(" OR ");
        let named = fixed
            .iter()
            .map(|f| f.name.as_str())
            .collect::<Vec<_>>()
            .join(", ");

        out.push(format!(
            "CREATE TRIGGER \"{name}\" BEFORE UPDATE ON \"{}\" FOR EACH ROW WHEN {changed}              BEGIN SELECT RAISE(ABORT, '{named} cannot be changed once the record exists'); END",
            self.table_name(),
        ));
        out
    }

    /// The full-text index's name: `__fts_<collection>`, Sluurp's own.
    pub fn search_table(&self) -> String {
        format!("__fts_{}", self.name)
    }

    /// The fields in the full-text index, in schema order: those said to be,
    /// and — with nothing said, in an app's own collections — those that hold
    /// words. Zero configuration: a new collection is searchable at once.
    pub fn searchable(&self) -> Vec<&str> {
        let automatic = !self.name.starts_with('_');
        self.schema
            .iter()
            .filter(|f| match f.searchable {
                Some(said) => said,
                None => automatic && matches!(f.field_type, FieldType::Text | FieldType::Email | FieldType::Url | FieldType::Select),
            })
            .map(|f| f.name.as_str())
            .collect()
    }

    /// Take the full-text index and its triggers away. Safe when there is
    /// none; done before any column changes, since SQLite will not drop a
    /// column a trigger names.
    pub fn drop_search_sql(&self) -> String {
        let f = self.search_table();
        format!(
            "DROP TRIGGER IF EXISTS \"{f}_ai\"; DROP TRIGGER IF EXISTS \"{f}_ad\";
             DROP TRIGGER IF EXISTS \"{f}_au\"; DROP TABLE IF EXISTS \"{f}\";"
        )
    }

    /// The full-text index for the searchable fields, filled from what the
    /// table already holds, or nothing when no field is searchable.
    ///
    /// External content: the index holds only the tokens, and reads text back
    /// from the collection's own table, so nothing is stored twice.
    /// `unicode61 remove_diacritics 2` folds case and accents, which is what
    /// a search box is expected to do.
    pub fn create_search_sql(&self) -> Option<String> {
        let fields = self.searchable();
        if fields.is_empty() {
            return None;
        }
        let t = self.table_name();
        let f = self.search_table();
        let list = fields
            .iter()
            .map(|c| format!("\"{c}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let new = fields
            .iter()
            .map(|c| format!("new.\"{c}\""))
            .collect::<Vec<_>>()
            .join(", ");
        let old = fields
            .iter()
            .map(|c| format!("old.\"{c}\""))
            .collect::<Vec<_>>()
            .join(", ");
        Some(format!(
            "CREATE VIRTUAL TABLE \"{f}\" USING fts5({list}, content='{t}', content_rowid='rowid',
                 tokenize='unicode61 remove_diacritics 2');
             CREATE TRIGGER \"{f}_ai\" AFTER INSERT ON \"{t}\" BEGIN
                 INSERT INTO \"{f}\"(rowid, {list}) VALUES (new.rowid, {new});
             END;
             CREATE TRIGGER \"{f}_ad\" AFTER DELETE ON \"{t}\" BEGIN
                 INSERT INTO \"{f}\"(\"{f}\", rowid, {list}) VALUES ('delete', old.rowid, {old});
             END;
             CREATE TRIGGER \"{f}_au\" AFTER UPDATE ON \"{t}\" BEGIN
                 INSERT INTO \"{f}\"(\"{f}\", rowid, {list}) VALUES ('delete', old.rowid, {old});
                 INSERT INTO \"{f}\"(rowid, {list}) VALUES (new.rowid, {new});
             END;
             INSERT INTO \"{f}\"(\"{f}\") VALUES ('rebuild');"
        ))
    }

    pub fn create_index_sql(&self) -> Vec<String> {
        self.indexes
            .iter()
            .map(|idx| {
                let cols = idx
                    .fields
                    .iter()
                    .map(|f| format!("\"{f}\""))
                    .collect::<Vec<_>>()
                    .join(", ");
                let unique = if idx.unique { "UNIQUE " } else { "" };
                format!(
                    "CREATE {unique}INDEX IF NOT EXISTS \"idx_{}_{}\" ON \"{}\" ({cols})",
                    self.name,
                    idx.name,
                    self.table_name()
                )
            })
            .collect()
    }

    /// Relation fields paired with their target collection name.
    pub fn relations(&self) -> Vec<(&Field, &str)> {
        self.schema
            .iter()
            .filter(|f| f.field_type == FieldType::Relation)
            .filter_map(|f| f.relation.as_deref().map(|t| (f, t)))
            .collect()
    }
}

/// A collection's table: named as the collection is. An app's collections
/// are plain names (`notes`), Sluurp's managed ones start with `_`
/// (`_users`), and what Sluurp keeps for itself with `__` (`__posts`).
pub fn table_name_for(collection: &str) -> String {
    collection.to_string()
}

/// A collection that extends an identity read whole: its own fields joined
/// with the identity's. Sluurp's own, so `__v_<collection>`.
pub fn view_name_for(collection: &str) -> String {
    format!("__v_{collection}")
}

/// Where a view collection's `SELECT` is kept, as a SQL view named as the
/// collection is: a view collection has no table.
pub fn query_view_name_for(collection: &str) -> String {
    collection.to_string()
}

/// Prefixes Sluurp uses for collections it creates on a feature's behalf.
///
/// Reserved means reserved *from apps*, not unused: a form's submissions are
/// an ordinary collection, and naming it `_form_feedback` is how a reader
/// tells the machinery of a feature from their own tables at a glance.
pub const MANAGED_PREFIXES: &[&str] = &["_form_", "_pages", "_translation", "_page_", "_media", "_tasks", "_workflow_runs", "_stream_"];

/// Plugins installed in the apps served: each manages `_<plugin>` and `_<plugin>_…`.
static PLUGINS: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

/// A plugin's collections are managed from now on: `_<plugin>`, `_<plugin>_…`.
pub fn allow_plugin(name: &str) {
    let mut all = PLUGINS.write().unwrap_or_else(|e| e.into_inner());
    if !all.iter().any(|p| p == name) {
        all.push(name.to_string());
    }
}

/// Whether Sluurp, or a plugin, made this collection rather than an app's author.
pub fn is_managed(name: &str) -> bool {
    name == USERS
        || MANAGED_PREFIXES.iter().any(|p| name.starts_with(p))
        || PLUGINS.read().unwrap_or_else(|e| e.into_inner()).iter().any(|p| {
            name.strip_prefix('_').and_then(|n| n.strip_prefix(p.as_str())).is_some_and(|rest| rest.is_empty() || rest.starts_with('_'))
        })
}

/// What an edit to a collection asks for.
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct CollectionPatch {
    /// The complete field list the collection should end up with.
    #[serde(default)]
    pub schema: Option<Vec<Field>>,
    #[serde(default)]
    pub rules: Option<Rules>,
    /// The complete set of carried-column rules it should end up with.
    #[serde(default)]
    pub carried: Option<Carried>,
    #[serde(default)]
    pub indexes: Option<Vec<Index>>,
    /// Keep the records' past from now on, or stop.
    #[serde(default)]
    pub history: Option<bool>,
}

/// What changing a schema means in terms of columns.
#[derive(Debug, Default)]
pub struct SchemaChange {
    pub added: Vec<Field>,
    pub removed: Vec<Field>,
    /// Fields whose type or uniqueness changed, which is not supported.
    pub altered: Vec<String>,
}

/// Compare two field lists.
///
/// Matching is by name: a rename is therefore a drop and an add, which is the
/// honest reading, since renaming a column would silently orphan every rule,
/// filter and relation that mentions the old name.
pub fn diff_schema(before: &[Field], after: &[Field]) -> SchemaChange {
    let mut change = SchemaChange::default();

    for field in after {
        match before.iter().find(|f| f.name == field.name) {
            None => change.added.push(field.clone()),
            Some(existing) => {
                if existing.field_type != field.field_type || existing.unique != field.unique {
                    change.altered.push(field.name.clone());
                }
            }
        }
    }
    for field in before {
        if !after.iter().any(|f| f.name == field.name) {
            change.removed.push(field.clone());
        }
    }
    change
}

pub fn validate_schema(new: &NewCollection) -> Result<()> {
    validate_schema_with(new, false)
}

/// As `validate_schema`, but allowing a name Sluurp reserves for itself.
pub fn validate_managed_schema(new: &NewCollection) -> Result<()> {
    validate_schema_with(new, true)
}

fn validate_schema_with(new: &NewCollection, managed: bool) -> Result<()> {
    validate_ident("collection", &new.name)?;
    if new.name.starts_with('_') && !(managed && is_managed(&new.name)) {
        return Err(Error::bad(format!(
            "{}: a collection's name may not start with _ — names starting with _ and __ are Sluurp's own",
            new.name
        )));
    }
    if new.name.to_ascii_lowercase().starts_with("sqlite_") {
        return Err(Error::bad(format!("{}: names starting with sqlite_ are SQLite's own", new.name)));
    }
    if let Some(target) = &new.extends {
        validate_ident("collection", target)?;
        // One identity collection, for now. Allowing an arbitrary chain would
        // mean deciding what two profiles of the same person disagreeing
        // about an address means, and there is no answer to that which is not
        // a policy somebody has to configure.
        if target != USERS {
            return Err(Error::bad(format!(
                "a collection may only extend {USERS:?}"
            )));
        }
        if new.collection_type == CollectionType::Auth {
            return Err(Error::bad(
                "an auth collection holds its own credentials; it cannot also extend another",
            ));
        }
        if new.name == USERS {
            return Err(Error::bad("a collection cannot extend itself"));
        }
    }
    let mut seen = std::collections::HashSet::new();
    for f in &new.schema {
        validate_ident("field", &f.name)?;
        if SYSTEM_FIELDS.contains(&f.name.as_str()) {
            return Err(Error::bad(format!("{:?} is a reserved field name", f.name)));
        }
        if (new.collection_type == CollectionType::Auth || new.extends.is_some())
            && AUTH_RESERVED.contains(&f.name.as_str())
        {
            return Err(Error::bad(format!(
                "{:?} belongs to the identity and cannot be redefined here",
                f.name
            )));
        }
        if !seen.insert(f.name.as_str()) {
            return Err(Error::bad(format!("duplicate field {:?}", f.name)));
        }
        if f.field_type == FieldType::Select && f.values.is_empty() {
            return Err(Error::bad(format!(
                "select field {:?} must list at least one allowed value",
                f.name
            )));
        }
        if f.field_type == FieldType::Relation {
            match f.relation.as_deref() {
                None => {
                    return Err(Error::bad(format!(
                        "relation field {:?} must name a target collection",
                        f.name
                    )));
                }
                Some(target) => validate_ident("collection", target)?,
            }
        }
    }

    let mut known: std::collections::HashSet<&str> = SYSTEM_FIELDS
        .iter()
        .copied()
        .chain(AUDIT_FIELDS)
        .chain(new.schema.iter().map(|f| f.name.as_str()))
        .collect();
    if new.collection_type == CollectionType::Auth || new.extends.is_some() {
        known.extend(AUTH_FIELDS);
    }
    let mut index_names = std::collections::HashSet::new();
    for idx in &new.indexes {
        validate_ident("index", &idx.name)?;
        if !index_names.insert(idx.name.as_str()) {
            return Err(Error::bad(format!("duplicate index {:?}", idx.name)));
        }
        if idx.fields.is_empty() {
            return Err(Error::bad(format!("index {:?} lists no fields", idx.name)));
        }
        for f in &idx.fields {
            if !known.contains(f.as_str()) {
                return Err(Error::bad(format!(
                    "index {:?} refers to unknown field {f:?}",
                    idx.name
                )));
            }
            // The address is a column of the identity, in another table, and
            // no index spans two. It is unique there already, which is the
            // guarantee such an index was usually reaching for.
            if new.extends.is_some() && AUTH_FIELDS.contains(&f.as_str()) {
                return Err(Error::bad(format!(
                    "index {:?} cannot include {f:?}: it belongs to {}",
                    idx.name,
                    new.extends.as_deref().unwrap_or(USERS),
                )));
            }
        }
    }
    Ok(())
}

/// Validate and normalise one incoming field value.
pub fn coerce(field: &Field, value: &Value) -> Result<Value> {
    let name = &field.name;
    if value.is_null() {
        if field.required {
            return Err(Error::bad(format!("{name} is required")));
        }
        return Ok(Value::Null);
    }
    let out = match field.field_type {
        FieldType::Text => Value::String(as_str(name, value)?.to_string()),
        FieldType::Number => match value {
            Value::Number(n) => Value::Number(n.clone()),
            _ => return Err(Error::bad(format!("{name} must be a number"))),
        },
        FieldType::Bool => match value {
            Value::Bool(b) => Value::Bool(*b),
            _ => return Err(Error::bad(format!("{name} must be a boolean"))),
        },
        FieldType::Email => {
            let s = as_str(name, value)?;
            let valid = s.len() >= 3
                && s.matches('@').count() == 1
                && !s.starts_with('@')
                && !s.ends_with('@')
                && s.split('@')
                    .nth(1)
                    .is_some_and(|d| d.contains('.') && !d.starts_with('.'));
            if !valid {
                return Err(Error::bad(format!("{name} must be a valid email address")));
            }
            Value::String(s.to_string())
        }
        FieldType::Url => {
            let s = as_str(name, value)?;
            if !(s.starts_with("http://") || s.starts_with("https://")) {
                return Err(Error::bad(format!("{name} must be an http(s) URL")));
            }
            Value::String(s.to_string())
        }
        FieldType::Date => {
            let s = as_str(name, value)?;
            if time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339)
                .is_ok()
            {
                Value::String(s.to_string())
            } else {
                // A day on its own — 2026-09-18, as a date box and a person
                // both write it — is that day at midnight, UTC.
                let day = time::format_description::parse_borrowed::<2>("[year]-[month]-[day]")
                    .expect("a day");
                let parsed = time::Date::parse(s, &day).map_err(|_| {
                    Error::bad(format!(
                        "{name} must be a date: 2026-09-18, or the whole of RFC 3339"
                    ))
                })?;
                Value::String(
                    parsed
                        .midnight()
                        .assume_utc()
                        .format(&time::format_description::well_known::Rfc3339)
                        .expect("a date"),
                )
            }
        }
        FieldType::Json => Value::String(
            serde_json::to_string(value).map_err(|e| Error::bad(format!("{name}: {e}")))?,
        ),
        FieldType::Relation | FieldType::File => Value::String(as_str(name, value)?.to_string()),
        FieldType::Select => {
            let s = as_str(name, value)?;
            if !field.values.iter().any(|v| v == s) {
                return Err(Error::bad(format!(
                    "{name} must be one of: {}",
                    field.values.join(", ")
                )));
            }
            Value::String(s.to_string())
        }
    };
    if field.required && matches!(&out, Value::String(s) if s.is_empty()) {
        return Err(Error::bad(format!("{name} is required")));
    }
    Ok(out)
}

fn as_str<'a>(name: &str, value: &'a Value) -> Result<&'a str> {
    value
        .as_str()
        .ok_or_else(|| Error::bad(format!("{name} must be a string")))
}
