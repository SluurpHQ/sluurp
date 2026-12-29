-- Each person's account security log: sign-ins, password changes, two-step sign-in, encryption keys and passkeys,
-- with the IP address, location and device each came from (see src/security.rs).
CREATE TABLE __security_log (
  id TEXT PRIMARY KEY,
  collection TEXT NOT NULL,
  user TEXT NOT NULL,
  event TEXT NOT NULL,
  detail TEXT NOT NULL,
  ip TEXT,
  location TEXT,
  agent TEXT,
  created_at TEXT NOT NULL
);
CREATE INDEX __security_log_user ON __security_log (collection, user, created_at);
