//! Tailwind v4's newer utilities: text shadows, masks, inset shadows and
//! rings, 3D transforms, radial and conic gradients, colour schemes and
//! `wrap-*`. Tried after the main table, which knows none of these names.

use super::theme::{arbitrary, color};
use super::utilities::{Decl, Group};

pub const FAMILIES: &[&str] = &[
    "text-shadow",
    "inset-shadow",
    "inset-ring",
    "mask-t-from",
    "mask-t-to",
    "mask-r-from",
    "mask-r-to",
    "mask-b-from",
    "mask-b-to",
    "mask-l-from",
    "mask-l-to",
    "mask-x-from",
    "mask-x-to",
    "mask-y-from",
    "mask-y-to",
    "mask-radial-from",
    "mask-radial-to",
    "mask-radial-at",
    "mask-radial",
    "mask-linear-from",
    "mask-linear-to",
    "mask-linear",
    "mask-conic-from",
    "mask-conic-to",
    "mask-conic",
    "mask-clip",
    "mask-origin",
    "scrollbar-gutter",
    "scrollbar-thumb",
    "scrollbar-track",
    "scrollbar",
    "mask-type",
    "mask-position",
    "mask-size",
    "mask",
    "rotate-x",
    "rotate-y",
    "rotate-z",
    "translate-z",
    "scale-z",
    "perspective-origin",
    "perspective",
    "zoom",
    "transform",
    "backface",
    "bg-radial",
    "bg-conic",
    "bg-linear",
    "scheme",
    "wrap",
    // Typography
    "italic",
    "not-italic",
    "overline",
    "subpixel-antialiased",
    "normal-nums",
    "ordinal",
    "slashed-zero",
    "lining-nums",
    "oldstyle-nums",
    "proportional-nums",
    "tabular-nums",
    "diagonal-fractions",
    "stacked-fractions",
    "font-stretch",
    "indent",
    "hyphens",
    "break-normal",
    "break-keep",
    "list-image",
    // Layout
    "float",
    "clear",
    "isolation",
    "overscroll-x",
    "overscroll-y",
    "overscroll",
    "box-decoration",
    "break-before",
    "break-after",
    "break-inside",
    "flex-wrap-reverse",
    // Grid
    "grid-flow",
    "auto-cols",
    "auto-rows",
    "col",
    "row",
    // Backgrounds
    "bg-origin",
    "bg-size",
    "bg-position",
    "bg-blend",
    // Borders: the logical corners
    "rounded-ss",
    "rounded-se",
    "rounded-es",
    "rounded-ee",
    "rounded-s",
    "rounded-e",
    // Filters
    "hue-rotate",
    "sepia",
    "drop-shadow",
    "filter",
    "backdrop-brightness",
    "backdrop-contrast",
    "backdrop-grayscale",
    "backdrop-hue-rotate",
    "backdrop-invert",
    "backdrop-opacity",
    "backdrop-saturate",
    "backdrop-sepia",
    "backdrop-filter",
    // Transforms
    "scale-x",
    "scale-y",
    "skew-x",
    "skew-y",
    "skew",
    // Interactivity and others
    "will-change",
    "scroll",
    "forced-color-adjust",
];

/// Resolves Tailwind 4's container scale: `w-xl`, `basis-3xs`, `columns-2xs`.
pub fn container(value: &str) -> Option<String> {
    if let Some(v) = super::custom::var("container", value) {
        return Some(v);
    }
    Some(
        match value {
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
        .into(),
    )
}

/// The filters, each its own custom property, composed as Tailwind 4 does.
pub const FILTER: &str = "var(--tw-blur, ) var(--tw-brightness, ) var(--tw-contrast, ) \
     var(--tw-grayscale, ) var(--tw-hue-rotate, ) var(--tw-invert, ) var(--tw-saturate, ) \
     var(--tw-sepia, ) var(--tw-drop-shadow, )";
pub const BACKDROP: &str = "var(--tw-backdrop-blur, ) var(--tw-backdrop-brightness, ) \
     var(--tw-backdrop-contrast, ) var(--tw-backdrop-grayscale, ) var(--tw-backdrop-hue-rotate, ) \
     var(--tw-backdrop-invert, ) var(--tw-backdrop-opacity, ) var(--tw-backdrop-saturate, ) \
     var(--tw-backdrop-sepia, )";

/// The numeric variants compose, each its own custom property.
const NUMERIC: &str = "var(--tw-ordinal,) var(--tw-slashed-zero,) var(--tw-numeric-figure,) \
     var(--tw-numeric-spacing,) var(--tw-numeric-fraction,)";

fn numeric(property: &str, value: &str) -> Option<(Vec<Decl>, Group)> {
    Some((
        vec![
            (property.to_string(), value.to_string()),
            ("font-variant-numeric".into(), NUMERIC.into()),
        ],
        super::utilities::leak_group(property.trim_start_matches("--tw-").to_string()),
    ))
}

/// Returns a filter's percentage: `sepia` is 100%, `sepia-50` half.
fn amount(value: &str) -> Option<String> {
    if value.is_empty() {
        return Some("100%".into());
    }
    arbitrary(value).or_else(|| super::theme::integer(value).map(|_| format!("{value}%")))
}

fn composed(
    var: &str,
    function: String,
    property: &str,
    all: &str,
    group: Group,
) -> Option<(Vec<Decl>, Group)> {
    Some((
        vec![
            (var.to_string(), function),
            (property.to_string(), all.to_string()),
        ],
        group,
    ))
}

/// Returns the four logical radii a `rounded-s` or `rounded-ee` sets.
fn logical_corners(value: &str, corners: &[&str], group: Group) -> Option<(Vec<Decl>, Group)> {
    let r = super::theme::radius(value)?;
    Some((
        corners
            .iter()
            .map(|c| (format!("border-{c}-radius"), r.clone()))
            .collect(),
        group,
    ))
}

fn one(property: &str, value: String, group: Group) -> Option<(Vec<Decl>, Group)> {
    Some((vec![(property.to_string(), value)], group))
}

pub(crate) fn angle(value: &str, negative: bool) -> Option<String> {
    let v =
        arbitrary(value).or_else(|| super::theme::integer(value).map(|_| format!("{value}deg")))?;
    Some(if negative {
        format!("calc({v} * -1)")
    } else {
        v
    })
}

/// The transform: each part a function in its own custom property, so they
/// compose, and an unset one is nothing (no identity functions, no layer).
pub const TRANSFORM: &str = "var(--tw-rotate-x,) var(--tw-rotate-y,) var(--tw-rotate-z,) var(--tw-skew-x,) var(--tw-skew-y,)";

fn transform(property: &str, value: String, group: Group) -> Option<(Vec<Decl>, Group)> {
    Some((
        vec![
            (property.to_string(), value),
            ("transform".into(), TRANSFORM.into()),
        ],
        group,
    ))
}

/// Returns the three mask layers, intersected.
fn mask_layers() -> Vec<Decl> {
    vec![
        (
            "mask-image".into(),
            "var(--tw-mask-linear), var(--tw-mask-radial), var(--tw-mask-conic)".into(),
        ),
        ("mask-composite".into(), "intersect".into()),
    ]
}

/// Where a mask's gradient stops, or its colour there.
enum MaskStop {
    At(String),
    Colour(String),
}

impl MaskStop {
    fn decl(&self, prefix: &str) -> Decl {
        match self {
            MaskStop::At(v) => (format!("{prefix}-position"), v.clone()),
            MaskStop::Colour(c) => (format!("{prefix}-color"), c.clone()),
        }
    }
}

/// Parses a mask stop: `50%`, a spacing step, `[3rem]`, or a colour (`mask-b-from-50%`, `mask-b-from-red-500`).
fn mask_stop(value: &str) -> Option<MaskStop> {
    if let Some(p) = value.strip_suffix('%') {
        return super::theme::integer(p).map(|_| MaskStop::At(value.to_string()));
    }
    if super::theme::number(value).is_some() {
        return super::theme::spacing(value).map(MaskStop::At);
    }
    if let Some(a) = arbitrary(value) {
        // A bare variable is a position here.
        if super::theme::arbitrary_is_color(value)
            && (super::theme::hint(value).is_some() || !a.starts_with("var("))
        {
            return Some(MaskStop::Colour(color(value)?));
        }
        return (!a.starts_with('-')).then_some(MaskStop::At(a));
    }
    color(value).map(MaskStop::Colour)
}

pub fn resolve(family: &str, value: &str, negative: bool) -> Option<(Vec<Decl>, Group)> {
    match family {
        // ------------------------------------------------- text shadow
        "text-shadow" => {
            let (size, alpha) = super::theme::modifier(value);
            if size == "none" && alpha.is_none() {
                return one("text-shadow", "none".into(), "text-shadow");
            }
            let name = if size.is_empty() {
                "text-shadow".to_string()
            } else {
                format!("text-shadow-{size}")
            };
            let shadow = super::custom::token(&name)
                .or_else(|| {
                    Some(
                        match size {
                            "2xs" => "0px 1px 0px rgb(0 0 0 / 0.15)",
                            "xs" => "0px 1px 1px rgb(0 0 0 / 0.2)",
                            "sm" => "0px 1px 0px rgb(0 0 0 / 0.075), 0px 1px 1px rgb(0 0 0 / 0.075), 0px 2px 2px rgb(0 0 0 / 0.075)",
                            "md" => "0px 1px 1px rgb(0 0 0 / 0.1), 0px 1px 2px rgb(0 0 0 / 0.1), 0px 2px 4px rgb(0 0 0 / 0.1)",
                            "lg" => "0px 1px 2px rgb(0 0 0 / 0.1), 0px 3px 2px rgb(0 0 0 / 0.1), 0px 4px 8px rgb(0 0 0 / 0.1)",
                            _ => return None,
                        }
                        .to_string(),
                    )
                })
                .or_else(|| arbitrary(size).filter(|_| super::theme::hint(size) != Some("color") && (!super::theme::arbitrary_is_color(size) || arbitrary(size).is_some_and(|v| v.starts_with("var(")))));
            let Some(shadow) = shadow else {
                return super::utilities::shadow_color("text-shadow", value, "text-shadow-color");
            };
            let mut decls = Vec::new();
            if let Some(a) = alpha {
                decls.push((
                    "--tw-text-shadow-alpha".into(),
                    super::theme::number(a)
                        .map(|n| format!("{}%", super::theme::trim(n)))
                        .or_else(|| arbitrary(a))?,
                ));
            }
            decls.push((
                "text-shadow".into(),
                super::utilities::coloured_shadow(&shadow, "text-shadow", alpha)?,
            ));
            Some((decls, "text-shadow"))
        }

        // ------------------------------------------- inset shadow and ring
        "inset-shadow" => {
            let (size, alpha) = super::theme::modifier(value);
            let name = if size.is_empty() {
                "inset-shadow".to_string()
            } else {
                format!("inset-shadow-{size}")
            };
            let shadow = super::custom::token(&name).or_else(|| {
                Some(
                    match size {
                        "none" => "inset 0 0 #0000",
                        "2xs" => "inset 0 1px rgb(0 0 0 / 0.05)",
                        "xs" => "inset 0 1px 1px rgb(0 0 0 / 0.05)",
                        "sm" => "inset 0 2px 4px rgb(0 0 0 / 0.05)",
                        v if arbitrary(v).is_some()
                            && super::theme::hint(v) != Some("color")
                            && (!super::theme::arbitrary_is_color(v)
                                || arbitrary(v).is_some_and(|a| a.starts_with("var("))) =>
                        {
                            return arbitrary(v);
                        }
                        _ => return None,
                    }
                    .to_string(),
                )
            });
            match shadow {
                Some(s) => {
                    // An inset shadow is inset, whatever its value says.
                    let s = super::theme::split_top(&s, ',')
                        .iter()
                        .map(|l| {
                            if l.starts_with("inset") {
                                l.clone()
                            } else {
                                format!("inset {l}")
                            }
                        })
                        .collect::<Vec<_>>()
                        .join(", ");
                    let mut out = super::utilities::coloured_shadow(&s, "inset-shadow", alpha);
                    if s == "inset 0 0 #0000" {
                        out = Some(s);
                    }
                    let mut decls = Vec::new();
                    if let Some(a) = alpha {
                        decls.push((
                            "--tw-inset-shadow-alpha".into(),
                            super::theme::number(a)
                                .map(|n| format!("{}%", super::theme::trim(n)))
                                .or_else(|| arbitrary(a))?,
                        ));
                    }
                    decls.push(("--tw-inset-shadow".into(), out?));
                    decls.push(("box-shadow".into(), super::utilities::BOX_SHADOW.into()));
                    Some((decls, "inset-shadow"))
                }
                None => super::utilities::shadow_color("inset-shadow", value, "inset-shadow-color"),
            }
        }
        "inset-ring" if super::utilities::is_width(value) => {
            let width = if value.is_empty() {
                "1px".to_string()
            } else {
                arbitrary(value).unwrap_or_else(|| format!("{value}px"))
            };
            Some((
                vec![
                    (
                        "--tw-inset-ring-shadow".into(),
                        format!("inset 0 0 0 {width} var(--tw-inset-ring-color, currentcolor)"),
                    ),
                    ("box-shadow".into(), super::utilities::BOX_SHADOW.into()),
                ],
                "inset-ring-w",
            ))
        }
        "inset-ring" => one("--tw-inset-ring-color", color(value)?, "inset-ring-color"),

        // ------------------------------------------------------- masks
        // As Tailwind 4: three layers (linear, radial, conic) intersected, each
        // all there until a class shapes it; the edges are the linear layer's four.
        "mask" => match value {
            "none" => one("mask-image", "none".into(), "mask-image"),
            // Safari reads the older name.
            "alpha" | "luminance" | "match" => Some((
                vec![
                    (
                        "-webkit-mask-source-type".into(),
                        value.replace("match", "auto"),
                    ),
                    ("mask-mode".into(), value.replace("match", "match-source")),
                ],
                "mask-mode",
            )),
            "no-repeat" | "repeat" | "repeat-x" | "repeat-y" | "repeat-space" | "repeat-round" => {
                one(
                    "mask-repeat",
                    value
                        .replace("repeat-space", "space")
                        .replace("repeat-round", "round"),
                    "mask-repeat",
                )
            }
            "cover" | "contain" | "auto" => one("mask-size", value.into(), "mask-size"),
            "add" | "subtract" | "intersect" | "exclude" => {
                one("mask-composite", value.into(), "mask-composite")
            }
            "center" | "top" | "bottom" | "left" | "right" | "top-left" | "top-right"
            | "bottom-left" | "bottom-right" => {
                one("mask-position", value.replace('-', " "), "mask-position")
            }
            "no-clip" => one("mask-clip", "no-clip".into(), "mask-clip"),
            "circle" | "ellipse" => {
                one("--tw-mask-radial-shape", value.into(), "mask-radial-shape")
            }
            // A written value is a size, a position, or an image, as for `bg-[…]`.
            v => {
                let a = arbitrary(v)?;
                let hint = super::theme::hint(v);
                let length = |w: &str| {
                    w.parse::<f64>().is_ok()
                        || ["%", "px", "rem", "em"].iter().any(|u| w.ends_with(u))
                };
                if matches!(hint, Some("size" | "length" | "bg-size"))
                    || (hint.is_none() && matches!(a.as_str(), "cover" | "contain" | "auto"))
                {
                    one("mask-size", a, "mask-size")
                } else if hint == Some("position") || (hint.is_none() && a.split(' ').all(length)) {
                    one("mask-position", a, "mask-position")
                } else {
                    one("mask-image", a, "mask-image")
                }
            }
        },
        // ---------------------------------------------------- scrollbars
        "scrollbar" if matches!(value, "auto" | "thin" | "none") => {
            one("scrollbar-width", value.into(), "scrollbar-width")
        }
        "scrollbar-gutter" => one(
            "scrollbar-gutter",
            match value {
                "auto" | "stable" => value.to_string(),
                "both" => "stable both-edges".into(),
                _ => return None,
            },
            "scrollbar-gutter",
        ),
        "scrollbar-thumb" | "scrollbar-track" => Some((
            vec![
                (format!("--tw-{family}"), color(value)?),
                (
                    "scrollbar-color".into(),
                    "var(--tw-scrollbar-thumb) var(--tw-scrollbar-track)".into(),
                ),
            ],
            if family == "scrollbar-thumb" {
                "scrollbar-thumb"
            } else {
                "scrollbar-track"
            },
        )),
        "mask-clip" | "mask-origin" => {
            let v = match value {
                "border" | "padding" | "content" | "fill" | "stroke" | "view" => {
                    format!("{value}-box")
                }
                _ => return None,
            };
            one(
                family,
                v,
                if family == "mask-clip" {
                    "mask-clip"
                } else {
                    "mask-origin"
                },
            )
        }
        "mask-type" if matches!(value, "alpha" | "luminance") => {
            one("mask-type", value.into(), "mask-type")
        }
        "mask-position" => one("mask-position", arbitrary(value)?, "mask-position"),
        "mask-size" => one("mask-size", arbitrary(value)?, "mask-size"),
        "mask-t-from" | "mask-t-to" | "mask-r-from" | "mask-r-to" | "mask-b-from" | "mask-b-to"
        | "mask-l-from" | "mask-l-to" | "mask-x-from" | "mask-x-to" | "mask-y-from"
        | "mask-y-to" => {
            let (side, end) = family.trim_start_matches("mask-").split_once('-')?;
            let sides: &[&str] = match side {
                "t" => &["top"],
                "b" => &["bottom"],
                "l" => &["left"],
                "r" => &["right"],
                "x" => &["left", "right"],
                "y" => &["top", "bottom"],
                _ => return None,
            };
            let stop = mask_stop(value)?;
            let mut decls = mask_layers();
            decls.push(("--tw-mask-linear".into(), "var(--tw-mask-left), var(--tw-mask-right), var(--tw-mask-bottom), var(--tw-mask-top)".into()));
            for s in sides {
                decls.push((
                    format!("--tw-mask-{s}"),
                    format!("linear-gradient(to {s}, var(--tw-mask-{s}-from-color) var(--tw-mask-{s}-from-position), var(--tw-mask-{s}-to-color) var(--tw-mask-{s}-to-position))"),
                ));
                decls.push(stop.decl(&format!("--tw-mask-{s}-{end}")));
            }
            Some((
                decls,
                super::utilities::leak_group(format!("mask-{side}-{end}")),
            ))
        }
        "mask-linear" | "mask-conic" => {
            let kind = family.trim_start_matches("mask-");
            let position = match arbitrary(value) {
                Some(a) => {
                    if negative {
                        format!("calc({a} * -1)")
                    } else {
                        a
                    }
                }
                None => {
                    super::theme::integer(value)?;
                    angle(value, negative)?
                }
            };
            let mut decls = mask_layers();
            decls.push((
                format!("--tw-mask-{kind}"),
                format!(
                    "{kind}-gradient(var(--tw-mask-{kind}-stops, var(--tw-mask-{kind}-position)))"
                ),
            ));
            decls.push((format!("--tw-mask-{kind}-position"), position));
            Some((
                decls,
                if kind == "linear" {
                    "mask-linear"
                } else {
                    "mask-conic"
                },
            ))
        }
        "mask-linear-from" | "mask-linear-to" | "mask-conic-from" | "mask-conic-to"
        | "mask-radial-from" | "mask-radial-to" => {
            let (kind, end) = family.trim_start_matches("mask-").split_once('-')?;
            let stop = mask_stop(value)?;
            let first = match kind {
                "linear" => "var(--tw-mask-linear-position)".to_string(),
                "conic" => "from var(--tw-mask-conic-position)".to_string(),
                _ => "var(--tw-mask-radial-shape) var(--tw-mask-radial-size) at var(--tw-mask-radial-position)".to_string(),
            };
            let mut decls = mask_layers();
            decls.push((
                format!("--tw-mask-{kind}-stops"),
                format!("{first}, var(--tw-mask-{kind}-from-color) var(--tw-mask-{kind}-from-position), var(--tw-mask-{kind}-to-color) var(--tw-mask-{kind}-to-position)"),
            ));
            decls.push((
                format!("--tw-mask-{kind}"),
                format!("{kind}-gradient(var(--tw-mask-{kind}-stops))"),
            ));
            decls.push(stop.decl(&format!("--tw-mask-{kind}-{end}")));
            Some((decls, super::utilities::leak_group(family.to_string())))
        }
        "mask-radial" => match value {
            "closest-side" | "closest-corner" | "farthest-side" | "farthest-corner" => {
                one("--tw-mask-radial-size", value.into(), "mask-radial-size")
            }
            v => {
                let a = arbitrary(v)?;
                let mut decls = mask_layers();
                decls.push((
                    "--tw-mask-radial".into(),
                    "radial-gradient(var(--tw-mask-radial-stops, var(--tw-mask-radial-size)))"
                        .into(),
                ));
                decls.push(("--tw-mask-radial-size".into(), a));
                Some((decls, "mask-radial-size"))
            }
        },
        "mask-radial-at" => one(
            "--tw-mask-radial-position",
            match value {
                "center" | "top" | "bottom" | "left" | "right" | "top-left" | "top-right"
                | "bottom-left" | "bottom-right" => value.replace('-', " "),
                v => arbitrary(v)?,
            },
            "mask-radial-position",
        ),

        // ------------------------------------------------ 3D transforms
        "rotate-x" => transform(
            "--tw-rotate-x",
            format!("rotateX({})", angle(value, negative)?),
            "rotate-x",
        ),
        "rotate-y" => transform(
            "--tw-rotate-y",
            format!("rotateY({})", angle(value, negative)?),
            "rotate-y",
        ),
        "rotate-z" => transform(
            "--tw-rotate-z",
            format!("rotateZ({})", angle(value, negative)?),
            "rotate-z",
        ),
        "translate-z" => {
            // A depth has no percentage: no `full`, no fractions.
            let v = arbitrary(value)
                .or_else(|| (value == "px").then(|| "1px".into()))
                .or_else(|| {
                    super::theme::number(value).and_then(|_| super::theme::spacing(value))
                })?;
            let v = if negative {
                format!("calc({v} * -1)")
            } else {
                v
            };
            Some((
                vec![
                    ("--tw-translate-z".into(), v),
                    (
                        "translate".into(),
                        "var(--tw-translate-x, 0) var(--tw-translate-y, 0) var(--tw-translate-z)"
                            .into(),
                    ),
                ],
                "translate-z",
            ))
        }
        "scale-z" => {
            let v = arbitrary(value).or_else(|| {
                super::theme::integer(value).map(|n| format!("{}%", super::theme::trim(n)))
            })?;
            let v = if negative {
                format!("calc({v} * -1)")
            } else {
                v
            };
            Some((
                vec![
                    ("--tw-scale-z".into(), v),
                    (
                        "scale".into(),
                        "var(--tw-scale-x, 1) var(--tw-scale-y, 1) var(--tw-scale-z)".into(),
                    ),
                ],
                "scale-z",
            ))
        }
        "perspective" => one(
            "perspective",
            match value {
                "dramatic" => "100px".into(),
                "near" => "300px".into(),
                "normal" => "500px".into(),
                "midrange" => "800px".into(),
                "distant" => "1200px".into(),
                "none" => "none".into(),
                v => arbitrary(v)?,
            },
            "perspective",
        ),
        "perspective-origin" => one(
            "perspective-origin",
            match value {
                v if super::custom::var("perspective-origin", v).is_some() => {
                    super::custom::var("perspective-origin", v)?
                }
                "center" | "top" | "bottom" | "left" | "right" | "top-left" | "top-right"
                | "bottom-left" | "bottom-right" => value.replace('-', " "),
                v => arbitrary(v)?,
            },
            "perspective-origin",
        ),
        "zoom" => one(
            "zoom",
            match value {
                v if super::theme::integer(v).is_some() => format!("{v}%"),
                v => arbitrary(v)?,
            },
            "zoom",
        ),
        "transform" => match value {
            "" => one("transform", TRANSFORM.into(), "transform"),
            "3d" => one("transform-style", "preserve-3d".into(), "transform-style"),
            "flat" => one("transform-style", "flat".into(), "transform-style"),
            "none" => one("transform", "none".into(), "transform"),
            "gpu" => one(
                "transform",
                format!("translateZ(0) {TRANSFORM}"),
                "transform",
            ),
            "cpu" => one("transform", TRANSFORM.into(), "transform"),
            "content" | "border" | "fill" | "stroke" | "view" => {
                one("transform-box", format!("{value}-box"), "transform-box")
            }
            v => one("transform", arbitrary(v)?, "transform"),
        },
        "backface" if matches!(value, "visible" | "hidden") => {
            one("backface-visibility", value.into(), "backface")
        }

        // --------------------------------------------------- gradients
        // `bg-linear-45`, `bg-radial`, `bg-conic-180`: the same stops as
        // `bg-linear-to-*` (`from-*`, `via-*`, `to-*`), another shape.
        // A written position is the whole of it: `bg-linear-[to_bottom]`, `bg-radial-[at_top]`.
        "bg-linear" | "bg-radial" | "bg-conic"
            if arbitrary(super::theme::modifier(value).0).is_some() =>
        {
            let (value, m) = super::theme::modifier(value);
            // Only an angle turns around: `-bg-linear-[to_bottom]` is nothing.
            let angle_like = |a: &str| {
                ["deg", "rad", "turn", "grad"]
                    .iter()
                    .any(|u| a.ends_with(u))
            };
            if m.is_some()
                || (negative
                    && (family != "bg-linear" || !arbitrary(value).is_some_and(|a| angle_like(&a))))
            {
                return None;
            }
            let v = arbitrary(value)?;
            let v = if negative {
                format!("calc({v} * -1)")
            } else {
                v
            };
            let kind = family.trim_start_matches("bg-");
            Some((
                vec![
                    ("--tw-gradient-position".into(), v.clone()),
                    (
                        "background-image".into(),
                        format!("{kind}-gradient(var(--tw-gradient-stops, {v}))"),
                    ),
                ],
                "bg-image",
            ))
        }
        "bg-linear" => {
            let (value, m) = super::theme::modifier(value);
            super::utilities::linear_gradient(
                super::theme::integer(value).and(angle(value, negative))?,
                m,
                "bg-image",
            )
        }
        "bg-radial" | "bg-conic" => {
            let (value, m) = super::theme::modifier(value);
            let space = super::utilities::interpolation(m)?;
            let position = match (family, value) {
                (_, "") if !negative => space,
                ("bg-conic", v) if super::theme::integer(v).is_some() => {
                    format!("from {} {space}", angle(v, negative)?)
                }
                _ => return None,
            };
            let kind = family.trim_start_matches("bg-");
            Some((
                vec![
                    ("--tw-gradient-position".into(), position),
                    (
                        "background-image".into(),
                        format!("{kind}-gradient(var(--tw-gradient-stops))"),
                    ),
                ],
                "bg-image",
            ))
        }

        // ------------------------------------------------------ others
        "scheme" => one(
            "color-scheme",
            match value {
                "normal" => "normal",
                "dark" => "dark",
                "light" => "light",
                "light-dark" => "light dark",
                "only-dark" => "dark only",
                "only-light" => "light only",
                _ => return None,
            }
            .into(),
            "scheme",
        ),
        "wrap" => one(
            "overflow-wrap",
            match value {
                "anywhere" => "anywhere",
                "break-word" => "break-word",
                "normal" => "normal",
                _ => return None,
            }
            .into(),
            "wrap",
        ),

        // -------------------------------------------------- typography
        "italic" if value.is_empty() => one("font-style", "italic".into(), "font-style"),
        "not-italic" if value.is_empty() => one("font-style", "normal".into(), "font-style"),
        "overline" if value.is_empty() => {
            one("text-decoration-line", "overline".into(), "decoration-line")
        }
        "subpixel-antialiased" if value.is_empty() => Some((
            vec![
                ("-webkit-font-smoothing".into(), "auto".into()),
                ("-moz-osx-font-smoothing".into(), "auto".into()),
            ],
            "font-smoothing",
        )),
        "normal-nums" if value.is_empty() => one(
            "font-variant-numeric",
            "normal".into(),
            "font-variant-numeric",
        ),
        "ordinal" if value.is_empty() => numeric("--tw-ordinal", "ordinal"),
        "slashed-zero" if value.is_empty() => numeric("--tw-slashed-zero", "slashed-zero"),
        "lining-nums" if value.is_empty() => numeric("--tw-numeric-figure", "lining-nums"),
        "oldstyle-nums" if value.is_empty() => numeric("--tw-numeric-figure", "oldstyle-nums"),
        "proportional-nums" if value.is_empty() => {
            numeric("--tw-numeric-spacing", "proportional-nums")
        }
        "tabular-nums" if value.is_empty() => numeric("--tw-numeric-spacing", "tabular-nums"),
        "diagonal-fractions" if value.is_empty() => {
            numeric("--tw-numeric-fraction", "diagonal-fractions")
        }
        "stacked-fractions" if value.is_empty() => {
            numeric("--tw-numeric-fraction", "stacked-fractions")
        }
        "font-stretch" => one(
            "font-stretch",
            match value {
                "ultra-condensed" | "extra-condensed" | "condensed" | "semi-condensed"
                | "normal" | "semi-expanded" | "expanded" | "extra-expanded" | "ultra-expanded" => {
                    value.to_string()
                }
                // Whole percentages a font can stretch to.
                v if v
                    .strip_suffix('%')
                    .and_then(super::theme::integer)
                    .is_some_and(|n| (50.0..=200.0).contains(&n)) =>
                {
                    v.to_string()
                }
                v => arbitrary(v)?,
            },
            "font-stretch",
        ),
        "indent" => {
            let v = arbitrary(value)
                .or_else(|| super::custom::var("text-indent", value))
                .or_else(|| super::theme::spacing(value))?;
            one(
                "text-indent",
                if negative {
                    format!("calc({v} * -1)")
                } else {
                    v
                },
                "indent",
            )
        }
        "hyphens" if matches!(value, "none" | "manual" | "auto") => {
            one("hyphens", value.into(), "hyphens")
        }
        "break-normal" if value.is_empty() => Some((
            vec![
                ("overflow-wrap".into(), "normal".into()),
                ("word-break".into(), "normal".into()),
            ],
            "break",
        )),
        "break-keep" if value.is_empty() => one("word-break", "keep-all".into(), "break"),
        "list-image" => one(
            "list-style-image",
            if value == "none" {
                "none".into()
            } else {
                arbitrary(value)?
            },
            "list-image",
        ),

        // ------------------------------------------------------ layout
        "float" if matches!(value, "right" | "left" | "start" | "end" | "none") => one(
            "float",
            value
                .replace("start", "inline-start")
                .replace("end", "inline-end"),
            "float",
        ),
        "clear" if matches!(value, "left" | "right" | "both" | "none" | "start" | "end") => one(
            "clear",
            value
                .replace("start", "inline-start")
                .replace("end", "inline-end"),
            "clear",
        ),
        "isolation" if value == "auto" => one("isolation", "auto".into(), "isolation"),
        "overscroll" | "overscroll-x" | "overscroll-y"
            if matches!(value, "auto" | "contain" | "none") =>
        {
            let property = format!(
                "overscroll-behavior{}",
                family.trim_start_matches("overscroll")
            );
            one(
                &property,
                value.into(),
                super::utilities::leak_group(family.to_string()),
            )
        }
        "box-decoration" if matches!(value, "clone" | "slice") => {
            one("box-decoration-break", value.into(), "box-decoration")
        }
        "break-before" | "break-after" => one(
            family,
            match value {
                "auto" | "avoid" | "all" | "avoid-page" | "page" | "left" | "right" | "column" => {
                    value
                }
                _ => return None,
            }
            .into(),
            super::utilities::leak_group(family.to_string()),
        ),
        "break-inside" if matches!(value, "auto" | "avoid" | "avoid-page" | "avoid-column") => {
            one("break-inside", value.into(), "break-inside")
        }
        "flex-wrap-reverse" if value.is_empty() => {
            one("flex-wrap", "wrap-reverse".into(), "flex-wrap")
        }

        // -------------------------------------------------------- grid
        "grid-flow" => one(
            "grid-auto-flow",
            match value {
                "row" | "col" | "dense" => value.replace("col", "column"),
                "row-dense" => "row dense".into(),
                "col-dense" => "column dense".into(),
                _ => return None,
            },
            "grid-flow",
        ),
        "auto-cols" | "auto-rows" => one(
            if family == "auto-cols" {
                "grid-auto-columns"
            } else {
                "grid-auto-rows"
            },
            match value {
                "auto" => "auto".into(),
                "min" => "min-content".into(),
                "max" => "max-content".into(),
                "fr" => "minmax(0, 1fr)".into(),
                v => arbitrary(v)
                    .or_else(|| super::theme::number(v).and_then(|_| super::theme::spacing(v)))?,
            },
            super::utilities::leak_group(family.to_string()),
        ),
        "col" | "row" => one(
            if family == "col" {
                "grid-column"
            } else {
                "grid-row"
            },
            match value {
                "auto" if !negative => "auto".into(),
                v => match super::theme::integer(v) {
                    Some(_) if negative => format!("-{v}"),
                    Some(_) => v.to_string(),
                    None => {
                        let a = arbitrary(v)?;
                        if negative {
                            format!("calc({a} * -1)")
                        } else {
                            a
                        }
                    }
                },
            },
            super::utilities::leak_group(family.to_string()),
        ),

        // ------------------------------------------------- backgrounds
        "bg-origin" if matches!(value, "border" | "padding" | "content") => {
            one("background-origin", format!("{value}-box"), "bg-origin")
        }
        "bg-size" => one("background-size", arbitrary(value)?, "bg-size"),
        "bg-position" => one("background-position", arbitrary(value)?, "bg-position"),
        "bg-blend"
            if matches!(
                value,
                "normal"
                    | "multiply"
                    | "screen"
                    | "overlay"
                    | "darken"
                    | "lighten"
                    | "color-dodge"
                    | "color-burn"
                    | "hard-light"
                    | "soft-light"
                    | "difference"
                    | "exclusion"
                    | "hue"
                    | "saturation"
                    | "color"
                    | "luminosity"
            ) =>
        {
            one("background-blend-mode", value.into(), "bg-blend")
        }

        // ------------------------------------------------------ borders
        "rounded-s" => logical_corners(value, &["start-start", "end-start"], "rounded-s"),
        "rounded-e" => logical_corners(value, &["start-end", "end-end"], "rounded-e"),
        "rounded-ss" => logical_corners(value, &["start-start"], "rounded-ss"),
        "rounded-se" => logical_corners(value, &["start-end"], "rounded-se"),
        "rounded-es" => logical_corners(value, &["end-start"], "rounded-es"),
        "rounded-ee" => logical_corners(value, &["end-end"], "rounded-ee"),

        // ------------------------------------------------------ filters
        "hue-rotate" => composed(
            "--tw-hue-rotate",
            format!("hue-rotate({})", angle(value, negative)?),
            "filter",
            FILTER,
            "hue-rotate",
        ),
        "sepia" => composed(
            "--tw-sepia",
            format!("sepia({})", amount(value)?),
            "filter",
            FILTER,
            "sepia",
        ),
        // As Tailwind 4: the shadow with its colour replaceable in `--tw-drop-shadow-size`,
        // which a `drop-shadow-<colour>` or a `/25` switches to.
        "drop-shadow" => {
            let (size, alpha) = super::theme::modifier(value);
            if size == "none" && alpha.is_none() {
                return composed(
                    "--tw-drop-shadow",
                    " ".into(),
                    "filter",
                    FILTER,
                    "drop-shadow",
                );
            }
            let name = if size.is_empty() {
                "drop-shadow".to_string()
            } else {
                format!("drop-shadow-{size}")
            };
            // An app's token not `@theme inline` is used as its variable, one shadow: drop-shadow()
            // takes only one, and what the variable holds is not known here.
            if let Some(v) = super::custom::theme_value(&name)
                .filter(|v| v.starts_with("var(") && alpha.is_none())
            {
                let drawn = format!("drop-shadow({v})");
                return Some((
                    vec![
                        ("--tw-drop-shadow-size".into(), drawn.clone()),
                        ("--tw-drop-shadow".into(), drawn),
                        ("filter".into(), FILTER.into()),
                    ],
                    "drop-shadow",
                ));
            }
            let themed = super::custom::token(&name).or_else(|| {
                Some(
                    match size {
                        "xs" => "0 1px 1px rgb(0 0 0 / 0.05)",
                        "sm" => "0 1px 2px rgb(0 0 0 / 0.15)",
                        "" | "md" => "0 3px 3px rgb(0 0 0 / 0.12)",
                        "lg" => "0 4px 4px rgb(0 0 0 / 0.15)",
                        "xl" => "0 9px 7px rgb(0 0 0 / 0.1)",
                        "2xl" => "0 25px 25px rgb(0 0 0 / 0.15)",
                        _ => return None,
                    }
                    .to_string(),
                )
            });
            let written = arbitrary(size).filter(|_| {
                super::theme::hint(size) != Some("color") && !super::theme::arbitrary_is_color(size)
            });
            let Some(shadow) = themed.clone().or(written) else {
                // Mixed in oklab with the shadow's own `/alpha`, as box shadows are.
                let (mut decls, group) =
                    super::utilities::shadow_color("drop-shadow", value, "drop-shadow-color")?;
                decls.push((
                    "--tw-drop-shadow".into(),
                    "var(--tw-drop-shadow-size)".into(),
                ));
                return Some((decls, group));
            };
            let layers = super::theme::split_top(&shadow, ',');
            let sized = layers
                .iter()
                .map(|l| {
                    Some(format!(
                        "drop-shadow({})",
                        super::utilities::coloured_shadow(l, "drop-shadow", alpha)?
                    ))
                })
                .collect::<Option<Vec<_>>>()?
                .join(" ");
            let mut decls = Vec::new();
            if let Some(a) = alpha {
                decls.push((
                    "--tw-drop-shadow-alpha".into(),
                    super::theme::number(a)
                        .map(|n| format!("{}%", super::theme::trim(n)))
                        .or_else(|| arbitrary(a))?,
                ));
            }
            decls.push(("--tw-drop-shadow-size".into(), sized));
            let token = super::custom::theme_value(&name).filter(|v| v.starts_with("var("));
            let drawn = match (&themed, alpha) {
                _ if token.is_some() => format!("drop-shadow({})", token.unwrap_or_default()),
                (Some(_), None) => layers
                    .iter()
                    .map(|l| format!("drop-shadow({l})"))
                    .collect::<Vec<_>>()
                    .join(" "),
                _ => "var(--tw-drop-shadow-size)".into(),
            };
            decls.push(("--tw-drop-shadow".into(), drawn));
            decls.push(("filter".into(), FILTER.into()));
            Some((decls, "drop-shadow"))
        }
        "filter" if value == "none" => one("filter", "none".into(), "filter"),
        "backdrop-filter" if value == "none" => {
            one("backdrop-filter", "none".into(), "backdrop-filter")
        }
        "filter" if value.is_empty() => one("filter", FILTER.into(), "filter"),
        "backdrop-filter" if value.is_empty() => {
            one("backdrop-filter", BACKDROP.into(), "backdrop-filter")
        }
        "filter" | "backdrop-filter" => one(
            family,
            arbitrary(value)?,
            if family == "filter" {
                "filter"
            } else {
                "backdrop-filter"
            },
        ),
        "backdrop-brightness" | "backdrop-contrast" | "backdrop-saturate" | "backdrop-opacity" => {
            let name = family.trim_start_matches("backdrop-");
            // A percentage; an opacity in quarter steps.
            let n = arbitrary(value).or_else(|| {
                let n = super::theme::number(value)?;
                (if family == "backdrop-opacity" {
                    (n * 4.0).fract() == 0.0
                } else {
                    n.fract() == 0.0
                })
                .then(|| format!("{}%", super::theme::trim(n)))
            })?;
            composed(
                &format!("--tw-{family}"),
                format!("{name}({n})"),
                "backdrop-filter",
                BACKDROP,
                super::utilities::leak_group(family.to_string()),
            )
        }
        "backdrop-grayscale" | "backdrop-invert" | "backdrop-sepia" => {
            let name = family.trim_start_matches("backdrop-");
            composed(
                &format!("--tw-{family}"),
                format!("{name}({})", amount(value)?),
                "backdrop-filter",
                BACKDROP,
                super::utilities::leak_group(family.to_string()),
            )
        }
        "backdrop-hue-rotate" => composed(
            "--tw-backdrop-hue-rotate",
            format!("hue-rotate({})", angle(value, negative)?),
            "backdrop-filter",
            BACKDROP,
            "backdrop-hue-rotate",
        ),

        // --------------------------------------------------- transforms
        "scale-x" | "scale-y" => {
            let n = arbitrary(value).or_else(|| {
                super::theme::integer(value).map(|n| format!("{}%", super::theme::trim(n)))
            })?;
            let n = if negative {
                format!("calc({n} * -1)")
            } else {
                n
            };
            Some((
                vec![
                    (format!("--tw-{family}"), n),
                    (
                        "scale".into(),
                        "var(--tw-scale-x, 1) var(--tw-scale-y, 1)".into(),
                    ),
                ],
                super::utilities::leak_group(family.to_string()),
            ))
        }
        "skew" => {
            let a = angle(value, negative)?;
            Some((
                vec![
                    ("--tw-skew-x".into(), format!("skewX({a})")),
                    ("--tw-skew-y".into(), format!("skewY({a})")),
                    ("transform".into(), TRANSFORM.into()),
                ],
                "skew",
            ))
        }
        "skew-x" => transform(
            "--tw-skew-x",
            format!("skewX({})", angle(value, negative)?),
            "skew-x",
        ),
        "skew-y" => transform(
            "--tw-skew-y",
            format!("skewY({})", angle(value, negative)?),
            "skew-y",
        ),

        // ------------------------------------------------------ others
        "will-change" => one(
            "will-change",
            match value {
                "auto" => "auto".into(),
                "scroll" => "scroll-position".into(),
                "contents" => "contents".into(),
                "transform" => "transform".into(),
                v => arbitrary(v)?,
            },
            "will-change",
        ),
        "scroll" if matches!(value, "auto" | "smooth") => {
            one("scroll-behavior", value.into(), "scroll-behavior")
        }
        "forced-color-adjust" if matches!(value, "auto" | "none") => {
            one("forced-color-adjust", value.into(), "forced-color-adjust")
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn decl(family: &str, value: &str) -> Vec<Decl> {
        resolve(family, value, false).expect("resolves").0
    }

    #[test]
    fn the_newer_utilities_declare_what_tailwind_does() {
        assert_eq!(
            decl("scheme", "dark"),
            vec![("color-scheme".into(), "dark".into())]
        );
        assert_eq!(
            decl("wrap", "anywhere"),
            vec![("overflow-wrap".into(), "anywhere".into())]
        );
        assert_eq!(decl("perspective", "near")[0].1, "300px");
        assert_eq!(
            decl("rotate-x", "45")[0],
            ("--tw-rotate-x".into(), "rotateX(45deg)".into())
        );
        assert!(
            decl("text-shadow", "sm")[0]
                .1
                .contains("var(--tw-text-shadow-color")
        );
        assert_eq!(
            decl("bg-radial", "")[0],
            ("--tw-gradient-position".into(), "in oklab".into())
        );
        assert_eq!(decl("bg-conic", "90")[0].1, "from 90deg in oklab");
        let mask = decl("mask-b-from", "50%");
        assert_eq!(mask[1], ("mask-composite".into(), "intersect".into()));
        assert_eq!(
            mask[4],
            ("--tw-mask-bottom-from-position".into(), "50%".into())
        );
        assert_eq!(
            decl("mask-b-from", "red-500")[4].0,
            "--tw-mask-bottom-from-color"
        );
    }
}
