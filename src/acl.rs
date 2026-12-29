//! What a caller may do, asked before they try it.
//!
//! Sluurp already answers "may they?" on every write and filters every read,
//! and that is the answer that counts: a screen cannot grant itself anything
//! by rendering a button. But a screen that can only find out by being refused
//! has to offer the refusal as a feature — a button that fails, a form that
//! is rejected on submit, a menu of things half of which are not yours.
//!
//! So this asks the *same* rules the same way, ahead of time. Not a second
//! authorisation engine: a second reading of the only one, which is what
//! keeps the two from ever disagreeing. There is nothing here that decides
//! anything. Every answer below is produced by compiling the collection's own
//! rule, and a caller who ignores every one of them is exactly as restricted
//! as before.
//!
//! The three answers come from what compiling a rule can yield, which is the
//! same trichotomy partial evaluation gives anyone who has done this — OPA's
//! data filtering calls them unconditional allow, conditional, and
//! unconditional deny:
//!
//! - **allow** — the rule is absent-as-in-open, or every term in it was known
//!   and true. `@request.auth.roles ~ "admin"` for an administrator is not a
//!   query; it was settled the moment their roles were in hand.
//! - **deny** — no rule at all (the locked default), or every term was known
//!   and false. Nothing in this collection will ever match for them.
//! - **conditional** — what is left refers to the record, so the answer is a
//!   property of rows rather than of the caller. `author = @request.auth.id`
//!   is the common one: they may edit *some* of these.
//!
//! A UI showing a control for a conditional verdict is right to: the caller
//! may indeed do this to something. Which something is a question about a
//! row, and the rule itself answers it when the row is read or written.

use serde::{Deserialize, Serialize};

/// One answer about one action on one collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Allow,
    /// Allowed for some records and not others; only a row can say which.
    Conditional,
    Deny,
}

impl Verdict {
    /// Is this worth offering to somebody?
    ///
    /// Conditional counts. A person who may edit their own messages is a
    /// person who may edit messages, and hiding the control until they find
    /// the right row is not caution, it is a worse screen.
    pub fn possible(self) -> bool {
        !matches!(self, Verdict::Deny)
    }
}

/// The SQL a compiled rule folds to when it needed no row at all. These are
/// what `filter` emits for a comparison with no column in it, and reading
/// them back is how a rule that was already settled is recognised as settled.
pub const ALWAYS: &str = "1 = 1";
pub const NEVER: &str = "1 = 0";

/// Read a compiled predicate as one of the three answers.
pub fn verdict_of(sql: &str) -> Verdict {
    match sql {
        ALWAYS => Verdict::Allow,
        NEVER => Verdict::Deny,
        _ => Verdict::Conditional,
    }
}
