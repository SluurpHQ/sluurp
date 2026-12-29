//! Taking a class name apart.
//!
//! `dark:hover:-mt-2` is three things: two variants, a negation, and a
//! utility. `data-[state=open]:animate-in` is one variant whose own value
//! contains a colon. `[&>svg]:size-4` is a variant that is a selector.
//!
//! Splitting that correctly is most of the work, and doing it with a regex is
//! how you get a parser that is wrong about brackets.

/// One class name, disposed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Class<'a> {
    /// In source order: `dark:hover:x` is `["dark", "hover"]`.
    pub variants: Vec<&'a str>,
    /// `-mt-2` sets this and leaves `mt-2` behind.
    pub negative: bool,
    /// `!` for `!important`, written as a prefix on the utility.
    pub important: bool,
    /// What is left: `mt-2`, `flex`, `bg-primary/90`.
    pub utility: &'a str,
}

/// Splits a class name into variants and a utility.
///
/// Returns `None` for something that is not shaped like a class at all, so
/// that scanning can be generous — an over-eager scanner that hands this
/// every identifier in a file costs nothing but a few failed parses.
pub fn class(input: &str) -> Option<Class<'_>> {
    if input.is_empty() || input.len() > 200 {
        return None;
    }

    let mut variants = Vec::new();
    let mut rest = input;

    // Split on `:` at nesting depth zero. A colon inside `[]` or `()` belongs
    // to the thing it is inside — `data-[state=open]`, `[&:hover]`,
    // `bg-[url(a:b)]` — and splitting there produces nonsense.
    while let Some(at) = top_level_colon(rest) {
        let (variant, tail) = rest.split_at(at);
        if variant.is_empty() {
            return None;
        }
        variants.push(variant);
        rest = &tail[1..];
    }

    if rest.is_empty() {
        return None;
    }

    // `!` before the utility, after the variants: `hover:!underline` — or,
    // as Tailwind 4 writes it and the kit's sidebar does, after the utility:
    // `group-data-[collapsible=icon]:p-0!`. Without the second form those
    // classes produced nothing, and a collapsed sidebar kept its padding and
    // cut its own icons in half.
    let (important, rest) = match rest.strip_prefix('!') {
        Some(tail) => (true, tail),
        None => match rest.strip_suffix('!') {
            Some(head) if !head.is_empty() => (true, head),
            _ => (false, rest),
        },
    };

    let (negative, utility) = match rest.strip_prefix('-') {
        Some(tail) if !tail.is_empty() => (true, tail),
        _ => (false, rest),
    };

    // A utility starts with a lower-case letter or an arbitrary-property
    // bracket. This is what keeps `=>`, `100%` and `#fff` out — and, far more
    // usefully when scanning real source, every `AccordionPrimitive` and
    // `React.forwardRef` in the file, because no Tailwind family is
    // capitalised.
    let first = utility.chars().next()?;
    // `@container` and `@container/name` begin with an at-sign; everything
    // else begins with a lower-case letter, or a bracket when it is an
    // arbitrary property or a selector variant.
    if !(first.is_ascii_lowercase() || first == '[' || first == '@') {
        return None;
    }
    if !utility.chars().all(is_class_char) {
        return None;
    }

    Some(Class {
        variants,
        negative,
        important,
        utility,
    })
}

/// Returns the index of the first `:` that is not inside brackets.
fn top_level_colon(input: &str) -> Option<usize> {
    let mut square = 0i32;
    let mut round = 0i32;
    // A bracket in quotes or escaped (`[data-foo="("]`, `.foo\(bar`) counts for nothing.
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for (i, c) in input.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '\\' => escaped = true,
            '"' | '\'' if square > 0 => quote = Some(c),
            '[' => square += 1,
            ']' => square -= 1,
            '(' => round += 1,
            ')' => round -= 1,
            ':' if square == 0 && round == 0 => return Some(i),
            _ => {}
        }
    }
    None
}

fn is_class_char(c: char) -> bool {
    // Non-ASCII is allowed because an arbitrary value can carry literal text:
    // `content-['→']`, `before:content-['·']`. Nothing outside a bracket will
    // resolve to a family anyway, so letting the character through costs a
    // failed lookup and buys the one case where it matters.
    !c.is_ascii()
        || c.is_ascii_alphanumeric()
        || matches!(
            c,
            '-' | '_'
                | '.'
                | '/'
                | '['
                | ']'
                | '('
                | ')'
                | '%'
                | '#'
                | ','
                | '&'
                | '>'
                | '*'
                | '+'
                | '~'
                | '='
                | '\''
                | '"'
                | '\\'
                | ':'
                | '$'
                | '@'
                | ' '
        )
}

/// Splits a utility into the longest family that matches and its value.
///
/// Longest-first, because `min-w-4` is the `min-w` family and not the `min`
/// family with a value of `w-4`, and `border-t-2` is `border-t` rather than
/// `border` with `t-2`.
pub fn split<'a>(
    utility: &'a str,
    families: &'static [&'static str],
) -> Option<(&'static str, &'a str)> {
    let mut best: Option<(&'static str, &'a str)> = None;
    for family in families {
        let candidate = if utility == *family {
            // An exact match — `flex`, `border` — takes an empty value.
            Some("")
        } else {
            utility.strip_prefix(*family).and_then(|tail| {
                // `@container/card-header` names its container with a slash
                // rather than a hyphen, because the name is a label and not
                // a value — the same spelling `group/name` uses.
                tail.strip_prefix('-').or_else(|| {
                    if family.starts_with('@') {
                        tail.strip_prefix('/')
                    } else {
                        // A modifier on the bare family: `bg-conic/oklch`, `shadow/25`.
                        tail.starts_with('/').then_some(tail)
                    }
                })
            })
        };
        let Some(value) = candidate else { continue };
        match best {
            Some((current, _)) if current.len() >= family.len() => {}
            _ => best = Some((*family, value)),
        }
    }
    best
}

/// Escapes a class name for use in a CSS selector.
///
/// `.md\:w-1\/2` — every character CSS gives meaning to has to be escaped or
/// the selector silently means something else. `.w-1/2` is not a syntax
/// error; it is a selector that matches nothing.
pub fn escape(name: &str) -> String {
    let mut out = String::with_capacity(name.len() + 8);
    for c in name.chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            out.push(c);
        } else {
            out.push('\\');
            out.push(c);
        }
    }
    // A class cannot begin with a digit unescaped: `.2xl\:flex` is invalid,
    // and has to be written with the digit as a hex escape.
    if let Some(first) = name.chars().next().filter(char::is_ascii_digit) {
        {
            let mut escaped = String::from("\\3");
            escaped.push(first);
            escaped.push(' ');
            escaped.push_str(&out[first.len_utf8()..]);
            return escaped;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(input: &str) -> Class<'_> {
        class(input).expect("should parse")
    }

    #[test]
    fn variants_come_off_the_front() {
        let c = parse("dark:hover:underline");
        assert_eq!(c.variants, ["dark", "hover"]);
        assert_eq!(c.utility, "underline");
        assert!(!c.negative);
    }

    #[test]
    fn a_colon_inside_brackets_belongs_to_the_variant() {
        // The one that a regex gets wrong, and the one the kit uses most.
        let c = parse("data-[state=open]:animate-in");
        assert_eq!(c.variants, ["data-[state=open]"]);
        assert_eq!(c.utility, "animate-in");

        let c = parse("group-data-[side=bottom]/x:translate-y-1");
        assert_eq!(c.variants, ["group-data-[side=bottom]/x"]);

        // A variant that is itself a selector, complete with its own colon.
        let c = parse("[&:not(:first-child)]:mt-2");
        assert_eq!(c.variants, ["[&:not(:first-child)]"]);
        assert_eq!(c.utility, "mt-2");
    }

    #[test]
    fn a_negative_is_not_a_family() {
        let c = parse("-mt-2");
        assert!(c.negative);
        assert_eq!(c.utility, "mt-2");

        // And a bare `-` is not a class.
        assert_eq!(class("-"), None);
    }

    #[test]
    fn important_sits_after_the_variants() {
        let c = parse("hover:!underline");
        assert_eq!(c.variants, ["hover"]);
        assert!(c.important);
        assert_eq!(c.utility, "underline");
    }

    #[test]
    fn important_may_also_end_the_class() {
        let c = parse("group-data-[collapsible=icon]:p-0!");
        assert_eq!(c.variants, ["group-data-[collapsible=icon]"]);
        assert!(c.important);
        assert_eq!(c.utility, "p-0");
    }

    #[test]
    fn things_that_are_not_classes_are_refused() {
        // A scanner hands this everything it finds, so the refusals matter
        // as much as the parses.
        assert_eq!(class(""), None);
        assert_eq!(class("=>"), None);
        assert_eq!(class("100%"), None);
        assert_eq!(class("#fff"), None);
        assert_eq!(class("hover:"), None);
        assert_eq!(class(":hover"), None);
    }

    #[test]
    fn a_capitalised_identifier_is_not_a_class() {
        // The single most useful refusal when scanning real source: without
        // it, every component name in the file is reported as a class that
        // could not be resolved.
        assert_eq!(class("AccordionPrimitive"), None);
        assert_eq!(class("React.forwardRef"), None);
        // But an arbitrary value may contain capitals, because it is CSS.
        assert!(class("bg-[#FFF]").is_some());
    }

    #[test]
    fn a_family_match_is_the_longest_one() {
        const FAMILIES: &[&str] = &["min-w", "min", "w", "border", "border-t"];
        assert_eq!(split("min-w-4", FAMILIES), Some(("min-w", "4")));
        assert_eq!(split("border-t-2", FAMILIES), Some(("border-t", "2")));
        // An exact match takes an empty value.
        assert_eq!(split("border", FAMILIES), Some(("border", "")));
        assert_eq!(split("nothing-here", FAMILIES), None);
    }

    #[test]
    fn a_selector_escapes_what_css_would_read() {
        assert_eq!(escape("w-1/2"), "w-1\\/2");
        assert_eq!(escape("md:flex"), "md\\:flex");
        assert_eq!(escape("h-[10px]"), "h-\\[10px\\]");
        // A leading digit cannot be backslash-escaped; it needs a hex escape
        // with its trailing space, or the rule is dropped.
        assert_eq!(escape("2xl:flex"), "\\32 xl\\:flex");
    }
}
