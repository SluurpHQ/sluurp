//! The key-based half of `crypto.subtle` for server code, on `ring`:
//! AES-GCM, ECDSA (P-256, P-384), Ed25519, RSASSA-PKCS1-v1_5 and RSA-PSS,
//! PBKDF2 and HKDF, with keys in the `raw`, `pkcs8`, `spki` and `jwk`
//! formats. Bytes cross as base64.
//!
//! A private key is kept as PKCS #8 whatever it came in as, with its public
//! half beside it: EC as the uncompressed point, Ed25519 as its 32 bytes,
//! RSA as a PKCS #1 `RSAPublicKey`, the forms `ring` verifies with.
//!
//! What `ring` lacks comes from RustCrypto's crates: RSA key generation and
//! RSA-OAEP (`rsa`), AES-CBC and AES-CTR (`aes`, `cbc`, `ctr`), ECDH on
//! P-256 and P-384 (`p256`, `p384`) and X25519 (`x25519-dalek`).

use crate::error::{Error, Result};
use data_encoding::{BASE64, BASE64URL_NOPAD};
use ring::{aead, hkdf, pbkdf2, rand::SystemRandom, signature};
use serde_json::{Value, json};

fn b64(data: &[u8]) -> Value {
    json!(BASE64.encode(data))
}

fn bytes(call: &Value, name: &str) -> Result<Vec<u8>> {
    match &call[name] {
        Value::Null => Ok(Vec::new()),
        v => BASE64
            .decode(v.as_str().unwrap_or("").as_bytes())
            .map_err(|_| Error::bad(format!("crypto.subtle: {name} is not valid base64"))),
    }
}

fn text<'a>(call: &'a Value, name: &str) -> &'a str {
    call[name].as_str().unwrap_or("")
}

fn failed(what: &str) -> Error {
    Error::bad(format!("OperationError: {what}"))
}

// ---------------------------------------------------------------- DER

const EC_PUBLIC: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x02, 0x01];
const P256: &[u8] = &[0x2A, 0x86, 0x48, 0xCE, 0x3D, 0x03, 0x01, 0x07];
const P384: &[u8] = &[0x2B, 0x81, 0x04, 0x00, 0x22];
const ED25519: &[u8] = &[0x2B, 0x65, 0x70];
const RSA: &[u8] = &[0x2A, 0x86, 0x48, 0x86, 0xF7, 0x0D, 0x01, 0x01, 0x01];
const X25519: &[u8] = &[0x2B, 0x65, 0x6E];

fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let n = content.len();
    if n < 0x80 {
        out.push(n as u8);
    } else {
        let len = n.to_be_bytes();
        let len = &len[len.iter().position(|b| *b != 0).unwrap_or(len.len() - 1)..];
        out.push(0x80 | len.len() as u8);
        out.extend_from_slice(len);
    }
    out.extend_from_slice(content);
    out
}

fn seq(parts: &[Vec<u8>]) -> Vec<u8> {
    tlv(0x30, &parts.concat())
}

/// A positive INTEGER from big-endian bytes.
fn int(value: &[u8]) -> Vec<u8> {
    let start = value.iter().position(|b| *b != 0).unwrap_or(value.len().saturating_sub(1));
    let mut v = value[start..].to_vec();
    if v.first().is_none_or(|b| b & 0x80 != 0) {
        v.insert(0, 0);
    }
    tlv(0x02, &v)
}

/// One element: its tag, its content, and what follows it.
fn read(input: &[u8]) -> Result<(u8, &[u8], &[u8])> {
    let bad = || failed("the key's encoding is not valid DER");
    let (&tag, rest) = input.split_first().ok_or_else(bad)?;
    let (&first, rest) = rest.split_first().ok_or_else(bad)?;
    let (len, rest) = if first < 0x80 {
        (first as usize, rest)
    } else {
        let n = (first & 0x7F) as usize;
        if n == 0 || n > 4 || rest.len() < n {
            return Err(bad());
        }
        (rest[..n].iter().fold(0usize, |a, b| (a << 8) | *b as usize), &rest[n..])
    };
    if rest.len() < len {
        return Err(bad());
    }
    Ok((tag, &rest[..len], &rest[len..]))
}

fn read_all(mut input: &[u8]) -> Result<Vec<(u8, &[u8])>> {
    let mut out = Vec::new();
    while !input.is_empty() {
        let (tag, content, rest) = read(input)?;
        out.push((tag, content));
        input = rest;
    }
    Ok(out)
}

/// An INTEGER's magnitude, without the sign byte.
fn unsigned(v: &[u8]) -> &[u8] {
    let start = v.iter().position(|b| *b != 0).unwrap_or(v.len().saturating_sub(1));
    &v[start..]
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    P256,
    P384,
    Ed25519,
    X25519,
    Rsa,
}

impl Kind {
    fn of(call: &Value) -> Result<Kind> {
        match (text(call, "kind"), text(call, "curve")) {
            ("ec", "P-256") => Ok(Kind::P256),
            ("ec", "P-384") => Ok(Kind::P384),
            ("ed25519", _) => Ok(Kind::Ed25519),
            ("x25519", _) => Ok(Kind::X25519),
            ("rsa", _) => Ok(Kind::Rsa),
            (kind, curve) => Err(Error::bad(format!("NotSupportedError: {kind} {curve}"))),
        }
    }

    fn describe(self) -> Value {
        match self {
            Kind::P256 => json!({ "kind": "ec", "curve": "P-256" }),
            Kind::P384 => json!({ "kind": "ec", "curve": "P-384" }),
            Kind::Ed25519 => json!({ "kind": "ed25519" }),
            Kind::X25519 => json!({ "kind": "x25519" }),
            Kind::Rsa => json!({ "kind": "rsa" }),
        }
    }

    fn algorithm(self) -> Vec<u8> {
        match self {
            Kind::P256 => seq(&[tlv(0x06, EC_PUBLIC), tlv(0x06, P256)]),
            Kind::P384 => seq(&[tlv(0x06, EC_PUBLIC), tlv(0x06, P384)]),
            Kind::Ed25519 => seq(&[tlv(0x06, ED25519)]),
            Kind::X25519 => seq(&[tlv(0x06, X25519)]),
            Kind::Rsa => seq(&[tlv(0x06, RSA), vec![0x05, 0x00]]),
        }
    }

    fn from_algorithm(content: &[u8]) -> Result<Kind> {
        let parts = read_all(content)?;
        let oid = |i: usize| parts.get(i).filter(|(t, _)| *t == 0x06).map(|(_, c)| *c);
        match (oid(0), oid(1)) {
            (Some(EC_PUBLIC), Some(P256)) => Ok(Kind::P256),
            (Some(EC_PUBLIC), Some(P384)) => Ok(Kind::P384),
            (Some(ED25519), _) => Ok(Kind::Ed25519),
            (Some(X25519), _) => Ok(Kind::X25519),
            (Some(RSA), _) => Ok(Kind::Rsa),
            _ => Err(Error::bad("NotSupportedError: the key's algorithm is not one of P-256 or P-384, Ed25519, X25519 or RSA")),
        }
    }

    fn signing(self) -> &'static signature::EcdsaSigningAlgorithm {
        if self == Kind::P384 { &signature::ECDSA_P384_SHA384_FIXED_SIGNING } else { &signature::ECDSA_P256_SHA256_FIXED_SIGNING }
    }

    fn size(self) -> usize {
        if self == Kind::P384 { 48 } else { 32 }
    }
}

fn spki(kind: Kind, public: &[u8]) -> Vec<u8> {
    seq(&[kind.algorithm(), tlv(0x03, &[&[0u8][..], public].concat())])
}

fn read_spki(der: &[u8]) -> Result<(Kind, Vec<u8>)> {
    let (_, outer, _) = read(der)?;
    let parts = read_all(outer)?;
    let [(0x30, algorithm), (0x03, key)] = parts.as_slice() else {
        return Err(failed("not a SubjectPublicKeyInfo"));
    };
    Ok((Kind::from_algorithm(algorithm)?, key.get(1..).unwrap_or_default().to_vec()))
}

/// The private parts inside a PKCS #8 document: EC `d`, the Ed25519 seed, or
/// RSA's `RSAPrivateKey` elements.
fn read_pkcs8(der: &[u8]) -> Result<(Kind, Vec<Vec<u8>>)> {
    let (_, outer, _) = read(der)?;
    let parts = read_all(outer)?;
    let (Some((0x30, algorithm)), Some((0x04, inner))) = (parts.get(1), parts.get(2)) else {
        return Err(failed("not a PKCS #8 private key"));
    };
    let kind = Kind::from_algorithm(algorithm)?;
    Ok(match kind {
        Kind::Ed25519 | Kind::X25519 => {
            let (_, seed, _) = read(inner)?;
            (kind, vec![seed.to_vec()])
        }
        Kind::P256 | Kind::P384 => {
            let (_, body, _) = read(inner)?;
            let items = read_all(body)?;
            let d = items.iter().find(|(t, _)| *t == 0x04).map(|(_, c)| c.to_vec()).ok_or_else(|| failed("no private key"))?;
            (kind, vec![d])
        }
        Kind::Rsa => {
            let (_, body, _) = read(inner)?;
            (kind, read_all(body)?.into_iter().skip(1).map(|(_, c)| unsigned(c).to_vec()).collect())
        }
    })
}

fn pkcs8(kind: Kind, private: &[Vec<u8>], public: &[u8]) -> Vec<u8> {
    let inner = match kind {
        Kind::Ed25519 | Kind::X25519 => tlv(0x04, &private[0]),
        Kind::P256 | Kind::P384 => seq(&[
            int(&[1]),
            tlv(0x04, &private[0]),
            tlv(0xA1, &tlv(0x03, &[&[0u8][..], public].concat())),
        ]),
        Kind::Rsa => seq(&[vec![int(&[0])], private.iter().map(|p| int(p)).collect()].concat()),
    };
    seq(&[int(&[0]), kind.algorithm(), tlv(0x04, &inner)])
}

// ---------------------------------------------------------------- keys

/// The public half of a PKCS #8 private key, checking it on the way.
fn public_of(kind: Kind, der: &[u8]) -> Result<Vec<u8>> {
    use signature::KeyPair;
    let bad = |_| failed("the private key is not valid");
    let rng = SystemRandom::new();
    Ok(match kind {
        Kind::P256 | Kind::P384 => signature::EcdsaKeyPair::from_pkcs8(kind.signing(), der, &rng).map_err(bad)?.public_key().as_ref().to_vec(),
        Kind::Ed25519 => signature::Ed25519KeyPair::from_pkcs8_maybe_unchecked(der).map_err(bad)?.public_key().as_ref().to_vec(),
        Kind::X25519 => x25519_dalek::PublicKey::from(&x25519_secret(der)?).as_bytes().to_vec(),
        Kind::Rsa => signature::RsaKeyPair::from_pkcs8(der).map_err(bad)?.public_key().as_ref().to_vec(),
    })
}

fn x25519_secret(der: &[u8]) -> Result<x25519_dalek::StaticSecret> {
    let (_, private) = read_pkcs8(der)?;
    let seed: [u8; 32] = private[0].as_slice().try_into().map_err(|_| failed("an X25519 key is 32 bytes"))?;
    Ok(x25519_dalek::StaticSecret::from(seed))
}

fn jwk_bytes(jwk: &Value, name: &str) -> Result<Vec<u8>> {
    BASE64URL_NOPAD
        .decode(jwk[name].as_str().unwrap_or("").trim_end_matches('=').as_bytes())
        .map_err(|_| Error::bad(format!("DataError: the JWK's {name} is not base64url")))
}

fn jwk_text(data: &[u8]) -> Value {
    json!(BASE64URL_NOPAD.encode(data))
}

/// A key from a JWK: its kind, public half and, when it has one, PKCS #8.
fn read_jwk(jwk: &Value) -> Result<Value> {
    let (kind, public, private) = match (jwk["kty"].as_str(), jwk["crv"].as_str()) {
        (Some("EC"), Some(curve)) => {
            let kind = Kind::of(&json!({ "kind": "ec", "curve": curve }))?;
            let public = [vec![4u8], jwk_bytes(jwk, "x")?, jwk_bytes(jwk, "y")?].concat();
            let private = jwk.get("d").map(|_| jwk_bytes(jwk, "d")).transpose()?.map(|d| vec![d]);
            (kind, public, private)
        }
        (Some("OKP"), Some(curve @ ("Ed25519" | "X25519"))) => {
            let private = jwk.get("d").map(|_| jwk_bytes(jwk, "d")).transpose()?.map(|d| vec![d]);
            (if curve == "X25519" { Kind::X25519 } else { Kind::Ed25519 }, jwk_bytes(jwk, "x")?, private)
        }
        (Some("RSA"), _) => {
            let (n, e) = (jwk_bytes(jwk, "n")?, jwk_bytes(jwk, "e")?);
            let public = seq(&[int(&n), int(&e)]);
            let private = match jwk.get("d") {
                Some(_) => Some(
                    [n, e]
                        .into_iter()
                        .map(Ok)
                        .chain(["d", "p", "q", "dp", "dq", "qi"].iter().map(|k| jwk_bytes(jwk, k)))
                        .collect::<Result<Vec<_>>>()?,
                ),
                None => None,
            };
            (Kind::Rsa, public, private)
        }
        _ => return Err(Error::bad("NotSupportedError: the JWK's kty and crv")),
    };
    let mut out = kind.describe();
    out["public"] = b64(&public);
    if let Some(private) = private {
        let der = pkcs8(kind, &private, &public);
        // The public half the private one implies, not the one the JWK said.
        out["public"] = b64(&public_of(kind, &der)?);
        out["pkcs8"] = b64(&der);
    }
    Ok(out)
}

fn write_jwk(kind: Kind, public: &[u8], der: Option<&[u8]>) -> Result<Value> {
    let mut jwk = match kind {
        Kind::P256 | Kind::P384 => {
            let n = kind.size();
            if public.len() != 1 + 2 * n {
                return Err(failed("the public key is not an uncompressed point"));
            }
            json!({ "kty": "EC", "crv": if kind == Kind::P256 { "P-256" } else { "P-384" }, "x": jwk_text(&public[1..1 + n]), "y": jwk_text(&public[1 + n..]) })
        }
        Kind::Ed25519 => json!({ "kty": "OKP", "crv": "Ed25519", "x": jwk_text(public) }),
        Kind::X25519 => json!({ "kty": "OKP", "crv": "X25519", "x": jwk_text(public) }),
        Kind::Rsa => {
            let (_, body, _) = read(public)?;
            let parts = read_all(body)?;
            json!({ "kty": "RSA", "n": jwk_text(unsigned(parts[0].1)), "e": jwk_text(unsigned(parts[1].1)) })
        }
    };
    if let Some(der) = der {
        let (_, private) = read_pkcs8(der)?;
        match kind {
            Kind::Rsa => {
                for (name, value) in ["d", "p", "q", "dp", "dq", "qi"].iter().zip(private.iter().skip(2)) {
                    jwk[*name] = jwk_text(value);
                }
            }
            _ => jwk["d"] = jwk_text(&private[0]),
        }
    }
    Ok(jwk)
}

// ---------------------------------------------------------------- operations

fn digest_of(name: &str) -> Result<(&'static dyn signature::RsaEncoding, &'static dyn signature::RsaEncoding, &'static signature::RsaParameters, &'static signature::RsaParameters, pbkdf2::Algorithm, hkdf::Algorithm)> {
    use signature as s;
    Ok(match name {
        "SHA-256" => (&s::RSA_PKCS1_SHA256, &s::RSA_PSS_SHA256, &s::RSA_PKCS1_2048_8192_SHA256, &s::RSA_PSS_2048_8192_SHA256, pbkdf2::PBKDF2_HMAC_SHA256, hkdf::HKDF_SHA256),
        "SHA-384" => (&s::RSA_PKCS1_SHA384, &s::RSA_PSS_SHA384, &s::RSA_PKCS1_2048_8192_SHA384, &s::RSA_PSS_2048_8192_SHA384, pbkdf2::PBKDF2_HMAC_SHA384, hkdf::HKDF_SHA384),
        "SHA-512" => (&s::RSA_PKCS1_SHA512, &s::RSA_PSS_SHA512, &s::RSA_PKCS1_2048_8192_SHA512, &s::RSA_PSS_2048_8192_SHA512, pbkdf2::PBKDF2_HMAC_SHA512, hkdf::HKDF_SHA512),
        other => return Err(Error::bad(format!("NotSupportedError: hash {other}"))),
    })
}

struct Len(usize);
impl hkdf::KeyType for Len {
    fn len(&self) -> usize {
        self.0
    }
}

/// One `crypto.subtle` operation the prelude could not do alone.
pub fn handle(op: &str, call: &Value) -> Result<Value> {
    let rng = SystemRandom::new();
    match op {
        "subtle.aes" => {
            let key = bytes(call, "key")?;
            let alg = match key.len() {
                16 => &aead::AES_128_GCM,
                32 => &aead::AES_256_GCM,
                _ => return Err(Error::bad("DataError: an AES-GCM key is 128 or 256 bits here")),
            };
            let key = aead::LessSafeKey::new(aead::UnboundKey::new(alg, &key).map_err(|_| failed("bad key"))?);
            let nonce = aead::Nonce::try_assume_unique_for_key(&bytes(call, "iv")?)
                .map_err(|_| Error::bad("OperationError: the AES-GCM iv is 12 bytes here"))?;
            let aad = aead::Aad::from(bytes(call, "aad")?);
            let mut data = bytes(call, "data")?;
            if call["encrypt"].as_bool() == Some(true) {
                key.seal_in_place_append_tag(nonce, aad, &mut data).map_err(|_| failed("encryption failed"))?;
                Ok(b64(&data))
            } else {
                let plain = key.open_in_place(nonce, aad, &mut data).map_err(|_| failed("decryption failed"))?;
                Ok(b64(plain))
            }
        }
        "subtle.generate" => {
            let kind = Kind::of(call)?;
            let der = match kind {
                Kind::P256 | Kind::P384 => signature::EcdsaKeyPair::generate_pkcs8(kind.signing(), &rng).map_err(|_| failed("generating the key"))?,
                Kind::Ed25519 => signature::Ed25519KeyPair::generate_pkcs8(&rng).map_err(|_| failed("generating the key"))?,
                Kind::X25519 => {
                    let mut seed = [0u8; 32];
                    ring::rand::SecureRandom::fill(&rng, &mut seed).map_err(|_| failed("generating the key"))?;
                    let der = pkcs8(kind, &[seed.to_vec()], &[]);
                    return Ok(json!({ "pkcs8": b64(&der), "public": b64(&public_of(kind, &der)?) }));
                }
                Kind::Rsa => {
                    use rsa::pkcs8::EncodePrivateKey;
                    let bits = call["bits"].as_u64().unwrap_or(2048) as usize;
                    if !(2048..=8192).contains(&bits) || bits % 8 != 0 {
                        return Err(Error::bad("OperationError: an RSA key is 2048 to 8192 bits here"));
                    }
                    let exponent = unsigned(&bytes(call, "exponent")?).iter().fold(0u64, |a, b| (a << 8) | *b as u64);
                    if exponent != 0 && exponent != 65537 {
                        return Err(Error::bad("OperationError: the public exponent is 65537 here"));
                    }
                    let key = rsa::RsaPrivateKey::new(&mut rand_core::OsRng, bits).map_err(|e| failed(&e.to_string()))?;
                    let der = key.to_pkcs8_der().map_err(|e| failed(&e.to_string()))?;
                    return Ok(json!({ "pkcs8": b64(der.as_bytes()), "public": b64(&public_of(kind, der.as_bytes())?) }));
                }
            };
            Ok(json!({ "pkcs8": b64(der.as_ref()), "public": b64(&public_of(kind, der.as_ref())?) }))
        }
        "subtle.pkcs8.read" => {
            let der = bytes(call, "der")?;
            let (kind, _) = read_pkcs8(&der)?;
            let mut out = kind.describe();
            out["public"] = b64(&public_of(kind, &der)?);
            out["pkcs8"] = b64(&der);
            Ok(out)
        }
        "subtle.spki.read" => {
            let (kind, public) = read_spki(&bytes(call, "der")?)?;
            let mut out = kind.describe();
            out["public"] = b64(&public);
            Ok(out)
        }
        "subtle.spki.write" => Ok(b64(&spki(Kind::of(call)?, &bytes(call, "public")?))),
        "subtle.jwk.read" => read_jwk(&call["jwk"]),
        "subtle.jwk.write" => {
            let der = call.get("pkcs8").filter(|v| !v.is_null()).map(|_| bytes(call, "pkcs8")).transpose()?;
            write_jwk(Kind::of(call)?, &bytes(call, "public")?, der.as_deref())
        }
        "subtle.sign" => {
            let kind = Kind::of(call)?;
            let der = bytes(call, "pkcs8")?;
            let data = bytes(call, "data")?;
            let bad = |_| failed("the private key is not valid");
            let signed = match kind {
                Kind::X25519 => return Err(Error::bad("NotSupportedError: X25519 keys agree on a secret; they do not sign")),
                Kind::P256 | Kind::P384 => signature::EcdsaKeyPair::from_pkcs8(kind.signing(), &der, &rng)
                    .map_err(bad)?
                    .sign(&rng, &data)
                    .map_err(|_| failed("signing"))?
                    .as_ref()
                    .to_vec(),
                Kind::Ed25519 => signature::Ed25519KeyPair::from_pkcs8_maybe_unchecked(&der).map_err(bad)?.sign(&data).as_ref().to_vec(),
                Kind::Rsa => {
                    let pair = signature::RsaKeyPair::from_pkcs8(&der).map_err(bad)?;
                    let (pkcs1, pss, ..) = digest_of(text(call, "hash"))?;
                    let mut out = vec![0; pair.public().modulus_len()];
                    let padding = if text(call, "scheme") == "pss" { pss } else { pkcs1 };
                    pair.sign(padding, &rng, &data, &mut out).map_err(|_| failed("signing"))?;
                    out
                }
            };
            Ok(b64(&signed))
        }
        "subtle.verify" => {
            let kind = Kind::of(call)?;
            let (public, sig, data) = (bytes(call, "public")?, bytes(call, "signature")?, bytes(call, "data")?);
            let alg: &dyn signature::VerificationAlgorithm = match kind {
                Kind::X25519 => return Err(Error::bad("NotSupportedError: X25519 keys agree on a secret; they do not sign")),
                Kind::P256 => &signature::ECDSA_P256_SHA256_FIXED,
                Kind::P384 => &signature::ECDSA_P384_SHA384_FIXED,
                Kind::Ed25519 => &signature::ED25519,
                Kind::Rsa => {
                    let (_, _, pkcs1, pss, ..) = digest_of(text(call, "hash"))?;
                    if text(call, "scheme") == "pss" { pss } else { pkcs1 }
                }
            };
            Ok(json!(signature::UnparsedPublicKey::new(alg, &public).verify(&data, &sig).is_ok()))
        }
        "subtle.pbkdf2" => {
            let (.., alg, _) = digest_of(text(call, "hash"))?;
            let iterations = std::num::NonZeroU32::new(call["iterations"].as_u64().unwrap_or(0) as u32)
                .ok_or_else(|| Error::bad("OperationError: PBKDF2 needs at least one iteration"))?;
            let mut out = vec![0; (call["bits"].as_u64().unwrap_or(0) / 8) as usize];
            pbkdf2::derive(alg, iterations, &bytes(call, "salt")?, &bytes(call, "key")?, &mut out);
            Ok(b64(&out))
        }
        "subtle.hkdf" => {
            let (.., alg) = digest_of(text(call, "hash"))?;
            let n = (call["bits"].as_u64().unwrap_or(0) / 8) as usize;
            let info = bytes(call, "info")?;
            let mut out = vec![0; n];
            hkdf::Salt::new(alg, &bytes(call, "salt")?)
                .extract(&bytes(call, "key")?)
                .expand(&[&info], Len(n))
                .and_then(|okm| okm.fill(&mut out))
                .map_err(|_| failed("HKDF can't make that many bits"))?;
            Ok(b64(&out))
        }
        "subtle.oaep" => {
            use rsa::pkcs1::DecodeRsaPublicKey;
            use rsa::pkcs8::DecodePrivateKey;
            let label = String::from_utf8(bytes(call, "label")?).map_err(|_| Error::bad("NotSupportedError: an RSA-OAEP label is UTF-8 text here"))?;
            let padding = || -> Result<rsa::Oaep> {
                let with = |o: rsa::Oaep| if label.is_empty() { o } else { rsa::Oaep { label: Some(label.clone()), ..o } };
                Ok(match text(call, "hash") {
                    "SHA-256" => with(rsa::Oaep::new::<rsa::sha2::Sha256>()),
                    "SHA-384" => with(rsa::Oaep::new::<rsa::sha2::Sha384>()),
                    "SHA-512" => with(rsa::Oaep::new::<rsa::sha2::Sha512>()),
                    other => return Err(Error::bad(format!("NotSupportedError: RSA-OAEP with {other}"))),
                })
            };
            let data = bytes(call, "data")?;
            if call["encrypt"].as_bool() == Some(true) {
                let key = rsa::RsaPublicKey::from_pkcs1_der(&bytes(call, "public")?).map_err(|_| failed("the public key is not valid"))?;
                Ok(b64(&key.encrypt(&mut rand_core::OsRng, padding()?, &data).map_err(|e| failed(&e.to_string()))?))
            } else {
                let key = rsa::RsaPrivateKey::from_pkcs8_der(&bytes(call, "pkcs8")?).map_err(|_| failed("the private key is not valid"))?;
                Ok(b64(&key.decrypt(padding()?, &data).map_err(|_| failed("decryption failed"))?))
            }
        }
        "subtle.cbc" => {
            use aes::cipher::{BlockDecryptMut, BlockEncryptMut, KeyIvInit, block_padding::Pkcs7};
            let (key, iv, data) = (bytes(call, "key")?, bytes(call, "iv")?, bytes(call, "data")?);
            if iv.len() != 16 {
                return Err(Error::bad("OperationError: the AES-CBC iv is 16 bytes"));
            }
            let encrypt = call["encrypt"].as_bool() == Some(true);
            macro_rules! run {
                ($aes:ty) => {
                    if encrypt {
                        cbc::Encryptor::<$aes>::new_from_slices(&key, &iv).map_err(|_| failed("bad key"))?.encrypt_padded_vec_mut::<Pkcs7>(&data)
                    } else {
                        cbc::Decryptor::<$aes>::new_from_slices(&key, &iv).map_err(|_| failed("bad key"))?.decrypt_padded_vec_mut::<Pkcs7>(&data).map_err(|_| failed("decryption failed"))?
                    }
                };
            }
            let out = match key.len() {
                16 => run!(aes::Aes128),
                24 => run!(aes::Aes192),
                32 => run!(aes::Aes256),
                _ => return Err(Error::bad("DataError: an AES key is 128, 192 or 256 bits")),
            };
            Ok(b64(&out))
        }
        "subtle.ctr" => {
            use aes::cipher::{KeyIvInit, StreamCipher};
            let (key, counter, mut data) = (bytes(call, "key")?, bytes(call, "counter")?, bytes(call, "data")?);
            if counter.len() != 16 {
                return Err(Error::bad("OperationError: the AES-CTR counter is 16 bytes"));
            }
            macro_rules! run {
                ($ctr:ident, $aes:ty) => {
                    ctr::$ctr::<$aes>::new_from_slices(&key, &counter).map_err(|_| failed("bad key"))?.apply_keystream(&mut data)
                };
            }
            macro_rules! sized {
                ($ctr:ident) => {
                    match key.len() {
                        16 => run!($ctr, aes::Aes128),
                        24 => run!($ctr, aes::Aes192),
                        32 => run!($ctr, aes::Aes256),
                        _ => return Err(Error::bad("DataError: an AES key is 128, 192 or 256 bits")),
                    }
                };
            }
            match call["length"].as_u64().unwrap_or(64) {
                128 => sized!(Ctr128BE),
                64 => sized!(Ctr64BE),
                32 => sized!(Ctr32BE),
                n => return Err(Error::bad(format!("NotSupportedError: an AES-CTR counter of {n} bits; use 32, 64 or 128"))),
            }
            Ok(b64(&data))
        }
        "subtle.ecdh" => {
            let kind = Kind::of(call)?;
            let (der, peer) = (bytes(call, "pkcs8")?, bytes(call, "public")?);
            let bad_peer = |_| Error::bad("InvalidAccessError: the other side's public key is not valid");
            let shared: Vec<u8> = match kind {
                Kind::P256 => {
                    use p256::pkcs8::DecodePrivateKey;
                    let mine = p256::SecretKey::from_pkcs8_der(&der).map_err(|_| failed("the private key is not valid"))?;
                    let theirs = p256::PublicKey::from_sec1_bytes(&peer).map_err(bad_peer)?;
                    p256::ecdh::diffie_hellman(mine.to_nonzero_scalar(), theirs.as_affine()).raw_secret_bytes().to_vec()
                }
                Kind::P384 => {
                    use p384::pkcs8::DecodePrivateKey;
                    let mine = p384::SecretKey::from_pkcs8_der(&der).map_err(|_| failed("the private key is not valid"))?;
                    let theirs = p384::PublicKey::from_sec1_bytes(&peer).map_err(bad_peer)?;
                    p384::ecdh::diffie_hellman(mine.to_nonzero_scalar(), theirs.as_affine()).raw_secret_bytes().to_vec()
                }
                Kind::X25519 => {
                    let theirs: [u8; 32] = peer.as_slice().try_into().map_err(|_| Error::bad("InvalidAccessError: an X25519 public key is 32 bytes"))?;
                    let out = x25519_secret(&der)?.diffie_hellman(&x25519_dalek::PublicKey::from(theirs));
                    // As the standard asks: a small-order point gives all zeros, and is refused.
                    if !out.was_contributory() {
                        return Err(failed("the other side's key gives no shared secret"));
                    }
                    out.as_bytes().to_vec()
                }
                _ => return Err(Error::bad("NotSupportedError: ECDH is on P-256, P-384 and X25519")),
            };
            let bits = call["bits"].as_u64().map(|b| b as usize).unwrap_or(shared.len() * 8);
            if bits > shared.len() * 8 || bits % 8 != 0 {
                return Err(failed("asked for more bits than the shared secret has"));
            }
            Ok(b64(&shared[..bits / 8]))
        }
        _ => Err(Error::bad(format!("unknown operation {op}"))),
    }
}
