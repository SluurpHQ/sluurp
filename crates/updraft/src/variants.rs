//! What a variant does to a rule.
//!
//! A variant either wraps the rule in an at-rule (`md:`, `dark:` under a
//! media query) or rewrites its selector (`hover:`, `data-[state=open]:`,
//! `[&>svg]:`). Most are the second, and the second is where the subtlety is:
//! `group-hover:` moves the condition onto an *ancestor*, and `[&_svg]:`
//! substitutes the rule's own selector into an arbitrary one.

use super::theme::SCREENS;

/// How one variant changes the rule it is applied to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Variant {
    /// Wrap in `@media (min-width: …)`, ordered so wider wins.
    Screen { min_width: String },
    /// Wrap in "below a breakpoint", ordered with the breakpoints so it
    /// comes after — and wins over — the unconditional style it overrides.
    MaxScreen { min_width: String },
    /// Wrap in a non-breakpoint at-rule, such as `motion-reduce`.
    AtRule(String),
    /// Wrap in an at-rule placed by `rank` like a breakpoint: `max-[600px]:`.
    Ranked { rule: String, rank: usize },
    /// Append to the selector: `&:hover`, `&[data-state="open"]`.
    Suffix(String),
    /// Replace the selector, with `&` standing for it: `& > svg`.
    Template(String),
    /// Several, in order: a `@custom-variant` block.
    Chain(Vec<Variant>),
    /// Several ways, each its own rule: a block with more than one `@slot`.
    Parallel(Vec<Vec<Variant>>),
}

thread_local! {
    static DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Resolves a variant used inside another's definition: hover with its media query, as when it is used. A circle of
/// definitions is no variant.
fn nested(name: &str) -> Option<Variant> {
    let depth = DEPTH.with(|d| d.get());
    if depth > 16 {
        return None;
    }
    DEPTH.with(|d| d.set(depth + 1));
    let v = resolve(name);
    DEPTH.with(|d| d.set(depth));
    let v = v?;
    if name == "hover" && super::custom::variant(name).is_none() {
        return Some(Variant::Chain(vec![
            Variant::AtRule("@media (hover: hover)".into()),
            v,
        ]));
    }
    Some(v)
}

/// Resolves one variant, or `None` if `name` is not one.
pub fn resolve(name: &str) -> Option<Variant> {
    // An arbitrary variant is a selector with `&` in it: `[&>svg]`,
    // `[&_[cmdk-item]]`. Underscores are spaces, as everywhere else.
    if let Some(inner) = name.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
        let selector = super::theme::arbitrary(&format!("[{inner}]"))?;
        // An at-rule, as Tailwind reads one: `[@media(hover:hover)]` is `@media (hover:hover)`,
        // `[@supports(display:grid)]` is `@supports (display:grid)`.
        if let Some(rule) = selector.strip_prefix('@') {
            let name: String = rule
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || *c == '-')
                .collect();
            let condition = rule[name.len()..].trim_start();
            return Some(Variant::AtRule(format!("@{name} {condition}")));
        }
        if !selector.contains('&') {
            // A selector without `&` (`*:[svg]:row-span-2`, shadcn's Alert) is what the element must also be, as
            // Tailwind reads it: `&:is(svg)`.
            return Some(Variant::Suffix(format!(":is({selector})")));
        }
        return Some(Variant::Template(selector));
    }

    // A container query: `@lg/main:flex`, `@[540px]/card:hidden`.
    //
    // The difference from a breakpoint is the thing that makes it worth
    // having: a breakpoint asks how wide the *window* is, and a container
    // query asks how wide the element's own container is. A card in a
    // sidebar and the same card in a page body can then lay themselves out
    // differently without either knowing where it is, which is the whole
    // problem a component library has and cannot otherwise solve.
    if let Some(rest) = name.strip_prefix('@') {
        let (below, rest) = match rest.strip_prefix("max-") {
            Some(r) => (true, r),
            None => (false, rest.strip_prefix("min-").unwrap_or(rest)),
        };
        let (size, container) = match rest.split_once('/') {
            Some((size, container)) => (size, Some(container)),
            None => (rest, None),
        };
        let width = super::theme::container_size(size)?;
        let scope = match container {
            Some(name) => format!("{name} "),
            None => String::new(),
        };
        // Ranked by width like a breakpoint, so it follows — and overrides —
        // the plain rule, and a wider one follows a narrower.
        if below {
            return Some(Variant::Ranked {
                rank: max_rank(&width),
                rule: format!("@container {scope}not (min-width: {width})"),
            });
        }
        return Some(Variant::Ranked {
            rank: min_rank(&width),
            rule: format!("@container {scope}(min-width: {width})"),
        });
    }

    // A variant of the app's own (`@custom-variant`): an at-rule, or a
    // selector with `&` in it.
    if let Some(template) = super::custom::variant(name) {
        let step = |t: &str| -> Variant {
            if t.starts_with('@') {
                Variant::AtRule(t.to_string())
            } else if t.contains('&') {
                Variant::Template(t.to_string())
            } else {
                Variant::Suffix(t.to_string())
            }
        };
        // A block's steps, nested: a rule without `&` is inside the one before;
        // ways apart (`\n||\n`) are rules apart.
        // `@variant hover { … }` inside: that variant's own steps, as it is when used.
        let chain = |way: &str| -> Option<Vec<Variant>> {
            way.lines()
                .map(|t| match t.strip_prefix("@variant ") {
                    Some(n) => nested(n.trim()),
                    None if t.starts_with('@') || t.contains('&') => Some(step(t)),
                    None => Some(Variant::Template(format!("& {t}"))),
                })
                .collect()
        };
        if template.contains("\n||\n") {
            return Some(Variant::Parallel(
                template.split("\n||\n").map(chain).collect::<Option<_>>()?,
            ));
        }
        if template.contains('\n') || template.starts_with("@variant ") {
            return Some(Variant::Chain(chain(&template)?));
        }
        return Some(step(&template));
    }

    // A breakpoint of the app's own (`--breakpoint-3xl` in `@theme`),
    // after the built-in ones; and any width, `min-[900px]:`, `max-[600px]:`.
    if let Some((_, width)) = super::custom::breakpoints().iter().find(|(n, _)| n == name) {
        return Some(Variant::Screen {
            min_width: width.clone(),
        });
    }
    // Ranked by their width like the named ones, so that `min-[996px]:` comes
    // after the plain rule it overrides — and after `md:` — rather than
    // wherever its utility's family happens to fall.
    if let Some(width) = name.strip_prefix("min-").and_then(super::theme::arbitrary) {
        return Some(Variant::Screen { min_width: width });
    }
    if let Some(width) = name.strip_prefix("max-").and_then(super::theme::arbitrary) {
        return Some(Variant::MaxScreen { min_width: width });
    }
    if let Some(width) = name.strip_prefix("min-").and_then(|n| {
        super::theme::breakpoints()
            .into_iter()
            .find(|(b, _)| b == n)
    }) {
        return Some(Variant::Screen { min_width: width.1 });
    }

    if let Some((_, width)) = SCREENS.iter().find(|(s, _)| *s == name) {
        return Some(Variant::Screen {
            min_width: (*width).to_string(),
        });
    }

    // `max-md:` — below a breakpoint rather than from it: what a phone gets
    // and a desk does not, without undoing a desk's style for the phone.
    // Written as Tailwind writes it, the exact complement of `md:`.
    if let Some(screen) = name.strip_prefix("max-")
        && let Some((_, width)) = SCREENS.iter().find(|(s, _)| *s == screen)
    {
        return Some(Variant::MaxScreen {
            min_width: (*width).to_string(),
        });
    }

    // The system's preference, as in Tailwind; an app or the kit that switches
    // by hand says so with `@custom-variant dark`.
    if name == "dark" {
        return Some(Variant::AtRule(
            "@media (prefers-color-scheme: dark)".into(),
        ));
    }

    // Direction is a property of an ancestor, so it reads as one.
    match name {
        // Every direct child, which Tailwind writes `*:` and component kits use to
        // reach into markup it does not own.
        "*" => return Some(Variant::Template("& > *".into())),
        "**" => return Some(Variant::Template("& *".into())),
        _ => {}
    }

    match name {
        "motion-reduce" => {
            return Some(Variant::AtRule(
                "@media (prefers-reduced-motion: reduce)".into(),
            ));
        }
        "motion-safe" => {
            return Some(Variant::AtRule(
                "@media (prefers-reduced-motion: no-preference)".into(),
            ));
        }
        "print" => return Some(Variant::AtRule("@media print".into())),
        "forced-colors" => return Some(Variant::AtRule("@media (forced-colors: active)".into())),
        "not-forced-colors" => {
            return Some(Variant::AtRule(
                "@media not all and (forced-colors: active)".into(),
            ));
        }
        "inverted-colors" => {
            return Some(Variant::AtRule("@media (inverted-colors: inverted)".into()));
        }
        "contrast-more" => return Some(Variant::AtRule("@media (prefers-contrast: more)".into())),
        "contrast-less" => return Some(Variant::AtRule("@media (prefers-contrast: less)".into())),
        "portrait" => return Some(Variant::AtRule("@media (orientation: portrait)".into())),
        "landscape" => return Some(Variant::AtRule("@media (orientation: landscape)".into())),
        "noscript" => return Some(Variant::AtRule("@media (scripting: none)".into())),
        "starting" => return Some(Variant::AtRule("@starting-style".into())),
        "pointer-fine" => return Some(Variant::AtRule("@media (pointer: fine)".into())),
        "pointer-coarse" => return Some(Variant::AtRule("@media (pointer: coarse)".into())),
        "pointer-none" => return Some(Variant::AtRule("@media (pointer: none)".into())),
        "any-pointer-fine" => return Some(Variant::AtRule("@media (any-pointer: fine)".into())),
        "any-pointer-coarse" => {
            return Some(Variant::AtRule("@media (any-pointer: coarse)".into()));
        }
        "any-pointer-none" => return Some(Variant::AtRule("@media (any-pointer: none)".into())),
        "details-content" => return Some(Variant::Suffix("::details-content".into())),
        // On the element and on what is inside it, as Tailwind has them.
        "marker" => {
            return Some(Variant::Template(
                "& ::marker, &::marker, & ::-webkit-details-marker, &::-webkit-details-marker"
                    .into(),
            ));
        }
        "selection" => return Some(Variant::Template("& ::selection, &::selection".into())),
        "supports-backdrop-blur" => {
            return Some(Variant::AtRule(
                "@supports (backdrop-filter: blur(0))".into(),
            ));
        }
        _ => {}
    }

    // `supports-[display:grid]`, `supports-grid` (a property that is
    // there at all): what the browser can do.
    if let Some(tail) = name.strip_prefix("supports-") {
        // A condition written whole (`(a)_and_b`, `selector(…)`) is used as it is;
        // a property alone (`[--test]`, `grid`) asks whether it exists.
        let raw = tail.strip_prefix('[').and_then(|t| t.strip_suffix(']'));
        let is_function = |s: &str| {
            s.find('(').is_some_and(|i| {
                i > 0
                    && s[..i]
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '-')
            }) && s.ends_with(')')
        };
        let condition = match super::theme::arbitrary(tail) {
            _ if raw.is_some_and(|r| r.starts_with("--") && !r.contains(':')) => {
                format!("({}: var(--tw))", raw?)
            }
            Some(inner)
                if inner.starts_with('(') || is_function(&inner) || inner.starts_with("not(") =>
            {
                let c = inner.replace(")or(", ") or (").replace(")and(", ") and (");
                let c = match c.strip_prefix("not(") {
                    Some(rest) => format!("not ({rest}"),
                    None => c,
                };
                // `((a) or (b))` is `(a) or (b)`.
                let whole_pair =
                    c.starts_with("((") && unwrap_is(&format!(":is{c}")) != format!(":is{c}");
                if whole_pair {
                    c[1..c.len() - 1].to_string()
                } else {
                    c
                }
            }
            Some(inner) if inner.contains(':') => format!("({inner})"),
            Some(inner) => format!("({inner}: var(--tw))"),
            None if tail.chars().all(|c| c.is_ascii_lowercase() || c == '-') => {
                format!("({tail}: var(--tw))")
            }
            None => return None,
        };
        return Some(Variant::AtRule(format!("@supports {condition}")));
    }

    // `not-*`: the opposite of a state (`not-first`, `not-data-[open]`), or
    // of a condition: `not-print`, `not-supports-grid`, `not-[@media_print]`.
    if let Some(tail) = name.strip_prefix("not-") {
        if let Some(rule) = at_rule_of(tail) {
            return Some(Variant::AtRule(negate_at_rule(&rule)?));
        }
        // A condition under a query (`hover`, a block variant's `@media { &:hover }`)
        // is false where either is: two rules.
        let guarded = match (tail, super::custom::variant(tail)) {
            ("hover", _) => Some(("@media (hover: hover)".to_string(), ":hover".to_string())),
            (_, Some(t)) => t
                .split_once('\n')
                .filter(|(at, _)| at.starts_with('@') && !t.contains("||"))
                .and_then(|(at, sel)| {
                    let parts: Vec<String> = split_top(sel)
                        .iter()
                        .map(|p| p.strip_prefix('&').map(String::from))
                        .collect::<Option<_>>()?;
                    Some((at.to_string(), parts.join(", ")))
                }),
            _ => None,
        };
        if let Some((at, condition)) = guarded {
            return Some(Variant::Parallel(vec![
                vec![Variant::Suffix(format!(":not({condition})"))],
                vec![Variant::AtRule(negate_at_rule(&at)?)],
            ]));
        }
        let condition = condition_for(tail)?;
        // A pseudo-element is not a state; `not-before` is nothing.
        if condition.starts_with("::") || condition.is_empty() {
            return None;
        }
        return Some(Variant::Suffix(format!(
            ":not({})",
            as_list(tail, condition.trim_start_matches('&'))
        )));
    }

    // `in-*`: the condition is on *any* ancestor rather than on a marked
    // one. The difference from `group-*` is that nothing has to be labelled
    // — `in-data-[side=left]:cursor-w-resize` styles a handle by which side
    // of a layout it happens to be in, without the layout knowing it is
    // being asked.
    // (`in-range` is a state of its own.)
    if let Some(condition) = name
        .strip_prefix("in-")
        .filter(|_| name != "in-range")
        .and_then(in_condition)
    {
        // `:where()` so the ancestor contributes no specificity of its own,
        // which is what keeps `in-*` from quietly beating rules it should not.
        return Some(Variant::Template(format!(":where({condition}) &")));
    }

    // `group-*` and `peer-*`: the condition moves to an ancestor or a
    // sibling, and the rule's own element keeps no condition at all.
    for (prefix, join) in [("group-", " "), ("peer-", " ~ ")] {
        if let Some(tail) = name.strip_prefix(prefix) {
            let marker = if prefix == "group-" { "group" } else { "peer" };
            let marker = &match super::custom::prefix() {
                Some(p) => format!("{p}\\:{marker}"),
                None => marker.to_string(),
            };
            // A named group — `group-data-[x]/item` — so that nested groups
            // can be told apart, which is the only reason names exist.
            let (tail, label) = match tail.split_once('/') {
                Some((tail, label)) => (tail, Some(label)),
                None => (tail, None),
            };
            // `:where()`: the marker adds no specificity, as in Tailwind 4.
            let scope = match label {
                Some(label) if is_name(label) => format!(":where(.{marker}\\/{label})"),
                Some(_) => return None,
                None => format!(":where(.{marker})"),
            };
            // A block variant of the app's (`hocus { &:hover { @slot } &:focus { @slot } }`): each way's
            // condition on the marker, its at-rules kept.
            if let Some(t) = super::custom::variant(tail).filter(|t| t.contains('\n')) {
                let ways = t
                    .split("\n||\n")
                    .map(|way| {
                        way.lines()
                            .map(|l| {
                                if l.starts_with('@') {
                                    Some(Variant::AtRule(l.to_string()))
                                } else {
                                    let c = l.strip_prefix('&').filter(|c| !c.contains('&'))?;
                                    Some(Variant::Template(format!("{scope}{c}{join}&")))
                                }
                            })
                            .collect::<Option<Vec<_>>>()
                            // One condition a way: nested selectors are no condition for a marker.
                            .filter(|steps| {
                                steps
                                    .iter()
                                    .filter(|s| matches!(s, Variant::Template(_)))
                                    .count()
                                    == 1
                            })
                    })
                    .collect::<Option<Vec<_>>>()?;
                return Some(Variant::Parallel(ways));
            }
            let condition = condition_for(tail)?;
            if condition.starts_with("::") || condition.is_empty() {
                return None;
            }
            // `group-peer-focus/name`: the group is the one after the peer.
            if let Some(inner) = condition
                .strip_prefix(":is(")
                .filter(|_| tail.starts_with("group-") || tail.starts_with("peer-"))
                .and_then(|c| {
                    c.strip_suffix(" *)")
                        .or_else(|| c.strip_suffix(" ~ *)").map(|_| c))
                })
            {
                let (before, join2) = match inner.strip_suffix(" ~ *)") {
                    Some(b) => (b, " ~ "),
                    None => (inner, " "),
                };
                return Some(Variant::Template(format!(
                    ":is({before}{join2}{scope}){join}&"
                )));
            }
            // `group-hocus`: `:is(.g:hover, .g:focus) &`, the marker on each.
            let list = unwrap_is(&condition);
            if super::custom::variant(tail).is_some()
                && list != condition
                && split_top(list).len() > 1
            {
                let each: Vec<String> = split_top(list)
                    .iter()
                    .map(|c| format!("{scope}{c}"))
                    .collect();
                return Some(Variant::Template(format!(
                    ":is({}){join}&",
                    each.join(", ")
                )));
            }
            return Some(Variant::Template(format!("{scope}{condition}{join}&")));
        }
    }

    condition_for(name).map(Variant::Suffix)
}

/// Returns what `in-*` asks of an ancestor: `[p]` as `:is(p)`, a state as its condition.
fn in_condition(tail: &str) -> Option<String> {
    match super::theme::arbitrary(tail) {
        // A type selector is wrapped, as Tailwind writes it.
        Some(inner) if inner.starts_with(|c: char| c.is_ascii_alphabetic()) => {
            Some(format!(":is({inner})"))
        }
        Some(inner) if !inner.contains('&') && !inner.starts_with('@') => Some(inner),
        _ => condition_for(tail),
    }
}

/// Returns the at-rule a variant wraps in, if it is one: `print`, `md`, `[@media_print]`.
fn at_rule_of(name: &str) -> Option<String> {
    if let Some(inner) = super::theme::arbitrary(name) {
        // `@media(x)` is `@media (x)`.
        let name_end = inner.find(['(', ' ']).unwrap_or(inner.len());
        let spaced = format!("{} {}", &inner[..name_end], inner[name_end..].trim());
        return inner.starts_with('@').then_some(spaced);
    }
    match resolve(name)? {
        Variant::AtRule(rule) | Variant::Ranked { rule, .. } => Some(rule),
        Variant::Screen { min_width } => Some(format!("@media (min-width: {min_width})")),
        Variant::MaxScreen { min_width } => {
            Some(format!("@media not all and (min-width: {min_width})"))
        }
        _ => None,
    }
}

/// Negates an at-rule: `@media print` becomes `@media not print`, and `@media (x)` becomes `@media not all and (x)`.
fn negate_at_rule(rule: &str) -> Option<String> {
    let (name, query) = rule.split_once(' ')?;
    let query = query.trim();
    if query.contains(',') {
        return None;
    }
    match name {
        "@media" => Some(if let Some(rest) = query.strip_prefix("not all and ") {
            format!("@media {rest}")
        } else if let Some(rest) = query.strip_prefix("not ") {
            format!("@media {}", rest.trim())
        } else if query.starts_with('(') {
            format!("@media not all and {query}")
        } else {
            format!("@media not {query}")
        }),
        "@supports" => Some(match query.strip_prefix("not ") {
            Some(rest) => format!("@supports {rest}"),
            None => format!("@supports not {query}"),
        }),
        "@container" => {
            // A name first, if there is one: a word that opens no condition.
            let (scope, cond) = match query.split_once(' ') {
                Some((first, rest)) if !first.contains('(') && first != "not" => {
                    (format!("{first} "), rest.trim())
                }
                _ => (String::new(), query),
            };
            Some(match cond.strip_prefix("not ") {
                Some(c) => format!("@container {scope}{}", c.trim()),
                None => format!("@container {scope}not {cond}"),
            })
        }
        _ => None,
    }
}

/// Returns a custom variant's selector list as it is (`:hover, :focus`), keeping a built-in `:is()`.
fn as_list<'a>(tail: &str, condition: &'a str) -> &'a str {
    if super::custom::variant(tail).is_some() {
        unwrap_is(condition)
    } else {
        condition
    }
}

/// Unwraps `:is(a, b)` into `a, b`: a list that is already one condition.
fn unwrap_is(condition: &str) -> &str {
    let Some(inner) = condition.strip_prefix(":is(") else {
        return condition;
    };
    let mut depth = 1;
    for (i, ch) in inner.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return if i + 1 == inner.len() {
                        &inner[..i]
                    } else {
                        condition
                    };
                }
            }
            _ => {}
        }
    }
    condition
}

/// Builds `[key=value]` from what a `data-[…]` or `aria-[…]` holds: spaces around the operator dropped, the value
/// quoted, a trailing `i` or `s` kept.
fn attribute(prefix: &str, inner: &str) -> String {
    for op in ["~=", "|=", "^=", "$=", "*=", "="] {
        if let Some((key, value)) = inner.split_once(op) {
            let value = value.trim();
            let (value, flag) = match value.rsplit_once(' ') {
                Some((v, f)) if matches!(f, "i" | "s" | "I" | "S") => (v.trim(), format!(" {f}")),
                _ => (value, String::new()),
            };
            let quoted = if value.starts_with('"') || value.starts_with('\'') {
                value.to_string()
            } else {
                format!("\"{value}\"")
            };
            let key = key.trim();
            if key.is_empty() || key.contains(char::is_whitespace) {
                return String::new();
            }
            return format!("[{prefix}{key}{op}{quoted}{flag}]");
        }
    }
    format!("[{prefix}{}]", inner.trim())
}

/// Returns the selector fragment for a state: `:hover`, `[data-state="open"]`.
fn condition_for(name: &str) -> Option<String> {
    // `not-in-[p]`: inside such an ancestor.
    if let Some(c) = name
        .strip_prefix("in-")
        .filter(|_| name != "in-range")
        .and_then(in_condition)
    {
        return Some(format!(":where({c}) *"));
    }
    if let Some(tail) = name.strip_prefix("not-") {
        let inner = condition_for(tail)?;
        if inner.starts_with("::") {
            return None;
        }
        return Some(format!(":not({})", as_list(tail, &inner)));
    }
    // A group or peer as a condition: `not-group-focus/name`.
    for (prefix, join) in [("group-", " *"), ("peer-", " ~ *")] {
        if let Some(tail) = name.strip_prefix(prefix) {
            let marker = &prefix[..prefix.len() - 1];
            let (tail, scope) = match tail.split_once('/') {
                Some((t, label)) if is_name(label) => (t, format!(":where(.{marker}\\/{label})")),
                Some(_) => return None,
                None => (tail, format!(":where(.{marker})")),
            };
            let c = condition_for(tail)?;
            return Some(format!(":is({scope}{c}{join})"));
        }
    }
    // The app's own selector variant, as a condition: `&:hover, &:focus` → `:is(:hover, :focus)`.
    if let Some(template) = super::custom::variant(name) {
        if template.starts_with('@') || template.contains('\n') {
            return None;
        }
        let parts: Vec<String> = split_top(&template)
            .iter()
            .map(|p| {
                p.strip_prefix('&')
                    .filter(|r| !r.contains('&'))
                    .map(String::from)
            })
            .collect::<Option<_>>()?;
        return Some(match parts.as_slice() {
            [one] => one.clone(),
            _ => format!(":is({})", parts.join(", ")),
        });
    }
    // `has-[...]` takes a selector; `has-focus` takes a state. Both ask the
    // same question — does anything inside match — which is what lets a
    // wrapper style itself from its input's focus without a single line of
    // JavaScript, and is why newer inputs are built on it.
    if let Some(tail) = name.strip_prefix("has-") {
        if let Some(inner) = super::theme::arbitrary(tail) {
            // `&` is any element inside: `has-[&>img]` is `:has(*>img)`.
            if inner.starts_with('@') {
                return None;
            }
            return Some(format!(":has({})", inner.replace('&', "*")));
        }
        let inner = condition_for(tail)?;
        if inner.starts_with("::") {
            return None;
        }
        return Some(format!(":has({})", as_list(tail, &inner)));
    }

    // `nth-3`, `nth-[2n+1]`, `nth-last-2`, `nth-of-type-2`, `nth-last-of-type-[odd]`.
    for (prefix, pseudo) in [
        ("nth-last-of-type-", "nth-last-of-type"),
        ("nth-of-type-", "nth-of-type"),
        ("nth-last-", "nth-last-child"),
        ("nth-", "nth-child"),
    ] {
        if let Some(tail) = name.strip_prefix(prefix) {
            let n = super::theme::arbitrary(tail)
                .or_else(|| tail.parse::<u32>().ok().map(|n| n.to_string()))?;
            return Some(format!(":{pseudo}({n})"));
        }
    }

    // `data-[state=open]`, `data-[disabled]`, and the bare `data-disabled`.
    for prefix in ["data-", "aria-"] {
        if let Some(tail) = name.strip_prefix(prefix) {
            if let Some(inner) = super::theme::arbitrary(tail) {
                return Some(attribute(prefix, &inner)).filter(|a| !a.is_empty());
            }
            if prefix == "data-" && is_name(tail) {
                return Some(format!("[data-{tail}]"));
            }
        }
    }

    // `group-[.destructive]` — an ancestor carrying a class; `&` stands for it.
    if let Some(inner) = super::theme::arbitrary(name) {
        // Not an at-rule, nor a combinator with nothing before it.
        if inner.starts_with(['@', '>', '+', '~']) {
            return None;
        }
        let inner = inner.strip_prefix('&').unwrap_or(&inner);
        return (!inner.contains('&')).then(|| inner.to_string());
    }

    // A bare `aria-invalid`, `aria-disabled`, `aria-current` and the rest.
    // All of them mean "this attribute is true", so one rule serves the lot
    // rather than a list that is always missing the one somebody needs.
    if let Some(attribute) = name.strip_prefix("aria-")
        && !attribute.is_empty()
        && attribute
            .chars()
            .all(|c| c.is_ascii_lowercase() || c == '-')
    {
        return Some(format!("[aria-{attribute}=\"true\"]"));
    }

    Some(
        match name {
            "hover" => ":hover",
            "focus" => ":focus",
            "focus-visible" => ":focus-visible",
            "focus-within" => ":focus-within",
            "active" => ":active",
            "visited" => ":visited",
            "target" => ":target",
            "disabled" => ":disabled",
            "enabled" => ":enabled",
            "checked" => ":checked",
            "indeterminate" => ":indeterminate",
            "required" => ":required",
            "invalid" => ":invalid",
            "read-only" => ":read-only",
            "placeholder-shown" => ":placeholder-shown",
            "autofill" => ":autofill",
            "user-valid" => ":user-valid",
            "user-invalid" => ":user-invalid",
            "optional" => ":optional",
            "valid" => ":valid",
            "in-range" => ":in-range",
            "out-of-range" => ":out-of-range",
            "read-write" => ":read-write",
            "default" => ":default",
            "empty" => ":empty",
            "first" => ":first-child",
            "last" => ":last-child",
            "only" => ":only-child",
            "only-of-type" => ":only-of-type",
            "inert" => ":is([inert], [inert] *)",
            "ltr" => ":where(:dir(ltr), [dir=\"ltr\"], [dir=\"ltr\"] *)",
            "rtl" => ":where(:dir(rtl), [dir=\"rtl\"], [dir=\"rtl\"] *)",
            "odd" => ":nth-child(odd)",
            "even" => ":nth-child(even)",
            "first-of-type" => ":first-of-type",
            "last-of-type" => ":last-of-type",
            // One condition, not two joined by a comma: under `group-` a comma
            // split the selector and its first half styled the group itself.
            // Radix's `data-state` beside the platform's own.
            "open" => ":is([open], :popover-open, :open)",
            // The bare `aria-*` forms are handled below rather than listed;
            // there are dozens and they all mean the same thing.
            "before" => "::before",
            "after" => "::after",
            "placeholder" => "::placeholder",
            "file" => "::file-selector-button",

            "backdrop" => "::backdrop",
            "first-line" => "::first-line",
            "first-letter" => "::first-letter",
            _ => return None,
        }
        .to_string(),
    )
}

/// Splits a selector list at its top-level commas.
fn split_top(list: &str) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut depth = 0;
    for ch in list.chars() {
        match ch {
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
    out.into_iter().map(|s| s.trim().to_string()).collect()
}

/// Returns whether `s` is a `data-*` or `aria-*` name: `disabled`, `state-open`.
fn is_name(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

/// Returns a width in pixels: `640px`, `40rem`, `40em` (16px each). Anything else (a `calc()`, a custom property)
/// counts as wide.
fn pixels(width: &str) -> usize {
    let w = width.trim();
    let number = |suffix: &str| {
        w.strip_suffix(suffix)
            .and_then(|n| n.trim().parse::<f64>().ok())
    };
    number("px")
        .or_else(|| number("rem").map(|n| n * 16.0))
        .or_else(|| number("em").map(|n| n * 16.0))
        .map_or(9_999, |n| n.clamp(0.0, 9_999.0) as usize)
}

// Where a responsive rule stands in the stylesheet, by its width. The plain
// rule is 0; every `max-` rule comes after it, the narrowest last (it is the
// most particular where it applies); every `min-` rule after those, the
// widest last. So an override always follows what it overrides, whether its
// breakpoint is named (`md:`) or written (`min-[996px]:`), as in Tailwind 4.
fn max_rank(width: &str) -> usize {
    1 + (10_000 - pixels(width))
}
fn min_rank(width: &str) -> usize {
    10_002 + pixels(width)
}

/// Builds the selector for a class with its variants applied: one rule, or `None` when a variant would make several
/// (see [`apply_all`]).
#[cfg(test)]
pub fn apply(escaped: &str, variants: &[&str]) -> Option<(String, Vec<String>, usize)> {
    let mut all = apply_all(escaped, variants)?;
    (all.len() == 1).then(|| all.remove(0))
}

/// One branch: its alternative selectors and the at-rules around them.
type Branch = (Vec<String>, Vec<String>);

/// Returns whether a selector has a combinator outside brackets: `.a .b`, `.a~.b`.
fn is_complex(selector: &str) -> bool {
    let mut depth = 0;
    for c in selector.chars() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            ' ' | '>' | '~' | '+' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

/// Wraps a selector in `:is()` when it spans several elements, so a condition put on it lands on the last as a whole.
fn whole(selector: &str) -> String {
    if is_complex(selector) {
        format!(":is({selector})")
    } else {
        selector.to_string()
    }
}

thread_local! {
    /// The class the variants are being put on (`.x`), while they are.
    static SUBJECT: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) };
}

/// Prepares a selector to take a condition after it. Where the class is the last element (`:where(.group):hover .x`),
/// the condition is on the whole, in `:is()`; where something comes after it (`[&_p]:` makes `.x p`), on that, as
/// nesting gives: `.x p:hover`.
fn condition_on(selector: &str) -> String {
    let last = selector
        .rsplit([' ', '>', '~', '+'])
        .next()
        .unwrap_or(selector);
    let subject_last = SUBJECT.with(|s| {
        let s = s.borrow();
        s.is_empty() || last.contains(s.as_str())
    });
    if subject_last {
        whole(selector)
    } else {
        selector.to_string()
    }
}

fn step(branch: Branch, variant: &Variant, screen: &mut usize) -> Option<Vec<Branch>> {
    let (alternatives, mut at_rules) = branch;
    let alternatives = match variant {
        Variant::Chain(chain) => {
            let mut out = vec![(alternatives, at_rules)];
            for v in chain {
                out = out
                    .into_iter()
                    .map(|b| step(b, v, screen))
                    .collect::<Option<Vec<_>>>()?
                    .concat();
            }
            return Some(out);
        }
        // Each way is a rule of its own: `@custom-variant` with two `@slot`s.
        Variant::Parallel(ways) => {
            let mut out = Vec::new();
            for way in ways {
                let mut these = vec![(alternatives.clone(), at_rules.clone())];
                for v in way {
                    these = these
                        .into_iter()
                        .map(|b| step(b, v, screen))
                        .collect::<Option<Vec<_>>>()?
                        .concat();
                }
                out.extend(these);
            }
            return Some(out);
        }
        Variant::Screen { min_width } => {
            *screen = (*screen).max(min_rank(min_width));
            at_rules.push(format!("@media (min-width: {min_width})"));
            alternatives
        }
        Variant::Ranked { rule, rank } => {
            *screen = (*screen).max(*rank);
            at_rules.push(rule.clone());
            alternatives
        }
        Variant::MaxScreen { min_width } => {
            *screen = (*screen).max(max_rank(min_width));
            at_rules.push(format!("@media not all and (min-width: {min_width})"));
            alternatives
        }
        // `@scope (& .panel)`: the class goes into the prelude, and the rule is the scope's root.
        Variant::AtRule(rule) if rule.starts_with("@scope") => {
            let rule = rule.replace('\'', "\"");
            if rule.contains('&') {
                at_rules.push(rule.replace('&', &alternatives.join(", ")));
                vec![":where(:scope)".to_string()]
            } else {
                at_rules.push(rule);
                alternatives
            }
        }
        Variant::AtRule(rule) => {
            at_rules.push(rule.clone());
            alternatives
        }
        // A suffix with a comma is two conditions on the same element; each
        // needs the selector in front of it.
        // On a list of selectors, a condition after is on the list as one: `:is(a, b):focus`, as nesting gives.
        Variant::Suffix(suffix) if alternatives.len() > 1 && !suffix.contains(",&") => {
            vec![format!(":is({}){suffix}", alternatives.join(","))]
        }
        Variant::Suffix(suffix) => alternatives
            .iter()
            .flat_map(|selector| {
                if suffix.contains(",&") {
                    suffix
                        .split(',')
                        .map(|part| {
                            format!("{}{}", condition_on(selector), part.trim_start_matches('&'))
                        })
                        .collect::<Vec<_>>()
                } else {
                    vec![format!("{}{suffix}", condition_on(selector))]
                }
            })
            .collect(),
        // `&:hover, &:focus` is two alternatives, each kept whole; a
        // condition in front (`group-*`) takes a complex selector whole.
        Variant::Template(template) => {
            let parts = split_top(template);
            alternatives
                .iter()
                .flat_map(|selector| {
                    parts.iter().map(move |t| {
                        let s = if t.starts_with('&') {
                            selector.clone()
                        } else {
                            whole(selector)
                        };
                        t.replace('&', &s)
                    })
                })
                .collect()
        }
    };
    Some(vec![(alternatives, at_rules)])
}

/// Returns every rule a class with its variants makes: its selector, its at-rules (outermost first) and its place in
/// the order.
pub fn apply_all(escaped: &str, variants: &[&str]) -> Option<Vec<(String, Vec<String>, usize)>> {
    // Breakpoint order decides emission order, so that `md:` lands after
    // `sm:` in the stylesheet and therefore wins where both apply.
    let mut screen = 0usize;
    let mut branches: Vec<Branch> = vec![(vec![format!(".{escaped}")], Vec::new())];
    SUBJECT.with(|s| *s.borrow_mut() = format!(".{escaped}"));
    for name in variants {
        // Hover only where there is hovering, as Tailwind 4 does: on a touch
        // screen `:hover` sticks after a tap, and the item tapped would look chosen.
        if (*name == "hover" || name.ends_with("-hover") || name.contains("-hover/"))
            && !name.contains("not-")
            && super::custom::variant(name).is_none()
        {
            branches = branches
                .into_iter()
                .map(|b| {
                    step(
                        b,
                        &Variant::AtRule("@media (hover: hover)".into()),
                        &mut screen,
                    )
                })
                .collect::<Option<Vec<_>>>()?
                .concat();
        }
        let v = resolve(name)?;
        branches = branches
            .into_iter()
            .map(|b| step(b, &v, &mut screen))
            .collect::<Option<Vec<_>>>()?
            .concat();
    }
    let rank = rank(variants, screen);
    Some(
        branches
            .into_iter()
            .map(|(alts, at)| (alts.join(", "), at, rank))
            .collect(),
    )
}

/// Ranks a rule: by breakpoint, then state, then the app's own variants.
fn rank(variants: &[&str], screen: usize) -> usize {
    // Within a breakpoint, states in Tailwind's order, so that the one a
    // person is in last wins where several hold at once: a pressed button is
    // hovered too, and a disabled one may be hovered — `active:` must follow
    // `hover:`, and `disabled:` both, whatever their selectors spell.
    // Any other variant (`pointer-fine:`, `print:`, `aria-*:`) after the states,
    // and always after the bare utility: a media query adds no specificity.
    let state = variants
        .iter()
        .filter_map(|name| match STATES.iter().position(|s| s == name) {
            Some(i) => Some(i + 1),
            None if is_screen(name) || super::custom::variant(name).is_some() => None,
            None => Some(STATES.len() + 1),
        })
        .max()
        .unwrap_or(0);
    // The app's own variants (`@custom-variant`) follow the built-in ones, as
    // in Tailwind 4: `eu:font-bold` overrides `font-normal`, and
    // `eu:hover:x` overrides `hover:x`, whatever the class names spell.
    let custom = usize::from(
        variants
            .iter()
            .any(|name| super::custom::variant(name).is_some()),
    );
    screen * 128 + state * 2 + custom
}

/// Returns whether `name` is a breakpoint or container size, which `screen` ranks already.
fn is_screen(name: &str) -> bool {
    matches!(
        resolve(name),
        Some(Variant::Screen { .. } | Variant::Ranked { .. } | Variant::MaxScreen { .. })
    )
}

/// The element states, in the order Tailwind 4 emits them.
const STATES: &[&str] = &[
    "first",
    "last",
    "only",
    "odd",
    "even",
    "first-of-type",
    "last-of-type",
    "only-of-type",
    "visited",
    "target",
    "open",
    "default",
    "checked",
    "indeterminate",
    "placeholder-shown",
    "autofill",
    "optional",
    "required",
    "valid",
    "invalid",
    "user-valid",
    "user-invalid",
    "in-range",
    "out-of-range",
    "read-only",
    "empty",
    "focus-within",
    "hover",
    "focus",
    "focus-visible",
    "active",
    "enabled",
    "disabled",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn sel(class: &str, variants: &[&str]) -> String {
        apply(class, variants).expect("should resolve").0
    }

    #[test]
    fn a_state_becomes_a_pseudo_class() {
        assert_eq!(sel("x", &["hover"]), ".x:hover");
        assert_eq!(sel("x", &["focus-visible"]), ".x:focus-visible");
        assert_eq!(sel("x", &["disabled"]), ".x:disabled");
    }

    #[test]
    fn a_data_variant_becomes_an_attribute_selector() {
        // Radix drives every one of its components through these, so this is
        // the single most load-bearing variant in the whole set.
        assert_eq!(sel("x", &["data-[state=open]"]), ".x[data-state=\"open\"]");
        assert_eq!(sel("x", &["data-[disabled]"]), ".x[data-disabled]");
        assert_eq!(
            sel("x", &["data-[side=bottom]"]),
            ".x[data-side=\"bottom\"]"
        );
    }

    #[test]
    fn an_arbitrary_at_rule_wraps_the_rule() {
        let (selector, rules, _) = apply("x", &["[@media(hover:hover)]"]).expect("should resolve");
        assert_eq!(selector, ".x");
        assert_eq!(rules, vec!["@media (hover:hover)".to_string()]);
        let (_, rules, _) = apply("x", &["[@supports(display:grid)]"]).expect("should resolve");
        assert_eq!(rules, vec!["@supports (display:grid)".to_string()]);
    }

    #[test]
    fn an_arbitrary_variant_substitutes_the_selector() {
        // No spaces added around the combinator: `_` is the only way to
        // write one, which is why `[&_svg]` and `[&>svg]` differ.
        assert_eq!(sel("x", &["[&>svg]"]), ".x>svg");
        assert_eq!(sel("x", &["[&_svg]"]), ".x svg");
        assert_eq!(sel("x", &["[&_[cmdk-item]]"]), ".x [cmdk-item]");
        // No `&`: what the element must also be, as Tailwind reads it.
        assert_eq!(sel("x", &["[svg]"]), ".x:is(svg)");
    }

    #[test]
    fn a_group_variant_moves_the_condition_to_an_ancestor() {
        assert_eq!(sel("x", &["group-hover"]), ":where(.group):hover .x");
        assert_eq!(
            sel("x", &["group-data-[state=open]"]),
            ":where(.group)[data-state=\"open\"] .x"
        );
        // A named group, so nested groups can be told apart.
        assert_eq!(
            sel("x", &["group-data-[focused=true]/day"]),
            ":where(.group\\/day)[data-focused=\"true\"] .x"
        );
        // And an ancestor identified by a class, which the toast uses.
        assert_eq!(
            sel("x", &["group-[.destructive]"]),
            ":where(.group).destructive .x"
        );
    }

    #[test]
    fn a_peer_variant_is_a_sibling_not_an_ancestor() {
        assert_eq!(sel("x", &["peer-checked"]), ":where(.peer):checked ~ .x");
    }

    #[test]
    fn dark_then_a_condition_holds_on_both_ways_of_being_dark() {
        let mut custom = super::super::custom::Custom::default();
        super::super::custom::read(super::super::custom::SLUURP, &mut custom);
        let all = super::super::custom::with(custom, || {
            apply_all("x", &["dark", "data-[state=checked]"]).unwrap()
        });
        assert_eq!(all.len(), 2);
        assert_eq!(
            all[0].0,
            ".x:where([data-theme=\"dark\"], [data-theme=\"dark\"] *)[data-state=\"checked\"]"
        );
        assert_eq!(all[1].1, ["@media (prefers-color-scheme: dark)"]);
    }

    #[test]
    fn variants_compose_in_order() {
        // A condition after a group lands on the whole, as Tailwind writes it.
        assert_eq!(
            sel("x", &["group-hover", "focus"]),
            ":is(:where(.group):hover .x):focus"
        );
    }

    #[test]
    fn a_breakpoint_is_an_at_rule_not_a_selector() {
        let (selector, at_rules, order) = apply("x", &["md"]).unwrap();
        assert_eq!(selector, ".x");
        assert_eq!(at_rules, ["@media (min-width: 768px)"]);
        // Ordering is what makes md beat sm, so it is part of the answer.
        assert!(order > apply("x", &["sm"]).unwrap().2);
        assert!(apply("x", &["sm"]).unwrap().2 > apply("x", &[]).unwrap().2);
    }

    #[test]
    fn a_written_breakpoint_takes_its_place_among_the_named_ones() {
        let rank = |v: &[&str]| apply("x", v).unwrap().2;
        // After the plain rule it overrides, whatever the variant before it.
        assert!(rank(&["min-[480px]"]) > rank(&[]));
        assert!(rank(&["hover", "min-[480px]"]) > rank(&["hover"]));
        // By width among the named breakpoints: 996px between md and lg.
        assert!(rank(&["min-[996px]"]) > rank(&["md"]));
        assert!(rank(&["min-[996px]"]) < rank(&["lg"]));
        assert!(rank(&["min-[64rem]"]) == rank(&["lg"]));
        // `max-` rules after the plain one, the narrowest last, before any `min-`.
        assert!(rank(&["max-[995px]"]) > rank(&[]));
        assert!(rank(&["max-[479px]"]) > rank(&["max-[995px]"]));
        assert!(rank(&["max-md"]) > rank(&["max-lg"]));
        assert!(rank(&["min-[480px]"]) > rank(&["max-[479px]"]));
    }

    #[test]
    fn states_follow_one_another_as_in_tailwind() {
        let rank = |v: &[&str]| apply("x", v).unwrap().2;
        // A pressed button is hovered too: pressed must come later to show.
        assert!(rank(&["active"]) > rank(&["hover"]));
        assert!(rank(&["focus-visible"]) > rank(&["hover"]));
        assert!(rank(&["disabled"]) > rank(&["active"]));
        assert!(rank(&["disabled", "hover"]) > rank(&["hover"]));
        // Themed and plain alike: a custom variant in front changes nothing.
        assert!(rank(&["hover"]) > rank(&[]));
        // A container query follows the plain rule, the wider one last.
        assert!(rank(&["@[768px]/card"]) > rank(&["hover"]));
        assert!(rank(&["@[1140px]"]) > rank(&["@[768px]"]));
        // A breakpoint still outranks every state below it.
        assert!(rank(&["md"]) > rank(&["disabled"]));
        assert!(rank(&["md", "hover"]) > rank(&["md"]));
    }

    #[test]
    fn has_asks_about_what_is_inside() {
        // A wrapper that styles itself from its input's focus, with no
        // JavaScript and no class juggling.
        assert_eq!(sel("x", &["has-focus"]), ".x:has(:focus)");
        assert_eq!(
            sel("x", &["has-[[data-slot=icon]]"]),
            ".x:has([data-slot=icon])"
        );
        // And through a group, which is the form the sidebar uses.
        assert_eq!(
            sel("x", &["group-has-[[data-sidebar=menu-action]]/menu-item"]),
            ":where(.group\\/menu-item):has([data-sidebar=menu-action]) .x"
        );
    }

    #[test]
    fn direction_is_a_condition_on_an_ancestor() {
        assert_eq!(
            sel("x", &["rtl"]),
            ".x:where(:dir(rtl), [dir=\"rtl\"], [dir=\"rtl\"] *)"
        );
    }

    #[test]
    fn a_container_query_asks_about_the_container_not_the_window() {
        let (selector, at_rules, _) = apply("x", &["@4xl/main"]).unwrap();
        assert_eq!(selector, ".x");
        assert_eq!(at_rules, ["@container main (min-width: 56rem)"]);

        // An arbitrary width, and an unnamed container.
        assert_eq!(
            apply("x", &["@[540px]/card"]).unwrap().1,
            ["@container card (min-width: 540px)"]
        );
        assert_eq!(
            apply("x", &["@lg"]).unwrap().1,
            ["@container (min-width: 32rem)"]
        );
    }

    #[test]
    fn any_aria_attribute_is_a_variant() {
        // Listing them is how the list ends up missing the one somebody
        // needs — `aria-invalid` being exactly that one.
        assert_eq!(sel("x", &["aria-invalid"]), ".x[aria-invalid=\"true\"]");
        assert_eq!(sel("x", &["aria-disabled"]), ".x[aria-disabled=\"true\"]");
        assert_eq!(sel("x", &["aria-current"]), ".x[aria-current=\"true\"]");
    }

    #[test]
    fn in_asks_about_any_ancestor() {
        // Unlike `group-*`, nothing has to be marked: an element can be
        // styled by the kind of container it finds itself in.
        assert_eq!(
            sel("x", &["in-data-[side=left]"]),
            ":where([data-side=\"left\"]) .x"
        );
    }

    #[test]
    fn a_preference_is_an_at_rule() {
        let (selector, at_rules, _) = apply("x", &["motion-reduce"]).unwrap();
        assert_eq!(selector, ".x");
        assert_eq!(at_rules, ["@media (prefers-reduced-motion: reduce)"]);
    }

    #[test]
    fn attributes_are_written_as_tailwind_4_writes_them() {
        assert_eq!(sel("x", &["data-disabled"]), ".x[data-disabled]");
        assert_eq!(
            sel("x", &["data-[potato_=_\"salad\"]"]),
            ".x[data-potato=\"salad\"]"
        );
        assert_eq!(
            sel("x", &["aria-[sort^=asc_i]"]),
            ".x[aria-sort^=\"asc\" i]"
        );
        assert_eq!(sel("x", &["has-[&>img]"]), ".x:has(*>img)");
    }

    #[test]
    fn not_turns_a_condition_or_an_at_rule_around() {
        let rules = |v: &[&str]| apply("x", v).unwrap().1;
        assert_eq!(rules(&["not-print"]), ["@media not print"]);
        assert_eq!(
            rules(&["not-[@media(orientation:portrait)]"]),
            ["@media not all and (orientation:portrait)"]
        );
        assert_eq!(
            rules(&["not-supports-grid"]),
            ["@supports not (grid: var(--tw))"]
        );
        assert_eq!(
            rules(&["supports-[selector(A>B)]"]),
            ["@supports selector(A>B)"]
        );
        assert_eq!(apply("x", &["not-before"]), None);
    }

    #[test]
    fn an_unknown_variant_is_refused_rather_than_guessed() {
        assert_eq!(resolve("wat"), None);
        assert_eq!(apply("x", &["wat"]), None);
    }
}
