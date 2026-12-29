//! Tailwind v4's CSS-first configuration: what an app says in its own CSS.
//!
//! ```css
//! @theme { --color-brand: oklch(0.6 0.2 30); --font-display: "Fraunces", serif; }
//! @utility content-auto { content-visibility: auto; }
//! @utility tab-* { tab-size: --value(integer); }
//! @custom-variant theme-midnight (&:where([data-theme="midnight"] *));
//! .card { @apply rounded-lg p-4 shadow-sm; @variant hover { @apply shadow-md; } }
//! ```
//!
//! `@theme` tokens become custom properties on `:root` and values the
//! utilities know: `--color-brand` makes `bg-brand`, `text-brand/50` and the
//! rest; `--font-display` makes `font-display`; `--radius-*`, `--shadow-*`,
//! `--text-*`, `--animate-*` and `--breakpoint-*` likewise. `@utility` adds a
//! class, which takes variants like any other. `@custom-variant` adds a
//! variant. `@apply` and `@variant` in a stylesheet are written out when it
//! is served, so the browser gets plain CSS.
//!
//! Read from every `.css` file of the app, the way classes are read from its
//! sources: no config to point at them.

use std::cell::RefCell;
use std::collections::BTreeMap;

use super::utilities::Decl;

/// What an app's CSS declares.
#[derive(Debug, Clone, Default)]
pub struct Custom {
    /// `@theme` tokens, by name without the leading `--`: `color-brand`.
    pub theme: BTreeMap<String, String>,
    /// Those declared in `@theme reference`: utilities know them, but their
    /// values are set elsewhere (per theme, per mode), so they are not
    /// written on `:root`.
    pub reference: std::collections::BTreeSet<String>,
    /// Those declared in `@theme inline`: used as their values.
    pub inline: std::collections::BTreeSet<String>,
    /// `@utility` classes: a name (`tab-*` for one taking a value) and its body.
    pub utilities: Vec<(String, String)>,
    /// `@custom-variant`s: a selector with `&` in it, or an at-rule.
    pub variants: BTreeMap<String, String>,
    /// Namespaces unset with `--color-*: initial` (`""` for `--*`): their built-in values gone too.
    pub cleared: std::collections::BTreeSet<String>,
    /// The selector `@tailwind utilities` sits in (`#app { @tailwind utilities; }`): every utility under it.
    pub wrap: Option<String>,
    /// Every utility `!important`: `@import "tailwindcss" important`, `@tailwind utilities important`, or
    /// `@media important { … }` around it.
    pub important: bool,
    /// `@theme prefix(tw)`: every class starts `tw:`, and the theme's variables `--tw-`.
    pub prefix: Option<String>,
    /// Tokens from `@theme default`: any other `@theme` replaces them, before or after.
    pub defaults: std::collections::BTreeSet<String>,
    /// Classes from `@source inline("…")`: generated whether or not they are found.
    pub inline_classes: std::collections::BTreeSet<String>,
    /// Classes from `@source not inline("…")`: never generated.
    pub excluded: std::collections::BTreeSet<String>,
    /// What a block `@custom-variant` declares beside its `@slot` (`& { --has-before: 1; &::before { @slot } }`):
    /// per variant, a hidden variant for the way there and the declarations it makes.
    pub extras: BTreeMap<String, Vec<(String, Vec<Decl>)>>,
}

/// Returns the rules a variant makes of its own, beside the class's: a hidden variant name for each, and its
/// declarations.
pub fn extras(variant: &str) -> Vec<(String, Vec<Decl>)> {
    CURRENT.with(|c| c.borrow().extras.get(variant).cloned().unwrap_or_default())
}

/// Collects every way through a variant's block to declarations that are not the `@slot`.
fn slot_extras(body: &str, path: &[String], out: &mut Vec<(Vec<String>, Vec<Decl>)>) {
    let own: Vec<Decl> = declarations(body)
        .into_iter()
        .filter(|(p, _)| !p.starts_with('@'))
        .collect();
    if !own.is_empty() && !path.is_empty() {
        out.push((path.to_vec(), own));
    }
    let mut start = 0;
    let mut i = 0;
    while i < body.len() {
        match body.as_bytes()[i] {
            b'{' => {
                let Some((inner, end)) = block(body, i) else {
                    return;
                };
                let prelude = body[start..i].trim();
                let prelude = prelude
                    .rsplit(';')
                    .next()
                    .unwrap_or(prelude)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                let mut deeper = path.to_vec();
                deeper.push(prelude);
                if inner.contains("@slot") {
                    slot_extras(inner, &deeper, out);
                } else {
                    let decls = declarations(inner);
                    if !decls.is_empty() {
                        out.push((deeper, decls));
                    }
                }
                i = end;
                start = end;
                continue;
            }
            b';' => start = i + 1,
            _ => {}
        }
        i += 1;
    }
}

/// Returns the classes `@source inline(…)` adds and those `@source not inline(…)` takes away.
pub fn sources() -> (
    std::collections::BTreeSet<String>,
    std::collections::BTreeSet<String>,
) {
    CURRENT.with(|c| {
        let c = c.borrow();
        (c.inline_classes.clone(), c.excluded.clone())
    })
}

/// Expands braces as a shell does: `bg-red-{50,{100..900..100},950}` becomes every class it spells.
pub fn expand_braces(text: &str) -> Vec<String> {
    let Some(open) = text.find('{') else {
        return vec![text.to_string()];
    };
    let mut depth = 0;
    let mut close = None;
    for (i, c) in text[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    close = Some(open + i);
                    break;
                }
            }
            _ => {}
        }
    }
    let Some(close) = close else {
        return vec![text.to_string()];
    };
    let (before, inner, after) = (&text[..open], &text[open + 1..close], &text[close + 1..]);
    let mut parts = Vec::new();
    let mut d = 0;
    let mut start = 0;
    for (i, c) in inner.char_indices() {
        match c {
            '{' => d += 1,
            '}' => d -= 1,
            ',' if d == 0 => {
                parts.push(&inner[start..i]);
                start = i + 1;
            }
            _ => {}
        }
    }
    parts.push(&inner[start..]);
    let mut options = Vec::new();
    if parts.len() == 1 {
        // A range: `1..5`, `100..900..100`.
        let r: Vec<&str> = inner.split("..").collect();
        match (
            r.first().and_then(|a| a.parse::<i64>().ok()),
            r.get(1).and_then(|b| b.parse::<i64>().ok()),
        ) {
            (Some(a), Some(b)) if r.len() <= 3 => {
                let step = r
                    .get(2)
                    .and_then(|s| s.parse::<i64>().ok())
                    .unwrap_or(1)
                    .abs()
                    .max(1);
                let mut n = a;
                while (a <= b && n <= b) || (a > b && n >= b) {
                    options.push(n.to_string());
                    n = if a <= b { n + step } else { n - step };
                }
            }
            _ => return vec![text.to_string()],
        }
    } else {
        for p in parts {
            options.extend(expand_braces(p));
        }
    }
    let rest = expand_braces(after);
    options
        .iter()
        .flat_map(|o| rest.iter().map(move |r| format!("{before}{o}{r}")))
        .collect()
}

fn read_sources(css: &str, into: &mut Custom) {
    for (at, _) in css.match_indices("@source") {
        let rest = &css[at + 7..];
        let line = &rest[..rest.find(';').unwrap_or(rest.len())];
        let not = line.trim_start().starts_with("not ");
        let Some(arg) = line.split_once("inline(").map(|(_, a)| a) else {
            continue;
        };
        let arg = arg
            .trim()
            .trim_end_matches(')')
            .trim()
            .trim_matches(['"', '\'']);
        for class in arg.split_whitespace().flat_map(expand_braces) {
            if not {
                into.excluded.insert(class);
            } else {
                into.inline_classes.insert(class);
            }
        }
    }
}

/// Returns whether a theme token ends in `value` (`--spacing-foo/bar` for `foo/bar`), so a slash in it is no modifier.
pub fn names_value(value: &str) -> bool {
    let end = format!("-{value}");
    CURRENT.with(|c| c.borrow().theme.keys().any(|k| k.ends_with(&end)))
}

/// Returns the prefix classes must start with (`tw` for `tw:flex`), if the theme sets one.
pub fn prefix() -> Option<String> {
    CURRENT.with(|c| c.borrow().prefix.clone())
}

/// Returns a theme variable's name as written: escaped, and after the prefix (`tw-color-red`).
fn var_name(name: &str) -> String {
    match prefix() {
        Some(p) => format!("{p}-{}", escaped(name)),
        None => escaped(name),
    }
}

/// Records where `@tailwind utilities` stands in `css`: the selectors around it, and whether it is important.
fn utilities_context(css: &str, into: &mut Custom) {
    if css.contains("@import \"tailwindcss\" important")
        || css.contains("@import 'tailwindcss' important")
    {
        into.important = true;
    }
    if let Some(at) = css.find("@theme") {
        let head = &css[at..css[at..].find(['{', ';']).map_or(css.len(), |e| at + e)];
        if let Some(p) = head
            .split("prefix(")
            .nth(1)
            .and_then(|r| r.split(')').next())
        {
            into.prefix = Some(p.trim().to_string());
        }
    }
    let Some(at) = css.find("@tailwind utilities") else {
        return;
    };
    if css[at + 19..].trim_start().starts_with("important") {
        into.important = true;
    }
    let mut stack: Vec<String> = Vec::new();
    let mut start = 0;
    for (i, c) in css[..at].char_indices() {
        match c {
            '{' => {
                stack.push(css[start..i].trim().to_string());
                start = i + 1;
            }
            '}' => {
                stack.pop();
                start = i + 1;
            }
            ';' => start = i + 1,
            _ => {}
        }
    }
    let mut selectors = Vec::new();
    for prelude in stack {
        if prelude == "@media important" {
            into.important = true;
        } else if !prelude.starts_with('@') {
            selectors.push(prelude);
        }
    }
    if !selectors.is_empty() {
        into.wrap = Some(selectors.join(" "));
    }
}

/// Returns the selector utilities sit in, and whether they are all important.
pub fn utilities_wrap() -> (Option<String>, bool) {
    CURRENT.with(|c| {
        let c = c.borrow();
        (c.wrap.clone(), c.important)
    })
}

/// Namespaces that start like another but are their own, which unsetting that other leaves alone, as
/// Tailwind's do: `--inset-*` does not unset `--inset-shadow-*`.
fn kept_apart(ns: &str, key: &str) -> bool {
    let own: &[&str] = match ns {
        "inset" => &["inset-shadow", "inset-ring"],
        "text" => &[
            "text-color",
            "text-decoration-color",
            "text-decoration-thickness",
            "text-indent",
            "text-shadow",
            "text-underline-offset",
        ],
        "font" => &["font-weight"],
        _ => &[],
    };
    own.iter().any(|o| key.starts_with(&format!("{o}-")))
}

/// Returns whether `--<ns>-*: initial` has unset a namespace's built-in values.
pub fn cleared(ns: &str) -> bool {
    CURRENT.with(|c| {
        let c = c.borrow();
        c.cleared.contains(ns) || c.cleared.contains("")
    })
}

/// Sluurp's own declarations, read before an app's (which may replace them):
/// dark is chosen on the root (`data-theme`), or the system's unless light was; the
/// radius scale is shadcn's (sm to xl from `--radius`); transitions are Tailwind's 150ms.
pub const SLUURP: &str = r#"@custom-variant dark {
  &:where([data-theme="dark"], [data-theme="dark"] *) { @slot; }
  @media (prefers-color-scheme: dark) { &:where(:root:not([data-theme="light"]) *) { @slot; } }
}
@theme inline {
  --radius-sm: calc(var(--radius) - 4px);
  --radius-md: calc(var(--radius) - 2px);
  --radius-lg: var(--radius);
  --radius-xl: calc(var(--radius) + 4px);
  --default-transition-duration: 150ms;
  --default-transition-timing-function: cubic-bezier(0.4, 0, 0.2, 1);
}"#;

impl Custom {
    /// Merges `other`'s declarations over these.
    pub fn merge(&mut self, other: &Custom) {
        self.theme
            .extend(other.theme.iter().map(|(k, v)| (k.clone(), v.clone())));
        self.reference.extend(other.reference.iter().cloned());
        self.inline.extend(other.inline.iter().cloned());
        self.utilities.extend(other.utilities.iter().cloned());
        self.variants
            .extend(other.variants.iter().map(|(k, v)| (k.clone(), v.clone())));
    }

    /// Sluurp's declarations, for an app's to be read over.
    pub fn sluurp() -> Self {
        let mut c = Custom::default();
        read(SLUURP, &mut c);
        c
    }
}

thread_local! {
    static CURRENT: RefCell<Custom> = RefCell::new(Custom::default());
}

/// Runs `run` with `custom`'s declarations in force on this thread.
pub fn with<T>(custom: Custom, run: impl FnOnce() -> T) -> T {
    let before = CURRENT.with(|c| c.replace(custom));
    let out = run();
    CURRENT.with(|c| c.replace(before));
    out
}

/// Returns a fingerprint of the declarations in force: a class makes the same rules while it is the same.
pub fn fingerprint() -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    CURRENT.with(|c| format!("{:?}", c.borrow()).hash(&mut h));
    h.finish()
}

/// Returns every `@theme` token in force, by name without `--`, with its value.
pub fn declared_theme() -> BTreeMap<String, String> {
    CURRENT.with(|c| c.borrow().theme.clone())
}

/// Returns a `@theme` token's value, by name without `--` (`color-brand`).
pub fn token(name: &str) -> Option<String> {
    CURRENT.with(|c| c.borrow().theme.get(name).cloned())
}

/// Returns a `@theme` token as a value to use (`var(--color-brand)`). A `.` in `value` is also found as `_`, as
/// Tailwind finds `m-2.5` in `--spacing-2_5`.
pub fn var(namespace: &str, value: &str) -> Option<String> {
    theme_value(&format!("{namespace}-{value}")).or_else(|| {
        value
            .contains('.')
            .then(|| theme_value(&format!("{namespace}-{}", value.replace('.', "_"))))
            .flatten()
    })
}

/// Escapes a token's name as CSS writes it: what is not a name character is escaped (`spacing-1\.5`, `width-1\/2`).
pub fn escaped(name: &str) -> String {
    let mut out = String::new();
    for c in name.chars() {
        if !(c.is_ascii_alphanumeric() || c == '-' || c == '_' || !c.is_ascii()) {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

/// Undoes a CSS name's escapes: `spacing-1\.5` becomes `spacing-1.5`.
fn unescaped(name: &str) -> String {
    let mut out = String::new();
    let mut chars = name.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Returns a token as a value to use: `var(--x)`; `var(--x, value)` for one in `@theme reference`, which is not written
/// on `:root`; or the value itself for `@theme inline`.
pub fn theme_value(name: &str) -> Option<String> {
    CURRENT.with(|c| {
        let c = c.borrow();
        let v = c.theme.get(name)?;
        Some(if c.inline.contains(name) {
            v.clone()
        } else if c.reference.contains(name) && v != "initial" {
            format!("var(--{}, {v})", var_name(name))
        } else {
            format!("var(--{})", var_name(name))
        })
    })
}

/// Returns the `--breakpoint-*` tokens, as name and width.
pub fn breakpoints() -> Vec<(String, String)> {
    CURRENT.with(|c| {
        c.borrow()
            .theme
            .iter()
            .filter_map(|(k, v)| {
                k.strip_prefix("breakpoint-")
                    .map(|n| (n.to_string(), v.clone()))
            })
            .collect()
    })
}

/// Returns a custom variant's template.
pub fn variant(name: &str) -> Option<String> {
    CURRENT.with(|c| c.borrow().variants.get(name).cloned())
}

/// Returns the theme's tokens as a `:root` rule, or an empty string when there are none.
pub fn root_rule() -> String {
    CURRENT.with(|c| {
        let c = c.borrow();
        let written: Vec<_> = c
            .theme
            .iter()
            .filter(|(k, _)| !c.reference.contains(*k))
            .collect();
        if written.is_empty() {
            return String::new();
        }
        let mut out = String::from(":root {");
        for (k, v) in written {
            out.push_str(&format!(" --{}: {v};", var_name(k)));
        }
        out.push_str(" }\n");
        out
    })
}

/// One rule a `@utility` makes.
#[derive(Debug, Clone, PartialEq)]
pub struct UtilityRule {
    /// Its selector, with `&` for the class; `None` for the class itself.
    pub selector: Option<String>,
    /// The at-rules it is nested in, outermost first.
    pub at_rules: Vec<String>,
    /// What it declares.
    pub decls: Vec<Decl>,
}

/// What a class gives a functional utility: its value and modifier, and both as written.
struct Input<'a> {
    value: Option<&'a str>,
    modifier: Option<&'a str>,
    raw: &'a str,
}

/// Returns the rules `@utility` makes for the class `name` (`-example-4` for a negative one): those of every definition
/// of that name, merged in order. `None` when no definition takes it.
pub fn utility(name: &str) -> Option<Vec<UtilityRule>> {
    let defs = CURRENT.with(|c| c.borrow().utilities.clone());
    let mut out = Vec::new();
    let mut matched = false;
    for (def, body) in &defs {
        let input = match def.strip_suffix("-*") {
            Some(stem) if name == stem => Some(Input {
                value: None,
                modifier: None,
                raw: "",
            }),
            Some(stem) if name.strip_prefix(stem).is_some_and(|r| r.starts_with('/')) => {
                Some(Input {
                    value: None,
                    modifier: Some(&name[stem.len() + 1..]),
                    raw: "",
                })
            }
            Some(stem) => match name.strip_prefix(stem).and_then(|r| r.strip_prefix('-')) {
                Some(rest) if !rest.is_empty() => {
                    // A fraction is one value where the utility takes a ratio: `aspect-2/3`.
                    let fraction = rest.split_once('/').is_some_and(|(a, b)| {
                        super::theme::integer(a).is_some() && super::theme::integer(b).is_some()
                    });
                    let (value, modifier) = if fraction && body.contains("ratio") {
                        (rest, None)
                    } else {
                        super::theme::modifier(rest)
                    };
                    Some(Input {
                        value: Some(value),
                        modifier,
                        raw: rest,
                    })
                }
                _ => continue,
            },
            None if def == name => None,
            None => continue,
        };
        if let Some(rules) = expand_body(body, input.as_ref()) {
            matched = true;
            out.extend(rules);
        }
    }
    matched.then_some(out)
}

enum UNode {
    Decl(String, String),
    Apply(String),
    Rule(String, Vec<UNode>),
}

fn parse_body(body: &str) -> Vec<UNode> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut i = 0;
    let bytes = body.as_bytes();
    let mut depth = 0i32;
    while i < body.len() {
        match bytes[i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b'{' if depth == 0 => {
                let prelude = body[start..i].trim().to_string();
                let Some((inner, end)) = block(body, i) else {
                    break;
                };
                out.push(UNode::Rule(prelude, parse_body(inner)));
                i = end;
                start = end;
                continue;
            }
            b';' if depth == 0 => {
                push_statement(&mut out, &body[start..i]);
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    push_statement(&mut out, &body[start..]);
    out
}

fn push_statement(out: &mut Vec<UNode>, text: &str) {
    let text = text.trim();
    if let Some(classes) = text.strip_prefix("@apply") {
        out.push(UNode::Apply(classes.trim().to_string()));
    } else if let Some((p, v)) = text.split_once(':') {
        let (p, v) = (p.trim(), v.split_whitespace().collect::<Vec<_>>().join(" "));
        if !p.is_empty() && !v.is_empty() {
            out.push(UNode::Decl(p.to_string(), v));
        }
    }
}

/// Expands a utility's body for one class into its rules. `None` when a functional utility resolves no `--value(…)`.
fn expand_body(body: &str, input: Option<&Input>) -> Option<Vec<UtilityRule>> {
    let nodes = parse_body(body);
    let mut resolved = Resolved::default();
    let mut out = Vec::new();
    walk(&nodes, None, &[], input, &mut resolved, &mut out);
    if input.is_some() && !resolved.value {
        return None;
    }
    // A modifier nothing takes (`example-1/foo`) makes the class nothing.
    if input.is_some_and(|i| i.modifier.is_some()) && !resolved.modifier {
        return None;
    }
    Some(out)
}

/// What a body's `--value(…)` and `--modifier(…)` took.
#[derive(Default)]
struct Resolved {
    value: bool,
    modifier: bool,
}

fn compose(parent: Option<&str>, child: &str) -> String {
    let parent = parent.unwrap_or("&");
    if child.contains('&') {
        child.replace('&', parent)
    } else {
        format!("{parent} {child}")
    }
}

fn walk(
    nodes: &[UNode],
    selector: Option<&str>,
    at: &[String],
    input: Option<&Input>,
    resolved: &mut Resolved,
    out: &mut Vec<UtilityRule>,
) {
    let mut decls = Vec::new();
    let mut nested = Vec::new();
    for node in nodes {
        match node {
            UNode::Decl(p, v) => {
                if let Some(v) = substitute(v, input, resolved) {
                    decls.push((p.clone(), v));
                }
            }
            // Every rule the class makes (an `@utility`'s nested ones too), under its variants; `!` on each.
            UNode::Apply(classes) => {
                for class in classes.split_whitespace() {
                    let important = class.ends_with('!') || class.starts_with('!');
                    let Some((rules, variants)) = super::rules_of(class.trim_matches('!')) else {
                        continue;
                    };
                    let names: Vec<&str> = variants.iter().map(String::as_str).collect();
                    let ways = if names.is_empty() {
                        vec![("&".to_string(), Vec::new())]
                    } else {
                        super::variants::apply_all("__self", &names)
                            .unwrap_or_default()
                            .into_iter()
                            .map(|(s, a, _)| (s.replace(".__self", "&"), a))
                            .collect()
                    };
                    for (sel, ats) in ways {
                        for rule in &rules {
                            let rule_decls: Vec<Decl> = rule
                                .decls
                                .iter()
                                .map(|(p, v)| {
                                    (
                                        p.clone(),
                                        if important && !v.ends_with("!important") {
                                            format!("{v} !important")
                                        } else {
                                            v.clone()
                                        },
                                    )
                                })
                                .collect();
                            let here = rule
                                .selector
                                .as_deref()
                                .map_or(sel.clone(), |s| compose(Some(&sel), s));
                            if here == "&" && ats.is_empty() && rule.at_rules.is_empty() {
                                decls.extend(rule_decls);
                                continue;
                            }
                            let mut all = at.to_vec();
                            all.extend(ats.iter().cloned());
                            all.extend(rule.at_rules.iter().cloned());
                            nested.push(UtilityRule {
                                selector: Some(compose(selector, &here)).filter(|s| s != "&"),
                                at_rules: all,
                                decls: rule_decls,
                            });
                        }
                    }
                }
            }
            UNode::Rule(prelude, children) if prelude.starts_with('@') => {
                let mut all = at.to_vec();
                all.push(theme_function(prelude));
                walk(children, selector, &all, input, resolved, &mut nested);
            }
            UNode::Rule(prelude, children) => {
                let sel = compose(selector, prelude);
                walk(children, Some(&sel), at, input, resolved, &mut nested);
            }
        }
    }
    if !decls.is_empty() {
        out.push(UtilityRule {
            selector: selector.map(String::from),
            at_rules: at.to_vec(),
            decls,
        });
    }
    out.extend(nested);
}

/// Writes `theme(--breakpoint-sm)` out as its value.
fn theme_function(text: &str) -> String {
    let mut out = text.to_string();
    while let Some(at) = out.find("theme(--") {
        let Some(len) = out[at..].find(')') else {
            break;
        };
        let name = out[at + 8..at + len].trim().to_string();
        let v = token(&name).unwrap_or_default();
        out.replace_range(at..=at + len, &v);
    }
    out
}

/// Writes out one declaration's `--value(…)`, `--modifier(…)`, `--spacing(…)` and `theme(…)`. `None` when one cannot
/// be, and the declaration is dropped.
fn substitute(value: &str, input: Option<&Input>, resolved: &mut Resolved) -> Option<String> {
    let mut v = value.to_string();
    for name in ["--value(", "--modifier("] {
        while let Some(at) = v.find(name) {
            let open = at + name.len() - 1;
            let end = close_of(&v, open)?;
            let args = v[open + 1..end].to_string();
            let input = input?;
            let filled = if name == "--value(" {
                let f = resolve_kinds(&args, input.value, input, true)?;
                resolved.value = true;
                // A ratio took the slash and what follows it.
                if input.modifier.is_some() && f == input.raw {
                    resolved.modifier = true;
                }
                f
            } else {
                let f = resolve_kinds(&args, input.modifier, input, false)?;
                resolved.modifier |= input.modifier.is_some();
                f
            };
            v.replace_range(at..=end, &filled);
        }
    }
    while let Some(at) = v.find("--spacing(") {
        let open = at + 9;
        let end = close_of(&v, open)?;
        let n = v[open + 1..end].trim().to_string();
        let spacing = theme_value("spacing").unwrap_or_else(|| "var(--spacing, 0.25rem)".into());
        v.replace_range(at..=end, &format!("calc({spacing} * {n})"));
    }
    Some(reference_fallbacks(&theme_function(&v)))
}

/// Fills in the fallback of a `var()` naming a `@theme reference` token (`var(--text-sm, 1px)` becomes `var(--text-sm,
/// 0.875rem)`): nothing writes such a token on `:root`, so its value comes along.
fn reference_fallbacks(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(at) = rest.find("var(--") {
        out.push_str(&rest[..at]);
        let Some(end) = close_of(rest, at + 3) else {
            break;
        };
        let inner = &rest[at + 6..end];
        let name = inner.split(',').next().unwrap_or("").trim();
        let written = CURRENT.with(|c| {
            let c = c.borrow();
            c.reference
                .contains(name)
                .then(|| c.theme.get(name).cloned())
                .flatten()
        });
        match written {
            Some(v) if v != "initial" => out.push_str(&format!("var(--{name}, {v})")),
            _ => out.push_str(&rest[at..=end]),
        }
        rest = &rest[end + 1..];
    }
    out.push_str(rest);
    out
}

fn close_of(s: &str, open: usize) -> Option<usize> {
    let mut depth = 0;
    for (i, c) in s[open..].char_indices() {
        match c {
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

/// Returns the first of `--value(…)`'s kinds that takes `value`.
fn resolve_kinds(args: &str, value: Option<&str>, input: &Input, is_value: bool) -> Option<String> {
    super::theme::split_top(args, ',')
        .iter()
        .find_map(|kind| resolve_kind(kind.trim(), value, input, is_value))
}

fn resolve_kind(kind: &str, value: Option<&str>, input: &Input, is_value: bool) -> Option<String> {
    if let Some(d) = kind
        .strip_prefix("--default(")
        .and_then(|k| k.strip_suffix(')'))
    {
        return value.is_none().then(|| d.trim().to_string());
    }
    let value = value?;
    // A literal: `'revert'`.
    if let Some(lit) = kind
        .strip_prefix('\'')
        .and_then(|k| k.strip_suffix('\''))
        .or_else(|| kind.strip_prefix('"').and_then(|k| k.strip_suffix('"')))
    {
        return (lit == value).then(|| value.to_string());
    }
    let written = value.starts_with('[') || value.starts_with('(');
    // A theme namespace, and a sub-namespace after it: `--text-* --line-height`.
    if kind.starts_with("--") {
        if written {
            return None;
        }
        let tokens: Vec<&str> = kind
            .split_whitespace()
            .filter(|t| *t != "*" && *t != "\\*")
            .collect();
        let ns = tokens
            .first()?
            .trim_start_matches("--")
            .trim_end_matches("\\*")
            .trim_end_matches('*')
            .trim_end_matches('-');
        let sub = tokens
            .get(1)
            .filter(|t| t.starts_with("--"))
            .copied()
            .unwrap_or("");
        return theme_value(&format!("{ns}-{value}{sub}"));
    }
    // A written value of a type: `[integer]`, `[*]`.
    if let Some(ty) = kind.strip_prefix('[').and_then(|k| k.strip_suffix(']')) {
        if !written {
            return None;
        }
        let inner = super::theme::arbitrary(value)?;
        let ty = ty.replace('\\', "");
        if ty == "*" {
            return Some(inner);
        }
        return match super::theme::hint(value) {
            Some(h) => (h == ty).then_some(inner),
            None => is_type(&ty, &inner, value).then_some(inner),
        };
    }
    if written {
        return None;
    }
    // A bare value of a type.
    match kind {
        "integer" => super::theme::integer(value).map(|_| value.to_string()),
        // Quarter steps, as Tailwind takes a bare number.
        "number" => super::theme::number(value)
            .filter(|n| (n * 4.0).fract() == 0.0)
            .map(|_| value.to_string()),
        "percentage" => value
            .strip_suffix('%')
            .and_then(super::theme::number)
            .filter(|n| (n * 4.0).fract() == 0.0)
            .map(|_| value.to_string()),
        // A ratio is the whole of what was written, slash and all.
        "ratio" if is_value => {
            let (a, b) = input.raw.split_once('/')?;
            (super::theme::integer(a).is_some() && super::theme::integer(b).is_some())
                .then(|| input.raw.to_string())
        }
        _ => None,
    }
}

fn is_type(ty: &str, inner: &str, value: &str) -> bool {
    let num = |s: &str| s.trim().parse::<f64>().is_ok();
    match ty {
        "integer" => inner.parse::<i64>().is_ok(),
        "number" => num(inner),
        "percentage" => inner.strip_suffix('%').is_some_and(num),
        "length" => {
            inner == "0"
                || [
                    "px", "rem", "em", "vh", "vw", "ch", "ex", "lh", "svh", "dvh", "cqw",
                ]
                .iter()
                .any(|u| inner.strip_suffix(u).is_some_and(num))
        }
        "ratio" => inner.split_once('/').is_some_and(|(a, b)| num(a) && num(b)),
        "color" => super::theme::arbitrary_is_color(value),
        "angle" => ["deg", "rad", "turn", "grad"]
            .iter()
            .any(|u| inner.strip_suffix(u).is_some_and(num)),
        "url" => inner.starts_with("url("),
        _ => false,
    }
}

/// Parses `a: b; c: d` into pairs, leaving nested rules out.
fn declarations(body: &str) -> Vec<Decl> {
    top_level(body)
        .split(';')
        .filter_map(|d| {
            let (p, v) = d.split_once(':')?;
            let (p, v) = (p.trim(), tidy(v));
            (!p.is_empty() && !v.is_empty()).then(|| (p.to_string(), v))
        })
        .collect()
}

/// Writes a value on one line: `var(\n  --x,\n  1s\n)` becomes `var(--x, 1s)`.
fn tidy(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("( ", "(")
        .replace(" )", ")")
}

/// Returns `body` without its nested `{ … }` blocks or the preludes that open them (`@keyframes foo`): each block ends
/// a statement.
fn top_level(body: &str) -> String {
    let mut out = String::new();
    let mut depth = 0;
    for c in body.chars() {
        match c {
            '{' => {
                if depth == 0 {
                    out.truncate(out.rfind(';').map_or(0, |i| i + 1));
                }
                depth += 1;
            }
            '}' => {
                depth -= 1;
                if depth == 0 {
                    out.push(';');
                }
            }
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

/// Returns the block that opens at `open` (a `{`): its body, and where it ends.
fn block(css: &str, open: usize) -> Option<(&str, usize)> {
    let mut depth = 0;
    for (i, c) in css[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some((&css[open + 1..open + i], open + i + 1));
                }
            }
            _ => {}
        }
    }
    None
}

/// Returns every way from a variant's body down to an `@slot`, each as the preludes on the way.
fn slot_paths(body: &str) -> Option<Vec<Vec<String>>> {
    let mut paths = Vec::new();
    let mut direct = false;
    let mut start = 0;
    let mut i = 0;
    while i < body.len() {
        match body.as_bytes()[i] {
            b'{' => {
                let (inner, end) = block(body, i)?;
                if inner.contains("@slot") {
                    // One line per step: a selector list over lines is one step.
                    paths.push((
                        body[start..i]
                            .split_whitespace()
                            .collect::<Vec<_>>()
                            .join(" "),
                        inner,
                    ));
                }
                i = end;
                start = end;
                continue;
            }
            b';' => {
                direct |= body[start..i].trim() == "@slot";
                start = i + 1;
            }
            _ => {}
        }
        i += 1;
    }
    let mut ways = Vec::new();
    if direct {
        ways.push(Vec::new());
    }
    for (prelude, inner) in paths {
        for rest in slot_paths(inner)? {
            let mut way = vec![prelude.clone()];
            way.extend(rest);
            ways.push(way);
        }
    }
    (!ways.is_empty()).then_some(ways)
}

/// CSS without its comments, which could hide a brace.
fn uncommented(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut rest = css;
    while let Some(at) = rest.find("/*") {
        out.push_str(&rest[..at]);
        rest = rest[at..]
            .find("*/")
            .map(|end| &rest[at + end + 2..])
            .unwrap_or("");
    }
    out.push_str(rest);
    out
}

/// Reads what a stylesheet declares into `into`.
pub fn read(css: &str, into: &mut Custom) {
    utilities_context(&uncommented(css), into);
    read_sources(&uncommented(css), into);
    if !(css.contains("@theme")
        || css.contains("@utility")
        || css.contains("@custom-variant")
        || css.contains("@variant"))
    {
        return;
    }
    let css = uncommented(css);
    let mut at = 0;
    while let Some(found) = css[at..].find('@') {
        let start = at + found;
        let rest = &css[start..];
        let head_end = rest
            .find(['{', ';'])
            .map(|i| start + i)
            .unwrap_or(css.len());
        let head = css[start..head_end].trim();
        if head.starts_with("@theme") {
            if let Some((body, end)) = css[head_end..]
                .starts_with('{')
                .then(|| block(&css, head_end))
                .flatten()
            {
                // `@theme reference { … }`: known, not written out.
                let reference = head.split_whitespace().any(|w| w == "reference");
                let inline = head.split_whitespace().any(|w| w == "inline");
                // `@theme default`, or a `@theme` in `@media theme(default) { … }`.
                let default = head.split_whitespace().any(|w| w == "default")
                    || css[..start]
                        .trim_end()
                        .strip_suffix('{')
                        .is_some_and(|b| b.trim_end().ends_with("@media theme(default)"));
                for (name, value) in declarations(body) {
                    if let Some(name) = name.strip_prefix("--").map(unescaped) {
                        let name = name.as_str();
                        if reference {
                            into.reference.insert(name.to_string());
                        }
                        if inline {
                            into.inline.insert(name.to_string());
                        }
                        // `--color-*: initial` unsets a namespace, built-ins too; `--*: initial`, every one;
                        // `--text-md: initial`, one token.
                        if value == "initial" && !reference {
                            if let Some(ns) = name.strip_suffix('*') {
                                let ns = ns.trim_end_matches('-');
                                into.theme.retain(|k, _| {
                                    !(ns.is_empty() || k.starts_with(&format!("{ns}-")))
                                        || kept_apart(ns, k)
                                });
                                into.cleared.insert(ns.to_string());
                            } else {
                                into.theme.remove(name);
                            }
                            continue;
                        }
                        if default {
                            if into.theme.contains_key(name) && !into.defaults.contains(name) {
                                continue;
                            }
                            into.defaults.insert(name.to_string());
                        } else {
                            into.defaults.remove(name);
                        }
                        into.theme.insert(name.to_string(), value);
                    }
                }
                at = end;
                continue;
            }
        } else if let Some(name) = head.strip_prefix("@utility") {
            if let Some((body, end)) = block(&css, head_end) {
                into.utilities
                    .push((unescaped(name.trim()), body.trim().to_string()));
                at = end;
                continue;
            }
        } else if let Some(rest) = head.strip_prefix("@custom-variant").or_else(|| {
            // `@variant name (…)` at the top, as Tailwind once spelled `@custom-variant`; inside a rule it
            // is a variant applied.
            let top = css[..start].matches('{').count() == css[..start].matches('}').count();
            head.strip_prefix("@variant ").filter(|_| top)
        }) {
            let rest = rest.trim();
            // `@custom-variant name (selector);`, or a block with `@slot`.
            if let Some((name, selector)) = rest.split_once(char::is_whitespace) {
                let selector = selector.trim();
                let selector = selector
                    .strip_prefix('(')
                    .and_then(|s| s.strip_suffix(')'))
                    .unwrap_or(selector)
                    .trim();
                // Selectors and at-rules in one list (`&:not(:hover), @media not (any-hover: hover)`): each
                // at-rule a way of its own, the selectors one more.
                let parts = super::theme::split_top(selector, ',');
                let selector = if parts.len() > 1 && parts.iter().any(|p| p.starts_with('@')) {
                    let (ats, sels): (Vec<&String>, Vec<&String>) =
                        parts.iter().partition(|p| p.starts_with('@'));
                    let mut ways: Vec<String> = Vec::new();
                    if !sels.is_empty() {
                        ways.push(
                            sels.iter()
                                .map(|s| s.as_str())
                                .collect::<Vec<_>>()
                                .join(", "),
                        );
                    }
                    ways.extend(
                        ats.iter()
                            .map(|a| a.replacen("@media not (", "@media not all and (", 1)),
                    );
                    ways.join("\n||\n")
                } else {
                    selector.to_string()
                };
                into.variants.insert(name.to_string(), selector);
                at = head_end + 1;
                continue;
            }
            if let Some((body, end)) = block(&css, head_end) {
                // `{ &:hover { @slot; } }`, `{ @media (…) { &:focus { @slot; } } }`:
                // the steps down to `@slot`, one per line; each way down a rule of its own.
                if let Some(ways) = slot_paths(body) {
                    // A selector without `&` is inside the one before: `.a { @slot }` is `& .a`.
                    let ways: Vec<String> = ways
                        .iter()
                        .map(|w| {
                            w.iter()
                                .map(|l| {
                                    if l.starts_with('@') || l.contains('&') {
                                        l.to_string()
                                    } else {
                                        format!("& {l}")
                                    }
                                })
                                .collect::<Vec<_>>()
                                .join("\n")
                        })
                        .collect();
                    into.variants.insert(rest.to_string(), ways.join("\n||\n"));
                    let mut found = Vec::new();
                    slot_extras(body, &[], &mut found);
                    let mut made = Vec::new();
                    for (k, (way, decls)) in found.into_iter().enumerate() {
                        let hidden = format!("{rest}\u{1}{k}");
                        let way: Vec<String> = way
                            .iter()
                            .map(|l| {
                                if l.starts_with('@') || l.contains('&') {
                                    l.clone()
                                } else {
                                    format!("& {l}")
                                }
                            })
                            .collect();
                        into.variants.insert(hidden.clone(), way.join("\n"));
                        made.push((hidden, decls));
                    }
                    if made.is_empty() {
                        into.extras.remove(rest);
                    } else {
                        into.extras.insert(rest.to_string(), made);
                    }
                }
                at = end;
                continue;
            }
        }
        at = start + 1;
    }
}

/// Returns a stylesheet as the browser should get it: `@theme` as `:root` custom properties, `@utility` and
/// `@custom-variant` taken out (they became classes and variants), and `@apply` and `@variant` written out as the
/// declarations and nested rules they stand for. `None` when there is nothing to change, so the file is served as it
/// is.
pub fn expand(css: &str, custom: &Custom) -> Option<String> {
    if ![
        "@theme",
        "@utility",
        "@custom-variant",
        "@apply",
        "@variant",
        "@scope",
    ]
    .iter()
    .any(|d| css.contains(d))
    {
        return None;
    }
    let css = super::scope::hoist(&uncommented(css));
    Some(with(custom.clone(), || expand_block(&css)))
}

fn expand_block(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut at = 0;
    while at < css.len() {
        let Some(found) = css[at..].find('@') else {
            out.push_str(&css[at..]);
            break;
        };
        let start = at + found;
        out.push_str(&css[at..start]);
        let head_end = css[start..]
            .find(['{', ';'])
            .map(|i| start + i)
            .unwrap_or(css.len());
        let head = css[start..head_end].trim().to_string();
        let semicolon = css[head_end..].starts_with(';');
        if head.starts_with("@theme") && !semicolon {
            let (body, end) = block(css, head_end).unwrap_or(("", css.len()));
            // A `reference` theme only names tokens; their values live in the
            // app's own rules (per theme, per mode), so nothing is written.
            if !head.split_whitespace().any(|w| w == "reference") {
                out.push_str(":root {");
                out.push_str(body);
                out.push('}');
            }
            at = end;
        } else if (head.starts_with("@utility") || head.starts_with("@custom-variant"))
            && !semicolon
        {
            at = block(css, head_end)
                .map(|(_, end)| end)
                .unwrap_or(css.len());
        } else if head.starts_with("@custom-variant") {
            at = head_end + 1;
        } else if let Some(classes) = head.strip_prefix("@apply") {
            out.push_str(&applied(classes));
            at = head_end + 1;
        } else if let Some(name) = head.strip_prefix("@variant").filter(|_| !semicolon) {
            let (body, end) = block(css, head_end).unwrap_or(("", css.len()));
            out.push_str(&nested(name.trim(), &expand_block(body)));
            at = end;
        } else if !semicolon && head_end < css.len() {
            // Any other at-rule with a block: its insides may hold @apply.
            let (body, end) = block(css, head_end).unwrap_or(("", css.len()));
            out.push_str(&head);
            out.push_str(" {");
            out.push_str(&expand_block(body));
            out.push('}');
            at = end;
        } else {
            out.push_str(&css[start..(head_end + 1).min(css.len())]);
            at = head_end + 1;
        }
    }
    out
}

/// Writes `@apply a hover:b` out as declarations, with nested rules for the variants.
fn applied(classes: &str) -> String {
    let mut out = String::new();
    for name in classes.split_whitespace().map(|c| c.trim_end_matches(';')) {
        let important = name.ends_with('!') || name.starts_with('!');
        let Some((rules, variants)) = super::rules_of(name.trim_matches('!')) else {
            continue;
        };
        // Every rule the class makes, its own nested ones (`&:hover`) as nested rules here.
        for rule in rules {
            let mut body: String = rule
                .decls
                .iter()
                .map(|(p, v)| {
                    format!(
                        "{p}: {v}{};",
                        if important && !v.ends_with("!important") {
                            " !important"
                        } else {
                            ""
                        }
                    )
                })
                .collect::<Vec<_>>()
                .join(" ");
            if let Some(selector) = rule.selector.as_deref().filter(|s| *s != "&") {
                body = format!("{selector} {{ {body} }}");
            }
            for at in rule.at_rules.iter().rev() {
                body = format!("{at} {{ {body} }}");
            }
            for v in variants.iter().rev() {
                body = nested(v, &body);
            }
            out.push_str(&body);
            out.push(' ');
        }
    }
    out
}

/// Wraps `body` in a variant's nested rule: `&:hover { … }`.
fn nested(variant: &str, body: &str) -> String {
    let mut all = String::new();
    for (selector, at_rules, _) in
        super::variants::apply_all("__self", &[variant]).unwrap_or_default()
    {
        let selector = selector.replace(".__self", "&");
        let mut out = if selector == "&" {
            body.to_string()
        } else {
            format!("{selector} {{ {body} }}")
        };
        for at in at_rules.iter().rev() {
            out = format!("{at} {{ {out} }}");
        }
        all.push_str(&out);
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stylesheet_declares_tokens_utilities_and_variants() {
        let mut c = Custom::default();
        read(
            "@theme { --color-brand: #f00; --font-display: Fraunces, serif; }\n\
             @utility content-auto { content-visibility: auto; }\n\
             @utility tab-* { tab-size: --value(integer); }\n\
             @custom-variant midnight (&:where([data-theme=\"midnight\"] *));",
            &mut c,
        );
        assert_eq!(c.theme["color-brand"], "#f00");
        assert_eq!(
            c.variants["midnight"],
            "&:where([data-theme=\"midnight\"] *)"
        );
        with(c, || {
            let decls = |u: &str| {
                utility(u)
                    .unwrap()
                    .into_iter()
                    .flat_map(|r| r.decls)
                    .collect::<Vec<_>>()
            };
            assert_eq!(
                decls("content-auto"),
                vec![("content-visibility".into(), "auto".into())]
            );
            assert_eq!(decls("tab-4"), vec![("tab-size".into(), "4".into())]);
            assert!(utility("tab-x").is_none());
            assert_eq!(var("color", "brand").as_deref(), Some("var(--color-brand)"));
        });
    }

    #[test]
    fn an_apps_spacing_and_leading_steps_are_utilities() {
        let mut c = Custom::default();
        read(
            "@theme { --spacing-xl: var(--s-xl); --leading-m: var(--lh-m); }",
            &mut c,
        );
        with(c, || {
            assert_eq!(
                super::super::theme::spacing("xl").as_deref(),
                Some("var(--spacing-xl)")
            );
            assert_eq!(
                super::super::theme::leading("m").as_deref(),
                Some("var(--leading-m)")
            );
            // The built-in scale is untouched.
            assert_eq!(super::super::theme::spacing("4").as_deref(), Some("1rem"));
        });
    }

    #[test]
    fn an_apps_container_widths_are_max_widths() {
        let mut c = Custom::default();
        read("@theme reference { --container-text: initial; }", &mut c);
        with(c, || {
            let (decls, _) = super::super::utilities::resolve("max-w", "text", false).unwrap();
            assert_eq!(decls[0].1, "var(--container-text)");
        });
    }

    #[test]
    fn a_reference_theme_names_tokens_without_writing_them() {
        let mut c = Custom::default();
        let css = "@theme reference { --color-primary-600: initial; --spacing-xl: initial; }\n@theme { --color-brand: #f00; }";
        read(css, &mut c);
        with(c.clone(), || {
            // Known to the utilities…
            assert_eq!(
                super::super::theme::color("primary-600").as_deref(),
                Some("var(--color-primary-600)")
            );
            // …but only the plain theme is written on :root.
            let root = root_rule();
            assert!(root.contains("--color-brand"), "{root}");
            assert!(!root.contains("--color-primary-600"), "{root}");
        });
        let served = expand(css, &c).unwrap();
        assert!(!served.contains("primary-600"), "{served}");
        assert!(served.contains("--color-brand"), "{served}");
    }

    #[test]
    fn an_apps_own_variant_follows_the_same_utility_without_it() {
        let mut c = Custom::default();
        read(
            "@custom-variant eu (&:where([data-theme=\"eu\"], [data-theme=\"eu\"] *));",
            &mut c,
        );
        with(c, || {
            let rank = |v: &[&str]| super::super::variants::apply("x", v).unwrap().2;
            // `eu:font-bold` after `font-normal`, `eu:hover:` after `hover:`.
            assert!(rank(&["eu"]) > rank(&[]));
            assert!(rank(&["eu", "hover"]) > rank(&["hover"]));
            // A state still follows a plain custom variant, and a width both.
            assert!(rank(&["hover"]) > rank(&["eu"]));
            assert!(rank(&["md"]) > rank(&["eu", "active"]));
        });
    }

    #[test]
    fn an_apps_own_colour_wins_over_the_kits_of_the_same_name() {
        let mut c = Custom::default();
        read(
            "@theme { --color-primary: var(--ecl-color-primary); }",
            &mut c,
        );
        with(c, || {
            assert_eq!(
                super::super::theme::color("primary").as_deref(),
                Some("var(--color-primary)")
            );
        });
        // Without one, the kit's token as before.
        assert_eq!(
            super::super::theme::color("primary").as_deref(),
            Some("var(--primary)")
        );
    }

    #[test]
    fn apply_and_variant_are_written_out() {
        let css = ".card { @apply p-4 hover:underline; }\n.x { @variant dark { color: red; } }\n@theme { --color-brand: #f00; }";
        let out = expand(css, &Custom::default()).unwrap();
        assert!(out.contains("padding: 1rem;"), "{out}");
        assert!(
            out.contains("&:hover { text-decoration-line: underline; }"),
            "{out}"
        );
        assert!(
            out.contains("@media (prefers-color-scheme: dark) {  color: red;  }"),
            "{out}"
        );
        assert!(out.contains(":root { --color-brand: #f00; }"), "{out}");
    }
}
