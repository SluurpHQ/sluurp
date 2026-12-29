//! Ambient effects (time, randomness) behind traits.
//!
//! Nothing below this module may call `SystemTime::now` or a thread RNG
//! directly. Every non-determinism in the server funnels through here, so a
//! future simulation test can drive a whole cluster with a seeded, virtual
//! clock and get byte-identical runs. Retrofitting this once replication
//! exists is effectively impossible, so the seam is here from commit one.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub trait Clock: Send + Sync + 'static {
    /// RFC 3339 UTC timestamp.
    fn now(&self) -> String;
}

pub trait Ids: Send + Sync + 'static {
    fn new_id(&self) -> String;
}

pub struct SystemClock;

/// A moment as RFC 3339, the form every stored time takes.
pub fn rfc3339(at: std::time::SystemTime) -> String {
    time::OffsetDateTime::from(at)
        .format(&time::format_description::well_known::Rfc3339)
        .expect("rfc3339 formatting is infallible for OffsetDateTime")
}

impl Clock for SystemClock {
    fn now(&self) -> String {
        time::OffsetDateTime::now_utc()
            .format(&time::format_description::well_known::Rfc3339)
            .expect("rfc3339 formatting is infallible for OffsetDateTime")
    }
}

const ID_ALPHABET: &[u8] = b"abcdefghijklmnopqrstuvwxyz0123456789";
pub const ID_LEN: usize = 15;

/// Ids that read as before (15 of a–z, 0–9) and sort as made: the time in milliseconds first, in base
/// 36 (9 characters, enough until the year 5000), then 6 random ones. New rows land at the end of an
/// index rather than all over it, and sorting by id is sorting by age.
pub struct RandomIds;

const TIME_LEN: usize = 9;

impl Ids for RandomIds {
    fn new_id(&self) -> String {
        use rand::RngExt;
        let mut ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0);
        let mut time = [b'0'; TIME_LEN];
        for slot in time.iter_mut().rev() {
            // Base 36 in the alphabet's order of value: digits first, then letters.
            let d = (ms % 36) as u8;
            *slot = if d < 10 { b'0' + d } else { b'a' + d - 10 };
            ms /= 36;
        }
        let mut rng = rand::rng();
        let mut id = String::from_utf8(time.to_vec()).expect("ascii");
        id.extend((0..ID_LEN - TIME_LEN).map(|_| ID_ALPHABET[rng.random_range(0..ID_ALPHABET.len())] as char));
        id
    }
}

#[cfg(test)]
mod ids {
    use super::*;

    #[test]
    fn ids_are_fifteen_and_sort_as_made() {
        let a = RandomIds.new_id();
        std::thread::sleep(std::time::Duration::from_millis(2));
        let b = RandomIds.new_id();
        assert_eq!((a.len(), b.len()), (15, 15));
        assert!(a.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()));
        assert!(a < b, "{a} then {b}");
    }
}

/// Deterministic clock: every call returns the same instant unless advanced.
pub struct FixedClock(Mutex<String>);

impl FixedClock {
    pub fn new(at: &str) -> Self {
        FixedClock(Mutex::new(at.to_string()))
    }
    pub fn set(&self, at: &str) {
        *self.0.lock().unwrap() = at.to_string();
    }
}

impl Clock for FixedClock {
    fn now(&self) -> String {
        self.0.lock().unwrap().clone()
    }
}

/// Deterministic ids: `rec000000000001`, `rec000000000002`, ...
pub struct SeqIds(AtomicU64);

impl Default for SeqIds {
    fn default() -> Self {
        SeqIds(AtomicU64::new(0))
    }
}

impl Ids for SeqIds {
    fn new_id(&self) -> String {
        let n = self.0.fetch_add(1, Ordering::SeqCst) + 1;
        format!("rec{:012}", n)
    }
}

#[derive(Clone)]
pub struct Sys {
    pub clock: Arc<dyn Clock>,
    pub ids: Arc<dyn Ids>,
    /// How a directory is talked to.
    ///
    /// Here for the same reason the clock is: it is the edge of the process.
    /// A test that needs a directory should not need an LDAP server, and the
    /// parts worth testing — escaping, mapping, provisioning, a failed bind —
    /// do not need a real one.
    pub directory: Arc<dyn crate::ldap::Client>,
    /// How mail leaves the process.
    ///
    /// Here for the same reason the directory is. A test that wants to know
    /// whether somebody was notified should not need an SMTP server, and
    /// what is worth testing — who is chosen, what it says, what the link
    /// points at — has nothing to do with SMTP.
    pub mailer: Arc<dyn crate::mail::Mailer>,
}

impl Sys {
    pub fn production() -> Self {
        Sys {
            clock: Arc::new(SystemClock),
            ids: Arc::new(RandomIds),
            directory: Arc::new(crate::ldap::Ldap),
            mailer: Arc::new(crate::mail::Smtp),
        }
    }
    pub fn deterministic() -> Self {
        Sys {
            clock: Arc::new(FixedClock::new("2026-01-01T00:00:00Z")),
            ids: Arc::new(SeqIds::default()),
            directory: Arc::new(crate::ldap::Ldap),
            // Nothing leaves a deterministic process. A test that wants to
            // see what would have been sent asks for a recorder.
            mailer: Arc::new(crate::mail::Silent),
        }
    }

    /// The same, with a directory a test supplies.
    pub fn with_directory(self, directory: Arc<dyn crate::ldap::Client>) -> Self {
        Sys { directory, ..self }
    }

    /// The same, with a mailer a test supplies.
    pub fn with_mailer(self, mailer: Arc<dyn crate::mail::Mailer>) -> Self {
        Sys { mailer, ..self }
    }
}
