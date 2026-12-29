//! Tailwind's CSS functions (`css-functions.ts`): `--alpha()`, `--spacing()`, `--theme()` and `theme()`.

use super::design::DesignSystem;
use super::utilities::with_alpha;
use super::utils::{dimension, segment};
use super::value::{self, V};
use crate::css::{self, Node, Walk};

fn invokes(value: &str) -> bool {
    // Most values call nothing: one look for a parenthesis spares the three searches.
    value.contains('(')
        && (value.contains("--alpha(") || value.contains("--spacing(") || value.contains("theme("))
}

/// Works out the functions in declarations and conditional at-rules, and returns whether there were any.
pub fn substitute_functions(ast: &mut Vec<Node>, ds: &DesignSystem) -> Result<bool, String> {
    let mut used = false;
    let mut error = None;
    css::visit(ast, &mut |node| {
        match node {
            Node::Decl { value: Some(v), .. } if invokes(v) => {
                used = true;
                match substitute_in_value(v, false, ds) {
                    Ok(n) => *v = n,
                    Err(e) => {
                        error = Some(e);
                        return Walk::Stop;
                    }
                }
            }
            Node::AtRule { name, params, .. }
                if matches!(
                    name.as_str(),
                    "@media" | "@custom-media" | "@container" | "@supports"
                ) && invokes(params) =>
            {
                used = true;
                match substitute_in_value(params, true, ds) {
                    Ok(n) => *params = n,
                    Err(e) => {
                        error = Some(e);
                        return Walk::Stop;
                    }
                }
            }
            _ => {}
        }
        Walk::Continue
    });
    match error {
        Some(e) => Err(e),
        None => Ok(used),
    }
}

pub fn substitute_in_value(
    input: &str,
    at_rule: bool,
    ds: &DesignSystem,
) -> Result<String, String> {
    let mut ast = value::parse(input);
    let mut error = None;
    value::walk(&mut ast, &mut |node| {
        let V::Func(name, nodes) = node else {
            return value::Walk::Continue;
        };
        if !matches!(name.as_str(), "--alpha" | "--spacing" | "--theme" | "theme") {
            return value::Walk::Continue;
        }
        let args: Vec<String> = segment(value::to_css(nodes).trim(), ',')
            .into_iter()
            .map(|a| a.trim().to_string())
            .collect();
        let result = match name.as_str() {
            "--alpha" => alpha(&args),
            "--spacing" => spacing(&args, ds),
            "--theme" => theme(&args, at_rule, ds),
            _ => legacy_theme(&args, ds),
        };
        match result {
            Ok(r) => value::Walk::Replace(value::parse(&r)),
            Err(e) => {
                error = Some(e);
                value::Walk::Stop
            }
        }
    });
    match error {
        Some(e) => Err(e),
        None => Ok(value::to_css(&ast)),
    }
}

fn alpha(args: &[String]) -> Result<String, String> {
    let parts: Vec<String> = segment(&args[0], '/')
        .into_iter()
        .map(|v| v.trim().to_string())
        .collect();
    let color = parts.first().cloned().unwrap_or_default();
    let alpha = parts.get(1).cloned().unwrap_or_default();
    if color.is_empty() || alpha.is_empty() {
        return Err(format!(
            "The --alpha(…) function requires a color and an alpha value, e.g.: `--alpha({} / {})`",
            if color.is_empty() {
                "var(--my-color)"
            } else {
                &color
            },
            if alpha.is_empty() { "50%" } else { &alpha }
        ));
    }
    if args.len() > 1 {
        return Err(format!(
            "The --alpha(…) function only accepts one argument, e.g.: `--alpha({color} / {alpha})`"
        ));
    }
    Ok(with_alpha(&color, &alpha))
}

fn spacing(args: &[String], ds: &DesignSystem) -> Result<String, String> {
    let value = &args[0];
    if value.is_empty() {
        return Err("The --spacing(…) function requires an argument, but received none.".into());
    }
    if args.len() > 1 {
        return Err(format!(
            "The --spacing(…) function only accepts a single argument, but received {}.",
            args.len()
        ));
    }
    let Some(multiplier) = ds.theme.resolve(None, &["--spacing"], 0) else {
        return Err("The --spacing(…) function requires that the `--spacing` theme variable exists, but it was not found.".into());
    };
    if let Some((n, _)) = dimension(value) {
        if n == 0.0 {
            return Ok("0px".into());
        }
        if n == 1.0 {
            return Ok(multiplier);
        }
    }
    Ok(format!("calc({multiplier} * {value})"))
}

fn theme(args: &[String], at_rule: bool, ds: &DesignSystem) -> Result<String, String> {
    let mut path = args[0].clone();
    let fallback = &args[1..];
    if !path.starts_with("--") {
        return Err(
            "The --theme(…) function can only be used with CSS variables from your theme.".into(),
        );
    }
    let mut inline = false;
    if path.ends_with(" inline") {
        inline = true;
        path.truncate(path.len() - 7);
    }
    if at_rule {
        inline = true;
    }
    let Some(resolved) = ds
        .resolve_theme_value(&path, inline)
        .filter(|v| !v.is_empty())
    else {
        if !fallback.is_empty() {
            return Ok(fallback.join(", "));
        }
        return Err(format!(
            "Could not resolve value for theme function: `theme({path})`. Consider checking if the variable name is correct or provide a fallback value to silence this error."
        ));
    };
    if fallback.is_empty() {
        return Ok(resolved);
    }
    let joined = fallback.join(", ");
    if joined == "initial" {
        return Ok(resolved);
    }
    if resolved == "initial" {
        return Ok(joined);
    }
    if resolved.starts_with("var(")
        || resolved.starts_with("theme(")
        || resolved.starts_with("--theme(")
    {
        let mut ast = value::parse(&resolved);
        value::walk(&mut ast, &mut |node| {
            let V::Func(name, nodes) = node else {
                return value::Walk::Continue;
            };
            if name != "var" && name != "theme" && name != "--theme" {
                return value::Walk::Continue;
            }
            if nodes.len() == 1 {
                nodes.push(V::Word(format!(", {joined}")));
            } else if let Some(V::Word(last)) = nodes.last_mut()
                && last == "initial"
            {
                *last = joined.clone();
            }
            value::Walk::Continue
        });
        return Ok(value::to_css(&ast));
    }
    Ok(resolved)
}

fn unquote(value: &str) -> String {
    let Some(q) = value.chars().next().filter(|c| *c == '\'' || *c == '"') else {
        return value.to_string();
    };
    let chars: Vec<char> = value.chars().collect();
    let mut out = String::new();
    let mut i = 1;
    while i + 1 < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1).copied();
        if c == '\\' && (next == Some(q) || next == Some('\\')) {
            out.push(next.unwrap());
            i += 2;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

fn legacy_theme(args: &[String], ds: &DesignSystem) -> Result<String, String> {
    let path = unquote(&args[0]);
    let fallback = &args[1..];
    let resolved = if path.starts_with("--") {
        ds.resolve_theme_value(&path, true)
    } else {
        super::compat::resolve_theme_value(ds, &path)
    };
    let resolved = resolved.filter(|v| !v.is_empty());
    match resolved {
        Some(r) => Ok(r),
        None if !fallback.is_empty() => Ok(fallback.join(", ")),
        None => Err(format!(
            "Could not resolve value for theme function: `theme({path})`. Consider checking if the path is correct or provide a fallback value to silence this error."
        )),
    }
}
