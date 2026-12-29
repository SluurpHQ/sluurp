//! Conformance with Tailwind's own tests: every candidate of
//! data/tailwind-conformance.json (from scripts/tailwind-conformance.mjs)
//! generated here and compared, declaration by declaration, with what
//! Tailwind wrote. Values are compared resolved: `var()`s substituted, simple
//! `calc()`s worked out, colours as sRGB.
//!
//! Known gaps are listed in data/tailwind-conformance-gaps.txt; a new one
//! fails the test. `TAILWIND_CONFORMANCE_UPDATE=1` rewrites the list. The
//! report goes to target/tailwind-conformance.txt.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;

use serde::Deserialize;

#[derive(Deserialize)]
struct Data {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    file: String,
    test: String,
    candidates: Vec<String>,
    input: Option<String>,
    expected: String,
}

// ------------------------------------------------------------------ parsing

enum Node {
    Rule(String, Vec<Node>),
    Decl(String, String),
}

fn parse(css: &str) -> Vec<Node> {
    let chars: Vec<char> = css.chars().collect();
    let mut i = 0;
    parse_block(&chars, &mut i)
}

fn parse_block(c: &[char], i: &mut usize) -> Vec<Node> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut depth = 0;
    while *i < c.len() {
        let ch = c[*i];
        *i += 1;
        match ch {
            '/' if c.get(*i) == Some(&'*') => {
                while *i + 1 < c.len() && !(c[*i] == '*' && c[*i + 1] == '/') {
                    *i += 1;
                }
                *i += 2;
            }
            '"' | '\'' => {
                buf.push(ch);
                while *i < c.len() && c[*i] != ch {
                    if c[*i] == '\\' {
                        buf.push(c[*i]);
                        *i += 1;
                    }
                    buf.push(c[*i]);
                    *i += 1;
                }
                buf.push(ch);
                *i += 1;
            }
            '\\' => {
                buf.push(ch);
                if *i < c.len() {
                    buf.push(c[*i]);
                    *i += 1;
                }
            }
            '(' | '[' => {
                depth += 1;
                buf.push(ch);
            }
            ')' | ']' => {
                depth -= 1;
                buf.push(ch);
            }
            '{' if depth == 0 => {
                let prelude = buf.trim().to_string();
                buf.clear();
                out.push(Node::Rule(prelude, parse_block(c, i)));
            }
            ';' if depth == 0 => {
                push_decl(&mut out, &buf);
                buf.clear();
            }
            '}' if depth == 0 => {
                push_decl(&mut out, &buf);
                return out;
            }
            _ => buf.push(ch),
        }
    }
    push_decl(&mut out, &buf);
    out
}

fn push_decl(out: &mut Vec<Node>, buf: &str) {
    let buf = buf.trim();
    if let Some((p, v)) = buf.split_once(':')
        && !buf.starts_with('@')
    {
        out.push(Node::Decl(p.trim().to_string(), v.trim().to_string()));
    }
}

/// Splits `s` at its top-level commas.
fn split_commas(s: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut depth = 0;
    let mut esc = false;
    for ch in s.chars() {
        if esc {
            esc = false;
            out.last_mut().unwrap().push(ch);
            continue;
        }
        match ch {
            '\\' => esc = true,
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                out.push(String::new());
                continue;
            }
            _ => {}
        }
        out.last_mut().unwrap().push(ch);
    }
    out.into_iter()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

/// One stylesheet, flattened: (at-rules, selector) → declarations, plus the
/// theme and the custom properties' initial values.
#[derive(Default)]
struct Sheet {
    rules: BTreeMap<(String, String), Vec<(String, String)>>,
    vars: HashMap<String, String>,
    initial: HashMap<String, String>,
}

fn flatten(nodes: &[Node], ctx: &[String], parent: Option<&[String]>, sheet: &mut Sheet) {
    let mut decls = Vec::new();
    for node in nodes {
        match node {
            Node::Decl(p, v) => decls.push((p.clone(), v.clone())),
            Node::Rule(prelude, children) if prelude.starts_with('@') => {
                let (name, cond) = prelude.split_once(' ').unwrap_or((prelude, ""));
                match name {
                    "@property" => {
                        // No initial value: unset, as `initial` is.
                        sheet.initial.insert(cond.trim().to_string(), String::new());
                        for n in children {
                            if let Node::Decl(p, v) = n
                                && p == "initial-value"
                            {
                                sheet.initial.insert(cond.trim().to_string(), v.clone());
                            }
                        }
                    }
                    "@keyframes" | "@font-face" => {}
                    "@layer" if cond.trim() == "properties" => {
                        let mut inner = Sheet::default();
                        flatten(children, &[], None, &mut inner);
                        for (_, ds) in inner.rules {
                            for (p, v) in ds {
                                sheet.initial.insert(p, v);
                            }
                        }
                    }
                    "@layer" => flatten(children, ctx, parent, sheet),
                    // A colour fallback and its enhancement: the enhancement wins.
                    "@supports" if cond.contains("in lab") || cond.contains("lab(from") => {
                        flatten(children, ctx, parent, sheet)
                    }
                    _ => {
                        let mut ctx = ctx.to_vec();
                        ctx.push(norm_at(prelude));
                        flatten(children, &ctx, parent, sheet);
                    }
                }
            }
            Node::Rule(prelude, children) => {
                let own = split_commas(prelude);
                let selectors: Vec<String> = match parent {
                    None => own,
                    Some(ps) => ps
                        .iter()
                        .flat_map(|p| {
                            own.iter().map(move |s| {
                                if s.contains('&') {
                                    s.replace('&', p)
                                } else {
                                    format!("{p} {s}")
                                }
                            })
                        })
                        .collect(),
                };
                flatten(children, ctx, Some(&selectors), sheet);
            }
        }
    }
    let Some(selectors) = parent else { return };
    if decls.is_empty() {
        return;
    }
    let theme = ctx.is_empty()
        && selectors
            .iter()
            .all(|s| matches!(s.as_str(), ":root" | ":host"));
    let initials = ctx.is_empty() && selectors.iter().any(|s| s.starts_with('*'));
    for (p, v) in &decls {
        if theme && p.starts_with("--") {
            sheet.vars.insert(p.clone(), v.clone());
        }
        if initials && p.starts_with("--tw-") {
            sheet.initial.entry(p.clone()).or_insert(v.clone());
        }
    }
    if theme || initials {
        return;
    }
    let ctx = ctx.join(" | ");
    for s in selectors {
        let entry = sheet
            .rules
            .entry((ctx.clone(), norm_selector(s)))
            .or_default();
        entry.extend(decls.iter().cloned());
    }
}

fn norm_at(prelude: &str) -> String {
    let p: String = prelude.split_whitespace().collect::<Vec<_>>().join(" ");
    let p = p
        .replace("( ", "(")
        .replace(" )", ")")
        .replace(": ", ":")
        .replace(" :", ":");
    // `width >= 40rem` and `min-width: 40rem` are one query.
    let p = p
        .replace(" >= ", ">=")
        .replace(" < ", "<")
        .replace(" > ", ">")
        .replace(" <= ", "<=");
    let mut out = p.clone();
    for (from, to) in [
        ("min-width:", "width>="),
        ("max-width:", "width<"),
        ("min-height:", "height>="),
        ("max-height:", "height<"),
    ] {
        out = out.replace(from, to);
    }
    out
}

/// Normalizes a selector: class names unescaped, pseudo-elements and combinators written one way.
fn norm_selector(s: &str) -> String {
    let mut out = String::new();
    let c: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < c.len() {
        if c[i] == '.' {
            out.push_str(".«");
            out.push_str(&read_ident(&c, &mut i));
            out.push('»');
            continue;
        }
        out.push(c[i]);
        i += 1;
    }
    let mut out: String = out.split_whitespace().collect::<Vec<_>>().join(" ");
    for comb in [">", "+", "~"] {
        out = out
            .replace(&format!(" {comb} "), comb)
            .replace(&format!(" {comb}"), comb)
            .replace(&format!("{comb} "), comb);
    }
    for pe in ["before", "after", "first-letter", "first-line"] {
        out = out.replace(&format!("::{pe}"), &format!(":{pe}"));
    }
    out = out.replace(", ", ",");
    // One spelling: double quotes, `2n+1` for odd, `2n` for even.
    out = out
        .replace('\'', "\"")
        .replace("(odd", "(2n+1")
        .replace("(even", "(2n");
    // `:is(a b)` as a whole selector is `a b`.
    if out.starts_with(":is(")
        && matching(&out, 3) == Some(out.len() - 1)
        && split_commas(&out[4..out.len() - 1]).len() == 1
    {
        out = out[4..out.len() - 1].to_string();
    }
    out
}

/// Reads the class name after a `.`, unescaped, leaving `i` past it.
fn read_ident(c: &[char], i: &mut usize) -> String {
    *i += 1;
    let mut name = String::new();
    while *i < c.len() {
        let ch = c[*i];
        if ch == '\\' && *i + 1 < c.len() {
            // A hex escape, then an optional space.
            let mut hex = String::new();
            let mut j = *i + 1;
            while j < c.len() && hex.len() < 6 && c[j].is_ascii_hexdigit() {
                hex.push(c[j]);
                j += 1;
            }
            if !hex.is_empty() {
                if let Some(u) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                    name.push(u);
                }
                if j < c.len() && c[j] == ' ' {
                    j += 1;
                }
                *i = j;
            } else {
                name.push(c[*i + 1]);
                *i += 2;
            }
        } else if ch.is_alphanumeric() || ch == '-' || ch == '_' || !ch.is_ascii() {
            name.push(ch);
            *i += 1;
        } else {
            break;
        }
    }
    name
}

fn classes_of(selector: &str) -> Vec<&str> {
    selector
        .split(".«")
        .skip(1)
        .filter_map(|s| s.split_once('»').map(|(n, _)| n))
        .collect()
}

// ------------------------------------------------------------------ values

thread_local! {
    /// The custom properties' initial values either side declares, for the case being compared.
    static DEFAULTS: std::cell::RefCell<HashMap<String, String>> = Default::default();
}

fn resolve(value: &str, local: &HashMap<String, String>, sheet: &Sheet) -> String {
    let mut v = value.to_string();
    for _ in 0..200 {
        let Some(at) = v.find("var(--") else { break };
        let Some(end) = matching(&v, at + 3) else {
            break;
        };
        let inner = &v[at + 4..end];
        let (name, fallback) = match inner.find(',') {
            Some(c) => (inner[..c].trim(), Some(inner[c + 1..].trim())),
            None => (inner.trim(), None),
        };
        let found = local
            .get(name)
            .or_else(|| sheet.vars.get(name))
            .cloned()
            .or_else(|| fallback.map(String::from))
            .or_else(|| {
                DEFAULTS
                    .with(|d| d.borrow().get(name).cloned())
                    .filter(|i| !i.is_empty() && *i != "initial")
            })
            // No initial value is no value: the var() stays, as it would in a browser.
            .or_else(|| {
                sheet
                    .initial
                    .get(name)
                    .filter(|i| !i.is_empty() && *i != "initial")
                    .cloned()
            });
        let Some(found) = found else {
            // Unknown: leave it, marked so the loop moves on.
            v = format!("{}var(~{}{}", &v[..at], &v[at + 6..end], &v[end..]);
            continue;
        };
        let found = if found == "initial" {
            String::new()
        } else {
            found
        };
        v = format!("{}{}{}", &v[..at], found, &v[end + 1..]);
    }
    v.replace("var(~", "var(--")
}

/// Returns the index of the `)` closing the `(` at `open`.
fn matching(s: &str, open: usize) -> Option<usize> {
    let mut depth = 0;
    for (i, ch) in s[open..].char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + i);
                }
            }
            _ => {}
        }
    }
    None
}

fn norm_value(v: &str) -> String {
    let mut v: String = v
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("currentColor", "currentcolor");
    v = v
        .replace("( ", "(")
        .replace(" )", ")")
        .replace(" ,", ",")
        .replace(", ", ",");
    v = v
        .replace("!important", " !important")
        .replace("  ", " ")
        .trim()
        .to_string();
    v = numbers(&v);
    for _ in 0..6 {
        let next = calcs(&v);
        if next == v {
            break;
        }
        v = next;
    }
    v = colors(&v);
    // Spellings of one thing: a quoted URL, a gradient's default direction.
    v = v
        .replace("url(\"", "url(")
        .replace("\")", ")")
        .replace("linear-gradient(to bottom,", "linear-gradient(");
    v = v.replace(" / ", "/").replace('\'', "\"");
    v = clamps(&v);
    v.replace(",", ", ")
}

/// Normalizes numbers: `.5` becomes `0.5`, `0px` becomes `0`, `1.50` becomes `1.5`.
fn numbers(v: &str) -> String {
    let c: Vec<char> = v.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < c.len() {
        let starts = (c[i].is_ascii_digit()
            || (c[i] == '.' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit())))
            && !(i > 0
                && (c[i - 1].is_alphanumeric()
                    || c[i - 1] == '-' && i > 1 && c[i - 2].is_alphanumeric()
                    || c[i - 1] == '#'
                    || c[i - 1] == '_'));
        if !starts {
            out.push(c[i]);
            i += 1;
            continue;
        }
        let mut num = String::new();
        while i < c.len()
            && (c[i].is_ascii_digit()
                || c[i] == '.'
                || (c[i] == 'e' && c.get(i + 1).is_some_and(|d| d.is_ascii_digit())))
        {
            num.push(c[i]);
            i += 1;
        }
        let mut unit = String::new();
        while i < c.len() && (c[i].is_ascii_alphabetic() || c[i] == '%') {
            unit.push(c[i]);
            i += 1;
        }
        // Part of a hex colour or a name: as written.
        if i < c.len() && (c[i].is_alphanumeric() || c[i] == '_') {
            out.push_str(&num);
            out.push_str(&unit);
            continue;
        }
        match num.parse::<f64>() {
            Ok(n) => {
                let n = super::theme::trim((n * 10_000.0).round() / 10_000.0);
                if n == "0" && matches!(unit.as_str(), "px" | "rem" | "em") {
                    out.push('0');
                } else if unit == "deg" {
                    let d: f64 = num.parse().unwrap_or(0.0);
                    out.push_str(&format!(
                        "{}deg",
                        super::theme::trim((d * 1000.0).round() / 1000.0)
                    ));
                } else if matches!(unit.as_str(), "rad" | "turn" | "grad") {
                    // Angles in degrees.
                    let n: f64 = num.parse().unwrap_or(0.0);
                    let deg = match unit.as_str() {
                        "rad" => n.to_degrees(),
                        "turn" => n * 360.0,
                        _ => n * 0.9,
                    };
                    out.push_str(&format!(
                        "{}deg",
                        super::theme::trim((deg * 1000.0).round() / 1000.0)
                    ));
                } else if unit == "s" {
                    // Seconds as milliseconds: `.1s` is `100ms`.
                    out.push_str(&format!(
                        "{}ms",
                        super::theme::trim(num.parse::<f64>().unwrap_or(0.0) * 1000.0)
                    ));
                } else {
                    out.push_str(&n);
                    out.push_str(&unit);
                }
            }
            Err(_) => {
                out.push_str(&num);
                out.push_str(&unit);
            }
        }
    }
    out
}

fn split_num(t: &str) -> Option<(f64, &str)> {
    let t = t.trim();
    let end = t
        .char_indices()
        .find(|(i, ch)| !(ch.is_ascii_digit() || *ch == '.' || (*ch == '-' && *i == 0)))
        .map(|(i, _)| i)
        .unwrap_or(t.len());
    let n: f64 = t[..end].parse().ok()?;
    let unit = &t[end..];
    unit.chars()
        .all(|ch| ch.is_ascii_alphabetic() || ch == '%')
        .then_some((n, unit))
}

/// Works out `clamp(1rem, 2rem, 3rem)`, and `min()` or `max()` of one unit.
fn clamps(v: &str) -> String {
    let mut out = v.to_string();
    for name in ["clamp(", "min(", "max("] {
        let mut from = 0;
        while let Some(found) = out[from..].find(name) {
            let at = from + found;
            if at > 0 && out.as_bytes()[at - 1].is_ascii_alphanumeric() {
                from = at + 1;
                continue;
            }
            let Some(end) = matching(&out, at + name.len() - 1) else {
                break;
            };
            let args: Option<Vec<(f64, String)>> = out[at + name.len()..end]
                .split(',')
                .map(|a| split_num(a.trim()).map(|(n, u)| (n, u.to_string())))
                .collect();
            let value = args
                .filter(|a| !a.is_empty() && a.iter().all(|(_, u)| *u == a[0].1))
                .map(|a| {
                    let unit = a[0].1.clone();
                    let n = match name {
                        "clamp(" if a.len() == 3 => a[1].0.max(a[0].0).min(a[2].0),
                        "min(" => a.iter().map(|x| x.0).fold(f64::MAX, f64::min),
                        _ => a.iter().map(|x| x.0).fold(f64::MIN, f64::max),
                    };
                    format!("{}{unit}", super::theme::trim(n))
                });
            match value {
                Some(text) => {
                    out.replace_range(at..=end, &text);
                    from = at;
                }
                None => from = at + 1,
            }
        }
    }
    out
}

/// Works out a product such as `1 / 2 * 100%`, left to right, with one unit at most.
fn product(inner: &str) -> Option<(f64, String)> {
    let spaced = inner.replace('*', " * ").replace(" / ", " ÷ ");
    let mut tokens = spaced.split_whitespace();
    let (mut n, u) = split_num(tokens.next()?)?;
    let mut unit = u.to_string();
    while let Some(op) = tokens.next() {
        let (m, w) = split_num(tokens.next()?)?;
        if !w.is_empty() {
            if !unit.is_empty() || op != "*" {
                return None;
            }
            unit = w.to_string();
        }
        match op {
            "*" => n *= m,
            "÷" if m != 0.0 => n /= m,
            _ => return None,
        }
    }
    Some((n, unit))
}

/// Works out `calc(a * b)`, `calc(a / b)` and `calc(a + b)` on plain numbers.
fn calcs(v: &str) -> String {
    let mut out = v.to_string();
    let mut from = 0;
    while let Some(found) = out[from..].find("calc(") {
        let at = from + found;
        let Some(end) = matching(&out, at + 4) else {
            break;
        };
        let inner = out[at + 5..end].trim().to_string();
        let value = if inner.contains('(') {
            None
        } else if inner.contains('*') || inner.contains(" / ") {
            product(&inner)
        } else if let Some((a, b)) = inner.split_once(" + ").or_else(|| inner.split_once(" - ")) {
            let sign = if inner.contains(" + ") { 1.0 } else { -1.0 };
            match (split_num(a), split_num(b)) {
                (Some((x, u)), Some((y, w))) if u == w => Some((x + sign * y, u.to_string())),
                _ => None,
            }
        } else {
            split_num(&inner).map(|(x, u)| (x, u.to_string()))
        };
        match value {
            Some((n, u)) => {
                let n = super::theme::trim(n);
                let n = if n == "-0" { "0".to_string() } else { n };
                let text = if n == "0" && matches!(u.as_str(), "px" | "rem" | "em") {
                    "0".into()
                } else {
                    format!("{n}{u}")
                };
                out = format!("{}{}{}", &out[..at], text, &out[end + 1..]);
                from = at;
            }
            None => from = at + 5,
        }
    }
    out
}

// ------------------------------------------------------------------ colours

type Rgba = [f64; 4];

fn colors(v: &str) -> String {
    let mut out = String::new();
    let mut i = 0;
    let b = v.as_bytes();
    while i < v.len() {
        let rest = &v[i..];
        let prev_ok = i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'-');
        if prev_ok && rest.starts_with('#') {
            let len = rest[1..]
                .bytes()
                .take_while(|c| c.is_ascii_hexdigit())
                .count();
            if let Some(c) = hex(&rest[1..1 + len]) {
                out.push_str(&show(c));
                i += 1 + len;
                continue;
            }
        }
        if prev_ok {
            if let Some(open) = rest.find('(') {
                let name = &rest[..open];
                if matches!(
                    name,
                    "rgb" | "rgba" | "hsl" | "hsla" | "oklch" | "oklab" | "color-mix"
                ) && let Some(end) = matching(v, i + open)
                    && let Some(c) = color(&v[i..=end])
                {
                    out.push_str(&show(c));
                    i = end + 1;
                    continue;
                }
            }
            let word: String = rest
                .chars()
                .take_while(|c| c.is_ascii_alphabetic())
                .collect();
            let after = rest[word.len()..].chars().next();
            if !word.is_empty()
                && after != Some('(')
                && after != Some('-')
                && let Some(c) = named(&word)
            {
                out.push_str(&show(c));
                i += word.len();
                continue;
            }
        }
        let ch = rest.chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn show(c: Rgba) -> String {
    format!(
        "rgba({},{},{},{})",
        c[0].round(),
        c[1].round(),
        c[2].round(),
        (c[3] * 100.0).round() / 100.0
    )
}

fn named(w: &str) -> Option<Rgba> {
    Some(match w {
        "transparent" => [0.0, 0.0, 0.0, 0.0],
        "black" => [0.0, 0.0, 0.0, 1.0],
        "white" => [255.0, 255.0, 255.0, 1.0],
        "red" => [255.0, 0.0, 0.0, 1.0],
        "blue" => [0.0, 0.0, 255.0, 1.0],
        "green" => [0.0, 128.0, 0.0, 1.0],
        _ => return None,
    })
}

fn hex(h: &str) -> Option<Rgba> {
    let d = |s: &str| u8::from_str_radix(s, 16).ok().map(f64::from);
    let dd = |c: &str| d(&c.repeat(2));
    Some(match h.len() {
        3 => [dd(&h[0..1])?, dd(&h[1..2])?, dd(&h[2..3])?, 1.0],
        4 => [
            dd(&h[0..1])?,
            dd(&h[1..2])?,
            dd(&h[2..3])?,
            dd(&h[3..4])? / 255.0,
        ],
        6 => [d(&h[0..2])?, d(&h[2..4])?, d(&h[4..6])?, 1.0],
        8 => [
            d(&h[0..2])?,
            d(&h[2..4])?,
            d(&h[4..6])?,
            d(&h[6..8])? / 255.0,
        ],
        _ => return None,
    })
}

fn color(f: &str) -> Option<Rgba> {
    let open = f.find('(')?;
    let name = &f[..open];
    let inner = &f[open + 1..f.len() - 1];
    // `oklab(from <colour> l a b / <alpha>)`: the colour, its alpha replaced.
    if let Some(rest) = inner.strip_prefix("from ") {
        let (c, channels) = rest.rsplit_once(" l a b")?;
        let mut c = parse_one(c.trim())?;
        if let Some(a) = channels.trim().strip_prefix('/') {
            let a = a.trim();
            c[3] = match a.strip_suffix('%') {
                Some(p) => p.parse::<f64>().ok()? / 100.0,
                None => a.parse().ok()?,
            };
        }
        return Some(c);
    }
    if name == "color-mix" {
        // `in <space>, <colour> <p>%, transparent` only.
        let parts = split_commas(inner);
        if parts.len() != 3 || parts[2] != "transparent" {
            return None;
        }
        let (c, p) = parts[1].rsplit_once(' ')?;
        let p: f64 = p.strip_suffix('%')?.parse().ok()?;
        let mut c = parse_one(c.trim())?;
        c[3] *= p / 100.0;
        return Some(c);
    }
    let (body, alpha) = match inner.split_once('/') {
        Some((b, a)) => (b, Some(a.trim())),
        None => (inner, None),
    };
    let nums: Vec<&str> = body.split([' ', ',']).filter(|s| !s.is_empty()).collect();
    let mut alpha_txt = alpha;
    if alpha.is_none() && nums.len() == 4 {
        alpha_txt = Some(nums[3]);
    }
    if nums.len() < 3 {
        return None;
    }
    let num = |s: &str, pct_scale: f64| -> Option<f64> {
        if s == "none" {
            return Some(0.0);
        }
        match s.strip_suffix('%') {
            Some(p) => p.parse::<f64>().ok().map(|x| x / 100.0 * pct_scale),
            None => s.strip_suffix("deg").unwrap_or(s).parse().ok(),
        }
    };
    let a = match alpha_txt {
        Some(a) => num(a, 1.0)?,
        None => 1.0,
    };
    let rgb = match name {
        "rgb" | "rgba" => [
            num(nums[0], 255.0)?,
            num(nums[1], 255.0)?,
            num(nums[2], 255.0)?,
        ],
        "hsl" | "hsla" => hsl(num(nums[0], 1.0)?, num(nums[1], 1.0)?, num(nums[2], 1.0)?),
        "oklab" => oklab(num(nums[0], 1.0)?, num(nums[1], 0.4)?, num(nums[2], 0.4)?),
        "oklch" => {
            let (l, c, h) = (
                num(nums[0], 1.0)?,
                num(nums[1], 0.4)?,
                num(nums[2], 1.0)?.to_radians(),
            );
            oklab(l, c * h.cos(), c * h.sin())
        }
        _ => return None,
    };
    Some([rgb[0], rgb[1], rgb[2], a])
}

fn parse_one(c: &str) -> Option<Rgba> {
    if let Some(h) = c.strip_prefix('#') {
        return hex(h);
    }
    if c.ends_with(')') {
        return color(c);
    }
    named(c)
}

fn hsl(h: f64, s: f64, l: f64) -> [f64; 3] {
    let k = |n: f64| (n + h / 30.0) % 12.0;
    let a = s * l.min(1.0 - l);
    let f = |n: f64| 255.0 * (l - a * (-1.0f64).max((k(n) - 3.0).min(9.0 - k(n)).min(1.0)));
    [f(0.0), f(8.0), f(4.0)]
}

fn oklab(l: f64, a: f64, b: f64) -> [f64; 3] {
    let l_ = (l + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m_ = (l - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let s_ = (l - 0.0894841775 * a - 1.2914855480 * b).powi(3);
    let lin = [
        4.0767416621 * l_ - 3.3077115913 * m_ + 0.2309699292 * s_,
        -1.2684380046 * l_ + 2.6097574011 * m_ - 0.3413193965 * s_,
        -0.0041960863 * l_ - 0.7034186147 * m_ + 1.7076147010 * s_,
    ];
    lin.map(|x| {
        let x = x.clamp(0.0, 1.0);
        255.0
            * if x <= 0.0031308 {
                12.92 * x
            } else {
                1.055 * x.powf(1.0 / 2.4) - 0.055
            }
    })
}

/// Returns whether two values are equal, colours within a step or two of rounding.
fn same(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (pa, pb): (Vec<&str>, Vec<&str>) = (a.split("rgba(").collect(), b.split("rgba(").collect());
    if pa.len() != pb.len() || pa.len() == 1 || pa[0] != pb[0] {
        return false;
    }
    pa[1..].iter().zip(&pb[1..]).all(|(x, y)| {
        let (Some((cx, rx)), Some((cy, ry))) = (x.split_once(')'), y.split_once(')')) else {
            return false;
        };
        let nx: Vec<f64> = cx
            .split(',')
            .filter_map(|n| n.trim().parse().ok())
            .collect();
        let ny: Vec<f64> = cy
            .split(',')
            .filter_map(|n| n.trim().parse().ok())
            .collect();
        rx == ry
            && nx.len() == 4
            && ny.len() == 4
            && (0..3).all(|k| (nx[k] - ny[k]).abs() <= 5.0)
            && (nx[3] - ny[3]).abs() <= 0.011
    })
}

// ------------------------------------------------------------------ comparing

type Decls = BTreeMap<String, String>;

/// Returns a candidate's rules, resolved and normalized.
fn rules_of(
    sheet: &Sheet,
    candidate: &str,
    defaults: &HashMap<String, String>,
) -> BTreeMap<(String, String), Decls> {
    let mut out = BTreeMap::new();
    for ((ctx, sel), decls) in &sheet.rules {
        if !classes_of(sel).contains(&candidate) {
            continue;
        }
        let local: HashMap<String, String> = decls
            .iter()
            .filter(|(p, _)| p.starts_with("--"))
            .map(|(p, v)| (p.clone(), v.clone()))
            .collect();
        let mut last: Decls = BTreeMap::new();
        for (p, v) in decls {
            last.insert(p.clone(), v.clone());
        }
        // A `--tw-*` another declaration here reads is compared through it.
        let read = |name: &str| {
            last.iter().any(|(q, v)| {
                q != name
                    && (v.contains(&format!("var({name})")) || v.contains(&format!("var({name},")))
            })
        };
        let mut resolved = Decls::new();
        for (p, v) in &last {
            // Read here, or no more than its default.
            if p.starts_with("--tw-")
                && (read(p)
                    || defaults
                        .get(p)
                        .is_some_and(|i| norm_value(i) == norm_value(v)))
            {
                continue;
            }
            if p.starts_with('-') && !p.starts_with("--") {
                let bare = p
                    .trim_start_matches('-')
                    .split_once('-')
                    .map(|x| x.1)
                    .unwrap_or("");
                if last.contains_key(bare) {
                    continue;
                }
            }
            let v = per_property(p, norm_value(&resolve(v, &local, sheet)));
            for (p, v) in expand_logical(p, v) {
                resolved.insert(p, v);
            }
        }
        if !resolved.is_empty() {
            out.insert((ctx.clone(), sel.clone()), resolved);
        }
    }
    out
}

/// Expands `margin-inline: 1rem` into its `-start` and `-end`, so both ways of writing it compare alike.
fn expand_logical(p: &str, v: String) -> Vec<(String, String)> {
    // `container: name / type`.
    if p == "container" {
        let (name, kind) = v
            .split_once('/')
            .map(|(n, k)| (n.trim(), k.trim()))
            .unwrap_or((v.trim(), "normal"));
        return vec![
            ("container-name".into(), name.to_string()),
            ("container-type".into(), kind.to_string()),
        ];
    }
    for axis in ["-inline", "-block"] {
        let Some(at) = p.find(axis) else { continue };
        let (head, tail) = (&p[..at], &p[at + axis.len()..]);
        if head.is_empty()
            || head.starts_with("--")
            || tail.starts_with("-start")
            || tail.starts_with("-end")
            || tail == "-size"
        {
            continue;
        }
        let parts: Vec<&str> = if v.contains('(') {
            vec![&v]
        } else {
            v.split(' ').collect()
        };
        let (a, b) = match parts.as_slice() {
            [a] => (*a, *a),
            [a, b] => (*a, *b),
            _ => continue,
        };
        return vec![
            (format!("{head}{axis}-start{tail}"), a.to_string()),
            (format!("{head}{axis}-end{tail}"), b.to_string()),
        ];
    }
    vec![(p.to_string(), v)]
}

/// Normalizes what only a property makes alike: names quoted or not, empty shadow layers, a radius too big to matter.
fn per_property(property: &str, v: String) -> String {
    if property.starts_with("place-")
        && let Some((a, b)) = v.split_once(' ')
        && a == b
    {
        return a.to_string();
    }
    // `top right`, `right top` and `100% 0` are one position.
    if !property.starts_with("--")
        && (property.ends_with("position") || property.ends_with("origin"))
    {
        let words: Vec<&str> = v.split(' ').collect();
        if !words.is_empty()
            && words.len() <= 2
            && words.iter().all(|w| {
                split_num(w).is_some()
                    || matches!(*w, "left" | "right" | "top" | "bottom" | "center")
            })
        {
            let (mut x, mut y) = (None, None);
            for (i, w) in words.iter().enumerate() {
                match *w {
                    "left" => x = Some("0"),
                    "right" => x = Some("100%"),
                    "top" => y = Some("0"),
                    "bottom" => y = Some("100%"),
                    "center" => {}
                    n if i == 0 && x.is_none() => x = Some(n),
                    n => y = Some(n),
                }
            }
            return format!("{} {}", x.unwrap_or("50%"), y.unwrap_or("50%"));
        }
    }
    // A bare number is pixels here.
    if property == "stroke-width" && v.parse::<f64>().is_ok() && v != "0" {
        return format!("{v}px");
    }
    if property == "animation" && !v.contains(',') {
        let mut parts: Vec<&str> = v.split(' ').collect();
        parts.sort();
        return parts.join(" ");
    }
    if property.starts_with("grid-template-") && v.parse::<f64>().is_ok() {
        return format!("{v}px");
    }
    if v.chars().all(|c| c.is_ascii_alphabetic()) {
        return v.to_ascii_lowercase();
    }
    if property == "font-family" {
        return v.replace(['"', '\''], "");
    }
    if property.ends_with("shadow") {
        let layers: Vec<String> = split_commas(&v)
            .into_iter()
            .filter(|l| l != "0 0 rgba(0, 0, 0, 0)")
            .collect();
        return if layers.is_empty() {
            "0 0 rgba(0, 0, 0, 0)".into()
        } else {
            layers.join(", ")
        };
    }
    if property.ends_with("radius") {
        if let Some((n, "px")) = split_num(&v)
            && n >= 9999.0
        {
            return "infinite".into();
        }
        if v == "calc(infinity * 1px)" {
            return "infinite".into();
        }
    }
    v
}

fn show_rules(r: &BTreeMap<(String, String), Decls>) -> String {
    let mut s = String::new();
    for ((ctx, sel), d) in r {
        let sel = sel.replace(".«", ".").replace('»', "");
        if ctx.is_empty() {
            let _ = write!(s, "      {sel} {{");
        } else {
            let _ = write!(s, "      {ctx} {{ {sel} {{");
        }
        for (p, v) in d {
            let _ = write!(s, " {p}: {v};");
        }
        s.push_str(if ctx.is_empty() { " }\n" } else { " } }\n" });
    }
    if s.is_empty() {
        s.push_str("      (nothing)\n");
    }
    s
}

fn equal(a: &BTreeMap<(String, String), Decls>, b: &BTreeMap<(String, String), Decls>) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|((ka, da), (kb, db))| {
            ka == kb
                && da.len() == db.len()
                && da
                    .iter()
                    .zip(db)
                    .all(|((pa, va), (pb, vb))| pa == pb && same(va, vb))
        })
}

fn ours(case: &Case) -> Sheet {
    let mut custom = super::custom::Custom::default();
    if let Some(input) = &case.input {
        super::custom::read(input, &mut custom);
    }
    let set: BTreeSet<String> = case.candidates.iter().cloned().collect();
    let css = super::custom::with(custom.clone(), || super::generate(&set).css);
    let mut sheet = Sheet::default();
    flatten(&parse(&css), &[], None, &mut sheet);
    // The test's own stylesheet as it is served beside the utilities (`.foo { @apply test2; }` written out):
    // its rules only, the theme's variables being the utilities' already.
    if let Some(own) = case
        .input
        .as_deref()
        .and_then(|i| super::custom::with(custom.clone(), || super::custom::expand(i, &custom)))
    {
        let mut theirs = Sheet::default();
        flatten(&parse(&own), &[], None, &mut theirs);
        for (key, decls) in theirs.rules {
            if !key.1.contains(":root") {
                sheet.rules.entry(key).or_default().extend(decls);
            }
        }
    }
    sheet
}

#[test]
fn tailwind_conformance() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let data: Data = serde_json::from_str(
        &std::fs::read_to_string(root.join("data/tailwind-conformance.json")).unwrap(),
    )
    .unwrap();
    let gaps_path = root.join("data/tailwind-conformance-gaps.txt");
    let gaps: BTreeSet<String> = std::fs::read_to_string(&gaps_path)
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(String::from)
        .collect();

    // Tailwind's runs have no theme unless given one, so a theme-bound
    // class it leaves out may be one we rightly make: only those Tailwind
    // never makes are expected to make nothing.
    let mut expected_sheets = Vec::new();
    let mut made = BTreeSet::new();
    for case in &data.cases {
        let mut sheet = Sheet::default();
        flatten(&parse(&case.expected), &[], None, &mut sheet);
        for (_, sel) in sheet.rules.keys() {
            for c in classes_of(sel) {
                made.insert(c.to_string());
            }
        }
        expected_sheets.push(sheet);
    }

    let mut by_test: BTreeMap<String, (usize, usize)> = BTreeMap::new();
    let mut failing = BTreeSet::new();
    let mut details = String::new();
    for (case, expected) in data.cases.iter().zip(&expected_sheets) {
        let got = ours(case);
        // Defaults either side declares, so a value equal to one is left out on both.
        let mut defaults = got.initial.clone();
        defaults.extend(expected.initial.iter().map(|(k, v)| (k.clone(), v.clone())));
        DEFAULTS.with(|d| *d.borrow_mut() = defaults.clone());
        let key = format!("{}: {}", case.file.trim_end_matches(".test.ts"), case.test);
        for candidate in &case.candidates {
            let want = rules_of(expected, candidate, &defaults);
            if want.is_empty() && made.contains(candidate.as_str()) {
                continue;
            }
            // Tailwind's tests run with no default theme: a breakpoint the test's
            // own theme leaves out does not exist there, and does here.
            let default_breakpoint = candidate.split(':').rev().skip(1).any(|v| {
                matches!(v, "sm" | "md" | "lg" | "xl" | "2xl")
                    && !case
                        .input
                        .as_deref()
                        .unwrap_or("")
                        .contains(&format!("--breakpoint-{v}:"))
            });
            if want.is_empty() && default_breakpoint {
                continue;
            }
            let have = rules_of(&got, candidate, &defaults);
            let counts = by_test.entry(key.clone()).or_default();
            if equal(&want, &have) {
                counts.0 += 1;
            } else {
                counts.1 += 1;
                let id = format!("{key} :: {candidate}");
                let _ = write!(
                    details,
                    "{id}\n    tailwind:\n{}    sluurp:\n{}",
                    show_rules(&want),
                    show_rules(&have)
                );
                failing.insert(id);
            }
        }
    }

    let (pass, fail) = by_test.values().fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
    let mut report = format!(
        "Tailwind conformance: {pass} of {} candidates ({:.1}%)\n\nFailures by test:\n",
        pass + fail,
        100.0 * pass as f64 / (pass + fail).max(1) as f64
    );
    let mut worst: Vec<_> = by_test.iter().filter(|(_, c)| c.1 > 0).collect();
    worst.sort_by_key(|w| std::cmp::Reverse(w.1.1));
    for (name, (p, f)) in &worst {
        let _ = writeln!(report, "  {f:4} failing, {p:4} passing  {name}");
    }
    report.push_str("\nDifferences:\n");
    report.push_str(&details);
    let _ = std::fs::create_dir_all(root.join("target"));
    std::fs::write(root.join("target/tailwind-conformance.txt"), &report).unwrap();
    println!("{}", report.lines().next().unwrap());

    if std::env::var_os("TAILWIND_CONFORMANCE_UPDATE").is_some() {
        let mut list = String::from("# Known gaps against Tailwind's tests; shrink, never grow.\n");
        for id in &failing {
            list.push_str(id);
            list.push('\n');
        }
        std::fs::write(&gaps_path, list).unwrap();
        return;
    }
    let fixed: Vec<_> = gaps.difference(&failing).collect();
    if !fixed.is_empty() {
        println!(
            "{} known gaps now pass; rerun with TAILWIND_CONFORMANCE_UPDATE=1",
            fixed.len()
        );
    }
    let new: Vec<_> = failing.difference(&gaps).collect();
    assert!(
        new.is_empty(),
        "new conformance failures (see target/tailwind-conformance.txt):\n{new:#?}"
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_resolve_alike() {
        assert_eq!(norm_value("calc(.25rem * 4)"), "1rem");
        assert!(same(
            &norm_value("#fb2c36"),
            &norm_value("oklch(63.7% .237 25.331)")
        ),);
        assert!(same(
            &norm_value("color-mix(in oklab, #08c 50%, transparent)"),
            &norm_value("oklab(59.9824% -.067 -.124 / .5)")
        ));
        assert_eq!(norm_selector(".p-\\[4px\\]:hover"), ".«p-[4px]»:hover");
    }
}
