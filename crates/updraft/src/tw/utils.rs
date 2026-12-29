//! Tailwind's small helpers (`utils/*.ts`), and JavaScript's number semantics where Tailwind leans on them.

use std::sync::LazyLock;

use regex::Regex;

use super::value::{self, V};

/// Splits on a top-level separator: not inside brackets, parentheses, braces or strings.
pub fn segment(input: &str, separator: char) -> Vec<String> {
    let sep = separator as u8;
    let b = input.as_bytes();
    let mut stack: Vec<u8> = Vec::new();
    let mut parts = Vec::new();
    let mut last = 0;
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if stack.is_empty() && c == sep {
            parts.push(input[last..i].to_string());
            last = i + 1;
            i += 1;
            continue;
        }
        match c {
            b'\\' => i += 1,
            b'\'' | b'"' => {
                i += 1;
                while i < b.len() {
                    if b[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if b[i] == c {
                        break;
                    }
                    i += 1;
                }
            }
            b'(' => stack.push(b')'),
            b'[' => stack.push(b']'),
            b'{' => stack.push(b'}'),
            b')' | b']' | b'}' if stack.last() == Some(&c) => {
                stack.pop();
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(input[last.min(input.len())..].to_string());
    parts
}

/// Escapes `value` for use in a selector, as `CSS.escape` does.
pub fn escape(value: &str) -> String {
    let chars: Vec<char> = value.chars().collect();
    if chars.len() == 1 && chars[0] == '-' {
        return "\\-".into();
    }
    let first = chars.first().copied().unwrap_or('\0');
    let mut out = String::with_capacity(value.len() + 4);
    for (index, &c) in chars.iter().enumerate() {
        let code = c as u32;
        if code == 0 {
            out.push('\u{FFFD}');
            continue;
        }
        if (1..=0x1f).contains(&code)
            || code == 0x7f
            || (index == 0 && c.is_ascii_digit())
            || (index == 1 && c.is_ascii_digit() && first == '-')
        {
            out.push_str(&format!("\\{:x} ", code));
            continue;
        }
        if code >= 0x80 || c == '-' || c == '_' || c.is_ascii_alphanumeric() {
            out.push(c);
            continue;
        }
        out.push('\\');
        out.push(c);
    }
    out
}

pub fn unescape(escaped: &str) -> String {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\\([0-9A-Fa-f]{1,6}[\t\n\x0c\r ]?|[\s\S])").unwrap());
    RE.replace_all(escaped, |c: &regex::Captures| {
        let m = &c[0];
        if m.chars().count() <= 2 {
            return c[1].to_string();
        }
        let code = u32::from_str_radix(m[1..].trim(), 16).unwrap_or(0);
        if code == 0 || code > 0x10ffff || (0xd800..=0xdfff).contains(&code) {
            return "\u{FFFD}".to_string();
        }
        char::from_u32(code)
            .map(|c| c.to_string())
            .unwrap_or_else(|| "\u{FFFD}".into())
    })
    .into_owned()
}

/// Compares in alphanumeric order, numbers as numbers. JavaScript compares UTF-16 code units; class names are nearly
/// always ASCII, where a byte is a code unit, so they are compared as they are and only the others are converted.
pub fn compare(a: &str, z: &str) -> std::cmp::Ordering {
    if a.is_ascii() && z.is_ascii() {
        return compare_units(a.as_bytes(), z.as_bytes());
    }
    let a16: Vec<u16> = a.encode_utf16().collect();
    let z16: Vec<u16> = z.encode_utf16().collect();
    compare_units(&a16, &z16)
}

fn compare_units<T: Copy + Ord + Into<u32>>(a: &[T], z: &[T]) -> std::cmp::Ordering {
    use std::cmp::Ordering;
    let digit = |c: T| (48..=57).contains(&c.into());
    let run = |s: &[T], from: usize| from + s[from..].iter().take_while(|&&c| digit(c)).count();
    // A run of ASCII digits read as JavaScript's `Number()` reads it: exact up to 15 digits, parsed (and rounded as
    // JavaScript rounds) beyond.
    let number = |s: &[T]| {
        if s.len() <= 15 {
            s.iter()
                .fold(0.0, |n: f64, &c| n * 10.0 + f64::from(c.into() - 48))
        } else {
            s.iter()
                .map(|&c| char::from(c.into() as u8))
                .collect::<String>()
                .parse()
                .unwrap_or(f64::NAN)
        }
    };
    let min = a.len().min(z.len());
    let mut i = 0;
    while i < min {
        let (ac, zc) = (a[i], z[i]);
        if digit(ac) && digit(zc) {
            let (an, zn) = (&a[i..run(a, i)], &z[i..run(z, i)]);
            match number(an).partial_cmp(&number(zn)) {
                Some(Ordering::Equal) | None => {}
                Some(by_value) => return by_value,
            }
            match an.cmp(zn) {
                Ordering::Equal => {}
                by_text => return by_text,
            }
            i += 1;
            continue;
        }
        if ac != zc {
            return ac.cmp(&zc);
        }
        i += 1;
    }
    a.len().cmp(&z.len())
}

/// JavaScript's `Number(string)`.
pub fn js_number(s: &str) -> f64 {
    let t = s.trim_matches(|c: char| c.is_whitespace() || c == '\u{feff}');
    if t.is_empty() {
        return 0.0;
    }
    let lower = t.to_ascii_lowercase();
    for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            if rest.is_empty() || !rest.chars().all(|c| c.is_digit(radix)) {
                return f64::NAN;
            }
            return rest.chars().fold(0.0, |acc, c| {
                acc * radix as f64 + c.to_digit(radix).unwrap() as f64
            });
        }
    }
    match t {
        "Infinity" | "+Infinity" => return f64::INFINITY,
        "-Infinity" => return f64::NEG_INFINITY,
        _ => {}
    }
    static NUM: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[+-]?([0-9]+\.?[0-9]*|\.[0-9]+)([eE][+-]?[0-9]+)?$").unwrap()
    });
    if !NUM.is_match(t) {
        return f64::NAN;
    }
    t.parse::<f64>().unwrap_or(f64::NAN)
}

/// JavaScript's `String(number)`.
pub fn js_num_str(x: f64) -> String {
    if x.is_nan() {
        return "NaN".into();
    }
    if x.is_infinite() {
        return if x > 0.0 {
            "Infinity".into()
        } else {
            "-Infinity".into()
        };
    }
    if x == 0.0 {
        return "0".into();
    }
    let sign = if x < 0.0 { "-" } else { "" };
    let e = format!("{:e}", x.abs());
    let (mant, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let digits: String = mant.chars().filter(|c| *c != '.').collect();
    let k = digits.len() as i32;
    let n = exp + 1;
    let body = if k <= n && n <= 21 {
        format!("{digits}{}", "0".repeat((n - k) as usize))
    } else if 0 < n && n <= 21 {
        format!("{}.{}", &digits[..n as usize], &digits[n as usize..])
    } else if -6 < n && n <= 0 {
        format!("0.{}{digits}", "0".repeat((-n) as usize))
    } else {
        let e = n - 1;
        let es = if e >= 0 {
            format!("+{e}")
        } else {
            format!("{e}")
        };
        if k == 1 {
            format!("{digits}e{es}")
        } else {
            format!("{}.{}e{es}", &digits[..1], &digits[1..])
        }
    };
    format!("{sign}{body}")
}

/// JavaScript's `parseFloat(string)`.
pub fn js_parse_float(s: &str) -> f64 {
    static FLOAT: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^[+-]?(Infinity|([0-9]+\.?[0-9]*|\.[0-9]+)([eE][+-]?[0-9]+)?)").unwrap()
    });
    let t = s.trim_start();
    match FLOAT.find(t) {
        Some(m) if m.as_str().ends_with("Infinity") => {
            if m.as_str().starts_with('-') {
                f64::NEG_INFINITY
            } else {
                f64::INFINITY
            }
        }
        Some(m) => m.as_str().parse().unwrap_or(f64::NAN),
        None => f64::NAN,
    }
}

/// JavaScript's `parseInt(string)` (base 10), `None` for NaN.
pub fn js_parse_int(s: &str) -> Option<f64> {
    let t = s.trim_start();
    let (neg, rest) = match t.as_bytes().first() {
        Some(b'-') => (true, &t[1..]),
        Some(b'+') => (false, &t[1..]),
        _ => (false, t),
    };
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    let v: f64 = digits.parse().ok()?;
    Some(if neg { -v } else { v })
}

pub fn is_positive_integer(value: &str) -> bool {
    let n = js_number(value);
    n.fract() == 0.0 && n.is_finite() && n >= 0.0 && js_num_str(n) == value
}

pub fn is_strict_positive_integer(value: &str) -> bool {
    let n = js_number(value);
    n.fract() == 0.0 && n.is_finite() && n > 0.0 && js_num_str(n) == value
}

fn is_multiple_of(value: &str, divisor: f64) -> bool {
    let n = js_number(value);
    n >= 0.0 && n % divisor == 0.0 && js_num_str(n) == value
}

pub fn is_valid_spacing_multiplier(value: &str) -> bool {
    is_multiple_of(value, 0.25)
}

pub fn is_valid_opacity_value(value: &str) -> bool {
    is_multiple_of(value, 0.25)
}

/// Returns whether an arbitrary value has balanced brackets and parentheses and no top-level `;`.
pub fn is_valid_arbitrary(input: &str) -> bool {
    let b = input.as_bytes();
    let mut stack: Vec<u8> = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        match c {
            b'\\' => i += 1,
            b'\'' | b'"' => {
                i += 1;
                while i < b.len() {
                    if b[i] == b'\\' {
                        i += 2;
                        continue;
                    }
                    if b[i] == c {
                        break;
                    }
                    i += 1;
                }
            }
            b'(' => stack.push(b')'),
            b'[' => stack.push(b']'),
            b'{' => {}
            b']' | b'}' | b')' => {
                if stack.is_empty() {
                    return false;
                }
                if stack.last() == Some(&c) {
                    stack.pop();
                }
            }
            b';' if stack.is_empty() => {
                return false;
            }
            _ => {}
        }
        i += 1;
    }
    true
}

fn underscores_to_spaces(input: &str, skip: bool) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\' && chars.peek() == Some(&'_') {
            out.push('_');
            chars.next();
        } else if c == '_' && !skip {
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out
}

fn decode_values(ast: &mut [V]) {
    for node in ast.iter_mut() {
        match node {
            V::Func(name, nodes) => {
                if name == "url" || name.ends_with("_url") {
                    *name = underscores_to_spaces(name, false);
                    continue;
                }
                if name == "var"
                    || name.ends_with("_var")
                    || name == "theme"
                    || name.ends_with("_theme")
                {
                    *name = underscores_to_spaces(name, false);
                    for (i, child) in nodes.iter_mut().enumerate() {
                        if i == 0
                            && let V::Word(w) = child
                        {
                            *w = underscores_to_spaces(w, true);
                            continue;
                        }
                        decode_values(std::slice::from_mut(child));
                    }
                    continue;
                }
                *name = underscores_to_spaces(name, false);
                decode_values(nodes);
            }
            V::Sep(v) | V::Word(v) => *v = underscores_to_spaces(v, false),
        }
    }
}

/// Decodes an arbitrary value as written in a class into CSS: `_` as a space, math operators spaced.
pub fn decode_arbitrary_value(input: &str) -> String {
    if !input.contains('(') {
        return underscores_to_spaces(input, false);
    }
    let mut ast = value::parse(input);
    decode_values(&mut ast);
    add_whitespace_around_math_operators(&value::to_css(&ast))
}

const MATH_FUNCTIONS: &[&str] = &[
    "calc", "min", "max", "clamp", "mod", "rem", "sin", "cos", "tan", "asin", "acos", "atan",
    "atan2", "pow", "sqrt", "hypot", "log", "exp", "round",
];

pub fn has_math_fn(input: &str) -> bool {
    input.contains('(')
        && MATH_FUNCTIONS
            .iter()
            .any(|f| input.contains(&format!("{f}(")))
}

pub fn add_whitespace_around_math_operators(input: &str) -> String {
    if !MATH_FUNCTIONS.iter().any(|f| input.contains(f)) {
        return input.to_string();
    }
    let b: Vec<char> = input.chars().collect();
    let at = |i: isize| -> char {
        if i < 0 {
            '\0'
        } else {
            b.get(i as usize).copied().unwrap_or('\0')
        }
    };
    let mut result = String::with_capacity(input.len() + 8);
    let mut formattable: Vec<bool> = Vec::new();
    let mut value_pos: Option<usize> = None;
    let mut last_value_pos: Option<usize> = None;
    let top = |f: &Vec<bool>| f.first().copied().unwrap_or(false);

    for i in 0..b.len() {
        let c = b[i];
        if c.is_ascii_digit() || (value_pos.is_some() && (c == '%' || c.is_ascii_alphabetic())) {
            value_pos = Some(i);
        } else {
            last_value_pos = value_pos;
            value_pos = None;
        }

        if c == '(' {
            result.push(c);
            let mut start = i;
            let mut j = i as isize - 1;
            while j >= 0 {
                let inner = b[j as usize];
                if inner.is_ascii_digit() || inner.is_ascii_lowercase() {
                    start = j as usize;
                } else {
                    break;
                }
                j -= 1;
            }
            let f: String = b[start..i].iter().collect();
            if MATH_FUNCTIONS.contains(&f.as_str()) || (top(&formattable) && f.is_empty()) {
                formattable.insert(0, true);
                continue;
            }
            formattable.insert(0, false);
            continue;
        } else if c == ')' {
            result.push(c);
            if !formattable.is_empty() {
                formattable.remove(0);
            }
        } else if c == ',' && top(&formattable) {
            result.push_str(", ");
            continue;
        } else if c == ' ' && top(&formattable) && result.ends_with(' ') {
            continue;
        } else if matches!(c, '+' | '*' | '/' | '-') && top(&formattable) {
            let trimmed = result.trim_end();
            let tc: Vec<char> = trimmed.chars().collect();
            let prev = tc.last().copied().unwrap_or('\0');
            let prev_prev = if tc.len() >= 2 {
                tc[tc.len() - 2]
            } else {
                '\0'
            };
            let next = at(i as isize + 1);
            // An exponent's sign, an operator after another, or one opening a group or an argument: as written.
            if ((prev == 'e' || prev == 'E') && prev_prev.is_ascii_digit())
                || matches!(prev, '+' | '*' | '/' | '-' | '(' | ',')
            {
                result.push(c);
                continue;
            } else if at(i as isize - 1) == ' ' {
                result.push(c);
                result.push(' ');
            } else if prev.is_ascii_digit()
                || next.is_ascii_digit()
                || prev == ')'
                || next == '('
                || matches!(next, '+' | '*' | '/' | '-')
                || (last_value_pos.is_some() && last_value_pos == i.checked_sub(1))
            {
                result.push(' ');
                result.push(c);
                result.push(' ');
            } else {
                result.push(c);
            }
        } else {
            result.push(c);
        }
    }
    result
}

/// Splits a dimension into its number and unit: `64rem` gives `(64, "rem")`.
pub fn dimension(input: &str) -> Option<(f64, Option<String>)> {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^([-+]?(?:[0-9]*\.)?[0-9]+)([a-z]+|%)?$").unwrap());
    let c = RE.captures(input)?;
    let v = js_number(&c[1]);
    if v.is_nan() {
        return None;
    }
    Some((v, c.get(2).map(|m| m.as_str().to_string())))
}

/// Breakpoints by unit (or function), then by value.
pub fn compare_breakpoints(a: &str, z: &str, asc: bool) -> i32 {
    if a == z {
        return 0;
    }
    static DIGITS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[0-9.]+").unwrap());
    let bucket = |s: &str| match s.find('(') {
        None => DIGITS.replace_all(s, "").into_owned(),
        Some(i) => s[..i].to_string(),
    };
    let (ab, zb) = (bucket(a), bucket(z));
    let by_bucket = if ab == zb {
        0.0
    } else if ab < zb {
        -1.0
    } else {
        1.0
    };
    let order = if by_bucket != 0.0 {
        by_bucket
    } else {
        match (js_parse_int(a), js_parse_int(z)) {
            (Some(x), Some(y)) => {
                if asc {
                    x - y
                } else {
                    y - x
                }
            }
            _ => f64::NAN,
        }
    };
    if order.is_nan() {
        return if a < z { -1 } else { 1 };
    }
    order.signum() as i32 * if order == 0.0 { 0 } else { 1 }
}

/// Returns the `--name`s inside a value's `var()`s.
pub fn extract_used_variables(raw: &str) -> Vec<String> {
    let mut out = Vec::new();
    fn find(nodes: &[V], out: &mut Vec<String>) {
        for n in nodes {
            if let V::Func(name, children) = n {
                if name == "var" {
                    collect(children, out);
                } else {
                    find(children, out);
                }
            }
        }
    }
    fn collect(nodes: &[V], out: &mut Vec<String>) {
        for n in nodes {
            match n {
                V::Word(w) if w.starts_with("--") => out.push(w.clone()),
                V::Func(_, children) => collect(children, out),
                _ => {}
            }
        }
    }
    find(&value::parse(raw), &mut out);
    out
}

/// Expands `{a,b}` and `{1..3}`.
pub fn expand(pattern: &str) -> Result<Vec<String>, String> {
    let Some(index) = pattern.find('{') else {
        return Ok(vec![pattern.to_string()]);
    };
    let pre = &pattern[..index];
    let rest = &pattern[index..];
    let mut depth = 0;
    let mut end: Option<usize> = rest.rfind('}');
    for (i, c) in rest.char_indices() {
        if c == '{' {
            depth += 1;
        } else if c == '}' {
            depth -= 1;
            if depth == 0 {
                end = Some(i);
                break;
            }
        }
    }
    let Some(end) = end else {
        return Err(format!("The pattern `{pattern}` is not balanced."));
    };
    let inside = &rest[1..end];
    let post = &rest[end + 1..];
    static RANGE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(-?[0-9]+)\.\.(-?[0-9]+)(?:\.\.(-?[0-9]+))?$").unwrap());
    let parts: Vec<String> = if let Some(c) = RANGE.captures(inside) {
        let start: i64 = c[1].parse().unwrap_or(0);
        let stop: i64 = c[2].parse().unwrap_or(0);
        let mut step: i64 = match c.get(3) {
            Some(s) => s.as_str().parse().unwrap_or(1),
            None => {
                if start <= stop {
                    1
                } else {
                    -1
                }
            }
        };
        if step == 0 {
            return Err("Step cannot be zero in sequence expansion.".into());
        }
        let increasing = start < stop;
        if increasing && step < 0 {
            step = -step;
        }
        if !increasing && step > 0 {
            step = -step;
        }
        let mut out = Vec::new();
        let mut i = start;
        while if increasing { i <= stop } else { i >= stop } {
            out.push(i.to_string());
            i += step;
        }
        out
    } else {
        segment(inside, ',')
    };
    let mut expanded = Vec::new();
    for p in parts {
        expanded.extend(expand(&p)?);
    }
    let tails = expand(post)?;
    let mut result = Vec::new();
    for tail in &tails {
        for part in &expanded {
            result.push(format!("{pre}{part}{tail}"));
        }
    }
    Ok(result)
}

/// Keys in an order where each comes after what it depends on.
pub fn topological_sort(
    graph: &indexmap::IndexMap<String, Vec<String>>,
) -> Result<Vec<String>, (Vec<String>, String)> {
    use std::collections::HashSet;
    fn visit(
        node: &str,
        graph: &indexmap::IndexMap<String, Vec<String>>,
        seen: &mut HashSet<String>,
        wip: &mut HashSet<String>,
        path: &mut Vec<String>,
        sorted: &mut Vec<String>,
    ) -> Result<(), (Vec<String>, String)> {
        let Some(deps) = graph.get(node) else {
            return Ok(());
        };
        if seen.contains(node) {
            return Ok(());
        }
        if wip.contains(node) {
            return Err((path.clone(), node.to_string()));
        }
        wip.insert(node.to_string());
        for d in deps {
            path.push(node.to_string());
            visit(d, graph, seen, wip, path, sorted)?;
            path.pop();
        }
        seen.insert(node.to_string());
        wip.remove(node);
        sorted.push(node.to_string());
        Ok(())
    }
    let (mut seen, mut wip, mut sorted) = (HashSet::new(), HashSet::new(), Vec::new());
    for k in graph.keys() {
        visit(k, graph, &mut seen, &mut wip, &mut Vec::new(), &mut sorted)?;
    }
    Ok(sorted)
}

// ------------------------------------------------------------------ data types

const NAMED_COLORS: &[&str] = &[
    "black",
    "silver",
    "gray",
    "white",
    "maroon",
    "red",
    "purple",
    "fuchsia",
    "green",
    "lime",
    "olive",
    "yellow",
    "navy",
    "blue",
    "teal",
    "aqua",
    "aliceblue",
    "antiquewhite",
    "aquamarine",
    "azure",
    "beige",
    "bisque",
    "blanchedalmond",
    "blueviolet",
    "brown",
    "burlywood",
    "cadetblue",
    "chartreuse",
    "chocolate",
    "coral",
    "cornflowerblue",
    "cornsilk",
    "crimson",
    "cyan",
    "darkblue",
    "darkcyan",
    "darkgoldenrod",
    "darkgray",
    "darkgreen",
    "darkgrey",
    "darkkhaki",
    "darkmagenta",
    "darkolivegreen",
    "darkorange",
    "darkorchid",
    "darkred",
    "darksalmon",
    "darkseagreen",
    "darkslateblue",
    "darkslategray",
    "darkslategrey",
    "darkturquoise",
    "darkviolet",
    "deeppink",
    "deepskyblue",
    "dimgray",
    "dimgrey",
    "dodgerblue",
    "firebrick",
    "floralwhite",
    "forestgreen",
    "gainsboro",
    "ghostwhite",
    "gold",
    "goldenrod",
    "greenyellow",
    "grey",
    "honeydew",
    "hotpink",
    "indianred",
    "indigo",
    "ivory",
    "khaki",
    "lavender",
    "lavenderblush",
    "lawngreen",
    "lemonchiffon",
    "lightblue",
    "lightcoral",
    "lightcyan",
    "lightgoldenrodyellow",
    "lightgray",
    "lightgreen",
    "lightgrey",
    "lightpink",
    "lightsalmon",
    "lightseagreen",
    "lightskyblue",
    "lightslategray",
    "lightslategrey",
    "lightsteelblue",
    "lightyellow",
    "limegreen",
    "linen",
    "magenta",
    "mediumaquamarine",
    "mediumblue",
    "mediumorchid",
    "mediumpurple",
    "mediumseagreen",
    "mediumslateblue",
    "mediumspringgreen",
    "mediumturquoise",
    "mediumvioletred",
    "midnightblue",
    "mintcream",
    "mistyrose",
    "moccasin",
    "navajowhite",
    "oldlace",
    "olivedrab",
    "orange",
    "orangered",
    "orchid",
    "palegoldenrod",
    "palegreen",
    "paleturquoise",
    "palevioletred",
    "papayawhip",
    "peachpuff",
    "peru",
    "pink",
    "plum",
    "powderblue",
    "rebeccapurple",
    "rosybrown",
    "royalblue",
    "saddlebrown",
    "salmon",
    "sandybrown",
    "seagreen",
    "seashell",
    "sienna",
    "skyblue",
    "slateblue",
    "slategray",
    "slategrey",
    "snow",
    "springgreen",
    "steelblue",
    "tan",
    "thistle",
    "tomato",
    "turquoise",
    "violet",
    "wheat",
    "whitesmoke",
    "yellowgreen",
    "transparent",
    "currentcolor",
    "canvas",
    "canvastext",
    "linktext",
    "visitedtext",
    "activetext",
    "buttonface",
    "buttontext",
    "buttonborder",
    "field",
    "fieldtext",
    "highlight",
    "highlighttext",
    "selecteditem",
    "selecteditemtext",
    "mark",
    "marktext",
    "graytext",
    "accentcolor",
    "accentcolortext",
];

pub fn is_named_color(value: &str) -> bool {
    NAMED_COLORS.contains(&value.to_lowercase().as_str())
}

pub fn is_color(value: &str) -> bool {
    static FN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^(rgba?|hsla?|hwb|color|(ok)?(lab|lch)|light-dark|color-mix|--alpha)\(")
            .unwrap()
    });
    value.starts_with('#') || FN.is_match(value) || is_named_color(value)
}

const NUM: &str = r"[+-]?[0-9]*\.?[0-9]+(?:[eE][+-]?[0-9]+)?";

fn re(pattern: String) -> Regex {
    Regex::new(&pattern).unwrap()
}

fn is_url(v: &str) -> bool {
    static R: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?s)^url\(.*\)$").unwrap());
    R.is_match(v)
}

fn is_number(v: &str) -> bool {
    static R: LazyLock<Regex> = LazyLock::new(|| re(format!("^{NUM}$")));
    R.is_match(v) || has_math_fn(v)
}

fn is_percentage(v: &str) -> bool {
    static R: LazyLock<Regex> = LazyLock::new(|| re(format!("^{NUM}%$")));
    R.is_match(v) || has_math_fn(v)
}

fn is_fraction(v: &str) -> bool {
    static R: LazyLock<Regex> = LazyLock::new(|| re(format!(r"^{NUM}\s*/\s*{NUM}$")));
    R.is_match(v) || has_math_fn(v)
}

const LENGTH_UNITS: &str = "cm|mm|Q|in|pc|pt|px|em|ex|ch|rem|lh|rlh|vw|vh|vmin|vmax|vb|vi|svw|svh|lvw|lvh|dvw|dvh|cqw|cqh|cqi|cqb|cqmin|cqmax";

pub fn is_length(v: &str) -> bool {
    static R: LazyLock<Regex> = LazyLock::new(|| re(format!("^{NUM}({LENGTH_UNITS})$")));
    static F: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(--spacing)\(").unwrap());
    R.is_match(v) || F.is_match(v) || has_math_fn(v)
}

fn is_line_width(v: &str) -> bool {
    segment(v, ' ')
        .iter()
        .all(|p| is_length(p) || is_number(p) || p == "thin" || p == "medium" || p == "thick")
}

fn is_image(v: &str) -> bool {
    static IMG: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(?:element|image|cross-fade|image-set)\(").unwrap());
    static GRAD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(repeating-)?(conic|linear|radial)-gradient\(").unwrap());
    let mut count = 0;
    for part in segment(v, ',') {
        if part.starts_with("var(") {
            continue;
        }
        if is_url(&part) || GRAD.is_match(&part) || IMG.is_match(&part) {
            count += 1;
            continue;
        }
        return false;
    }
    count > 0
}

fn is_generic_name(v: &str) -> bool {
    matches!(
        v,
        "serif"
            | "sans-serif"
            | "monospace"
            | "cursive"
            | "fantasy"
            | "system-ui"
            | "ui-serif"
            | "ui-sans-serif"
            | "ui-monospace"
            | "ui-rounded"
            | "math"
            | "emoji"
            | "fangsong"
    )
}

fn is_family_name(v: &str) -> bool {
    let mut count = 0;
    for part in segment(v, ',') {
        if part.as_bytes().first().is_some_and(|c| c.is_ascii_digit()) {
            return false;
        }
        if part.starts_with("var(") {
            continue;
        }
        count += 1;
    }
    count > 0
}

fn is_absolute_size(v: &str) -> bool {
    matches!(
        v,
        "xx-small"
            | "x-small"
            | "small"
            | "medium"
            | "large"
            | "x-large"
            | "xx-large"
            | "xxx-large"
    )
}

fn is_relative_size(v: &str) -> bool {
    v == "larger" || v == "smaller"
}

fn is_background_position(v: &str) -> bool {
    let mut count = 0;
    for part in segment(v, ' ') {
        if matches!(
            part.as_str(),
            "center" | "top" | "right" | "bottom" | "left"
        ) {
            count += 1;
            continue;
        }
        if part.starts_with("var(") {
            continue;
        }
        if is_length(&part) || is_percentage(&part) {
            count += 1;
            continue;
        }
        return false;
    }
    count > 0
}

fn is_background_size(v: &str) -> bool {
    let mut count = 0;
    for size in segment(v, ',') {
        if size == "cover" || size == "contain" {
            count += 1;
            continue;
        }
        let values = segment(&size, ' ');
        if values.len() != 1 && values.len() != 2 {
            return false;
        }
        if values
            .iter()
            .all(|v| v == "auto" || is_length(v) || is_percentage(v))
        {
            count += 1;
            continue;
        }
    }
    count > 0
}

fn is_angle(v: &str) -> bool {
    static R: LazyLock<Regex> = LazyLock::new(|| re(format!("^{NUM}(deg|rad|grad|turn)$")));
    R.is_match(v)
}

fn is_vector(v: &str) -> bool {
    static R: LazyLock<Regex> = LazyLock::new(|| re(format!("^{NUM} +{NUM} +{NUM}$")));
    R.is_match(v)
}

/// Returns the first of `types` that `value` is, by CSS's syntax rules.
pub fn infer_data_type(value: &str, types: &[&str]) -> Option<String> {
    if value.starts_with("var(") {
        return None;
    }
    for t in types {
        let ok = match *t {
            "color" => is_color(value),
            "length" => is_length(value),
            "percentage" => is_percentage(value),
            "ratio" => is_fraction(value),
            "number" => is_number(value),
            "integer" => is_positive_integer(value),
            "url" => is_url(value),
            "position" => is_background_position(value),
            "bg-size" => is_background_size(value),
            "line-width" => is_line_width(value),
            "image" => is_image(value),
            "family-name" => is_family_name(value),
            "generic-name" => is_generic_name(value),
            "absolute-size" => is_absolute_size(value),
            "relative-size" => is_relative_size(value),
            "angle" => is_angle(value),
            "vector" => is_vector(value),
            _ => false,
        };
        if ok {
            return Some(t.to_string());
        }
    }
    None
}

/// Replaces the colours in a shadow value, or adds one where a layer has none.
pub fn replace_shadow_colors(input: &str, replacement: &dyn Fn(&str) -> String) -> String {
    static LENGTH: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?s)^-?([0-9]+|\.[0-9]+)(.*?)$").unwrap());
    const KEYWORDS: &[&str] = &["inset", "inherit", "initial", "revert", "unset"];
    const LENGTH_FUNCTIONS: &[&str] = &["calc", "clamp", "max", "min", "--spacing"];
    const COLOR_FUNCTIONS: &[&str] = &[
        "color",
        "color-mix",
        "contrast-color",
        "device-cmyk",
        "hsl",
        "hsla",
        "hwb",
        "lab",
        "lch",
        "light-dark",
        "oklab",
        "oklch",
        "rgb",
        "rgba",
        "--alpha",
    ];
    let replace_ast = |node: &V| -> Vec<V> {
        value::parse(&replacement(&value::to_css(std::slice::from_ref(node))))
    };

    let shadows: Vec<String> = segment(input, ',')
        .into_iter()
        .map(|shadow| {
            let shadow = shadow.trim().to_string();
            let mut ast = value::parse(&shadow);
            let mut unknown: Option<V> = None;
            let mut unknowns = 0;
            let mut lengths = 0;
            let mut replaced = false;
            value::walk(&mut ast, &mut |node| match node {
                V::Word(w) => {
                    let lower = w.to_lowercase();
                    if KEYWORDS.contains(&lower.as_str()) {
                        return value::Walk::Continue;
                    }
                    if LENGTH.is_match(&lower) {
                        lengths += 1;
                        return value::Walk::Continue;
                    }
                    if w.starts_with('#') || is_named_color(w) {
                        replaced = true;
                        return value::Walk::ReplaceStop(replace_ast(node));
                    }
                    unknown = Some(node.clone());
                    unknowns += 1;
                    value::Walk::Continue
                }
                V::Func(name, _) => {
                    let lower = name.to_lowercase();
                    if COLOR_FUNCTIONS.contains(&lower.as_str()) {
                        replaced = true;
                        return value::Walk::ReplaceStop(replace_ast(node));
                    }
                    if LENGTH_FUNCTIONS.contains(&lower.as_str()) {
                        lengths += 1;
                        return value::Walk::Skip;
                    }
                    unknown = Some(node.clone());
                    unknowns += 1;
                    value::Walk::Skip
                }
                V::Sep(_) => value::Walk::Continue,
            });
            if replaced {
                return value::to_css(&ast);
            }
            if lengths < 2 {
                return shadow;
            }
            if unknowns == 0 {
                return format!("{shadow} {}", replacement("currentcolor"));
            }
            if unknowns == 1 {
                // The one left over, found at the top level by what it is.
                let target = unknown.unwrap();
                if let Some(i) = ast.iter().position(|n| *n == target) {
                    let with = replace_ast(&ast[i]);
                    ast.splice(i..i + 1, with);
                    replaced = true;
                }
            }
            if replaced {
                value::to_css(&ast)
            } else {
                shadow
            }
        })
        .collect();
    shadows.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_print_as_javascript_prints_them() {
        assert_eq!(js_num_str(50.0), "50");
        assert_eq!(js_num_str(0.5 * 100.0), "50");
        assert_eq!(js_num_str(0.07 * 100.0), "7.000000000000001");
        assert_eq!(js_num_str(1e21), "1e+21");
        assert_eq!(js_num_str(1e-7), "1e-7");
        assert_eq!(js_num_str(0.000001), "0.000001");
        assert_eq!(js_num_str(-2.5), "-2.5");
        assert!(is_positive_integer("12"));
        assert!(!is_positive_integer("012"));
        assert!(is_valid_spacing_multiplier("2.5"));
        assert!(!is_valid_spacing_multiplier("2.50"));
    }

    #[test]
    fn math_operators_get_their_spaces() {
        assert_eq!(
            decode_arbitrary_value("calc(100%-1rem)"),
            "calc(100% - 1rem)"
        );
        assert_eq!(
            decode_arbitrary_value("var(--a_b,1px_2px)"),
            "var(--a_b,1px 2px)"
        );
        assert_eq!(
            add_whitespace_around_math_operators("calc(var(--spacing)*-1)"),
            "calc(var(--spacing) * -1)"
        );
    }
}
