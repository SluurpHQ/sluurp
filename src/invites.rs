//! Invitations, and the question of who may open an account at all.
//!
//! An application that takes sign-ups and an application that admits people by
//! invitation are the same application with one switch thrown, and getting
//! that switch wrong is the sort of mistake that is discovered from the logs.
//! So it is a setting on the app — `open`, `invite` or `closed` — enforced by
//! the server, rather than a convention each application implements again in
//! its own hook.
//!
//! # What an invitation is
//!
//! A row naming an auth collection, an address, and the fields the new record
//! will carry. The *fields* are the point. An invitation says "this person
//! joins Springfield Elementary as a parent", and the sign-up request cannot
//! say otherwise, because the fields are read from the invitation and not from
//! the request. Without that, a single leaked link is an account of any kind.
//!
//! # Two halves of one form
//!
//! An invitation is filled in twice. The secretariat fills in the half that is
//! theirs to decide — the organisation, the role, which child this is a parent
//! of — and the person accepting fills in the half that is theirs: their name,
//! their telephone number, a password. `fields` is the first half and `collect`
//! names the second, so the sign-up page knows what to ask for without the
//! application hard-coding a form per kind of invitation.
//!
//! # Records the acceptance brings with it
//!
//! A parent is not only an account. They are an account *and* a custody row
//! joining them to a child who already exists in the school's records with no
//! address and no way to sign in. `links` carries those rows, with `@invited`
//! standing in for the id the new account does not have yet. Without this the
//! link would have to be made by hand afterwards, which is the step that gets
//! forgotten.
//!
//! # The id is the link
//!
//! There is no separate token column. Listing invitations needs an
//! authenticated caller; reading one by id does not, which is exactly the
//! capability a link is. A token beside a random id would be a second name for
//! the same secret and a second thing to get wrong.

use crate::error::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Whether a stranger may open an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Signups {
    /// Anyone may sign up, subject to the collection's create rule.
    Open,
    /// Only with an invitation. The default, because an application that has
    /// not decided should not be open by accident.
    #[default]
    Invite,
    /// Nobody, not even with an invitation. For an app whose accounts come
    /// from a directory, or one that is winding down.
    Closed,
}

impl Signups {
    pub fn as_str(self) -> &'static str {
        match self {
            Signups::Open => "open",
            Signups::Invite => "invite",
            Signups::Closed => "closed",
        }
    }

    /// Parse a stored or submitted setting.
    ///
    /// An unrecognised value reads as `invite` rather than failing: this is
    /// read on the path that decides whether to admit someone, and the safe
    /// answer to "I do not understand this setting" is the careful one.
    pub fn parse(raw: &str) -> Signups {
        match raw.trim().to_ascii_lowercase().as_str() {
            "open" => Signups::Open,
            "closed" => Signups::Closed,
            _ => Signups::Invite,
        }
    }
}

/// An invitation to join an auth collection.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Invite {
    pub id: String,
    pub collection: String,
    pub email: String,
    /// What the new record will carry, decided by whoever sent the invitation.
    #[serde(default)]
    pub fields: BTreeMap<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub invited_by: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires: Option<String>,
    /// What the person accepting is asked for, and what they must give.
    #[serde(default)]
    pub collect: Vec<Ask>,
    /// Rows to create alongside the account.
    #[serde(default)]
    pub links: Vec<Link>,
    /// When it was used. An invitation is good once.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted: Option<String>,
    pub created_at: String,
}

/// One thing the sign-up page asks the person for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Ask {
    /// A field on the collection being joined.
    pub field: String,
    /// What to put above the box. The field name is a poor label and a worse
    /// one in a language that is not English.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    #[serde(default)]
    pub required: bool,
}

/// A record created when the invitation is accepted.
///
/// Anywhere the value is `@invited`, the new account's id is put in its place
/// — which is the only thing the inviter could not have written down, because
/// it did not exist yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub collection: String,
    #[serde(default)]
    pub fields: BTreeMap<String, serde_json::Value>,
}

/// The stand-in for the account that does not exist while the invitation does.
pub const INVITED: &str = "@invited";

impl Link {
    /// This row, with the new account's id filled in.
    pub fn resolve(&self, account_id: &str) -> BTreeMap<String, serde_json::Value> {
        self.fields
            .iter()
            .map(|(key, value)| {
                let value = match value.as_str() {
                    Some(INVITED) => serde_json::Value::String(account_id.to_string()),
                    _ => value.clone(),
                };
                (key.clone(), value)
            })
            .collect()
    }
}

/// Fields an invitation may never set, whatever it says.
///
/// `email` is here because the address is what the invitation *is*, and a
/// second copy in the fields could disagree with it. The rest are the
/// machinery of an auth record: an invitation that could set `password` would
/// be an account somebody else knows the password to, and one that could set
/// `id` could overwrite an existing person.
const REFUSED: [&str; 8] = ["id", "email", "password", "token_key", "created_at", "updated_at", "created_by", "updated_by"];

impl Invite {
    /// Is this invitation still good?
    pub fn live(&self, now: &str) -> bool {
        if self.accepted.is_some() {
            return false;
        }
        match &self.expires {
            // RFC 3339 in UTC sorts the same as it compares, which is why the
            // whole system stores dates that way.
            Some(expires) => expires.as_str() > now,
            None => true,
        }
    }

    /// Why this invitation cannot be used, in words for the person holding it.
    pub fn refusal(&self, now: &str) -> Option<&'static str> {
        if self.accepted.is_some() {
            return Some("that invitation has already been used");
        }
        if !self.live(now) {
            return Some("that invitation has expired");
        }
        None
    }

    /// What a holder may see before they have an account.
    ///
    /// Enough to show them what they are accepting — the address it was sent
    /// to and whether it is still good — and nothing that would make the link
    /// worth collecting for its own sake.
    pub fn public(&self, now: &str) -> serde_json::Value {
        serde_json::json!({
            "id": self.id,
            "collection": self.collection,
            "email": self.email,
            "expires": self.expires,
            "usable": self.live(now),
            // The form, which is the whole point of showing them the page.
            // Not sensitive: it says what the person will be asked, not what
            // they have been granted.
            "collect": self.collect,
        })
    }
}

pub fn validate(invite: &Invite) -> Result<()> {
    if !invite.email.contains('@') || invite.email.trim().len() < 3 {
        return Err(Error::bad("an invitation needs an email address"));
    }
    for key in invite.fields.keys() {
        if REFUSED.contains(&key.as_str()) {
            return Err(Error::bad(format!(
                "an invitation cannot set {key:?}; that is decided by the sign-up or by the server"
            )));
        }
    }
    for ask in &invite.collect {
        if REFUSED.contains(&ask.field.as_str()) {
            return Err(Error::bad(format!(
                "an invitation cannot ask for {:?}",
                ask.field
            )));
        }
        // Asking for something the invitation has already decided would put
        // two answers on one form, and only one of them would be used.
        if invite.fields.contains_key(&ask.field) {
            return Err(Error::bad(format!(
                "{:?} is both decided by this invitation and asked for by it",
                ask.field
            )));
        }
    }
    for link in &invite.links {
        crate::schema::validate_ident("collection", &link.collection)?;
        if !link.fields.values().any(|v| v.as_str() == Some(INVITED)) {
            // A link that does not mention the new account is a row the
            // inviter could have created directly, and creating it here
            // instead only makes it harder to find.
            return Err(Error::bad(format!(
                "a linked {:?} record must use {INVITED:?} somewhere, or it has nothing to do with the invitation",
                link.collection
            )));
        }
    }
    Ok(())
}

/// What the person accepting still has to provide, given what they sent.
pub fn missing(invite: &Invite, provided: &crate::storage::Record) -> Vec<String> {
    invite
        .collect
        .iter()
        .filter(|ask| ask.required)
        .filter(|ask| {
            match provided.get(&ask.field) {
                None | Some(serde_json::Value::Null) => true,
                // A box someone tabbed through is empty, whatever it submits.
                Some(serde_json::Value::String(s)) => s.trim().is_empty(),
                Some(_) => false,
            }
        })
        .map(|ask| ask.field.clone())
        .collect()
}

/// Normalise an address for comparison.
pub fn same_address(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn invite() -> Invite {
        Invite {
            id: "inv1".into(),
            collection: "users".into(),
            email: "ned@springfield.k12.us".into(),
            fields: BTreeMap::new(),
            invited_by: Some("ednakrabappel".into()),
            expires: None,
            collect: Vec::new(),
            links: Vec::new(),
            accepted: None,
            created_at: "2026-09-01T00:00:00Z".into(),
        }
    }

    #[test]
    fn an_unrecognised_setting_reads_as_the_careful_one() {
        assert_eq!(Signups::parse("open"), Signups::Open);
        assert_eq!(Signups::parse("CLOSED"), Signups::Closed);
        // Not "whatever was meant, probably open".
        assert_eq!(Signups::parse("sure"), Signups::Invite);
        assert_eq!(Signups::parse(""), Signups::Invite);
        assert_eq!(Signups::default(), Signups::Invite);
    }

    #[test]
    fn an_invitation_is_good_once() {
        let mut invite = invite();
        assert!(invite.live("2026-09-19T00:00:00Z"));
        invite.accepted = Some("2026-09-19T09:00:00Z".into());
        assert!(!invite.live("2026-09-19T10:00:00Z"));
        assert_eq!(
            invite.refusal("2026-09-19T10:00:00Z"),
            Some("that invitation has already been used")
        );
    }

    #[test]
    fn an_invitation_can_run_out() {
        let mut invite = invite();
        invite.expires = Some("2026-09-18T00:00:00Z".into());
        assert!(!invite.live("2026-09-19T00:00:00Z"));
        assert!(invite.live("2026-09-17T00:00:00Z"));
        // No expiry means no expiry, rather than expired at the epoch.
        invite.expires = None;
        assert!(invite.live("2099-01-01T00:00:00Z"));
    }

    #[test]
    fn an_invitation_cannot_hand_out_a_password() {
        let mut invite = invite();
        invite.fields.insert("password".into(), json!("hunter2"));
        // An account somebody else knows the password to is not an account.
        assert!(validate(&invite).is_err());

        let mut invite = self::invite();
        invite.fields.insert("id".into(), json!("ednakrabappel"));
        assert!(validate(&invite).is_err());
    }

    #[test]
    fn an_invitation_may_decide_the_ordinary_fields() {
        let mut invite = invite();
        invite.fields.insert("org".into(), json!("springfieldes"));
        invite.fields.insert("roles".into(), json!(["parent"]));
        assert!(validate(&invite).is_ok());
    }

    #[test]
    fn an_invitation_needs_somewhere_to_send() {
        let mut invite = invite();
        invite.email = "ned".into();
        assert!(validate(&invite).is_err());
    }

    #[test]
    fn what_a_holder_sees_carries_no_fields() {
        let mut invite = invite();
        invite.fields.insert("roles".into(), json!(["teacher"]));
        let public = invite.public("2026-09-19T00:00:00Z");
        assert_eq!(public["email"], "ned@springfield.k12.us");
        assert_eq!(public["usable"], true);
        assert!(public.get("fields").is_none());
        assert!(public.get("invited_by").is_none());
    }

    fn ask(field: &str, required: bool) -> Ask {
        Ask {
            field: field.into(),
            label: None,
            required,
        }
    }

    #[test]
    fn the_form_says_what_is_still_wanted() {
        let mut invite = invite();
        invite.collect = vec![ask("first_name", true), ask("phone", false)];

        let mut given = crate::storage::Record::new();
        assert_eq!(missing(&invite, &given), vec!["first_name".to_string()]);

        // A box tabbed through is empty, whatever it submits.
        given.insert("first_name".into(), json!("   "));
        assert_eq!(missing(&invite, &given), vec!["first_name".to_string()]);

        given.insert("first_name".into(), json!("Ned"));
        assert!(missing(&invite, &given).is_empty());
        // The optional one was never wanted badly enough to refuse over.
        assert!(!given.contains_key("phone"));
    }

    #[test]
    fn a_field_cannot_be_both_decided_and_asked_for() {
        let mut invite = invite();
        invite.fields.insert("roles".into(), json!(["parent"]));
        invite.collect = vec![ask("roles", true)];
        // Two answers on one form, only one of which would be used.
        assert!(validate(&invite).is_err());
    }

    #[test]
    fn an_invitation_cannot_ask_for_a_field_it_must_not_have() {
        let mut invite = invite();
        invite.collect = vec![ask("id", true)];
        assert!(validate(&invite).is_err());
    }

    #[test]
    fn a_linked_row_learns_the_new_accounts_id() {
        let link = Link {
            collection: "custodies".into(),
            fields: [
                ("role".to_string(), json!("parent")),
                ("custodian".to_string(), json!(INVITED)),
                ("child".to_string(), json!("bartsimpson00")),
            ]
            .into_iter()
            .collect(),
        };

        // This is the row the secretariat could not write when they sent the
        // invitation, because the parent had no account to point at.
        let resolved = link.resolve("nedflanders00");
        assert_eq!(resolved["custodian"], json!("nedflanders00"));
        assert_eq!(resolved["child"], json!("bartsimpson00"));
        assert_eq!(resolved["role"], json!("parent"));
    }

    #[test]
    fn a_link_that_ignores_the_invitation_is_refused() {
        let mut invite = invite();
        invite.links = vec![Link {
            collection: "custodies".into(),
            fields: [("child".to_string(), json!("bartsimpson00"))]
                .into_iter()
                .collect(),
        }];
        // A row the inviter could have created directly, hidden inside an
        // invitation where nobody would look for it.
        assert!(validate(&invite).is_err());
    }

    #[test]
    fn an_address_is_compared_without_case() {
        assert!(same_address(
            "Ned@Springfield.k12.us ",
            "ned@springfield.k12.us"
        ));
        assert!(!same_address(
            "ned@springfield.k12.us",
            "nedd@springfield.k12.us"
        ));
    }
}
