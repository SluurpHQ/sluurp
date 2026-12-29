//! The values utilities resolve against.
//!
//! Tailwind's config, minus the config. A project that could redefine the
//! spacing scale would need a config file, a way to reload it, and a story
//! for what happens to a bundle built against the old one — and the thing
//! everybody actually changes is the colours, which here are CSS variables
//! and so are changed in CSS without any of that.

use std::collections::HashMap;
use std::sync::LazyLock;

/// Breakpoints, smallest first. Order matters: a later rule wins at equal
/// specificity, so `md:` must be emitted after `sm:` or it never applies.
pub const SCREENS: &[(&str, &str)] = &[
    ("sm", "640px"),
    ("md", "768px"),
    ("lg", "1024px"),
    ("xl", "1280px"),
    ("2xl", "1536px"),
];

/// Returns the named steps of the spacing scale, for everything that is not a plain multiple of 4px; the numeric ones
/// are computed rather than listed.
pub fn spacing(value: &str) -> Option<String> {
    match value {
        "px" => return Some("1px".into()),
        "0" => return Some("0px".into()),
        "auto" => return Some("auto".into()),
        "full" => return Some("100%".into()),
        "screen" => return Some("100vh".into()),
        "min" => return Some("min-content".into()),
        "max" => return Some("max-content".into()),
        "fit" => return Some("fit-content".into()),
        _ => {}
    }
    // A step of the app's own scale (`--spacing-xl` in `@theme`): `p-xl`.
    if let Some(v) = super::custom::var("spacing", value) {
        return Some(v);
    }
    // A fraction: `w-3/4`, `translate-x-1/2`.
    if let Some((num, den)) = value.split_once('/') {
        let (num, den) = (integer(num)?, integer(den)?);
        if den == 0.0 {
            return None;
        }
        return Some(format!("{}%", trim(num / den * 100.0)));
    }
    // The scale is 0.25rem per step, which is why 4 is 1rem and why every
    // Tailwind layout is quietly on a 4px grid; the app's `--spacing` when it
    // sets one. Quarter steps only, written plainly (`2.5`, not `2.50`).
    let steps = number(value)?;
    if (steps * 4.0).fract() != 0.0 || (value.contains('.') && value.ends_with('0')) {
        return None;
    }
    if let Some(base) = super::custom::theme_value("spacing") {
        return Some(if steps == 1.0 {
            base
        } else {
            format!("calc({base} * {value})")
        });
    }
    Some(format!("{}rem", trim(steps * 0.25)))
}

/// Parses a bare value that is a whole number: `50`, not `-1`, `1.5` or `1e3`.
pub fn integer(value: &str) -> Option<f64> {
    (!value.is_empty() && value.bytes().all(|b| b.is_ascii_digit()))
        .then(|| value.parse().ok())
        .flatten()
}

/// Parses a bare value that is a number: `2.5`, not `-1`, `.5.` or `inf`.
pub fn number(value: &str) -> Option<f64> {
    let (whole, frac) = value.split_once('.').unwrap_or((value, "0"));
    integer(whole)?;
    integer(frac)?;
    value.parse().ok()
}

/// Formats a number without a trailing `.0`, and without 17 digits of float noise.
pub fn trim(value: f64) -> String {
    let rounded = (value * 100_000.0).round() / 100_000.0;
    let mut s = format!("{rounded}");
    if s.contains('.') {
        s = s.trim_end_matches('0').trim_end_matches('.').to_string();
    }
    s
}

/// Returns the widths a container query can ask about.
///
/// A separate scale from the breakpoints, and smaller, because the question
/// is different: a breakpoint is about devices and starts at a phone, while
/// a container is about a slot in a layout and starts much narrower.
pub fn container_size(name: &str) -> Option<String> {
    if let Some(inner) = arbitrary(name) {
        return Some(inner);
    }
    if let Some(v) = super::custom::token(&format!("container-{name}")) {
        return Some(v);
    }
    Some(
        match name {
            "3xs" => "16rem",
            "2xs" => "18rem",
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
            _ => return None,
        }
        .to_string(),
    )
}

/// The theme's colours: the design tokens, as CSS variables.
///
/// `bg-primary` becomes `var(--primary)` rather than a literal, which
/// is what makes one stylesheet serve light and dark and what lets an
/// application restyle the whole set by redefining eight variables. It is
/// also the common convention, so such class strings work unchanged.
pub static TOKENS: &[&str] = &[
    "background",
    "foreground",
    "card",
    "card-foreground",
    "popover",
    "popover-foreground",
    "primary",
    "primary-foreground",
    "secondary",
    "secondary-foreground",
    "muted",
    "muted-foreground",
    "accent",
    "accent-foreground",
    "destructive",
    "destructive-foreground",
    "destructive-ink",
    "border",
    "input",
    "ring",
    "sidebar",
    "sidebar-foreground",
    "sidebar-border",
    "sidebar-accent",
    "sidebar-accent-foreground",
    "sidebar-primary",
    "sidebar-primary-foreground",
    "sidebar-ring",
    "chart-1",
    "chart-2",
    "chart-3",
    "chart-4",
    "chart-5",
];

/// Tailwind's palette, verbatim.
///
/// Carried whole rather than trimmed. The argument for a small palette is a
/// good one — a literal colour does not know what it is sitting on, so every
/// use of one is a place dark mode will be wrong — but it is an argument to
/// make to whoever is writing the application, not a reason for the engine to
/// refuse. A class that silently produces no rule is a style that is missing
/// for a reason nobody can see from the markup, and upstream components use
/// these; `dark:text-green-400` is theirs, not ours.
///
/// It costs nothing at runtime: a colour nobody writes is a row in this table
/// and not a byte in anybody's stylesheet.
/// Tailwind's colours in its own order, each with its shades, as the
/// engine renders them: the admin's palette page (`/_/palette.json`).
pub fn palette() -> Vec<(String, Vec<(String, String)>)> {
    const NAMES: [&str; 22] = [
        "slate", "gray", "zinc", "neutral", "stone", "red", "orange", "amber", "yellow", "lime",
        "green", "emerald", "teal", "cyan", "sky", "blue", "indigo", "violet", "purple", "fuchsia",
        "pink", "rose",
    ];
    const SHADES: [&str; 11] = [
        "50", "100", "200", "300", "400", "500", "600", "700", "800", "900", "950",
    ];
    NAMES
        .iter()
        .filter_map(|name| {
            let shades: Vec<(String, String)> = SHADES
                .iter()
                .filter_map(|s| {
                    PALETTE
                        .get(format!("{name}-{s}").as_str())
                        .map(|v| (s.to_string(), v.to_string()))
                })
                .collect();
            (!shades.is_empty()).then(|| (name.to_string(), shades))
        })
        .collect()
}

static PALETTE: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    HashMap::from([
        ("inherit", "inherit"),
        ("current", "currentColor"),
        ("transparent", "transparent"),
        ("black", "#000"),
        ("white", "#fff"),
        ("slate-50", "#f8fafc"),
        ("slate-100", "#f1f5f9"),
        ("slate-200", "#e2e8f0"),
        ("slate-300", "#cbd5e1"),
        ("slate-400", "#94a3b8"),
        ("slate-500", "#64748b"),
        ("slate-600", "#475569"),
        ("slate-700", "#334155"),
        ("slate-800", "#1e293b"),
        ("slate-900", "#0f172a"),
        ("slate-950", "#020617"),
        ("gray-50", "#f9fafb"),
        ("gray-100", "#f3f4f6"),
        ("gray-200", "#e5e7eb"),
        ("gray-300", "#d1d5db"),
        ("gray-400", "#9ca3af"),
        ("gray-500", "#6b7280"),
        ("gray-600", "#4b5563"),
        ("gray-700", "#374151"),
        ("gray-800", "#1f2937"),
        ("gray-900", "#111827"),
        ("gray-950", "#030712"),
        ("zinc-50", "#fafafa"),
        ("zinc-100", "#f4f4f5"),
        ("zinc-200", "#e4e4e7"),
        ("zinc-300", "#d4d4d8"),
        ("zinc-400", "#a1a1aa"),
        ("zinc-500", "#71717a"),
        ("zinc-600", "#52525b"),
        ("zinc-700", "#3f3f46"),
        ("zinc-800", "#27272a"),
        ("zinc-900", "#18181b"),
        ("zinc-950", "#09090b"),
        ("neutral-50", "#fafafa"),
        ("neutral-100", "#f5f5f5"),
        ("neutral-200", "#e5e5e5"),
        ("neutral-300", "#d4d4d4"),
        ("neutral-400", "#a3a3a3"),
        ("neutral-500", "#737373"),
        ("neutral-600", "#525252"),
        ("neutral-700", "#404040"),
        ("neutral-800", "#262626"),
        ("neutral-900", "#171717"),
        ("neutral-950", "#0a0a0a"),
        ("stone-50", "#fafaf9"),
        ("stone-100", "#f5f5f4"),
        ("stone-200", "#e7e5e4"),
        ("stone-300", "#d6d3d1"),
        ("stone-400", "#a8a29e"),
        ("stone-500", "#78716c"),
        ("stone-600", "#57534e"),
        ("stone-700", "#44403c"),
        ("stone-800", "#292524"),
        ("stone-900", "#1c1917"),
        ("stone-950", "#0c0a09"),
        ("red-50", "#fef2f2"),
        ("red-100", "#fee2e2"),
        ("red-200", "#fecaca"),
        ("red-300", "#fca5a5"),
        ("red-400", "#f87171"),
        ("red-500", "#ef4444"),
        ("red-600", "#dc2626"),
        ("red-700", "#b91c1c"),
        ("red-800", "#991b1b"),
        ("red-900", "#7f1d1d"),
        ("red-950", "#450a0a"),
        ("orange-50", "#fff7ed"),
        ("orange-100", "#ffedd5"),
        ("orange-200", "#fed7aa"),
        ("orange-300", "#fdba74"),
        ("orange-400", "#fb923c"),
        ("orange-500", "#f97316"),
        ("orange-600", "#ea580c"),
        ("orange-700", "#c2410c"),
        ("orange-800", "#9a3412"),
        ("orange-900", "#7c2d12"),
        ("orange-950", "#431407"),
        ("amber-50", "#fffbeb"),
        ("amber-100", "#fef3c7"),
        ("amber-200", "#fde68a"),
        ("amber-300", "#fcd34d"),
        ("amber-400", "#fbbf24"),
        ("amber-500", "#f59e0b"),
        ("amber-600", "#d97706"),
        ("amber-700", "#b45309"),
        ("amber-800", "#92400e"),
        ("amber-900", "#78350f"),
        ("amber-950", "#451a03"),
        ("yellow-50", "#fefce8"),
        ("yellow-100", "#fef9c3"),
        ("yellow-200", "#fef08a"),
        ("yellow-300", "#fde047"),
        ("yellow-400", "#facc15"),
        ("yellow-500", "#eab308"),
        ("yellow-600", "#ca8a04"),
        ("yellow-700", "#a16207"),
        ("yellow-800", "#854d0e"),
        ("yellow-900", "#713f12"),
        ("yellow-950", "#422006"),
        ("lime-50", "#f7fee7"),
        ("lime-100", "#ecfccb"),
        ("lime-200", "#d9f99d"),
        ("lime-300", "#bef264"),
        ("lime-400", "#a3e635"),
        ("lime-500", "#84cc16"),
        ("lime-600", "#65a30d"),
        ("lime-700", "#4d7c0f"),
        ("lime-800", "#3f6212"),
        ("lime-900", "#365314"),
        ("lime-950", "#1a2e05"),
        ("green-50", "#f0fdf4"),
        ("green-100", "#dcfce7"),
        ("green-200", "#bbf7d0"),
        ("green-300", "#86efac"),
        ("green-400", "#4ade80"),
        ("green-500", "#22c55e"),
        ("green-600", "#16a34a"),
        ("green-700", "#15803d"),
        ("green-800", "#166534"),
        ("green-900", "#14532d"),
        ("green-950", "#052e16"),
        ("emerald-50", "#ecfdf5"),
        ("emerald-100", "#d1fae5"),
        ("emerald-200", "#a7f3d0"),
        ("emerald-300", "#6ee7b7"),
        ("emerald-400", "#34d399"),
        ("emerald-500", "#10b981"),
        ("emerald-600", "#059669"),
        ("emerald-700", "#047857"),
        ("emerald-800", "#065f46"),
        ("emerald-900", "#064e3b"),
        ("emerald-950", "#022c22"),
        ("teal-50", "#f0fdfa"),
        ("teal-100", "#ccfbf1"),
        ("teal-200", "#99f6e4"),
        ("teal-300", "#5eead4"),
        ("teal-400", "#2dd4bf"),
        ("teal-500", "#14b8a6"),
        ("teal-600", "#0d9488"),
        ("teal-700", "#0f766e"),
        ("teal-800", "#115e59"),
        ("teal-900", "#134e4a"),
        ("teal-950", "#042f2e"),
        ("cyan-50", "#ecfeff"),
        ("cyan-100", "#cffafe"),
        ("cyan-200", "#a5f3fc"),
        ("cyan-300", "#67e8f9"),
        ("cyan-400", "#22d3ee"),
        ("cyan-500", "#06b6d4"),
        ("cyan-600", "#0891b2"),
        ("cyan-700", "#0e7490"),
        ("cyan-800", "#155e75"),
        ("cyan-900", "#164e63"),
        ("cyan-950", "#083344"),
        ("sky-50", "#f0f9ff"),
        ("sky-100", "#e0f2fe"),
        ("sky-200", "#bae6fd"),
        ("sky-300", "#7dd3fc"),
        ("sky-400", "#38bdf8"),
        ("sky-500", "#0ea5e9"),
        ("sky-600", "#0284c7"),
        ("sky-700", "#0369a1"),
        ("sky-800", "#075985"),
        ("sky-900", "#0c4a6e"),
        ("sky-950", "#082f49"),
        ("blue-50", "#eff6ff"),
        ("blue-100", "#dbeafe"),
        ("blue-200", "#bfdbfe"),
        ("blue-300", "#93c5fd"),
        ("blue-400", "#60a5fa"),
        ("blue-500", "#3b82f6"),
        ("blue-600", "#2563eb"),
        ("blue-700", "#1d4ed8"),
        ("blue-800", "#1e40af"),
        ("blue-900", "#1e3a8a"),
        ("blue-950", "#172554"),
        ("indigo-50", "#eef2ff"),
        ("indigo-100", "#e0e7ff"),
        ("indigo-200", "#c7d2fe"),
        ("indigo-300", "#a5b4fc"),
        ("indigo-400", "#818cf8"),
        ("indigo-500", "#6366f1"),
        ("indigo-600", "#4f46e5"),
        ("indigo-700", "#4338ca"),
        ("indigo-800", "#3730a3"),
        ("indigo-900", "#312e81"),
        ("indigo-950", "#1e1b4b"),
        ("violet-50", "#f5f3ff"),
        ("violet-100", "#ede9fe"),
        ("violet-200", "#ddd6fe"),
        ("violet-300", "#c4b5fd"),
        ("violet-400", "#a78bfa"),
        ("violet-500", "#8b5cf6"),
        ("violet-600", "#7c3aed"),
        ("violet-700", "#6d28d9"),
        ("violet-800", "#5b21b6"),
        ("violet-900", "#4c1d95"),
        ("violet-950", "#2e1065"),
        ("purple-50", "#faf5ff"),
        ("purple-100", "#f3e8ff"),
        ("purple-200", "#e9d5ff"),
        ("purple-300", "#d8b4fe"),
        ("purple-400", "#c084fc"),
        ("purple-500", "#a855f7"),
        ("purple-600", "#9333ea"),
        ("purple-700", "#7e22ce"),
        ("purple-800", "#6b21a8"),
        ("purple-900", "#581c87"),
        ("purple-950", "#3b0764"),
        ("fuchsia-50", "#fdf4ff"),
        ("fuchsia-100", "#fae8ff"),
        ("fuchsia-200", "#f5d0fe"),
        ("fuchsia-300", "#f0abfc"),
        ("fuchsia-400", "#e879f9"),
        ("fuchsia-500", "#d946ef"),
        ("fuchsia-600", "#c026d3"),
        ("fuchsia-700", "#a21caf"),
        ("fuchsia-800", "#86198f"),
        ("fuchsia-900", "#701a75"),
        ("fuchsia-950", "#4a044e"),
        ("pink-50", "#fdf2f8"),
        ("pink-100", "#fce7f3"),
        ("pink-200", "#fbcfe8"),
        ("pink-300", "#f9a8d4"),
        ("pink-400", "#f472b6"),
        ("pink-500", "#ec4899"),
        ("pink-600", "#db2777"),
        ("pink-700", "#be185d"),
        ("pink-800", "#9d174d"),
        ("pink-900", "#831843"),
        ("pink-950", "#500724"),
        ("rose-50", "#fff1f2"),
        ("rose-100", "#ffe4e6"),
        ("rose-200", "#fecdd3"),
        ("rose-300", "#fda4af"),
        ("rose-400", "#fb7185"),
        ("rose-500", "#f43f5e"),
        ("rose-600", "#e11d48"),
        ("rose-700", "#be123c"),
        ("rose-800", "#9f1239"),
        ("rose-900", "#881337"),
        ("rose-950", "#4c0519"),
    ])
});

/// Resolves a colour, with an optional opacity modifier: `primary`, `primary/90`, `black/80`.
pub fn color(value: &str) -> Option<String> {
    let (name, alpha) = modifier(value);
    let own = COLOR_NAMESPACE.with(|n| n.get());
    // An opacity mixed in, as Tailwind 4 does; a bad one is no colour.
    let mix = |c: String| -> Option<String> {
        match alpha {
            Some(a) => Some(format!(
                "color-mix(in oklab, {c} {}, transparent)",
                percent(a)?
            )),
            None => Some(c),
        }
    };

    // An arbitrary value, which is a colour written out: `[#09090b]`, and its opacity: `[#e4572e]/10`.
    if let Some(inner) = arbitrary(name) {
        return mix(inner);
    }

    // A colour from the app's `@theme`: `--color-brand`. First, as in
    // Tailwind 4, where the app's theme is the source: an app naming its own
    // `primary` means its own, not the kit's.
    if let Some(v) = own
        .and_then(|ns| super::custom::var(ns, name))
        .or_else(|| super::custom::var("color", name))
    {
        return mix(v);
    }

    // The variables hold whole colours — `oklch(0.205 0 0)`, `#1f6feb`,
    // `hsl(0 0% 98%)` — as many themes do, so one pasted from anywhere works.
    if TOKENS.contains(&name) {
        return mix(format!("var(--{name})"));
    }

    let literal = PALETTE.get(name)?;
    match *literal {
        "transparent" | "inherit" => alpha
            .is_none_or(|a| percent(a).is_some())
            .then(|| literal.to_string()),
        _ => mix(literal.to_string()),
    }
}

/// Splits `value` at `sep` outside brackets and parentheses.
pub fn split_top(value: &str, sep: char) -> Vec<String> {
    let mut out = vec![String::new()];
    let mut depth = 0i32;
    for ch in value.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            c if c == sep && depth == 0 => {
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

/// Returns the breakpoints, built-in and the app's (which win by name), narrowest first.
pub fn breakpoints() -> Vec<(String, String)> {
    let mut all: Vec<(String, String)> = SCREENS
        .iter()
        .map(|(n, w)| (n.to_string(), w.to_string()))
        .collect();
    for (n, w) in super::custom::breakpoints() {
        all.retain(|(m, _)| *m != n);
        all.push((n, w));
    }
    let px = |w: &str| {
        let n = |u: &str| w.strip_suffix(u).and_then(|v| v.parse::<f64>().ok());
        n("px")
            .or_else(|| n("rem").map(|r| r * 16.0))
            .or_else(|| n("em").map(|r| r * 16.0))
            .unwrap_or(f64::MAX)
    };
    all.sort_by(|a, b| px(&a.1).total_cmp(&px(&b.1)));
    all
}

/// Mixes a colour at an opacity modifier: `red` at `50`.
pub fn with_opacity(colour: &str, alpha: &str) -> Option<String> {
    Some(format!(
        "color-mix(in oklab, {colour} {}, transparent)",
        percent(alpha)?
    ))
}

thread_local! {
    /// The theme namespace the family being resolved takes colours from first.
    pub static COLOR_NAMESPACE: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

/// Splits a value from its modifier at the last `/` outside brackets: `red-500/50` gives (`red-500`, `50`).
pub fn modifier(value: &str) -> (&str, Option<&str>) {
    let mut depth = 0i32;
    let mut at = None;
    for (i, b) in value.bytes().enumerate() {
        match b {
            b'[' | b'(' => depth += 1,
            b']' | b')' => depth -= 1,
            b'/' if depth == 0 => at = Some(i),
            _ => {}
        }
    }
    match at {
        Some(i) => (&value[..i], Some(&value[i + 1..])),
        None => (value, None),
    }
}

/// Returns an opacity as a percentage: `80` becomes `80%`, an arbitrary `[0.6]` is passed through, and anything else is
/// no opacity.
fn percent(alpha: &str) -> Option<String> {
    if let Some(inner) = arbitrary(alpha) {
        // `[0.6]` is a fraction; color-mix wants a percentage.
        return Some(match inner.parse::<f64>() {
            Ok(f) if f <= 1.0 => format!("{}%", trim(f * 100.0)),
            _ => inner,
        });
    }
    // `/(--my-alpha)`: a custom property, as Tailwind 4 writes one; it holds a percentage.
    if let Some(name) = alpha.strip_prefix("(--").and_then(|a| a.strip_suffix(')')) {
        return Some(format!("var(--{name})"));
    }
    // An opacity the app named: `--opacity-half` in `@theme`.
    if let Some(v) = super::custom::token(&format!("opacity-{alpha}")) {
        return Some(v);
    }
    number(alpha).map(|n| format!("{}%", trim(n)))
}

/// Returns the contents of an arbitrary value, with its conveniences applied.
///
/// `[10px]` is `10px`; `[--cell-size]` is `var(--cell-size)`, which is the
/// shorthand Tailwind allows and which component kits lean on heavily for Radix's
/// measured values; underscores become spaces, because a class attribute
/// cannot contain one.
pub fn arbitrary(value: &str) -> Option<String> {
    let inner = bracketed(value)?;
    // A type hint says which property an ambiguous value is for
    // (`text-[length:var(--fs)]`); the value itself goes without it.
    let inner = hint_of(inner).map_or(inner, |(_, rest)| rest);
    let inner = &theme_functions(inner)?;
    let inner = if let Some(var) = inner.strip_prefix("--") {
        format!("var(--{var})")
    } else {
        inner.to_string()
    };
    // `_` is the escape for a space. `\_` is a real underscore, which a
    // custom property name may contain.
    Some(space_math(&unescape_underscores(&inner)))
}

/// Tailwind's `--spacing(4)` and `--alpha(red / 50%)`, written out.
fn theme_functions(value: &str) -> Option<String> {
    let mut out = value.to_string();
    for name in ["--spacing(", "--alpha("] {
        while let Some(at) = out.find(name) {
            let open = at + name.len() - 1;
            let mut depth = 0;
            let Some(end) = out[open..].char_indices().find_map(|(i, c)| {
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
                None
            }) else {
                break;
            };
            let arg = out[open + 1..end].trim().to_string();
            let written = if name == "--spacing(" {
                format!("calc(var(--spacing, 0.25rem) * {arg})")
            } else {
                let (c, a) = arg
                    .rsplit_once('/')
                    .map(|(c, a)| (c.trim(), a.trim()))
                    .unwrap_or((arg.as_str(), "100%"));
                format!("color-mix(in oklab, {c} {a}, transparent)")
            };
            out.replace_range(at..=end, &written);
        }
    }
    // `theme(--name, fallback)`: the token's value, else the fallback. The innermost first, so a fallback
    // may be another `theme()`.
    // `theme(colors.red.500)`, the old dotted form, names `--color-red-500`. One that names nothing is no value.
    while let Some(at) = out.rfind("theme(") {
        if at > 0 && out[..at].ends_with(|c: char| c.is_ascii_alphanumeric() || c == '-') {
            break;
        }
        let open = at + 5;
        let end = close_at(&out, open)?;
        let arg = out[open + 1..end].to_string();
        let (name, fallback) = arg
            .split_once(',')
            .map_or((arg.as_str(), None), |(n, f)| (n, Some(f)));
        let name = name.trim();
        let name = match name.strip_prefix("--") {
            Some(n) => n.replace("\\_", "_"),
            None => dotted(name)?,
        };
        let v = crate::custom::token(&name)
            .filter(|v| v != "initial")
            .or_else(|| fallback.map(|f| f.trim().trim_start_matches('_').to_string()))?;
        out.replace_range(at..=end, &v);
    }
    // A `)` that closes nothing is dropped, as Tailwind's value parser drops it.
    let mut depth = 0;
    out.retain(|c| match c {
        '(' => {
            depth += 1;
            true
        }
        ')' if depth == 0 => false,
        ')' => {
            depth -= 1;
            true
        }
        _ => true,
    });
    Some(out)
}

/// Returns the token a theme path means: `colors.red.500` and `colors.red[500]` are `color-red-500`.
fn dotted(path: &str) -> Option<String> {
    let path = path.replace('[', ".").replace(']', "");
    let mut parts = path.split('.').filter(|p| !p.is_empty());
    let ns = match parts.next()? {
        "colors" => "color",
        "borderRadius" => "radius",
        "fontSize" => "text",
        "fontFamily" => "font",
        "screens" => "breakpoint",
        other => other,
    };
    Some(
        std::iter::once(ns)
            .chain(parts)
            .collect::<Vec<_>>()
            .join("-"),
    )
}

fn close_at(s: &str, open: usize) -> Option<usize> {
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

/// Tailwind's type hints: the words that may open an arbitrary value to say
/// what it is, when the value alone cannot (`var(--x)` is anything).
const HINTS: &[&str] = &[
    "length",
    "color",
    "family-name",
    "number",
    "integer",
    "percentage",
    "image",
    "url",
    "position",
    "size",
    "bg-size",
    "line-width",
    "absolute-size",
    "relative-size",
    "shadow",
    "angle",
    "ratio",
    "any",
    "generic-name",
];

/// Splits an arbitrary value into its hint and the value after it: `length:var(--x)` gives `("length", "var(--x)")`.
/// Only Tailwind's own words count, so a value that merely holds a colon (`content-['a:b']`) is left whole.
pub fn hint_of(inner: &str) -> Option<(&str, &str)> {
    let (hint, rest) = inner.split_once(':')?;
    HINTS.contains(&hint).then_some((hint, rest))
}

/// Returns the hint of a bracketed value, if it has one: `[color:var(--x)]` gives `color`.
pub fn hint(value: &str) -> Option<&str> {
    hint_of(bracketed(modifier(value).0)?).map(|(h, _)| h)
}

/// Returns what is inside one pair of brackets: `[a]`, but not `[a]/[b]`, `[]` or `[a]]`.
fn bracketed(value: &str) -> Option<&str> {
    // `(--x)` is `[var(--x)]`, as Tailwind 4 writes it.
    if let Some(inner) = value.strip_prefix('(').and_then(|v| v.strip_suffix(')')) {
        let var = hint_of(inner).map_or(inner, |(_, rest)| rest);
        let name = var.strip_prefix("--")?;
        return (!name.is_empty()
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'))
        .then_some(inner);
    }
    let inner = value.strip_prefix('[')?.strip_suffix(']')?;
    let mut depth = 0i32;
    for b in inner.bytes() {
        match b {
            b'[' => depth += 1,
            b']' => depth -= 1,
            _ => {}
        }
        if depth < 0 {
            return None;
        }
    }
    (depth == 0 && !inner.trim().is_empty()).then_some(inner)
}

/// Returns whether a bracketed value is a colour: hinted so, written as one, or (as Tailwind 4 decides for a bare
/// custom property) `var(…)`.
pub fn arbitrary_is_color(value: &str) -> bool {
    match hint(value) {
        Some(h) => h == "color",
        None => arbitrary(modifier(value).0).is_some_and(|v| {
            v.starts_with('#')
                || v.starts_with("rgb")
                || v.starts_with("hsl")
                || v.starts_with("oklch")
                || v.starts_with("oklab")
                || v.starts_with("lab(")
                || v.starts_with("lch(")
                || v.starts_with("color-mix(")
                || v.starts_with("light-dark(")
                || v.starts_with("var(")
                || v.eq_ignore_ascii_case("currentColor")
                || v == "transparent"
                || NAMED_COLORS
                    .binary_search(&v.to_ascii_lowercase().as_str())
                    .is_ok()
        }),
    }
}

/// CSS's named colours, sorted: `outline-[black]` is a colour, not a width.
const NAMED_COLORS: &[&str] = &[
    "aliceblue",
    "antiquewhite",
    "aqua",
    "aquamarine",
    "azure",
    "beige",
    "bisque",
    "black",
    "blanchedalmond",
    "blue",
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
    "fuchsia",
    "gainsboro",
    "ghostwhite",
    "gold",
    "goldenrod",
    "gray",
    "green",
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
    "lime",
    "limegreen",
    "linen",
    "magenta",
    "maroon",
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
    "navy",
    "oldlace",
    "olive",
    "olivedrab",
    "orange",
    "orangered",
    "orchid",
    "palegoldenrod",
    "palegreen",
    "paleturquoise",
    "palevioletred",
    "papayawhip",
    "peru",
    "pink",
    "plum",
    "powderblue",
    "purple",
    "rebeccapurple",
    "red",
    "rosybrown",
    "royalblue",
    "saddlebrown",
    "salmon",
    "sandybrown",
    "seagreen",
    "seashell",
    "sienna",
    "silver",
    "skyblue",
    "slateblue",
    "slategray",
    "slategrey",
    "snow",
    "springgreen",
    "steelblue",
    "tan",
    "teal",
    "thistle",
    "tomato",
    "turquoise",
    "violet",
    "wheat",
    "white",
    "whitesmoke",
    "yellow",
    "yellowgreen",
];

/// Returns whether a bracketed value is an image: hinted `image:` or `url:`, or written as `url(…)` or one of the
/// gradient functions.
pub fn arbitrary_is_image(value: &str) -> bool {
    match hint(value) {
        Some(h) => h == "image" || h == "url",
        None => arbitrary(modifier(value).0).is_some_and(|v| {
            v.starts_with("url(")
                || v.starts_with("image(")
                || v.starts_with("image-set(")
                || v.starts_with("cross-fade(")
                || [
                    "linear-",
                    "radial-",
                    "conic-",
                    "repeating-linear-",
                    "repeating-radial-",
                    "repeating-conic-",
                ]
                .iter()
                .any(|p| v.starts_with(p) && v.contains("gradient("))
        }),
    }
}

/// Puts the spaces back around `+` and `-` inside a math function.
///
/// CSS requires them: `calc(100%-2px)` is not a shorter way of writing
/// `calc(100% - 2px)`, it is invalid, and a declaration containing it is
/// dropped in silence. Tailwind's arbitrary values are written without them
/// because a class attribute is separated by spaces —
/// `translate-x-[calc(100%-2px)]` is what component kits ship, and it is what moves
/// the knob of a switch.
///
/// Only `+` and `-`: `*` and `/` are legal without spaces, and adding them
/// would be gratuitous. A `-` is left alone when it begins a custom property
/// (`--radius`), when it follows another operator or an opening bracket
/// (a negative number), and when it is part of an identifier like `e-5`.
fn space_math(input: &str) -> String {
    if !input.starts_with('(')
        && !input.contains("calc(")
        && !input.contains("min(")
        && !input.contains("max(")
        && !input.contains("clamp(")
    {
        return input.to_string();
    }
    let chars: Vec<char> = input.chars().collect();
    let mut out = String::with_capacity(input.len() + 8);
    for (i, &c) in chars.iter().enumerate() {
        let before = out.chars().last();
        let after = chars.get(i + 1).copied();
        // A number, a percentage, a closing bracket or a unit after a number
        // (`100svh`, `5.5rem`) is the end of an operand. A letter otherwise is
        // not: the dash in `--cell-size` is part of a name, and spacing it out
        // invents a property nobody declared.
        let operand_before = matches!(before, Some(b) if b.is_ascii_digit()
            || b == '%' || b == ')')
            || ends_with_unit(&out);
        let operand_after = matches!(after, Some(a) if a.is_ascii_alphanumeric()
            || a == '(' || a == '.' || a == '-');
        if (c == '+' || c == '-') && operand_before && operand_after && after != Some('-') {
            out.push(' ');
            out.push(c);
            out.push(' ');
        } else {
            out.push(c);
        }
    }
    out
}

/// Returns whether `text` ends in a number followed by a unit: `100svh`, `2.5rem`.
fn ends_with_unit(text: &str) -> bool {
    let letters = text
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_alphabetic())
        .count();
    if letters == 0 {
        return false;
    }
    let rest = &text[..text.len() - letters];
    rest.ends_with(|c: char| c.is_ascii_digit())
}

/// Turns underscores into spaces, as Tailwind does, except in `url(…)` and in the first argument of `var()` and
/// `theme()`, which are names.
fn unescape_underscores(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '(' {
            let keep = if out.ends_with("url") {
                Some(false)
            } else if out.ends_with("var") || out.ends_with("theme") {
                Some(true)
            } else {
                None
            };
            out.push(c);
            if let Some(name_only) = keep {
                let mut depth = 1;
                while let Some(&n) = chars.peek() {
                    if n == '(' {
                        depth += 1;
                    } else if n == ')' {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    } else if name_only && depth == 1 && n == ',' {
                        break;
                    }
                    chars.next();
                    if n == '\\' && chars.peek() == Some(&'_') {
                        continue;
                    }
                    out.push(n);
                }
            }
            continue;
        }
        match c {
            '\\' if chars.peek() == Some(&'_') => {
                out.push('_');
                chars.next();
            }
            '_' => out.push(' '),
            other => out.push(other),
        }
    }
    out
}

/// Returns a font size with the line height Tailwind pairs it with, so a `text-sm` needs no `leading-` beside it.
pub fn font_size(value: &str) -> Option<(&'static str, &'static str)> {
    Some(match value {
        "xs" => ("0.75rem", "1rem"),
        "sm" => ("0.875rem", "1.25rem"),
        "base" => ("1rem", "1.5rem"),
        "lg" => ("1.125rem", "1.75rem"),
        "xl" => ("1.25rem", "1.75rem"),
        "2xl" => ("1.5rem", "2rem"),
        "3xl" => ("1.875rem", "2.25rem"),
        "4xl" => ("2.25rem", "2.5rem"),
        "5xl" => ("3rem", "1"),
        "6xl" => ("3.75rem", "1"),
        "7xl" => ("4.5rem", "1"),
        "8xl" => ("6rem", "1"),
        "9xl" => ("8rem", "1"),
        _ => return None,
    })
}

/// Returns the radius `rounded-{value}` sets.
pub fn radius(value: &str) -> Option<String> {
    // A size of the app's theme first: `--radius-sm`.
    if !value.is_empty()
        && let Some(v) = super::custom::var("radius", value)
    {
        return Some(v);
    }
    Some(
        match value {
            // Tailwind's scale; the kit's, tied to `--radius`, is Sluurp's theme (`custom::SLUURP`).
            "none" => "0px",
            "" => {
                return Some(
                    super::custom::theme_value("radius").unwrap_or_else(|| "0.25rem".into()),
                );
            }
            "xs" => "0.125rem",
            "sm" => "0.25rem",
            "md" => "0.375rem",
            "lg" => "0.5rem",
            "xl" => "0.75rem",
            "2xl" => "1rem",
            "3xl" => "1.5rem",
            "4xl" => "2rem",
            "full" => "9999px",
            "inherit" => "inherit",
            _ => return super::custom::var("radius", value).or_else(|| arbitrary(value)),
        }
        .to_string(),
    )
}

/// Returns the shadow `shadow-{value}` sets.
pub fn shadow(value: &str) -> Option<&'static str> {
    Some(match value {
        "2xs" => "0 1px rgb(0 0 0 / 0.05)",
        "xs" => "0 1px 2px 0 rgb(0 0 0 / 0.05)",
        "sm" => "0 1px 3px 0 rgb(0 0 0 / 0.1), 0 1px 2px -1px rgb(0 0 0 / 0.1)",
        "" => "0 1px 3px 0 rgb(0 0 0 / 0.1), 0 1px 2px -1px rgb(0 0 0 / 0.1)",
        "md" => "0 4px 6px -1px rgb(0 0 0 / 0.1), 0 2px 4px -2px rgb(0 0 0 / 0.1)",
        "lg" => "0 10px 15px -3px rgb(0 0 0 / 0.1), 0 4px 6px -4px rgb(0 0 0 / 0.1)",
        "xl" => "0 20px 25px -5px rgb(0 0 0 / 0.1), 0 8px 10px -6px rgb(0 0 0 / 0.1)",
        "2xl" => "0 25px 50px -12px rgb(0 0 0 / 0.25)",
        "inner" => "inset 0 2px 4px 0 rgb(0 0 0 / 0.05)",
        "none" => "0 0 #0000",
        _ => return None,
    })
}

/// Returns the weight `font-{value}` sets.
pub fn font_weight(value: &str) -> Option<&'static str> {
    Some(match value {
        "thin" => "100",
        "extralight" => "200",
        "light" => "300",
        "normal" => "400",
        "medium" => "500",
        "semibold" => "600",
        "bold" => "700",
        "extrabold" => "800",
        "black" => "900",
        _ => return None,
    })
}

/// Returns the letter spacing `tracking-{value}` sets.
pub fn tracking(value: &str) -> Option<&'static str> {
    Some(match value {
        "tighter" => "-0.05em",
        "tight" => "-0.025em",
        "normal" => "0em",
        "wide" => "0.025em",
        "wider" => "0.05em",
        "widest" => "0.1em",
        _ => return None,
    })
}

/// Returns the line height `leading-{value}` sets.
pub fn leading(value: &str) -> Option<String> {
    if let Some(v) = super::custom::var("leading", value) {
        return Some(v);
    }
    Some(
        match value {
            "none" => "1",
            "tight" => "1.25",
            "snug" => "1.375",
            "normal" => "1.5",
            "relaxed" => "1.625",
            "loose" => "2",
            // The app's own (`--leading-m` in `@theme`), then a length.
            _ => {
                return super::custom::var("leading", value)
                    .or_else(|| arbitrary(value))
                    .or_else(|| spacing(value));
            }
        }
        .to_string(),
    )
}

/// Returns the timing function `ease-{value}` sets.
pub fn ease(value: &str) -> Option<&'static str> {
    Some(match value {
        "linear" => "linear",
        "in" => "cubic-bezier(0.4, 0, 1, 1)",
        "out" => "cubic-bezier(0, 0, 0.2, 1)",
        "in-out" => "cubic-bezier(0.4, 0, 0.2, 1)",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An opacity on a colour written out is kept: `[#e4572e]/10` is a tint, not the colour whole (a pill
    /// meant to be pale orange was solid orange behind orange text).
    #[test]
    fn arbitrary_colour_keeps_its_opacity() {
        assert_eq!(
            color("[#e4572e]/10").unwrap(),
            "color-mix(in oklab, #e4572e 10%, transparent)"
        );
        assert_eq!(color("[#e4572e]").unwrap(), "#e4572e");
    }

    /// `calc(100%-2px)` is not a compact way of writing a subtraction, it is
    /// invalid CSS, and the declaration holding it is dropped without a word
    /// — which showed up as the knob of a switch that would not move.
    #[test]
    fn arbitrary_math_gets_its_spaces_back() {
        assert_eq!(arbitrary("[calc(100%-2px)]").unwrap(), "calc(100% - 2px)");
        assert_eq!(arbitrary("[calc(100%+1rem)]").unwrap(), "calc(100% + 1rem)");
        assert_eq!(
            arbitrary("[calc(var(--radius)-2px)]").unwrap(),
            "calc(var(--radius) - 2px)",
        );
        // A unit ends an operand as a digit does: this was dropped whole, and
        // a chat that should have filled the screen was as tall as its text.
        assert_eq!(
            arbitrary("[calc(100svh-5.5rem)]").unwrap(),
            "calc(100svh - 5.5rem)",
        );
        assert_eq!(arbitrary("[calc(2rem+1px)]").unwrap(), "calc(2rem + 1px)");
        // A custom property keeps its double dash.
        assert_eq!(
            arbitrary("[calc(var(--cell-size)*2)]").unwrap(),
            "calc(var(--cell-size)*2)"
        );
        assert_eq!(
            arbitrary("[calc(var(--sidebar-width-icon)+1rem)]").unwrap(),
            "calc(var(--sidebar-width-icon) + 1rem)"
        );
        // A negative number after an operator is not a subtraction.
        assert_eq!(arbitrary("[calc(100%*-1)]").unwrap(), "calc(100%*-1)");
        // Nothing outside a math function is touched: a hyphenated word is a
        // word, and a negative length is a length.
        assert_eq!(arbitrary("[-2px]").unwrap(), "-2px");
        assert_eq!(
            arbitrary("[var(--sidebar-width)]").unwrap(),
            "var(--sidebar-width)"
        );
    }

    #[test]
    fn the_spacing_scale_is_quarter_rem_steps() {
        assert_eq!(spacing("4").unwrap(), "1rem");
        assert_eq!(spacing("1.5").unwrap(), "0.375rem");
        assert_eq!(spacing("0").unwrap(), "0px");
        assert_eq!(spacing("px").unwrap(), "1px");
        assert_eq!(spacing("full").unwrap(), "100%");
    }

    #[test]
    fn a_fraction_is_a_percentage() {
        assert_eq!(spacing("1/2").unwrap(), "50%");
        assert_eq!(spacing("3/4").unwrap(), "75%");
        // Not a division by zero, and not a panic.
        assert_eq!(spacing("1/0"), None);
    }

    #[test]
    fn a_token_colour_keeps_its_variable() {
        // The whole point: one stylesheet, two themes, no literals.
        assert_eq!(color("primary").unwrap(), "var(--primary)");
        assert_eq!(
            color("primary/90").unwrap(),
            "color-mix(in oklab, var(--primary) 90%, transparent)"
        );
    }

    #[test]
    fn a_literal_colour_can_still_be_made_translucent() {
        assert_eq!(color("black").unwrap(), "#000");
        assert_eq!(
            color("black/80").unwrap(),
            "color-mix(in oklab, #000 80%, transparent)"
        );
        // Applying an alpha to `transparent` is meaningless, so it is left.
        assert_eq!(color("transparent/50").unwrap(), "transparent");
    }

    #[test]
    fn an_alpha_can_be_a_custom_property_or_arbitrary() {
        assert_eq!(
            color("black/(--my-alpha)").unwrap(),
            "color-mix(in oklab, #000 var(--my-alpha), transparent)"
        );
        assert_eq!(
            color("black/[.3]").unwrap(),
            "color-mix(in oklab, #000 30%, transparent)"
        );
    }

    #[test]
    fn an_arbitrary_value_understands_its_shorthands() {
        assert_eq!(arbitrary("[10px]").unwrap(), "10px");
        // The bare-custom-property shorthand, which component kits use everywhere
        // for the values Radix measures at runtime.
        assert_eq!(arbitrary("[--cell-size]").unwrap(), "var(--cell-size)");
        assert_eq!(
            arbitrary("[var(--radix-select-trigger-height)]").unwrap(),
            "var(--radix-select-trigger-height)"
        );
        // A class attribute cannot hold a space, so `_` stands for one.
        assert_eq!(
            arbitrary("[calc(100%_-_1rem)]").unwrap(),
            "calc(100% - 1rem)"
        );
        // And an escaped underscore is a real one.
        assert_eq!(arbitrary("[--my\\_var]").unwrap(), "var(--my_var)");
        assert_eq!(arbitrary("10px"), None);
    }
}
