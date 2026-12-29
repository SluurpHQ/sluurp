//! Telling somebody, when they are not looking.
//!
//! An application that holds conversations has to be able to reach people who
//! are not in it. The alternative is that a message waits until somebody
//! happens to open the tab, which for a school means a permission slip nobody
//! answers and a parent who says they were never told.
//!
//! # What it does not try to be
//!
//! Not a mail client. The message is *in the application*; the email says
//! there is one and links to it. That is a deliberate limit and it is stated
//! in the message itself, because an email that looks like a conversation
//! invites a reply to an address nobody reads — and a reply lost that way is
//! worse than no notification at all.
//!
//! # What is worth not doing
//!
//! Emailing every message in a chat room. A channel is a room people are
//! *in*; a thread is something that waits for them. Sending for the first is
//! how a notification feature teaches everybody to filter it, so only threads
//! are sent, and only to people who were not watching when it arrived.
//!
//! # The seam
//!
//! [`Mailer`] is a trait for the same reason the clock is: a test that wants
//! to know whether a notification was sent should not need an SMTP server,
//! and the parts worth testing — who is chosen, what it says, what the link
//! is — have nothing to do with SMTP.

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

/// Where a project's outgoing mail goes.
///
/// In the project's own settings rather than in a bundle, for the same
/// reason an OAuth secret is: a bundle is content-addressed and served, and
/// a password in one is a password published.
pub const SETTING: &str = "mail";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    /// `smtp.example.com:587`. Empty means notifications are off, which is
    /// the default and a perfectly good way to run.
    #[serde(default)]
    pub host: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub username: String,
    /// Never sent back out of the API. A settings page shows whether one is
    /// set, not what it is.
    #[serde(default)]
    pub password: String,
    /// The address mail appears to come from.
    #[serde(default)]
    pub from: String,
    /// The name beside it: "Springfield Elementary" rather than a bare
    /// address, because a bare address in an inbox reads as machinery.
    #[serde(default)]
    pub from_name: String,
    /// Where a link in a notification points. Absent falls back to the
    /// app's own hostname, which is usually right and occasionally not —
    /// a server behind a proxy knows its public name and this does not.
    #[serde(default)]
    pub base_url: String,
    /// STARTTLS on the submission port, which is what 587 means. Turned off
    /// only for a local relay that does not speak TLS at all.
    #[serde(default = "yes")]
    pub tls: bool,
}

fn yes() -> bool {
    true
}

/// Nothing set yet: STARTTLS on, as for a stored setting without the field. A derived default would turn it off,
/// and the first save of a form that never shows it (only the fields it does) would keep it off.
impl Default for Settings {
    fn default() -> Self {
        Self {
            host: String::new(),
            port: 0,
            username: String::new(),
            password: String::new(),
            from: String::new(),
            from_name: String::new(),
            base_url: String::new(),
            tls: yes(),
        }
    }
}

impl Settings {
    /// Is there enough here to send anything?
    pub fn usable(&self) -> bool {
        !self.host.trim().is_empty() && !self.from.trim().is_empty()
    }

    /// What a settings page may see.
    ///
    /// Everything except the password, which is replaced by whether there is
    /// one. A field that comes back blank looks unset, and an administrator
    /// who retypes a password they did not need to is the smallest of the
    /// harms that follows.
    pub fn public(&self) -> serde_json::Value {
        serde_json::json!({
            "host": self.host,
            "port": self.port,
            "username": self.username,
            "hasPassword": !self.password.is_empty(),
            "from": self.from,
            "fromName": self.from_name,
            "baseUrl": self.base_url,
            "tls": self.tls,
            "usable": self.usable(),
        })
    }
}

/// One message to send.
#[derive(Debug, Clone, PartialEq)]
pub struct Letter {
    pub to: String,
    pub subject: String,
    /// Plain text: always there, and all a notification needs.
    pub body: String,
    /// An HTML version, sent beside the text (`multipart/alternative`) when an app gives one: its own template for
    /// Sluurp's letters (`emails/<name>.html`, see [`themed`]) or `ctx.mail({ html })`. Mail programs that show HTML
    /// show it; the rest, and anything that reads mail as text, have the text.
    pub html: Option<String>,
}

/// Where an app keeps its letters' HTML: `emails/signin.html`, `emails/reset.html`. Server-only, like functions.
pub const TEMPLATES: &str = "emails";

/// An app's template for a letter, filled in: each `{{name}}` becomes its value, escaped for HTML, and the
/// template's `<title>`, when it has one, becomes the subject. No template: the letter as it was.
pub fn themed(mut letter: Letter, template: Option<&str>, vars: &[(&str, &str)]) -> Letter {
    let Some(template) = template else { return letter };
    let mut html = template.to_string();
    for (name, value) in vars {
        html = html.replace(&format!("{{{{{name}}}}}"), &escape_html(value));
    }
    let title = html
        .find("<title>")
        .and_then(|a| html[a + 7..].find("</title>").map(|b| html[a + 7..a + 7 + b].trim().to_string()));
    if let Some(title) = title.map(|t| unescape_html(&t)).filter(|t| !t.is_empty()) {
        letter.subject = title;
    }
    letter.html = Some(html);
    letter
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;")
}

fn unescape_html(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'").replace("&amp;", "&")
}

/// The message as it goes out: text alone, or text and HTML as alternatives of each other.
pub fn compose(settings: &Settings, letter: &Letter) -> Result<lettre::Message> {
    use lettre::message::MultiPart;
    let from = if settings.from_name.trim().is_empty() {
        settings.from.clone()
    } else {
        format!("{} <{}>", settings.from_name, settings.from)
    };
    let builder = lettre::Message::builder()
        .from(from.parse().map_err(|e| Error::bad(format!("bad sender address: {e}")))?)
        .to(letter.to.parse().map_err(|e| Error::bad(format!("bad recipient address: {e}")))?)
        .subject(letter.subject.clone());
    match &letter.html {
        Some(html) => builder.multipart(MultiPart::alternative_plain_html(letter.body.clone(), html.clone())),
        None => builder.body(letter.body.clone()),
    }
    .map_err(|e| Error::Other(anyhow::anyhow!("composing mail: {e}")))
}

/// How mail leaves the process.
#[async_trait::async_trait]
pub trait Mailer: Send + Sync {
    async fn send(&self, settings: &Settings, letter: &Letter) -> Result<()>;
}

/// The real one.
pub struct Smtp;

#[async_trait::async_trait]
impl Mailer for Smtp {
    async fn send(&self, settings: &Settings, letter: &Letter) -> Result<()> {
        use lettre::transport::smtp::authentication::Credentials;
        use lettre::{AsyncSmtpTransport, AsyncTransport, Tokio1Executor};

        if !settings.usable() {
            return Err(Error::bad("no mail server is configured"));
        }
        let message = compose(settings, letter)?;

        let mut builder = if settings.tls {
            AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&settings.host)
                .map_err(|e| Error::Other(anyhow::anyhow!("mail transport: {e}")))?
        } else {
            AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&settings.host)
        };
        if settings.port != 0 {
            builder = builder.port(settings.port);
        }
        if !settings.username.is_empty() {
            builder = builder.credentials(Credentials::new(
                settings.username.clone(),
                settings.password.clone(),
            ));
        }

        builder
            .build()
            .send(message)
            .await
            .map_err(|e| Error::Other(anyhow::anyhow!("sending mail: {e}")))?;
        Ok(())
    }
}

/// A mailer that keeps what it was given.
///
/// For tests, and for a deployment that wants to see what would be sent
/// before pointing it at a real relay.
#[derive(Default)]
pub struct Recorded {
    sent: Mutex<Vec<Letter>>,
}

impl Recorded {
    pub fn new() -> Arc<Recorded> {
        Arc::new(Recorded::default())
    }

    pub fn sent(&self) -> Vec<Letter> {
        self.sent.lock().expect("recorded mail").clone()
    }

    pub fn clear(&self) {
        self.sent.lock().expect("recorded mail").clear();
    }
}

#[async_trait::async_trait]
impl Mailer for Recorded {
    async fn send(&self, _settings: &Settings, letter: &Letter) -> Result<()> {
        self.sent
            .lock()
            .expect("recorded mail")
            .push(letter.clone());
        Ok(())
    }
}

/// A mailer that does nothing, for a server with no mail configured.
pub struct Silent;

#[async_trait::async_trait]
impl Mailer for Silent {
    async fn send(&self, _settings: &Settings, _letter: &Letter) -> Result<()> {
        Ok(())
    }
}

/// Where a notification points.
///
/// The configured base if there is one, the app's hostname otherwise. A
/// server behind a proxy knows its public name and this does not, which is
/// why the setting exists and why it wins.
pub fn link_for(settings: &Settings, host: Option<&str>, path: &str) -> String {
    let base = if !settings.base_url.trim().is_empty() {
        settings.base_url.trim().trim_end_matches('/').to_string()
    } else if let Some(host) = host.filter(|h| !h.is_empty()) {
        // https, because a link in an email that downgrades to http is a
        // link that arrives at a warning.
        format!("https://{host}")
    } else {
        String::new()
    };
    format!("{base}{path}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_configuration_without_a_host_sends_nothing() {
        let mut settings = Settings::default();
        assert!(!settings.usable());
        settings.host = "smtp.example.com".into();
        assert!(!settings.usable(), "a sender is needed too");
        settings.from = "school@example.com".into();
        assert!(settings.usable());
    }

    #[test]
    fn a_password_never_comes_back_out() {
        let settings = Settings {
            host: "smtp.example.com".into(),
            from: "school@example.com".into(),
            password: "hunter2".into(),
            ..Default::default()
        };
        let public = settings.public();
        assert_eq!(public["hasPassword"], true);
        // Not blanked, not starred: absent. A field that comes back blank
        // looks unset.
        assert!(public.get("password").is_none(), "{public}");
    }

    #[test]
    fn a_configured_base_wins_over_the_hostname() {
        let mut settings = Settings::default();
        assert_eq!(
            link_for(&settings, Some("school.example.com"), "/#/messages"),
            "https://school.example.com/#/messages"
        );

        // A server behind a proxy knows its public name and the request
        // does not.
        settings.base_url = "https://school.example.org/app/".into();
        assert_eq!(
            link_for(&settings, Some("internal.local"), "/#/messages"),
            "https://school.example.org/app/#/messages"
        );
    }

    #[test]
    fn a_template_fills_in_escaped_and_names_the_subject() {
        let letter = Letter { to: "a@example.com".into(), subject: "Sign in to app".into(), body: "text".into(), html: None };
        let out = themed(
            letter.clone(),
            Some("<html><head><title>Sign in to {{app}}</title></head><body><a href=\"{{link}}\">Go</a> {{app}}</body></html>"),
            &[("app", "Tom & Jerry's <Shop>"), ("link", "https://x.example/?a=1&b=2")],
        );
        assert_eq!(out.subject, "Sign in to Tom & Jerry's <Shop>");
        let html = out.html.unwrap();
        assert!(html.contains("Tom &amp; Jerry&#39;s &lt;Shop&gt;"), "{html}");
        assert!(html.contains(r#"href="https://x.example/?a=1&amp;b=2""#), "{html}");
        assert_eq!(out.body, "text", "the text stays as it was");
        assert_eq!(themed(letter.clone(), None, &[]), letter, "no template, no change");
    }

    #[test]
    fn html_goes_out_beside_the_text() {
        let settings = Settings { host: "smtp.example.com".into(), from: "app@example.com".into(), from_name: "App".into(), ..Settings::default() };
        let mut letter = Letter { to: "a@example.com".into(), subject: "Hi".into(), body: "plain words".into(), html: None };
        let plain = String::from_utf8(compose(&settings, &letter).unwrap().formatted()).unwrap();
        assert!(!plain.contains("multipart"), "{plain}");
        letter.html = Some("<p>rich words</p>".into());
        let both = String::from_utf8(compose(&settings, &letter).unwrap().formatted()).unwrap();
        assert!(both.contains("multipart/alternative"), "{both}");
        assert!(both.contains("text/plain") && both.contains("plain words"), "{both}");
        assert!(both.contains("text/html") && both.contains("rich words"), "{both}");
    }

    #[tokio::test]
    async fn a_recorded_mailer_keeps_what_it_was_given() {
        let mailer = Recorded::new();
        let settings = Settings::default();
        mailer
            .send(
                &settings,
                &Letter {
                    to: "marge@example.com".into(),
                    subject: "Hello".into(),
                    body: "Body".into(),
                    html: None,
                },
            )
            .await
            .unwrap();
        assert_eq!(mailer.sent().len(), 1);
        assert_eq!(mailer.sent()[0].to, "marge@example.com");
    }
}
