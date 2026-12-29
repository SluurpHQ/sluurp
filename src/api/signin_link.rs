//! Signing in with a link in an email instead of a password.
//!
//! A choice made at the sign-in page, one sign-in at a time: nothing about
//! the account changes, and somebody who has a password can still use it.
//! See [`crate::links`] for the rules every emailed link follows.
//!
//! The link finishes the way a provider sign-in does — by returning to the
//! application with a session token in the fragment — so an application
//! that already calls `captureOAuthToken()` handles this with no new code.

use super::{Ctx, require_auth_collection};
use crate::auth::Auth;
use crate::error::{Error, Result};
use axum::Json;
use axum::extract::Path;
use axum::http::StatusCode;
use axum::response::Html;
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Debug, Deserialize)]
pub struct LinkRequest {
    email: String,
    /// Where in the application to land afterwards: a path on this origin.
    #[serde(default)]
    redirect: Option<String>,
}

/// Where a finished sign-in may go: a path on this site, and nothing else.
///
/// A redirect that can name another origin turns a sign-in link into a way
/// of handing somebody's session to whoever wrote the link. `//host` is
/// another origin too, as far as a browser is concerned.
fn safe_redirect(wanted: Option<&str>) -> String {
    match wanted {
        Some(path) if path.starts_with('/') && !path.starts_with("//") && !path.contains('\\') => {
            path.to_string()
        }
        _ => "/".to_string(),
    }
}

/// A path, made safe to carry as one value of a query string.
///
/// By hand rather than a crate for one call: everything but the unreserved
/// characters becomes `%XX`, which is what a query value needs and all it
/// needs.
fn encode(value: &str) -> String {
    value
        .bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                (b as char).to_string()
            }
            other => format!("%{other:02X}"),
        })
        .collect()
}

/// Send a sign-in link to an address, if there is an account behind it.
///
/// Answers the same either way, and sends after answering, for the same
/// reason a reset does: this must not be a way to find out who has an
/// account.
pub async fn request(
    ctx: Ctx,
    Path(name): Path<String>,
    Json(body): Json<LinkRequest>,
) -> Result<StatusCode> {
    require_auth_collection(&ctx, &name).await?;
    let settings = ctx.db.mail_settings().await?;

    let email = body.email.trim().to_lowercase();
    let Some(found) = ctx.db.auth_lookup(&name, &email).await? else {
        return Ok(StatusCode::NO_CONTENT);
    };
    if !settings.usable() {
        tracing::warn!(collection = %name, "a sign-in link was asked for, but mail is not configured");
        return Ok(StatusCode::NO_CONTENT);
    }

    let token = crate::links::token(&ctx.sys);
    let now = ctx.sys.clock.now();
    ctx.db
        .store_link(
            &crate::links::hash(&token),
            crate::links::SIGNIN,
            &name,
            &found.id,
            &crate::links::expiry(&now, crate::links::SIGNIN)?,
        )
        .await?;

    let app = ctx
        .app
        .as_ref()
        .map(|a| a.name.clone())
        .unwrap_or_else(|| "this application".to_string());
    let host = ctx.app.as_ref().and_then(|a| a.host.clone());
    let redirect = safe_redirect(body.redirect.as_deref());
    let link = crate::mail::link_for(
        &settings,
        host.as_deref(),
        &format!(
            "/_/signin?collection={name}&token={token}&redirect={}",
            encode(&redirect)
        ),
    );
    let letter = crate::links::signin_letter(&found.email, &link, &app);
    let minutes = crate::links::lifetime_minutes(crate::links::SIGNIN).to_string();
    let template = super::app_file(&ctx, &format!("{}/signin.html", crate::mail::TEMPLATES)).await;
    let letter = crate::mail::themed(
        letter,
        template.as_deref(),
        &[("link", link.as_str()), ("app", app.as_str()), ("email", found.email.as_str()), ("minutes", minutes.as_str())],
    );

    let mailer = ctx.sys.mailer.clone();
    tokio::spawn(async move {
        if let Err(e) = mailer.send(&settings, &letter).await {
            tracing::warn!(to = %letter.to, error = %e, "sign-in link not sent");
        }
    });
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Deserialize)]
pub struct LinkSignin {
    token: String,
}

/// Spend a sign-in link and start a session.
///
/// A POST, not the GET the link itself is. Mail scanners open every link in
/// a message to check it; if opening one signed in, the scanner would spend
/// the token before the person it was sent to ever clicked.
pub async fn confirm(
    ctx: Ctx,
    Path(name): Path<String>,
    Json(body): Json<LinkSignin>,
) -> Result<Json<Value>> {
    require_auth_collection(&ctx, &name).await?;

    let now = ctx.sys.clock.now();
    let spent = ctx
        .db
        .take_link(
            &crate::links::hash(body.token.trim()),
            crate::links::SIGNIN,
            &now,
        )
        .await?;
    let Some((collection, id)) = spent else {
        return Err(Error::bad("this link has expired or has already been used"));
    };
    if collection != name {
        return Err(Error::bad("this link has expired or has already been used"));
    }

    // Following the link proves the address is theirs, which is what
    // `verified` means.
    let mut patch = crate::storage::Record::new();
    patch.insert("verified".into(), json!(true));
    ctx.db
        .update_record(&name, &id, patch, &Auth::superuser())
        .await?;

    tracing::info!(collection = %name, record = %id, "signed in with an emailed link");
    // Through the same gate as a password: a link proves the mailbox, which
    // is one factor, and somebody who asked for two gets asked for the other.
    Ok(Json(
        super::two_factor::first_factor_passed(&ctx, &name, &id, "link").await?,
    ))
}

/// The page a sign-in link opens: one button, pressed by a person.
pub async fn page() -> Html<&'static str> {
    Html(PAGE)
}

const PAGE: &str = r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="referrer" content="no-referrer">
<title>Sign in</title>
<style>
  :root { color-scheme: light dark; --fg: #111; --muted: #666; --bg: #fff; --brand: #1e66b8; --bad: #b42318; }
  @media (prefers-color-scheme: dark) { :root { --fg: #eee; --muted: #999; --bg: #111; --brand: #5b9be0; --bad: #f97066; } }
  * { box-sizing: border-box; }
  body { margin: 0; min-height: 100dvh; display: grid; place-items: center; padding: 16px;
         font: 15px/1.5 system-ui, sans-serif; color: var(--fg); background: var(--bg); }
  main { width: min(360px, 100%); }
  h1 { font-size: 20px; margin: 0 0 4px; }
  p { color: var(--muted); margin: 0 0 20px; }
  button { width: 100%; padding: 10px; border: 0; border-radius: 8px;
           font: inherit; font-weight: 600; color: #fff; background: var(--brand); cursor: pointer; }
  button:disabled { opacity: 0.6; cursor: default; }
  .error { color: var(--bad); margin-top: 12px; min-height: 1.5em; }
</style>
</head>
<body>
<main>
  <div id="ask" hidden>
    <h1>Sign in</h1>
    <p>You followed a sign-in link. Continue to sign in on this device.</p>
    <button id="go" type="button">Continue</button>
    <div class="error" id="error" role="alert"></div>
  </div>
  <form id="second" hidden>
    <h1>One more step</h1>
    <p>Enter the six digits from your authenticator app.</p>
    <input id="code" inputmode="numeric" autocomplete="one-time-code" pattern="[0-9 ]*"
           maxlength="7" required
           style="width:100%;padding:9px 11px;border:1px solid #8884;border-radius:8px;font:inherit;font-size:20px;letter-spacing:.3em;text-align:center;color:inherit;background:transparent;margin-bottom:16px">
    <button id="check" type="submit">Sign in</button>
    <div class="error" id="error2" role="alert"></div>
  </form>
  <div id="broken" hidden>
    <h1>This link does not work</h1>
    <p>It may have been copied incompletely. Ask for a new one from the sign-in page.</p>
  </div>
</main>
<script>
  // A button rather than signing in as the page loads: mail scanners open
  // every link in a message, and one that signed in on opening would be
  // spent by the scanner. The token also leaves the address bar at once.
  // Set when the link, or a provider, was the first factor of two.
  let ticket = null;
  // Or the first factor was given elsewhere — a provider's sign-in — and
  // only the six digits are left: its challenge comes in the fragment,
  // read before the address is cleared.
  const handed = new URLSearchParams(location.hash.slice(1)).get("mfa");
  const params = new URLSearchParams(location.search);
  const token = params.get("token");
  const collection = params.get("collection");
  const wanted = params.get("redirect") || "/";
  // A path on this site and nothing else: a link able to send a finished
  // sign-in to another origin would hand that origin the session.
  const redirect = /^\/(?!\/)/.test(wanted) && !wanted.includes("\\") ? wanted : "/";
  history.replaceState(null, "", location.pathname);

  const $ = (id) => document.getElementById(id);
  if (!collection || !/^[a-z0-9_]+$/.test(collection) || (!token && !handed)) {
    $("broken").hidden = false;
  } else if (handed) {
    ticket = handed;
    $("second").hidden = false;
    $("code").focus();
  } else {
    $("ask").hidden = false;
    $("go").focus();
  }

  // The same hand-off a provider sign-in uses: the application's
  // captureOAuthToken() reads it from the fragment, which is never sent to
  // a server, and clears it.
  const land = (session) =>
    location.replace(`${redirect}#token=${encodeURIComponent(session)}`);

  $("go").addEventListener("click", async () => {
    $("go").disabled = true;
    $("error").textContent = "";
    try {
      const res = await fetch(`/api/collections/${collection}/signin-with-link`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ token }),
      });
      const body = await res.json().catch(() => ({}));
      if (res.ok && body.token) return land(body.token);
      if (res.ok && body.mfaRequired) {
        ticket = body.ticket;
        $("ask").hidden = true;
        $("second").hidden = false;
        $("code").focus();
        return;
      }
      $("error").textContent = body.message || "That did not work. Ask for a new link.";
    } catch {
      $("error").textContent = "Could not reach the server. Try again.";
    }
    $("go").disabled = false;
  });

  $("second").addEventListener("submit", async (event) => {
    event.preventDefault();
    $("check").disabled = true;
    $("error2").textContent = "";
    try {
      const res = await fetch(`/api/collections/${collection}/2fa/verify`, {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ ticket, code: $("code").value }),
      });
      const body = await res.json().catch(() => ({}));
      if (res.ok && body.token) return land(body.token);
      $("error2").textContent = body.message || "That code is not right.";
      $("code").select();
    } catch {
      $("error2").textContent = "Could not reach the server. Try again.";
    }
    $("check").disabled = false;
  });
</script>
</body>
</html>
"#;

#[cfg(test)]
mod tests {
    use super::safe_redirect;

    #[test]
    fn a_redirect_stays_on_this_site() {
        assert_eq!(safe_redirect(Some("/classes")), "/classes");
        assert_eq!(safe_redirect(Some("/#/messages")), "/#/messages");
        assert_eq!(safe_redirect(None), "/");
        // Another origin, in the three shapes that reach one.
        assert_eq!(safe_redirect(Some("https://evil.example")), "/");
        assert_eq!(safe_redirect(Some("//evil.example")), "/");
        assert_eq!(safe_redirect(Some("/\\evil.example")), "/");
    }
}
