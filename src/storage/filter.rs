//! A small, closed filter language for list queries.
//!
//! `status = "open" && (priority > 2 || title ~ "urgent")`
//!
//! Compiles to a SQL fragment plus bound parameters. Column names are checked
//! against the collection's schema and values are always bound, never
//! interpolated, so a filter string can never reach SQLite as syntax.

use crate::error::{Error, Result};
use rusqlite::types::Value as SqlValue;
use std::collections::HashMap;

#[derive(Debug)]
pub struct Compiled {
    pub sql: String,
    pub params: Vec<SqlValue>,
}

/// What one `@request.…` name resolves to.
///
/// Most are a single value. A few are a *set* — a caller's roles being the
/// one that matters — and a set is not a string with commas in it: asking
/// whether `"admin,teacher"` contains `"admin"` also says yes to
/// `"superadmin"`, and an authorisation check that is right by accident is
/// wrong. So the set stays a set all the way to the comparison.
#[derive(Debug, Clone, PartialEq)]
pub enum Ref {
    One(SqlValue),
    Many(Vec<String>),
}

impl From<SqlValue> for Ref {
    fn from(value: SqlValue) -> Self {
        Ref::One(value)
    }
}

/// Values a rule may reference as `@request.auth.id` and friends. Anything not
/// present resolves to NULL rather than erroring, so a rule written for a
/// logged-in caller is simply false for an anonymous one.
pub type Context = HashMap<String, Ref>;

/// The `@request.…` names a rule mentions.
///
/// Read off the text rather than off a parse, because the caller needs this
/// *before* compiling: what a rule refers to decides what has to be fetched
/// to resolve it, and fetching everything a rule might want on the chance it
/// does is the cost this exists to avoid.
///
/// A scan rather than a regex: the shape is fixed — `@request.` followed by
/// dotted identifiers — and one pass over a short string beats a dependency.
pub fn references(input: &str) -> Vec<String> {
    let mut found = Vec::new();
    let bytes = input.as_bytes();
    let mut i = 0;
    while let Some(at) = input[i..].find("@request.") {
        let start = i + at;
        let mut end = start + "@request.".len();
        while end < bytes.len() {
            let c = bytes[end] as char;
            if c.is_ascii_alphanumeric() || c == '_' || c == '.' {
                end += 1;
            } else {
                break;
            }
        }
        // A trailing dot belongs to the sentence, not to the name.
        let name = input[start..end].trim_end_matches('.').to_string();
        if !found.contains(&name) {
            found.push(name);
        }
        i = end.max(start + 1);
    }
    found
}

pub fn compile(input: &str, columns: &[&str]) -> Result<Compiled> {
    compile_with(input, columns, &Context::new())
}

/// Moments a rule can name: `@now`, and `@years_ago.13` or `@days_ago.30`
/// as the start of that day, RFC 3339 like every stored date, so
/// `birthday <= @years_ago.13` reads "at least thirteen".
fn moment(path: &str) -> Option<Ref> {
    use time::format_description::well_known::Rfc3339;
    let now = time::OffsetDateTime::now_utc();
    let at = if path == "@now" {
        now
    } else if let Some(n) = path.strip_prefix("@days_ago.") {
        (now - time::Duration::days(n.parse().ok()?)).replace_time(time::Time::MIDNIGHT)
    } else {
        let n = path.strip_prefix("@years_ago.")?;
        let years: i32 = n.parse().ok()?;
        let date = now.date();
        let back = date
            .replace_year(date.year() - years)
            // 29 February, some years on: the day before.
            .or_else(|_| {
                date.replace_day(28)
                    .and_then(|d| d.replace_year(d.year() - years))
            })
            .ok()?;
        back.midnight().assume_utc()
    };
    Some(Ref::One(SqlValue::Text(at.format(&Rfc3339).ok()?)))
}

/// One step along a relation, for a path such as `pupil.class = "4A"`: the
/// collection the relation points at, where its rows are read from, the
/// fields a filter may name there, and its list rule as this caller has it
/// (`None` for none to apply). A collection the caller may not list is a
/// step that matches nothing (`rule` of `1 = 0`), not an error: a path
/// through it finds no rows, as listing it would.
pub struct Hop {
    pub target: String,
    pub source: String,
    pub columns: Vec<String>,
    pub rule: Option<Compiled>,
    /// A relation the other way (`comments_via_post`): the field of the
    /// target pointing back, so the step is "a record of it points at this one".
    pub via: Option<String>,
}

/// A collection's full-text index: its FTS5 table, the table its rows are
/// in, and the fields it holds.
pub struct TextIndex {
    pub fts: String,
    pub table: String,
    pub fields: Vec<String>,
}

/// How a filter follows relations: `from` is the collection the path is in
/// (`None` for the one filtered), `field` the relation to follow.
pub trait Follow {
    fn hop(&self, from: Option<&str>, field: &str) -> Result<Hop>;

    /// The full-text index of `collection` (`None` for the one filtered),
    /// for `@@`.
    fn text(&self, _collection: Option<&str>) -> Result<TextIndex> {
        Err(Error::bad("@@ cannot be used here"))
    }

    /// The table the filtered rows are read from, as SQL names it, so a
    /// score can reach back to its row; `None` where nothing is ranked.
    fn root(&self) -> Option<String> {
        None
    }
}

/// No relations to follow: a path is refused, plainly.
struct Nowhere;
impl Follow for Nowhere {
    fn hop(&self, _: Option<&str>, field: &str) -> Result<Hop> {
        Err(Error::bad(format!(
            "{field:?}: relation paths cannot be used here"
        )))
    }
}

pub fn compile_with(input: &str, columns: &[&str], context: &Context) -> Result<Compiled> {
    compile_following(input, columns, context, &Nowhere)
}

/// As `compile_with`, following relation paths (`pupil.class = "4A"`) with `follow`.
pub fn compile_following(
    input: &str,
    columns: &[&str],
    context: &Context,
    follow: &dyn Follow,
) -> Result<Compiled> {
    compile_ranked(input, columns, context, follow).map(|(c, _)| c)
}

/// As `compile_following`, with a score per `@@` for ranking: each a SQL
/// expression for the row's best BM25 among what it matched, NULL for none.
pub fn compile_ranked(
    input: &str,
    columns: &[&str],
    context: &Context,
    follow: &dyn Follow,
) -> Result<(Compiled, Vec<(String, Compiled)>)> {
    let tokens = lex(input)?;
    let mut p = Parser {
        tokens,
        pos: 0,
        columns,
        context,
        params: Vec::new(),
        follow,
        at: None,
        scores: Vec::new(),
    };
    let sql = p.expr()?;
    if p.pos != p.tokens.len() {
        return Err(Error::bad("unexpected trailing input in filter"));
    }
    let scores = std::mem::take(&mut p.scores);
    Ok((Compiled {
        sql,
        params: p.params,
    }, scores))
}

#[derive(Debug, Clone, PartialEq)]
enum Tok {
    Ident(String),
    Str(String),
    Num(f64),
    Bool(bool),
    Null,
    Op(String),
    /// A `@request.…` reference, resolved from the context at parse time.
    Ctx(String),
    And,
    Or,
    LParen,
    RParen,
    Comma,
    /// `!` before a group: `!(a = 1 || b = 2)`.
    Not,
}

const SINGLE_QUOTE: char = '\'';
const DOUBLE_QUOTE: char = '"';
const BACKSLASH: char = '\\';

fn lex(s: &str) -> Result<Vec<Tok>> {
    let b: Vec<char> = s.chars().collect();
    let mut i = 0;
    let mut out = Vec::new();
    while i < b.len() {
        let c = b[i];
        if c.is_whitespace() {
            i += 1;
        } else if c == '(' {
            out.push(Tok::LParen);
            i += 1;
        } else if c == ')' {
            out.push(Tok::RParen);
            i += 1;
        } else if c == ',' {
            out.push(Tok::Comma);
            i += 1;
        } else if c == '!' && b[i + 1..].iter().find(|ch| !ch.is_whitespace()) == Some(&'(') {
            out.push(Tok::Not);
            i += 1;
        } else if c == '&' && b.get(i + 1) == Some(&'&') {
            out.push(Tok::And);
            i += 2;
        } else if c == '|' && b.get(i + 1) == Some(&'|') {
            out.push(Tok::Or);
            i += 2;
        } else if c == SINGLE_QUOTE || c == DOUBLE_QUOTE {
            let quote = c;
            i += 1;
            let mut val = String::new();
            loop {
                match b.get(i) {
                    None => return Err(Error::bad("unterminated string in filter")),
                    Some(&ch) if ch == quote => {
                        i += 1;
                        break;
                    }
                    Some(&ch) if ch == BACKSLASH => {
                        let next = b.get(i + 1).copied().unwrap_or(BACKSLASH);
                        val.push(next);
                        i += 2;
                    }
                    Some(&ch) => {
                        val.push(ch);
                        i += 1;
                    }
                }
            }
            out.push(Tok::Str(val));
        } else if c.is_ascii_digit()
            || (c == '-' && b.get(i + 1).is_some_and(|d| d.is_ascii_digit()))
        {
            let start = i;
            i += 1;
            while i < b.len() && (b[i].is_ascii_digit() || b[i] == '.') {
                i += 1;
            }
            let text: String = b[start..i].iter().collect();
            let n = text
                .parse::<f64>()
                .map_err(|_| Error::bad(format!("bad number {text:?} in filter")))?;
            out.push(Tok::Num(n));
        } else if c == '@' && b.get(i + 1) == Some(&'@') {
            out.push(Tok::Op("@@".into()));
            i += 2;
        } else if c == '@' {
            let start = i;
            i += 1;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == '_' || b[i] == '.') {
                i += 1;
            }
            out.push(Tok::Ctx(b[start..i].iter().collect()));
        } else if c.is_ascii_alphabetic() || c == '_' {
            let start = i;
            // A dot joins a relation to a field of what it points at: `pupil.class`.
            while i < b.len()
                && (b[i].is_ascii_alphanumeric()
                    || b[i] == '_'
                    || (b[i] == '.'
                        && b.get(i + 1)
                            .is_some_and(|n| n.is_ascii_alphabetic() || *n == '_')))
            {
                i += 1;
            }
            let word: String = b[start..i].iter().collect();
            out.push(match word.as_str() {
                "true" => Tok::Bool(true),
                "false" => Tok::Bool(false),
                "null" => Tok::Null,
                _ => Tok::Ident(word),
            });
        } else {
            // Longest-match: the longer operators must be tried first.
            let three: String = b[i..(i + 3).min(b.len())].iter().collect();
            let two: String = b[i..(i + 2).min(b.len())].iter().collect();
            if three == "?!=" {
                out.push(Tok::Op(three));
                i += 3;
            } else if ["!=", ">=", "<=", "!~", "^=", "$=", "?=", "?~"].contains(&two.as_str()) {
                out.push(Tok::Op(two));
                i += 2;
            } else if ['=', '>', '<', '~'].contains(&c) {
                out.push(Tok::Op(c.to_string()));
                i += 1;
            } else {
                return Err(Error::bad(format!("unexpected character {c:?} in filter")));
            }
        }
    }
    Ok(out)
}

struct Parser<'a> {
    tokens: Vec<Tok>,
    pos: usize,
    columns: &'a [&'a str],
    context: &'a Context,
    params: Vec<SqlValue>,
    follow: &'a dyn Follow,
    /// The collection a leaf is in: `None` for the one filtered, else where a path ended.
    at: Option<String>,
    /// Each `@@`'s score for the row, the best match among the records it
    /// found, named by what it searched (`title`, `org.name`, `org`).
    scores: Vec<(String, Compiled)>,
}

/// One side of a comparison: a column of the collection, a value already
/// known at compile time, or a set of them.
enum Operand {
    Col(String),
    Val(SqlValue),
    Set(Vec<String>),
    /// `pupil.class`: relations followed to a field of the last one's collection.
    Path(Vec<String>),
}

/// Mirror an operator so `value op column` can be rewritten as
/// `column op' value`.
fn flip(op: &str) -> &str {
    match op {
        ">" => "<",
        ">=" => "<=",
        "<" => ">",
        "<=" => ">=",
        other => other,
    }
}

/// Evaluate a comparison whose operands are both known at compile time.
fn fold(left: &SqlValue, op: &str, right: &SqlValue) -> Result<bool> {
    use SqlValue::*;
    let ord = match (left, right) {
        // NULL operands are resolved by the caller; nothing here is true.
        (Null, _) | (_, Null) => return Ok(false),
        (Text(a), Text(b)) => Some(a.cmp(b)),
        (Integer(a), Integer(b)) => Some(a.cmp(b)),
        (Real(a), Real(b)) => a.partial_cmp(b),
        (Integer(a), Real(b)) => (*a as f64).partial_cmp(b),
        (Real(a), Integer(b)) => a.partial_cmp(&(*b as f64)),
        _ => None,
    };
    let Some(ord) = ord else {
        return Ok(matches!(op, "!=" | "!~"));
    };
    Ok(match op {
        "=" => ord.is_eq(),
        "!=" => !ord.is_eq(),
        ">" => ord.is_gt(),
        ">=" => ord.is_ge(),
        "<" => ord.is_lt(),
        "<=" => ord.is_le(),
        "~" | "!~" => {
            let (SqlValue::Text(a), SqlValue::Text(b)) = (left, right) else {
                return Ok(op == "!~");
            };
            let hit = a.contains(b.as_str());
            if op == "~" { hit } else { !hit }
        }
        other => return Err(Error::bad(format!("unsupported operator {other:?}"))),
    })
}

use crate::acl::{ALWAYS, NEVER};

/// Whether a predicate needed no row at all: yes, no, or it depends.
///
/// Every comparison that needed none already settles to `1 = 1` or `1 = 0`;
/// folding those away is what makes a rule written for a signed-in caller a
/// plain refusal for an anonymous one, rather than a question about rows.
fn settled(sql: &str) -> Option<bool> {
    match sql {
        ALWAYS => Some(true),
        NEVER => Some(false),
        _ => None,
    }
}

fn constant(yes: bool) -> String {
    (if yes { ALWAYS } else { NEVER }).to_string()
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.tokens.get(self.pos)
    }

    fn expr(&mut self) -> Result<String> {
        // Where each side's values start, so that a side folded away takes
        // its values with it: the holes and the values must stay in step.
        let mine = self.params.len();
        let mut left = self.term()?;
        while let Some(tok) = self.peek() {
            let joiner = match tok {
                Tok::And => "AND",
                Tok::Or => "OR",
                _ => break,
            };
            self.pos += 1;
            let theirs = self.params.len();
            let right = self.term()?;
            left = match (settled(&left), joiner, settled(&right)) {
                (Some(a), "AND", Some(b)) => {
                    self.params.truncate(mine);
                    constant(a && b)
                }
                (Some(a), "OR", Some(b)) => {
                    self.params.truncate(mine);
                    constant(a || b)
                }
                // One side settles it: the other is beside the point.
                (Some(false), "AND", _) | (_, "AND", Some(false)) => {
                    self.params.truncate(mine);
                    constant(false)
                }
                (Some(true), "OR", _) | (_, "OR", Some(true)) => {
                    self.params.truncate(mine);
                    constant(true)
                }
                // One side drops out and the other stands alone.
                (Some(true), "AND", _) | (Some(false), "OR", _) => {
                    self.params.drain(mine..theirs);
                    right
                }
                (_, "AND", Some(true)) | (_, "OR", Some(false)) => {
                    self.params.truncate(theirs);
                    left
                }
                _ => format!("({left} {joiner} {right})"),
            };
        }
        Ok(left)
    }

    fn term(&mut self) -> Result<String> {
        match self.peek() {
            Some(Tok::Not) => {
                self.pos += 1;
                if self.peek() != Some(&Tok::LParen) {
                    return Err(Error::bad("expected ( after ! in filter"));
                }
                let inner = self.term()?;
                Ok(match settled(&inner) {
                    Some(yes) => constant(!yes),
                    None => format!("NOT ({inner})"),
                })
            }
            Some(Tok::LParen) => {
                self.pos += 1;
                let inner = self.expr()?;
                if self.peek() != Some(&Tok::RParen) {
                    return Err(Error::bad("expected ) in filter"));
                }
                self.pos += 1;
                Ok(inner)
            }
            _ => self.comparison(),
        }
    }

    /// One side of a comparison: a column, a literal, or a `@request` value.
    fn operand(&mut self) -> Result<Operand> {
        match self.peek().cloned() {
            Some(Tok::Ident(name)) if name.contains('.') => {
                self.pos += 1;
                Ok(Operand::Path(name.split('.').map(str::to_string).collect()))
            }
            Some(Tok::Ident(name)) => {
                self.pos += 1;
                if !self.columns.contains(&name.as_str()) {
                    return Err(Error::bad(format!("unknown field {name:?} in filter")));
                }
                Ok(Operand::Col(name))
            }
            Some(Tok::Ctx(path)) => {
                self.pos += 1;
                Ok(
                    match self.context.get(&path).cloned().or_else(|| moment(&path)) {
                        Some(Ref::Many(items)) => Operand::Set(items),
                        Some(Ref::One(value)) => Operand::Val(value),
                        // Absent resolves to NULL rather than erroring: a rule
                        // written for a logged-in caller is false for an
                        // anonymous one, not broken for them.
                        None => Operand::Val(SqlValue::Null),
                    },
                )
            }
            Some(Tok::Str(v)) => {
                self.pos += 1;
                Ok(Operand::Val(SqlValue::Text(v)))
            }
            Some(Tok::Num(n)) => {
                self.pos += 1;
                Ok(Operand::Val(SqlValue::Real(n)))
            }
            Some(Tok::Bool(b)) => {
                self.pos += 1;
                Ok(Operand::Val(SqlValue::Integer(b as i64)))
            }
            Some(Tok::Null) => {
                self.pos += 1;
                Ok(Operand::Val(SqlValue::Null))
            }
            other => Err(Error::bad(format!(
                "expected a field or a value, found {}",
                said(other.as_ref())
            ))),
        }
    }

    fn comparison(&mut self) -> Result<String> {
        let left = self.operand()?;
        // `field in (…)`, `field not in (…)`.
        let negated_in = matches!(self.peek(), Some(Tok::Ident(w)) if w == "not")
            && matches!(self.tokens.get(self.pos + 1), Some(Tok::Ident(w)) if w == "in");
        if negated_in || matches!(self.peek(), Some(Tok::Ident(w)) if w == "in") {
            self.pos += if negated_in { 2 } else { 1 };
            let values = self.list()?;
            return self.within(left, values, negated_in);
        }
        let op = match self.peek().cloned() {
            Some(Tok::Op(op)) => {
                self.pos += 1;
                op
            }
            other => {
                return Err(Error::bad(format!(
                    "expected an operator such as = or ~, found {}",
                    said(other.as_ref())
                )));
            }
        };
        let right = self.operand()?;

        // A set is answered before the normalisation below, because it has
        // no `column op value` form to be normalised into: membership is not
        // a comparison, and pretending otherwise is how it ends up as LIKE.
        if matches!(left, Operand::Set(_)) || matches!(right, Operand::Set(_)) {
            return self.membership(left, &op, right);
        }

        // A relation path: the comparison made in the collection it ends in.
        match (left, right) {
            (Operand::Path(path), Operand::Val(v)) => self.along(&path, &op, v),
            (Operand::Val(v), Operand::Path(path)) => self.along(&path, flip(&op), v),
            (Operand::Path(_), _) | (_, Operand::Path(_)) => {
                Err(Error::bad("a relation path is compared with a value"))
            }
            (left, right) => self.compare(left, op, right),
        }
    }

    /// `left op right`, neither a path nor a set.
    fn compare(&mut self, left: Operand, op: String, right: Operand) -> Result<String> {
        // Normalise to `column op value`, folding away anything with no column
        // in it at all (which is how `@request.auth.id != null` becomes a
        // constant for an anonymous caller).
        let (column, op, value) = match (left, right) {
            (Operand::Col(c), Operand::Val(v)) => (c, op, v),
            (Operand::Val(v), Operand::Col(c)) => (c, flip(&op).to_string(), v),
            (Operand::Col(a), Operand::Col(b)) => return column_to_column(&a, &op, &b),
            // Handled above; the compiler cannot see that from here.
            (Operand::Set(_), _)
            | (_, Operand::Set(_))
            | (Operand::Path(_), _)
            | (_, Operand::Path(_)) => {
                unreachable!("sets and paths are answered first")
            }
            (Operand::Val(a), Operand::Val(b)) => {
                let truth = if a == SqlValue::Null || b == SqlValue::Null {
                    match op.as_str() {
                        "=" => a == b,
                        "!=" => a != b,
                        _ => false,
                    }
                } else {
                    fold(&a, &op, &b)?
                };
                return Ok(if truth { "1 = 1" } else { "1 = 0" }.to_string());
            }
        };

        if op == "@@" {
            let here = self.follow.text(self.at.as_deref())?;
            if !here.fields.contains(&column) && self.follow.hop(self.at.as_deref(), &column).is_ok() {
                return self.along(&[column, "*".to_string()], &op, value);
            }
        }
        self.leaf(&column, &op, value)
    }

    /// `"column" op ?`, the value bound.
    fn leaf(&mut self, column: &str, op: &str, value: SqlValue) -> Result<String> {
        let op = op.to_string();
        // NULL needs IS / IS NOT; SQLite's `=` never matches it.
        if value == SqlValue::Null {
            return match op.as_str() {
                "=" => Ok(format!("\"{column}\" IS NULL")),
                "!=" => Ok(format!("\"{column}\" IS NOT NULL")),
                _ => Err(Error::bad(format!(
                    "operator {op:?} cannot be used with null"
                ))),
            };
        }

        // An empty text is a value never given too, as in PocketBase: `parent = ""` finds rows with no parent.
        if value == SqlValue::Text(String::new()) && (op == "=" || op == "!=") {
            return Ok(if op == "=" {
                format!("(\"{column}\" = '' OR \"{column}\" IS NULL)")
            } else {
                format!("(\"{column}\" != '' AND \"{column}\" IS NOT NULL)")
            });
        }

        let sql = match op.as_str() {
            // Full-text: the words found in this field (`*`: in any of them) by the collection's index.
            "@@" => {
                let Some((fts, table, query)) = self.text_query(column, value)? else {
                    return Ok("1 = 0".into());
                };
                if self.at.is_none() {
                    if let Some(root) = self.follow.root() {
                        self.scores.push((column.to_string(), Compiled {
                            sql: format!("(SELECT -bm25(\"{fts}\") FROM \"{fts}\" WHERE \"{fts}\" MATCH ? AND \"{fts}\".rowid IN (SELECT t.rowid FROM \"{table}\" t WHERE t.\"id\" = {root}.\"id\") ORDER BY rank LIMIT 1)"),
                            params: vec![SqlValue::Text(query.clone())],
                        }));
                    }
                }
                self.params.push(SqlValue::Text(query));
                format!("\"id\" IN (SELECT t.\"id\" FROM \"{fts}\" JOIN \"{table}\" t ON t.rowid = \"{fts}\".rowid WHERE \"{fts}\" MATCH ?)")
            }
            "=" | "!=" | ">" | ">=" | "<" | "<=" => {
                self.params.push(value);
                format!("\"{column}\" {op} ?")
            }
            "~" | "!~" => {
                let text = match value {
                    SqlValue::Text(s) => s,
                    SqlValue::Real(n) => n.to_string(),
                    SqlValue::Integer(n) => n.to_string(),
                    other => {
                        return Err(Error::bad(format!(
                            "cannot pattern-match against {other:?}"
                        )));
                    }
                };
                self.params.push(SqlValue::Text(format!("%{text}%")));
                let neg = if op == "!~" { "NOT " } else { "" };
                format!("\"{column}\" {neg}LIKE ?")
            }
            // Starts and ends with: the value's own % and _ are only themselves.
            "^=" | "$=" => {
                let text = escaped(&words(value)?);
                self.params.push(SqlValue::Text(if op == "^=" {
                    format!("{text}%")
                } else {
                    format!("%{text}")
                }));
                format!("\"{column}\" LIKE ? ESCAPE '\\'")
            }
            // Any of a list's values (a JSON array; a plain value is a list of one).
            "?=" | "?!=" | "?~" => {
                let each = format!(
                    "json_each(CASE WHEN json_valid(\"{column}\") AND json_type(\"{column}\") = 'array' THEN \"{column}\" ELSE json_array(\"{column}\") END)"
                );
                if op == "?~" {
                    self.params
                        .push(SqlValue::Text(format!("%{}%", escaped(&words(value)?))));
                    format!("EXISTS (SELECT 1 FROM {each} WHERE value LIKE ? ESCAPE '\\')")
                } else {
                    self.params.push(value);
                    let neg = if op == "?!=" { "NOT " } else { "" };
                    format!("{neg}EXISTS (SELECT 1 FROM {each} WHERE value = ?)")
                }
            }
            other => return Err(Error::bad(format!("unsupported operator {other:?}"))),
        };
        Ok(sql)
    }

    /// `("open", "waiting")`: the values of an `in`.
    fn list(&mut self) -> Result<Vec<SqlValue>> {
        if self.peek() != Some(&Tok::LParen) {
            return Err(Error::bad("expected ( after in, in filter"));
        }
        self.pos += 1;
        let mut values = Vec::new();
        loop {
            match self.operand()? {
                Operand::Val(v) => values.push(v),
                _ => return Err(Error::bad("an in list holds values, not fields")),
            }
            match self.peek() {
                Some(Tok::Comma) => self.pos += 1,
                Some(Tok::RParen) => {
                    self.pos += 1;
                    return Ok(values);
                }
                _ => return Err(Error::bad("expected , or ) in an in list")),
            }
        }
    }

    /// `left in (values)`, or `not in`.
    fn within(&mut self, left: Operand, values: Vec<SqlValue>, negated: bool) -> Result<String> {
        match left {
            Operand::Col(column) => {
                if values.is_empty() {
                    return Ok(constant(negated));
                }
                let holes = vec!["?"; values.len()].join(", ");
                self.params.extend(values);
                let not = if negated { "NOT " } else { "" };
                Ok(format!("\"{column}\" {not}IN ({holes})"))
            }
            Operand::Val(v) => Ok(constant(values.contains(&v) != negated)),
            Operand::Path(path) => {
                // Along the relations, then `in` there.
                let (open, close, column, _) = self.hops(&path, None)?;
                let inner = self.within(Operand::Col(column), values, negated)?;
                Ok(format!("{open}{inner}{close}"))
            }
            Operand::Set(_) => Err(Error::bad("in takes a field or a value on its left")),
        }
    }

    /// `pupil.class op value`: `"pupil" IN (SELECT id FROM … WHERE rule AND "class" op ?)`.
    fn along(&mut self, path: &[String], op: &str, value: SqlValue) -> Result<String> {
        // `member.org @@ "acme"`: a path ending at a relation searches all of what it points at.
        if op == "@@" && path.last().is_some_and(|l| l != "*") {
            let mut at: Option<String> = None;
            for field in &path[..path.len() - 1] {
                at = Some(self.follow.hop(at.as_deref(), field)?.target);
            }
            let last = path.last().unwrap();
            let searchable = self.follow.text(at.as_deref())?.fields.contains(last);
            if !searchable && self.follow.hop(at.as_deref(), last).is_ok() {
                let mut longer = path.to_vec();
                longer.push("*".into());
                return self.along(&longer, op, value);
            }
        }
        if op == "@@" {
            if let Some(root) = self.follow.root() {
                self.score_along(path, &root, value.clone())?;
            }
        }
        let (open, close, column, target) = self.hops(path, None)?;
        let outer = self.at.replace(target);
        let inner = self.leaf(&column, op, value);
        self.at = outer;
        Ok(format!("{open}{}{close}", inner?))
    }

    /// The words a `@@` looks for in `column` (`*`: any field) of the
    /// collection the leaf is in: its index, its table, and the MATCH text;
    /// `None` when the caller may read none of its searchable fields.
    fn text_query(&mut self, column: &str, value: SqlValue) -> Result<Option<(String, String, String)>> {
        let index = self.follow.text(self.at.as_deref())?;
        if column != "*" && !index.fields.iter().any(|f| f == column) {
            return Err(Error::bad(format!("{column:?} is not searchable; @@ needs a searchable field")));
        }
        let words = match_query(&words(value)?).ok_or_else(|| Error::bad("@@ needs words to find"))?;
        // Only fields this caller may read, so a hidden one cannot be searched for what it holds.
        let fields = if column == "*" { index.fields.join(" ") } else { column.to_string() };
        if fields.is_empty() {
            return Ok(None);
        }
        Ok(Some((index.fts, index.table, format!("{{{fields}}} : ({words})"))))
    }

    /// A path's `@@` as a score: the best match among the related records
    /// the row reaches along it, through the same rules as the filter.
    fn score_along(&mut self, path: &[String], root: &str, value: SqlValue) -> Result<()> {
        let outer_params = std::mem::take(&mut self.params);
        let hopped = self.hops(path, Some(root));
        let hop_params = std::mem::replace(&mut self.params, outer_params);
        let (open, close, column, target) = hopped?;
        let outer = self.at.replace(target);
        let found = self.text_query(&column, value);
        self.at = outer;
        let Some((fts, table, query)) = found? else { return Ok(()) };
        let mut params = vec![SqlValue::Text(query)];
        params.extend(hop_params);
        let named = path.iter().filter(|p| *p != "*").cloned().collect::<Vec<_>>().join(".");
        self.scores.push((named, Compiled {
            sql: format!(
                "(SELECT -bm25(\"{fts}\") FROM \"{fts}\" WHERE \"{fts}\" MATCH ? AND \"{fts}\".rowid IN (SELECT t.rowid FROM \"{table}\" t WHERE EXISTS (SELECT 1 WHERE {open}\"id\" = t.\"id\"{close})) ORDER BY rank LIMIT 1)"
            ),
            params,
        }));
        Ok(())
    }

    /// The subqueries a path opens, each through its collection's rule
    /// (whose values are bound here, in order); what closes them; and the
    /// field the path ends at.
    fn hops(&mut self, path: &[String], outer: Option<&str>) -> Result<(String, String, String, String)> {
        let (fields, last) = path.split_at(path.len() - 1);
        if fields.len() > 4 {
            return Err(Error::bad(
                "a relation path goes at most four relations deep",
            ));
        }
        let first = &fields[0];
        if !self.columns.contains(&first.as_str()) && !first.contains("_via_") {
            return Err(Error::bad(format!("unknown field {first:?} in filter")));
        }
        let (mut open, mut close) = (String::new(), String::new());
        let mut from: Option<String> = None;
        for field in fields {
            let hop = self.follow.hop(from.as_deref(), field)?;
            let rule = match hop.rule {
                Some(rule) => {
                    self.params.extend(rule.params);
                    format!("({}) AND ", rule.sql)
                }
                None => String::new(),
            };
            // Forward, the row's field is one of theirs; the other way, the row is one their field names.
            let (here, there) = match &hop.via {
                Some(via) => ("id", via.as_str()),
                None => (field.as_str(), "id"),
            };
            // The first step names the row's own field; in a score, qualified
            // by the outer table, as a nearer one may share its name.
            let here = match (outer, from.is_none()) {
                (Some(table), true) => format!("{table}.\"{here}\""),
                _ => format!("\"{here}\""),
            };
            open.push_str(&format!(
                "{here} IN (SELECT \"{there}\" FROM {} WHERE {rule}(",
                hop.source
            ));
            close.push_str("))");
            from = Some(hop.target.clone());
            if field == fields.last().unwrap() && last[0] != "*" && !hop.columns.iter().any(|c| c == &last[0]) {
                return Err(Error::bad(format!(
                    "unknown field {:?} of {}",
                    last[0], hop.target
                )));
            }
        }
        Ok((open, close, last[0].clone(), from.unwrap_or_default()))
    }

    /// `@request.auth.roles ~ "teacher"` and its mirror image.
    ///
    /// Only `~` and `!~` are accepted. `=` against a set has no honest
    /// meaning — is a set of two roles "equal to" one of them? — and a rule
    /// that reads as though it might is worse than one that refuses.
    fn membership(&mut self, left: Operand, op: &str, right: Operand) -> Result<String> {
        if !matches!(op, "~" | "!~") {
            return Err(Error::bad(format!(
                "operator {op:?} cannot be used with a set; use ~ to test membership"
            )));
        }
        let negated = op == "!~";
        let truth = |yes: bool| Ok((if yes { "1 = 1" } else { "1 = 0" }).to_string());
        match (left, right) {
            // Both sides known: the answer is known too.
            (Operand::Set(items), Operand::Val(value))
            | (Operand::Val(value), Operand::Set(items)) => {
                let SqlValue::Text(needle) = value else {
                    // Nothing that is not a word can be one of a set of
                    // words, which makes "is it in there" a plain no.
                    return truth(negated);
                };
                truth(items.contains(&needle) != negated)
            }
            // `@request.auth.roles ~ role` — the row's own column has to be
            // one of the caller's. An empty set matches nothing, which is
            // exactly what a person with no roles should match.
            (Operand::Set(items), Operand::Col(column))
            | (Operand::Col(column), Operand::Set(items)) => {
                if items.is_empty() {
                    return truth(negated);
                }
                let holes = vec!["?"; items.len()].join(", ");
                for item in items {
                    self.params.push(SqlValue::Text(item));
                }
                let negation = if negated { "NOT " } else { "" };
                Ok(format!("\"{column}\" {negation}IN ({holes})"))
            }
            (Operand::Set(a), Operand::Set(b)) => {
                // Two sets: do they overlap?
                truth(a.iter().any(|item| b.contains(item)) != negated)
            }
            _ => unreachable!("membership is only reached when a side is a set"),
        }
    }
}

/// A filter whose rows are those of one field's values — `feed = "a" || feed = "b"` or `feed in ("a", "b")`,
/// alone or with more ANDed to it — as the field and one filter per value (`feed = "a" && (…the rest)`). How a
/// list reads each value's newest rows from an index and merges them, rather than sorting every match.
pub fn split_by_values(input: &str) -> Option<(String, Vec<String>)> {
    let tokens = lex(input).ok()?;
    let conjuncts = split_top(unwrap(&tokens), &Tok::And);
    for (at, part) in conjuncts.iter().enumerate() {
        let Some((field, values)) = any_of(unwrap(part)) else { continue };
        let rest: Vec<String> = conjuncts.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, c)| format!("({})", render(c))).collect();
        let filters = values
            .iter()
            .map(|v| {
                let one = format!("{field} = {}", render(std::slice::from_ref(v)));
                if rest.is_empty() { one } else { format!("{one} && {}", rest.join(" && ")) }
            })
            .collect();
        return Some((field, filters));
    }
    None
}

/// `( … )` around the whole of it, taken off.
fn unwrap(mut t: &[Tok]) -> &[Tok] {
    while t.first() == Some(&Tok::LParen) && t.last() == Some(&Tok::RParen) {
        let mut depth = 0;
        let whole = t.iter().enumerate().all(|(i, k)| {
            match k {
                Tok::LParen => depth += 1,
                Tok::RParen => depth -= 1,
                _ => {}
            }
            depth > 0 || i == t.len() - 1
        });
        if !whole {
            break;
        }
        t = &t[1..t.len() - 1];
    }
    t
}

/// The parts between `sep` outside any brackets.
fn split_top<'t>(t: &'t [Tok], sep: &Tok) -> Vec<&'t [Tok]> {
    let (mut out, mut depth, mut from) = (Vec::new(), 0, 0);
    for (i, k) in t.iter().enumerate() {
        match k {
            Tok::LParen => depth += 1,
            Tok::RParen => depth -= 1,
            k if depth == 0 && k == sep => {
                out.push(&t[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(&t[from..]);
    out
}

/// `f = a || f = b …` (two or more) or `f in (a, b …)`: the field and its values, plain values only.
fn any_of(t: &[Tok]) -> Option<(String, Vec<Tok>)> {
    let plain = |k: &Tok| matches!(k, Tok::Str(_) | Tok::Num(_) | Tok::Bool(_));
    if let [Tok::Ident(f), Tok::Ident(w), Tok::LParen, list @ .., Tok::RParen] = t
        && w == "in"
    {
        let values: Vec<Tok> = list.iter().filter(|k| **k != Tok::Comma).cloned().collect();
        let sound = list.iter().enumerate().all(|(i, k)| if i % 2 == 1 { *k == Tok::Comma } else { plain(k) });
        return (sound && values.len() >= 2 && !f.contains('.')).then(|| (f.clone(), values));
    }
    let terms = split_top(t, &Tok::Or);
    if terms.len() < 2 {
        return None;
    }
    let mut field: Option<&String> = None;
    let mut values = Vec::new();
    for term in terms {
        let [Tok::Ident(f), Tok::Op(op), v] = unwrap(term) else { return None };
        if op != "=" || !plain(v) || f.contains('.') || field.is_some_and(|g| g != f) {
            return None;
        }
        field = Some(f);
        values.push(v.clone());
    }
    field.map(|f| (f.clone(), values))
}

/// Tokens as a filter again.
fn render(t: &[Tok]) -> String {
    t.iter()
        .map(|k| match k {
            Tok::Ident(n) => n.clone(),
            Tok::Str(v) => format!("\"{}\"", v.replace('\\', "\\\\").replace('"', "\\\"")),
            Tok::Num(n) => n.to_string(),
            Tok::Bool(b) => b.to_string(),
            Tok::Null => "null".into(),
            Tok::Op(o) => o.clone(),
            Tok::Ctx(c) => c.clone(),
            Tok::And => "&&".into(),
            Tok::Or => "||".into(),
            Tok::LParen => "(".into(),
            Tok::RParen => ")".into(),
            Tok::Comma => ",".into(),
            Tok::Not => "!".into(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A token as the person wrote it, for an error they read.
fn said(tok: Option<&Tok>) -> String {
    match tok {
        None => "the end of the filter".into(),
        Some(Tok::Ident(n)) => format!("{n:?}"),
        Some(Tok::Str(v)) => format!("the words {v:?}"),
        Some(Tok::Num(n)) => format!("the number {n}"),
        Some(Tok::Bool(b)) => b.to_string(),
        Some(Tok::Null) => "null".into(),
        Some(Tok::Op(o)) => format!("{o:?}"),
        Some(Tok::Ctx(c)) => c.clone(),
        Some(Tok::And) => "&&".into(),
        Some(Tok::Or) => "||".into(),
        Some(Tok::LParen) => "(".into(),
        Some(Tok::RParen) => ")".into(),
        Some(Tok::Comma) => ",".into(),
        Some(Tok::Not) => "!".into(),
    }
}

/// A value as words, for a pattern.
fn words(value: SqlValue) -> Result<String> {
    match value {
        SqlValue::Text(s) => Ok(s),
        SqlValue::Real(n) => Ok(n.to_string()),
        SqlValue::Integer(n) => Ok(n.to_string()),
        other => Err(Error::bad(format!(
            "cannot pattern-match against {other:?}"
        ))),
    }
}

/// `%`, `_` and `\` as themselves in a LIKE pattern (`ESCAPE '\'`).
fn escaped(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

/// `author = editor` — both sides are columns of the same row.
fn column_to_column(a: &str, op: &str, b: &str) -> Result<String> {
    Ok(match op {
        "=" | "!=" | ">" | ">=" | "<" | "<=" => format!("\"{a}\" {op} \"{b}\""),
        "~" => format!("\"{a}\" LIKE '%' || \"{b}\" || '%'"),
        "!~" => format!("\"{a}\" NOT LIKE '%' || \"{b}\" || '%'"),
        other => return Err(Error::bad(format!("unsupported operator {other:?}"))),
    })
}

/// Words typed into a search box as an FTS5 query that cannot be anything
/// else: each word quoted, and matched as a prefix.
pub fn match_query(words: &str) -> Option<String> {
    let terms: Vec<String> = words
        .split_whitespace()
        .map(|w| {
            w.chars()
                .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
                .collect::<String>()
        })
        .filter(|w| !w.is_empty())
        .take(8)
        .map(|w| format!("\"{w}\"*"))
        .collect();
    (!terms.is_empty()).then(|| terms.join(" "))
}

#[cfg(test)]
mod tests {
    use super::match_query;

    #[test]
    fn a_search_cannot_be_anything_but_words() {
        assert_eq!(
            match_query("teach  école"),
            Some(r#""teach"* "école"*"#.into())
        );
        assert_eq!(
            match_query(r#"x" OR NEAR("#),
            Some(r#""x"* "OR"* "NEAR"*"#.into())
        );
        assert_eq!(match_query("  "), None);
    }

    use super::{Context, Ref, compile_with, references};

    #[test]
    fn a_filter_of_one_fields_values_splits_into_one_per_value() {
        use super::split_by_values;
        let split = |f: &str| split_by_values(f);
        assert_eq!(
            split(r#"(feed = "a" || feed = "b")"#),
            Some(("feed".into(), vec![r#"feed = "a""#.into(), r#"feed = "b""#.into()]))
        );
        assert_eq!(
            split(r#"pinned = false && feed in ("a", "b \"x\"")"#),
            Some(("feed".into(), vec![r#"feed = "a" && (pinned = false)"#.into(), r#"feed = "b \"x\"" && (pinned = false)"#.into()]))
        );
        // Not one field's plain values: left as it is.
        assert_eq!(split(r#"feed = "a""#), None);
        assert_eq!(split(r#"feed = "a" || author = "b""#), None);
        assert_eq!(split(r#"feed = "a" || feed != "b""#), None);
        assert_eq!(split(r#"feed = @request.auth.id || feed = "b""#), None);
        assert_eq!(split(r#"(feed = "a" || feed = "b") || x = 1"#), None);
    }

    fn holding(roles: &[&str]) -> Context {
        Context::from([(
            "@request.auth.roles".to_string(),
            Ref::Many(roles.iter().map(|r| r.to_string()).collect()),
        )])
    }

    /// An anonymous caller: every `@request.auth.…` is NULL, so a rule
    /// written for somebody signed in settles to no, and the surface says
    /// deny rather than "it depends on the row".
    #[test]
    fn empty_text_is_also_a_value_never_given() {
        let empty = Context::new();
        let sql = |f: &str| compile_with(f, &["id", "parent"], &empty).map(|c| c.sql).unwrap_or_else(|e| e.to_string());
        assert_eq!(sql(r#"parent = """#), r#"("parent" = '' OR "parent" IS NULL)"#);
        assert_eq!(sql(r#"parent != """#), r#"("parent" != '' AND "parent" IS NOT NULL)"#);
    }

    #[test]
    fn a_rule_for_a_signed_in_caller_settles_for_an_anonymous_one() {
        let empty = Context::new();
        let sql = |rule: &str| {
            compile_with(rule, &["id", "org"], &empty)
                .map(|c| c.sql)
                .unwrap_or_else(|e| e.to_string())
        };
        assert_eq!(sql("@request.auth.staff = true"), "1 = 0");
        assert_eq!(sql(r#"@request.auth.roles ~ "admin""#), "1 = 0");
        assert_eq!(
            sql(
                r#"@request.auth.superuser = true || (@request.auth.id != null && @request.auth.staff = true && @request.auth.roles ~ "admin")"#
            ),
            "1 = 0"
        );
    }

    /// The whole reason a set stays a set rather than becoming a string.
    #[test]
    fn a_role_is_matched_whole_or_not_at_all() {
        let one = |expr: &str, roles: &[&str]| {
            compile_with(expr, &["owner"], &holding(roles)).unwrap().sql
        };
        assert_eq!(one(r#"@request.auth.roles ~ "admin""#, &["admin"]), "1 = 1");
        assert_eq!(
            one(r#"@request.auth.roles ~ "admin""#, &["teacher"]),
            "1 = 0"
        );
        // The failure a comma-separated string would have: a longer role
        // that merely contains the shorter one does not grant it.
        assert_eq!(
            one(r#"@request.auth.roles ~ "admin""#, &["superadmin"]),
            "1 = 0"
        );
        // Nor does a prefix of one.
        assert_eq!(one(r#"@request.auth.roles ~ "adm""#, &["admin"]), "1 = 0");
        assert_eq!(
            one(r#"@request.auth.roles !~ "admin""#, &["teacher"]),
            "1 = 1"
        );
        // Somebody with no roles has none of them.
        assert_eq!(one(r#"@request.auth.roles ~ "admin""#, &[]), "1 = 0");
    }

    /// A set against a column is the row's value having to be one of mine.
    #[test]
    fn a_set_against_a_column_becomes_in() {
        let compiled = compile_with(
            "owner ~ @request.auth.roles",
            &["owner"],
            &holding(&["a", "b"]),
        )
        .unwrap();
        assert_eq!(compiled.sql, "\"owner\" IN (?, ?)");
        assert_eq!(compiled.params.len(), 2);
        // Nobody's column is in an empty set.
        let none = compile_with("owner ~ @request.auth.roles", &["owner"], &holding(&[])).unwrap();
        assert_eq!(none.sql, "1 = 0");
    }

    /// `=` against a set has no honest meaning, so it is refused rather than
    /// quietly given one.
    #[test]
    fn equality_against_a_set_is_refused() {
        let err = compile_with(
            r#"@request.auth.roles = "admin""#,
            &[],
            &holding(&["admin"]),
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("use ~"), "{err}");
    }

    /// An anonymous caller has no roles at all, and a rule about roles is
    /// simply false for them rather than an error.
    #[test]
    fn an_absent_reference_is_still_null() {
        let compiled =
            compile_with(r#"@request.auth.roles ~ "admin""#, &[], &Context::new()).unwrap();
        assert_eq!(compiled.sql, "1 = 0");
    }

    #[test]
    fn a_rule_says_what_it_needs() {
        assert_eq!(references("@request.auth.id != null"), ["@request.auth.id"]);
        assert_eq!(
            references("@request.auth.staff = true && owner = @request.auth.id"),
            ["@request.auth.staff", "@request.auth.id"]
        );
        // A name is not repeated, because it is asked for once.
        assert_eq!(
            references("@request.auth.id = a || @request.auth.id = b").len(),
            1
        );
        // A trailing dot belongs to the sentence, not to the name.
        assert_eq!(references("x = @request.auth.org."), ["@request.auth.org"]);
        assert!(references(r#"name = "anne""#).is_empty());
    }

    use super::{Compiled, Follow, Hop, compile_following};
    use rusqlite::types::Value as SqlValue;

    #[test]
    fn in_lists_negation_and_patterns() {
        let cols = ["status", "title", "tags"];
        let none = Context::new();
        let c = compile_with(r#"status in ("open", "waiting")"#, &cols, &none).unwrap();
        assert_eq!(c.sql, r#""status" IN (?, ?)"#);
        assert_eq!(
            c.params,
            [
                SqlValue::Text("open".into()),
                SqlValue::Text("waiting".into())
            ]
        );
        let c = compile_with(r#"status not in ("done")"#, &cols, &none).unwrap();
        assert_eq!(c.sql, r#""status" NOT IN (?)"#);
        let c = compile_with(r#"!(status = "open" || title ~ "x")"#, &cols, &none).unwrap();
        assert!(c.sql.starts_with("NOT ("), "{}", c.sql);
        // A group already settled settles the other way.
        assert_eq!(compile_with("!(1 = 1)", &cols, &none).unwrap().sql, "1 = 0");
        let c = compile_with(r#"title ^= "Re: 50%""#, &cols, &none).unwrap();
        assert!(c.sql.contains("LIKE ? ESCAPE"), "{}", c.sql);
        assert_eq!(c.params, [SqlValue::Text(r"Re: 50\%%".into())]);
        let c = compile_with(r#"title $= ".pdf""#, &cols, &none).unwrap();
        assert_eq!(c.params, [SqlValue::Text("%.pdf".into())]);
        let c = compile_with(r#"tags ?= "urgent""#, &cols, &none).unwrap();
        assert!(
            c.sql.starts_with("EXISTS (SELECT 1 FROM json_each("),
            "{}",
            c.sql
        );
        assert!(
            compile_with(r#"tags ?!= "urgent""#, &cols, &none)
                .unwrap()
                .sql
                .starts_with("NOT EXISTS")
        );
    }

    /// pupils → classes, classes readable only in the caller's org.
    struct School;
    impl Follow for School {
        fn hop(&self, from: Option<&str>, field: &str) -> crate::error::Result<Hop> {
            match (from, field) {
                (None, "pupil") => Ok(Hop {
                    target: "pupils".into(),
                    source: r#""pupils""#.into(),
                    columns: vec!["name".into(), "class".into()],
                    rule: None,
                    via: None,
                }),
                (None, "marks_via_pupil") => Ok(Hop {
                    target: "marks".into(),
                    source: r#""marks""#.into(),
                    columns: vec!["value".into(), "pupil".into()],
                    rule: None,
                    via: Some("pupil".into()),
                }),
                (Some("pupils"), "class") => Ok(Hop {
                    target: "classes".into(),
                    source: r#""classes""#.into(),
                    columns: vec!["name".into()],
                    rule: Some(Compiled {
                        sql: r#""org" = ?"#.into(),
                        params: vec![SqlValue::Text("o1".into())],
                    }),
                    via: None,
                }),
                _ => Err(crate::error::Error::bad("not a relation")),
            }
        }
    }

    #[test]
    fn a_relation_path_is_a_subquery_through_each_rule() {
        let cols = ["pupil", "value"];
        let none = Context::new();
        let c = compile_following(
            r#"value > 5 && pupil.class.name = "4A""#,
            &cols,
            &none,
            &School,
        )
        .unwrap();
        assert_eq!(
            c.sql,
            r#"("value" > ? AND "pupil" IN (SELECT "id" FROM "pupils" WHERE ("class" IN (SELECT "id" FROM "classes" WHERE ("org" = ?) AND ("name" = ?)))))"#
        );
        assert_eq!(
            c.params,
            [
                SqlValue::Real(5.0),
                SqlValue::Text("o1".into()),
                SqlValue::Text("4A".into())
            ]
        );
        let c =
            compile_following(r#"pupil.name in ("Lisa", "Bart")"#, &cols, &none, &School).unwrap();
        assert!(c.sql.contains(r#""name" IN (?, ?)"#), "{}", c.sql);
        // Unknown steps and fields are refused; with no way to follow, so is any path.
        assert!(compile_following("pupil.nope = 1", &cols, &none, &School).is_err());
        assert!(compile_following("value.x = 1", &cols, &none, &School).is_err());
        assert!(compile_with(r#"pupil.name = "x""#, &cols, &none).is_err());
    }

    /// `marks_via_pupil.value > 8`: the pupils some mark of theirs is over 8.
    #[test]
    fn a_relation_the_other_way_is_the_records_pointing_back() {
        let c = compile_following("marks_via_pupil.value > 8", &["id", "name"], &Context::new(), &School).unwrap();
        assert_eq!(c.sql, r#""id" IN (SELECT "pupil" FROM "marks" WHERE ("value" > ?))"#);
    }
}
