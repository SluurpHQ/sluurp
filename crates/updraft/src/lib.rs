//! A Rust port of [Tailwind CSS] v4: the same stylesheet from the same input, without Node.
//!
//! Updraft reads a stylesheet the way Tailwind's compiler does (`@import "tailwindcss"`, `@theme`,
//! `@utility`, `@custom-variant`, `@plugin`, `@apply`, …), finds the class names in a project's
//! sources with Tailwind's own scanner, and writes the utilities they use. Its output is byte for
//! byte what `@tailwindcss/cli` writes, which its test suite checks against Tailwind's own test
//! cases.
//!
//! # Examples
//!
//! Compiling a stylesheet for a known set of classes:
//!
//! ```
//! let css = updraft::compile_css(
//!     "@import \"tailwindcss/utilities\";",
//!     std::path::Path::new("."),
//!     &["flex".to_string(), "p-4".to_string()],
//! )?;
//! assert!(css.contains(".flex {"));
//! # Ok::<(), String>(())
//! ```
//!
//! With the `scan` feature, [`scan::build`] also finds the classes, as the CLI does.
//!
//! # Two engines
//!
//! - [`tw`] is the port of Tailwind's compiler, behind [`compile_css`] and [`compiler`]. Use it
//!   for Tailwind's output.
//! - [`generate`] and [`scan()`] are a faster generator for a known set of classes, which Sluurp
//!   serves stylesheets from as files change. It also reports the classes it could not generate
//!   ([`Sheet::unknown`]) and each class's conflict group ([`Sheet::groups`]).
//!
//! [Tailwind CSS]: https://tailwindcss.com
#![warn(missing_docs)]

#[cfg(test)]
mod conformance;
#[doc(hidden)]
pub mod css;
pub mod custom;
mod more;
mod parse;
// Tailwind's scanner and the ignore-file walker it is built on, vendored as modules (see their `CHANGES.md`).
#[cfg(feature = "scan")]
#[doc(hidden)]
#[allow(clippy::all, missing_docs, unused)]
pub mod ignore;
#[cfg(feature = "scan")]
#[doc(hidden)]
#[allow(clippy::all, missing_docs, unused)]
pub mod oxide;
#[cfg(feature = "scan")]
pub mod scan;
mod scope;
pub mod theme;
pub mod tw;
mod utilities;
mod variants;

pub use parse::escape;

/// Returns whether `name` is a utility class: `flex`, `bg-red-500/50`, or one a custom `@utility` declares.
pub fn is_utility(name: &str) -> bool {
    declarations_of(name).is_some()
}

use std::collections::{BTreeMap, BTreeSet, HashMap};

/// A generated stylesheet, with what went into it and what could not be generated.
#[derive(Debug, Clone, Default)]
pub struct Sheet {
    /// The stylesheet.
    pub css: String,
    /// Names that look like classes but are no utility, sorted.
    ///
    /// Reported rather than dropped, so a missing style can be found from the build rather than from the page.
    pub unknown: Vec<String>,
    /// Each class's conflict group (`p-4` and `px-2` are both padding), for merging class lists.
    ///
    /// Only the classes the sheet was made for, so it stays small enough to send to a browser.
    pub groups: BTreeMap<String, String>,
    /// The classes the sheet was made for.
    pub classes: BTreeSet<String>,
    /// The `@theme`, `@utility` and `@custom-variant` declarations in force when it was made.
    pub declared: custom::Custom,
    /// The rules made, before they are written out: for the Tailwind CLI's output (`compile`).
    pub(crate) rules: Vec<Rule>,
}

/// Generates one sheet for the classes of two, with the declarations of both (the second's winning).
///
/// One sheet is one cascade. Two sheets loaded one after the other would order a class of one against a class of the
/// other by load order rather than by Tailwind's order.
pub fn combined(first: &Sheet, second: &Sheet) -> Sheet {
    let mut declared = first.declared.clone();
    declared.merge(&second.declared);
    let classes: BTreeSet<String> = first.classes.union(&second.classes).cloned().collect();
    let mut sheet = custom::with(declared.clone(), || generate(&classes));
    sheet.declared = declared;
    sheet
}

/// Finds everything in `source` that might be a class name.
///
/// The scan is generous on purpose. Rather than parse JavaScript, JSX, HTML and template literals to know which
/// strings are class attributes, it takes every run of class-like characters and leaves it to the generator to reject
/// what is not a class. A false positive costs a failed lookup; a false negative would cost a missing style.
pub fn scan(source: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();

    // Import specifiers are the one part of a source file that reliably looks
    // like classes and never is: `lucide-react`, `class-variance-authority`,
    // `react-day-picker`. Skipping those lines costs nothing — nobody writes
    // a class in an import — and removes most of what would otherwise be
    // reported as an unimplemented utility.
    let source: String = source
        .lines()
        .filter(|line| {
            let trimmed = line.trim_start();
            !trimmed.starts_with("import ")
                && !trimmed.starts_with("export * from")
                && !trimmed.starts_with("from ")
                && !trimmed.starts_with("require(")
        })
        .collect::<Vec<_>>()
        .join("\n");

    let chars: Vec<char> = source.chars().collect();
    let mut current = String::new();
    let mut i = 0usize;

    let flush = |current: &mut String, found: &mut BTreeSet<String>| {
        if current.is_empty() {
            return;
        }
        let token = current.trim_matches(|c: char| matches!(c, ',' | ';' | '.' | '"' | '\''));
        if token.len() >= 2 && parse::class(token).is_some() {
            found.insert(token.to_string());
            // In a JavaScript string the source says `\\_` for the `\_` the
            // element ends up with (`"[&_.a\\_\\_b]:mt-2"`), so the class the
            // browser sees has one backslash where the source has two. Both
            // are kept: the source text is also what a JSX attribute, which
            // has no escapes, puts on the element.
            if token.contains("\\\\") {
                let unescaped = token.replace("\\\\", "\\");
                if parse::class(&unescaped).is_some() {
                    found.insert(unescaped);
                }
            }
        }
        current.clear();
    };

    while i < chars.len() {
        let c = chars[i];

        if c == '[' {
            // A `[` is either the start of an arbitrary value — `h-[10px]`,
            // `data-[state=open]`, `[&>svg]` — or the start of a JavaScript
            // array. Telling them apart matters more than it sounds: treating
            // an array literal as an arbitrary value swallows every class
            // inside it, so a component whose markup is built from an array
            // silently gets no styles at all.
            //
            // The discriminator is whitespace. A Tailwind arbitrary value
            // cannot contain any — that is the entire reason `_` exists as
            // its escape for a space — while an array of anything worth
            // putting in an array almost always does.
            //
            // A quote straight after a `[` that no class is written against
            // is an array of strings — `cn(["!me-16"])` — and never an
            // arbitrary value, which is always attached to its utility
            // (`content-['*']`) or opens with a selector (`[&>svg]`).
            let array_of_strings =
                current.is_empty() && matches!(chars.get(i + 1), Some('"' | '\'' | '`'));
            match (!array_of_strings)
                .then(|| arbitrary_span(&chars, i))
                .flatten()
            {
                Some(close) => {
                    for c in &chars[i..=close] {
                        current.push(*c);
                    }
                    i = close + 1;
                    continue;
                }
                None => {
                    flush(&mut current, &mut found);
                    i += 1;
                    continue;
                }
            }
        }

        // Tailwind 4's variable shorthand, `size-(--cell-size)` or `bg-(color:--brand)`: a `(` right after the
        // utility's `-`, holding no whitespace, is part of the class up to its `)`; elsewhere it is a call.
        if c == '(' && current.ends_with('-') {
            let mut depth = 0usize;
            let close = (i..chars.len().min(i + 200)).find(|&j| {
                match chars[j] {
                    '(' => depth += 1,
                    ')' => depth -= 1,
                    _ => {}
                }
                depth == 0 || chars[j].is_whitespace()
            });
            if let Some(close) = close.filter(|&j| chars[j] == ')' && j > i + 1) {
                current.extend(&chars[i..=close]);
                i = close + 1;
                continue;
            }
        }

        // Whitespace ends a token; so does anything that cannot appear in a
        // class name, which is most of the punctuation a source file is made of.
        let ends_token = c.is_whitespace()
            || matches!(
                c,
                '`' | '{'
                    | '}'
                    | '$'
                    | '<'
                    | '>'
                    | '='
                    | '+'
                    | '('
                    | ')'
                    | '"'
                    | '\''
                    | ','
                    | ';'
                    | ']'
            );
        if ends_token {
            flush(&mut current, &mut found);
        } else {
            current.push(c);
        }
        i += 1;
    }

    flush(&mut current, &mut found);
    found
}

/// Returns where a family stands in the cascade: 0 for a shorthand, 1 for an axis or a side of one, 2 for anything
/// else, so the narrower one written beside the wider wins, whichever the parser happened to list first.
fn tier(family: &str) -> usize {
    match family {
        "p" | "m" | "inset" | "rounded" | "border" | "gap" | "size" | "overflow" | "scroll-m"
        | "scroll-p" | "overscroll" => 0,
        "px" | "py" | "mx" | "my" | "inset-x" | "inset-y" | "border-x" | "border-y" | "gap-x"
        | "gap-y" | "overflow-x" | "overflow-y" | "scroll-mx" | "scroll-my" | "scroll-px"
        | "scroll-py" | "overscroll-x" | "overscroll-y" | "rounded-t" | "rounded-b"
        | "rounded-l" | "rounded-r" | "rounded-s" | "rounded-e" | "w" | "h" | "mask-x-from"
        | "mask-x-to" | "mask-y-from" | "mask-y-to" => 1,
        _ => 2,
    }
}

fn arbitrary_span(chars: &[char], open: usize) -> Option<usize> {
    // Long enough for a layered shadow (EU's is past 150), short enough that
    // an array without spaces is still not read as one class.
    const LONGEST: usize = 400;
    let mut depth = 0i32;
    // A value closes what it opens: its brackets, its parentheses, its
    // quotes. Text that only looks like one — a CSS attribute selector
    // `[class*="text-[var(--c-p"]` — does not, and a rule made from it
    // (`color: var(--c-p"`) would leave a string open that swallows the rest
    // of the stylesheet.
    let mut parens = 0i32;
    let mut quote: Option<char> = None;
    for (offset, c) in chars[open..].iter().enumerate() {
        if offset > LONGEST {
            return None;
        }
        if let Some(q) = quote {
            if *c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\'' | '"' => quote = Some(*c),
            '(' => parens += 1,
            ')' => {
                parens -= 1;
                if parens < 0 {
                    return None;
                }
            }
            '[' => depth += 1,
            ']' => {
                depth -= 1;
                if depth == 0 {
                    return (parens == 0).then_some(open + offset);
                }
            }
            c if c.is_whitespace() => return None,
            _ => {}
        }
    }
    None
}

/// Prepends `content: var(--tw-content)` when a `before:` or `after:` variant is in play, unless the utility sets
/// `content` itself.
fn with_pseudo_content(
    declarations: Vec<(String, String)>,
    variants: &[&str],
) -> Vec<(String, String)> {
    let targets_pseudo = variants.iter().any(|v| *v == "before" || *v == "after");
    if !targets_pseudo
        || declarations
            .iter()
            .any(|(property, _)| property == "content")
    {
        return declarations;
    }
    let mut out = vec![("content".to_string(), "var(--tw-content)".to_string())];
    out.extend(declarations);
    out
}

/// Returns whether `utility` is shaped like a utility whose family is simply missing.
///
/// The scanner is generous on purpose, so most of what reaches here is not a
/// class. The line drawn: lower case, hyphenated or bracketed, and nothing in
/// it that a class name cannot contain. `backdrop-blur-sm` passes and is a
/// real gap; `props.className` does not.
fn looks_like_a_utility(utility: &str) -> bool {
    if !utility.contains('-') && !utility.contains('[') {
        return false;
    }
    // `data-slot`, `aria-label`: attribute names, which appear in markup far
    // more often than the variants that share their prefix. A variant always
    // carries a bracket — `data-[state=open]` — so the bare form is not one.
    for prefix in ["data-", "aria-"] {
        if utility
            .strip_prefix(prefix)
            .is_some_and(|tail| !tail.starts_with('['))
        {
            return false;
        }
    }
    // `[api, setApi]`: destructuring, not an arbitrary value. No CSS value
    // contains a comma followed by a space, because a class attribute cannot
    // contain a space at all.
    if utility.contains(", ") {
        return false;
    }
    // An arbitrary value follows a hyphen — `w-[10px]`, `data-[open]` — or
    // begins the class, as `[&>svg]` does. A bracket sitting directly after
    // a word is a property or an index: `config[key]`, `payload[k]`.
    if let Some(open) = utility.find('[')
        && open > 0
        && !utility[..open].ends_with('-')
    {
        return false;
    }
    // `teams[0]`: an index, not an arbitrary value. No utility takes a bare
    // number in brackets, because a number with no unit is not a CSS value
    // for anything a bracket would be used for.
    if let Some(open) = utility.find('[')
        && let Some(close) = utility.rfind(']')
        && close > open
        && utility[open + 1..close].chars().all(|c| c.is_ascii_digit())
        && !utility[open + 1..close].is_empty()
    {
        return false;
    }
    let outside_brackets: String = {
        let mut depth = 0i32;
        utility
            .chars()
            .filter(|c| {
                match c {
                    '[' => depth += 1,
                    ']' => depth -= 1,
                    _ => {}
                }
                depth == 0 && *c != ']'
            })
            .collect()
    };
    !outside_brackets.contains('.')
        && !outside_brackets.contains('(')
        && outside_brackets.chars().all(|c| !c.is_ascii_uppercase())
}

/// One rule, before it is written out.
#[derive(Clone, Default, Debug)]
pub(crate) struct Rule {
    pub(crate) order: usize,
    pub(crate) at_rules: Vec<String>,
    pub(crate) selector: String,
    pub(crate) declarations: Vec<(String, String)>,
    pub(crate) important: bool,
    /// The class it is for, as written.
    pub(crate) candidate: String,
}

/// What one class made, kept for the next rebuild.
struct Made {
    rules: Vec<Rule>,
    groups: Vec<(String, String)>,
    unknown: bool,
}

thread_local! {
    /// Each class's rules, for the theme and custom CSS they were made under.
    static CACHE: std::cell::RefCell<(u64, HashMap<String, Made>)> = std::cell::RefCell::new((0, HashMap::new()));
}

/// Generates the rules one class makes onto `rules`, and its group and whether it is unknown onto `sheet`.
fn one_class(name: &str, rules: &mut Vec<Rule>, sheet: &mut Sheet) {
    // Under `@theme prefix(tw)` a class is `tw:` and the rest; one without it is no utility.
    let prefix = custom::prefix();
    let inner = match &prefix {
        Some(p) => match name
            .strip_prefix(p.as_str())
            .and_then(|r| r.strip_prefix(':'))
        {
            Some(rest) => rest,
            None => return,
        },
        None => name,
    };
    let Some(parsed) = parse::class(inner) else {
        return;
    };

    // A trailing hyphen is a token the scanner cut short rather than a
    // class: it comes from an interpolation — `w-${size}` leaves `w-`
    // behind — and no utility ends in a bare hyphen. Checked on the
    // whole name, because the variant in front of it is real and only
    // the utility was truncated.
    if name.ends_with('-') {
        return;
    }

    // `group` and `peer` are markers, not utilities: they declare nothing
    // and exist only so that `group-hover:` on a descendant has something
    // to point at. A name — `group/menu-item` — tells nested ones apart.
    // Emitting a rule for them would be wrong; reporting them as
    // unimplemented would be worse.
    let marker = parsed.utility.split('/').next().unwrap_or("");
    if matches!(marker, "group" | "peer") {
        return;
    }

    // A class the app made with `@utility`: after the core one of its name, if there is one.
    let whole_name = if parsed.negative {
        format!("-{}", parsed.utility)
    } else {
        parsed.utility.to_string()
    };
    if let Some(made) = custom::utility(&whole_name) {
        let escaped = parse::escape(name);
        for (selector, at_rules, screen) in
            variants::apply_all(&escaped, &parsed.variants).unwrap_or_default()
        {
            for rule in &made {
                let mut at = at_rules.clone();
                at.extend(rule.at_rules.iter().cloned());
                rules.push(Rule {
                    order: screen * 10_000 + 9_999,
                    at_rules: at,
                    selector: rule.selector.as_deref().map_or(selector.clone(), |s| {
                        selector
                            .split(", ")
                            .map(|one| s.replace('&', one))
                            .collect::<Vec<_>>()
                            .join(", ")
                    }),
                    declarations: rule.decls.clone(),
                    important: parsed.important,
                    ..Default::default()
                });
            }
            sheet
                .groups
                .insert(name.to_string(), format!("@utility {whole_name}"));
        }
        let core =
            family_of(parsed.utility).and_then(|(f, v)| utilities::resolve(f, v, parsed.negative));
        if core.is_none() {
            return;
        }
    }

    // An arbitrary property — `[--cell-size:2rem]` — has no family at
    // all, so it is tried before the family table rather than after it.
    if let Some((declarations, group)) = utilities::arbitrary_property(parsed.utility) {
        let escaped = parse::escape(name);
        for (selector, at_rules, screen) in
            variants::apply_all(&escaped, &parsed.variants).unwrap_or_default()
        {
            rules.push(Rule {
                order: screen * 10_000,
                at_rules,
                selector,
                declarations: declarations.clone(),
                important: parsed.important,
                ..Default::default()
            });
            sheet.groups.insert(name.to_string(), group.to_string());
        }
        return;
    }

    let Some((family, value)) = family_of(parsed.utility) else {
        // No family matched at all. Almost always this is an identifier
        // the scanner picked up rather than a class, so reporting it
        // would bury the real misses — except when it is shaped
        // unmistakably like a utility, which is worth knowing about.
        if looks_like_a_utility(parsed.utility) {
            sheet.unknown.push(name.to_string());
        }
        return;
    };
    let Some((declarations, group)) = utilities::resolve(family, value, parsed.negative) else {
        // A known family with a value it could not resolve — `bg-teal-400`
        // against a palette that has no teal. Always worth reporting:
        // somebody wrote a class expecting it to do something.
        sheet.unknown.push(name.to_string());
        return;
    };
    let escaped = parse::escape(name);
    let Some(branches) = variants::apply_all(&escaped, &parsed.variants) else {
        sheet.unknown.push(name.to_string());
        return;
    };

    // A pseudo-element with no `content` generates no box, so a rule that
    // targets one has to say so. Emitted by the variant rather than by
    // preflight, so only the pseudo-elements somebody styled become real.
    let mut declarations = with_pseudo_content(declarations, &parsed.variants);
    // With variants after the pseudo-element (`before:hover:`), its `content` is a rule of its own, made
    // by the variants up to it: the box exists whether or not it is hovered.
    let pseudo = parsed
        .variants
        .iter()
        .position(|v| *v == "before" || *v == "after");
    let content_rules = match pseudo {
        Some(at)
            if at + 1 < parsed.variants.len()
                && declarations
                    .first()
                    .is_some_and(|(p, v)| p == "content" && v == "var(--tw-content)") =>
        {
            let content = declarations.remove(0);
            variants::apply_all(&escaped, &parsed.variants[..=at])
                .unwrap_or_default()
                .into_iter()
                .map(|(s, at, screen)| (s, at, screen, content.clone()))
                .collect()
        }
        _ => Vec::new(),
    };

    // Within a breakpoint, order by family so that a later-listed family
    // wins — which is how `pt-0` beats `p-4` without either knowing.
    // FAMILIES is longest-first for parsing — `px` must be tried before
    // `p` — so its order says nothing about the cascade. A shorthand
    // comes first, then an axis or a side, then the rest: `px-0` after
    // `p-6`, `rounded-t-none` after `rounded-xl`, `w-4` after `size-8`,
    // as Tailwind has it.
    let family_index = utilities::FAMILIES
        .iter()
        .position(|f| *f == family)
        .or_else(|| {
            more::FAMILIES
                .iter()
                .position(|f| *f == family)
                .map(|i| utilities::FAMILIES.len() + i)
        })
        .map(|i| tier(family) * 1_000 + i)
        .unwrap_or(9_999);
    let first_rule = rules.len();
    let also = utilities::also_themed(parsed.utility, family, parsed.negative);
    // A variant's own declarations beside its `@slot`: rules of their own, by the same way otherwise.
    for (i, v) in parsed.variants.iter().enumerate() {
        for (hidden, decls) in custom::extras(v) {
            let mut names = parsed.variants.clone();
            names[i] = hidden.as_str();
            for (selector, at_rules, screen) in
                variants::apply_all(&escaped, &names).unwrap_or_default()
            {
                rules.push(Rule {
                    order: screen * 10_000 + family_index,
                    at_rules,
                    selector,
                    declarations: decls.clone(),
                    important: false,
                    ..Default::default()
                });
            }
        }
    }
    for (selector, at_rules, screen, content) in content_rules {
        rules.push(Rule {
            order: screen * 10_000 + family_index,
            at_rules,
            selector,
            declarations: vec![content],
            important: parsed.important,
            ..Default::default()
        });
    }
    // One rule per way the variants hold (a `@custom-variant` may have several).
    for (selector, at_rules, screen) in branches {
        // `space-*` and `divide-*` describe the gaps between children, so
        // the rule belongs to the children: every child but the last, at no
        // specificity, so a child's own margin still wins.
        let on = |suffix: &str, wrap: bool| -> String {
            selector
                .split(", ")
                .map(|s| {
                    if wrap {
                        format!(":where({s}{suffix})")
                    } else {
                        format!("{s}{suffix}")
                    }
                })
                .collect::<Vec<_>>()
                .join(", ")
        };
        let selector = if family.starts_with("space-") || family.starts_with("divide") {
            on(" > :not(:last-child)", true)
        } else if family == "placeholder" {
            on("::placeholder", false)
        } else {
            selector
        };
        for (decls, _) in &also {
            rules.push(Rule {
                order: screen * 10_000 + family_index,
                at_rules: at_rules.clone(),
                selector: selector.clone(),
                declarations: decls.clone(),
                important: parsed.important,
                ..Default::default()
            });
        }
        rules.push(Rule {
            order: screen * 10_000 + family_index,
            at_rules,
            selector,
            declarations: declarations.clone(),
            important: parsed.important,
            ..Default::default()
        });
    }
    // What only some browsers take goes in a rule of its own after the
    // rest, under `@supports`, so the others keep the fallback.
    for i in first_rule..rules.len() {
        let (plain, enhanced) = utilities::enhancements(std::mem::take(&mut rules[i].declarations));
        rules[i].declarations = plain;
        for (condition, declarations) in enhanced {
            let mut at_rules = rules[i].at_rules.clone();
            at_rules.push(condition);
            rules.push(Rule {
                at_rules,
                declarations,
                selector: rules[i].selector.clone(),
                ..rules[i].clone()
            });
        }
    }

    sheet.groups.insert(name.to_string(), group.to_string());
}

/// Generates the stylesheet for `classes`, under the declarations in force (see [`custom::with`]).
///
/// The last sheet is kept: the same classes under the same declarations return it without generating again.
pub fn generate(classes: &BTreeSet<String>) -> Sheet {
    let (inline, excluded) = custom::sources();
    let all: BTreeSet<String>;
    let classes = if inline.is_empty() && excluded.is_empty() {
        classes
    } else {
        all = classes
            .union(&inline)
            .filter(|c| !excluded.contains(*c))
            .cloned()
            .collect();
        &all
    };
    // The same classes under the same declarations: the same stylesheet, as last time.
    let fingerprint = custom::fingerprint();
    if let Some(sheet) = LAST.with(|l| {
        l.borrow()
            .as_ref()
            .filter(|(f, s)| *f == fingerprint && &s.classes == classes)
            .map(|(_, s)| s.clone())
    }) {
        return sheet;
    }
    let sheet = build(classes);
    LAST.with(|l| *l.borrow_mut() = Some((fingerprint, sheet.clone())));
    sheet
}

/// Forgets every remembered scan, class and stylesheet, so the next sheet is generated from scratch.
pub fn forget() {
    scanned().lock().unwrap().clear();
    LAST.with(|l| *l.borrow_mut() = None);
    CACHE.with(|c| *c.borrow_mut() = (0, HashMap::new()));
}

thread_local! {
    /// The last stylesheet made, and what it was made under.
    static LAST: std::cell::RefCell<Option<(u64, Sheet)>> = const { std::cell::RefCell::new(None) };
}

fn build(classes: &BTreeSet<String>) -> Sheet {
    let mut sheet = Sheet {
        classes: classes.clone(),
        ..Sheet::default()
    };
    let mut rules: Vec<Rule> = Vec::new();

    // A long-running compiler (a dev server, `--watch`) remembers each class's rules, as Tailwind does: a
    // rebuild works out only the classes it has not seen, until the theme or custom CSS changes.
    let fingerprint = custom::fingerprint();
    CACHE.with(|cache| {
        let mut cache = cache.borrow_mut();
        if cache.0 != fingerprint {
            *cache = (fingerprint, HashMap::new());
        }
        for name in classes {
            if let Some(made) = cache.1.get(name) {
                rules.extend(made.rules.iter().cloned());
                sheet.groups.extend(made.groups.iter().cloned());
                if made.unknown {
                    sheet.unknown.push(name.clone());
                }
                continue;
            }
            let (r0, u0) = (rules.len(), sheet.unknown.len());
            let mut groups = BTreeMap::new();
            std::mem::swap(&mut groups, &mut sheet.groups);
            one_class(name, &mut rules, &mut sheet);
            for rule in &mut rules[r0..] {
                rule.candidate = name.clone();
            }
            std::mem::swap(&mut groups, &mut sheet.groups);
            let made = Made {
                rules: rules[r0..].to_vec(),
                groups: groups.clone().into_iter().collect(),
                unknown: sheet.unknown.len() > u0,
            };
            sheet.groups.extend(groups);
            cache.1.insert(name.clone(), made);
        }
    });

    sheet.rules = rules.clone();
    let (wrap, important) = custom::utilities_wrap();
    for rule in &mut rules {
        rule.important |= important;
        if let Some(wrap) = &wrap {
            rule.selector = rule
                .selector
                .split(", ")
                .map(|s| format!("{wrap} {s}"))
                .collect::<Vec<_>>()
                .join(", ");
        }
    }
    rules.sort_by(|a, b| a.order.cmp(&b.order).then(a.selector.cmp(&b.selector)));

    // In Tailwind 4's layers: an app's own CSS, unlayered, beats a utility, and a
    // utility beats preflight whatever the order of the files. Registrations stay
    // outside: they belong to no layer.
    let mut css = String::with_capacity(rules.len() * 64 + 2048);
    let (registered, base): (Vec<&str>, Vec<&str>) =
        PREAMBLE.lines().partition(|l| l.starts_with("@property "));
    css.push_str("@layer theme, base, components, utilities;\n");
    for line in registered {
        css.push_str(line);
        css.push('\n');
    }
    css.push_str("@layer theme {\n");
    css.push_str(&custom::root_rule());
    css.push_str("}\n@layer base {\n");
    css.push_str(&base.join("\n"));
    css.push_str("\n}\n@layer utilities {\n");

    // Group consecutive rules that share an at-rule, so the output is not one
    // `@media` block per declaration.
    let mut open: Option<Vec<String>> = None;
    for rule in &rules {
        if open.as_ref() != Some(&rule.at_rules) {
            if let Some(previous) = &open {
                for _ in previous {
                    css.push_str("}\n");
                }
            }
            for at in &rule.at_rules {
                css.push_str(at);
                css.push_str(" {\n");
            }
            open = Some(rule.at_rules.clone());
        }
        css.push_str(&rule.selector);
        css.push_str(" {");
        for (property, value) in &rule.declarations {
            css.push_str(&format!(
                " {property}: {value}{};",
                if rule.important { " !important" } else { "" }
            ));
        }
        css.push_str(" }\n");
    }
    if let Some(previous) = &open {
        for _ in previous {
            css.push_str("}\n");
        }
    }
    css.push_str("}\n");

    sheet.css = css;
    sheet.unknown.sort();
    sheet.unknown.dedup();
    sheet
}

/// Generates the stylesheet for the classes in `sources`, under what their CSS declares (`@theme`, `@utility`,
/// `@custom-variant`).
pub fn generate_from<'a>(sources: impl IntoIterator<Item = &'a str>) -> Sheet {
    let sources: Vec<&str> = sources.into_iter().collect();
    let mut declared = custom::Custom::sluurp();
    for source in &sources {
        custom::read(source, &mut declared);
    }
    let classes = scan_all(sources.iter().copied());
    let mut sheet = custom::with(declared.clone(), || generate(&classes));
    sheet.declared = declared;
    sheet
}

/// Returns Updraft's version as it is shown: the Tailwind version it matches, `u`, and its own release (`4.3.3u00`).
///
/// The crate's version encodes it as `4.3.300`: Tailwind's patch times 100 plus Updraft's release. That keeps the
/// order and is a version crates.io accepts.
pub fn version() -> String {
    let patch: u32 = env!("CARGO_PKG_VERSION_PATCH").parse().unwrap_or(0);
    format!(
        "{}.{}.{}u{:02}",
        env!("CARGO_PKG_VERSION_MAJOR"),
        env!("CARGO_PKG_VERSION_MINOR"),
        patch / 100,
        patch % 100
    )
}

/// Compiles `input` as Tailwind's CLI does, with the utilities for `candidates`.
///
/// Imports resolve from `base`: relative paths, then packages in `node_modules`, then Tailwind's own stylesheets
/// (`tailwindcss`, `tailwindcss/utilities`, …), which are built in.
///
/// # Errors
///
/// Returns Tailwind's message when the input does not compile: an import that cannot be resolved, an unknown
/// `@apply` class, a malformed `@theme`.
pub fn compile_css(
    input: &str,
    base: &std::path::Path,
    candidates: &[String],
) -> Result<String, String> {
    let mut compiler = tw::compile(input, base, &load_stylesheet)?;
    Ok(compiler.build(candidates))
}

/// Returns the compiler for `input`, to read its `@source` declarations before building.
///
/// # Errors
///
/// As [`compile_css`].
pub fn compiler(input: &str, base: &std::path::Path) -> Result<tw::Compiler, String> {
    tw::compile(input, base, &load_stylesheet)
}

/// Like [`compiler`], with each node knowing it came from the file `from`, for source maps.
///
/// # Errors
///
/// As [`compile_css`].
pub fn compiler_from(
    input: &str,
    base: &std::path::Path,
    from: &str,
) -> Result<tw::Compiler, String> {
    tw::compile_from(input, base, &load_stylesheet, Some(from), None)
}

/// Like [`compiler_from`], with a JavaScript host to run `@plugin` and `@config` modules.
///
/// # Errors
///
/// As [`compile_css`], and when the host fails to load or run a module.
pub fn compiler_with(
    input: &str,
    base: &std::path::Path,
    from: Option<&str>,
    host: Option<&dyn tw::js::JsHost>,
) -> Result<tw::Compiler, String> {
    tw::compile_from(input, base, &load_stylesheet, from, host)
}

/// Tailwind's stylesheets as the npm package has them, by the names its `exports` give them.
fn tailwind_file(id: &str) -> Option<(&'static str, &'static str)> {
    let rest = id.strip_prefix("tailwindcss")?;
    Some(match rest {
        "" | "/index.css" | "/index" => ("index.css", TAILWIND_INDEX),
        "/theme.css" | "/theme" => ("theme.css", TAILWIND_THEME),
        "/preflight.css" | "/preflight" => ("preflight.css", TAILWIND_PREFLIGHT),
        "/utilities.css" | "/utilities" => ("utilities.css", TAILWIND_UTILITIES),
        _ => return None,
    })
}

/// Loads an `@import`'s stylesheet: Tailwind's own, a file next to the importing one, or a package's in `node_modules`.
fn load_stylesheet(id: &str, base: &std::path::Path) -> Result<tw::Loaded, String> {
    use std::path::{Path, PathBuf};
    let read = |path: PathBuf| -> Option<tw::Loaded> {
        let content = std::fs::read_to_string(&path).ok()?;
        // Links followed to the real file, as Node's resolver does.
        let path = dunce::canonicalize(&path).unwrap_or(path);
        let base = path.parent().map(Path::to_path_buf).unwrap_or_default();
        Some(tw::Loaded {
            path,
            base,
            content,
        })
    };
    let with_css = |p: PathBuf| -> Option<tw::Loaded> {
        if p.is_file() {
            return read(p);
        }
        let mut css = p.clone().into_os_string();
        css.push(".css");
        let css = PathBuf::from(css);
        if css.is_file() {
            return read(css);
        }
        None
    };
    let relative = id.starts_with("./")
        || id.starts_with("../")
        || id.starts_with('/')
        || Path::new(id).is_absolute();
    if relative {
        if let Some(l) = with_css(base.join(id)) {
            return Ok(l);
        }
    } else {
        // A package: the nearest `node_modules` that has it, then Tailwind's own as the CLI ships them. A path in
        // it by the package's `exports` (`shadcn/tailwind.css` is shadcn's `./dist/tailwind.css`), with the
        // conditions Tailwind's resolver asks for (`style`, then `default`), else as written.
        let n = if id.starts_with('@') { 2 } else { 1 };
        let mut parts = id.splitn(n + 1, '/');
        let name: Vec<&str> = parts.by_ref().take(n).collect();
        let (name, sub) = (name.join("/"), parts.next());
        let key = sub.map_or(".".to_string(), |s| format!("./{s}"));
        let mut dir = Some(base);
        while let Some(d) = dir {
            let package = d.join("node_modules").join(&name);
            if package.is_dir() {
                let pkg = std::fs::read_to_string(package.join("package.json"))
                    .ok()
                    .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok());
                let exported = pkg
                    .as_ref()
                    .and_then(|p| p.get("exports")?.get(&key))
                    .and_then(|e| match e {
                        serde_json::Value::String(s) => Some(s.as_str()),
                        serde_json::Value::Object(m) => ["style", "default"]
                            .iter()
                            .find_map(|k| m.get(*k)?.as_str()),
                        _ => None,
                    });
                let path = match (exported, sub) {
                    (Some(e), _) => e,
                    (None, Some(s)) => s,
                    (None, None) => pkg
                        .as_ref()
                        .and_then(|p| p.get("style"))
                        .and_then(|s| s.as_str())
                        .unwrap_or("index.css"),
                };
                if let Some(l) = with_css(package.join(path.trim_start_matches("./"))) {
                    return Ok(l);
                }
            }
            dir = d.parent();
        }
        if let Some((name, content)) = tailwind_file(id) {
            let base = PathBuf::from("node_modules").join("tailwindcss");
            return Ok(tw::Loaded {
                path: base.join(name),
                base,
                content: content.to_string(),
            });
        }
    }
    Err(format!("Can't resolve '{id}' in '{}'", base.display()))
}

/// Compiles `input` for the classes found in `sources`, as [`compile_css`] does.
///
/// A compile error is written into the sheet as a comment rather than returned.
pub fn compile<'a>(input: &str, sources: impl IntoIterator<Item = &'a str>) -> Sheet {
    let classes: Vec<String> = scan_all(sources).into_iter().collect();
    let base = std::env::current_dir().unwrap_or_default();
    let css = compile_css(input, &base, &classes).unwrap_or_else(|e| format!("/* {e} */\n"));
    Sheet {
        css,
        ..Sheet::default()
    }
}

const TAILWIND_INDEX: &str = include_str!("../tailwind/index.css");
const TAILWIND_UTILITIES: &str = include_str!("../tailwind/utilities.css");
const TAILWIND_THEME: &str = include_str!("../tailwind/theme.css");
const TAILWIND_PREFLIGHT: &str = include_str!("../tailwind/preflight.css");

/// Minifies `css` the simple way: comments, spacing and each block's last `;` removed.
///
/// For Tailwind's `--minify`, which also optimizes, the CLI uses Lightning CSS.
pub fn minify(css: &str) -> String {
    let mut out = String::with_capacity(css.len());
    let mut chars = css.chars().peekable();
    let mut quote: Option<char> = None;
    let mut space = false;
    while let Some(c) = chars.next() {
        if let Some(q) = quote {
            out.push(c);
            if c == '\\' {
                if let Some(n) = chars.next() {
                    out.push(n);
                }
            } else if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '/' if chars.peek() == Some(&'*') => {
                chars.next();
                let keep = chars.peek() == Some(&'!');
                let mut comment = String::from("/*");
                let mut prev = ' ';
                for n in chars.by_ref() {
                    comment.push(n);
                    if prev == '*' && n == '/' {
                        break;
                    }
                    prev = n;
                }
                if keep {
                    out.push_str(&comment);
                }
            }
            '"' | '\'' => {
                if space && needs_space(&out) {
                    out.push(' ');
                }
                space = false;
                quote = Some(c);
                out.push(c);
            }
            c if c.is_whitespace() => space = true,
            '{' | '}' | ';' | ':' | ',' | '>' | '~' => {
                if c == '}' && out.ends_with(';') {
                    out.pop();
                }
                // A space before `:` is a descendant in a selector (`a :hover`): kept.
                if c == ':' && space && needs_space(&out) {
                    out.push(' ');
                }
                space = false;
                out.push(c);
            }
            c => {
                if space && needs_space(&out) {
                    out.push(' ');
                }
                space = false;
                out.push(c);
            }
        }
    }
    out
}

fn needs_space(out: &str) -> bool {
    !out.is_empty() && !out.ends_with(['{', '}', ';', ':', ',', '>', '~', '(', ' '])
}

/// Finds the classes in all of `sources`, scanning those not seen before in parallel.
///
/// Each source's classes are remembered by a hash of its contents, so an unchanged file is not scanned again (as
/// Tailwind's scanner skips one whose modified time has not changed). Past 20 000 sources, only the last call's are
/// kept.
pub fn scan_all<'a>(sources: impl IntoIterator<Item = &'a str>) -> BTreeSet<String> {
    use rayon::prelude::*;
    use std::hash::{Hash, Hasher};
    let kept = scanned();

    let sources: Vec<&str> = sources.into_iter().collect();
    let keyed: Vec<(u64, &str)> = sources
        .par_iter()
        .map(|s| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            s.hash(&mut h);
            (h.finish(), *s)
        })
        .collect();
    let known: Vec<Option<std::sync::Arc<BTreeSet<String>>>> = {
        let kept = kept.lock().unwrap();
        keyed.iter().map(|(k, _)| kept.get(k).cloned()).collect()
    };
    let fresh: Vec<(u64, std::sync::Arc<BTreeSet<String>>)> = keyed
        .par_iter()
        .zip(&known)
        .filter(|(_, k)| k.is_none())
        .map(|((key, source), _)| (*key, std::sync::Arc::new(scan(source))))
        .collect();

    // One sorted list, then the set built from it at once: far quicker than inserting class by class.
    let mut names: Vec<&String> = known
        .iter()
        .flatten()
        .chain(fresh.iter().map(|(_, s)| s))
        .flat_map(|s| s.iter())
        .collect();
    names.par_sort_unstable();
    names.dedup();
    let all: BTreeSet<String> = names.into_iter().cloned().collect();
    let mut kept = kept.lock().unwrap();
    kept.extend(fresh);
    if kept.len() > 20_000 {
        let used: std::collections::HashSet<u64> = keyed.iter().map(|(k, _)| *k).collect();
        kept.retain(|k, _| used.contains(k));
    }
    all
}

type Scanned = std::sync::Mutex<HashMap<u64, std::sync::Arc<BTreeSet<String>>>>;

/// Returns each source's classes, by a hash of its contents.
fn scanned() -> &'static Scanned {
    static SCANNED: std::sync::OnceLock<Scanned> = std::sync::OnceLock::new();
    SCANNED.get_or_init(Default::default)
}

/// Returns the CSS rules generated for `class`, or an empty string for a class that is not a utility.
///
/// Meant for documentation that cannot drift from what is generated.
pub fn rules_for(class: &str) -> String {
    let sheet = generate(&BTreeSet::from([class.to_string()]));
    let body = sheet
        .css
        .split_once("@layer utilities {\n")
        .map_or(sheet.css.as_str(), |(_, b)| b);
    body.trim_end()
        .strip_suffix('}')
        .unwrap_or(body)
        .trim()
        .to_string()
}

/// Returns a utility's family from the main table or the newer one: the longest name that fits.
fn family_of(utility: &str) -> Option<(&'static str, &str)> {
    let main = parse::split(utility, utilities::FAMILIES);
    let more = parse::split(utility, more::FAMILIES);
    match (main, more) {
        (Some(a), Some(b)) => Some(if b.0.len() > a.0.len() { b } else { a }),
        (a, b) => a.or(b),
    }
}

/// Returns every rule one class makes, with its variants, for `@apply` inside `@utility`: an `@utility`'s nested rules
/// too, which `@apply` brings along.
fn rules_of(name: &str) -> Option<(Vec<custom::UtilityRule>, Vec<String>)> {
    let parsed = parse::class(name)?;
    let variants = parsed.variants.iter().map(|v| v.to_string()).collect();
    let whole_name = if parsed.negative {
        format!("-{}", parsed.utility)
    } else {
        parsed.utility.to_string()
    };
    if let Some(made) = custom::utility(&whole_name) {
        return Some((made, variants));
    }
    let (decls, variants) = declarations_of(name)?;
    let important = parsed.important;
    let decls = decls
        .into_iter()
        .map(|(p, v)| {
            (
                p,
                if important {
                    format!("{v} !important")
                } else {
                    v
                },
            )
        })
        .collect();
    Some((
        vec![custom::UtilityRule {
            selector: None,
            at_rules: Vec::new(),
            decls,
        }],
        variants,
    ))
}

/// Returns one class's declarations and its variants, for `@apply`.
fn declarations_of(name: &str) -> Option<(Vec<utilities::Decl>, Vec<String>)> {
    let parsed = parse::class(name)?;
    let variants = parsed.variants.iter().map(|v| v.to_string()).collect();
    let whole_name = if parsed.negative {
        format!("-{}", parsed.utility)
    } else {
        parsed.utility.to_string()
    };
    if let Some(made) = custom::utility(&whole_name) {
        let decls = made
            .into_iter()
            .filter(|r| r.selector.is_none() && r.at_rules.is_empty())
            .flat_map(|r| r.decls)
            .collect();
        return Some((decls, variants));
    }
    if let Some((decls, _)) = utilities::arbitrary_property(parsed.utility) {
        return Some((decls, variants));
    }
    let (family, value) = family_of(parsed.utility)?;
    let (decls, _) = utilities::resolve(family, value, parsed.negative)?;
    Some((decls, variants))
}

/// The keyframes and base custom properties the utilities refer to.
///
/// Emitted always rather than only when used: they are a few hundred bytes,
/// and an `animate-in` whose keyframes were scanned out of existence is the
/// kind of bug that only appears in the one state nobody tested.
const PREAMBLE: &str = r#"/* Generated by Sluurp. Do not edit: edit the classes in your source. */

/* ---------------------------------------------------------------- preflight

   The subset of Tailwind's base layer that component styling depends on,
   rather than the whole of it.

   This is not housekeeping. A utility like `px-3` with no `py` beside it
   assumes the vertical padding is already zero, and a browser's default
   button padding is 1px — so without this, every small button in every
   kit component is two pixels taller than it should be, and no amount of
   getting the utilities right fixes it. The same goes for a control
   inheriting its font: without it a `<button>` renders in the system UI font
   while the `<div>` beside it renders in the page's.

   Kept deliberately short. A full preflight also resets headings, lists and
   tables, which is a decision about an application's prose and not something
   a stylesheet loaded for its utilities should be making. */
/* As Tailwind 4: a bare `border` is the text colour. The kit's theme gives borders its own colour, in its base layer. */
*, ::before, ::after {
  box-sizing: border-box;
  border: 0 solid;
}

/* Pseudo-elements get a default `content`, but only the *value*.

   `content` itself is added by the `before:`/`after:` variants, to the rules
   they generate — not here. The difference matters more than it looks:
   giving every `::before` and `::after` in the document a content makes them
   all real boxes, and a real box inside a grid container is a grid item. A
   four-card grid then lays out five cells, with the first one empty and
   nothing in the markup to explain it. */
@property --tw-content { syntax: "*"; inherits: false; initial-value: ""; }

/* The transform variables are an element's own, never its parent's.

   Tailwind registers them so: without it, custom properties inherit, and a
   dialog centred with `translate-y-[-50%]` lends its -50% to every
   `translate-x-*` inside it — a switch's thumb, whose transform reads both
   variables, was lifted half its height out of the track. */
@property --tw-translate-x { syntax: "*"; inherits: false; initial-value: 0; }
@property --tw-translate-y { syntax: "*"; inherits: false; initial-value: 0; }
@property --tw-rotate { syntax: "*"; inherits: false; initial-value: 0; }
@property --tw-scale { syntax: "*"; inherits: false; initial-value: 1; }
@property --tw-translate-z { syntax: "*"; inherits: false; initial-value: 0; }
@property --tw-scale-x { syntax: "*"; inherits: false; initial-value: 1; }
@property --tw-scale-y { syntax: "*"; inherits: false; initial-value: 1; }
@property --tw-scale-z { syntax: "*"; inherits: false; initial-value: 1; }
@property --tw-rotate-x { syntax: "*"; inherits: false; }
@property --tw-rotate-y { syntax: "*"; inherits: false; }
@property --tw-rotate-z { syntax: "*"; inherits: false; }
@property --tw-skew-x { syntax: "*"; inherits: false; }
@property --tw-skew-y { syntax: "*"; inherits: false; }
@property --tw-gradient-position { syntax: "*"; inherits: false; }
@property --tw-border-style { syntax: "*"; inherits: false; initial-value: solid; }
@property --tw-scrollbar-thumb { syntax: "<color>"; inherits: false; initial-value: #0000; }
@property --tw-scrollbar-track { syntax: "<color>"; inherits: false; initial-value: #0000; }
@property --tw-leading { syntax: "*"; inherits: false; }
@property --tw-tracking { syntax: "*"; inherits: false; }
@property --tw-font-weight { syntax: "*"; inherits: false; }
@property --tw-ease { syntax: "*"; inherits: false; }
@property --tw-duration { syntax: "*"; inherits: false; }
@property --tw-outline-style { syntax: "*"; inherits: false; initial-value: solid; }
@property --tw-divide-x-reverse { syntax: "*"; inherits: false; initial-value: 0; }
@property --tw-space-x-reverse { syntax: "*"; inherits: false; initial-value: 0; }
@property --tw-space-y-reverse { syntax: "*"; inherits: false; initial-value: 0; }
@property --tw-divide-y-reverse { syntax: "*"; inherits: false; initial-value: 0; }
@property --tw-border-spacing-x { syntax: "<length>"; inherits: false; initial-value: 0; }
@property --tw-border-spacing-y { syntax: "<length>"; inherits: false; initial-value: 0; }
@property --tw-gradient-from { syntax: "<color>"; inherits: false; initial-value: #0000; }
@property --tw-gradient-via { syntax: "<color>"; inherits: false; initial-value: #0000; }
@property --tw-gradient-to { syntax: "<color>"; inherits: false; initial-value: #0000; }
@property --tw-gradient-stops { syntax: "*"; inherits: false; }
@property --tw-gradient-via-stops { syntax: "*"; inherits: false; }
@property --tw-gradient-from-position { syntax: "<length-percentage>"; inherits: false; initial-value: 0%; }
@property --tw-gradient-via-position { syntax: "<length-percentage>"; inherits: false; initial-value: 50%; }
@property --tw-gradient-to-position { syntax: "<length-percentage>"; inherits: false; initial-value: 100%; }
@property --tw-mask-linear { syntax: "*"; inherits: false; initial-value: linear-gradient(#fff, #fff); }
@property --tw-mask-radial { syntax: "*"; inherits: false; initial-value: linear-gradient(#fff, #fff); }
@property --tw-mask-conic { syntax: "*"; inherits: false; initial-value: linear-gradient(#fff, #fff); }
@property --tw-mask-left { syntax: "*"; inherits: false; initial-value: linear-gradient(#fff, #fff); }
@property --tw-mask-right { syntax: "*"; inherits: false; initial-value: linear-gradient(#fff, #fff); }
@property --tw-mask-bottom { syntax: "*"; inherits: false; initial-value: linear-gradient(#fff, #fff); }
@property --tw-mask-top { syntax: "*"; inherits: false; initial-value: linear-gradient(#fff, #fff); }
@property --tw-mask-top-from-position { syntax: "*"; inherits: false; initial-value: 0%; }
@property --tw-mask-top-to-position { syntax: "*"; inherits: false; initial-value: 100%; }
@property --tw-mask-top-from-color { syntax: "*"; inherits: false; initial-value: black; }
@property --tw-mask-top-to-color { syntax: "*"; inherits: false; initial-value: transparent; }
@property --tw-mask-right-from-position { syntax: "*"; inherits: false; initial-value: 0%; }
@property --tw-mask-right-to-position { syntax: "*"; inherits: false; initial-value: 100%; }
@property --tw-mask-right-from-color { syntax: "*"; inherits: false; initial-value: black; }
@property --tw-mask-right-to-color { syntax: "*"; inherits: false; initial-value: transparent; }
@property --tw-mask-bottom-from-position { syntax: "*"; inherits: false; initial-value: 0%; }
@property --tw-mask-bottom-to-position { syntax: "*"; inherits: false; initial-value: 100%; }
@property --tw-mask-bottom-from-color { syntax: "*"; inherits: false; initial-value: black; }
@property --tw-mask-bottom-to-color { syntax: "*"; inherits: false; initial-value: transparent; }
@property --tw-mask-left-from-position { syntax: "*"; inherits: false; initial-value: 0%; }
@property --tw-mask-left-to-position { syntax: "*"; inherits: false; initial-value: 100%; }
@property --tw-mask-left-from-color { syntax: "*"; inherits: false; initial-value: black; }
@property --tw-mask-left-to-color { syntax: "*"; inherits: false; initial-value: transparent; }
@property --tw-mask-linear-from-position { syntax: "*"; inherits: false; initial-value: 0%; }
@property --tw-mask-linear-to-position { syntax: "*"; inherits: false; initial-value: 100%; }
@property --tw-mask-linear-from-color { syntax: "*"; inherits: false; initial-value: black; }
@property --tw-mask-linear-to-color { syntax: "*"; inherits: false; initial-value: transparent; }
@property --tw-mask-radial-from-position { syntax: "*"; inherits: false; initial-value: 0%; }
@property --tw-mask-radial-to-position { syntax: "*"; inherits: false; initial-value: 100%; }
@property --tw-mask-radial-from-color { syntax: "*"; inherits: false; initial-value: black; }
@property --tw-mask-radial-to-color { syntax: "*"; inherits: false; initial-value: transparent; }
@property --tw-mask-conic-from-position { syntax: "*"; inherits: false; initial-value: 0%; }
@property --tw-mask-conic-to-position { syntax: "*"; inherits: false; initial-value: 100%; }
@property --tw-mask-conic-from-color { syntax: "*"; inherits: false; initial-value: black; }
@property --tw-mask-conic-to-color { syntax: "*"; inherits: false; initial-value: transparent; }
@property --tw-mask-linear-position { syntax: "*"; inherits: false; initial-value: 0deg; }
@property --tw-mask-conic-position { syntax: "*"; inherits: false; initial-value: 0deg; }
@property --tw-mask-radial-shape { syntax: "*"; inherits: false; initial-value: ellipse; }
@property --tw-mask-radial-size { syntax: "*"; inherits: false; initial-value: farthest-corner; }
@property --tw-mask-radial-position { syntax: "*"; inherits: false; initial-value: center; }
@property --tw-mask-linear-stops { syntax: "*"; inherits: false; }
@property --tw-mask-radial-stops { syntax: "*"; inherits: false; }
@property --tw-mask-conic-stops { syntax: "*"; inherits: false; }
@property --tw-inset-shadow { syntax: "*"; inherits: false; initial-value: 0 0 #0000; }
@property --tw-inset-ring-shadow { syntax: "*"; inherits: false; initial-value: 0 0 #0000; }
@property --tw-shadow { syntax: "*"; inherits: false; initial-value: 0 0 #0000; }
@property --tw-ring-shadow { syntax: "*"; inherits: false; initial-value: 0 0 #0000; }
@property --tw-ring-offset-shadow { syntax: "*"; inherits: false; initial-value: 0 0 #0000; }
@property --tw-ring-offset-width { syntax: "<length>"; inherits: false; initial-value: 0px; }
@property --tw-ring-offset-color { syntax: "*"; inherits: false; initial-value: #fff; }
@property --tw-ring-inset { syntax: "*"; inherits: false; }
@property --tw-ring-color { syntax: "*"; inherits: false; }
@property --tw-inset-ring-color { syntax: "*"; inherits: false; }
@property --tw-shadow-color { syntax: "*"; inherits: false; }
@property --tw-inset-shadow-color { syntax: "*"; inherits: false; }
@property --tw-shadow-alpha { syntax: "<percentage>"; inherits: false; initial-value: 100%; }
@property --tw-inset-shadow-alpha { syntax: "<percentage>"; inherits: false; initial-value: 100%; }
@property --tw-drop-shadow-alpha { syntax: "<percentage>"; inherits: false; initial-value: 100%; }
@property --tw-blur { syntax: "*"; inherits: false; }
@property --tw-brightness { syntax: "*"; inherits: false; }
@property --tw-contrast { syntax: "*"; inherits: false; }
@property --tw-grayscale { syntax: "*"; inherits: false; }
@property --tw-hue-rotate { syntax: "*"; inherits: false; }
@property --tw-invert { syntax: "*"; inherits: false; }
@property --tw-opacity { syntax: "*"; inherits: false; }
@property --tw-saturate { syntax: "*"; inherits: false; }
@property --tw-sepia { syntax: "*"; inherits: false; }
@property --tw-drop-shadow { syntax: "*"; inherits: false; }
@property --tw-drop-shadow-color { syntax: "*"; inherits: false; }
@property --tw-drop-shadow-size { syntax: "*"; inherits: false; }
@property --tw-backdrop-blur { syntax: "*"; inherits: false; }
@property --tw-backdrop-brightness { syntax: "*"; inherits: false; }
@property --tw-backdrop-contrast { syntax: "*"; inherits: false; }
@property --tw-backdrop-grayscale { syntax: "*"; inherits: false; }
@property --tw-backdrop-hue-rotate { syntax: "*"; inherits: false; }
@property --tw-backdrop-invert { syntax: "*"; inherits: false; }
@property --tw-backdrop-opacity { syntax: "*"; inherits: false; }
@property --tw-backdrop-saturate { syntax: "*"; inherits: false; }
@property --tw-backdrop-sepia { syntax: "*"; inherits: false; }
@property --tw-pan-x { syntax: "*"; inherits: false; }
@property --tw-pan-y { syntax: "*"; inherits: false; }
@property --tw-pinch-zoom { syntax: "*"; inherits: false; }
@property --tw-text-shadow-color { syntax: "*"; inherits: false; }
@property --tw-text-shadow-alpha { syntax: "<percentage>"; inherits: false; initial-value: 100%; }
html { line-height: 1.5; -webkit-text-size-adjust: 100%; tab-size: 4; }
body { margin: 0; line-height: inherit; }

/* Headings and lists are reset to nothing.

   This looks like vandalism and is the load-bearing part. A utility-class
   interface builds its own headings out of `text-lg font-semibold`, so an
   `h2` that arrives already large and bold is an `h2` every component has to
   undo. And a breadcrumb is an `ol` — upstream's markup, because it *is* an
   ordered list — which without this renders with numbers beside it.

   The content that does want these back asks for them by name: everything
   inside `.typeset` sets its own, which is the whole reason that stylesheet
   exists. */
h1, h2, h3, h4, h5, h6 { font-size: inherit; font-weight: inherit; }
ol, ul, menu { list-style: none; margin: 0; padding: 0; }
blockquote, dl, dd, h1, h2, h3, h4, h5, h6, hr, figure, p, pre { margin: 0; }
a { color: inherit; text-decoration: inherit; }
b, strong { font-weight: bolder; }
code, kbd, samp, pre { font-family: var(--mono, ui-monospace, monospace); font-size: 1em; }
small { font-size: 80%; }
sub, sup { font-size: 75%; line-height: 0; position: relative; vertical-align: baseline; }
sub { bottom: -0.25em; }
sup { top: -0.5em; }
table { text-indent: 0; border-color: inherit; border-collapse: collapse; }
hr { height: 0; color: inherit; border-top-width: 1px; }
/* A `<summary>` without this loses its disclosure triangle the moment
   anything sets its display, which every styled accordion does. */
summary { display: list-item; }
fieldset, legend { margin: 0; padding: 0; }
button, input, optgroup, select, textarea {
  font: inherit; letter-spacing: inherit; color: inherit;
  margin: 0; padding: 0; background-color: transparent;
}
button, [type="button"], [type="reset"], [type="submit"] {
  appearance: button; background-image: none;
}
/* Tapped twice quickly on a phone, a button is pressed twice, not zoomed into
   (iOS reads a double tap as zoom). Pinch zoom stays, as it must for anyone
   who needs the text bigger. */
button, [role="button"], [type="button"], [type="reset"], [type="submit"], a, label, summary, input, select, textarea {
  touch-action: manipulation;
}
:disabled { cursor: default; }
/* Inline by default, a box in practice: an icon sitting on the text baseline
   adds a few pixels of descender space under it, which is the mystery gap
   under every icon button. */
img, svg, video, canvas { display: block; vertical-align: middle; }
img, video { max-width: 100%; height: auto; }
[hidden] { display: none !important; }
::placeholder { opacity: 1; color: var(--muted-foreground); }

@keyframes tw-spin { to { transform: rotate(360deg); } }
@keyframes tw-ping { 75%, 100% { transform: scale(2); opacity: 0; } }
@keyframes tw-pulse { 50% { opacity: 0.5; } }
@keyframes tw-bounce {
  0%, 100% { transform: translateY(-25%); animation-timing-function: cubic-bezier(0.8, 0, 1, 1); }
  50% { transform: none; animation-timing-function: cubic-bezier(0, 0, 0.2, 1); }
}
@keyframes tw-enter {
  from {
    opacity: var(--tw-enter-opacity, 1);
    transform: translate3d(var(--tw-enter-translate-x, 0), var(--tw-enter-translate-y, 0), 0)
               scale3d(var(--tw-enter-scale, 1), var(--tw-enter-scale, 1), 1)
               rotate(var(--tw-enter-rotate, 0));
  }
}
@keyframes tw-exit {
  to {
    opacity: var(--tw-exit-opacity, 1);
    transform: translate3d(var(--tw-exit-translate-x, 0), var(--tw-exit-translate-y, 0), 0)
               scale3d(var(--tw-exit-scale, 1), var(--tw-exit-scale, 1), 1)
               rotate(var(--tw-exit-rotate, 0));
  }
}
@keyframes tw-accordion-down {
  from { height: 0; }
  to { height: var(--radix-accordion-content-height); }
}
@keyframes tw-accordion-up {
  from { height: var(--radix-accordion-content-height); }
  to { height: 0; }
}
@keyframes tw-caret-blink { 0%, 70%, 100% { opacity: 1; } 20%, 50% { opacity: 0; } }
@media (prefers-reduced-motion: reduce) {
  /* An animation that moves is an animation somebody asked not to see. The
     opacity fades are kept, at their own pace — they carry meaning and do
     not cause harm — and the travel is taken out of them. */
  [class*="animate-"] {
    --tw-enter-translate-x: 0 !important; --tw-enter-translate-y: 0 !important;
    --tw-enter-scale: 1 !important; --tw-enter-rotate: 0 !important;
    --tw-exit-translate-x: 0 !important; --tw-exit-translate-y: 0 !important;
    --tw-exit-scale: 1 !important; --tw-exit-rotate: 0 !important;
  }
  .animate-bounce, .animate-ping { animation: none !important; }
}
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn css_for(classes: &[&str]) -> String {
        let set: BTreeSet<String> = classes.iter().map(|c| c.to_string()).collect();
        generate(&set).css
    }

    /// Tailwind 4's `(--x)` for `[var(--x)]`, as shadcn writes it: found in source and made.
    #[test]
    fn a_variable_in_parentheses_is_found_and_made() {
        let found = scan(
            r#"className="size-(--cell-size) min-w-(--cell-size) rounded-(--cell-radius) px-(--cell-size)""#,
        );
        for class in [
            "size-(--cell-size)",
            "min-w-(--cell-size)",
            "rounded-(--cell-radius)",
            "px-(--cell-size)",
        ] {
            assert!(found.contains(class), "{class} not found in {found:?}");
        }
        let css = css_for(&[
            "size-(--cell-size)",
            "min-w-(--cell-size)",
            "rounded-(--cell-radius)",
            "px-(--cell-size)",
        ]);
        assert!(css.contains("min-width: var(--cell-size)"), "{css}");
        assert!(css.contains("width: var(--cell-size)"), "{css}");
        assert!(css.contains("border-radius: var(--cell-radius)"), "{css}");
    }

    /// What Tailwind rejects makes nothing: a `-` on a family without
    /// negatives, a number it does not take, a modifier where none belongs.
    #[test]
    fn invalid_candidates_make_nothing() {
        for c in [
            "-p-4",
            "-cursor-pointer",
            "-sr-only",
            "w--1",
            "w-1/-2",
            "z-1.5",
            "grow-1.5",
            "p-0.3",
            "aspect-1/0",
            "p-4/foo",
            "cursor-pointer/foo",
            "aspect-4/3/foo",
            "bg-red-500/foo",
            "bg-red-500/-50",
            "z-1e3",
        ] {
            assert_eq!(rules_for(c), "", "{c}");
        }
        for c in [
            "-mt-4",
            "-z-10",
            "p-2.5",
            "w-1/2",
            "aspect-8.5/11",
            "bg-red-500/50",
            "text-sm/6",
        ] {
            assert_ne!(rules_for(c), "", "{c}");
        }
        assert!(
            rules_for("bg-current/50")
                .contains("color-mix(in oklab, currentColor 50%, transparent)")
        );
    }

    /// What this round of conformance fixed, one line each.
    #[test]
    fn tailwind_4_forms_resolve_as_tailwind_has_them() {
        let has = |class: &str, want: &str| {
            assert!(
                rules_for(class).contains(want),
                "{class}: {}",
                rules_for(class)
            )
        };
        has("@max-lg:flex", "@container not (min-width: 32rem)");
        has("@min-lg:flex", "@container (min-width: 32rem)");
        has(
            "group-not-checked:flex",
            ":where(.group):not(:checked) .group-not-checked\\:flex",
        );
        has("not-only-of-type:flex", ":not(:only-of-type)");
        has("bg-[50%]", "background-position: 50%");
        has("bg-[cover]", "background-size: cover");
        has("bg-right-top", "background-position: right top");
        has("bg-conic/oklch", "--tw-gradient-position: in oklch");
        has(
            "scrollbar-thumb-red-500",
            "scrollbar-color: var(--tw-scrollbar-thumb) var(--tw-scrollbar-track)",
        );
        has(
            "scrollbar-gutter-both",
            "scrollbar-gutter: stable both-edges",
        );
        has(
            "supports-[selector(a:not(.b))]:flex",
            "@supports selector(a:not(.b))",
        );
        has("placeholder-red-500", "::placeholder { color: #ef4444; }");
        has("stroke-[1.5]", "stroke-width: 1.5");
        has("outline-[black]", "outline-color: black");
        assert_eq!(rules_for("data-[foo_^_=_\"bar\"]:flex"), "");
        // A block variant whose selector list spans lines is one step.
        let mut custom = custom::Custom::default();
        custom::read(
            "@custom-variant hocus {\n  &:hover,\n  &:focus {\n    @slot;\n  }\n}",
            &mut custom,
        );
        let css = custom::with(custom, || rules_for("not-hocus:flex"));
        assert!(css.contains(":not(:hover, :focus)"), "{css}");
    }

    /// `@utility` as Tailwind 4 has it: value kinds, modifiers, defaults,
    /// nested rules and `@apply`; theme tokens by how they were declared.
    #[test]
    fn functional_utilities_resolve_as_tailwind_4() {
        let mut custom = custom::Custom::default();
        custom::read(
            "@theme reference { --example-a: 8; } @theme inline { --spacing: 4px; }\n\
             @utility example-* { --v: --value(--example, integer, [length], 'revert', --default(3)); --m: --modifier(integer); }\n\
             @utility -example-* { --v: calc(--value(integer) * -1); }\n\
             @utility gap-* { margin: --spacing(--value(number)); }\n\
             @utility foo { @apply flex hover:underline; .bar { @apply z-10; } }",
            &mut custom,
        );
        let css = custom::with(custom, || {
            css_for(&[
                "example-a",
                "example-4/2",
                "example",
                "example-[3px]",
                "example-revert",
                "-example-2",
                "example-4/x",
                "gap-3",
                "foo",
            ])
        });
        for want in [
            ".example-a { --v: var(--example-a, 8); }",
            ".example-4\\/2 { --v: 4; --m: 2; }",
            ".example { --v: 3; }",
            ".example-\\[3px\\] { --v: 3px; }",
            ".example-revert { --v: revert; }",
            ".-example-2 { --v: calc(2 * -1); }",
            ".gap-3 { margin: calc(4px * 3); }",
            ".foo { display: flex; }",
            ".foo .bar { z-index: 10; }",
            ".foo:hover { text-decoration-line: underline; }",
        ] {
            assert!(css.contains(want), "{want} in {css}");
        }
        assert!(!css.contains("example-4\\/x"), "{css}");
    }

    /// A theme key names a value before any built-in name; keyword families
    /// take their keywords only.
    #[test]
    fn the_theme_comes_first_and_keywords_are_checked() {
        let mut custom = custom::Custom::default();
        custom::read(
            "@theme { --z-index-auto: 42; --inset-big: 9px; --inset-shadow-sm: inset 0 1px #000; }",
            &mut custom,
        );
        let css = custom::with(custom, || {
            css_for(&["z-auto", "-inset-x-big", "top-shadow-sm"])
        });
        assert!(
            css.contains(".z-auto { z-index: var(--z-index-auto); }"),
            "{css}"
        );
        assert!(
            css.contains("inset-inline: calc(var(--inset-big) * -1)"),
            "{css}"
        );
        assert!(!css.contains(".top-shadow-sm"), "{css}");
        for c in [
            "pointer-events-[x]",
            "appearance",
            "resize-z",
            "-z-auto",
            "max-w-auto",
            "-space-x-reverse",
            "translate-z-full",
        ] {
            assert_eq!(rules_for(c), "", "{c}");
        }
        assert!(rules_for("resize-x").contains("resize: horizontal"));
        assert!(rules_for("-scroll-mt-4").contains("scroll-margin-top: -1rem"));
        assert!(rules_for("-col-start-4").contains("grid-column-start: -4"));
        assert!(rules_for("inline-dvw").contains("inline-size: 100dvw"));
        assert!(rules_for("zoom-50").contains("zoom: 50%"));
        assert!(rules_for("from-[50px]").contains("--tw-gradient-from-position: 50px"));
        assert!(
            rules_for("[color:red]/50")
                .contains("color: color-mix(in oklab, red 50%, transparent)")
        );
        assert!(rules_for("tab-4").contains("tab-size: 4"));
        assert!(rules_for("mask-[50%]").contains("mask-position: 50%"));
        assert!(
            rules_for("-left-[(var(--a)+var(--b))]").contains("calc((var(--a) + var(--b)) * -1)")
        );
        let container = rules_for("container");
        assert!(
            container.contains(".container { width: 100%; }")
                && container
                    .contains("@media (min-width: 640px) {\n.container { max-width: 640px; }"),
            "{container}"
        );
        assert_eq!(rules_for("-bg-linear-[to_bottom]"), "");
        assert!(rules_for("object-[var(--p)]").contains("object-position: var(--p)"));
        assert_eq!(rules_for("object"), "");
        assert!(rules_for("font-[100]").contains("font-weight: 100"));
        assert!(rules_for("font-features-[\"smcp\"]").contains("font-feature-settings: \"smcp\""));
        assert_eq!(rules_for("font-stretch-400%"), "");
        assert!(rules_for("decoration-[50%]").contains("text-decoration-thickness: 0.5em"));
        assert!(rules_for("brightness-50").contains("brightness(50%)"));
        assert!(rules_for("outline-[1.5]").contains("outline-width: 1.5px"));
        assert_eq!(rules_for("opacity-1.125"), "");
        assert_eq!(rules_for("outline-offset"), "");
        assert_eq!(rules_for("origin"), "");
        assert_eq!(rules_for("origin-foo"), "");
        assert!(
            rules_for("text-[--spacing(2)]")
                .contains("font-size: calc(var(--spacing, 0.25rem) * 2)")
        );
    }

    /// Tailwind 4's utilities, one or more per family: every one resolves.
    #[test]
    fn the_utilities_of_tailwind_4_resolve() {
        let classes = "
            aspect-video aspect-3/2 columns-3 columns-xs columns-auto break-after-column break-before-page break-inside-avoid
            box-decoration-clone box-decoration-slice box-border flow-root contents list-item sr-only not-sr-only
            float-right float-start float-none clear-both clear-end isolate isolation-auto object-cover object-top
            overscroll-contain overscroll-y-none inset-x-4 start-0 -top-2 collapse -z-1
            basis-1/2 basis-xs flex-wrap-reverse flex-1 grow-0 shrink-0 order-first order-last order-none -order-1
            grid-cols-3 grid-cols-subgrid grid-rows-subgrid col-span-full col-auto row-auto col-[span_2/span_3]
            grid-flow-col grid-flow-row-dense auto-cols-fr auto-rows-min
            space-x-4 space-y-2 space-x-reverse space-y-reverse
            w-1/2 w-screen w-svw w-dvw w-lvw w-3xs w-xl min-w-xs max-w-lg max-w-prose max-w-screen
            h-screen h-dvh h-svh h-lvh h-lh min-h-dvh max-h-lh
            text-9xl text-sm/6 text-lg/[1.5] text-ellipsis text-clip font-stretch-condensed font-stretch-75%
            antialiased subpixel-antialiased italic not-italic
            normal-nums ordinal slashed-zero lining-nums oldstyle-nums proportional-nums tabular-nums diagonal-fractions stacked-fractions
            overline decoration-2 decoration-from-font decoration-auto underline-offset-4 underline-offset-auto -underline-offset-2
            indent-4 -indent-2 hyphens-auto hyphens-none break-normal break-keep break-words list-image-none
            bg-fixed bg-local bg-scroll bg-origin-border bg-center bg-top-left bg-bottom-right bg-cover bg-contain bg-auto
            bg-size-[auto_100px] bg-position-[center_top_1rem] bg-none bg-blend-darken from-red-500 from-10% via-30% to-90%
            rounded-s-lg rounded-e-sm rounded-ss-md rounded-se-md rounded-es-md rounded-ee-xl
            drop-shadow-md drop-shadow-none hue-rotate-90 -hue-rotate-15 sepia sepia-50 filter-none
            backdrop-blur-sm backdrop-brightness-50 backdrop-contrast-125 backdrop-grayscale backdrop-hue-rotate-30
            backdrop-invert backdrop-opacity-50 backdrop-saturate-150 backdrop-sepia backdrop-filter-none
            transition-discrete transition-normal
            scale-50 -scale-50 scale-x-75 -scale-x-100 -scale-y-100 scale-none scale-3d
            skew-3 skew-x-6 -skew-y-6 transform transform-none translate-none
            stroke-2 stroke-[1.5px] fill-none stroke-none will-change-transform will-change-auto scroll-smooth scroll-auto
            forced-color-adjust-auto forced-color-adjust-none
        ";
        let set: BTreeSet<String> = classes.split_whitespace().map(String::from).collect();
        let sheet = generate(&set);
        assert!(
            sheet.unknown.is_empty(),
            "not resolved: {:?}",
            sheet.unknown
        );
        // A few that must say exactly what Tailwind 4 says.
        let css = |c: &str| rules_for(c);
        assert!(
            css("h-screen").contains("height: 100vh"),
            "{}",
            css("h-screen")
        );
        assert!(css("w-screen").contains("width: 100vw"));
        assert!(
            css("-scale-x-100").contains("--tw-scale-x: calc(100% * -1)"),
            "{}",
            css("-scale-x-100")
        );
        assert!(
            css("text-sm/6").contains("line-height: 1.5rem"),
            "{}",
            css("text-sm/6")
        );
        // An arbitrary size with its leading: no `]/[` left in the value, which would swallow the sheet.
        let fluid = css("text-[clamp(1.5rem,1rem+2cqi,2.25rem)]/[1.1]");
        assert!(
            fluid.contains("font-size: clamp(1.5rem,1rem + 2cqi,2.25rem);")
                && fluid.contains("line-height: 1.1"),
            "{fluid}"
        );
        assert!(
            css("text-[calc(1rem/2)]/6").contains("font-size: calc(1rem/2)")
                || css("text-[calc(1rem/2)]/6").contains("font-size: calc(1rem / 2)"),
            "{}",
            css("text-[calc(1rem/2)]/6")
        );
        assert!(css("not-italic").contains("font-style: normal"));
        assert!(css("text-ellipsis").contains("text-overflow: ellipsis"));
        assert!(css("rounded-s-lg").contains("border-start-start-radius"));
        assert!(css("order-first").contains("order: -9999"));
        assert!(css("stroke-2").contains("stroke-width: 2"));
        assert!(css("from-10%").contains("--tw-gradient-from-position: 10%"));
    }

    #[test]
    fn the_narrower_utility_wins_over_the_wider() {
        // A sheet's `p-6` and a caller's `px-0`: the side wins, as in Tailwind.
        for (wide, narrow) in [
            ("p-6", "px-0"),
            ("p-6", "pt-4"),
            ("m-4", "mt-0"),
            ("rounded-xl", "rounded-t-none"),
            ("size-8", "w-4"),
            ("border", "border-t-0"),
            ("inset-0", "top-2"),
        ] {
            let css = css_for(&[wide, narrow]);
            let at = |c: &str| {
                css.find(&format!(".{c} {{"))
                    .unwrap_or_else(|| panic!("{c} not in {css}"))
            };
            assert!(at(wide) < at(narrow), "{narrow} should come after {wide}");
        }
    }

    #[test]
    fn dark_holds_when_the_system_is_dark_as_well_as_when_chosen() {
        // Tailwind's own: the system's preference.
        assert!(css_for(&["dark:text-white"]).contains(
            "@media (prefers-color-scheme: dark) {\n.dark\\:text-white { color: #fff; }"
        ));
        // Sluurp's, declared as an app would: chosen on the root, or the system's unless light.
        let css = custom::with(custom::Custom::sluurp(), || css_for(&["dark:text-white"]));
        assert!(
            css.contains(".dark\\:text-white:where([data-theme=\"dark\"], [data-theme=\"dark\"] *) { color: #fff; }"),
            "{css}"
        );
        assert!(
            css.contains("@media (prefers-color-scheme: dark) {\n.dark\\:text-white:where(:root:not([data-theme=\"light\"]) *) { color: #fff; }"),
            "{css}"
        );
    }

    #[test]
    fn the_preflight_is_what_makes_the_pixels_match() {
        // A button with `px-3` and no `py` is only the right height if the
        // browser default of 1px has already been cleared. Every small
        // control in the component library depends on this one line.
        let css = css_for(&["flex"]);
        assert!(
            css.contains("button, input, optgroup, select, textarea"),
            "{css}"
        );
        assert!(css.contains("box-sizing: border-box"));
        // And the resets an interface built from utilities depends on: a
        // heading that arrives large is one every component has to undo, and
        // a breadcrumb is an `ol` that would otherwise be numbered.
        assert!(
            css.contains("h1, h2, h3, h4, h5, h6 { font-size: inherit"),
            "{css}"
        );
        assert!(css.contains("ol, ul, menu { list-style: none"), "{css}");
        // And the one that decides what a bare `border` looks like.
        assert!(css.contains("border: 0 solid;"), "{css}");
    }

    #[test]
    fn a_grid_places_its_items() {
        let css = css_for(&[
            "justify-items-end",
            "justify-self-center",
            "place-self-start",
        ]);
        assert!(css.contains("justify-items: end"), "{css}");
        assert!(css.contains("justify-self: center"), "{css}");
        assert!(css.contains("place-self: start"), "{css}");
    }

    #[test]
    fn a_class_becomes_a_rule() {
        let css = css_for(&["flex", "p-4"]);
        assert!(css.contains(".flex { display: flex; }"), "{css}");
        assert!(css.contains(".p-4 { padding: 1rem; }"), "{css}");
    }

    #[test]
    fn a_variant_becomes_a_selector_and_a_breakpoint_an_at_rule() {
        let css = css_for(&["hover:bg-accent", "md:flex"]);
        assert!(
            css.contains(".hover\\:bg-accent:hover { background-color: var(--accent); }"),
            "{css}"
        );
        assert!(css.contains("@media (min-width: 768px) {"), "{css}");
        assert!(css.contains(".md\\:flex { display: flex; }"), "{css}");
    }

    #[test]
    fn breakpoints_are_emitted_widest_last() {
        // Source order in the stylesheet is what decides a tie, so `lg:`
        // landing before `sm:` would silently make the small screen win.
        let css = css_for(&["lg:flex", "sm:flex", "flex"]);
        let base = css.find(".flex {").unwrap();
        let sm = css.find("640px").unwrap();
        let lg = css.find("1024px").unwrap();
        assert!(base < sm && sm < lg, "{css}");
    }

    #[test]
    fn a_media_variant_follows_the_bare_utility() {
        // `pointer-fine:` adds no specificity: only coming later lets it win.
        let css = css_for(&["text-base", "pointer-fine:text-sm", "print:hidden", "block"]);
        assert!(
            css.find(".text-base {").unwrap() < css.find("pointer-fine\\:text-sm").unwrap(),
            "{css}"
        );
        assert!(
            css.find(".block {").unwrap() < css.find("print\\:hidden").unwrap(),
            "{css}"
        );
    }

    #[test]
    fn the_scanner_finds_classes_in_ordinary_source() {
        let found = scan(r#"html`<div class="flex items-center gap-2 hover:bg-accent">`"#);
        assert!(found.contains("flex"), "{found:?}");
        assert!(found.contains("items-center"));
        assert!(found.contains("hover:bg-accent"));
        // And keeps a bracketed value whole rather than splitting it.
        let found = scan(r#"cn("data-[state=open]:animate-in h-[--cell-size]")"#);
        assert!(found.contains("data-[state=open]:animate-in"), "{found:?}");
        assert!(found.contains("h-[--cell-size]"), "{found:?}");
    }

    #[test]
    fn the_scanner_does_not_choke_on_code() {
        // It is handed whole source files, so what it does with code that is
        // not a class matters as much as what it does with one.
        let found = scan("const x = a => b + 1; if (x > 2) { return `${y}`; }");
        let css = generate(&found);
        assert!(
            css.css.lines().all(|l| !l.starts_with(".const")),
            "{}",
            css.css
        );
    }

    #[test]
    fn a_value_that_leaves_something_open_is_not_a_class() {
        // A CSS attribute selector over class names: its brackets close, its
        // parenthesis and quote do not. As a class it made `var(--c-p"` and
        // the browser dropped every rule after it.
        let found = scan(r#":is([class*="text-[var(--c-p"], [class*="bg-[var(--c-s)]"]) { }"#);
        assert!(
            !found.iter().any(|c| c.starts_with("text-[var(--c-p")),
            "{found:?}"
        );
        let css =
            generate_from([r#":is([class*="text-[var(--c-p"], [class*="bg-[var(--c-s)]"]) { }"#])
                .css;
        assert!(!css.contains("var(--c-p\""), "{css}");
        // Values that close what they open are classes as before.
        let ok = scan(r#"<p class="text-[var(--c-p)] content-['a(b'] bg-[url('x.png')]">"#);
        for expected in ["text-[var(--c-p)]", "content-['a(b']", "bg-[url('x.png')]"] {
            assert!(ok.contains(expected), "{expected} missing from {ok:?}");
        }
    }

    #[test]
    fn an_array_literal_is_not_an_arbitrary_value() {
        // The bug this guards against swallowed every class inside an array,
        // so a component that builds its markup from one got no styles and
        // nothing anywhere said why.
        let found = scan(
            r#"
            render(content, [
              html`<button class="absolute right-4 top-4 opacity-70">`,
              html`<span class="sr-only">Close</span>`,
            ]);
            "#,
        );
        for expected in ["absolute", "right-4", "top-4", "opacity-70", "sr-only"] {
            assert!(found.contains(expected), "missing {expected} in {found:?}");
        }

        // And the real arbitrary values still survive, which is the reason
        // the scanner tracks brackets at all.
        let found = scan(r#"class="h-[10px] data-[state=open]:flex [&>svg]:size-4""#);
        assert!(found.contains("h-[10px]"), "{found:?}");
        assert!(found.contains("data-[state=open]:flex"), "{found:?}");
        assert!(found.contains("[&>svg]:size-4"), "{found:?}");
    }

    #[test]
    fn a_group_marker_declares_nothing_and_is_not_a_gap() {
        let sheet = generate(&scan("group group/menu-item peer/menu-button flex"));
        assert!(sheet.unknown.is_empty(), "{:?}", sheet.unknown);
        // No rule for the marker itself — it exists for descendants to aim at.
        assert!(!sheet.css.contains(".group {"), "{}", sheet.css);
        assert!(sheet.css.contains(".flex {"));
    }

    #[test]
    fn what_is_reported_as_unknown_is_worth_reading() {
        // The scanner is generous, so the value of the unknown list depends
        // entirely on what it leaves out. Source, not class strings.
        let sheet = generate(&scan(
            r#"
            import { Slot } from "@radix-ui/react-slot"
            import { cva } from "class-variance-authority"
            const [api, setApi] = React.useState()
            return <div data-slot="trigger" aria-label="Open" className="flex bg-unicorn-400" />
            "#,
        ));
        // The one real miss: a family that exists, a value that does not.
        assert_eq!(sheet.unknown, ["bg-unicorn-400"]);
        assert!(sheet.css.contains(".flex"));
    }

    #[test]
    fn an_unknown_class_is_reported_rather_than_guessed() {
        // A family that exists with a value that does not. The palette is
        // Tailwind's whole one, so the example has to be a colour that is
        // nobody's rather than one that merely looks unlikely.
        let set: BTreeSet<String> = ["bg-unicorn-500", "flex"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let sheet = generate(&set);
        assert!(sheet.css.contains(".flex"));
        // Not in the stylesheet, and not silent either.
        assert!(!sheet.css.contains("unicorn"));
        assert_eq!(sheet.unknown, ["bg-unicorn-500"]);
    }

    #[test]
    fn the_conflict_table_comes_out_with_the_stylesheet() {
        let set: BTreeSet<String> = ["p-2", "p-4", "px-2", "flex"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let sheet = generate(&set);
        // The client needs this to know that p-4 beats p-2 and that px-2 is
        // a different question. Built here so it cannot disagree with the CSS.
        assert_eq!(sheet.groups["p-2"], "p");
        assert_eq!(sheet.groups["p-4"], "p");
        assert_eq!(sheet.groups["px-2"], "px");
        assert_eq!(sheet.groups["flex"], "display");
    }

    #[test]
    fn space_between_belongs_to_the_children() {
        let more = css_for(&[
            "max-md:opacity-100",
            "text-balance",
            "rounded-xs",
            "ring-inset",
            "bg-no-repeat",
            "bg-clip-content",
            "border-spacing-0",
            "decoration-dashed",
            "snap-x",
            "snap-mandatory",
            "snap-start",
        ]);
        for wanted in [
            "@media not all and (min-width: 768px)",
            "text-wrap: balance",
            "border-radius: 0.125rem",
            "--tw-ring-inset: inset",
            "background-repeat: no-repeat",
            "background-clip: content-box",
            "--tw-border-spacing-x: 0px",
            "text-decoration-style: dashed",
            "scroll-snap-type: x var(--tw-scroll-snap-strictness, proximity)",
            "--tw-scroll-snap-strictness: mandatory",
            "scroll-snap-align: start",
        ] {
            assert!(more.contains(wanted), "{wanted} not in {more}");
        }
        // The kit's radius scale is shadcn's, tied to --radius; the rest is Tailwind's.
        let kit = custom::with(custom::Custom::sluurp(), || {
            css_for(&["rounded-sm", "rounded-xs", "rounded-2xl"])
        });
        assert!(
            kit.contains("border-radius: calc(var(--radius) - 4px)"),
            "{kit}"
        );
        assert!(
            kit.contains("border-radius: 0.125rem") && kit.contains("border-radius: 1rem"),
            "{kit}"
        );
        // Below a breakpoint wins over the plain style it overrides.
        let both = css_for(&["opacity-0", "max-md:opacity-100"]);
        assert!(
            both.find(".opacity-0 {").unwrap() < both.find("max-md").unwrap(),
            "max-md must come after the style it overrides: {both}"
        );
        let divided = css_for(&["divide-y", "divide-border"]);
        assert!(
            divided.contains(":where(.divide-y > :not(:last-child))")
                && divided.contains(
                    "border-bottom-width: calc(1px * calc(1 - var(--tw-divide-y-reverse)))"
                ),
            "{divided}"
        );
        assert!(
            divided.contains(":where(.divide-border > :not(:last-child))"),
            "{divided}"
        );
        // As Tailwind 4: after every child but the last, at no specificity.
        let css = css_for(&["space-y-2"]);
        assert!(
            css.contains(":where(.space-y-2 > :not(:last-child)) { --tw-space-y-reverse: 0; margin-block-start: calc(0.5rem * var(--tw-space-y-reverse)); margin-block-end: calc(0.5rem * calc(1 - var(--tw-space-y-reverse))); }"),
            "{css}"
        );
        let css = css_for(&["space-x-4", "space-x-reverse"]);
        assert!(
            css.contains(
                ":where(.space-x-reverse > :not(:last-child)) { --tw-space-x-reverse: 1; }"
            ),
            "{css}"
        );
        assert!(
            css.find(".space-x-4 >").unwrap() < css.find(".space-x-reverse >").unwrap(),
            "reverse after: {css}"
        );
    }

    #[test]
    fn the_whole_kit_button_resolves() {
        // The real thing, verbatim from the registry. If any of it fails to
        // resolve the button is visibly wrong, so this is the test that says
        // the subset is big enough to be worth having.
        let classes = "inline-flex items-center justify-center gap-2 whitespace-nowrap \
            rounded-md text-sm font-medium transition-colors focus-visible:outline-none \
            focus-visible:ring-1 focus-visible:ring-ring disabled:pointer-events-none \
            disabled:opacity-50 [&_svg]:pointer-events-none [&_svg]:size-4 [&_svg]:shrink-0 \
            bg-primary text-primary-foreground shadow hover:bg-primary/90 h-9 px-4 py-2";
        let sheet = generate(&scan(classes));
        assert!(sheet.unknown.is_empty(), "unresolved: {:?}", sheet.unknown);
        assert!(
            sheet.css.contains("[&_svg]".replace("&", "").as_str()) || sheet.css.contains("svg")
        );
    }

    #[test]
    fn a_long_layered_shadow_is_still_a_class() {
        // EU's cards carry a four-layer shadow, well past the old limit of
        // 120 characters; it was dropped without a word.
        let class = "shadow-[0_0_0_1px_rgba(0,0,0,0.1),0_2px_4px_0_rgba(0,0,0,0.2),0_4px_8px_0_rgba(0,0,0,0.2),0_8px_16px_0_rgba(0,0,0,0.25),inset_0_1px_0_0_rgba(255,255,255,0.5)]";
        assert!(class.len() > 120);
        let found = scan(&format!("class=\"p-4 {class}\""));
        assert!(found.contains(class), "{found:?}");
        let css = css_for(&[class]);
        assert!(
            css.contains(
                "--tw-shadow: 0 0 0 1px var(--tw-shadow-color, rgba(0,0,0,0.1)), 0 2px 4px 0"
            ),
            "{css}"
        );
    }

    #[test]
    fn a_group_state_styles_the_member_and_not_the_group() {
        // `open` has two meanings (a details element, a Radix state); joined
        // with a comma they split the selector, and the first half styled
        // the group itself.
        let css = css_for(&[
            "group-open:block",
            "group-aria-expanded:rotate-180",
            "group-data-[x=y]:block",
        ]);
        assert!(css.contains(":where(.group):is([open], :popover-open, :open) .group-open\\:block { display: block; }"), "{css}");
        assert!(
            css.contains(
                ":where(.group)[aria-expanded=\"true\"] .group-aria-expanded\\:rotate-180 {"
            ),
            "{css}"
        );
        assert!(
            css.contains(
                ":where(.group)[data-x=\"y\"] .group-data-\\[x\\=y\\]\\:block { display: block; }"
            ),
            "{css}"
        );
        assert!(!css.contains(".group[open],"), "{css}");
    }

    #[test]
    fn a_breakpoint_keeps_its_media_query_before_an_arbitrary_selector() {
        let css = css_for(&["md:[&:not(:first-child)]:mt-4"]);
        assert!(
            css.contains("@media (min-width: 768px) {\n.md\\:\\[\\&\\:not\\(\\:first-child\\)\\]\\:mt-4:not(:first-child) { margin-top: 1rem; }"),
            "{css}"
        );
    }

    #[test]
    fn a_negative_arbitrary_value_is_multiplied_by_minus_one() {
        let css = css_for(&[
            "-mt-[var(--x)]",
            "-mx-[var(--x)]",
            "-translate-x-1/2",
            "-translate-1/2",
        ]);
        assert!(
            css.contains("{ margin-top: calc(var(--x) * -1); }"),
            "{css}"
        );
        assert!(css.contains("margin-inline: calc(var(--x) * -1);"), "{css}");
        assert!(
            css.contains(".-translate-x-1\\/2 { --tw-translate-x: -50%;"),
            "{css}"
        );
        assert!(
            css.contains(".-translate-1\\/2 { --tw-translate-x: -50%; --tw-translate-y: -50%;"),
            "{css}"
        );
    }

    #[test]
    fn an_arbitrary_image_is_a_background_image() {
        let css = css_for(&[
            "bg-[image:var(--x)]",
            "bg-[url:var(--y)]",
            "bg-[url(/a.png)]",
            "bg-[linear-gradient(red,blue)]",
            "bg-[var(--c)]",
            "grow",
            "grow-0",
            "shrink-0",
        ]);
        assert!(css.contains("{ background-image: var(--x); }"), "{css}");
        assert!(css.contains("{ background-image: var(--y); }"), "{css}");
        assert!(css.contains("{ background-image: url(/a.png); }"), "{css}");
        assert!(
            css.contains("{ background-image: linear-gradient(red,blue); }"),
            "{css}"
        );
        assert!(css.contains("{ background-color: var(--c); }"), "{css}");
        // And the flex factors are the single properties Tailwind makes.
        assert!(css.contains(".grow { flex-grow: 1; }"), "{css}");
        assert!(css.contains(".grow-0 { flex-grow: 0; }"), "{css}");
        assert!(css.contains(".shrink-0 { flex-shrink: 0; }"), "{css}");
    }

    #[test]
    fn a_class_in_an_array_of_strings_is_found() {
        // Without a space in it the array read as one arbitrary value, and
        // `!me-16` was never generated.
        for source in [
            r#"cn(["!me-16"])"#,
            r#"const a = ['!me-16'];"#,
            r#"cn(["!me-16", x])"#,
        ] {
            let found = scan(source);
            assert!(found.contains("!me-16"), "{source}: {found:?}");
        }
        // An arbitrary value that begins with a quote still survives.
        let found = scan(r#"class="after:content-['*']""#);
        assert!(found.contains("after:content-['*']"), "{found:?}");
    }

    #[test]
    fn an_escaped_underscore_reaches_the_selector_as_an_underscore() {
        // In a JSX attribute the element's class is the source text.
        let found = scan(r#"<div class="[&_.ecl-checkbox\_\_label]:mt-2">"#);
        let class = r"[&_.ecl-checkbox\_\_label]:mt-2";
        assert!(found.contains(class), "{found:?}");
        // In a JavaScript string the source doubles the backslash; the
        // element gets one, and that is the class a rule must be for.
        for source in [
            r#"const c = "[&_.ecl-checkbox\\_\\_label]:mt-2";"#,
            r#"const c = `[&_.ecl-checkbox\\_\\_label]:mt-2`;"#,
        ] {
            let found = scan(source);
            assert!(found.contains(class), "{source}: {found:?}");
        }
        let css = css_for(&[class]);
        // The class escaped as the browser needs it (`\\` for its one
        // backslash), and the descendant with its real double underscore.
        assert!(
            css.contains(r".\[\&_\.ecl-checkbox\\_\\_label\]\:mt-2 .ecl-checkbox__label { margin-top: 0.5rem; }"),
            "{css}"
        );
    }
}
