-- Sluurp's own tables, as a new database gets them.
--
-- Sluurp's tables start with an underscore. Records say when they were made
-- and changed as `created_at` and `updated_at`, as an app's collections do.
-- A later change to this schema goes in a new file, V2__<words>.sql: a file
-- that ran is never run again.

CREATE TABLE __collections (
  id TEXT PRIMARY KEY,
  name TEXT NOT NULL UNIQUE,
  schema TEXT NOT NULL,
  indexes TEXT NOT NULL DEFAULT '[]',
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  type TEXT NOT NULL DEFAULT 'base',
  rules TEXT NOT NULL DEFAULT '{}',
  extends TEXT,
  carried TEXT,
  query TEXT
);

CREATE TABLE __settings (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE __bundle_blobs (
  hash TEXT PRIMARY KEY,
  bytes BLOB NOT NULL
);

CREATE TABLE __bundles (
  id TEXT PRIMARY KEY,
  label TEXT,
  created_at TEXT NOT NULL,
  files INTEGER NOT NULL,
  bytes INTEGER NOT NULL,
  commit_sha TEXT
);

CREATE TABLE __bundle_files (
  bundle_id TEXT NOT NULL REFERENCES __bundles(id) ON DELETE CASCADE,
  path TEXT NOT NULL,
  hash TEXT NOT NULL REFERENCES __bundle_blobs(hash),
  PRIMARY KEY (bundle_id, path)
);

CREATE TABLE __channels (
  name TEXT PRIMARY KEY,
  bundle_id TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE __deployments (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  channel TEXT NOT NULL,
  bundle TEXT NOT NULL,
  previous TEXT,
  action TEXT NOT NULL,
  at TEXT NOT NULL
);

CREATE INDEX __deployments_channel ON __deployments (channel, seq);

CREATE TABLE __app_sources (
  name TEXT PRIMARY KEY,
  repo TEXT NOT NULL,
  branch TEXT NOT NULL DEFAULT 'main',
  subdir TEXT NOT NULL DEFAULT '',
  channel TEXT NOT NULL,
  token TEXT,
  webhook_secret TEXT,
  last_commit TEXT,
  last_synced TEXT,
  created_at TEXT NOT NULL
);

CREATE TABLE __metrics (
  minute INTEGER PRIMARY KEY,
  requests INTEGER NOT NULL,
  errors INTEGER NOT NULL,
  latency_ms_total INTEGER NOT NULL,
  latency_ms_max INTEGER NOT NULL
);

CREATE TABLE __apps (
  name TEXT PRIMARY KEY,
  project TEXT NOT NULL,
  channel TEXT NOT NULL,
  host TEXT,
  created_at TEXT NOT NULL,
  signups TEXT NOT NULL DEFAULT 'invite'
);

CREATE UNIQUE INDEX __apps_host ON __apps (host) WHERE host IS NOT NULL;

CREATE TABLE __oauth_providers (
  name TEXT PRIMARY KEY,
  settings TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE __oauth_identities (
  provider TEXT NOT NULL,
  external_id TEXT NOT NULL,
  collection TEXT NOT NULL,
  record_id TEXT NOT NULL,
  email TEXT,
  created_at TEXT NOT NULL,
  PRIMARY KEY (provider, external_id)
);

CREATE INDEX __oauth_identities_record ON __oauth_identities (collection, record_id);

CREATE TABLE __directories (
  name TEXT PRIMARY KEY,
  settings TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE __nodes (
  id TEXT PRIMARY KEY,
  address TEXT NOT NULL,
  seen TEXT NOT NULL
);

CREATE TABLE __oauth_states (
  state TEXT PRIMARY KEY,
  provider TEXT NOT NULL,
  collection TEXT NOT NULL,
  verifier TEXT NOT NULL,
  redirect TEXT NOT NULL,
  created_at TEXT NOT NULL,
  expires TEXT NOT NULL
);

CREATE TABLE __invites (
  id TEXT PRIMARY KEY,
  collection TEXT NOT NULL,
  email TEXT NOT NULL,
  fields TEXT NOT NULL DEFAULT '{}',
  invited_by TEXT,
  expires TEXT,
  accepted TEXT,
  created_at TEXT NOT NULL
);

CREATE INDEX __invites_collection ON __invites (collection, created_at);

CREATE UNIQUE INDEX __invites_pending ON __invites (collection, email) WHERE accepted IS NULL;

CREATE TABLE __files (
  id TEXT PRIMARY KEY,
  collection TEXT NOT NULL,
  record_id TEXT NOT NULL,
  field TEXT NOT NULL,
  name TEXT NOT NULL,
  bytes INTEGER NOT NULL,
  content_type TEXT,
  created_at TEXT NOT NULL,
  owner TEXT NOT NULL DEFAULT ''
);

CREATE UNIQUE INDEX __files_place ON __files (collection, record_id, field);

CREATE INDEX __files_record ON __files (collection, record_id);

CREATE TABLE __email_links (
  token_hash TEXT PRIMARY KEY,
  purpose TEXT NOT NULL,
  collection TEXT NOT NULL,
  record TEXT NOT NULL,
  expires TEXT NOT NULL,
  used TEXT,
  created_at TEXT NOT NULL,
  attempts INTEGER NOT NULL DEFAULT 0
);

CREATE INDEX __email_links_record ON __email_links (collection, record, purpose);

CREATE TABLE __two_factor (
  collection TEXT NOT NULL,
  record TEXT NOT NULL,
  secret TEXT NOT NULL,
  enabled INTEGER NOT NULL DEFAULT 0,
  last_step INTEGER,
  created_at TEXT NOT NULL,
  PRIMARY KEY (collection, record)
);

CREATE TABLE __logs (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  time TEXT NOT NULL,
  method TEXT NOT NULL,
  path TEXT NOT NULL,
  status INTEGER NOT NULL,
  ms INTEGER NOT NULL,
  ip TEXT,
  who TEXT
);

CREATE INDEX __logs_time ON __logs (time);

CREATE INDEX __files_owner ON __files (owner);

CREATE TABLE __person_quotas (
  person TEXT PRIMARY KEY,
  bytes INTEGER NOT NULL
);

CREATE TABLE __page_covers (
  page TEXT PRIMARY KEY,
  owner TEXT NOT NULL,
  type TEXT NOT NULL,
  size INTEGER NOT NULL,
  bytes BLOB NOT NULL,
  created_at TEXT NOT NULL
);

CREATE INDEX __page_covers_owner ON __page_covers (owner);

CREATE TABLE __bin (
  id TEXT PRIMARY KEY,
  collection TEXT NOT NULL,
  record TEXT NOT NULL,
  who TEXT NOT NULL,
  at TEXT NOT NULL,
  entries TEXT NOT NULL
);

CREATE INDEX __bin_at ON __bin (at);

CREATE TABLE __e2e_keys (
  user TEXT PRIMARY KEY,
  public TEXT NOT NULL,
  backup TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE TABLE __e2e_sealed (
  scope TEXT NOT NULL,
  user TEXT NOT NULL,
  sealed TEXT NOT NULL,
  by TEXT NOT NULL,
  created_at TEXT NOT NULL,
  PRIMARY KEY (scope, user)
);

CREATE TABLE __e2e_links (
  token TEXT PRIMARY KEY,
  collection TEXT NOT NULL,
  record TEXT NOT NULL,
  field TEXT NOT NULL,
  file TEXT NOT NULL,
  name TEXT NOT NULL,
  type TEXT NOT NULL,
  created_by TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE TABLE __e2e_devices (
  id TEXT PRIMARY KEY,
  user TEXT NOT NULL,
  public TEXT NOT NULL,
  name TEXT NOT NULL,
  words TEXT NOT NULL,
  sealed TEXT NOT NULL DEFAULT '',
  asked TEXT NOT NULL,
  answered TEXT NOT NULL DEFAULT ''
);

CREATE INDEX __e2e_devices_user ON __e2e_devices(user, asked);

CREATE TABLE __history (
  collection TEXT PRIMARY KEY,
  since TEXT NOT NULL
);

CREATE TABLE __changes (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  collection TEXT NOT NULL,
  record TEXT NOT NULL,
  action TEXT NOT NULL,
  at TEXT NOT NULL,
  at_ms INTEGER NOT NULL,
  who TEXT NOT NULL DEFAULT '',
  row TEXT,
  reason TEXT
);

CREATE INDEX __changes_record ON __changes (collection, record, seq);

CREATE INDEX __changes_time ON __changes (collection, at_ms);

CREATE TABLE __page_images (
  id TEXT PRIMARY KEY,
  page TEXT NOT NULL,
  owner TEXT NOT NULL,
  type TEXT NOT NULL,
  size INTEGER NOT NULL,
  data TEXT NOT NULL,
  created_at TEXT NOT NULL
);

CREATE INDEX __page_images_page ON __page_images (page);

CREATE INDEX __page_images_owner ON __page_images (owner);

CREATE TABLE __fs (
  path TEXT PRIMARY KEY,
  data BLOB NOT NULL,
  size INTEGER NOT NULL,
  modified TEXT NOT NULL
);

-- The key every sign-in token of this project is signed with.
INSERT INTO __settings (key, value) VALUES ('jwt_secret', lower(hex(randomblob(32))));
