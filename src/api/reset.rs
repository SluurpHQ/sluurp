//! Setting a new password without knowing the old one.
//!
//! Two requests and a page. The first sends a link to an address; the page
//! the link opens asks for a new password; the second request spends the
//! link and sets it. See [`crate::links`] for why the link is shaped the way
//! it is.

use super::{Ctx, require_auth_collection};
use crate::auth::Auth;
use crate::error::{Error, Result};
use axum::Json;
use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::Html;
use serde::Deserialize;
use serde_json::json;

#[derive(Debug, Deserialize)]
pub struct ResetRequest {
    email: String,
}

/// Send a reset link to an address, if there is an account behind it.
///
/// The answer is the same either way. "No account with that address" is
/// the one thing this endpoint must not say, because whoever is asking
/// may be finding out which addresses have accounts rather than trying to
/// get into their own.
///
/// An administrator is the exception, told plainly when mail cannot be
/// sent: they are asking on somebody's behalf, from a screen where
/// "nothing happened" is not an answer they can act on.
pub async fn request(
    ctx: Ctx,
    Path(name): Path<String>,
    Json(body): Json<ResetRequest>,
) -> Result<StatusCode> {
    require_auth_collection(&ctx, &name).await?;
    let settings = ctx.db.mail_settings().await?;
    if ctx.auth.superuser && !settings.usable() {
        return Err(Error::bad(
            "mail is not configured, so there is no way to send the link",
        ));
    }

    let email = body.email.trim().to_lowercase();
    let Some(found) = ctx.db.auth_lookup(&name, &email).await? else {
        return Ok(StatusCode::NO_CONTENT);
    };
    if !settings.usable() {
        tracing::warn!(collection = %name, "a password reset was asked for, but mail is not configured");
        return Ok(StatusCode::NO_CONTENT);
    }

    let token = crate::links::token(&ctx.sys);
    let now = ctx.sys.clock.now();
    ctx.db
        .store_link(
            &crate::links::hash(&token),
            crate::links::RESET,
            &name,
            &found.id,
            &crate::links::expiry(&now, crate::links::RESET)?,
        )
        .await?;

    let app = ctx
        .app
        .as_ref()
        .map(|a| a.name.clone())
        .unwrap_or_else(|| "this application".to_string());
    let host = ctx.app.as_ref().and_then(|a| a.host.clone());
    let link = crate::mail::link_for(
        &settings,
        host.as_deref(),
        &format!("/_/reset-password?collection={name}&token={token}"),
    );
    let letter = crate::links::reset_letter(&found.email, &link, &app);
    let minutes = crate::links::lifetime_minutes(crate::links::RESET).to_string();
    let template = super::app_file(&ctx, &format!("{}/reset.html", crate::mail::TEMPLATES)).await;
    let letter = crate::mail::themed(
        letter,
        template.as_deref(),
        &[("link", link.as_str()), ("app", app.as_str()), ("email", found.email.as_str()), ("minutes", minutes.as_str())],
    );

    // Sent after answering, not before. How long an SMTP server takes to
    // accept a message is the other way a caller could tell a real address
    // from an invented one.
    let mailer = ctx.sys.mailer.clone();
    tokio::spawn(async move {
        if let Err(e) = mailer.send(&settings, &letter).await {
            tracing::warn!(to = %letter.to, error = %e, "password reset not sent");
        }
    });
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct ResetConfirm {
    token: String,
    password: String,
}

/// Spend a reset link and set the password it was for.
///
/// Through the ordinary update, as an administrator: that is the path that
/// hashes the password, and it is the path that rotates the account's
/// signing key — so setting a new password this way signs its owner out
/// everywhere, which is what somebody resetting a password they fear is
/// known would want.
pub async fn confirm(
    ctx: Ctx,
    Path(name): Path<String>,
    Json(body): Json<ResetConfirm>,
) -> Result<StatusCode> {
    require_auth_collection(&ctx, &name).await?;
    // Checked before the link is spent, so a password that is too short is
    // a thing to fix and try again rather than a link used up for nothing.
    crate::auth::hash_password(&body.password)?;

    let now = ctx.sys.clock.now();
    let spent = ctx
        .db
        .take_link(
            &crate::links::hash(body.token.trim()),
            crate::links::RESET,
            &now,
        )
        .await?;
    let Some((collection, record)) = spent else {
        return Err(Error::bad("this link has expired or has already been used"));
    };
    // A link is for the collection it was sent from. Presenting it to
    // another is not a way to reset an account over there.
    if collection != name {
        return Err(Error::bad("this link has expired or has already been used"));
    }

    let mut patch = crate::storage::Record::new();
    patch.insert("password".into(), json!(body.password));
    // Following the link proves the address is theirs, which is what
    // `verified` means — so a person who never confirmed their address
    // has just done so.
    patch.insert("verified".into(), json!(true));
    ctx.db
        .update_record(&name, &record, patch, &Auth::superuser())
        .await?;
    crate::security::password_changed(&ctx, &name, &record, "reset-link").await;
    Ok(StatusCode::NO_CONTENT)
}

/// The page a reset link opens.
///
/// Served by Sluurp rather than left to each application, because every
/// application with accounts needs it and none of them should have to
/// write the one page whose mistakes lock people out. Plain HTML with one
/// small script: it has to work for somebody who has never loaded the
/// application, from a link in an email, on whatever they read email on.
pub async fn page() -> Html<&'static str> {
    Html(PAGE)
}

const PAGE: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="referrer" content="no-referrer">
<title>Choose a new password</title>
<style>
  :root { color-scheme: light dark; --fg: #111; --muted: #666; --line: #ddd; --bg: #fff; --brand: #1e66b8; --bad: #b42318; }
  @media (prefers-color-scheme: dark) { :root { --fg: #eee; --muted: #999; --line: #333; --bg: #111; --brand: #5b9be0; --bad: #f97066; } }
  * { box-sizing: border-box; }
  body { margin: 0; min-height: 100dvh; display: grid; place-items: center; padding: 16px;
         font: 15px/1.5 system-ui, sans-serif; color: var(--fg); background: var(--bg); }
  main { width: min(360px, 100%); }
  h1 { font-size: 20px; margin: 0 0 4px; }
  p { color: var(--muted); margin: 0 0 20px; }
  label { display: block; font-size: 13px; font-weight: 500; margin: 12px 0 6px; }
  input { width: 100%; padding: 9px 11px; border: 1px solid var(--line); border-radius: 8px;
          font: inherit; color: inherit; background: transparent; }
  input:focus { outline: 2px solid var(--brand); outline-offset: 1px; border-color: transparent; }
  button { width: 100%; margin-top: 20px; padding: 10px; border: 0; border-radius: 8px;
           font: inherit; font-weight: 600; color: #fff; background: var(--brand); cursor: pointer; }
  button:disabled { opacity: 0.6; cursor: default; }
  .error { color: var(--bad); margin-top: 12px; min-height: 1.5em; }
</style>
</head>
<body>
<main>
  <form id="form" hidden>
    <h1>Choose a new password</h1>
    <p>At least eight characters. Every device signed in to this account will be signed out.</p>
    <label for="password">New password</label>
    <input id="password" type="password" autocomplete="new-password" minlength="8" required autofocus>
    <label for="again">Again</label>
    <input id="again" type="password" autocomplete="new-password" minlength="8" required>
    <button id="go" type="submit">Set password</button>
    <div class="error" id="error" role="alert"></div>
  </form>
  <div id="done" hidden>
    <h1>Password changed</h1>
    <p>You can sign in with it now. This link will not work again.</p>
  </div>
  <div id="broken" hidden>
    <h1>This link does not work</h1>
    <p>It may have been copied incompletely. Ask for a new one from the sign-in page.</p>
  </div>
</main>
<script>
  // The token is read once and then taken out of the address bar, so that
  // it is not left in history, in a screenshot or in a shared screen.
  const params = new URLSearchParams(location.search);
  const token = params.get("token");
  const collection = params.get("collection");
  history.replaceState(null, "", location.pathname);

  const $ = (id) => document.getElementById(id);
  if (!token || !collection || !/^[a-z0-9_]+$/.test(collection)) {
    $("broken").hidden = false;
  } else {
    $("form").hidden = false;
  }

  $("form").addEventListener("submit", async (event) => {
    event.preventDefault();
    const password = $("password").value;
    if (password !== $("again").value) {
      $("error").textContent = "The two passwords are different.";
      return;
    }
    $("go").disabled = true;
    $("error").textContent = "";
    try {
      const res = await fetch(`/api/collections/${collection}/confirm-password-reset`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ token, password }),
      });
      if (res.ok) {
        $("form").hidden = true;
        $("done").hidden = false;
        return;
      }
      const body = await res.json().catch(() => ({}));
      $("error").textContent = body.message || "That did not work. Try again.";
    } catch {
      $("error").textContent = "Could not reach the server. Try again.";
    }
    $("go").disabled = false;
  });
</script>
</body>
</html>
"#;
