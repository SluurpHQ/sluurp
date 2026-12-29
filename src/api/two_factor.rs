//! A second factor: the six digits from an authenticator app.
//!
//! # Sign-in
//!
//! Whatever proved who somebody is first — a password, an emailed link — ends
//! in [`first_factor_passed`]. For somebody without a second factor that
//! hands out a session, as it always did. For somebody with one it hands out
//! a *challenge* instead: a short-lived ticket that is worth nothing on its
//! own, exchanged for a session by [`verify`] with a code from the app.
//!
//! The ticket is a link of purpose `mfa` in the same table as emailed links,
//! with the same rules — hashed, expiring, single use — plus a count of wrong
//! guesses. Six digits are a million possibilities; five tries are a typo or
//! two and not a search.
//!
//! # Recovery
//!
//! There are no recovery codes. Somebody who loses their phone asks an
//! administrator, who turns the second factor off from their record, and
//! signs the account out everywhere while doing it — the person who lost the
//! phone may not be the only one who has it. For a school, a company, any
//! application where people know who runs it, a person is a better recovery
//! mechanism than a list of codes in a drawer.
//!
//! # Whose it is
//!
//! It belongs to the person, like their password: kept against the identity
//! collection rather than an application's profile, so somebody with a
//! second factor has it wherever they sign in.

use super::{Ctx, require_auth_collection};
use crate::error::{Error, Result};
use crate::storage::TwoFactor;
use axum::Json;
use axum::extract::Path;
use axum::http::StatusCode;
use serde::Deserialize;
use serde_json::{Value, json};

/// Wrong codes allowed against one sign-in challenge.
const TRIES: i64 = 5;

/// The collection a person's second factor is kept against.
async fn identity_of(ctx: &Ctx, name: &str) -> Result<String> {
    let collection = ctx.db.get_collection(name).await?;
    Ok(collection
        .extends
        .clone()
        .unwrap_or_else(|| name.to_string()))
}

/// The caller, who has to be signed in to this collection.
fn caller(ctx: &Ctx, name: &str) -> Result<String> {
    match (&ctx.auth.id, &ctx.auth.collection) {
        (Some(id), Some(collection)) if collection == name => Ok(id.clone()),
        _ => Err(Error::Unauthorized(
            "sign in to this collection to change its second factor".into(),
        )),
    }
}

fn unix_now(ctx: &Ctx) -> Result<i64> {
    use time::format_description::well_known::Rfc3339;
    time::OffsetDateTime::parse(&ctx.sys.clock.now(), &Rfc3339)
        .map(|t| t.unix_timestamp())
        .map_err(|e| Error::Other(anyhow::anyhow!("reading the clock: {e}")))
}

/// Somebody has proved who they are; ask for the second factor if they have
/// one, or start the session if they do not.
pub(crate) async fn first_factor_passed(ctx: &Ctx, name: &str, id: &str, how: &str) -> Result<Value> {
    let identity = identity_of(ctx, name).await?;
    let enabled = ctx
        .db
        .two_factor(&identity, id)
        .await?
        .is_some_and(|factor| factor.enabled);
    if !enabled {
        return super::issue_session(ctx, name, id, how).await;
    }

    let ticket = crate::links::token(&ctx.sys);
    let now = ctx.sys.clock.now();
    ctx.db
        .store_link(
            &crate::links::hash(&ticket),
            crate::links::MFA,
            name,
            id,
            &crate::links::expiry(&now, crate::links::MFA)?,
        )
        .await?;
    // No token and no record: nothing about the account is handed over
    // until the second factor has been given.
    Ok(json!({ "mfaRequired": true, "ticket": ticket }))
}

#[derive(Debug, Deserialize)]
pub struct Verify {
    ticket: String,
    code: String,
}

/// Exchange a sign-in challenge and a code for a session.
pub async fn verify(
    ctx: Ctx,
    Path(name): Path<String>,
    Json(body): Json<Verify>,
) -> Result<Json<Value>> {
    require_auth_collection(&ctx, &name).await?;
    let hash = crate::links::hash(body.ticket.trim());
    let now = ctx.sys.clock.now();
    let expired = || Error::Unauthorized("this sign-in has expired; start again".into());

    let (collection, id) = ctx
        .db
        .peek_link(&hash, crate::links::MFA, &now)
        .await?
        .ok_or_else(expired)?;
    if collection != name {
        return Err(expired());
    }

    let identity = identity_of(&ctx, &name).await?;
    let factor = ctx
        .db
        .two_factor(&identity, &id)
        .await?
        .filter(|f| f.enabled)
        .ok_or_else(expired)?;
    let secret = crate::totp::decode(&factor.secret)
        .ok_or_else(|| Error::Other(anyhow::anyhow!("a stored second factor is unreadable")))?;

    let Some(step) = crate::totp::verify(&secret, &body.code, unix_now(&ctx)?, factor.last_step)
    else {
        let open = ctx.db.strike_link(&hash, TRIES, &now).await?;
        return Err(if open {
            Error::Unauthorized("that code is not right".into())
        } else {
            Error::Unauthorized("too many wrong codes; start again".into())
        });
    };

    // Spent, and the step remembered, before the session exists: a code
    // seen over a shoulder must not be good for a second sign-in.
    if ctx
        .db
        .take_link(&hash, crate::links::MFA, &now)
        .await?
        .is_none()
    {
        return Err(expired());
    }
    ctx.db
        .put_two_factor(&TwoFactor {
            last_step: Some(step),
            ..factor
        })
        .await?;
    Ok(Json(super::issue_session(&ctx, &name, &id, "two-step").await?))
}

/// Whether the caller has a second factor.
pub async fn status(ctx: Ctx, Path(name): Path<String>) -> Result<Json<Value>> {
    let id = caller(&ctx, &name)?;
    let identity = identity_of(&ctx, &name).await?;
    let enabled = ctx
        .db
        .two_factor(&identity, &id)
        .await?
        .is_some_and(|f| f.enabled);
    Ok(Json(json!({ "enabled": enabled })))
}

/// Start setting one up: a new secret, and the QR code that carries it.
///
/// Nothing is protected yet. The secret waits, not enabled, until a code
/// made from it is typed back to [`enable`] — the proof that the phone and
/// the server agree, without which a mis-scanned code would lock the account.
pub async fn setup(ctx: Ctx, Path(name): Path<String>) -> Result<Json<Value>> {
    let id = caller(&ctx, &name)?;
    let identity = identity_of(&ctx, &name).await?;
    if ctx
        .db
        .two_factor(&identity, &id)
        .await?
        .is_some_and(|f| f.enabled)
    {
        return Err(Error::bad(
            "a second factor is already on; turn it off before setting up another",
        ));
    }

    let secret = crate::totp::new_secret(&ctx.sys);
    ctx.db
        .put_two_factor(&TwoFactor {
            collection: identity,
            record: id,
            secret: crate::totp::encode(&secret),
            enabled: false,
            last_step: None,
        })
        .await?;

    let account = ctx.auth.email.clone().unwrap_or_default();
    let issuer = ctx
        .app
        .as_ref()
        .map(|a| a.name.clone())
        .unwrap_or_else(|| "Sluurp".to_string());
    let uri = crate::totp::uri(&secret, &account, &issuer);
    Ok(Json(json!({
        // Typed in by hand where a camera is not to hand.
        "secret": crate::totp::encode(&secret),
        "uri": uri,
        "qr": crate::totp::qr_svg(&uri),
    })))
}

#[derive(Debug, Deserialize)]
pub struct Code {
    code: String,
}

/// Turn a set-up second factor on, with a code that proves the app has it.
pub async fn enable(
    ctx: Ctx,
    Path(name): Path<String>,
    Json(body): Json<Code>,
) -> Result<StatusCode> {
    let id = caller(&ctx, &name)?;
    let identity = identity_of(&ctx, &name).await?;
    let factor = ctx
        .db
        .two_factor(&identity, &id)
        .await?
        .ok_or_else(|| Error::bad("set up a second factor first"))?;
    if factor.enabled {
        return Ok(StatusCode::NO_CONTENT);
    }
    let secret = crate::totp::decode(&factor.secret)
        .ok_or_else(|| Error::Other(anyhow::anyhow!("a stored second factor is unreadable")))?;
    let step = crate::totp::verify(&secret, &body.code, unix_now(&ctx)?, None)
        .ok_or_else(|| Error::bad("that code does not match; check the app and try again"))?;

    ctx.db
        .put_two_factor(&TwoFactor {
            enabled: true,
            last_step: Some(step),
            ..factor
        })
        .await?;
    tracing::info!(collection = %name, record = %id, "turned on a second factor");
    crate::security::record(&ctx, &name, &id, "two-step-on", "").await;
    Ok(StatusCode::NO_CONTENT)
}

/// Turn it off, with a current code.
///
/// The code is required, not only the session: somebody holding a session
/// they should not have must not be able to remove the thing that would
/// have stopped them getting the next one.
pub async fn disable(
    ctx: Ctx,
    Path(name): Path<String>,
    Json(body): Json<Code>,
) -> Result<StatusCode> {
    let id = caller(&ctx, &name)?;
    let identity = identity_of(&ctx, &name).await?;
    let Some(factor) = ctx.db.two_factor(&identity, &id).await? else {
        return Ok(StatusCode::NO_CONTENT);
    };
    if factor.enabled {
        let secret = crate::totp::decode(&factor.secret)
            .ok_or_else(|| Error::Other(anyhow::anyhow!("a stored second factor is unreadable")))?;
        crate::totp::verify(&secret, &body.code, unix_now(&ctx)?, factor.last_step)
            .ok_or_else(|| Error::bad("that code does not match"))?;
    }
    ctx.db.remove_two_factor(&identity, &id).await?;
    tracing::info!(collection = %name, record = %id, "turned off a second factor");
    crate::security::record(&ctx, &name, &id, "two-step-off", "").await;
    Ok(StatusCode::NO_CONTENT)
}

/// Whether somebody has a second factor, for an administrator.
pub async fn admin_status(
    ctx: Ctx,
    Path((name, id)): Path<(String, String)>,
) -> Result<Json<Value>> {
    ctx.require_superuser("reading somebody's second factor")?;
    require_auth_collection(&ctx, &name).await?;
    let identity = identity_of(&ctx, &name).await?;
    let enabled = ctx
        .db
        .two_factor(&identity, &id)
        .await?
        .is_some_and(|f| f.enabled);
    Ok(Json(json!({ "enabled": enabled })))
}

/// Turn somebody's second factor off, because they lost the phone.
///
/// Also signs them out everywhere: whoever has the phone now may have a
/// session too, and the point of the reset is that from here on only the
/// person who asked for it gets in.
pub async fn admin_reset(ctx: Ctx, Path((name, id)): Path<(String, String)>) -> Result<StatusCode> {
    ctx.require_superuser("turning off somebody's second factor")?;
    require_auth_collection(&ctx, &name).await?;
    let identity = identity_of(&ctx, &name).await?;
    ctx.db.remove_two_factor(&identity, &id).await?;
    ctx.db.rotate_token_key(&name, &id).await?;
    // Logged, because turning off somebody else's protection is exactly the
    // kind of thing that has to be answerable afterwards.
    tracing::warn!(
        collection = %name,
        record = %id,
        by = ?ctx.auth.id,
        "an administrator turned off a second factor"
    );
    Ok(StatusCode::NO_CONTENT)
}
