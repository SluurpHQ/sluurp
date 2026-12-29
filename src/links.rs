//! Links sent by email: to set a new password, and (later) to sign in.
//!
//! A link is a secret that proves the holder can read one person's mail.
//! Everything below follows from taking that seriously:
//!
//! - **Only the hash is stored.** The token is in somebody's inbox; a copy of
//!   the database should not also be a list of working links to everybody's
//!   account. SHA-256 is enough here: the token is long and random, so there
//!   is nothing to guess and no reason for a slow hash.
//! - **Single use, and short.** Thirty minutes is long enough to find the
//!   email and short enough that a link in an old inbox is not a key.
//!   Using one closes every other open link of the same kind for the same
//!   person.
//! - **Asking says nothing.** Requesting a link for an address answers the
//!   same way whether or not there is an account behind it, because "no
//!   such account" is an answer an attacker would otherwise get for free.
//!
//! What a link *does* is decided by its purpose, which is checked when it is
//! spent: a sign-in link cannot be presented where a reset is expected.

use crate::error::{Error, Result};
use sha2::{Digest, Sha256};

/// Setting a new password.
pub const RESET: &str = "reset";

/// Signing in without one.
pub const SIGNIN: &str = "signin";

/// The second step of a sign-in: a ticket waiting for a code. Not emailed,
/// but the same kind of secret with the same rules, so it lives beside them.
pub const MFA: &str = "mfa";

/// How long a link lasts, by what it does.
///
/// A sign-in link is shorter-lived than a reset. It is asked for by somebody
/// sitting at the sign-in page waiting for it, so it is used in a minute or
/// not at all, and while it is open it *is* a session.
pub fn lifetime_minutes(purpose: &str) -> i64 {
    match purpose {
        // Somebody is looking at their phone for this one, right now.
        MFA => 5,
        SIGNIN => 15,
        _ => 30,
    }
}

/// A new token, long enough that guessing one is not a plan.
///
/// Three ids rather than one: an id is fifteen characters from an alphabet
/// of thirty-six, about seventy-seven bits, which is plenty for naming a row
/// and less than a secret should have. Three is over two hundred.
pub fn token(sys: &crate::sys::Sys) -> String {
    format!(
        "{}{}{}",
        sys.ids.new_id(),
        sys.ids.new_id(),
        sys.ids.new_id()
    )
}

/// What is stored in place of the token.
pub fn hash(token: &str) -> String {
    Sha256::digest(token.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// `now` plus the purpose's lifetime, in the RFC 3339 form the clock speaks.
///
/// The same form matters: expiry is checked by comparing the two as text,
/// which is only correct while both are UTC and written the same way.
pub fn expiry(now: &str, purpose: &str) -> Result<String> {
    use time::format_description::well_known::Rfc3339;
    let at = time::OffsetDateTime::parse(now, &Rfc3339)
        .map_err(|e| Error::Other(anyhow::anyhow!("reading the clock: {e}")))?;
    (at + time::Duration::minutes(lifetime_minutes(purpose)))
        .to_offset(time::UtcOffset::UTC)
        .format(&Rfc3339)
        .map_err(|e| Error::Other(anyhow::anyhow!("writing an expiry: {e}")))
}

/// The email for a reset link.
///
/// Plain text, like every other letter Sluurp sends: four lines and a link
/// do not need an HTML part to keep in step with.
pub fn reset_letter(to: &str, link: &str, app: &str) -> crate::mail::Letter {
    let minutes = lifetime_minutes(RESET);
    crate::mail::Letter {
        to: to.to_string(),
        subject: format!("Reset your password — {app}"),
        body: format!(
            "Somebody asked to reset the password for this address in {app}.\n\
             \n\
             Choose a new one here:\n\
             {link}\n\
             \n\
             The link works once, for {minutes} minutes.\n\
             \n\
             If it was not you, there is nothing to do: your password has not\n\
             changed, and nobody can change it without this link.\n"
        ),
        html: None,
    }
}

/// The email for a sign-in link.
pub fn signin_letter(to: &str, link: &str, app: &str) -> crate::mail::Letter {
    let minutes = lifetime_minutes(SIGNIN);
    crate::mail::Letter {
        to: to.to_string(),
        subject: format!("Sign in to {app}"),
        body: format!(
            "Somebody asked to sign in to {app} as this address.\n\
             \n\
             Sign in here:\n\
             {link}\n\
             \n\
             The link works once, for {minutes} minutes, and signs in only\n\
             the device it is opened on.\n\
             \n\
             If it was not you, there is nothing to do: without this link\n\
             nobody can use it.\n"
        ),
        html: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_hash_is_stable_and_not_the_token() {
        assert_eq!(hash("abc"), hash("abc"));
        assert_ne!(hash("abc"), "abc");
        assert_eq!(hash("abc").len(), 64);
    }

    #[test]
    fn an_expiry_is_half_an_hour_later_and_still_sorts_as_text() {
        let now = "2026-09-21T10:00:00Z";
        let later = expiry(now, RESET).unwrap();
        assert_eq!(later, "2026-09-21T10:30:00Z");
        assert_eq!(expiry(now, SIGNIN).unwrap(), "2026-09-21T10:15:00Z");
        // The comparison the storage layer relies on.
        assert!(later.as_str() > now);
    }
}
