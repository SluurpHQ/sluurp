//! What each utility declares.
//!
//! One function, because a table of closures buys nothing a `match` does not
//! and costs the ability to read the thing top to bottom. The order of the
//! families is the order they are emitted in, which is how Tailwind makes
//! `p-4` lose to a later `pt-0` without either knowing about the other.

use super::theme::{self, arbitrary, arbitrary_is_image, color, spacing, trim};

/// One CSS declaration.
pub type Decl = (String, String);

/// Which utilities conflict with which.
///
/// Two classes in the same group cannot both apply, so the later one wins and
/// the earlier is dropped — this is the whole of what `cn` does, and it is
/// decided here rather than in a second table that could disagree.
///
/// The group is a string rather than an enum so it can be handed to the
/// client as data, already reduced to what this project uses.
pub type Group = &'static str;

/// Resolves an arbitrary property: `[--cell-size:2rem]`, `[mask-type:luminance]`.
///
/// The escape hatch for a declaration that has no utility, and the only way
/// to set a custom property from a class — which is how a component hands a
/// measurement to its own children without a style attribute. The kit's
/// calendar sizes every cell this way.
pub fn arbitrary_property(utility: &str) -> Option<(Vec<Decl>, Group)> {
    let (utility, alpha) = theme::modifier(utility);
    let inner = utility.strip_prefix('[')?.strip_suffix(']')?;
    let (property, value) = inner.split_once(':')?;
    if property.is_empty() || value.is_empty() {
        return None;
    }
    // A property is a CSS identifier, possibly a custom one. Anything else
    // here is a variant that was mistaken for a utility.
    if !property
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    let value = theme::arbitrary(&format!("[{value}]"))?;
    let value = match alpha {
        Some(a) => theme::with_opacity(&value, a)?,
        None => value,
    };
    // Its own group, per property: two classes setting the same custom
    // property do conflict, and two setting different ones do not.
    Some((
        vec![(property.to_string(), value)],
        leak(format!("[{property}]")),
    ))
}

/// Resolves a utility to its declarations and its conflict group.
pub fn resolve(family: &str, value: &str, negative: bool) -> Option<(Vec<Decl>, Group)> {
    if negative && !NEGATABLE.contains(&family) {
        return None;
    }
    // A `/` is a fraction (`w-1/2`) or, for some families, a modifier; `p-4/foo` is nothing.
    if let (base, Some(m)) = theme::modifier(value) {
        let fraction = theme::number(base).is_some() && theme::number(m).is_some();
        if !fraction && !MODIFIED.contains(&family) && !super::custom::names_value(value) {
            return None;
        }
    }
    // Nothing negates a keyword: `-z-auto` is nothing.
    if negative && value == "auto" {
        return None;
    }
    theme::COLOR_NAMESPACE.with(|n| {
        n.set(match family {
            "bg" => Some("background-color"),
            "text" => Some("text-color"),
            "border" | "border-x" | "border-y" | "border-t" | "border-r" | "border-b"
            | "border-l" | "border-s" | "border-e" | "divide" => Some("border-color"),
            "ring" => Some("ring-color"),
            "ring-offset" => Some("ring-offset-color"),
            "outline" => Some("outline-color"),
            "decoration" => Some("text-decoration-color"),
            "fill" => Some("fill"),
            "stroke" => Some("stroke"),
            "caret" => Some("caret-color"),
            "accent" => Some("accent-color"),
            "shadow" => Some("box-shadow-color"),
            _ => None,
        })
    });
    // A key of the app's theme names the value, before any built-in name.
    if let Some(found) = themed(family, value, negative) {
        return Some(found);
    }
    let neg = |v: String| -> String {
        if !negative {
            return v;
        }
        if let Some(rest) = v.strip_prefix('-') {
            return rest.to_string();
        }
        if v == "0px" || v == "0" {
            return v;
        }
        // A plain number takes a minus sign; anything else (`var(--x)`,
        // `calc(…)`, `theme(…)`) does not, since `-var(--x)` is not CSS and
        // the declaration would be dropped. Tailwind 4 multiplies by -1.
        if v.starts_with(|c: char| c.is_ascii_digit() || c == '.') {
            format!("-{v}")
        } else {
            format!("calc({v} * -1)")
        }
    };

    let one = |property: &str, value: String, group: Group| -> Option<(Vec<Decl>, Group)> {
        Some((vec![(property.to_string(), value)], group))
    };
    let many =
        |decls: Vec<Decl>, group: Group| -> Option<(Vec<Decl>, Group)> { Some((decls, group)) };

    match family {
        // ------------------------------------------------------- display
        "block" | "inline-block" | "inline" | "flex" | "inline-flex" | "grid" | "inline-grid"
        | "table" | "inline-table" | "table-cell" | "table-row" | "flow-root" | "contents"
        | "table-caption" | "table-column" | "table-column-group" | "table-footer-group"
        | "table-header-group" | "table-row-group"
        | "list-item"
            if value.is_empty() =>
        {
            one("display", family.to_string(), "display")
        }
        "hidden" if value.is_empty() => one("display", "none".into(), "display"),
        "container" if value.is_empty() => {
            let mut decls = vec![("width".to_string(), "100%".to_string())];
            for (_, w) in theme::breakpoints() {
                decls.push((enhanced(&format!("@media (min-width: {w})"), "max-width"), w));
            }
            many(decls, "container")
        }
        "inline" | "block" | "min-inline" | "max-inline" | "min-block" | "max-block" => {
            let axis = if family.ends_with("inline") { "inline" } else { "block" };
            let v = match (family.split_once('-').map(|(m, _)| m), value) {
                (_, "screen") => format!("100{}", if axis == "inline" { "vw" } else { "vh" }),
                (_, "svw" | "lvw" | "dvw") if axis == "inline" => format!("100{value}"),
                (_, "svh" | "lvh" | "dvh") if axis == "block" => format!("100{value}"),
                (_, "lh") if axis == "block" => "1lh".into(),
                (_, v) if axis == "inline" && super::more::container(v).is_some() => super::more::container(v)?,
                (Some("max"), "none") => "none".into(),
                (None, "auto") | (Some("min"), "auto") => "auto".into(),
                (_, "auto") => return None,
                _ => size_value(value)?,
            };
            let property = match family.split_once('-') {
                Some((m, _)) => format!("{m}-{axis}-size"),
                None => format!("{axis}-size"),
            };
            one(&property, v, family_static(family))
        }
        // `table-fixed`: columns as wide as they are set, whatever is in them.
        "table" if value == "fixed" || value == "auto" => {
            one("table-layout", value.to_string(), "table-layout")
        }

        // ------------------------------------------------------ position
        "static" | "fixed" | "absolute" | "relative" | "sticky" if value.is_empty() => {
            one("position", family.to_string(), "position")
        }

        "inset" => one("inset", neg(size_value(value)?), "inset"),
        "inset-x" => one("inset-inline", neg(size_value(value)?), "inset-x"),
        "inset-y" => one("inset-block", neg(size_value(value)?), "inset-y"),
        "inset-s" => one("inset-inline-start", neg(size_value(value)?), "start"),
        "inset-e" => one("inset-inline-end", neg(size_value(value)?), "end"),
        "inset-bs" => one("inset-block-start", neg(size_value(value)?), "inset-bs"),
        "inset-be" => one("inset-block-end", neg(size_value(value)?), "inset-be"),
        "top" | "right" | "bottom" | "left" => {
            one(family, neg(size_value(value)?), family_static(family))
        }
        // The logical sides: `start-0` is the left in a left-to-right page.
        "start" => one("inset-inline-start", neg(size_value(value)?), "start"),
        "end" => one("inset-inline-end", neg(size_value(value)?), "end"),
        // How a width is counted: with the border and padding, or without.
        "box" => match value {
            "border" => one("box-sizing", "border-box".into(), "box"),
            "content" => one("box-sizing", "content-box".into(), "box"),
            _ => None,
        },
        "z" => one("z-index", neg(raw_number(value)?), "z"),

        // -------------------------------------------------------- sizing
        "w" => one("width", width(value)?, "w"),
        "h" => one("height", height(value)?, "h"),
        "size" => {
            let v = size_value(value)?;
            many(
                vec![("width".into(), v.clone()), ("height".into(), v)],
                "size",
            )
        }
        "min-w" => one("min-width", width(value)?, "min-w"),
        "min-h" => one("min-height", height(value)?, "min-h"),
        "max-w" if value == "screen" => one("max-width", "100vw".into(), "max-w"),
        // Legacy: a breakpoint's width (`max-w-screen-md`).
        "max-w" if value.starts_with("screen-") => one("max-width", super::custom::var("breakpoint", &value["screen-".len()..])?, "max-w"),
        "max-w" if value != "auto" => one("max-width", max_size(value)?, "max-w"),
        "max-h" if matches!(value, "svh" | "dvh" | "lvh" | "lh") => one("max-height", height(value)?, "max-h"),
        "max-h" if value != "auto" => one("max-height", max_size(value)?, "max-h"),
        "aspect" => one("aspect-ratio", aspect(value)?, "aspect"),

        // ------------------------------------------------------- spacing
        "p" => one("padding", spacing_or_arbitrary(value)?, "p"),
        "px" => one("padding-inline", spacing_or_arbitrary(value)?, "px"),
        "py" => one("padding-block", spacing_or_arbitrary(value)?, "py"),
        "pt" => one("padding-top", spacing_or_arbitrary(value)?, "pt"),
        "pr" => one("padding-right", spacing_or_arbitrary(value)?, "pr"),
        "pb" => one("padding-bottom", spacing_or_arbitrary(value)?, "pb"),
        "pl" => one("padding-left", spacing_or_arbitrary(value)?, "pl"),
        "ps" => one("padding-inline-start", spacing_or_arbitrary(value)?, "ps"),
        "pe" => one("padding-inline-end", spacing_or_arbitrary(value)?, "pe"),
        "pbs" => one("padding-block-start", spacing_or_arbitrary(value)?, "pbs"),
        "pbe" => one("padding-block-end", spacing_or_arbitrary(value)?, "pbe"),

        "m" => one("margin", neg(spacing_or_arbitrary(value)?), "m"),
        "mx" => one("margin-inline", neg(spacing_or_arbitrary(value)?), "mx"),
        "my" => one("margin-block", neg(spacing_or_arbitrary(value)?), "my"),
        "mt" => one("margin-top", neg(spacing_or_arbitrary(value)?), "mt"),
        "mr" => one("margin-right", neg(spacing_or_arbitrary(value)?), "mr"),
        "mb" => one("margin-bottom", neg(spacing_or_arbitrary(value)?), "mb"),
        "ml" => one("margin-left", neg(spacing_or_arbitrary(value)?), "ml"),
        "ms" => one(
            "margin-inline-start",
            neg(spacing_or_arbitrary(value)?),
            "ms",
        ),
        "me" => one("margin-inline-end", neg(spacing_or_arbitrary(value)?), "me"),
        "mbs" => one("margin-block-start", neg(spacing_or_arbitrary(value)?), "mbs"),
        "mbe" => one("margin-block-end", neg(spacing_or_arbitrary(value)?), "mbe"),

        // `space-x` and `space-y` put the margin between children rather than
        // around them, which is why they need a child selector and why the
        // generator has to know this family is not a plain declaration.
        "space-x" | "space-y" if value == "reverse" && !negative => one(
            if family == "space-x" { "--tw-space-x-reverse" } else { "--tw-space-y-reverse" },
            "1".into(),
            if family == "space-x" { "space-x-reverse" } else { "space-y-reverse" },
        ),
        // As Tailwind 4: the gap after every child but the last, on the side
        // `-reverse` says.
        "space-x" | "space-y" => {
            let v = neg(spacing_or_arbitrary(value)?);
            let (axis, start, end) = if family == "space-x" {
                ("x", "margin-inline-start", "margin-inline-end")
            } else {
                ("y", "margin-block-start", "margin-block-end")
            };
            many(
                vec![
                    (format!("--tw-space-{axis}-reverse"), "0".into()),
                    (start.to_string(), format!("calc({v} * var(--tw-space-{axis}-reverse))")),
                    (end.to_string(), format!("calc({v} * calc(1 - var(--tw-space-{axis}-reverse)))")),
                ],
                family_static(family),
            )
        }

        // ---------------------------------------------------------- flex
        "flex-row" if value.is_empty() => one("flex-direction", "row".into(), "flex-direction"),
        "flex-row-reverse" if value.is_empty() => {
            one("flex-direction", "row-reverse".into(), "flex-direction")
        }
        "flex-col" if value.is_empty() => one("flex-direction", "column".into(), "flex-direction"),
        "flex-col-reverse" if value.is_empty() => {
            one("flex-direction", "column-reverse".into(), "flex-direction")
        }
        "flex-wrap" if value.is_empty() => one("flex-wrap", "wrap".into(), "flex-wrap"),
        "flex-nowrap" if value.is_empty() => one("flex-wrap", "nowrap".into(), "flex-wrap"),
        // Tailwind's legacy names, which it still answers: `flex-grow`, `flex-shrink` as `grow`, `shrink`.
        "flex" if value == "grow" || value.starts_with("grow-") => {
            one("flex-grow", value.strip_prefix("grow-").map(raw_number).unwrap_or(Some("1".into()))?, "grow")
        }
        "flex" if value == "shrink" || value.starts_with("shrink-") => {
            one("flex-shrink", value.strip_prefix("shrink-").map(raw_number).unwrap_or(Some("1".into()))?, "shrink")
        }
        "flex" => one("flex", flex_value(value)?, "flex"),
        "grow" => one(
            "flex-grow",
            if value.is_empty() {
                "1".into()
            } else {
                raw_number(value)?
            },
            "grow",
        ),
        "shrink" => one(
            "flex-shrink",
            if value.is_empty() {
                "1".into()
            } else {
                raw_number(value)?
            },
            "shrink",
        ),
        "basis" => one(
            "flex-basis",
            super::custom::var("spacing", value).or_else(|| super::more::container(value)).or_else(|| size_value(value))?,
            "basis",
        ),
        "order" => one(
            "order",
            match value {
                "first" | "last" | "none" if negative => return None,
                "first" => "-9999".into(),
                "last" => "9999".into(),
                "none" => "0".into(),
                v => neg(raw_number(v).or_else(|| arbitrary(v))?),
            },
            "order",
        ),
        // Multi-column layout: `columns-3`, `columns-auto`, `columns-[16rem]`.
        "columns" => one(
            "columns",
            match value {
                "auto" => "auto".to_string(),
                v if v.chars().all(|c| c.is_ascii_digit()) && !v.is_empty() => v.to_string(),
                v => super::more::container(v).or_else(|| arbitrary(v))?,
            },
            "columns",
        ),

        "items" => one("align-items", align(value)?, "items"),
        "justify" => one("justify-content", align(value)?, "justify"),
        // A grid's items along the row, and one item's own place in it.
        "justify-items" => one("justify-items", grid_align(value)?, "justify-items"),
        "justify-self" if value != "baseline" => one("justify-self", align(value)?, "justify-self"),
        "place-self" => one("place-self", grid_align(value)?, "place-self"),
        "self" => one("align-self", align(value)?, "self"),
        // `content-*` is two families wearing one prefix: `content-center`
        // aligns a flex container's lines, `content-['x']` and `content-none`
        // set a pseudo-element's content. Told apart by shape, because
        // Tailwind tells them apart by shape.
        "content" if value == "none" => many(
            vec![
                ("--tw-content".to_string(), "none".to_string()),
                ("content".to_string(), "none".to_string()),
            ],
            "content",
        ),
        "content" if value.starts_with('[') => many(
            vec![
                ("--tw-content".to_string(), theme::arbitrary(value)?),
                ("content".to_string(), "var(--tw-content)".to_string()),
            ],
            "content",
        ),
        "content" => one("align-content", align(value)?, "align-content"),
        "place-content" if value == "baseline" => one("place-content", "baseline start".into(), "place-content"),
        "place-content" => one("place-content", grid_align(value)?, "place-content"),
        "place-items" => one("place-items", grid_align(value)?, "place-items"),
        "contain" => one(
            "contain",
            match value {
                "none" | "content" | "strict" => value.to_string(),
                "size" | "inline-size" | "layout" | "style" | "paint" => {
                    let var = format!("--tw-contain-{}", if value == "inline-size" { "size" } else { value });
                    return many(
                        vec![
                            (var, value.to_string()),
                            ("contain".into(), "var(--tw-contain-size,) var(--tw-contain-layout,) var(--tw-contain-paint,) var(--tw-contain-style,)".into()),
                        ],
                        "contain",
                    );
                }
                v => arbitrary(v)?,
            },
            "contain",
        ),
        "gap" => one("gap", spacing_or_arbitrary(value)?, "gap"),
        "gap-x" => one("column-gap", spacing_or_arbitrary(value)?, "gap-x"),
        "gap-y" => one("row-gap", spacing_or_arbitrary(value)?, "gap-y"),

        // ---------------------------------------------------------- grid
        "grid-cols" if value == "subgrid" => one("grid-template-columns", "subgrid".into(), "grid-cols"),
        "grid-rows" if value == "subgrid" => one("grid-template-rows", "subgrid".into(), "grid-rows"),
        "grid-cols" => one("grid-template-columns", track(value)?, "grid-cols"),
        "grid-rows" => one("grid-template-rows", track(value)?, "grid-rows"),
        "col-span" => one(
            "grid-column",
            if value == "full" {
                "1 / -1".into()
            } else {
                format!("span {} / span {}", raw_number(value)?, raw_number(value)?)
            },
            "col-span",
        ),
        "row-span" => one(
            "grid-row",
            if value == "full" {
                "1 / -1".into()
            } else {
                format!("span {} / span {}", raw_number(value)?, raw_number(value)?)
            },
            "row-span",
        ),
        "col-start" => one("grid-column-start", neg(raw_number(value)?), "col-start"),
        "col-end" => one("grid-column-end", neg(raw_number(value)?), "col-end"),
        "row-start" => one("grid-row-start", neg(raw_number(value)?), "row-start"),
        "row-end" => one("grid-row-end", neg(raw_number(value)?), "row-end"),

        // Where a `scroll-into-view` comes to rest. Without these an item
        // scrolled to inside a padded, scrolling list lands flush against
        // the edge with its own padding hidden behind it.
        "scroll-m" => one("scroll-margin", neg(spacing_or_arbitrary(value)?), "scroll-m"),
        "scroll-mx" => one("scroll-margin-inline", neg(spacing_or_arbitrary(value)?), "scroll-mx"),
        "scroll-my" => one("scroll-margin-block", neg(spacing_or_arbitrary(value)?), "scroll-my"),
        "scroll-mt" => one("scroll-margin-top", neg(spacing_or_arbitrary(value)?), "scroll-mt"),
        "scroll-mb" => one("scroll-margin-bottom", neg(spacing_or_arbitrary(value)?), "scroll-mb"),
        "scroll-p" => one("scroll-padding", spacing_or_arbitrary(value)?, "scroll-p"),
        "scroll-ml" | "scroll-mr" | "scroll-ms" | "scroll-me" | "scroll-mbs" | "scroll-mbe" | "scroll-pt" | "scroll-pr"
        | "scroll-pb" | "scroll-pl" | "scroll-ps" | "scroll-pe" | "scroll-pbs" | "scroll-pbe" => {
            let (kind, side) = family["scroll-".len()..].split_at(1);
            let side = match side {
                "t" => "top",
                "r" => "right",
                "b" => "bottom",
                "l" => "left",
                "s" => "inline-start",
                "e" => "inline-end",
                "bs" => "block-start",
                _ => "block-end",
            };
            let property = format!("scroll-{}-{side}", if kind == "m" { "margin" } else { "padding" });
            let v = spacing_or_arbitrary(value)?;
            one(&property, if kind == "m" { neg(v) } else { v }, family_static(family))
        }
        "scroll-px" => one("scroll-padding-inline", spacing_or_arbitrary(value)?, "scroll-px"),
        "scroll-py" => one("scroll-padding-block", spacing_or_arbitrary(value)?, "scroll-py"),

        // -------------------------------------------------- typography
        "text" => {
            // A size from the app's `@theme`: `--text-hero`, with its
            // `--text-hero--line-height` when it has one.
            if let Some(size) = super::custom::var("text", value) {
                let mut decls = vec![("font-size".to_string(), size)];
                if super::custom::token(&format!("text-{value}--line-height")).is_some() {
                    decls.push((
                        "line-height".into(),
                        format!("var(--tw-leading, var(--text-{value}--line-height))"),
                    ));
                }
                size_extras(value, &mut decls);
                return many(decls, "font-size");
            }
            let mut made = text(value)?;
            if made.1 == "font-size" {
                size_extras(value, &mut made.0);
            }
            Some(made)
        }
        "font" => {
            if let Some(weight) = super::custom::var("font-weight", value).or_else(|| theme::font_weight(value).map(String::from)) {
                return memo("--tw-font-weight", "font-weight", weight, "font-weight");
            }
            let weightish = theme::hint(value).is_none()
                && arbitrary(value).is_some_and(|v| v.parse::<f64>().is_ok() || v.starts_with("var("));
            if matches!(theme::hint(value), Some("number" | "integer")) || weightish {
                return memo("--tw-font-weight", "font-weight", arbitrary(value)?, "font-weight");
            }
            if value.starts_with("weight-") {
                return None;
            }
            let family_value = match value {
                "sans" | "serif" | "mono" if super::custom::cleared("font") => {
                    return one("font-family", super::custom::var("font", value)?, "font-family");
                }
                "sans" => "var(--sans, ui-sans-serif, system-ui, sans-serif, \"Apple Color Emoji\", \"Segoe UI Emoji\", \"Segoe UI Symbol\", \"Noto Color Emoji\")",
                "serif" => "ui-serif, Georgia, Cambria, \"Times New Roman\", Times, serif",
                "mono" => "var(--mono, ui-monospace, SFMono-Regular, Menlo, Monaco, Consolas, \"Liberation Mono\", \"Courier New\", monospace)",
                _ => {
                    let v = super::custom::var("font", value).or_else(|| arbitrary(value))?;
                    return one("font-family", v, "font-family");
                }
            };
            one("font-family", family_value.to_string(), "font-family")
        }
        "font-features" => one("font-feature-settings", arbitrary(value)?, "font-features"),
        "leading" => memo("--tw-leading", "line-height", theme::leading(value)?, "leading"),
        "tracking" => memo(
            "--tw-tracking",
            "letter-spacing",
            neg(super::custom::var("tracking", value)
                .or_else(|| theme::tracking(value).map(str::to_string))
                .or_else(|| arbitrary(value))?),
            "tracking",
        ),
        "whitespace" if matches!(value, "normal" | "nowrap" | "pre" | "pre-line" | "pre-wrap" | "break-spaces") => {
            one("white-space", value.to_string(), "whitespace")
        }
        "break-words" if value.is_empty() => one("overflow-wrap", "break-word".into(), "break"),
        "break-all" if value.is_empty() => one("word-break", "break-all".into(), "break"),
        "truncate" if value.is_empty() => many(
            vec![
                ("overflow".into(), "hidden".into()),
                ("text-overflow".into(), "ellipsis".into()),
                ("white-space".into(), "nowrap".into()),
            ],
            "text-overflow",
        ),
        "underline" if value.is_empty() => one(
            "text-decoration-line",
            "underline".into(),
            "decoration-line",
        ),
        "line-through" if value.is_empty() => one(
            "text-decoration-line",
            "line-through".into(),
            "decoration-line",
        ),
        "no-underline" if value.is_empty() => {
            one("text-decoration-line", "none".into(), "decoration-line")
        }
        "underline-offset" if super::custom::var("text-underline-offset", value).is_some() => {
            one("text-underline-offset", super::custom::var("text-underline-offset", value)?, "underline-offset")
        }
        "underline-offset" if !value.is_empty() => one(
            "text-underline-offset",
            if value == "auto" { "auto".into() } else { neg(px_or_arbitrary(value)?) },
            "underline-offset",
        ),
        "uppercase" | "lowercase" | "capitalize" if value.is_empty() => {
            one("text-transform", family.to_string(), "text-transform")
        }
        "normal-case" if value.is_empty() => one("text-transform", "none".into(), "text-transform"),
        "antialiased" if value.is_empty() => many(
            vec![
                ("-webkit-font-smoothing".into(), "antialiased".into()),
                ("-moz-osx-font-smoothing".into(), "grayscale".into()),
            ],
            "font-smoothing",
        ),
        "align" => one(
            "vertical-align",
            match value {
                "baseline" | "top" | "middle" | "bottom" | "text-top" | "text-bottom" | "sub" | "super" => value.to_string(),
                v => arbitrary(v)?,
            },
            "vertical-align",
        ),
        "list" => match value {
            "none" | "disc" | "decimal" => one("list-style-type", value.into(), "list-style-type"),
            "inside" | "outside" => one("list-style-position", value.into(), "list-style-position"),
            v => one("list-style-type", arbitrary(v)?, "list-style-type"),
        },
        // How wide a tab is: `tab-4`, `tab-[12px]`.
        "tab" => one("tab-size", theme::integer(value).map(trim).or_else(|| arbitrary(value))?, "tab"),

        // ----------------------------------------------------- containers
        //
        // Marking an element as a container is what gives `@lg/main:` an
        // element to measure. Without it the query matches nothing and the
        // layout silently stays at its narrow arrangement.
        "@container" => {
            // `@container`, `@container-size`, `@container/name`, `@container-normal/name`.
            let (kind, name) = match value.split_once('/') {
                Some((kind, name)) => (kind, Some(name)),
                None if matches!(value, "normal" | "size") => (value, None),
                None if value.is_empty() => ("", None),
                None => ("", Some(value)),
            };
            let kind = match kind {
                "" => "inline-size",
                "normal" | "size" => kind,
                _ => return None,
            };
            match name {
                Some(name) if kind == "normal" => one("container", name.to_string(), "container"),
                Some(name) => one("container", format!("{name} / {kind}"), "container"),
                None => one("container-type", kind.to_string(), "container"),
            }
        }

        // ----------------------------------------------------- gradients
        //
        // Three classes for one gradient — the direction, the start and the
        // end — so they are three custom properties that one `background-
        // image` reads, for the same reason the transforms are.
        "bg-gradient-to" | "bg-linear-to" => {
            let (value, m) = theme::modifier(value);
            let direction = match value {
                "t" => "to top",
                "tr" => "to top right",
                "r" => "to right",
                "br" => "to bottom right",
                "b" => "to bottom",
                "bl" => "to bottom left",
                "l" => "to left",
                "tl" => "to top left",
                _ => return None,
            };
            linear_gradient(direction.into(), m, "bg-image")
        }
        "from" | "via" | "to" if is_percent(value) => one(
            match family {
                "from" => "--tw-gradient-from-position",
                "via" => "--tw-gradient-via-position",
                _ => "--tw-gradient-to-position",
            },
            arbitrary(value).unwrap_or_else(|| value.to_string()),
            match family {
                "from" => "gradient-from-position",
                "via" => "gradient-via-position",
                _ => "gradient-to-position",
            },
        ),
        "from" | "to" => many(
            vec![
                (format!("--tw-gradient-{family}"), color(value)?),
                ("--tw-gradient-stops".into(), STOPS.into()),
            ],
            if family == "from" { "gradient-from" } else { "gradient-to" },
        ),
        "via" if value == "none" => one("--tw-gradient-via-stops", "initial".into(), "gradient-via"),
        "via" => many(
            vec![
                ("--tw-gradient-via".into(), color(value)?),
                (
                    "--tw-gradient-via-stops".into(),
                    "var(--tw-gradient-position), var(--tw-gradient-from) var(--tw-gradient-from-position), \
                     var(--tw-gradient-via) var(--tw-gradient-via-position), var(--tw-gradient-to) var(--tw-gradient-to-position)"
                        .into(),
                ),
                ("--tw-gradient-stops".into(), "var(--tw-gradient-via-stops)".into()),
            ],
            "gradient-via",
        ),

        // ------------------------------------------------------- filters
        "brightness" => filter("brightness", percentage(value)?, "brightness"),
        "contrast" => filter("contrast", percentage(value)?, "contrast"),
        "saturate" => filter("saturate", percentage(value)?, "saturate"),
        "grayscale" => filter(
            "grayscale",
            if value.is_empty() {
                "100%".into()
            } else {
                percentage(value)?
            },
            "grayscale",
        ),
        "invert" => filter(
            "invert",
            if value.is_empty() {
                "100%".into()
            } else {
                percentage(value)?
            },
            "invert",
        ),
        "backdrop-blur" if super::custom::var("backdrop-blur", value).is_some() => many(
            vec![
                ("--tw-backdrop-blur".into(), format!("blur({})", super::custom::var("backdrop-blur", value)?)),
                ("backdrop-filter".into(), super::more::BACKDROP.into()),
            ],
            "backdrop-blur",
        ),
        "blur" | "backdrop-blur" if value == "none" && super::custom::token("blur-none").is_none() => {
            let (var, property, all) = if family == "blur" {
                ("--tw-blur", "filter", super::more::FILTER)
            } else {
                ("--tw-backdrop-blur", "backdrop-filter", super::more::BACKDROP)
            };
            many(vec![(var.into(), " ".into()), (property.into(), all.into())], family_static(family))
        }
        "blur" | "backdrop-blur" if super::custom::token(&format!("blur-{value}")).is_some() => {
            let v = format!("blur(var(--blur-{value}))");
            if family == "blur" {
                filter("blur", format!("var(--blur-{value})"), "blur")
            } else {
                many(vec![("--tw-backdrop-blur".into(), v), ("backdrop-filter".into(), super::more::BACKDROP.into())], "backdrop-blur")
            }
        }
        "blur" => filter(
            "blur",
            match value {
                "" => "8px".to_string(),
                "xs" => "4px".to_string(),
                "sm" => "8px".to_string(),
                "md" => "12px".to_string(),
                "lg" => "16px".to_string(),
                "xl" => "24px".to_string(),
                "2xl" => "40px".to_string(),
                "3xl" => "64px".to_string(),
                v => arbitrary(v)?,
            },
            "blur",
        ),
        "backdrop-blur" => {
            let radius = match value {
                "" | "sm" => "8px".to_string(),
                "xs" => "4px".to_string(),
                "md" => "12px".to_string(),
                "lg" => "16px".to_string(),
                "xl" => "24px".to_string(),
                v => arbitrary(v)?,
            };
            many(
                vec![
                    ("--tw-backdrop-blur".into(), format!("blur({radius})")),
                    ("backdrop-filter".into(), super::more::BACKDROP.into()),
                ],
                "backdrop-blur",
            )
        }

        // ------------------------------------------------------- colours
        "bg" if matches!(
            value,
            "repeat" | "no-repeat" | "repeat-x" | "repeat-y" | "repeat-round" | "repeat-space"
        ) =>
        {
            one("background-repeat", value.trim_start_matches("repeat-").replace("x", "repeat-x").replace("y", "repeat-y"), "bg-repeat")
        }
        "bg" if matches!(value, "fixed" | "local" | "scroll") => one("background-attachment", value.into(), "bg-attachment"),
        "bg" if matches!(value, "auto" | "cover" | "contain") => one("background-size", value.into(), "bg-size"),
        // And the older names, `bg-right-top`.
        "bg" if matches!(
            value,
            "center" | "top" | "bottom" | "left" | "right" | "top-left" | "top-right" | "bottom-left" | "bottom-right"
                | "left-top" | "right-top" | "left-bottom" | "right-bottom"
        ) => one("background-position", value.replace('-', " "), "bg-position"),
        // What a written value is, when no hint says: a size word, a position, an image, else a colour.
        "bg" if arbitrary(value).is_some() && !theme::arbitrary_is_color(value) && !arbitrary_is_image(value) => {
            let v = arbitrary(value)?;
            let size = matches!(theme::hint(value), Some("size" | "length" | "bg-size"))
                || (theme::hint(value).is_none() && matches!(v.as_str(), "cover" | "contain" | "auto"));
            let position = theme::hint(value) == Some("position")
                || (theme::hint(value).is_none() && v.split(' ').all(|w| w.parse::<f64>().is_ok() || w.ends_with('%') || w.ends_with("px") || w.ends_with("rem") || w.ends_with("em") || matches!(w, "left" | "right" | "top" | "bottom" | "center")));
            if size {
                one("background-size", v, "bg-size")
            } else if position {
                one("background-position", v, "bg-position")
            } else {
                one("background-color", color(value)?, "bg-color")
            }
        }
        "bg" if value == "none" => one("background-image", "none".into(), "bg-image"),
        "bg" if value.starts_with("clip-") => {
            let clip = match &value[5..] {
                "border" => "border-box",
                "padding" => "padding-box",
                "content" => "content-box",
                "text" => "text",
                _ => return None,
            };
            one("background-clip", clip.to_string(), "bg-clip")
        }
        // An arbitrary image: hinted as one (`bg-[image:var(--x)]`), or
        // written as one (`bg-[url(…)]`, `bg-[linear-gradient(…)]`). Without
        // this it became a background-color, which no browser accepts.
        "bg" if arbitrary_is_image(value) => one("background-image", arbitrary(value)?, "bg-image"),
        "bg" => one("background-color", color(value)?, "bg-color"),
        "fill" | "stroke" if value == "none" => one(family, "none".into(), family_static(family)),
        "fill" => one("fill", color(value)?, "fill"),
        "stroke" if value.chars().all(|c| c.is_ascii_digit()) && !value.is_empty() => {
            one("stroke-width", value.to_string(), "stroke-width")
        }
        "stroke" if matches!(theme::hint(value), Some("length" | "number" | "percentage"))
            || (theme::hint(value).is_none() && arbitrary(value).is_some_and(|v| v.parse::<f64>().is_ok() || v.ends_with("px") || v.ends_with('%'))) => {
            one("stroke-width", arbitrary(value)?, "stroke-width")
        }
        "stroke" => one("stroke", color(value)?, "stroke"),
        "caret" => one("caret-color", color(value)?, "caret-color"),
        "accent" => one("accent-color", color(value)?, "accent-color"),
        // Legacy: `decoration-slice`, `decoration-clone` are `box-decoration-*`.
        "decoration" if matches!(value, "slice" | "clone") => one("box-decoration-break", value.into(), "box-decoration"),
        "decoration" if matches!(value, "solid" | "double" | "dotted" | "dashed" | "wavy") => one(
            "text-decoration-style",
            value.to_string(),
            "decoration-style",
        ),
        "decoration" if matches!(value, "auto" | "from-font") => one("text-decoration-thickness", value.into(), "decoration-thickness"),
        "decoration" if value.chars().all(|c| c.is_ascii_digit()) && !value.is_empty() => {
            one("text-decoration-thickness", format!("{value}px"), "decoration-thickness")
        }
        "decoration" if matches!(theme::hint(value), Some("length" | "percentage"))
            || (theme::hint(value).is_none() && arbitrary(value).is_some_and(|v| ["px", "rem", "em", "%"].iter().any(|u| v.ends_with(u)))) =>
        {
            // A percentage is of the font size, as em: Safari takes no percentage here.
            let v = arbitrary(value)?;
            let v = match v.strip_suffix('%').and_then(|n| n.parse::<f64>().ok()) {
                Some(n) => format!("{}em", trim(n / 100.0)),
                None => v,
            };
            one("text-decoration-thickness", v, "decoration-thickness")
        }
        "decoration" if super::custom::var("text-decoration-thickness", value).is_some() => {
            one("text-decoration-thickness", super::custom::var("text-decoration-thickness", value)?, "decoration-thickness")
        }
        "decoration" => one("text-decoration-color", color(value)?, "decoration-color"),

        // A table's cells, with space between or none.
        "border-spacing" | "border-spacing-x" | "border-spacing-y" => {
            let v = spacing_or_arbitrary(value)?;
            let mut decls = Vec::new();
            if family != "border-spacing-y" {
                decls.push(("--tw-border-spacing-x".to_string(), v.clone()));
            }
            if family != "border-spacing-x" {
                decls.push(("--tw-border-spacing-y".to_string(), v));
            }
            decls.push(("border-spacing".into(), "var(--tw-border-spacing-x) var(--tw-border-spacing-y)".into()));
            many(decls, family_static(family))
        }

        // Scroll snapping: the axis and how firmly (`snap-x snap-mandatory`),
        // and where a child lands (`snap-start`).
        "snap" => match value {
            "x" | "y" | "both" => one(
                "scroll-snap-type",
                format!("{value} var(--tw-scroll-snap-strictness, proximity)"),
                "snap-type",
            ),
            "none" => one("scroll-snap-type", "none".into(), "snap-type"),
            "mandatory" | "proximity" => one(
                "--tw-scroll-snap-strictness",
                value.to_string(),
                "snap-strictness",
            ),
            "start" | "end" | "center" => one("scroll-snap-align", value.to_string(), "snap-align"),
            "align-none" => one("scroll-snap-align", "none".into(), "snap-align"),
            "normal" | "always" => one("scroll-snap-stop", value.to_string(), "snap-stop"),
            _ => None,
        },

        // -------------------------------------------------------- border
        // `divide-y` and `divide-x`: a line between children, which, like
        // `space-*`, is a rule on the children rather than the element;
        // `divide-{colour}` and `divide-{style}` say what that line is.
        "divide-x" | "divide-y" | "divide" => divide(family, value),
        "border" => border(value, ""),
        "border-x" => border(value, "-x"),
        "border-y" => border(value, "-y"),
        "border-t" => border(value, "-t"),
        "border-r" => border(value, "-r"),
        "border-b" => border(value, "-b"),
        "border-l" => border(value, "-l"),
        "border-s" => border(value, "-s"),
        "border-e" => border(value, "-e"),
        "rounded" => one("border-radius", theme::radius(value)?, "rounded"),
        "rounded-t" => corners(value, &["top-left", "top-right"], "rounded-t"),
        "rounded-b" => corners(value, &["bottom-left", "bottom-right"], "rounded-b"),
        "rounded-l" => corners(value, &["top-left", "bottom-left"], "rounded-l"),
        "rounded-r" => corners(value, &["top-right", "bottom-right"], "rounded-r"),
        "rounded-tl" => corners(value, &["top-left"], "rounded-tl"),
        "rounded-tr" => corners(value, &["top-right"], "rounded-tr"),
        "rounded-bl" => corners(value, &["bottom-left"], "rounded-bl"),
        "rounded-br" => corners(value, &["bottom-right"], "rounded-br"),

        "line-clamp" => {
            let themed = super::custom::var("line-clamp", value);
            if value == "none" && themed.is_none() {
                return many(
                    vec![
                        ("overflow".into(), "visible".into()),
                        ("display".into(), "block".into()),
                        ("-webkit-box-orient".into(), "horizontal".into()),
                        ("-webkit-line-clamp".into(), "unset".into()),
                    ],
                    "line-clamp",
                );
            }
            many(
                vec![
                    ("overflow".into(), "hidden".into()),
                    ("display".into(), "-webkit-box".into()),
                    ("-webkit-box-orient".into(), "vertical".into()),
                    ("-webkit-line-clamp".into(), themed.map_or_else(|| raw_number(value), Some)?),
                ],
                "line-clamp",
            )
        }
        "caption" if matches!(value, "top" | "bottom") => one("caption-side", value.to_string(), "caption-side"),

        // ------------------------------------------------------ effects
        // One `box-shadow` made of five, so a shadow, a ring and an inset
        // shadow on one element all show.
        "shadow" => {
            let (size, alpha) = theme::modifier(value);
            let shadow = super::custom::token(&format!("shadow-{size}"))
                .or_else(|| theme::shadow(size).map(String::from))
                // Written out, a shadow is a shadow (`shadow-[var(--sh-1)]`);
                // only a colour hint makes it a colour, as in Tailwind 4.
                // A bare `var()` is a shadow here, as in Tailwind 4.
                .or_else(|| (size.starts_with('[') && theme::hint(size) != Some("color") && (!theme::arbitrary_is_color(size) || theme::hint(size).is_none() && arbitrary(size).is_some_and(|v| v.starts_with("var(")))).then(|| arbitrary(size)).flatten());
            match shadow {
                Some(shadow) => box_shadow("--tw-shadow", &shadow, "shadow", alpha, "shadow"),
                // `shadow-<colour>` recolours rather than resizes.
                None => shadow_color("shadow", value, "shadow-color"),
            }
        }
        "opacity" => one("opacity", opacity(value)?, "opacity"),
        "mix-blend" if matches!(value, "normal" | "multiply" | "screen" | "overlay" | "darken" | "lighten" | "color-dodge" | "color-burn" | "hard-light" | "soft-light" | "difference" | "exclusion" | "hue" | "saturation" | "color" | "luminosity" | "plus-darker" | "plus-lighter") => {
            one("mix-blend-mode", value.to_string(), "mix-blend")
        }

        // The ring is a shadow rather than an outline, so it follows the
        // border radius — which is the entire reason Tailwind has it.
        // Rendered inside the edge rather than around it.
        "ring" if value == "inset" => one("--tw-ring-inset", "inset".into(), "ring-inset"),
        "ring" if is_width(value) => {
            let width = if value.is_empty() { default_width("ring") } else { px_or_arbitrary(value)? };
            many(
                vec![
                    (
                        "--tw-ring-shadow".into(),
                        format!("var(--tw-ring-inset,) 0 0 0 calc({width} + var(--tw-ring-offset-width)) var(--tw-ring-color, currentcolor)"),
                    ),
                    ("box-shadow".into(), BOX_SHADOW.into()),
                ],
                "ring-w",
            )
        }
        "ring" => one("--tw-ring-color", color(value)?, "ring-color"),
        "ring-offset" if is_width(value) && !value.is_empty() => many(
            vec![
                ("--tw-ring-offset-width".into(), px_or_arbitrary(value)?),
                (
                    "--tw-ring-offset-shadow".into(),
                    "var(--tw-ring-inset,) 0 0 0 var(--tw-ring-offset-width) var(--tw-ring-offset-color)".into(),
                ),
            ],
            "ring-offset-w",
        ),
        "ring-offset" => one("--tw-ring-offset-color", color(value)?, "ring-offset-color"),

        "outline" => match value {
            // A width draws solid unless `outline-dashed` says otherwise.
            "" => many(
                vec![
                    ("outline-style".into(), "var(--tw-outline-style)".into()),
                    ("outline-width".into(), default_width("outline")),
                ],
                "outline-w",
            ),
            "none" | "solid" | "dashed" | "dotted" | "double" => many(
                vec![
                    ("--tw-outline-style".into(), value.into()),
                    ("outline-style".into(), value.into()),
                ],
                "outline-style",
            ),
            // None, except where colours are forced and an outline is the only focus there is.
            "hidden" => many(
                vec![
                    ("--tw-outline-style".into(), "none".into()),
                    ("outline-style".into(), "none".into()),
                    (enhanced("@media (forced-colors: active)", "outline"), "2px solid transparent".into()),
                    (enhanced("@media (forced-colors: active)", "outline-offset"), "2px".into()),
                ],
                "outline-style",
            ),
            v if v.chars().next().is_some_and(|c| c.is_ascii_digit()) || (v.starts_with('[') && !theme::arbitrary_is_color(v)) => many(
                vec![
                    ("outline-style".into(), "var(--tw-outline-style)".into()),
                    ("outline-width".into(), px_or_arbitrary(v)?),
                ],
                "outline-w",
            ),
            v => one("outline-color", color(v)?, "outline-color"),
        },
        "outline-offset" if !value.is_empty() => one(
            "outline-offset",
            neg(px_or_arbitrary(value)?),
            "outline-offset",
        ),

        // ---------------------------------------------------- transforms
        //
        // Each axis is its own custom property so that `translate-x` and
        // `rotate` on the same element compose instead of overwriting one
        // another, which a plain `transform` declaration would do.
        // `translate-1/2` moves along both axes, as in Tailwind 4; the
        // centring idiom `-translate-1/2` depends on it.
        //
        // The 2D transforms write the `translate`, `rotate` and `scale`
        // properties, as Tailwind 4 does, and not `transform`. The one
        // `transform` they used to share began with `translate3d(…)`, a 3D
        // function that puts the element on its own layer: text centred with
        // `-translate-x-1/2 -translate-y-1/2` was rendered a little blurred,
        // unlike the same text under `translate(-50%, -50%)`.
        "translate" if value == "none" => one("translate", "none".into(), "translate"),
        "translate" if value == "3d" && !negative => one(
            "translate",
            "var(--tw-translate-x, 0) var(--tw-translate-y, 0) var(--tw-translate-z, 0)".into(),
            "translate",
        ),
        "translate" => {
            let v = neg(size_value(value)?);
            Some((
                vec![
                    ("--tw-translate-x".to_string(), v.clone()),
                    ("--tw-translate-y".to_string(), v),
                    ("translate".to_string(), TRANSLATE.to_string()),
                ],
                "translate",
            ))
        }
        "translate-x" => translate("--tw-translate-x", neg(size_value(value)?), "translate-x"),
        "translate-y" => translate("--tw-translate-y", neg(size_value(value)?), "translate-y"),
        "rotate" if value == "none" && !negative => one("rotate", "none".into(), "rotate"),
        "rotate" => one("rotate", super::more::angle(value, negative)?, "rotate"),
        "scale" if negative && matches!(value, "none" | "3d") => None,
        "scale" if value == "none" => one("scale", "none".into(), "scale"),
        "scale" if value == "3d" => one("scale", "var(--tw-scale-x, 1) var(--tw-scale-y, 1) var(--tw-scale-z, 1)".into(), "scale"),
        // An arbitrary scale is the whole property: `scale-[2_1.5_3]`.
        "scale" if arbitrary(value).is_some() => {
            let v = arbitrary(value)?;
            one("scale", if negative { format!("calc({v} * -1)") } else { v }, "scale")
        }
        "scale" => {
            let v = raw_number(value).map(|n| format!("{n}%"))?;
            let v = if negative { format!("calc({v} * -1)") } else { v };
            Some((
                vec![
                    ("--tw-scale-x".to_string(), v.clone()),
                    ("--tw-scale-y".to_string(), v.clone()),
                    ("--tw-scale-z".to_string(), v),
                    ("scale".to_string(), "var(--tw-scale-x) var(--tw-scale-y)".to_string()),
                ],
                "scale",
            ))
        }
        "origin" => one("transform-origin", origin(value)?, "origin"),

        // --------------------------------------------------- transitions
        "transition" if value == "discrete" || value == "normal" => one(
            "transition-behavior",
            if value == "discrete" { "allow-discrete".into() } else { "normal".into() },
            "transition-behavior",
        ),
        // The theme's lists first: `--transition-property-colors`.
        "transition" if !value.is_empty() && super::custom::token(&format!("transition-property-{value}")).is_some() => {
            let v = super::custom::var("transition-property", value)?;
            many(
                vec![
                    ("transition-property".into(), v),
                    ("transition-timing-function".into(), ease_default()),
                    ("transition-duration".into(), duration_default()),
                ],
                "transition",
            )
        }
        "transition" => {
            let properties = match value {
                // Tailwind 4's lists. A turn, a zoom or a slide is its own
                // property now (`rotate`, `scale`, `translate`), so a list
                // naming only `transform` would leave them all unanimated.
                "" => {
                    "color, background-color, border-color, outline-color, text-decoration-color, \
                       fill, stroke, --tw-gradient-from, --tw-gradient-via, --tw-gradient-to, \
                       opacity, box-shadow, transform, translate, scale, rotate, \
                       filter, -webkit-backdrop-filter, backdrop-filter, display, content-visibility, overlay, pointer-events"
                }
                "all" => "all",
                "colors" => {
                    "color, background-color, border-color, outline-color, text-decoration-color, \
                       fill, stroke, --tw-gradient-from, --tw-gradient-via, --tw-gradient-to"
                }
                "opacity" => "opacity",
                "shadow" => "box-shadow",
                "transform" => "transform, translate, scale, rotate",
                "none" => {
                    return one("transition-property", "none".into(), "transition");
                }
                // An arbitrary list: `transition-[left,right,width]`. The
                // commas need spaces or the declaration is one long name.
                v => {
                    let inner = arbitrary(v)?;
                    return many(
                        vec![
                            ("transition-property".into(), inner.replace(',', ", ")),
                            ("transition-timing-function".into(), ease_default()),
                            ("transition-duration".into(), duration_default()),
                        ],
                        "transition",
                    );
                }
            };
            many(
                vec![
                    ("transition-property".into(), properties.into()),
                    ("transition-timing-function".into(), ease_default()),
                    ("transition-duration".into(), duration_default()),
                ],
                "transition",
            )
        }
        "duration" => memo("--tw-duration", "transition-duration", ms(value)?, "duration"),
        "delay" => one("transition-delay", ms(value)?, "delay"),
        "ease" => memo(
            "--tw-ease",
            "transition-timing-function",
            super::custom::var("ease", value)
                .or_else(|| theme::ease(value).map(str::to_string))
                .or_else(|| arbitrary(value))?,
            "ease",
        ),
        "animate" => one("animation", super::custom::var("animate", value).or_else(|| animation(value))?, "animate"),

        // ------------------------------------------ enter and exit motion
        //
        // `tailwindcss-animate`, which component kits assume throughout: every Radix
        // open and close is `animate-in fade-in-0 zoom-in-95` or its mirror.
        //
        // Each utility sets one custom property rather than declaring an
        // animation, and the `tw-enter`/`tw-exit` keyframes read all of them.
        // That is what lets `fade-in-0 zoom-in-95 slide-in-from-top-2` be
        // three classes that compose into one animation instead of three
        // animations fighting over one property.
        "fade-in" => enter(
            "--tw-enter-opacity",
            opacity_step(value, 0.0)?,
            "enter-opacity",
        ),
        "fade-out" => enter(
            "--tw-exit-opacity",
            opacity_step(value, 0.0)?,
            "exit-opacity",
        ),
        "zoom-in" => enter("--tw-enter-scale", opacity_step(value, 0.0)?, "enter-scale"),
        "zoom-out" => enter("--tw-exit-scale", opacity_step(value, 0.0)?, "exit-scale"),
        "spin-in" => enter(
            "--tw-enter-rotate",
            format!("{}deg", raw_number(value)?),
            "enter-rotate",
        ),
        "spin-out" => enter(
            "--tw-exit-rotate",
            format!("{}deg", raw_number(value)?),
            "exit-rotate",
        ),

        _ if family.starts_with("slide-in-from-") || family.starts_with("slide-out-to-") => {
            let entering = family.starts_with("slide-in-from-");
            let side = family.rsplit('-').next()?;
            let distance = slide_distance(value)?;
            // Sliding *in from* the top means starting above, and sliding
            // *out to* the top means ending above — the same sign either way,
            // which is why one table serves both.
            let (axis, sign) = match side {
                "top" => ("y", -1.0),
                "bottom" => ("y", 1.0),
                "left" => ("x", -1.0),
                "right" => ("x", 1.0),
                _ => return None,
            };
            let property = if entering {
                format!("--tw-enter-translate-{axis}")
            } else {
                format!("--tw-exit-translate-{axis}")
            };
            let value = if sign < 0.0 {
                negate(&distance)
            } else {
                distance
            };
            let group = leak(property.trim_start_matches("--tw-").to_string());
            enter(&property, value, group)
        }

        // ----------------------------------------------------- behaviour
        // Legacy: `overflow-ellipsis` is `text-ellipsis`.
        "overflow" if value == "ellipsis" => one("text-overflow", "ellipsis".into(), "text-overflow"),
        "overflow" => one("overflow", overflow(value)?, "overflow"),
        "overflow-x" => one("overflow-x", overflow(value)?, "overflow-x"),
        "overflow-y" => one("overflow-y", overflow(value)?, "overflow-y"),
        "cursor" => one(
            "cursor",
            match value {
                "auto" | "default" | "pointer" | "wait" | "text" | "move" | "help" | "not-allowed" | "none"
                | "context-menu" | "progress" | "cell" | "crosshair" | "vertical-text" | "alias" | "copy"
                | "no-drop" | "grab" | "grabbing" | "all-scroll" | "col-resize" | "row-resize" | "n-resize"
                | "e-resize" | "s-resize" | "w-resize" | "ne-resize" | "nw-resize" | "se-resize" | "sw-resize"
                | "ew-resize" | "ns-resize" | "nesw-resize" | "nwse-resize" | "zoom-in" | "zoom-out" => value.to_string(),
                v => super::custom::var("cursor", v).or_else(|| arbitrary(v))?,
            },
            "cursor",
        ),
        // The colour of an input's placeholder, on its `::placeholder`.
        "placeholder" => one("color", color(value)?, "placeholder-color"),
        "select" if matches!(value, "none" | "text" | "all" | "auto") => one("user-select", value.to_string(), "select"),
        "pointer-events" if matches!(value, "none" | "auto") => one("pointer-events", value.to_string(), "pointer-events"),
        "touch" if matches!(value, "auto" | "none" | "manipulation") => one("touch-action", value.to_string(), "touch"),
        // An axis each, composed as Tailwind 4 does: `touch-pan-x touch-pan-y` is both.
        "touch" if matches!(value, "pan-x" | "pan-left" | "pan-right" | "pan-y" | "pan-up" | "pan-down" | "pinch-zoom") => {
            let (var, group) = match value {
                "pan-x" | "pan-left" | "pan-right" => ("--tw-pan-x", "touch-x"),
                "pan-y" | "pan-up" | "pan-down" => ("--tw-pan-y", "touch-y"),
                _ => ("--tw-pinch-zoom", "touch-pz"),
            };
            Some((
                vec![
                    (var.to_string(), value.to_string()),
                    ("touch-action".to_string(), "var(--tw-pan-x,) var(--tw-pan-y,) var(--tw-pinch-zoom,)".to_string()),
                ],
                group,
            ))
        }
        "resize" => one(
            "resize",
            match value {
                "" => "both".to_string(),
                "none" => "none".to_string(),
                "x" => "horizontal".to_string(),
                "y" => "vertical".to_string(),
                _ => return None,
            },
            "resize",
        ),
        "appearance" if matches!(value, "none" | "auto") => one("appearance", value.to_string(), "appearance"),
        // A textarea that grows with what is typed into it, which every
        // application used to hand-write with a scroll-height measurement
        // and a resize listener.
        "field-sizing" if matches!(value, "content" | "fixed") => one("field-sizing", value.to_string(), "field-sizing"),
        "visible" if value.is_empty() => one("visibility", "visible".into(), "visibility"),
        "invisible" if value.is_empty() => one("visibility", "hidden".into(), "visibility"),
        "collapse" if value.is_empty() => one("visibility", "collapse".into(), "visibility"),
        "isolate" if value.is_empty() => one("isolation", "isolate".into(), "isolation"),
        "object" => match value {
            "contain" | "cover" | "fill" | "none" | "scale-down" => {
                one("object-fit", value.into(), "object-fit")
            }
            "center" | "top" | "bottom" | "left" | "right" | "top-left" | "top-right" | "bottom-left" | "bottom-right"
            | "left-top" | "right-top" | "left-bottom" | "right-bottom" => one("object-position", value.replace('-', " "), "object-position"),
            v => one("object-position", arbitrary(v)?, "object-position"),
        },
        "border-collapse" if value.is_empty() => {
            one("border-collapse", "collapse".into(), "border-collapse")
        }
        "border-separate" if value.is_empty() => {
            one("border-collapse", "separate".into(), "border-collapse")
        }

        // Not a utility so much as a fact about assistive technology: text
        // that is read but not shown.
        "sr-only" if value.is_empty() => many(
            vec![
                ("position".into(), "absolute".into()),
                ("width".into(), "1px".into()),
                ("height".into(), "1px".into()),
                ("padding".into(), "0".into()),
                ("margin".into(), "-1px".into()),
                ("overflow".into(), "hidden".into()),
                ("clip-path".into(), "inset(50%)".into()),
                ("white-space".into(), "nowrap".into()),
                ("border-width".into(), "0".into()),
            ],
            "sr",
        ),
        "not-sr-only" if value.is_empty() => many(
            vec![
                ("position".into(), "static".into()),
                ("width".into(), "auto".into()),
                ("height".into(), "auto".into()),
                ("padding".into(), "0".into()),
                ("margin".into(), "0".into()),
                ("overflow".into(), "visible".into()),
                ("clip-path".into(), "none".into()),
                ("white-space".into(), "normal".into()),
            ],
            "sr",
        ),

        _ => super::more::resolve(family, value, negative),
    }
}

/// Marks a declaration as holding only where `condition` holds (`@supports …`), written after the plain ones as their
/// enhancement.
pub fn enhanced(condition: &str, property: &str) -> String {
    format!("{condition}\u{1}{property}")
}

/// Splits declarations into the plain ones and the enhanced ones, by their condition.
pub fn enhancements(decls: Vec<Decl>) -> (Vec<Decl>, Vec<(String, Vec<Decl>)>) {
    let mut plain = Vec::new();
    let mut by: Vec<(String, Vec<Decl>)> = Vec::new();
    for (p, v) in decls {
        match p.split_once('\u{1}') {
            Some((condition, p)) => match by.iter_mut().find(|(c, _)| c == condition) {
                Some((_, ds)) => ds.push((p.to_string(), v)),
                None => by.push((condition.to_string(), vec![(p.to_string(), v)])),
            },
            None => plain.push((p, v)),
        }
    }
    (plain, by)
}

/// Returns the colour space a gradient is drawn in: `/oklch`, `/longer`, `/[in_hsl_longer_hue]`.
pub fn interpolation(modifier: Option<&str>) -> Option<String> {
    let Some(m) = modifier else {
        return Some("in oklab".into());
    };
    if let Some(inner) = arbitrary(m) {
        return Some(inner);
    }
    match m {
        "longer" | "shorter" | "increasing" | "decreasing" => Some(format!("in oklch {m} hue")),
        "srgb" | "srgb-linear" | "display-p3" | "a98-rgb" | "prophoto-rgb" | "rec2020" | "lab"
        | "oklab" | "xyz" | "xyz-d50" | "xyz-d65" | "hsl" | "hwb" | "lch" | "oklch" => {
            Some(format!("in {m}"))
        }
        _ => None,
    }
}

/// Returns a linear gradient's direction, drawn in its colour space where the browser can.
pub fn linear_gradient(
    position: String,
    modifier: Option<&str>,
    group: Group,
) -> Option<(Vec<Decl>, Group)> {
    let space = interpolation(modifier)?;
    Some((
        vec![
            ("--tw-gradient-position".into(), position.clone()),
            (
                enhanced(
                    "@supports (background-image: linear-gradient(in lab, red, red))",
                    "--tw-gradient-position",
                ),
                format!("{position} {space}"),
            ),
            (
                "background-image".into(),
                "linear-gradient(var(--tw-gradient-stops))".into(),
            ),
        ],
        group,
    ))
}

/// The stops `from-*` and `to-*` make, with or without a `via-*`.
const STOPS: &str = "var(--tw-gradient-via-stops, var(--tw-gradient-position), var(--tw-gradient-from) var(--tw-gradient-from-position), var(--tw-gradient-to) var(--tw-gradient-to-position))";

/// Returns a bare `border`'s or `ring`'s width: the theme's `--default-border-width`, else 1px.
fn default_width(kind: &str) -> String {
    super::custom::token(&format!("default-{kind}-width")).unwrap_or_else(|| "1px".into())
}

/// The five shadows an element can have, as one.
pub const BOX_SHADOW: &str = "var(--tw-inset-shadow), var(--tw-inset-ring-shadow), var(--tw-ring-offset-shadow), var(--tw-ring-shadow), var(--tw-shadow)";

/// Returns whether `value` is a width rather than a colour: `ring`, `ring-2`, `ring-[3px]`.
pub fn is_width(value: &str) -> bool {
    value.is_empty()
        || theme::integer(value).is_some()
        || (arbitrary(value).is_some() && !theme::arbitrary_is_color(value) && !value.contains('/'))
}

/// Rewrites a shadow so a `*-color` class can replace its colours and a `/25` can fade them: each layer's colour
/// becomes `var(--tw-{kind}-color, colour)`.
pub fn coloured_shadow(shadow: &str, kind: &str, alpha: Option<&str>) -> Option<String> {
    let alpha = match alpha {
        Some(a) => Some(
            theme::arbitrary(a).or_else(|| theme::number(a).map(|n| format!("{}%", trim(n))))?,
        ),
        None => None,
    };
    let layers: Vec<String> = theme::split_top(shadow, ',')
        .iter()
        .map(|layer| {
            let tokens = theme::split_top(layer.trim(), ' ');
            // A layer that is only a variable is a whole shadow.
            if tokens.len() == 1 && tokens[0].starts_with("var(") {
                return tokens[0].clone();
            }
            let last = tokens.last().map(String::as_str).unwrap_or("");
            let is_colour = [
                "#",
                "rgb",
                "hsl",
                "oklch",
                "oklab",
                "lab(",
                "lch(",
                "color-mix(",
                "var(",
                "currentcolor",
                "transparent",
            ]
            .iter()
            .any(|p| last.to_ascii_lowercase().starts_with(p))
                || (last.chars().all(|c| c.is_ascii_alphabetic())
                    && last.len() > 2
                    && last != "inset");
            let (body, colour) = if is_colour {
                (tokens[..tokens.len() - 1].join(" "), last.to_string())
            } else {
                (tokens.join(" "), "currentcolor".to_string())
            };
            let colour = match &alpha {
                Some(a) => with_alpha(&colour, a),
                None => colour,
            };
            format!("{body} var(--tw-{kind}-color, {colour})")
        })
        .collect();
    Some(layers.join(", "))
}

/// Returns a colour at an opacity, its own alpha replaced, as Tailwind 4 writes it: `rgb(0 0 0 / 0.1)` at 25% is
/// `oklab(from rgb(0 0 0 / 0.1) l a b / 25%)`.
pub(crate) fn with_alpha(colour: &str, alpha: &str) -> String {
    // `currentcolor` mixed instead: relative colours from it are not dependable.
    if colour.eq_ignore_ascii_case("currentcolor") {
        return format!("color-mix(in oklab, currentcolor {alpha}, transparent)");
    }
    format!("oklab(from {colour} l a b / {alpha})")
}

/// Resolves `shadow-md` or `inset-shadow-sm/25`: the shadow in its custom property, and the five that are drawn.
fn box_shadow(
    var: &str,
    shadow: &str,
    kind: &str,
    alpha: Option<&str>,
    group: Group,
) -> Option<(Vec<Decl>, Group)> {
    let mut decls = Vec::new();
    if let Some(a) = alpha {
        decls.push((
            format!("--tw-{kind}-alpha"),
            theme::number(a)
                .map(|n| format!("{}%", trim(n)))
                .or_else(|| arbitrary(a))?,
        ));
    }
    let value = if shadow == "0 0 #0000" || shadow == "none" {
        "0 0 #0000".to_string()
    } else {
        coloured_shadow(shadow, kind, alpha)?
    };
    decls.push((var.to_string(), value));
    decls.push(("box-shadow".into(), BOX_SHADOW.into()));
    Some((decls, group))
}

/// Resolves `shadow-red-500/50`: the colour, faded by the shadow's own `/alpha` where the browser can mix.
pub fn shadow_color(kind: &str, value: &str, group: Group) -> Option<(Vec<Decl>, Group)> {
    // `shadow-initial`: the size's own colour again.
    if value == "initial" {
        return Some((
            vec![(format!("--tw-{kind}-color"), "initial".into())],
            group,
        ));
    }
    let c = color(value)?;
    if c == "inherit" {
        return Some((vec![(format!("--tw-{kind}-color"), c)], group));
    }
    Some((
        vec![
            (format!("--tw-{kind}-color"), c.clone()),
            (
                enhanced(
                    "@supports (color: color-mix(in lab, red, red))",
                    &format!("--tw-{kind}-color"),
                ),
                format!("color-mix(in oklab, {c} var(--tw-{kind}-alpha), transparent)"),
            ),
        ],
        group,
    ))
}

/// Adds a font size's own tracking and weight from the theme (`--text-sm--letter-spacing`, `--text-sm--font-weight`),
/// each giving way to a `tracking-*` or `font-*` beside it.
fn size_extras(value: &str, decls: &mut Vec<Decl>) {
    for (key, property, memo) in [
        ("letter-spacing", "letter-spacing", "--tw-tracking"),
        ("font-weight", "font-weight", "--tw-font-weight"),
    ] {
        if super::custom::token(&format!("text-{value}--{key}")).is_some() {
            decls.push((
                property.into(),
                format!("var({memo}, var(--text-{value}--{key}))"),
            ));
        }
    }
}

/// Returns the timing `transition-*` uses unless an `ease-*` or `duration-*` says otherwise.
fn ease_default() -> String {
    let d = super::custom::theme_value("default-transition-timing-function")
        .unwrap_or_else(|| "ease".into());
    format!("var(--tw-ease, {d})")
}
fn duration_default() -> String {
    let d =
        super::custom::theme_value("default-transition-duration").unwrap_or_else(|| "0s".into());
    format!("var(--tw-duration, {d})")
}

/// Sets a value and keeps it in a custom property too, for the utilities that defer to it: `leading-6` wins over
/// `text-sm`'s own leading, in either order.
fn memo(var: &str, property: &str, value: String, group: Group) -> Option<(Vec<Decl>, Group)> {
    Some((
        vec![
            (var.to_string(), value.clone()),
            (property.to_string(), value),
        ],
        group,
    ))
}

/// The theme namespaces a family reads, first to last, and the properties it sets.
const THEMED: &[(&str, &[&str], &[&str])] = &[
    ("inset", &["inset"], &["inset"]),
    ("inset-x", &["inset"], &["inset-inline"]),
    ("inset-y", &["inset"], &["inset-block"]),
    ("inset-s", &["inset"], &["inset-inline-start"]),
    ("inset-e", &["inset"], &["inset-inline-end"]),
    ("inset-bs", &["inset"], &["inset-block-start"]),
    ("inset-be", &["inset"], &["inset-block-end"]),
    ("start", &["inset"], &["inset-inline-start"]),
    ("end", &["inset"], &["inset-inline-end"]),
    ("top", &["inset"], &["top"]),
    ("right", &["inset"], &["right"]),
    ("bottom", &["inset"], &["bottom"]),
    ("left", &["inset"], &["left"]),
    ("z", &["z-index"], &["z-index"]),
    ("order", &["order"], &["order"]),
    ("col", &["grid-column"], &["grid-column"]),
    ("col-start", &["grid-column-start"], &["grid-column-start"]),
    ("col-end", &["grid-column-end"], &["grid-column-end"]),
    ("row", &["grid-row"], &["grid-row"]),
    ("row-start", &["grid-row-start"], &["grid-row-start"]),
    ("row-end", &["grid-row-end"], &["grid-row-end"]),
    ("columns", &["columns"], &["columns"]),
    ("auto-cols", &["grid-auto-columns"], &["grid-auto-columns"]),
    ("auto-rows", &["grid-auto-rows"], &["grid-auto-rows"]),
    (
        "grid-cols",
        &["grid-template-columns"],
        &["grid-template-columns"],
    ),
    (
        "grid-rows",
        &["grid-template-rows"],
        &["grid-template-rows"],
    ),
    ("perspective", &["perspective"], &["perspective"]),
    ("content", &["content"], &["--tw-content", "content"]),
    ("origin", &["transform-origin"], &["transform-origin"]),
    (
        "perspective-origin",
        &["perspective-origin"],
        &["perspective-origin"],
    ),
    ("list", &["list-style-type"], &["list-style-type"]),
    ("list-image", &["list-style-image"], &["list-style-image"]),
    ("aspect", &["aspect"], &["aspect-ratio"]),
    ("object", &["object-position"], &["object-position"]),
    ("w", &["width"], &["width"]),
    ("h", &["height"], &["height"]),
];

/// Returns whether a theme key belongs to another, longer namespace: `--inset-shadow-sm` is inset-shadow's, not
/// inset's; `--grid-column-end-2` is col-end's.
fn deeper_namespace(name: &str, own: &[&str]) -> bool {
    const IGNORED: &[(&str, &[&str])] = &[
        ("inset", &["inset-shadow", "inset-ring"]),
        ("grid-column", &["grid-column-start", "grid-column-end"]),
        ("grid-row", &["grid-row-start", "grid-row-end"]),
        ("text", &["text-shadow"]),
        ("font", &["font-weight"]),
    ];
    IGNORED
        .iter()
        .filter(|(ns, _)| own.contains(ns))
        .flat_map(|(_, deeper)| deeper.iter())
        .any(|n| name == *n || name.starts_with(&format!("{n}-")))
}

/// Returns the theme-named utilities a class also is under a shorter family: `perspective-origin-top` with
/// `--perspective-origin-top` sets the perspective too.
pub fn also_themed(utility: &str, family: &str, negative: bool) -> Vec<(Vec<Decl>, Group)> {
    THEMED
        .iter()
        .filter(|(f, _, _)| f.len() < family.len() && utility.starts_with(&format!("{f}-")))
        .filter(|(f, ns, _)| {
            !ns.iter()
                .any(|n| deeper_namespace(&format!("{n}-{}", &utility[f.len() + 1..]), ns))
        })
        .filter_map(|(f, _, _)| themed(f, &utility[f.len() + 1..], negative))
        .collect()
}

/// Resolves a utility from the theme first, as Tailwind 4 does: `z-auto` when the theme has `--z-index-auto`.
fn themed(family: &str, value: &str, negative: bool) -> Option<(Vec<Decl>, Group)> {
    if value.is_empty()
        || !value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '.')
    {
        return None;
    }
    let (_, namespaces, properties) = THEMED.iter().find(|(f, _, _)| *f == family)?;
    // `--inset-shadow-sm` is the inset-shadow namespace's, not `inset-shadow-sm`'s.
    let deeper = |name: &str| deeper_namespace(name, namespaces);
    let v = namespaces
        .iter()
        .filter(|ns| !deeper(&format!("{ns}-{value}")))
        .find_map(|ns| super::custom::var(ns, value))?;
    let v = if negative {
        format!("calc({v} * -1)")
    } else {
        v
    };
    if family == "content" {
        return Some((
            vec![
                ("--tw-content".into(), v),
                ("content".into(), "var(--tw-content)".into()),
            ],
            "content",
        ));
    }
    Some((
        properties
            .iter()
            .map(|p| (p.to_string(), v.clone()))
            .collect(),
        family_static(family),
    ))
}

/// The families that take a leading `-`, as in Tailwind; `-p-4` is nothing.
const NEGATABLE: &[&str] = &[
    "inset",
    "inset-x",
    "inset-y",
    "inset-s",
    "inset-e",
    "inset-bs",
    "inset-be",
    "mbs",
    "mbe",
    "scroll-ml",
    "scroll-mr",
    "scroll-ms",
    "scroll-me",
    "scroll-mbs",
    "scroll-mbe",
    "top",
    "right",
    "bottom",
    "left",
    "start",
    "end",
    "z",
    "order",
    "col",
    "col-start",
    "col-end",
    "row",
    "row-start",
    "row-end",
    "m",
    "mx",
    "my",
    "mt",
    "mr",
    "mb",
    "ml",
    "ms",
    "me",
    "space-x",
    "space-y",
    "translate",
    "translate-x",
    "translate-y",
    "translate-z",
    "rotate",
    "rotate-x",
    "rotate-y",
    "rotate-z",
    "skew",
    "skew-x",
    "skew-y",
    "scale",
    "scale-x",
    "scale-y",
    "scale-z",
    "scroll-m",
    "scroll-mx",
    "scroll-my",
    "scroll-mt",
    "scroll-mb",
    "bg-linear",
    "bg-conic",
    "mask-linear",
    "mask-conic",
    "indent",
    "hue-rotate",
    "backdrop-hue-rotate",
    "tracking",
    "outline-offset",
    "underline-offset",
];

/// The families that take a modifier: an opacity, a line height, an interpolation.
const MODIFIED: &[&str] = &[
    "bg",
    "text",
    "border",
    "border-x",
    "border-y",
    "border-t",
    "border-r",
    "border-b",
    "border-l",
    "border-s",
    "border-e",
    "divide",
    "ring",
    "ring-offset",
    "inset-ring",
    "outline",
    "decoration",
    "fill",
    "stroke",
    "caret",
    "accent",
    "from",
    "via",
    "to",
    "shadow",
    "inset-shadow",
    "text-shadow",
    "drop-shadow",
    "bg-linear",
    "bg-linear-to",
    "bg-gradient-to",
    "bg-conic",
    "bg-radial",
    "@container",
    "placeholder",
    "scrollbar-thumb",
    "scrollbar-track",
];

/// The families this table knows, longest-match-first at the call site.
pub const FAMILIES: &[&str] = &[
    "block",
    "inline-block",
    "inline-flex",
    "inline-grid",
    "inline-table",
    "inline",
    "flex-row",
    "flex-row-reverse",
    "flex-col-reverse",
    "flex-col",
    "flex-wrap",
    "flex-nowrap",
    "flex",
    "grid-cols",
    "grid-rows",
    "grid",
    "table-cell",
    "table-row-group",
    "table-row",
    "table-caption",
    "table-column-group",
    "table-column",
    "table-footer-group",
    "table-header-group",
    "placeholder",
    "table",
    "flow-root",
    "contents",
    "list-item",
    "container",
    "hidden",
    "static",
    "fixed",
    "absolute",
    "relative",
    "sticky",
    "inset-x",
    "inset-y",
    "inset-s",
    "inset-e",
    "inset-bs",
    "inset-be",
    "min-inline",
    "max-inline",
    "min-block",
    "max-block",
    "mbs",
    "mbe",
    "pbs",
    "pbe",
    "contain",
    "scroll-ml",
    "scroll-mr",
    "scroll-ms",
    "scroll-me",
    "scroll-mbs",
    "scroll-mbe",
    "scroll-pt",
    "scroll-pr",
    "scroll-pb",
    "scroll-pl",
    "scroll-ps",
    "scroll-pe",
    "scroll-pbs",
    "scroll-pbe",
    "inset",
    "top",
    "right",
    "bottom",
    "left",
    "start",
    "end",
    "box",
    "z",
    "min-w",
    "min-h",
    "max-w",
    "max-h",
    "w",
    "h",
    "size",
    "aspect",
    "px",
    "py",
    "pt",
    "pr",
    "pb",
    "pl",
    "ps",
    "pe",
    "p",
    "mx",
    "my",
    "mt",
    "mr",
    "mb",
    "ml",
    "ms",
    "me",
    "m",
    "space-x",
    "space-y",
    "divide-x",
    "divide-y",
    "divide",
    "border-spacing-x",
    "border-spacing-y",
    "border-spacing",
    "snap",
    "grow",
    "shrink",
    "basis",
    "order",
    "columns",
    "tab",
    "items",
    "justify-items",
    "justify-self",
    "justify",
    "self",
    "place-content",
    "place-items",
    "place-self",
    "content",
    "gap-x",
    "gap-y",
    "gap",
    "col-span",
    "row-span",
    "col-start",
    "col-end",
    "row-start",
    "row-end",
    "scroll-mx",
    "scroll-my",
    "scroll-mt",
    "scroll-mb",
    "scroll-m",
    "scroll-px",
    "scroll-py",
    "scroll-p",
    "text",
    "font-features",
    "font",
    "leading",
    "tracking",
    "whitespace",
    "break-words",
    "break-all",
    "truncate",
    "underline-offset",
    "underline",
    "line-through",
    "no-underline",
    "uppercase",
    "lowercase",
    "capitalize",
    "normal-case",
    "tabular-nums",
    "antialiased",
    "align",
    "list",
    "bg",
    "fill",
    "stroke",
    "caret",
    "accent",
    "decoration",
    "border-collapse",
    "border-separate",
    "border-x",
    "border-y",
    "border-t",
    "border-r",
    "border-b",
    "border-l",
    "border-s",
    "border-e",
    "border",
    "rounded-t",
    "rounded-b",
    "rounded-l",
    "rounded-r",
    "rounded",
    "shadow",
    "opacity",
    "mix-blend",
    "ring-offset",
    "ring",
    "outline-offset",
    "outline",
    "translate-x",
    "translate-y",
    "translate",
    "rotate",
    "scale",
    "origin",
    "transition",
    "duration",
    "delay",
    "ease",
    "animate",
    "overflow-x",
    "overflow-y",
    "overflow",
    "cursor",
    "select",
    "pointer-events",
    "touch",
    "resize",
    "appearance",
    "field-sizing",
    "visible",
    "invisible",
    "collapse",
    "isolate",
    "object",
    "sr-only",
    "not-sr-only",
    "rounded-tl",
    "rounded-tr",
    "rounded-bl",
    "rounded-br",
    "line-clamp",
    "caption",
    "fade-in",
    "fade-out",
    "zoom-in",
    "zoom-out",
    "spin-in",
    "spin-out",
    "slide-in-from-top",
    "slide-in-from-bottom",
    "slide-in-from-left",
    "slide-in-from-right",
    "slide-out-to-top",
    "slide-out-to-bottom",
    "slide-out-to-left",
    "slide-out-to-right",
    "@container",
    "bg-gradient-to",
    "bg-linear-to",
    "from",
    "via",
    "to",
    "brightness",
    "contrast",
    "saturate",
    "grayscale",
    "invert",
    "backdrop-blur",
    "blur",
];

// ------------------------------------------------------------- helpers

fn family_static(name: &str) -> &'static str {
    FAMILIES.iter().find(|f| **f == name).copied().unwrap_or("")
}

/// Both axes of the `translate` property, so `translate-x` and `translate-y`
/// on one element add up rather than the later replacing the earlier.
const TRANSLATE: &str = "var(--tw-translate-x, 0) var(--tw-translate-y, 0)";

fn translate(property: &str, value: String, group: Group) -> Option<(Vec<Decl>, Group)> {
    Some((
        vec![
            (property.to_string(), value),
            ("translate".to_string(), TRANSLATE.to_string()),
        ],
        group,
    ))
}

fn spacing_or_arbitrary(value: &str) -> Option<String> {
    arbitrary(value).or_else(|| spacing(value))
}

/// Resolves a width or height: the spacing scale, plus the content keywords.
fn size_value(value: &str) -> Option<String> {
    if let Some(inner) = arbitrary(value) {
        return Some(inner);
    }
    if value == "auto" {
        return Some("auto".into());
    }
    spacing(value)
}

/// Resolves a width: the viewport's width units, the container scale, then a size.
fn width(value: &str) -> Option<String> {
    match value {
        "screen" => Some("100vw".into()),
        "svw" | "dvw" | "lvw" => Some(format!("100{value}")),
        _ => super::custom::var("width", value)
            .or_else(|| super::custom::var("spacing", value))
            .or_else(|| super::more::container(value))
            .or_else(|| size_value(value)),
    }
}

/// Resolves a height: the viewport's height units and a line's, then a size.
fn height(value: &str) -> Option<String> {
    match value {
        "screen" => Some("100vh".into()),
        "svh" | "dvh" | "lvh" => Some(format!("100{value}")),
        "lh" => Some("1lh".into()),
        _ => size_value(value),
    }
}

/// Returns whether `value` is a percentage (`10%`), as a gradient stop's position.
fn is_percent(value: &str) -> bool {
    value
        .strip_suffix('%')
        .is_some_and(|n| super::theme::integer(n).is_some())
        || (arbitrary(value).is_some()
            && matches!(theme::hint(value), Some("length" | "percentage")))
        || (theme::hint(value).is_none()
            && arbitrary(value).is_some_and(|v| {
                v.ends_with('%') || v.ends_with("px") || v.ends_with("rem") || v.ends_with("em")
            }))
}

fn max_size(value: &str) -> Option<String> {
    if let Some(inner) = arbitrary(value) {
        return Some(inner);
    }
    // A spacing step first, then the app's own widths (`--container-text`), as in Tailwind 4.
    if let Some(v) =
        super::custom::var("spacing", value).or_else(|| super::custom::var("container", value))
    {
        return Some(v);
    }
    Some(
        match value {
            "none" => "none",
            "xs" => "20rem",
            "sm" => "24rem",
            "md" => "28rem",
            "lg" => "32rem",
            "xl" => "36rem",
            "2xl" => "42rem",
            "3xl" => "48rem",
            "4xl" => "56rem",
            "5xl" => "64rem",
            "6xl" => "72rem",
            "7xl" => "80rem",
            "prose" => "65ch",
            "screen" => "100vh",
            _ => return size_value(value),
        }
        .to_string(),
    )
}

fn aspect(value: &str) -> Option<String> {
    Some(
        match value {
            "square" => "1 / 1",
            "video" => "16 / 9",
            "auto" => "auto",
            _ => {
                return arbitrary(value).or_else(|| {
                    let (w, h) = value.split_once('/')?;
                    let (a, b) = (theme::number(w)?, theme::number(h)?);
                    (a > 0.0 && b > 0.0 && (a * 4.0).fract() == 0.0 && (b * 4.0).fract() == 0.0)
                        .then(|| format!("{w} / {h}"))
                });
            }
        }
        .to_string(),
    )
}

fn flex_value(value: &str) -> Option<String> {
    Some(
        match value {
            "auto" => "auto",
            "initial" => "0 auto",
            "none" => "none",
            _ => {
                return arbitrary(value)
                    .or_else(|| theme::integer(value).map(trim))
                    .or_else(|| value.contains('/').then(|| spacing(value)).flatten());
            }
        }
        .to_string(),
    )
}

/// Resolves a grid's alignment words: `start` and `end` as they are, not flexbox's.
fn grid_align(value: &str) -> Option<String> {
    Some(align(value)?.replace("flex-", ""))
}

fn align(value: &str) -> Option<String> {
    // `center-safe`, `end-safe`: aligned so, unless the content is bigger
    // than the box, when it starts at the start rather than spilling off
    // both ends where it cannot be scrolled to.
    if let Some(v) = value.strip_suffix("-safe") {
        return Some(format!("safe {}", align(v)?));
    }
    Some(
        match value {
            "start" => "flex-start",
            "end" => "flex-end",
            "center" => "center",
            "between" => "space-between",
            "around" => "space-around",
            "evenly" => "space-evenly",
            "stretch" => "stretch",
            "baseline" => "baseline",
            "baseline-last" => "last baseline",
            "normal" => "normal",
            "auto" => "auto",
            _ => return None,
        }
        .to_string(),
    )
}

fn track(value: &str) -> Option<String> {
    if let Some(inner) = arbitrary(value) {
        return Some(inner);
    }
    if value == "none" {
        return Some("none".into());
    }
    let n = theme::integer(value).filter(|n| *n > 0.0)?;
    Some(format!("repeat({n}, minmax(0, 1fr))"))
}

/// Resolves `text-`, three families under one prefix: a size, a colour, or an alignment. Which one it is can only be
/// told by trying.
fn text(value: &str) -> Option<(Vec<Decl>, Group)> {
    if matches!(value, "ellipsis" | "clip") {
        return Some((
            vec![("text-overflow".to_string(), value.to_string())],
            "text-overflow",
        ));
    }
    // `text-[clamp(…)]/[1.4]`: an arbitrary size and its leading. Split after the
    // size's own closing bracket: a `/` inside it (`calc(a/b)`) is part of it, and
    // taken whole, `]/[` landed in the CSS, where a `[` opens a block that never
    // closes and every rule after it was lost.
    if value.starts_with('[')
        && let Some(end) = value.find("]/")
    {
        let (size, leading) = (&value[..=end], &value[end + 2..]);
        if let Some(inner) = arbitrary(size)
            && !theme::arbitrary_is_color(size)
        {
            return Some((
                vec![
                    ("font-size".to_string(), inner),
                    ("line-height".to_string(), theme::leading(leading)?),
                ],
                "font-size",
            ));
        }
    }
    // `text-sm/6`, `text-lg/[1.5]`: the size and the leading at once.
    if let Some((size, leading)) = value.split_once('/')
        && let Some((font_size, _)) = theme::font_size(size)
    {
        return Some((
            vec![
                ("font-size".to_string(), font_size.to_string()),
                ("line-height".to_string(), theme::leading(leading)?),
            ],
            "font-size",
        ));
    }
    // How lines break: `text-balance` evens a heading's lines out.
    if matches!(value, "balance" | "pretty" | "wrap" | "nowrap") {
        return Some((
            vec![("text-wrap".to_string(), value.to_string())],
            "text-wrap",
        ));
    }
    if matches!(
        value,
        "left" | "center" | "right" | "justify" | "start" | "end"
    ) {
        return Some((
            vec![("text-align".to_string(), value.to_string())],
            "text-align",
        ));
    }
    if let Some((size, line)) = theme::font_size(value) {
        return Some((
            vec![
                ("font-size".to_string(), size.to_string()),
                (
                    "line-height".to_string(),
                    format!("var(--tw-leading, {line})"),
                ),
            ],
            "font-size",
        ));
    }
    // An arbitrary value here is ambiguous — `text-[0.8rem]` is a size,
    // `text-[#fff]` is a colour — so it is decided by its hint, else by what
    // it looks like (a bare `var(…)` is a colour, as in Tailwind 4).
    if let Some(inner) = arbitrary(value) {
        let looks_like_colour = theme::arbitrary_is_color(value);
        let group = if looks_like_colour {
            "text-color"
        } else {
            "font-size"
        };
        let property = if looks_like_colour {
            "color"
        } else {
            "font-size"
        };
        return Some((vec![(property.to_string(), inner)], group));
    }
    Some((vec![("color".to_string(), color(value)?)], "text-color"))
}

/// Resolves `border-`, which is a width, a colour, or a style.
fn divide(family: &str, value: &str) -> Option<(Vec<Decl>, Group)> {
    if family == "divide" {
        if matches!(value, "solid" | "dashed" | "dotted" | "double" | "none") {
            return Some((
                vec![
                    ("--tw-border-style".to_string(), value.to_string()),
                    ("border-style".to_string(), value.to_string()),
                ],
                "divide-style",
            ));
        }
        return Some((
            vec![("border-color".to_string(), color(value)?)],
            "divide-color",
        ));
    }
    let axis = &family[family.len() - 1..];
    let reverse = format!("--tw-divide-{axis}-reverse");
    if value == "reverse" {
        return Some((
            vec![(reverse, "1".into())],
            leak(format!("{family}-reverse")),
        ));
    }
    let width = if value.is_empty() {
        default_width("border")
    } else {
        px_or_arbitrary(value)?
    };
    // The line is on the side `-reverse` says, between children only.
    let (styles, before, after): (&[&str], _, _) = if axis == "y" {
        (
            &["border-top-style", "border-bottom-style"],
            "border-top-width",
            "border-bottom-width",
        )
    } else {
        (
            &["border-inline-style"],
            "border-inline-start-width",
            "border-inline-end-width",
        )
    };
    let mut decls = vec![(reverse.clone(), "0".to_string())];
    decls.extend(
        styles
            .iter()
            .map(|s| (s.to_string(), "var(--tw-border-style)".to_string())),
    );
    decls.push((
        before.to_string(),
        format!("calc({width} * var({reverse}))"),
    ));
    decls.push((
        after.to_string(),
        format!("calc({width} * calc(1 - var({reverse})))"),
    ));
    Some((decls, family_static(family)))
}

fn border(value: &str, side: &str) -> Option<(Vec<Decl>, Group)> {
    let properties: Vec<&str> = match side {
        "" => vec!["border"],
        "-x" => vec!["border-inline"],
        "-y" => vec!["border-block"],
        "-t" => vec!["border-top"],
        "-r" => vec!["border-right"],
        "-b" => vec!["border-bottom"],
        "-l" => vec!["border-left"],
        "-s" => vec!["border-inline-start"],
        "-e" => vec!["border-inline-end"],
        _ => return None,
    };

    if matches!(
        value,
        "solid" | "dashed" | "dotted" | "double" | "none" | "hidden"
    ) {
        return Some((
            vec![
                ("--tw-border-style".to_string(), value.to_string()),
                ("border-style".to_string(), value.to_string()),
            ],
            "border-style",
        ));
    }

    // A bare `border` or a number is a width; anything else is a colour.
    let is_width = value.is_empty()
        || value.chars().next().is_some_and(|c| c.is_ascii_digit())
        || (value.starts_with('[') && !theme::arbitrary_is_color(value));

    if is_width {
        let width = if value.is_empty() {
            default_width("border")
        } else {
            px_or_arbitrary(value)?
        };
        // Solid unless a `border-dashed` says otherwise, whichever comes first.
        let decls = properties
            .iter()
            .flat_map(|p| {
                [
                    (format!("{p}-style"), "var(--tw-border-style)".to_string()),
                    (format!("{p}-width"), width.clone()),
                ]
            })
            .collect();
        return Some((decls, leak(format!("border{side}-w"))));
    }

    let colour = color(value)?;
    let decls = properties
        .iter()
        .map(|p| (format!("{p}-color"), colour.clone()))
        .collect();
    Some((decls, leak(format!("border{side}-color"))))
}

fn corners(value: &str, corners: &[&str], group: Group) -> Option<(Vec<Decl>, Group)> {
    let radius = theme::radius(value)?;
    Some((
        corners
            .iter()
            .map(|c| (format!("border-{c}-radius"), radius.clone()))
            .collect(),
        group,
    ))
}

/// Leaks a group name built at run time, to keep it for the life of the process. Group names are `'static` because they
/// are handed to the client as a table; the few built from a side are leaked once rather than threading a lifetime
/// through every return.
pub fn leak_group(name: String) -> &'static str {
    leak(name)
}

fn leak(name: String) -> &'static str {
    use std::collections::HashSet;
    use std::sync::{LazyLock, Mutex};
    static SEEN: LazyLock<Mutex<HashSet<&'static str>>> =
        LazyLock::new(|| Mutex::new(HashSet::new()));
    let mut seen = SEEN.lock().expect("group names");
    if let Some(existing) = seen.get(name.as_str()) {
        return existing;
    }
    let leaked: &'static str = Box::leak(name.into_boxed_str());
    seen.insert(leaked);
    leaked
}

/// Resolves one enter or exit property, plus the fill mode that makes it hold.
///
/// `animation-fill-mode: both` matters more than it looks: without it, an
/// element animating out snaps back to its resting position for one frame
/// before it is removed, which reads as a flicker.
fn enter(property: &str, value: String, group: Group) -> Option<(Vec<Decl>, Group)> {
    Some((
        vec![
            (property.to_string(), value),
            ("animation-fill-mode".to_string(), "both".to_string()),
        ],
        group,
    ))
}

/// Returns an animation's opacity step: `fade-in-0` is 0, `zoom-in-95` is 0.95, and a bare `fade-in` is `default`.
fn opacity_step(value: &str, default: f64) -> Option<String> {
    if value.is_empty() {
        return Some(trim(default));
    }
    if let Some(inner) = arbitrary(value) {
        return Some(inner);
    }
    let n = super::theme::number(value)?;
    Some(trim(n / 100.0))
}

/// Returns how far a slide travels: a spacing step, `full`, a fraction, or an arbitrary value.
fn slide_distance(value: &str) -> Option<String> {
    if value.is_empty() || value == "full" {
        return Some("100%".into());
    }
    size_value(value)
}

fn negate(value: &str) -> String {
    if let Some(rest) = value.strip_prefix('-') {
        return rest.to_string();
    }
    if value == "0" || value == "0px" {
        return value.to_string();
    }
    format!("-{value}")
}

/// Resolves one filter function, plus the `filter` that reads them all.
///
/// Composed through custom properties like the transforms, and for the same
/// reason: `brightness-50 grayscale` has to be both, and two `filter`
/// declarations would leave only the later one.
fn filter(name: &str, value: String, group: Group) -> Option<(Vec<Decl>, Group)> {
    Some((
        vec![
            (format!("--tw-{name}"), format!("{name}({value})")),
            ("filter".to_string(), super::more::FILTER.to_string()),
        ],
        group,
    ))
}

fn percentage(value: &str) -> Option<String> {
    if let Some(inner) = arbitrary(value) {
        return Some(inner);
    }
    let n = super::theme::integer(value)?;
    Some(format!("{}%", trim(n)))
}

fn raw_number(value: &str) -> Option<String> {
    if let Some(inner) = arbitrary(value) {
        return Some(inner);
    }
    if value == "auto" {
        return Some("auto".into());
    }
    super::theme::integer(value).map(trim)
}

fn px_or_arbitrary(value: &str) -> Option<String> {
    if let Some(inner) = arbitrary(value) {
        // A width written as a bare number is in pixels.
        return Some(if inner.parse::<f64>().is_ok() {
            format!("{inner}px")
        } else {
            inner
        });
    }
    if value.is_empty() {
        return Some("1px".into());
    }
    let n = super::theme::integer(value)?;
    Some(format!("{}px", trim(n)))
}

fn opacity(value: &str) -> Option<String> {
    if let Some(inner) = arbitrary(value) {
        return Some(inner);
    }
    // Quarter steps, as Tailwind takes them.
    let n = super::theme::number(value).filter(|n| (n * 4.0).fract() == 0.0)?;
    Some(trim(n / 100.0))
}

fn ms(value: &str) -> Option<String> {
    if let Some(inner) = arbitrary(value) {
        return Some(inner);
    }
    let n = super::theme::integer(value)?;
    Some(format!("{}ms", trim(n)))
}

fn overflow(value: &str) -> Option<String> {
    match value {
        "auto" | "hidden" | "visible" | "scroll" | "clip" => Some(value.to_string()),
        _ => None,
    }
}

fn origin(value: &str) -> Option<String> {
    if let Some(inner) = arbitrary(value) {
        return Some(inner);
    }
    // The positions only: a bare `origin` (or any other word) is nothing.
    match value {
        "center" | "top" | "bottom" | "left" | "right" | "top-left" | "top-right"
        | "bottom-left" | "bottom-right" => Some(value.replace('-', " ")),
        _ => None,
    }
}

/// Returns the animations that component kits expect to exist.
///
/// `animate-in` and `animate-out` come from `tailwindcss-animate`, which its
/// components assume; the keyframes are emitted with the stylesheet so that
/// assumption holds.
fn animation(value: &str) -> Option<String> {
    Some(
        match value {
            "none" => "none",
            "spin" => "tw-spin 1s linear infinite",
            "ping" => "tw-ping 1s cubic-bezier(0, 0, 0.2, 1) infinite",
            "pulse" => "tw-pulse 2s cubic-bezier(0.4, 0, 0.6, 1) infinite",
            "bounce" => "tw-bounce 1s infinite",
            "in" => "tw-enter 150ms cubic-bezier(0.4, 0, 0.2, 1)",
            "out" => "tw-exit 150ms cubic-bezier(0.4, 0, 0.2, 1)",
            "accordion-down" => "tw-accordion-down 200ms ease-out",
            "accordion-up" => "tw-accordion-up 200ms ease-out",
            "caret-blink" => "tw-caret-blink 1.25s ease-out infinite",
            _ => return arbitrary(value),
        }
        .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn css(family: &str, value: &str) -> String {
        let (decls, _) = resolve(family, value, false).expect("should resolve");
        decls
            .iter()
            .map(|(p, v)| format!("{p}: {v}"))
            .collect::<Vec<_>>()
            .join("; ")
    }

    #[test]
    fn columns_set_the_column_count_or_width() {
        assert_eq!(css("columns", "3"), "columns: 3");
        assert_eq!(css("columns", "auto"), "columns: auto");
        assert_eq!(css("columns", "[16rem]"), "columns: 16rem");
    }

    #[test]
    fn spacing_utilities_expand_to_their_sides() {
        assert_eq!(css("p", "4"), "padding: 1rem");
        assert_eq!(css("px", "2"), "padding-inline: 0.5rem");
        assert_eq!(css("my", "auto"), "margin-block: auto");
        assert_eq!(css("inset-x", "0"), "inset-inline: 0px");
        assert_eq!(css("pbs", "1"), "padding-block-start: 0.25rem");
        assert_eq!(css("scroll-ms", "2"), "scroll-margin-inline-start: 0.5rem");
        assert_eq!(css("gap", "1.5"), "gap: 0.375rem");
        // The logical sides, which follow the writing direction.
        assert_eq!(css("ms", "2"), "margin-inline-start: 0.5rem");
        assert_eq!(css("me", "auto"), "margin-inline-end: auto");
        assert_eq!(css("table", "fixed"), "table-layout: fixed");
        assert_eq!(css("table", ""), "display: table");
    }

    #[test]
    fn a_negative_margin_is_the_value_negated() {
        let (decls, _) = resolve("mt", "2", true).unwrap();
        assert_eq!(decls[0].1, "-0.5rem");
        // Negating zero is still zero, not `-0px`.
        let (decls, _) = resolve("mt", "0", true).unwrap();
        assert_eq!(decls[0].1, "0px");
    }

    #[test]
    fn text_is_three_families_wearing_one_prefix() {
        assert_eq!(
            css("text", "sm"),
            "font-size: 0.875rem; line-height: var(--tw-leading, 1.25rem)"
        );
        assert_eq!(css("text", "center"), "text-align: center");
        assert_eq!(css("text", "primary"), "color: var(--primary)");
        // And an arbitrary value is decided by what it looks like.
        assert_eq!(css("text", "[0.8rem]"), "font-size: 0.8rem");
        assert_eq!(css("text", "[#fff]"), "color: #fff");
    }

    #[test]
    fn border_is_a_width_a_colour_or_a_style() {
        assert_eq!(
            css("border", ""),
            "border-style: var(--tw-border-style); border-width: 1px"
        );
        assert_eq!(
            css("border", "2"),
            "border-style: var(--tw-border-style); border-width: 2px"
        );
        assert_eq!(css("border", "input"), "border-color: var(--input)");
        assert_eq!(
            css("border", "dashed"),
            "--tw-border-style: dashed; border-style: dashed"
        );
        assert_eq!(
            css("border-t", ""),
            "border-top-style: var(--tw-border-style); border-top-width: 1px"
        );
    }

    #[test]
    fn transforms_compose_rather_than_overwrite() {
        // Each writes its own property (`rotate`, `translate`), so an element
        // with `rotate-90 translate-x-2 translate-y-4` gets all three. One
        // shared `transform:` declaration in each would keep only the last.
        let (rotate, _) = resolve("rotate", "90", false).unwrap();
        let (x, _) = resolve("translate-x", "2", false).unwrap();
        let (y, _) = resolve("translate-y", "4", false).unwrap();
        assert_eq!(rotate, vec![("rotate".into(), "90deg".into())]);
        assert_eq!(x[0], ("--tw-translate-x".into(), "0.5rem".into()));
        assert_eq!(y[0], ("--tw-translate-y".into(), "1rem".into()));
        assert_eq!(x[1].0, "translate");
        assert_eq!(x[1], y[1]);
    }

    #[test]
    fn an_outline_has_its_styles() {
        assert_eq!(
            css("outline", "solid"),
            "--tw-outline-style: solid; outline-style: solid"
        );
        assert_eq!(
            css("outline", "dashed"),
            "--tw-outline-style: dashed; outline-style: dashed"
        );
        assert_eq!(
            css("outline", "2"),
            "outline-style: var(--tw-outline-style); outline-width: 2px"
        );
    }

    #[test]
    fn a_transition_of_transforms_animates_turns_zooms_and_slides() {
        // Each is its own property now, so each must be named, as Tailwind 4 does.
        let transform = css("transition", "transform");
        for p in ["transform", "translate", "scale", "rotate"] {
            assert!(transform.contains(p), "{p} missing: {transform}");
        }
        let all = css("transition", "");
        for p in ["translate", "scale", "rotate", "opacity"] {
            assert!(all.contains(p), "{p} missing: {all}");
        }
    }

    #[test]
    fn a_2d_transform_does_not_put_the_element_on_its_own_layer() {
        // `translate3d(…)` in a shared `transform` made centred text render
        // differently from `translate(-50%, -50%)`. Tailwind 4 writes the
        // `translate` property alone, and so does this.
        for (family, value) in [
            ("translate-x", "1/2"),
            ("translate-y", "1/2"),
            ("translate", "1/2"),
            ("rotate", "45"),
            ("scale", "50"),
        ] {
            let (decls, _) = resolve(family, value, true).unwrap();
            assert!(
                decls
                    .iter()
                    .all(|(p, v)| p != "transform" && !v.contains("3d")),
                "{family}: {decls:?}"
            );
        }
        let (x, _) = resolve("translate-x", "1/2", true).unwrap();
        assert_eq!(
            x,
            vec![
                ("--tw-translate-x".into(), "-50%".into()),
                (
                    "translate".into(),
                    "var(--tw-translate-x, 0) var(--tw-translate-y, 0)".into()
                ),
            ]
        );
    }

    #[test]
    fn a_ring_is_a_shadow_so_it_follows_the_radius() {
        let (decls, group) = resolve("ring", "2", false).unwrap();
        assert_eq!(decls[0].0, "--tw-ring-shadow");
        assert!(decls[0].1.contains("2px"), "{:?}", decls[0].1);
        // One box-shadow of all five, so a shadow and a ring both show.
        assert_eq!(decls[1], ("box-shadow".into(), BOX_SHADOW.into()));
        assert_eq!(resolve("shadow", "md", false).unwrap().0[1], decls[1]);
        assert_eq!(group, "ring-w");
        // A colour is the same family and a different group, so the two do
        // not knock each other out.
        let (_, group) = resolve("ring", "destructive", false).unwrap();
        assert_eq!(group, "ring-color");
    }

    #[test]
    fn conflicting_utilities_share_a_group() {
        let group = |f: &str, v: &str| resolve(f, v, false).unwrap().1;
        assert_eq!(group("p", "2"), group("p", "4"));
        assert_ne!(group("p", "2"), group("px", "2"));
        assert_eq!(group("flex", "1"), "flex");
        assert_eq!(group("flex-col", ""), "flex-direction");
        // `text-sm` and `text-primary` must not cancel each other.
        assert_ne!(group("text", "sm"), group("text", "primary"));
    }

    #[test]
    fn enter_and_exit_utilities_compose_into_one_animation() {
        // Three classes, three custom properties, one `tw-enter` keyframe
        // that reads all of them. Declaring an animation in each would mean
        // the last one wins and the other two silently do nothing.
        let (fade, _) = resolve("fade-in", "0", false).unwrap();
        let (zoom, _) = resolve("zoom-in", "95", false).unwrap();
        let (slide, _) = resolve("slide-in-from-top", "2", false).unwrap();
        assert_eq!(fade[0], ("--tw-enter-opacity".into(), "0".into()));
        assert_eq!(zoom[0], ("--tw-enter-scale".into(), "0.95".into()));
        // From the top means starting above, so the offset is negative.
        assert_eq!(
            slide[0],
            ("--tw-enter-translate-y".into(), "-0.5rem".into())
        );

        // And sliding out to the left ends to the left, also negative.
        let (out, _) = resolve("slide-out-to-left", "1/2", false).unwrap();
        assert_eq!(out[0], ("--tw-exit-translate-x".into(), "-50%".into()));
        // `full` is the whole way, which is how a sheet leaves the screen.
        let (full, _) = resolve("slide-out-to-right", "full", false).unwrap();
        assert_eq!(full[0], ("--tw-exit-translate-x".into(), "100%".into()));
    }

    #[test]
    fn an_arbitrary_transition_is_a_list_of_properties() {
        assert_eq!(
            resolve("transition", "[left,right,width]", false)
                .unwrap()
                .0[0],
            ("transition-property".into(), "left, right, width".into())
        );
    }

    #[test]
    fn an_arbitrary_property_sets_it_directly() {
        let (decls, group) = arbitrary_property("[--cell-size:2rem]").unwrap();
        assert_eq!(decls, [("--cell-size".to_string(), "2rem".to_string())]);
        // Two classes setting the same property conflict; two setting
        // different ones do not.
        assert_eq!(group, arbitrary_property("[--cell-size:3rem]").unwrap().1);
        assert_ne!(group, arbitrary_property("[--gap:1rem]").unwrap().1);

        assert_eq!(arbitrary_property("[&>svg]"), None);
        assert_eq!(arbitrary_property("flex"), None);
    }

    #[test]
    fn a_gradient_is_three_classes_and_one_background() {
        let (plain, enhanced) = enhancements(resolve("bg-gradient-to", "t", false).unwrap().0);
        assert_eq!(plain[0], ("--tw-gradient-position".into(), "to top".into()));
        assert_eq!(
            plain[1],
            (
                "background-image".into(),
                "linear-gradient(var(--tw-gradient-stops))".into()
            )
        );
        assert_eq!(enhanced[0].1[0].1, "to top in oklab");
        let (from, _) = resolve("from", "primary/5", false).unwrap();
        assert_eq!(
            from[0].1,
            "color-mix(in oklab, var(--primary) 5%, transparent)"
        );
        let (to, _) = resolve("to", "card", false).unwrap();
        assert_eq!(to[0], ("--tw-gradient-to".into(), "var(--card)".into()));
    }

    #[test]
    fn filters_compose_through_custom_properties() {
        let (bright, _) = resolve("brightness", "[0.2]", false).unwrap();
        assert_eq!(
            bright[0],
            ("--tw-brightness".into(), "brightness(0.2)".into())
        );
        let (grey, _) = resolve("grayscale", "", false).unwrap();
        assert_eq!(grey[0], ("--tw-grayscale".into(), "grayscale(100%)".into()));
        // Both write the same `filter`, so an element with both gets both.
        assert_eq!(bright[1], grey[1]);
    }

    #[test]
    fn an_unknown_utility_resolves_to_nothing() {
        assert_eq!(resolve("wat", "4", false), None);
        assert_eq!(resolve("p", "nonsense", false), None);
    }

    #[test]
    fn a_type_hint_decides_an_ambiguous_value_and_is_not_written_out() {
        assert_eq!(
            css("text", "[length:var(--fs-m)]"),
            "font-size: var(--fs-m)"
        );
        assert_eq!(css("text", "[color:var(--ink)]"), "color: var(--ink)");
        assert_eq!(
            css("font", "[family-name:var(--ff-d)]"),
            "font-family: var(--ff-d)"
        );
        assert_eq!(
            css("font", "[number:600]"),
            "--tw-font-weight: 600; font-weight: 600"
        );
        assert_eq!(
            css("border", "[length:var(--w)]"),
            "border-style: var(--tw-border-style); border-width: var(--w)"
        );
        assert_eq!(
            css("border", "[color:var(--line)]"),
            "border-color: var(--line)"
        );
        assert_eq!(css("p", "[length:var(--s-m)]"), "padding: var(--s-m)");
        // A colon that is not a hint stays: it is part of the value.
        assert_eq!(theme::hint_of("a:b"), None);
    }

    #[test]
    fn a_bare_custom_property_is_a_colour_as_in_tailwind_4() {
        assert_eq!(
            css("text", "[var(--cm-on-surface)]"),
            "color: var(--cm-on-surface)"
        );
        assert_eq!(
            css("border", "[var(--cm-border)]"),
            "border-color: var(--cm-border)"
        );
        assert_eq!(css("text", "[0.8rem]"), "font-size: 0.8rem");
        assert_eq!(
            css("border", "[3px]"),
            "border-style: var(--tw-border-style); border-width: 3px"
        );
    }

    #[test]
    fn a_shadow_written_out_is_a_shadow() {
        let drawn = format!("; box-shadow: {BOX_SHADOW}");
        assert_eq!(
            css("shadow", "[var(--sh-1)]"),
            format!("--tw-shadow: var(--sh-1){drawn}")
        );
        assert_eq!(
            css("shadow", "[0_1px_2px_black]"),
            format!("--tw-shadow: 0 1px 2px var(--tw-shadow-color, black){drawn}")
        );
        assert!(
            css("shadow", "[color:var(--glow)]").starts_with("--tw-shadow-color: var(--glow);")
        );
    }

    #[test]
    fn insets_have_logical_sides_and_boxes_a_sizing() {
        assert_eq!(css("start", "0"), "inset-inline-start: 0px");
        assert_eq!(css("end", "[-18px]"), "inset-inline-end: -18px");
        assert_eq!(
            css("start", "[var(--s-l)]"),
            "inset-inline-start: var(--s-l)"
        );
        assert_eq!(css("box", "border"), "box-sizing: border-box");
        assert_eq!(css("box", "content"), "box-sizing: content-box");
    }

    #[test]
    fn borders_have_logical_sides() {
        assert_eq!(
            css("border-s", "4"),
            "border-inline-start-style: var(--tw-border-style); border-inline-start-width: 4px"
        );
        assert_eq!(
            css("border-e", "[var(--line)]"),
            "border-inline-end-color: var(--line)"
        );
    }
}
