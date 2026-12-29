-- Encryption keys' backups locked with a passkey (WebAuthn PRF), beside the one locked with the password: a device
-- signed in without a password (Google, a link) unlocks the keys with the person's passkey.
CREATE TABLE __e2e_passkeys (
  user TEXT NOT NULL,
  credential TEXT NOT NULL,
  salt TEXT NOT NULL,
  backup TEXT NOT NULL,
  created_at TEXT NOT NULL,
  PRIMARY KEY (user, credential)
);
