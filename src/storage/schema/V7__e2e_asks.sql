-- People asking for a scope's key: their copy was never sealed (their keys came after it was made) or opens no
-- more (sealed to keys they have since replaced). A holder answers by sealing it to them again, which only an open
-- ask lets replace a copy already there (see src/e2e.rs, `ask` and `seal`).
CREATE TABLE IF NOT EXISTS __e2e_asks (
  scope TEXT NOT NULL,
  user TEXT NOT NULL,
  asked_at TEXT NOT NULL,
  PRIMARY KEY (scope, user)
);
