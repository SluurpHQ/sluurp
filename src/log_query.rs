//! The Logs screen's one search box: a small query language, compiled to SQL.
//!
//! Kibana's KQL is what people who read logs already type, so this is that,
//! small:
//!
//! ```text
//! status:5xx and path:/api/*
//! method:POST or took>500
//! not who:_superusers* and (status:4xx or status:5xx)
//! /api/collections                (a bare word: anywhere in the line)
//! timeout 127.0.0.1               (both, anywhere)
//! ```
//!
//! - `field:value` matches: a status by class (`2xx`, `2*`) or exactly; a
//!   method exactly; a path, who or address by containing it — or, with a
//!   `*` in the value, by that pattern from start to end.
//! - `time` takes a date, a date and time, or `now`, `now-15m`, `now-2h`,
//!   `now-7d`, `now-1w`: `time>=2026-09-20 and time<now-1h`.
//! - `=`, `!=`, `>`, `>=`, `<`, `<=` compare; `~` is `:` for those who reach
//!   for it; `&&`, `||` and `!` are `and`, `or` and `not`.
//! - Words side by side are all required; parentheses group; a value with
//!   spaces goes in quotes.
//!
//! Every value is bound, never pasted: the text is somebody's typing.

use crate::error::{Error, Result};
use rusqlite::types::Value;

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Word(String),
    Quoted(String),
    Op(&'static str),
    And,
    Or,
    Not,
    Open,
    Close,
}

fn tokens(text: &str) -> Result<Vec<Token>> {
    let mut out = Vec::new();
    let chars: Vec<char> = text.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if c.is_whitespace() {
            i += 1;
            continue;
        }
        let two: String = chars[i..(i + 2).min(chars.len())].iter().collect();
        match two.as_str() {
            "&&" => {
                out.push(Token::And);
                i += 2;
                continue;
            }
            "||" => {
                out.push(Token::Or);
                i += 2;
                continue;
            }
            ">=" | "<=" | "!=" | "==" => {
                out.push(Token::Op(match two.as_str() {
                    ">=" => ">=",
                    "<=" => "<=",
                    "!=" => "!=",
                    _ => "=",
                }));
                i += 2;
                continue;
            }
            _ => {}
        }
        match c {
            '(' => out.push(Token::Open),
            ')' => out.push(Token::Close),
            '!' => out.push(Token::Not),
            ':' | '~' => out.push(Token::Op(":")),
            '=' => out.push(Token::Op("=")),
            '>' => out.push(Token::Op(">")),
            '<' => out.push(Token::Op("<")),
            '"' | '\'' => {
                let end = chars[i + 1..]
                    .iter()
                    .position(|&d| d == c)
                    .ok_or_else(|| Error::bad("a quote is not closed"))?;
                out.push(Token::Quoted(chars[i + 1..i + 1 + end].iter().collect()));
                i += end + 2;
                continue;
            }
            _ => {
                let start = i;
                while i < chars.len()
                    && !chars[i].is_whitespace()
                    && !"()!:~=<>\"'".contains(chars[i])
                {
                    if chars[i] == '&' || chars[i] == '|' {
                        break;
                    }
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect();
                out.push(match word.to_ascii_lowercase().as_str() {
                    "and" => Token::And,
                    "or" => Token::Or,
                    "not" => Token::Not,
                    _ => Token::Word(word),
                });
                continue;
            }
        }
        i += 1;
    }
    Ok(out)
}

/// The fields, as the query names them and as the table holds them.
fn column(field: &str) -> Option<&'static str> {
    Some(match field.to_ascii_lowercase().as_str() {
        "status" | "code" => "status",
        "method" | "verb" => "method",
        "path" | "url" => "path",
        "who" | "user" => "who",
        "ip" | "from" => "ip",
        "took" | "ms" | "duration" => "ms",
        "time" | "@timestamp" | "at" | "date" => "time",
        _ => return None,
    })
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
    values: Vec<Value>,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }
    fn next(&mut self) -> Option<Token> {
        let t = self.tokens.get(self.at).cloned();
        self.at += 1;
        t
    }

    fn or(&mut self) -> Result<String> {
        let mut parts = vec![self.and()?];
        while self.peek() == Some(&Token::Or) {
            self.at += 1;
            parts.push(self.and()?);
        }
        Ok(if parts.len() == 1 {
            parts.remove(0)
        } else {
            format!("({})", parts.join(" OR "))
        })
    }

    fn and(&mut self) -> Result<String> {
        let mut parts = vec![self.unary()?];
        loop {
            match self.peek() {
                Some(Token::And) => self.at += 1,
                // Side by side is and, as in every search box.
                Some(Token::Word(_) | Token::Quoted(_) | Token::Not | Token::Open) => {}
                _ => break,
            }
            parts.push(self.unary()?);
        }
        Ok(if parts.len() == 1 {
            parts.remove(0)
        } else {
            format!("({})", parts.join(" AND "))
        })
    }

    fn unary(&mut self) -> Result<String> {
        match self.next() {
            Some(Token::Not) => Ok(format!("NOT {}", self.unary()?)),
            Some(Token::Open) => {
                let inner = self.or()?;
                if self.next() != Some(Token::Close) {
                    return Err(Error::bad("a bracket is not closed"));
                }
                Ok(inner)
            }
            Some(Token::Word(word)) => {
                if let Some(Token::Op(op)) = self.peek().cloned() {
                    self.at += 1;
                    let value = match self.next() {
                        Some(Token::Word(v) | Token::Quoted(v)) => v,
                        _ => return Err(Error::bad(format!("{word}{op} needs a value"))),
                    };
                    let col = column(&word).ok_or_else(|| {
                        Error::bad(format!(
                            "no field {word:?}: status, method, path, who, ip, took"
                        ))
                    })?;
                    self.compare(col, op, &value)
                } else {
                    Ok(self.anywhere(&word))
                }
            }
            Some(Token::Quoted(text)) => Ok(self.anywhere(&text)),
            _ => Err(Error::bad("the search ends where it expected more")),
        }
    }

    fn bind(&mut self, value: impl Into<Value>) -> &'static str {
        self.values.push(value.into());
        "?"
    }

    fn contains(&mut self, col: &str, text: &str) -> String {
        format!(
            "instr(lower({col}), lower({})) > 0",
            self.bind(text.to_string())
        )
    }

    /// A word on its own: anywhere in the entry, as a line of a log is
    /// searched — its method, path, status, who and address.
    fn anywhere(&mut self, text: &str) -> String {
        let line = "(method || ' ' || path || ' ' || status || ' ' || coalesce(who, '') || ' ' || coalesce(ip, ''))";
        if text.contains('*') {
            let inner = text.trim_matches('*');
            return self.contains_expr(line, inner);
        }
        self.contains_expr(line, text)
    }

    fn contains_expr(&mut self, expr: &str, text: &str) -> String {
        format!(
            "instr(lower({expr}), lower({})) > 0",
            self.bind(text.to_string())
        )
    }

    fn pattern(&mut self, col: &str, text: &str) -> String {
        // `*` is any run; LIKE's own wildcards in the typing are literal.
        let like: String = text
            .chars()
            .flat_map(|c| match c {
                '*' => vec!['%'],
                '%' | '_' | '\\' => vec!['\\', c],
                c => vec![c],
            })
            .collect();
        format!("{col} LIKE {} ESCAPE '\\'", self.bind(like))
    }

    fn compare(&mut self, col: &str, op: &str, value: &str) -> Result<String> {
        if col == "time" {
            let at = when(value)?;
            // `time:2026-09-20` is that whole day (or hour, or minute): the
            // stored times start with what was typed.
            if op == ":" || op == "=" {
                return Ok(format!("time LIKE {}", self.bind(format!("{at}%"))));
            }
            let op = if op == "!=" { "!=" } else { op };
            return Ok(format!("time {op} {}", self.bind(at)));
        }
        let numeric = col == "status" || col == "ms";
        if op == ":" {
            if col == "status" {
                // 2xx, 2XX, 2*, 20*: a class of codes; otherwise the code.
                let digits: String = value.chars().take_while(|c| c.is_ascii_digit()).collect();
                let rest = &value[digits.len()..];
                if !digits.is_empty()
                    && digits.len() < 3
                    && !rest.is_empty()
                    && rest.chars().all(|c| matches!(c, 'x' | 'X' | '*'))
                {
                    let scale = 10_i64.pow(3 - digits.len() as u32);
                    let floor = digits.parse::<i64>().unwrap_or(0) * scale;
                    return Ok(format!(
                        "(status >= {} AND status < {})",
                        self.bind(floor),
                        self.bind(floor + scale)
                    ));
                }
            }
            if value.contains('*') {
                return Ok(self.pattern(col, value));
            }
            if numeric || col == "method" {
                return self.compare(col, "=", value);
            }
            return Ok(self.contains(col, value));
        }
        if numeric {
            let n: i64 = value
                .parse()
                .map_err(|_| Error::bad(format!("{value:?} is not a number")))?;
            return Ok(format!("{col} {op} {}", self.bind(n)));
        }
        let text = if col == "method" {
            value.to_ascii_uppercase()
        } else {
            value.to_string()
        };
        match op {
            "=" => Ok(format!("{col} = {}", self.bind(text))),
            "!=" => Ok(format!("{col} != {}", self.bind(text))),
            _ => Ok(format!("{col} {op} {}", self.bind(text))),
        }
    }
}

/// A moment as the stored times are written (RFC 3339, UTC), from a date,
/// a date and time, or `now` less some minutes, hours, days or weeks.
fn when(value: &str) -> Result<String> {
    let v = value.trim().to_ascii_lowercase();
    if let Some(rest) = v.strip_prefix("now") {
        let back = if rest.is_empty() {
            0
        } else {
            let rest = rest
                .strip_prefix('-')
                .ok_or_else(|| Error::bad(format!("{value:?}: now-15m, now-2h, now-7d")))?;
            let (n, unit) = rest.split_at(
                rest.find(|c: char| !c.is_ascii_digit())
                    .unwrap_or(rest.len()),
            );
            let n: u64 = n
                .parse()
                .map_err(|_| Error::bad(format!("{value:?}: now-15m, now-2h, now-7d")))?;
            n * match unit {
                "s" => 1,
                "m" => 60,
                "h" => 3600,
                "d" => 86_400,
                "w" => 7 * 86_400,
                _ => {
                    return Err(Error::bad(format!(
                        "{value:?}: s, m, h, d or w after the number"
                    )));
                }
            }
        };
        return Ok(crate::sys::rfc3339(
            std::time::SystemTime::now() - std::time::Duration::from_secs(back),
        ));
    }
    // A date, or a date and time: kept as typed, which sorts with the
    // stored ones as long as it starts the same way.
    let ok = v.len() >= 4 && v.as_bytes()[..4].iter().all(u8::is_ascii_digit);
    if !ok {
        return Err(Error::bad(format!(
            "{value:?} is not a time: 2026-09-20, 2026-09-20T14:00, now-2h"
        )));
    }
    Ok(value.trim().to_ascii_uppercase())
}

/// The query as a SQL condition and the values it binds, in order.
pub fn compile(text: &str) -> Result<(String, Vec<Value>)> {
    let tokens = tokens(text)?;
    if tokens.is_empty() {
        return Ok(("1 = 1".into(), vec![]));
    }
    let mut parser = Parser {
        tokens,
        at: 0,
        values: vec![],
    };
    let sql = parser.or()?;
    if parser.at < parser.tokens.len() {
        return Err(Error::bad(
            "something after the end of the search: a bracket too many?",
        ));
    }
    Ok((sql, parser.values))
}

#[cfg(test)]
mod tests {
    use super::compile;

    fn sql(text: &str) -> String {
        compile(text).unwrap().0
    }

    #[test]
    fn fields_classes_patterns_and_words() {
        assert_eq!(sql("status:5xx"), "(status >= ? AND status < ?)");
        assert_eq!(
            sql("status ~ 2xx && method = get"),
            "((status >= ? AND status < ?) AND method = ?)"
        );
        assert_eq!(sql("path:/api/*"), "path LIKE ? ESCAPE '\\'");
        assert_eq!(
            sql("took>500 or not who:admin"),
            "(ms > ? OR NOT instr(lower(who), lower(?)) > 0)"
        );
        assert!(sql("/api/logs").contains("coalesce(who, '')"));
        assert_eq!(
            sql("method:POST (status:4xx or status:5xx)"),
            "(method = ? AND ((status >= ? AND status < ?) OR (status >= ? AND status < ?)))"
        );
        let (_, values) = compile("status:2xx method:get path:\"a b\"").unwrap();
        assert_eq!(values.len(), 4);
    }

    #[test]
    fn mistakes_say_what_is_wrong() {
        assert!(
            compile("colour:red")
                .unwrap_err()
                .to_string()
                .contains("no field")
        );
        assert!(compile("(status:5xx").is_err());
        assert!(compile("took>soon").is_err());
        assert!(compile("status:").is_err());
        assert!(compile("time>yesterday").is_err());
    }

    #[test]
    fn times_are_dates_or_now_less_a_while() {
        assert_eq!(
            sql("time>=2026-09-20 and time<now-1h"),
            "(time >= ? AND time < ?)"
        );
        assert_eq!(sql("time:2026-09-20"), "time LIKE ?");
        let (_, v) = compile("time>now-7d").unwrap();
        assert!(matches!(&v[0], rusqlite::types::Value::Text(t) if t.len() >= 20));
    }
}
