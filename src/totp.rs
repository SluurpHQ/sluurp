//! Time-based one-time passwords (RFC 6238): the six digits an
//! authenticator app shows.
//!
//! The parameters are the ones every authenticator agrees on without being
//! told — HMAC-SHA1, thirty-second steps, six digits — because the one
//! setting nobody can get wrong is the one nobody has to choose.
//!
//! # On storing the secret
//!
//! Unlike a password, the secret cannot be hashed: the server has to compute
//! the same code the phone does, so it needs the secret itself. It is kept in
//! a table that no API reads out, like `password_hash`. Encrypting it with a
//! key kept in the same database would look like protection without being
//! any; a key kept elsewhere is a deployment decision this does not make for
//! anybody.

use data_encoding::BASE32_NOPAD;
use hmac::{Hmac, Mac};
use sha1::Sha1;

/// Seconds a code lasts.
pub const STEP_SECS: i64 = 30;

/// Digits in a code.
pub const DIGITS: u32 = 6;

/// A new secret: 20 random bytes, which is what RFC 4226 recommends for SHA1.
///
/// From the system's id source rather than a random number generator of its
/// own, so a deterministic test process makes deterministic secrets.
pub fn new_secret(sys: &crate::sys::Sys) -> Vec<u8> {
    let seed = format!(
        "{}{}{}",
        sys.ids.new_id(),
        sys.ids.new_id(),
        sys.ids.new_id()
    );
    // Hashed down to 20 bytes: the ids are base36 text, and a secret made of
    // the raw text would use a fraction of each byte's possible values.
    let mut mac = Hmac::<Sha1>::new_from_slice(b"sluurp totp secret").expect("any key length");
    mac.update(seed.as_bytes());
    mac.finalize().into_bytes().to_vec()
}

/// A secret as an authenticator app wants it typed.
pub fn encode(secret: &[u8]) -> String {
    BASE32_NOPAD.encode(secret)
}

pub fn decode(text: &str) -> Option<Vec<u8>> {
    BASE32_NOPAD
        .decode(text.trim().to_uppercase().replace(' ', "").as_bytes())
        .ok()
}

/// The code for one time step.
pub fn code_at(secret: &[u8], step: i64) -> String {
    let mut mac = Hmac::<Sha1>::new_from_slice(secret).expect("any key length");
    mac.update(&step.to_be_bytes());
    let hash = mac.finalize().into_bytes();
    // Dynamic truncation, as the RFC defines it.
    let offset = (hash[hash.len() - 1] & 0x0f) as usize;
    let binary = ((u32::from(hash[offset]) & 0x7f) << 24)
        | (u32::from(hash[offset + 1]) << 16)
        | (u32::from(hash[offset + 2]) << 8)
        | u32::from(hash[offset + 3]);
    format!(
        "{:0width$}",
        binary % 10u32.pow(DIGITS),
        width = DIGITS as usize
    )
}

/// Which step a moment falls in.
pub fn step_of(unix_secs: i64) -> i64 {
    unix_secs.div_euclid(STEP_SECS)
}

/// Check a code, returning the step it belongs to.
///
/// One step either side is accepted, because a phone's clock and a server's
/// are rarely the same and a code typed in the last second of its thirty is
/// a code typed in the next thirty. Wider than that and a code seen over a
/// shoulder stays good for longer than it has to.
///
/// `after` is the last step already used. A code at or before it is refused
/// even if it is otherwise right: a code is one-time, and somebody who saw
/// it being typed should not be able to type it again.
pub fn verify(secret: &[u8], code: &str, unix_secs: i64, after: Option<i64>) -> Option<i64> {
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    if code.len() != DIGITS as usize || !code.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let now = step_of(unix_secs);
    [now - 1, now, now + 1]
        .into_iter()
        .filter(|step| after.is_none_or(|used| *step > used))
        .find(|step| constant_time_eq(code_at(secret, *step).as_bytes(), code.as_bytes()))
}

/// Equality that takes as long for a near miss as for a far one.
fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The address an authenticator app reads from a QR code.
///
/// `issuer` is what the app lists the account under, so it is the
/// application's name rather than Sluurp's: nobody using a school's app
/// should have to know what it is built on to find its codes.
pub fn uri(secret: &[u8], account: &str, issuer: &str) -> String {
    let issuer = percent(issuer);
    format!(
        "otpauth://totp/{issuer}:{}?secret={}&issuer={issuer}&algorithm=SHA1&digits={DIGITS}&period={STEP_SECS}",
        percent(account),
        encode(secret),
    )
}

fn percent(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (b as char).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}

/// A QR code for that address, as SVG.
///
/// Rendered on the server, so the page showing it needs no library of its own
/// and nothing about the secret leaves for somebody else's service to render.
pub fn qr_svg(uri: &str) -> String {
    use qrcode::render::svg;
    qrcode::QrCode::new(uri.as_bytes())
        .map(|code| {
            code.render::<svg::Color>()
                .min_dimensions(200, 200)
                .quiet_zone(true)
                .build()
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// RFC 6238, appendix B: the SHA1 vectors, as six digits.
    #[test]
    fn it_agrees_with_the_rfc() {
        let secret = b"12345678901234567890";
        let cases = [
            (59, "287082"),
            (1_111_111_109, "081804"),
            (1_111_111_111, "050471"),
            (1_234_567_890, "005924"),
            (2_000_000_000, "279037"),
            (20_000_000_000, "353130"),
        ];
        for (secs, expected) in cases {
            assert_eq!(code_at(secret, step_of(secs)), expected, "at {secs}");
        }
    }

    #[test]
    fn a_code_is_good_for_one_step_either_side() {
        let secret = b"12345678901234567890";
        let at = 1_234_567_890;
        let code = code_at(secret, step_of(at));
        assert!(verify(secret, &code, at, None).is_some());
        assert!(verify(secret, &code, at + STEP_SECS, None).is_some());
        assert!(verify(secret, &code, at - STEP_SECS, None).is_some());
        assert!(verify(secret, &code, at + 3 * STEP_SECS, None).is_none());
    }

    /// A code is one-time: the step it belongs to, once used, is used.
    #[test]
    fn a_code_cannot_be_used_twice() {
        let secret = b"12345678901234567890";
        let at = 1_234_567_890;
        let code = code_at(secret, step_of(at));
        let used = verify(secret, &code, at, None).unwrap();
        assert!(verify(secret, &code, at, Some(used)).is_none());
    }

    #[test]
    fn nonsense_is_refused_rather_than_compared() {
        let secret = b"12345678901234567890";
        assert!(verify(secret, "12345", 0, None).is_none());
        assert!(verify(secret, "abcdef", 0, None).is_none());
        assert!(verify(secret, "", 0, None).is_none());
    }

    #[test]
    fn a_secret_survives_the_round_trip_through_base32() {
        let secret = vec![7u8; 20];
        assert_eq!(decode(&encode(&secret)).unwrap(), secret);
        // As somebody might type it, grouped and in lower case.
        let typed = encode(&secret).to_lowercase();
        assert_eq!(decode(&typed).unwrap(), secret);
    }

    #[test]
    fn the_uri_names_the_application() {
        let uri = uri(&[1; 20], "edna@springfield.k12.us", "Example School");
        assert!(uri.starts_with("otpauth://totp/Example%20School:edna%40springfield.k12.us?"));
        assert!(uri.contains("issuer=Example%20School"));
    }
}
