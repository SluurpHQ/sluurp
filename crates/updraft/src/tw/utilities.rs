//! Tailwind's utilities (`utilities.ts`), registered as Tailwind registers them.

use std::rc::Rc;

use indexmap::IndexMap;

use super::candidate::{Candidate, Modifier, UValue};
use super::design::DesignSystem;
use super::theme::Theme;
use super::utils::*;
use super::value::{self, V};
use crate::css::{Node, at_rule, decl, rule};

/// What a utility makes of a candidate: nothing to say (`undefined`), invalid (`null`), or nodes.
pub enum Out {
    Undefined,
    Null,
    Nodes(Vec<Node>),
}

impl From<Option<Vec<Node>>> for Out {
    fn from(v: Option<Vec<Node>>) -> Out {
        match v {
            Some(n) => Out::Nodes(n),
            None => Out::Undefined,
        }
    }
}

pub type CompileFn = Rc<dyn Fn(&Candidate, &DesignSystem) -> Out>;

#[derive(Clone)]
pub struct Utility {
    pub functional: bool,
    pub compile: CompileFn,
    pub types: Vec<String>,
}

#[derive(Default)]
pub struct Utilities {
    map: IndexMap<String, Vec<Utility>>,
}

impl Utilities {
    pub fn static_(&mut self, name: &str, f: CompileFn) {
        self.map.entry(name.to_string()).or_default().push(Utility {
            functional: false,
            compile: f,
            types: Vec::new(),
        });
    }
    pub fn functional(&mut self, name: &str, f: CompileFn, types: Vec<String>) {
        self.map.entry(name.to_string()).or_default().push(Utility {
            functional: true,
            compile: f,
            types,
        });
    }
    pub fn has(&self, name: &str, functional: bool) -> bool {
        self.map
            .get(name)
            .is_some_and(|v| v.iter().any(|u| u.functional == functional))
    }
    pub fn get(&self, name: &str) -> Vec<Utility> {
        self.map.get(name).cloned().unwrap_or_default()
    }
    pub fn keys(&self, functional: bool) -> Vec<String> {
        self.map
            .iter()
            .filter(|(_, v)| v.iter().any(|u| u.functional == functional))
            .map(|(k, _)| k.clone())
            .collect()
    }
}

pub fn property(ident: &str, initial: Option<&str>, syntax: Option<&str>) -> Node {
    let mut nodes = vec![
        decl(
            "syntax",
            match syntax {
                Some(s) => format!("\"{s}\""),
                None => "\"*\"".to_string(),
            },
        ),
        decl("inherits", "false"),
    ];
    if let Some(i) = initial.filter(|i| !i.is_empty()) {
        nodes.push(decl("initial-value", i));
    }
    at_rule("@property", ident, nodes)
}

fn at_root(nodes: Vec<Node>) -> Node {
    Node::AtRoot(nodes)
}

/// Returns `color-mix(in oklab, …)` for an opacity.
pub fn with_alpha(value: &str, alpha: &str) -> String {
    let mut alpha = alpha.to_string();
    let n = js_number(&alpha);
    if !n.is_nan() {
        alpha = format!("{}%", js_num_str(n * 100.0));
    }
    if alpha == "100%" {
        return value.to_string();
    }
    format!("color-mix(in oklab, {value} {alpha}, transparent)")
}

pub fn replace_alpha(value: &str, alpha: &str) -> String {
    let mut alpha = alpha.to_string();
    let n = js_number(&alpha);
    if !n.is_nan() {
        alpha = format!("{}%", js_num_str(n * 100.0));
    }
    format!("oklab(from {value} l a b / {alpha})")
}

pub fn as_color(value: &str, modifier: Option<&Modifier>, theme: &Theme) -> Option<String> {
    let Some(m) = modifier else {
        return Some(value.to_string());
    };
    if m.arbitrary {
        return Some(with_alpha(value, &m.value));
    }
    if let Some(alpha) = theme.resolve(Some(&m.value), &["--opacity"], 0) {
        return Some(with_alpha(value, &alpha));
    }
    if !is_valid_opacity_value(&m.value) {
        return None;
    }
    Some(with_alpha(value, &format!("{}%", m.value)))
}

fn named(c: &Candidate) -> Option<&str> {
    match &c.value {
        Some(UValue::Named { value, .. }) => Some(value),
        _ => None,
    }
}

fn arbitrary(c: &Candidate) -> Option<(&str, Option<&str>)> {
    match &c.value {
        Some(UValue::Arbitrary { value, data_type }) => Some((value, data_type.as_deref())),
        _ => None,
    }
}

fn fraction(c: &Candidate) -> Option<&str> {
    match &c.value {
        Some(UValue::Named { fraction, .. }) => fraction.as_deref(),
        _ => None,
    }
}

fn resolve_theme_color(c: &Candidate, theme: &Theme, keys: &[&str]) -> Option<String> {
    let v = named(c)?;
    let value = match v {
        "inherit" => Some("inherit".to_string()),
        "transparent" => Some("transparent".to_string()),
        "current" => Some("currentcolor".to_string()),
        _ => theme.resolve(Some(v), keys, 0),
    }?;
    as_color(&value, c.modifier.as_ref(), theme)
}

type Handle = Rc<dyn Fn(&str, Option<&str>, &DesignSystem) -> Option<Vec<Node>>>;
/// A bare value (`4`, with its fraction `1/2`) as a CSS value.
type Bare = Rc<dyn Fn(&str, Option<&str>, &Theme) -> Option<String>>;

#[derive(Clone, Default)]
struct Desc {
    supports_negative: bool,
    supports_fractions: bool,
    theme_keys: Vec<&'static str>,
    /// `None`: no default; `Some(None)`: a default of `null`.
    default_value: Option<Option<String>>,
    static_values: Vec<(String, Vec<Node>)>,
    bare: Option<Bare>,
    negative_bare: Option<Bare>,
    handle: Option<Handle>,
}

fn h(f: impl Fn(&str) -> Vec<Node> + 'static) -> Option<Handle> {
    Some(Rc::new(move |v, _, _| Some(f(v))))
}

fn bare(f: impl Fn(&str, Option<&str>, &Theme) -> Option<String> + 'static) -> Option<Bare> {
    Some(Rc::new(f))
}

fn sv(pairs: &[(&str, &[(&str, &str)])]) -> Vec<(String, Vec<Node>)> {
    pairs
        .iter()
        .map(|(k, decls)| {
            (
                k.to_string(),
                decls.iter().map(|(p, v)| decl(*p, *v)).collect(),
            )
        })
        .collect()
}

fn d(p: &str, v: impl Into<String>) -> Node {
    decl(p, v)
}

fn integer_bare() -> Option<Bare> {
    bare(|v, _, _| {
        if is_positive_integer(v) {
            Some(v.to_string())
        } else {
            None
        }
    })
}

struct Reg {
    u: Utilities,
}

impl Reg {
    fn static_utility(&mut self, name: &str, decls: Vec<Node>) {
        self.u
            .static_(name, Rc::new(move |_, _| Out::Nodes(decls.clone())));
    }

    fn st(&mut self, name: &str, decls: &[(&str, &str)]) {
        self.static_utility(name, decls.iter().map(|(p, v)| decl(*p, *v)).collect());
    }

    fn functional_utility(&mut self, root: &str, desc: Desc) {
        let desc = Rc::new(desc);
        let make = |negative: bool| -> CompileFn {
            let desc = desc.clone();
            Rc::new(move |c: &Candidate, ds: &DesignSystem| {
                let theme = &ds.theme;
                let handle = desc.handle.as_ref().unwrap();
                let mut value: Option<String>;
                let mut data_type: Option<String> = None;
                match &c.value {
                    None => {
                        if c.modifier.is_some() {
                            return Out::Undefined;
                        }
                        value = match &desc.default_value {
                            Some(d) => d.clone(),
                            None => theme.resolve(None, &desc.theme_keys, 0),
                        };
                    }
                    Some(UValue::Arbitrary {
                        value: v,
                        data_type: t,
                    }) => {
                        if c.modifier.is_some() {
                            return Out::Undefined;
                        }
                        value = Some(v.clone());
                        data_type = t.clone();
                    }
                    Some(UValue::Named { value: v, fraction }) => {
                        value = theme.resolve(
                            Some(fraction.as_deref().unwrap_or(v)),
                            &desc.theme_keys,
                            0,
                        );
                        if value.is_none()
                            && desc.supports_fractions
                            && let Some(f) = fraction
                        {
                            let parts = segment(f, '/');
                            if !is_positive_integer(&parts[0])
                                || !is_positive_integer(
                                    parts.get(1).map(|s| s.as_str()).unwrap_or(""),
                                )
                            {
                                return Out::Undefined;
                            }
                            value = Some(format!("calc({} / {} * 100%)", parts[0], parts[1]));
                        }
                        if value.is_none()
                            && negative
                            && let Some(nb) = &desc.negative_bare
                        {
                            value = nb(v, fraction.as_deref(), theme);
                            if !value.as_deref().is_some_and(|x| x.contains('/'))
                                && c.modifier.is_some()
                            {
                                return Out::Undefined;
                            }
                            if let Some(v) = &value {
                                return handle(v, None, ds).into();
                            }
                        }
                        if value.is_none()
                            && let Some(b) = &desc.bare
                        {
                            value = b(v, fraction.as_deref(), theme);
                            if !value.as_deref().is_some_and(|x| x.contains('/'))
                                && c.modifier.is_some()
                            {
                                return Out::Undefined;
                            }
                        }
                        if value.is_none()
                            && !negative
                            && !desc.static_values.is_empty()
                            && c.modifier.is_none()
                            && let Some((_, nodes)) =
                                desc.static_values.iter().find(|(k, _)| k == v)
                        {
                            return Out::Nodes(nodes.clone());
                        }
                    }
                }
                let Some(value) = value else {
                    return Out::Undefined;
                };
                let value = if negative {
                    add_whitespace_around_math_operators(&format!("calc({value} * -1)"))
                } else {
                    value
                };
                handle(&value, data_type.as_deref(), ds).into()
            })
        };
        if desc.supports_negative {
            self.u
                .functional(&format!("-{root}"), make(true), Vec::new());
        }
        self.u.functional(root, make(false), Vec::new());
    }

    fn color_utility(
        &mut self,
        root: &str,
        keys: &'static [&'static str],
        handle: impl Fn(&str) -> Vec<Node> + 'static,
    ) {
        self.u.functional(
            root,
            Rc::new(move |c, ds| {
                let value = match &c.value {
                    None => return Out::Undefined,
                    Some(UValue::Arbitrary { value, .. }) => {
                        as_color(value, c.modifier.as_ref(), &ds.theme)
                    }
                    Some(UValue::Named { .. }) => resolve_theme_color(c, &ds.theme, keys),
                };
                match value {
                    Some(v) => Out::Nodes(handle(&v)),
                    None => Out::Undefined,
                }
            }),
            Vec::new(),
        );
    }

    fn spacing_utility(
        &mut self,
        name: &str,
        keys: &[&'static str],
        handle: impl Fn(&str) -> Vec<Node> + 'static,
        negative: bool,
        fractions: bool,
        static_values: Vec<(String, Vec<Node>)>,
    ) {
        let handle = Rc::new(handle);
        if negative {
            let h2 = handle.clone();
            self.u.static_(
                &format!("-{name}-px"),
                Rc::new(move |_, _| Out::Nodes(h2("-1px"))),
            );
        }
        let h2 = handle.clone();
        self.u.static_(
            &format!("{name}-px"),
            Rc::new(move |_, _| Out::Nodes(h2("1px"))),
        );
        let h3 = handle.clone();
        self.functional_utility(
            name,
            Desc {
                theme_keys: keys.to_vec(),
                supports_fractions: fractions,
                supports_negative: negative,
                default_value: Some(None),
                bare: bare(|v, _, theme| {
                    theme.resolve(None, &["--spacing"], 0)?;
                    if !is_valid_spacing_multiplier(v) {
                        return None;
                    }
                    Some(format!("--spacing({v})"))
                }),
                negative_bare: bare(|v, _, theme| {
                    theme.resolve(None, &["--spacing"], 0)?;
                    if !is_valid_spacing_multiplier(v) {
                        return None;
                    }
                    Some(format!("--spacing(-{v})"))
                }),
                handle: Some(Rc::new(move |v, _, _| Some(h3(v)))),
                static_values,
            },
        );
    }
}

pub fn create_utilities(theme: &Theme) -> Utilities {
    let mut r = Reg {
        u: Utilities::default(),
    };
    register(&mut r, theme);
    r.u
}

fn is_zero_spacing(value: &str) -> bool {
    if value == "--spacing(0)" || value == "--spacing(-0)" {
        return true;
    }
    match dimension(value) {
        Some((n, unit)) => n == 0.0 && (unit.is_none() || is_length(value)),
        None => false,
    }
}

fn register(r: &mut Reg, theme: &Theme) {
    r.st(
        "sr-only",
        &[
            ("position", "absolute"),
            ("width", "1px"),
            ("height", "1px"),
            ("padding", "0"),
            ("margin", "-1px"),
            ("overflow", "hidden"),
            ("clip-path", "inset(50%)"),
            ("white-space", "nowrap"),
            ("border-width", "0"),
        ],
    );
    r.st(
        "not-sr-only",
        &[
            ("position", "static"),
            ("width", "auto"),
            ("height", "auto"),
            ("padding", "0"),
            ("margin", "0"),
            ("overflow", "visible"),
            ("clip-path", "none"),
            ("white-space", "normal"),
        ],
    );
    r.st("pointer-events-none", &[("pointer-events", "none")]);
    r.st("pointer-events-auto", &[("pointer-events", "auto")]);
    r.st("visible", &[("visibility", "visible")]);
    r.st("invisible", &[("visibility", "hidden")]);
    r.st("collapse", &[("visibility", "collapse")]);
    r.st("static", &[("position", "static")]);
    r.st("fixed", &[("position", "fixed")]);
    r.st("absolute", &[("position", "absolute")]);
    r.st("relative", &[("position", "relative")]);
    r.st("sticky", &[("position", "sticky")]);

    for (name, property) in [
        ("inset", "inset"),
        ("inset-x", "inset-inline"),
        ("inset-y", "inset-block"),
        ("inset-s", "inset-inline-start"),
        ("inset-e", "inset-inline-end"),
        ("inset-bs", "inset-block-start"),
        ("inset-be", "inset-block-end"),
        ("top", "top"),
        ("right", "right"),
        ("bottom", "bottom"),
        ("left", "left"),
    ] {
        r.st(&format!("{name}-auto"), &[(property, "auto")]);
        r.st(&format!("{name}-full"), &[(property, "100%")]);
        r.st(&format!("-{name}-full"), &[(property, "-100%")]);
        r.spacing_utility(
            name,
            &["--inset", "--spacing"],
            move |v| vec![d(property, v)],
            true,
            true,
            Vec::new(),
        );
    }

    r.st("isolate", &[("isolation", "isolate")]);
    r.st("isolation-auto", &[("isolation", "auto")]);

    for (root, keys, property, statics, negative) in [
        (
            "z",
            &["--z-index"][..],
            "z-index",
            &[("auto", "auto")][..],
            true,
        ),
        (
            "order",
            &["--order"][..],
            "order",
            &[("first", "-9999"), ("last", "9999")][..],
            true,
        ),
        (
            "col",
            &["--grid-column"][..],
            "grid-column",
            &[("auto", "auto")][..],
            true,
        ),
    ] {
        r.functional_utility(
            root,
            Desc {
                supports_negative: negative,
                bare: integer_bare(),
                theme_keys: keys.to_vec(),
                handle: h(move |v| vec![d(property, v)]),
                static_values: statics
                    .iter()
                    .map(|(k, v)| (k.to_string(), vec![d(property, *v)]))
                    .collect(),
                ..Default::default()
            },
        );
    }
    r.functional_utility(
        "col-span",
        Desc {
            bare: integer_bare(),
            handle: h(|v| vec![d("grid-column", format!("span {v} / span {v}"))]),
            static_values: sv(&[("full", &[("grid-column", "1 / -1")])]),
            ..Default::default()
        },
    );
    for (root, keys, property) in [
        ("col-start", "--grid-column-start", "grid-column-start"),
        ("col-end", "--grid-column-end", "grid-column-end"),
    ] {
        r.functional_utility(
            root,
            Desc {
                supports_negative: true,
                bare: integer_bare(),
                theme_keys: vec![keys],
                handle: h(move |v| vec![d(property, v)]),
                static_values: vec![("auto".into(), vec![d(property, "auto")])],
                ..Default::default()
            },
        );
    }
    r.functional_utility(
        "row",
        Desc {
            supports_negative: true,
            bare: integer_bare(),
            theme_keys: vec!["--grid-row"],
            handle: h(|v| vec![d("grid-row", v)]),
            static_values: sv(&[("auto", &[("grid-row", "auto")])]),
            ..Default::default()
        },
    );
    r.functional_utility(
        "row-span",
        Desc {
            bare: integer_bare(),
            handle: h(|v| vec![d("grid-row", format!("span {v} / span {v}"))]),
            static_values: sv(&[("full", &[("grid-row", "1 / -1")])]),
            ..Default::default()
        },
    );
    for (root, keys, property) in [
        ("row-start", "--grid-row-start", "grid-row-start"),
        ("row-end", "--grid-row-end", "grid-row-end"),
    ] {
        r.functional_utility(
            root,
            Desc {
                supports_negative: true,
                bare: integer_bare(),
                theme_keys: vec![keys],
                handle: h(move |v| vec![d(property, v)]),
                static_values: vec![("auto".into(), vec![d(property, "auto")])],
                ..Default::default()
            },
        );
    }

    for (n, v) in [
        ("start", "inline-start"),
        ("end", "inline-end"),
        ("right", "right"),
        ("left", "left"),
        ("none", "none"),
    ] {
        r.st(&format!("float-{n}"), &[("float", v)]);
    }
    for (n, v) in [
        ("start", "inline-start"),
        ("end", "inline-end"),
        ("right", "right"),
        ("left", "left"),
        ("both", "both"),
        ("none", "none"),
    ] {
        r.st(&format!("clear-{n}"), &[("clear", v)]);
    }

    for (ns, property) in [
        ("m", "margin"),
        ("mx", "margin-inline"),
        ("my", "margin-block"),
        ("ms", "margin-inline-start"),
        ("me", "margin-inline-end"),
        ("mbs", "margin-block-start"),
        ("mbe", "margin-block-end"),
        ("mt", "margin-top"),
        ("mr", "margin-right"),
        ("mb", "margin-bottom"),
        ("ml", "margin-left"),
    ] {
        r.st(&format!("{ns}-auto"), &[(property, "auto")]);
        r.spacing_utility(
            ns,
            &["--margin", "--spacing"],
            move |v| vec![d(property, v)],
            true,
            false,
            Vec::new(),
        );
    }

    r.st("box-border", &[("box-sizing", "border-box")]);
    r.st("box-content", &[("box-sizing", "content-box")]);

    r.functional_utility(
        "line-clamp",
        Desc {
            theme_keys: vec!["--line-clamp"],
            bare: integer_bare(),
            handle: h(|v| {
                vec![
                    d("overflow", "hidden"),
                    d("display", "-webkit-box"),
                    d("-webkit-box-orient", "vertical"),
                    d("-webkit-line-clamp", v),
                ]
            }),
            static_values: sv(&[(
                "none",
                &[
                    ("overflow", "visible"),
                    ("display", "block"),
                    ("-webkit-box-orient", "horizontal"),
                    ("-webkit-line-clamp", "unset"),
                ],
            )]),
            ..Default::default()
        },
    );

    for (n, v) in [
        ("block", "block"),
        ("inline-block", "inline-block"),
        ("inline", "inline"),
        ("hidden", "none"),
        ("inline-flex", "inline-flex"),
        ("table", "table"),
        ("inline-table", "inline-table"),
        ("table-caption", "table-caption"),
        ("table-cell", "table-cell"),
        ("table-column", "table-column"),
        ("table-column-group", "table-column-group"),
        ("table-footer-group", "table-footer-group"),
        ("table-header-group", "table-header-group"),
        ("table-row-group", "table-row-group"),
        ("table-row", "table-row"),
        ("flow-root", "flow-root"),
        ("flex", "flex"),
        ("grid", "grid"),
        ("inline-grid", "inline-grid"),
        ("contents", "contents"),
        ("list-item", "list-item"),
    ] {
        r.st(n, &[("display", v)]);
    }
    r.st("field-sizing-content", &[("field-sizing", "content")]);
    r.st("field-sizing-fixed", &[("field-sizing", "fixed")]);

    r.functional_utility(
        "aspect",
        Desc {
            theme_keys: vec!["--aspect"],
            bare: bare(|_, fraction, _| {
                let f = fraction?;
                let parts = segment(f, '/');
                if !is_valid_spacing_multiplier(&parts[0])
                    || !is_valid_spacing_multiplier(parts.get(1).map(|s| s.as_str()).unwrap_or(""))
                {
                    return None;
                }
                Some(f.to_string())
            }),
            handle: h(|v| vec![d("aspect-ratio", v)]),
            static_values: sv(&[
                ("auto", &[("aspect-ratio", "auto")]),
                ("square", &[("aspect-ratio", "1 / 1")]),
            ]),
            ..Default::default()
        },
    );

    for (key, value) in [
        ("full", "100%"),
        ("svw", "100svw"),
        ("lvw", "100lvw"),
        ("dvw", "100dvw"),
        ("svh", "100svh"),
        ("lvh", "100lvh"),
        ("dvh", "100dvh"),
        ("min", "min-content"),
        ("max", "max-content"),
        ("fit", "fit-content"),
    ] {
        r.st(
            &format!("size-{key}"),
            &[("--tw-sort", "size"), ("width", value), ("height", value)],
        );
        r.st(&format!("w-{key}"), &[("width", value)]);
        r.st(&format!("h-{key}"), &[("height", value)]);
        r.st(&format!("min-w-{key}"), &[("min-width", value)]);
        r.st(&format!("min-h-{key}"), &[("min-height", value)]);
        r.st(&format!("max-w-{key}"), &[("max-width", value)]);
        r.st(&format!("max-h-{key}"), &[("max-height", value)]);
    }
    r.st(
        "size-auto",
        &[("--tw-sort", "size"), ("width", "auto"), ("height", "auto")],
    );
    r.st("w-auto", &[("width", "auto")]);
    r.st("h-auto", &[("height", "auto")]);
    r.st("min-w-auto", &[("min-width", "auto")]);
    r.st("min-h-auto", &[("min-height", "auto")]);
    r.st("h-lh", &[("height", "1lh")]);
    r.st("min-h-lh", &[("min-height", "1lh")]);
    r.st("max-h-lh", &[("max-height", "1lh")]);
    r.st("w-screen", &[("width", "100vw")]);
    r.st("min-w-screen", &[("min-width", "100vw")]);
    r.st("max-w-screen", &[("max-width", "100vw")]);
    r.st("h-screen", &[("height", "100vh")]);
    r.st("min-h-screen", &[("min-height", "100vh")]);
    r.st("max-h-screen", &[("max-height", "100vh")]);
    r.st("max-w-none", &[("max-width", "none")]);
    r.st("max-h-none", &[("max-height", "none")]);

    r.spacing_utility(
        "size",
        &["--size", "--spacing"],
        |v| vec![d("--tw-sort", "size"), d("width", v), d("height", v)],
        false,
        true,
        Vec::new(),
    );
    for (name, keys, property) in [
        ("w", &["--width", "--spacing", "--container"][..], "width"),
        (
            "min-w",
            &["--min-width", "--spacing", "--container"][..],
            "min-width",
        ),
        (
            "max-w",
            &["--max-width", "--spacing", "--container"][..],
            "max-width",
        ),
        ("h", &["--height", "--spacing"][..], "height"),
        (
            "min-h",
            &["--min-height", "--height", "--spacing"][..],
            "min-height",
        ),
        (
            "max-h",
            &["--max-height", "--height", "--spacing"][..],
            "max-height",
        ),
    ] {
        r.spacing_utility(
            name,
            keys,
            move |v| vec![d(property, v)],
            false,
            true,
            Vec::new(),
        );
    }

    for (key, value) in [
        ("full", "100%"),
        ("min", "min-content"),
        ("max", "max-content"),
        ("fit", "fit-content"),
    ] {
        r.st(&format!("inline-{key}"), &[("inline-size", value)]);
        r.st(&format!("block-{key}"), &[("block-size", value)]);
        r.st(&format!("min-inline-{key}"), &[("min-inline-size", value)]);
        r.st(&format!("min-block-{key}"), &[("min-block-size", value)]);
        r.st(&format!("max-inline-{key}"), &[("max-inline-size", value)]);
        r.st(&format!("max-block-{key}"), &[("max-block-size", value)]);
    }
    for (key, value) in [("svw", "100svw"), ("lvw", "100lvw"), ("dvw", "100dvw")] {
        r.st(&format!("inline-{key}"), &[("inline-size", value)]);
        r.st(&format!("min-inline-{key}"), &[("min-inline-size", value)]);
        r.st(&format!("max-inline-{key}"), &[("max-inline-size", value)]);
    }
    for (key, value) in [("svh", "100svh"), ("lvh", "100lvh"), ("dvh", "100dvh")] {
        r.st(&format!("block-{key}"), &[("block-size", value)]);
        r.st(&format!("min-block-{key}"), &[("min-block-size", value)]);
        r.st(&format!("max-block-{key}"), &[("max-block-size", value)]);
    }
    r.st("inline-auto", &[("inline-size", "auto")]);
    r.st("block-auto", &[("block-size", "auto")]);
    r.st("min-inline-auto", &[("min-inline-size", "auto")]);
    r.st("min-block-auto", &[("min-block-size", "auto")]);
    r.st("block-lh", &[("block-size", "1lh")]);
    r.st("min-block-lh", &[("min-block-size", "1lh")]);
    r.st("max-block-lh", &[("max-block-size", "1lh")]);
    r.st("inline-screen", &[("inline-size", "100vw")]);
    r.st("min-inline-screen", &[("min-inline-size", "100vw")]);
    r.st("max-inline-screen", &[("max-inline-size", "100vw")]);
    r.st("block-screen", &[("block-size", "100vh")]);
    r.st("min-block-screen", &[("min-block-size", "100vh")]);
    r.st("max-block-screen", &[("max-block-size", "100vh")]);
    r.st("max-inline-none", &[("max-inline-size", "none")]);
    r.st("max-block-none", &[("max-block-size", "none")]);
    for (name, keys, property) in [
        ("inline", &["--spacing", "--container"][..], "inline-size"),
        (
            "min-inline",
            &["--spacing", "--container"][..],
            "min-inline-size",
        ),
        (
            "max-inline",
            &["--spacing", "--container"][..],
            "max-inline-size",
        ),
        ("block", &["--spacing"][..], "block-size"),
        ("min-block", &["--spacing"][..], "min-block-size"),
        ("max-block", &["--spacing"][..], "max-block-size"),
    ] {
        r.spacing_utility(
            name,
            keys,
            move |v| vec![d(property, v)],
            false,
            true,
            Vec::new(),
        );
    }

    r.u.static_(
        "container",
        Rc::new(|_, ds| {
            let mut breakpoints: Vec<String> =
                ds.theme.namespace("--breakpoint").into_values().collect();
            breakpoints.sort_by(|a, z| compare_breakpoints(a, z, true).cmp(&0));
            let mut decls = vec![
                d("--tw-sort", "--tw-container-component"),
                d("width", "100%"),
            ];
            for b in breakpoints {
                decls.push(at_rule(
                    "@media",
                    format!("(width >= {b})"),
                    vec![d("max-width", b.clone())],
                ));
            }
            Out::Nodes(decls)
        }),
    );

    r.st("flex-auto", &[("flex", "auto")]);
    r.st("flex-initial", &[("flex", "0 auto")]);
    r.st("flex-none", &[("flex", "none")]);
    r.u.functional(
        "flex",
        Rc::new(|c, _| {
            let Some(value) = &c.value else {
                return Out::Undefined;
            };
            match value {
                UValue::Arbitrary { value, .. } => {
                    if c.modifier.is_some() {
                        return Out::Undefined;
                    }
                    Out::Nodes(vec![d("flex", value.clone())])
                }
                UValue::Named { value, fraction } => {
                    if let Some(f) = fraction {
                        let parts = segment(f, '/');
                        if !is_positive_integer(&parts[0])
                            || !is_positive_integer(parts.get(1).map(|s| s.as_str()).unwrap_or(""))
                        {
                            return Out::Undefined;
                        }
                        return Out::Nodes(vec![d("flex", format!("calc({f} * 100%)"))]);
                    }
                    if is_positive_integer(value) {
                        if c.modifier.is_some() {
                            return Out::Undefined;
                        }
                        return Out::Nodes(vec![d("flex", value.clone())]);
                    }
                    Out::Undefined
                }
            }
        }),
        Vec::new(),
    );
    for (root, property) in [("shrink", "flex-shrink"), ("grow", "flex-grow")] {
        r.functional_utility(
            root,
            Desc {
                default_value: Some(Some("1".into())),
                bare: integer_bare(),
                handle: h(move |v| vec![d(property, v)]),
                ..Default::default()
            },
        );
    }
    r.st("basis-auto", &[("flex-basis", "auto")]);
    r.st("basis-full", &[("flex-basis", "100%")]);
    r.spacing_utility(
        "basis",
        &["--flex-basis", "--spacing", "--container"],
        |v| vec![d("flex-basis", v)],
        false,
        true,
        Vec::new(),
    );

    r.st("table-auto", &[("table-layout", "auto")]);
    r.st("table-fixed", &[("table-layout", "fixed")]);
    r.st("caption-top", &[("caption-side", "top")]);
    r.st("caption-bottom", &[("caption-side", "bottom")]);
    r.st("border-collapse", &[("border-collapse", "collapse")]);
    r.st("border-separate", &[("border-collapse", "separate")]);

    let border_spacing_properties = || {
        at_root(vec![
            property("--tw-border-spacing-x", Some("0"), Some("<length>")),
            property("--tw-border-spacing-y", Some("0"), Some("<length>")),
        ])
    };
    const BS: &str = "var(--tw-border-spacing-x) var(--tw-border-spacing-y)";
    r.spacing_utility(
        "border-spacing",
        &["--border-spacing", "--spacing"],
        move |v| {
            vec![
                border_spacing_properties(),
                d("--tw-border-spacing-x", v),
                d("--tw-border-spacing-y", v),
                d("border-spacing", BS),
            ]
        },
        false,
        false,
        Vec::new(),
    );
    r.spacing_utility(
        "border-spacing-x",
        &["--border-spacing", "--spacing"],
        move |v| {
            vec![
                border_spacing_properties(),
                d("--tw-border-spacing-x", v),
                d("border-spacing", BS),
            ]
        },
        false,
        false,
        Vec::new(),
    );
    r.spacing_utility(
        "border-spacing-y",
        &["--border-spacing", "--spacing"],
        move |v| {
            vec![
                border_spacing_properties(),
                d("--tw-border-spacing-y", v),
                d("border-spacing", BS),
            ]
        },
        false,
        false,
        Vec::new(),
    );

    for (root, property) in [
        ("origin", "transform-origin"),
        ("perspective-origin", "perspective-origin"),
    ] {
        let key: &'static str = if root == "origin" {
            "--transform-origin"
        } else {
            "--perspective-origin"
        };
        r.functional_utility(
            root,
            Desc {
                theme_keys: vec![key],
                handle: h(move |v| vec![d(property, v)]),
                static_values: [
                    ("center", "center"),
                    ("top", "top"),
                    ("top-right", "100% 0"),
                    ("right", "100%"),
                    ("bottom-right", "100% 100%"),
                    ("bottom", "bottom"),
                    ("bottom-left", "0 100%"),
                    ("left", "0"),
                    ("top-left", "0 0"),
                ]
                .iter()
                .map(|(k, v)| (k.to_string(), vec![d(property, *v)]))
                .collect(),
                ..Default::default()
            },
        );
    }
    r.functional_utility(
        "perspective",
        Desc {
            theme_keys: vec!["--perspective"],
            handle: h(|v| vec![d("perspective", v)]),
            static_values: sv(&[("none", &[("perspective", "none")])]),
            ..Default::default()
        },
    );

    let translate_properties = || {
        at_root(vec![
            property("--tw-translate-x", Some("0"), None),
            property("--tw-translate-y", Some("0"), None),
            property("--tw-translate-z", Some("0"), None),
        ])
    };
    const TR: &str = "var(--tw-translate-x) var(--tw-translate-y)";
    r.st("translate-none", &[("translate", "none")]);
    r.static_utility(
        "-translate-full",
        vec![
            translate_properties(),
            d("--tw-translate-x", "-100%"),
            d("--tw-translate-y", "-100%"),
            d("translate", TR),
        ],
    );
    r.static_utility(
        "translate-full",
        vec![
            translate_properties(),
            d("--tw-translate-x", "100%"),
            d("--tw-translate-y", "100%"),
            d("translate", TR),
        ],
    );
    r.spacing_utility(
        "translate",
        &["--translate", "--spacing"],
        move |v| {
            vec![
                translate_properties(),
                d("--tw-translate-x", v),
                d("--tw-translate-y", v),
                d("translate", TR),
            ]
        },
        true,
        true,
        Vec::new(),
    );
    for axis in ["x", "y"] {
        r.static_utility(
            &format!("-translate-{axis}-full"),
            vec![
                translate_properties(),
                d(&format!("--tw-translate-{axis}"), "-100%"),
                d("translate", TR),
            ],
        );
        r.static_utility(
            &format!("translate-{axis}-full"),
            vec![
                translate_properties(),
                d(&format!("--tw-translate-{axis}"), "100%"),
                d("translate", TR),
            ],
        );
        r.spacing_utility(
            &format!("translate-{axis}"),
            &["--translate", "--spacing"],
            move |v| {
                vec![
                    translate_properties(),
                    d(&format!("--tw-translate-{axis}"), v),
                    d("translate", TR),
                ]
            },
            true,
            true,
            Vec::new(),
        );
    }
    const TR3: &str = "var(--tw-translate-x) var(--tw-translate-y) var(--tw-translate-z)";
    r.spacing_utility(
        "translate-z",
        &["--translate", "--spacing"],
        move |v| {
            vec![
                translate_properties(),
                d("--tw-translate-z", v),
                d("translate", TR3),
            ]
        },
        true,
        false,
        Vec::new(),
    );
    r.static_utility(
        "translate-3d",
        vec![translate_properties(), d("translate", TR3)],
    );

    let scale_properties = || {
        at_root(vec![
            property("--tw-scale-x", Some("1"), None),
            property("--tw-scale-y", Some("1"), None),
            property("--tw-scale-z", Some("1"), None),
        ])
    };
    r.st("scale-none", &[("scale", "none")]);
    for negative in [true, false] {
        r.u.functional(
            if negative { "-scale" } else { "scale" },
            Rc::new(move |c, ds| {
                if c.value.is_none() || c.modifier.is_some() {
                    return Out::Undefined;
                }
                let value = match &c.value {
                    Some(UValue::Arbitrary { value, .. }) => {
                        let v = if negative {
                            format!("calc({value} * -1)")
                        } else {
                            value.clone()
                        };
                        return Out::Nodes(vec![d("scale", v)]);
                    }
                    Some(UValue::Named { value, .. }) => {
                        let mut v = ds.theme.resolve(Some(value), &["--scale"], 0);
                        if v.as_deref().is_none_or(|x| x.is_empty()) && is_positive_integer(value) {
                            v = Some(format!("{value}%"));
                        }
                        match v.filter(|x| !x.is_empty()) {
                            Some(v) => v,
                            None => return Out::Undefined,
                        }
                    }
                    None => unreachable!(),
                };
                let value = if negative {
                    format!("calc({value} * -1)")
                } else {
                    value
                };
                Out::Nodes(vec![
                    scale_properties(),
                    d("--tw-scale-x", &value),
                    d("--tw-scale-y", &value),
                    d("--tw-scale-z", &value),
                    d("scale", "var(--tw-scale-x) var(--tw-scale-y)"),
                ])
            }),
            Vec::new(),
        );
    }
    for axis in ["x", "y", "z"] {
        r.functional_utility(
            &format!("scale-{axis}"),
            Desc {
                supports_negative: true,
                theme_keys: vec!["--scale"],
                bare: bare(|v, _, _| {
                    if is_positive_integer(v) {
                        Some(format!("{v}%"))
                    } else {
                        None
                    }
                }),
                handle: h(move |v| {
                    vec![
                        scale_properties(),
                        d(&format!("--tw-scale-{axis}"), v),
                        d(
                            "scale",
                            format!(
                                "var(--tw-scale-x) var(--tw-scale-y){}",
                                if axis == "z" {
                                    " var(--tw-scale-z)"
                                } else {
                                    ""
                                }
                            ),
                        ),
                    ]
                }),
                ..Default::default()
            },
        );
    }
    r.static_utility(
        "scale-3d",
        vec![
            scale_properties(),
            d(
                "scale",
                "var(--tw-scale-x) var(--tw-scale-y) var(--tw-scale-z)",
            ),
        ],
    );

    r.st("rotate-none", &[("rotate", "none")]);
    for negative in [true, false] {
        r.u.functional(
            if negative { "-rotate" } else { "rotate" },
            Rc::new(move |c, ds| {
                if c.value.is_none() || c.modifier.is_some() {
                    return Out::Undefined;
                }
                let value = match &c.value {
                    Some(UValue::Arbitrary { value, data_type }) => {
                        let t = data_type
                            .clone()
                            .or_else(|| infer_data_type(value, &["angle", "vector"]));
                        if t.as_deref() == Some("vector") {
                            return Out::Nodes(vec![d(
                                "rotate",
                                format!("{value} var(--tw-rotate)"),
                            )]);
                        } else if t.as_deref() != Some("angle") {
                            return Out::Nodes(vec![d(
                                "rotate",
                                if negative {
                                    format!("calc({value} * -1)")
                                } else {
                                    value.clone()
                                },
                            )]);
                        }
                        value.clone()
                    }
                    Some(UValue::Named { value, .. }) => {
                        let mut v = ds.theme.resolve(Some(value), &["--rotate"], 0);
                        if v.as_deref().is_none_or(|x| x.is_empty()) && is_positive_integer(value) {
                            v = Some(format!("{value}deg"));
                        }
                        match v.filter(|x| !x.is_empty()) {
                            Some(v) => v,
                            None => return Out::Undefined,
                        }
                    }
                    None => unreachable!(),
                };
                Out::Nodes(vec![d(
                    "rotate",
                    if negative {
                        format!("calc({value} * -1)")
                    } else {
                        value
                    },
                )])
            }),
            Vec::new(),
        );
    }

    let transform_value = "var(--tw-rotate-x,) var(--tw-rotate-y,) var(--tw-rotate-z,) var(--tw-skew-x,) var(--tw-skew-y,)";
    let transform_properties = || {
        at_root(vec![
            property("--tw-rotate-x", None, None),
            property("--tw-rotate-y", None, None),
            property("--tw-rotate-z", None, None),
            property("--tw-skew-x", None, None),
            property("--tw-skew-y", None, None),
        ])
    };
    let deg_bare = || {
        bare(|v, _, _| {
            if is_positive_integer(v) {
                Some(format!("{v}deg"))
            } else {
                None
            }
        })
    };
    for axis in ["x", "y", "z"] {
        r.functional_utility(
            &format!("rotate-{axis}"),
            Desc {
                supports_negative: true,
                theme_keys: vec!["--rotate"],
                bare: deg_bare(),
                handle: h(move |v| {
                    vec![
                        transform_properties(),
                        d(
                            &format!("--tw-rotate-{axis}"),
                            format!("rotate{}({v})", axis.to_uppercase()),
                        ),
                        d("transform", transform_value),
                    ]
                }),
                ..Default::default()
            },
        );
    }
    r.functional_utility(
        "skew",
        Desc {
            supports_negative: true,
            theme_keys: vec!["--skew"],
            bare: deg_bare(),
            handle: h(move |v| {
                vec![
                    transform_properties(),
                    d("--tw-skew-x", format!("skewX({v})")),
                    d("--tw-skew-y", format!("skewY({v})")),
                    d("transform", transform_value),
                ]
            }),
            ..Default::default()
        },
    );
    for (axis, f) in [("x", "skewX"), ("y", "skewY")] {
        r.functional_utility(
            &format!("skew-{axis}"),
            Desc {
                supports_negative: true,
                theme_keys: vec!["--skew"],
                bare: deg_bare(),
                handle: h(move |v| {
                    vec![
                        transform_properties(),
                        d(&format!("--tw-skew-{axis}"), format!("{f}({v})")),
                        d("transform", transform_value),
                    ]
                }),
                ..Default::default()
            },
        );
    }
    r.u.functional(
        "transform",
        Rc::new(move |c, _| {
            if c.modifier.is_some() {
                return Out::Undefined;
            }
            let value = match &c.value {
                None => transform_value.to_string(),
                Some(UValue::Arbitrary { value, .. }) => value.clone(),
                _ => return Out::Undefined,
            };
            Out::Nodes(vec![transform_properties(), d("transform", value)])
        }),
        Vec::new(),
    );
    r.st("transform-cpu", &[("transform", transform_value)]);
    r.static_utility(
        "transform-gpu",
        vec![d("transform", format!("translateZ(0) {transform_value}"))],
    );
    r.st("transform-none", &[("transform", "none")]);

    r.functional_utility(
        "zoom",
        Desc {
            bare: bare(|v, _, _| {
                if is_positive_integer(v) {
                    Some(format!("{v}%"))
                } else {
                    None
                }
            }),
            handle: h(|v| vec![d("zoom", v)]),
            ..Default::default()
        },
    );

    r.st("transform-flat", &[("transform-style", "flat")]);
    r.st("transform-3d", &[("transform-style", "preserve-3d")]);
    r.st("transform-content", &[("transform-box", "content-box")]);
    r.st("transform-border", &[("transform-box", "border-box")]);
    r.st("transform-fill", &[("transform-box", "fill-box")]);
    r.st("transform-stroke", &[("transform-box", "stroke-box")]);
    r.st("transform-view", &[("transform-box", "view-box")]);
    r.st("backface-visible", &[("backface-visibility", "visible")]);
    r.st("backface-hidden", &[("backface-visibility", "hidden")]);

    for v in [
        "auto",
        "default",
        "pointer",
        "wait",
        "text",
        "move",
        "help",
        "not-allowed",
        "none",
        "context-menu",
        "progress",
        "cell",
        "crosshair",
        "vertical-text",
        "alias",
        "copy",
        "no-drop",
        "grab",
        "grabbing",
        "all-scroll",
        "col-resize",
        "row-resize",
        "n-resize",
        "e-resize",
        "s-resize",
        "w-resize",
        "ne-resize",
        "nw-resize",
        "se-resize",
        "sw-resize",
        "ew-resize",
        "ns-resize",
        "nesw-resize",
        "nwse-resize",
        "zoom-in",
        "zoom-out",
    ] {
        r.st(&format!("cursor-{v}"), &[("cursor", v)]);
    }
    r.functional_utility(
        "cursor",
        Desc {
            theme_keys: vec!["--cursor"],
            handle: h(|v| vec![d("cursor", v)]),
            ..Default::default()
        },
    );

    for v in ["auto", "none", "manipulation"] {
        r.st(&format!("touch-{v}"), &[("touch-action", v)]);
    }
    let touch_properties = || {
        at_root(vec![
            property("--tw-pan-x", None, None),
            property("--tw-pan-y", None, None),
            property("--tw-pinch-zoom", None, None),
        ])
    };
    const TOUCH: &str = "var(--tw-pan-x,) var(--tw-pan-y,) var(--tw-pinch-zoom,)";
    for v in ["x", "left", "right"] {
        r.static_utility(
            &format!("touch-pan-{v}"),
            vec![
                touch_properties(),
                d("--tw-pan-x", format!("pan-{v}")),
                d("touch-action", TOUCH),
            ],
        );
    }
    for v in ["y", "up", "down"] {
        r.static_utility(
            &format!("touch-pan-{v}"),
            vec![
                touch_properties(),
                d("--tw-pan-y", format!("pan-{v}")),
                d("touch-action", TOUCH),
            ],
        );
    }
    r.static_utility(
        "touch-pinch-zoom",
        vec![
            touch_properties(),
            d("--tw-pinch-zoom", "pinch-zoom"),
            d("touch-action", TOUCH),
        ],
    );

    for v in ["none", "text", "all", "auto"] {
        r.st(
            &format!("select-{v}"),
            &[("-webkit-user-select", v), ("user-select", v)],
        );
    }
    r.st("resize-none", &[("resize", "none")]);
    r.st("resize-x", &[("resize", "horizontal")]);
    r.st("resize-y", &[("resize", "vertical")]);
    r.st("resize", &[("resize", "both")]);

    r.st("snap-none", &[("scroll-snap-type", "none")]);
    let snap_properties = || {
        at_root(vec![property(
            "--tw-scroll-snap-strictness",
            Some("proximity"),
            Some("*"),
        )])
    };
    for v in ["x", "y", "both"] {
        r.static_utility(
            &format!("snap-{v}"),
            vec![
                snap_properties(),
                d(
                    "scroll-snap-type",
                    format!("{v} var(--tw-scroll-snap-strictness)"),
                ),
            ],
        );
    }
    r.static_utility(
        "snap-mandatory",
        vec![
            snap_properties(),
            d("--tw-scroll-snap-strictness", "mandatory"),
        ],
    );
    r.static_utility(
        "snap-proximity",
        vec![
            snap_properties(),
            d("--tw-scroll-snap-strictness", "proximity"),
        ],
    );
    r.st("snap-align-none", &[("scroll-snap-align", "none")]);
    r.st("snap-start", &[("scroll-snap-align", "start")]);
    r.st("snap-end", &[("scroll-snap-align", "end")]);
    r.st("snap-center", &[("scroll-snap-align", "center")]);
    r.st("snap-normal", &[("scroll-snap-stop", "normal")]);
    r.st("snap-always", &[("scroll-snap-stop", "always")]);

    for (ns, property) in [
        ("scroll-m", "scroll-margin"),
        ("scroll-mx", "scroll-margin-inline"),
        ("scroll-my", "scroll-margin-block"),
        ("scroll-ms", "scroll-margin-inline-start"),
        ("scroll-me", "scroll-margin-inline-end"),
        ("scroll-mbs", "scroll-margin-block-start"),
        ("scroll-mbe", "scroll-margin-block-end"),
        ("scroll-mt", "scroll-margin-top"),
        ("scroll-mr", "scroll-margin-right"),
        ("scroll-mb", "scroll-margin-bottom"),
        ("scroll-ml", "scroll-margin-left"),
    ] {
        r.spacing_utility(
            ns,
            &["--scroll-margin", "--spacing"],
            move |v| vec![d(property, v)],
            true,
            false,
            Vec::new(),
        );
    }
    for (ns, property) in [
        ("scroll-p", "scroll-padding"),
        ("scroll-px", "scroll-padding-inline"),
        ("scroll-py", "scroll-padding-block"),
        ("scroll-ps", "scroll-padding-inline-start"),
        ("scroll-pe", "scroll-padding-inline-end"),
        ("scroll-pbs", "scroll-padding-block-start"),
        ("scroll-pbe", "scroll-padding-block-end"),
        ("scroll-pt", "scroll-padding-top"),
        ("scroll-pr", "scroll-padding-right"),
        ("scroll-pb", "scroll-padding-bottom"),
        ("scroll-pl", "scroll-padding-left"),
    ] {
        r.spacing_utility(
            ns,
            &["--scroll-padding", "--spacing"],
            move |v| vec![d(property, v)],
            false,
            false,
            Vec::new(),
        );
    }

    r.st("list-inside", &[("list-style-position", "inside")]);
    r.st("list-outside", &[("list-style-position", "outside")]);
    r.functional_utility(
        "list",
        Desc {
            theme_keys: vec!["--list-style-type"],
            handle: h(|v| vec![d("list-style-type", v)]),
            static_values: sv(&[
                ("none", &[("list-style-type", "none")]),
                ("disc", &[("list-style-type", "disc")]),
                ("decimal", &[("list-style-type", "decimal")]),
            ]),
            ..Default::default()
        },
    );
    r.functional_utility(
        "list-image",
        Desc {
            theme_keys: vec!["--list-style-image"],
            handle: h(|v| vec![d("list-style-image", v)]),
            static_values: sv(&[("none", &[("list-style-image", "none")])]),
            ..Default::default()
        },
    );
    r.st("appearance-none", &[("appearance", "none")]);
    r.st("appearance-auto", &[("appearance", "auto")]);
    for (n, v) in [
        ("normal", "normal"),
        ("dark", "dark"),
        ("light", "light"),
        ("light-dark", "light dark"),
        ("only-dark", "only dark"),
        ("only-light", "only light"),
    ] {
        r.st(&format!("scheme-{n}"), &[("color-scheme", v)]);
    }
    r.functional_utility(
        "columns",
        Desc {
            theme_keys: vec!["--columns", "--container"],
            bare: integer_bare(),
            handle: h(|v| vec![d("columns", v)]),
            static_values: sv(&[("auto", &[("columns", "auto")])]),
            ..Default::default()
        },
    );
    for v in [
        "auto",
        "avoid",
        "all",
        "avoid-page",
        "page",
        "left",
        "right",
        "column",
    ] {
        r.st(&format!("break-before-{v}"), &[("break-before", v)]);
    }
    for v in ["auto", "avoid", "avoid-page", "avoid-column"] {
        r.st(&format!("break-inside-{v}"), &[("break-inside", v)]);
    }
    for v in [
        "auto",
        "avoid",
        "all",
        "avoid-page",
        "page",
        "left",
        "right",
        "column",
    ] {
        r.st(&format!("break-after-{v}"), &[("break-after", v)]);
    }
    r.st("grid-flow-row", &[("grid-auto-flow", "row")]);
    r.st("grid-flow-col", &[("grid-auto-flow", "column")]);
    r.st("grid-flow-dense", &[("grid-auto-flow", "dense")]);
    r.st("grid-flow-row-dense", &[("grid-auto-flow", "row dense")]);
    r.st("grid-flow-col-dense", &[("grid-auto-flow", "column dense")]);
    for (root, key, property) in [
        ("auto-cols", "--grid-auto-columns", "grid-auto-columns"),
        ("auto-rows", "--grid-auto-rows", "grid-auto-rows"),
    ] {
        r.functional_utility(
            root,
            Desc {
                theme_keys: vec![key],
                bare: bare(|v, _, theme| {
                    theme
                        .resolve(None, &["--spacing"], 0)
                        .filter(|s| !s.is_empty())?;
                    if !is_valid_spacing_multiplier(v) {
                        return None;
                    }
                    Some(format!("--spacing({v})"))
                }),
                handle: h(move |v| vec![d(property, v)]),
                static_values: [
                    ("auto", "auto"),
                    ("min", "min-content"),
                    ("max", "max-content"),
                    ("fr", "minmax(0, 1fr)"),
                ]
                .iter()
                .map(|(k, v)| (k.to_string(), vec![d(property, *v)]))
                .collect(),
                ..Default::default()
            },
        );
    }
    for (root, key, property) in [
        (
            "grid-cols",
            "--grid-template-columns",
            "grid-template-columns",
        ),
        ("grid-rows", "--grid-template-rows", "grid-template-rows"),
    ] {
        r.functional_utility(
            root,
            Desc {
                theme_keys: vec![key],
                bare: bare(|v, _, _| {
                    if is_strict_positive_integer(v) {
                        Some(format!("repeat({v}, minmax(0, 1fr))"))
                    } else {
                        None
                    }
                }),
                handle: h(move |v| vec![d(property, v)]),
                static_values: [("none", "none"), ("subgrid", "subgrid")]
                    .iter()
                    .map(|(k, v)| (k.to_string(), vec![d(property, *v)]))
                    .collect(),
                ..Default::default()
            },
        );
    }

    r.st("flex-row", &[("flex-direction", "row")]);
    r.st("flex-row-reverse", &[("flex-direction", "row-reverse")]);
    r.st("flex-col", &[("flex-direction", "column")]);
    r.st("flex-col-reverse", &[("flex-direction", "column-reverse")]);
    r.st("flex-wrap", &[("flex-wrap", "wrap")]);
    r.st("flex-nowrap", &[("flex-wrap", "nowrap")]);
    r.st("flex-wrap-reverse", &[("flex-wrap", "wrap-reverse")]);

    for (n, v) in [
        ("center", "center"),
        ("start", "start"),
        ("end", "end"),
        ("center-safe", "safe center"),
        ("end-safe", "safe end"),
        ("between", "space-between"),
        ("around", "space-around"),
        ("evenly", "space-evenly"),
        ("baseline", "baseline"),
        ("stretch", "stretch"),
    ] {
        r.st(&format!("place-content-{n}"), &[("place-content", v)]);
    }
    for (n, v) in [
        ("center", "center"),
        ("start", "start"),
        ("end", "end"),
        ("center-safe", "safe center"),
        ("end-safe", "safe end"),
        ("baseline", "baseline"),
        ("stretch", "stretch"),
    ] {
        r.st(&format!("place-items-{n}"), &[("place-items", v)]);
    }
    for (n, v) in [
        ("normal", "normal"),
        ("center", "center"),
        ("start", "flex-start"),
        ("end", "flex-end"),
        ("center-safe", "safe center"),
        ("end-safe", "safe flex-end"),
        ("between", "space-between"),
        ("around", "space-around"),
        ("evenly", "space-evenly"),
        ("baseline", "baseline"),
        ("stretch", "stretch"),
    ] {
        r.st(&format!("content-{n}"), &[("align-content", v)]);
    }
    for (n, v) in [
        ("center", "center"),
        ("start", "flex-start"),
        ("end", "flex-end"),
        ("center-safe", "safe center"),
        ("end-safe", "safe flex-end"),
        ("baseline", "baseline"),
        ("baseline-last", "last baseline"),
        ("stretch", "stretch"),
    ] {
        r.st(&format!("items-{n}"), &[("align-items", v)]);
    }
    for (n, v) in [
        ("normal", "normal"),
        ("center", "center"),
        ("start", "flex-start"),
        ("end", "flex-end"),
        ("center-safe", "safe center"),
        ("end-safe", "safe flex-end"),
        ("between", "space-between"),
        ("around", "space-around"),
        ("evenly", "space-evenly"),
        ("baseline", "baseline"),
        ("stretch", "stretch"),
    ] {
        r.st(&format!("justify-{n}"), &[("justify-content", v)]);
    }
    for (n, v) in [
        ("normal", "normal"),
        ("center", "center"),
        ("start", "start"),
        ("end", "end"),
        ("center-safe", "safe center"),
        ("end-safe", "safe end"),
        ("stretch", "stretch"),
    ] {
        r.st(&format!("justify-items-{n}"), &[("justify-items", v)]);
    }

    r.spacing_utility(
        "gap",
        &["--gap", "--spacing"],
        |v| vec![d("gap", v)],
        false,
        false,
        Vec::new(),
    );
    r.spacing_utility(
        "gap-x",
        &["--gap", "--spacing"],
        |v| vec![d("column-gap", v)],
        false,
        false,
        Vec::new(),
    );
    r.spacing_utility(
        "gap-y",
        &["--gap", "--spacing"],
        |v| vec![d("row-gap", v)],
        false,
        false,
        Vec::new(),
    );

    for (axis, sort, start, end) in [
        ("x", "row-gap", "margin-inline-start", "margin-inline-end"),
        ("y", "column-gap", "margin-block-start", "margin-block-end"),
    ] {
        r.spacing_utility(
            &format!("space-{axis}"),
            &["--space", "--spacing"],
            move |v| {
                let zero = is_zero_spacing(v);
                let rev = format!("--tw-space-{axis}-reverse");
                vec![
                    at_root(vec![property(&rev, Some("0"), None)]),
                    rule(
                        ":where(& > :not(:last-child))",
                        vec![
                            d("--tw-sort", sort),
                            d(&rev, "0"),
                            d(
                                start,
                                if zero {
                                    "0".to_string()
                                } else {
                                    format!("calc({v} * var({rev}))")
                                },
                            ),
                            d(
                                end,
                                if zero {
                                    "0".to_string()
                                } else {
                                    format!("calc({v} * calc(1 - var({rev})))")
                                },
                            ),
                        ],
                    ),
                ]
            },
            true,
            false,
            Vec::new(),
        );
    }
    for (axis, sort) in [("x", "row-gap"), ("y", "column-gap")] {
        let rev = format!("--tw-space-{axis}-reverse");
        r.static_utility(
            &format!("space-{axis}-reverse"),
            vec![
                at_root(vec![property(&rev, Some("0"), None)]),
                rule(
                    ":where(& > :not(:last-child))",
                    vec![d("--tw-sort", sort), d(&rev, "1")],
                ),
            ],
        );
    }

    r.st("accent-auto", &[("accent-color", "auto")]);
    r.color_utility("accent", &["--accent-color", "--color"], |v| {
        vec![d("accent-color", v)]
    });
    r.color_utility("caret", &["--caret-color", "--color"], |v| {
        vec![d("caret-color", v)]
    });
    r.color_utility(
        "divide",
        &["--divide-color", "--border-color", "--color"],
        |v| {
            vec![rule(
                ":where(& > :not(:last-child))",
                vec![d("--tw-sort", "divide-color"), d("border-color", v)],
            )]
        },
    );

    for (n, v) in [
        ("auto", "auto"),
        ("start", "start"),
        ("end", "end"),
        ("center", "center"),
        ("end-safe", "safe end"),
        ("center-safe", "safe center"),
        ("stretch", "stretch"),
    ] {
        r.st(&format!("place-self-{n}"), &[("place-self", v)]);
    }
    for (n, v) in [
        ("auto", "auto"),
        ("start", "flex-start"),
        ("end", "flex-end"),
        ("center", "center"),
        ("end-safe", "safe flex-end"),
        ("center-safe", "safe center"),
        ("stretch", "stretch"),
        ("baseline", "baseline"),
        ("baseline-last", "last baseline"),
    ] {
        r.st(&format!("self-{n}"), &[("align-self", v)]);
    }
    for (n, v) in [
        ("auto", "auto"),
        ("start", "flex-start"),
        ("end", "flex-end"),
        ("center", "center"),
        ("end-safe", "safe flex-end"),
        ("center-safe", "safe center"),
        ("stretch", "stretch"),
    ] {
        r.st(&format!("justify-self-{n}"), &[("justify-self", v)]);
    }
    for v in ["auto", "hidden", "clip", "visible", "scroll"] {
        r.st(&format!("overflow-{v}"), &[("overflow", v)]);
        r.st(&format!("overflow-x-{v}"), &[("overflow-x", v)]);
        r.st(&format!("overflow-y-{v}"), &[("overflow-y", v)]);
    }
    for v in ["auto", "contain", "none"] {
        r.st(&format!("overscroll-{v}"), &[("overscroll-behavior", v)]);
        r.st(
            &format!("overscroll-x-{v}"),
            &[("overscroll-behavior-x", v)],
        );
        r.st(
            &format!("overscroll-y-{v}"),
            &[("overscroll-behavior-y", v)],
        );
    }
    r.st("scroll-auto", &[("scroll-behavior", "auto")]);
    r.st("scroll-smooth", &[("scroll-behavior", "smooth")]);
    r.st("scrollbar-auto", &[("scrollbar-width", "auto")]);
    r.st("scrollbar-thin", &[("scrollbar-width", "thin")]);
    r.st("scrollbar-none", &[("scrollbar-width", "none")]);
    let scrollbar_properties = || {
        at_root(vec![
            property("--tw-scrollbar-thumb", Some("#0000"), Some("<color>")),
            property("--tw-scrollbar-track", Some("#0000"), Some("<color>")),
        ])
    };
    for which in ["thumb", "track"] {
        r.color_utility(&format!("scrollbar-{which}"), &["--color"], move |v| {
            vec![
                scrollbar_properties(),
                d(&format!("--tw-scrollbar-{which}"), v),
                d(
                    "scrollbar-color",
                    "var(--tw-scrollbar-thumb) var(--tw-scrollbar-track)",
                ),
            ]
        });
    }
    r.st("scrollbar-gutter-auto", &[("scrollbar-gutter", "auto")]);
    r.st("scrollbar-gutter-stable", &[("scrollbar-gutter", "stable")]);
    r.st(
        "scrollbar-gutter-both",
        &[("scrollbar-gutter", "stable both-edges")],
    );

    r.st(
        "truncate",
        &[
            ("overflow", "hidden"),
            ("text-overflow", "ellipsis"),
            ("white-space", "nowrap"),
        ],
    );
    r.st("text-ellipsis", &[("text-overflow", "ellipsis")]);
    r.st("text-clip", &[("text-overflow", "clip")]);
    for v in ["none", "manual", "auto"] {
        r.st(
            &format!("hyphens-{v}"),
            &[("-webkit-hyphens", v), ("hyphens", v)],
        );
    }
    for v in [
        "normal",
        "nowrap",
        "pre",
        "pre-line",
        "pre-wrap",
        "break-spaces",
    ] {
        r.st(&format!("whitespace-{v}"), &[("white-space", v)]);
    }
    r.functional_utility(
        "tab",
        Desc {
            bare: integer_bare(),
            handle: h(|v| vec![d("tab-size", v)]),
            ..Default::default()
        },
    );
    for v in ["wrap", "nowrap", "balance", "pretty"] {
        r.st(&format!("text-{v}"), &[("text-wrap", v)]);
    }
    r.st(
        "break-normal",
        &[("overflow-wrap", "normal"), ("word-break", "normal")],
    );
    r.st("break-all", &[("word-break", "break-all")]);
    r.st("break-keep", &[("word-break", "keep-all")]);
    r.st("wrap-anywhere", &[("overflow-wrap", "anywhere")]);
    r.st("wrap-break-word", &[("overflow-wrap", "break-word")]);
    r.st("wrap-normal", &[("overflow-wrap", "normal")]);

    for (root, properties) in [
        ("rounded", &["border-radius"][..]),
        (
            "rounded-s",
            &["border-start-start-radius", "border-end-start-radius"][..],
        ),
        (
            "rounded-e",
            &["border-start-end-radius", "border-end-end-radius"][..],
        ),
        (
            "rounded-t",
            &["border-top-left-radius", "border-top-right-radius"][..],
        ),
        (
            "rounded-r",
            &["border-top-right-radius", "border-bottom-right-radius"][..],
        ),
        (
            "rounded-b",
            &["border-bottom-right-radius", "border-bottom-left-radius"][..],
        ),
        (
            "rounded-l",
            &["border-top-left-radius", "border-bottom-left-radius"][..],
        ),
        ("rounded-ss", &["border-start-start-radius"][..]),
        ("rounded-se", &["border-start-end-radius"][..]),
        ("rounded-ee", &["border-end-end-radius"][..]),
        ("rounded-es", &["border-end-start-radius"][..]),
        ("rounded-tl", &["border-top-left-radius"][..]),
        ("rounded-tr", &["border-top-right-radius"][..]),
        ("rounded-br", &["border-bottom-right-radius"][..]),
        ("rounded-bl", &["border-bottom-left-radius"][..]),
    ] {
        r.functional_utility(
            root,
            Desc {
                theme_keys: vec!["--radius"],
                handle: h(move |v| properties.iter().map(|p| d(p, v)).collect()),
                static_values: vec![
                    (
                        "none".into(),
                        properties.iter().map(|p| d(p, "0")).collect(),
                    ),
                    (
                        "full".into(),
                        properties
                            .iter()
                            .map(|p| d(p, "calc(infinity * 1px)"))
                            .collect(),
                    ),
                ],
                ..Default::default()
            },
        );
    }
    for v in ["solid", "dashed", "dotted", "double", "hidden", "none"] {
        r.st(
            &format!("border-{v}"),
            &[("--tw-border-style", v), ("border-style", v)],
        );
    }

    let border_properties = || at_root(vec![property("--tw-border-style", Some("solid"), None)]);
    for (root, side) in [
        ("border", ""),
        ("border-x", "-inline"),
        ("border-y", "-block"),
        ("border-s", "-inline-start"),
        ("border-e", "-inline-end"),
        ("border-bs", "-block-start"),
        ("border-be", "-block-end"),
        ("border-t", "-top"),
        ("border-r", "-right"),
        ("border-b", "-bottom"),
        ("border-l", "-left"),
    ] {
        let width = move |v: &str| {
            vec![
                border_properties(),
                d(&format!("border{side}-style"), "var(--tw-border-style)"),
                d(&format!("border{side}-width"), v),
            ]
        };
        let color = move |v: &str| vec![d(&format!("border{side}-color"), v)];
        r.u.functional(
            root,
            Rc::new(move |c, ds| {
                let theme = &ds.theme;
                let Some(value) = &c.value else {
                    if c.modifier.is_some() {
                        return Out::Undefined;
                    }
                    let v = theme
                        .get(&["--default-border-width"])
                        .unwrap_or_else(|| "1px".into());
                    return Out::Nodes(width(&v));
                };
                match value {
                    UValue::Arbitrary { value, data_type } => {
                        let t = data_type
                            .clone()
                            .or_else(|| infer_data_type(value, &["color", "line-width", "length"]));
                        match t.as_deref() {
                            Some("line-width") | Some("length") => {
                                if c.modifier.is_some() {
                                    return Out::Undefined;
                                }
                                Out::Nodes(width(value))
                            }
                            _ => match as_color(value, c.modifier.as_ref(), theme) {
                                Some(v) => Out::Nodes(color(&v)),
                                None => Out::Undefined,
                            },
                        }
                    }
                    UValue::Named { value, .. } => {
                        if let Some(v) =
                            resolve_theme_color(c, theme, &["--border-color", "--color"])
                                .filter(|v| !v.is_empty())
                        {
                            return Out::Nodes(color(&v));
                        }
                        if c.modifier.is_some() {
                            return Out::Undefined;
                        }
                        if let Some(v) = theme
                            .resolve(Some(value), &["--border-width"], 0)
                            .filter(|v| !v.is_empty())
                        {
                            return Out::Nodes(width(&v));
                        }
                        if is_positive_integer(value) {
                            return Out::Nodes(width(&format!("{value}px")));
                        }
                        Out::Undefined
                    }
                }
            }),
            Vec::new(),
        );
    }

    let default_border = theme
        .get(&["--default-border-width"])
        .unwrap_or_else(|| "1px".into());
    for axis in ["x", "y"] {
        r.functional_utility(
            &format!("divide-{axis}"),
            Desc {
                default_value: Some(Some(default_border.clone())),
                theme_keys: vec!["--divide-width", "--border-width"],
                bare: bare(|v, _, _| {
                    if is_positive_integer(v) {
                        Some(format!("{v}px"))
                    } else {
                        None
                    }
                }),
                handle: h(move |v| {
                    let rev = format!("--tw-divide-{axis}-reverse");
                    let mut decls = vec![
                        d("--tw-sort", format!("divide-{axis}-width")),
                        border_properties(),
                        d(&rev, "0"),
                    ];
                    if axis == "x" {
                        decls.push(d("border-inline-style", "var(--tw-border-style)"));
                        decls.push(d(
                            "border-inline-start-width",
                            format!("calc({v} * var({rev}))"),
                        ));
                        decls.push(d(
                            "border-inline-end-width",
                            format!("calc({v} * calc(1 - var({rev})))"),
                        ));
                    } else {
                        decls.push(d("border-bottom-style", "var(--tw-border-style)"));
                        decls.push(d("border-top-style", "var(--tw-border-style)"));
                        decls.push(d("border-top-width", format!("calc({v} * var({rev}))")));
                        decls.push(d(
                            "border-bottom-width",
                            format!("calc({v} * calc(1 - var({rev})))"),
                        ));
                    }
                    vec![
                        at_root(vec![property(&rev, Some("0"), None)]),
                        rule(":where(& > :not(:last-child))", decls),
                    ]
                }),
                ..Default::default()
            },
        );
    }
    for axis in ["x", "y"] {
        let rev = format!("--tw-divide-{axis}-reverse");
        r.static_utility(
            &format!("divide-{axis}-reverse"),
            vec![
                at_root(vec![property(&rev, Some("0"), None)]),
                rule(":where(& > :not(:last-child))", vec![d(&rev, "1")]),
            ],
        );
    }
    for v in ["solid", "dashed", "dotted", "double", "none"] {
        r.static_utility(
            &format!("divide-{v}"),
            vec![rule(
                ":where(& > :not(:last-child))",
                vec![
                    d("--tw-sort", "divide-style"),
                    d("--tw-border-style", v),
                    d("border-style", v),
                ],
            )],
        );
    }

    r.st("bg-auto", &[("background-size", "auto")]);
    r.st("bg-cover", &[("background-size", "cover")]);
    r.st("bg-contain", &[("background-size", "contain")]);
    r.functional_utility(
        "bg-size",
        Desc {
            handle: Some(Rc::new(|v, _, _| {
                if v.is_empty() {
                    None
                } else {
                    Some(vec![d("background-size", v)])
                }
            })),
            ..Default::default()
        },
    );
    r.st("bg-fixed", &[("background-attachment", "fixed")]);
    r.st("bg-local", &[("background-attachment", "local")]);
    r.st("bg-scroll", &[("background-attachment", "scroll")]);
    for (n, v) in [
        ("top", "top"),
        ("top-left", "left top"),
        ("top-right", "right top"),
        ("bottom", "bottom"),
        ("bottom-left", "left bottom"),
        ("bottom-right", "right bottom"),
        ("left", "left"),
        ("right", "right"),
        ("center", "center"),
    ] {
        r.st(&format!("bg-{n}"), &[("background-position", v)]);
    }
    r.functional_utility(
        "bg-position",
        Desc {
            handle: Some(Rc::new(|v, _, _| {
                if v.is_empty() {
                    None
                } else {
                    Some(vec![d("background-position", v)])
                }
            })),
            ..Default::default()
        },
    );
    for (n, v) in [
        ("repeat", "repeat"),
        ("no-repeat", "no-repeat"),
        ("repeat-x", "repeat-x"),
        ("repeat-y", "repeat-y"),
        ("repeat-round", "round"),
        ("repeat-space", "space"),
    ] {
        r.st(&format!("bg-{n}"), &[("background-repeat", v)]);
    }
    r.st("bg-none", &[("background-image", "none")]);

    fn interpolation(modifier: Option<&Modifier>) -> String {
        match modifier {
            Some(m) if !m.arbitrary => match m.value.as_str() {
                "longer" | "shorter" | "increasing" | "decreasing" => {
                    format!("in oklch {} hue", m.value)
                }
                v => format!("in {v}"),
            },
            Some(m) => m.value.clone(),
            None => "in oklab".into(),
        }
    }
    const DIRECTIONS: &[(&str, &str)] = &[
        ("to-t", "to top"),
        ("to-tr", "to top right"),
        ("to-r", "to right"),
        ("to-br", "to bottom right"),
        ("to-b", "to bottom"),
        ("to-bl", "to bottom left"),
        ("to-l", "to left"),
        ("to-tl", "to top left"),
    ];
    for negative in [true, false] {
        r.u.functional(
            if negative { "-bg-linear" } else { "bg-linear" },
            Rc::new(move |c, _| {
                let Some(value) = &c.value else {
                    return Out::Undefined;
                };
                match value {
                    UValue::Arbitrary { value, data_type } => {
                        if c.modifier.is_some() {
                            return Out::Undefined;
                        }
                        let t = data_type
                            .clone()
                            .or_else(|| infer_data_type(value, &["angle"]));
                        let value = if t.as_deref() == Some("angle") {
                            if negative {
                                format!("calc({value} * -1)")
                            } else {
                                value.clone()
                            }
                        } else {
                            if negative {
                                return Out::Undefined;
                            }
                            value.clone()
                        };
                        Out::Nodes(vec![
                            d("--tw-gradient-position", &value),
                            d(
                                "background-image",
                                format!("linear-gradient(var(--tw-gradient-stops,{value}))"),
                            ),
                        ])
                    }
                    UValue::Named { value, .. } => {
                        let value = match DIRECTIONS.iter().find(|(k, _)| k == value) {
                            Some((_, dir)) if !negative => dir.to_string(),
                            _ if is_positive_integer(value) => {
                                if negative {
                                    format!("calc({value}deg * -1)")
                                } else {
                                    format!("{value}deg")
                                }
                            }
                            _ => return Out::Undefined,
                        };
                        let method = interpolation(c.modifier.as_ref());
                        Out::Nodes(vec![
                            d("--tw-gradient-position", &value),
                            at_rule(
                                "@supports",
                                "(background-image: linear-gradient(in lab, red, red))",
                                vec![d("--tw-gradient-position", format!("{value} {method}"))],
                            ),
                            d(
                                "background-image",
                                "linear-gradient(var(--tw-gradient-stops))",
                            ),
                        ])
                    }
                }
            }),
            Vec::new(),
        );
    }
    for negative in [true, false] {
        r.u.functional(
            if negative { "-bg-conic" } else { "bg-conic" },
            Rc::new(move |c, _| {
                if let Some(UValue::Arbitrary { value, .. }) = &c.value {
                    if c.modifier.is_some() {
                        return Out::Undefined;
                    }
                    return Out::Nodes(vec![
                        d("--tw-gradient-position", value),
                        d(
                            "background-image",
                            format!("conic-gradient(var(--tw-gradient-stops,{value}))"),
                        ),
                    ]);
                }
                let method = interpolation(c.modifier.as_ref());
                let Some(value) = named(c) else {
                    return Out::Nodes(vec![
                        d("--tw-gradient-position", method),
                        d(
                            "background-image",
                            "conic-gradient(var(--tw-gradient-stops))",
                        ),
                    ]);
                };
                if !is_positive_integer(value) {
                    return Out::Undefined;
                }
                let value = if negative {
                    format!("calc({value}deg * -1)")
                } else {
                    format!("{value}deg")
                };
                Out::Nodes(vec![
                    d("--tw-gradient-position", format!("from {value} {method}")),
                    d(
                        "background-image",
                        "conic-gradient(var(--tw-gradient-stops))",
                    ),
                ])
            }),
            Vec::new(),
        );
    }
    r.u.functional(
        "bg-radial",
        Rc::new(|c, _| match &c.value {
            None => Out::Nodes(vec![
                d("--tw-gradient-position", interpolation(c.modifier.as_ref())),
                d(
                    "background-image",
                    "radial-gradient(var(--tw-gradient-stops))",
                ),
            ]),
            Some(UValue::Arbitrary { value, .. }) => {
                if c.modifier.is_some() {
                    return Out::Undefined;
                }
                Out::Nodes(vec![
                    d("--tw-gradient-position", value),
                    d(
                        "background-image",
                        format!("radial-gradient(var(--tw-gradient-stops,{value}))"),
                    ),
                ])
            }
            _ => Out::Undefined,
        }),
        Vec::new(),
    );
    r.u.functional(
        "bg",
        Rc::new(|c, ds| {
            let theme = &ds.theme;
            let Some(value) = &c.value else {
                return Out::Undefined;
            };
            if let UValue::Arbitrary { value, data_type } = value {
                let t = data_type.clone().or_else(|| {
                    infer_data_type(
                        value,
                        &[
                            "image",
                            "color",
                            "percentage",
                            "position",
                            "bg-size",
                            "length",
                            "url",
                        ],
                    )
                });
                return match t.as_deref() {
                    Some("percentage") | Some("position") => {
                        if c.modifier.is_some() {
                            return Out::Undefined;
                        }
                        Out::Nodes(vec![d("background-position", value)])
                    }
                    Some("bg-size") | Some("length") | Some("size") => {
                        if c.modifier.is_some() {
                            return Out::Undefined;
                        }
                        Out::Nodes(vec![d("background-size", value)])
                    }
                    Some("image") | Some("url") => {
                        if c.modifier.is_some() {
                            return Out::Undefined;
                        }
                        Out::Nodes(vec![d("background-image", value)])
                    }
                    _ => match as_color(value, c.modifier.as_ref(), theme) {
                        Some(v) => Out::Nodes(vec![d("background-color", v)]),
                        None => Out::Undefined,
                    },
                };
            }
            if let Some(v) = resolve_theme_color(c, theme, &["--background-color", "--color"])
                .filter(|v| !v.is_empty())
            {
                return Out::Nodes(vec![d("background-color", v)]);
            }
            if c.modifier.is_some() {
                return Out::Undefined;
            }
            if let Some(v) = theme
                .resolve(named(c), &["--background-image"], 0)
                .filter(|v| !v.is_empty())
            {
                return Out::Nodes(vec![d("background-image", v)]);
            }
            Out::Undefined
        }),
        Vec::new(),
    );

    let gradient_stop_properties = || {
        at_root(vec![
            property("--tw-gradient-position", None, None),
            property("--tw-gradient-from", Some("#0000"), Some("<color>")),
            property("--tw-gradient-via", Some("#0000"), Some("<color>")),
            property("--tw-gradient-to", Some("#0000"), Some("<color>")),
            property("--tw-gradient-stops", None, None),
            property("--tw-gradient-via-stops", None, None),
            property(
                "--tw-gradient-from-position",
                Some("0%"),
                Some("<length-percentage>"),
            ),
            property(
                "--tw-gradient-via-position",
                Some("50%"),
                Some("<length-percentage>"),
            ),
            property(
                "--tw-gradient-to-position",
                Some("100%"),
                Some("<length-percentage>"),
            ),
        ])
    };
    fn gradient_stop(
        r: &mut Reg,
        root: &str,
        color: impl Fn(&str) -> Vec<Node> + 'static,
        position: impl Fn(&str) -> Vec<Node> + 'static,
    ) {
        r.u.functional(
            root,
            Rc::new(move |c, ds| {
                let theme = &ds.theme;
                let Some(value) = &c.value else {
                    return Out::Undefined;
                };
                if let UValue::Arbitrary { value, data_type } = value {
                    let t = data_type
                        .clone()
                        .or_else(|| infer_data_type(value, &["color", "length", "percentage"]));
                    return match t.as_deref() {
                        Some("length") | Some("percentage") => {
                            if c.modifier.is_some() {
                                return Out::Undefined;
                            }
                            Out::Nodes(position(value))
                        }
                        _ => match as_color(value, c.modifier.as_ref(), theme) {
                            Some(v) => Out::Nodes(color(&v)),
                            None => Out::Undefined,
                        },
                    };
                }
                if let Some(v) = resolve_theme_color(c, theme, &["--background-color", "--color"])
                    .filter(|v| !v.is_empty())
                {
                    return Out::Nodes(color(&v));
                }
                if c.modifier.is_some() {
                    return Out::Undefined;
                }
                let v = named(c).unwrap();
                if let Some(p) = theme
                    .resolve(Some(v), &["--gradient-color-stop-positions"], 0)
                    .filter(|v| !v.is_empty())
                {
                    return Out::Nodes(position(&p));
                } else if v.ends_with('%') && is_positive_integer(&v[..v.len() - 1]) {
                    return Out::Nodes(position(v));
                }
                Out::Undefined
            }),
            Vec::new(),
        );
    }
    const STOPS: &str = "var(--tw-gradient-via-stops, var(--tw-gradient-position), var(--tw-gradient-from) var(--tw-gradient-from-position), var(--tw-gradient-to) var(--tw-gradient-to-position))";
    gradient_stop(
        r,
        "from",
        move |v| {
            vec![
                gradient_stop_properties(),
                d("--tw-sort", "--tw-gradient-from"),
                d("--tw-gradient-from", v),
                d("--tw-gradient-stops", STOPS),
            ]
        },
        move |v| {
            vec![
                gradient_stop_properties(),
                d("--tw-gradient-from-position", v),
            ]
        },
    );
    r.st("via-none", &[("--tw-gradient-via-stops", "initial")]);
    gradient_stop(
        r,
        "via",
        move |v| {
            vec![
                gradient_stop_properties(),
                d("--tw-sort", "--tw-gradient-via"),
                d("--tw-gradient-via", v),
                d(
                    "--tw-gradient-via-stops",
                    "var(--tw-gradient-position), var(--tw-gradient-from) var(--tw-gradient-from-position), var(--tw-gradient-via) var(--tw-gradient-via-position), var(--tw-gradient-to) var(--tw-gradient-to-position)",
                ),
                d("--tw-gradient-stops", "var(--tw-gradient-via-stops)"),
            ]
        },
        move |v| {
            vec![
                gradient_stop_properties(),
                d("--tw-gradient-via-position", v),
            ]
        },
    );
    gradient_stop(
        r,
        "to",
        move |v| {
            vec![
                gradient_stop_properties(),
                d("--tw-sort", "--tw-gradient-to"),
                d("--tw-gradient-to", v),
                d("--tw-gradient-stops", STOPS),
            ]
        },
        move |v| {
            vec![
                gradient_stop_properties(),
                d("--tw-gradient-to-position", v),
            ]
        },
    );

    r.st("mask-none", &[("mask-image", "none")]);
    r.u.functional(
        "mask",
        Rc::new(|c, _| {
            let Some(UValue::Arbitrary { value, data_type }) = &c.value else {
                return Out::Undefined;
            };
            if c.modifier.is_some() {
                return Out::Undefined;
            }
            let t = data_type.clone().or_else(|| {
                infer_data_type(
                    value,
                    &[
                        "image",
                        "percentage",
                        "position",
                        "bg-size",
                        "length",
                        "url",
                    ],
                )
            });
            Out::Nodes(match t.as_deref() {
                Some("percentage") | Some("position") => vec![d("mask-position", value)],
                Some("bg-size") | Some("length") | Some("size") => vec![d("mask-size", value)],
                _ => vec![d("mask-image", value)],
            })
        }),
        Vec::new(),
    );
    for (n, p, v) in [
        ("add", "mask-composite", "add"),
        ("subtract", "mask-composite", "subtract"),
        ("intersect", "mask-composite", "intersect"),
        ("exclude", "mask-composite", "exclude"),
        ("alpha", "mask-mode", "alpha"),
        ("luminance", "mask-mode", "luminance"),
        ("match", "mask-mode", "match-source"),
        ("type-alpha", "mask-type", "alpha"),
        ("type-luminance", "mask-type", "luminance"),
        ("auto", "mask-size", "auto"),
        ("cover", "mask-size", "cover"),
        ("contain", "mask-size", "contain"),
    ] {
        r.st(&format!("mask-{n}"), &[(p, v)]);
    }
    r.functional_utility(
        "mask-size",
        Desc {
            handle: Some(Rc::new(|v, _, _| {
                if v.is_empty() {
                    None
                } else {
                    Some(vec![d("mask-size", v)])
                }
            })),
            ..Default::default()
        },
    );
    for (n, v) in [
        ("top", "top"),
        ("top-left", "left top"),
        ("top-right", "right top"),
        ("bottom", "bottom"),
        ("bottom-left", "left bottom"),
        ("bottom-right", "right bottom"),
        ("left", "left"),
        ("right", "right"),
        ("center", "center"),
    ] {
        r.st(&format!("mask-{n}"), &[("mask-position", v)]);
    }
    r.functional_utility(
        "mask-position",
        Desc {
            handle: Some(Rc::new(|v, _, _| {
                if v.is_empty() {
                    None
                } else {
                    Some(vec![d("mask-position", v)])
                }
            })),
            ..Default::default()
        },
    );
    for (n, v) in [
        ("repeat", "repeat"),
        ("no-repeat", "no-repeat"),
        ("repeat-x", "repeat-x"),
        ("repeat-y", "repeat-y"),
        ("repeat-round", "round"),
        ("repeat-space", "space"),
    ] {
        r.st(&format!("mask-{n}"), &[("mask-repeat", v)]);
    }
    for (n, v) in [
        ("border", "border-box"),
        ("padding", "padding-box"),
        ("content", "content-box"),
        ("fill", "fill-box"),
        ("stroke", "stroke-box"),
        ("view", "view-box"),
    ] {
        r.st(&format!("mask-clip-{n}"), &[("mask-clip", v)]);
    }
    r.st("mask-no-clip", &[("mask-clip", "no-clip")]);
    for (n, v) in [
        ("border", "border-box"),
        ("padding", "padding-box"),
        ("content", "content-box"),
        ("fill", "fill-box"),
        ("stroke", "stroke-box"),
        ("view", "view-box"),
    ] {
        r.st(&format!("mask-origin-{n}"), &[("mask-origin", v)]);
    }

    let mask_gradient = || {
        at_root(vec![
            property(
                "--tw-mask-linear",
                Some("linear-gradient(#fff, #fff)"),
                None,
            ),
            property(
                "--tw-mask-radial",
                Some("linear-gradient(#fff, #fff)"),
                None,
            ),
            property("--tw-mask-conic", Some("linear-gradient(#fff, #fff)"), None),
        ])
    };
    fn mask_stop(
        r: &mut Reg,
        root: &str,
        color: impl Fn(&str) -> Vec<Node> + 'static,
        position: impl Fn(&str) -> Vec<Node> + 'static,
    ) {
        r.u.functional(
            root,
            Rc::new(move |c, ds| {
                let theme = &ds.theme;
                let Some(value) = &c.value else {
                    return Out::Undefined;
                };
                if let UValue::Arbitrary { value, data_type } = value {
                    let t = data_type
                        .clone()
                        .or_else(|| infer_data_type(value, &["length", "percentage", "color"]));
                    return match t.as_deref() {
                        Some("color") => match as_color(value, c.modifier.as_ref(), theme) {
                            Some(v) => Out::Nodes(color(&v)),
                            None => Out::Undefined,
                        },
                        Some("percentage") => {
                            if c.modifier.is_some()
                                || !is_positive_integer(&value[..value.len().saturating_sub(1)])
                            {
                                return Out::Undefined;
                            }
                            Out::Nodes(position(value))
                        }
                        _ => {
                            if c.modifier.is_some() {
                                return Out::Undefined;
                            }
                            Out::Nodes(position(value))
                        }
                    };
                }
                if let Some(v) = resolve_theme_color(c, theme, &["--background-color", "--color"])
                    .filter(|v| !v.is_empty())
                {
                    return Out::Nodes(color(&v));
                }
                if c.modifier.is_some() {
                    return Out::Undefined;
                }
                let v = named(c).unwrap();
                match infer_data_type(v, &["number", "percentage"]).as_deref() {
                    Some("number") => {
                        if theme.resolve(None, &["--spacing"], 0).is_none()
                            || !is_valid_spacing_multiplier(v)
                        {
                            return Out::Undefined;
                        }
                        Out::Nodes(position(&format!("--spacing({v})")))
                    }
                    Some("percentage") => {
                        if !is_positive_integer(&v[..v.len().saturating_sub(1)]) {
                            return Out::Undefined;
                        }
                        Out::Nodes(position(v))
                    }
                    _ => Out::Undefined,
                }
            }),
            Vec::new(),
        );
    }
    let mask_edge_properties = || {
        at_root(vec![
            property("--tw-mask-left", Some("linear-gradient(#fff, #fff)"), None),
            property("--tw-mask-right", Some("linear-gradient(#fff, #fff)"), None),
            property(
                "--tw-mask-bottom",
                Some("linear-gradient(#fff, #fff)"),
                None,
            ),
            property("--tw-mask-top", Some("linear-gradient(#fff, #fff)"), None),
        ])
    };
    const MASK_IMAGE: &str = "var(--tw-mask-linear), var(--tw-mask-radial), var(--tw-mask-conic)";
    let edge_nodes = move |stop: &str, kind: &str, value: &str, edges: [bool; 4]| -> Vec<Node> {
        let mut nodes = vec![
            mask_gradient(),
            mask_edge_properties(),
            d("mask-image", MASK_IMAGE),
            d("mask-composite", "intersect"),
            d(
                "--tw-mask-linear",
                "var(--tw-mask-left), var(--tw-mask-right), var(--tw-mask-bottom), var(--tw-mask-top)",
            ),
        ];
        for (i, edge) in ["top", "right", "bottom", "left"].iter().enumerate() {
            if !edges[i] {
                continue;
            }
            nodes.push(d(
                &format!("--tw-mask-{edge}"),
                format!("linear-gradient(to {edge}, var(--tw-mask-{edge}-from-color) var(--tw-mask-{edge}-from-position), var(--tw-mask-{edge}-to-color) var(--tw-mask-{edge}-to-position))"),
            ));
            nodes.push(at_root(vec![
                property(&format!("--tw-mask-{edge}-from-position"), Some("0%"), None),
                property(&format!("--tw-mask-{edge}-to-position"), Some("100%"), None),
                property(&format!("--tw-mask-{edge}-from-color"), Some("black"), None),
                property(
                    &format!("--tw-mask-{edge}-to-color"),
                    Some("transparent"),
                    None,
                ),
            ]));
            nodes.push(d(&format!("--tw-mask-{edge}-{stop}-{kind}"), value));
        }
        nodes
    };
    for (name, stop, edges) in [
        ("mask-x-from", "from", [false, true, false, true]),
        ("mask-x-to", "to", [false, true, false, true]),
        ("mask-y-from", "from", [true, false, true, false]),
        ("mask-y-to", "to", [true, false, true, false]),
        ("mask-t-from", "from", [true, false, false, false]),
        ("mask-t-to", "to", [true, false, false, false]),
        ("mask-r-from", "from", [false, true, false, false]),
        ("mask-r-to", "to", [false, true, false, false]),
        ("mask-b-from", "from", [false, false, true, false]),
        ("mask-b-to", "to", [false, false, true, false]),
        ("mask-l-from", "from", [false, false, false, true]),
        ("mask-l-to", "to", [false, false, false, true]),
    ] {
        let (e1, e2) = (edge_nodes, edge_nodes);
        mask_stop(
            r,
            name,
            move |v| e1(stop, "color", v, edges),
            move |v| e2(stop, "position", v, edges),
        );
    }

    let mask_linear_properties = || {
        at_root(vec![
            property("--tw-mask-linear-position", Some("0deg"), None),
            property("--tw-mask-linear-from-position", Some("0%"), None),
            property("--tw-mask-linear-to-position", Some("100%"), None),
            property("--tw-mask-linear-from-color", Some("black"), None),
            property("--tw-mask-linear-to-color", Some("transparent"), None),
        ])
    };
    r.functional_utility(
        "mask-linear",
        Desc {
            default_value: Some(None),
            supports_negative: true,
            bare: bare(|v, _, _| {
                if !is_positive_integer(v) {
                    return None;
                }
                let n = js_number(v);
                Some(if n == 0.0 {
                    "0deg".into()
                } else if n == 1.0 {
                    "1deg".into()
                } else {
                    format!("calc(1deg * {v})")
                })
            }),
            negative_bare: bare(|v, _, _| {
                if !is_positive_integer(v) {
                    return None;
                }
                let n = js_number(v);
                Some(if n == 0.0 {
                    "0deg".into()
                } else if n == 1.0 {
                    "-1deg".into()
                } else {
                    format!("calc(1deg * -{v})")
                })
            }),
            handle: h(move |v| {
                vec![
                    mask_gradient(),
                    mask_linear_properties(),
                    d("mask-image", MASK_IMAGE),
                    d("mask-composite", "intersect"),
                    d("--tw-mask-linear", "linear-gradient(var(--tw-mask-linear-stops, var(--tw-mask-linear-position)))"),
                    d("--tw-mask-linear-position", v),
                ]
            }),
            ..Default::default()
        },
    );
    const LINEAR_STOPS: &str = "var(--tw-mask-linear-position), var(--tw-mask-linear-from-color) var(--tw-mask-linear-from-position), var(--tw-mask-linear-to-color) var(--tw-mask-linear-to-position)";
    for stop in ["from", "to"] {
        let common = move || {
            vec![
                mask_gradient(),
                mask_linear_properties(),
                d("mask-image", MASK_IMAGE),
                d("mask-composite", "intersect"),
                d("--tw-mask-linear-stops", LINEAR_STOPS),
                d(
                    "--tw-mask-linear",
                    "linear-gradient(var(--tw-mask-linear-stops))",
                ),
            ]
        };
        mask_stop(
            r,
            &format!("mask-linear-{stop}"),
            move |v| {
                let mut n = common();
                n.push(d(&format!("--tw-mask-linear-{stop}-color"), v));
                n
            },
            move |v| {
                let mut n = common();
                n.push(d(&format!("--tw-mask-linear-{stop}-position"), v));
                n
            },
        );
    }

    let mask_radial_properties = || {
        at_root(vec![
            property("--tw-mask-radial-from-position", Some("0%"), None),
            property("--tw-mask-radial-to-position", Some("100%"), None),
            property("--tw-mask-radial-from-color", Some("black"), None),
            property("--tw-mask-radial-to-color", Some("transparent"), None),
            property("--tw-mask-radial-shape", Some("ellipse"), None),
            property("--tw-mask-radial-size", Some("farthest-corner"), None),
            property("--tw-mask-radial-position", Some("center"), None),
        ])
    };
    r.st("mask-circle", &[("--tw-mask-radial-shape", "circle")]);
    r.st("mask-ellipse", &[("--tw-mask-radial-shape", "ellipse")]);
    for v in [
        "closest-side",
        "farthest-side",
        "closest-corner",
        "farthest-corner",
    ] {
        r.st(&format!("mask-radial-{v}"), &[("--tw-mask-radial-size", v)]);
    }
    for (n, v) in [
        ("top", "top"),
        ("top-left", "top left"),
        ("top-right", "top right"),
        ("bottom", "bottom"),
        ("bottom-left", "bottom left"),
        ("bottom-right", "bottom right"),
        ("left", "left"),
        ("right", "right"),
        ("center", "center"),
    ] {
        r.st(
            &format!("mask-radial-at-{n}"),
            &[("--tw-mask-radial-position", v)],
        );
    }
    r.functional_utility(
        "mask-radial-at",
        Desc {
            default_value: Some(None),
            handle: h(|v| vec![d("--tw-mask-radial-position", v)]),
            ..Default::default()
        },
    );
    r.functional_utility(
        "mask-radial",
        Desc {
            default_value: Some(None),
            handle: h(move |v| {
                vec![
                    mask_gradient(),
                    mask_radial_properties(),
                    d("mask-image", MASK_IMAGE),
                    d("mask-composite", "intersect"),
                    d(
                        "--tw-mask-radial",
                        "radial-gradient(var(--tw-mask-radial-stops, var(--tw-mask-radial-size)))",
                    ),
                    d("--tw-mask-radial-size", v),
                ]
            }),
            ..Default::default()
        },
    );
    const RADIAL_STOPS: &str = "var(--tw-mask-radial-shape) var(--tw-mask-radial-size) at var(--tw-mask-radial-position), var(--tw-mask-radial-from-color) var(--tw-mask-radial-from-position), var(--tw-mask-radial-to-color) var(--tw-mask-radial-to-position)";
    for stop in ["from", "to"] {
        let common = move || {
            vec![
                mask_gradient(),
                mask_radial_properties(),
                d("mask-image", MASK_IMAGE),
                d("mask-composite", "intersect"),
                d("--tw-mask-radial-stops", RADIAL_STOPS),
                d(
                    "--tw-mask-radial",
                    "radial-gradient(var(--tw-mask-radial-stops))",
                ),
            ]
        };
        mask_stop(
            r,
            &format!("mask-radial-{stop}"),
            move |v| {
                let mut n = common();
                n.push(d(&format!("--tw-mask-radial-{stop}-color"), v));
                n
            },
            move |v| {
                let mut n = common();
                n.push(d(&format!("--tw-mask-radial-{stop}-position"), v));
                n
            },
        );
    }

    let mask_conic_properties = || {
        at_root(vec![
            property("--tw-mask-conic-position", Some("0deg"), None),
            property("--tw-mask-conic-from-position", Some("0%"), None),
            property("--tw-mask-conic-to-position", Some("100%"), None),
            property("--tw-mask-conic-from-color", Some("black"), None),
            property("--tw-mask-conic-to-color", Some("transparent"), None),
        ])
    };
    r.functional_utility(
        "mask-conic",
        Desc {
            default_value: Some(None),
            supports_negative: true,
            bare: bare(|v, _, _| {
                if !is_positive_integer(v) {
                    return None;
                }
                let n = js_number(v);
                Some(if n == 0.0 {
                    "0deg".into()
                } else if n == 1.0 {
                    "1deg".into()
                } else {
                    format!("calc(1deg * {v})")
                })
            }),
            negative_bare: bare(|v, _, _| {
                if !is_positive_integer(v) {
                    return None;
                }
                let n = js_number(v);
                Some(if n == 0.0 {
                    "0deg".into()
                } else if n == 1.0 {
                    "-1deg".into()
                } else {
                    format!("calc(1deg * -{v})")
                })
            }),
            handle: h(move |v| {
                vec![
                    mask_gradient(),
                    mask_conic_properties(),
                    d("mask-image", MASK_IMAGE),
                    d("mask-composite", "intersect"),
                    d(
                        "--tw-mask-conic",
                        "conic-gradient(var(--tw-mask-conic-stops, var(--tw-mask-conic-position)))",
                    ),
                    d("--tw-mask-conic-position", v),
                ]
            }),
            ..Default::default()
        },
    );
    const CONIC_STOPS: &str = "from var(--tw-mask-conic-position), var(--tw-mask-conic-from-color) var(--tw-mask-conic-from-position), var(--tw-mask-conic-to-color) var(--tw-mask-conic-to-position)";
    for stop in ["from", "to"] {
        let common = move || {
            vec![
                mask_gradient(),
                mask_conic_properties(),
                d("mask-image", MASK_IMAGE),
                d("mask-composite", "intersect"),
                d("--tw-mask-conic-stops", CONIC_STOPS),
                d(
                    "--tw-mask-conic",
                    "conic-gradient(var(--tw-mask-conic-stops))",
                ),
            ]
        };
        mask_stop(
            r,
            &format!("mask-conic-{stop}"),
            move |v| {
                let mut n = common();
                n.push(d(&format!("--tw-mask-conic-{stop}-color"), v));
                n
            },
            move |v| {
                let mut n = common();
                n.push(d(&format!("--tw-mask-conic-{stop}-position"), v));
                n
            },
        );
    }

    r.st(
        "box-decoration-slice",
        &[
            ("-webkit-box-decoration-break", "slice"),
            ("box-decoration-break", "slice"),
        ],
    );
    r.st(
        "box-decoration-clone",
        &[
            ("-webkit-box-decoration-break", "clone"),
            ("box-decoration-break", "clone"),
        ],
    );
    r.st("bg-clip-text", &[("background-clip", "text")]);
    r.st("bg-clip-border", &[("background-clip", "border-box")]);
    r.st("bg-clip-padding", &[("background-clip", "padding-box")]);
    r.st("bg-clip-content", &[("background-clip", "content-box")]);
    r.st("bg-origin-border", &[("background-origin", "border-box")]);
    r.st("bg-origin-padding", &[("background-origin", "padding-box")]);
    r.st("bg-origin-content", &[("background-origin", "content-box")]);
    for v in [
        "normal",
        "multiply",
        "screen",
        "overlay",
        "darken",
        "lighten",
        "color-dodge",
        "color-burn",
        "hard-light",
        "soft-light",
        "difference",
        "exclusion",
        "hue",
        "saturation",
        "color",
        "luminosity",
    ] {
        r.st(&format!("bg-blend-{v}"), &[("background-blend-mode", v)]);
        r.st(&format!("mix-blend-{v}"), &[("mix-blend-mode", v)]);
    }
    r.st(
        "mix-blend-plus-darker",
        &[("mix-blend-mode", "plus-darker")],
    );
    r.st(
        "mix-blend-plus-lighter",
        &[("mix-blend-mode", "plus-lighter")],
    );

    r.st("fill-none", &[("fill", "none")]);
    r.u.functional(
        "fill",
        Rc::new(|c, ds| {
            let value = match &c.value {
                None => return Out::Undefined,
                Some(UValue::Arbitrary { value, .. }) => {
                    as_color(value, c.modifier.as_ref(), &ds.theme)
                }
                Some(_) => resolve_theme_color(c, &ds.theme, &["--fill", "--color"])
                    .filter(|v| !v.is_empty()),
            };
            value.map(|v| vec![d("fill", v)]).into()
        }),
        Vec::new(),
    );
    r.st("stroke-none", &[("stroke", "none")]);
    r.u.functional(
        "stroke",
        Rc::new(|c, ds| {
            let theme = &ds.theme;
            let Some(value) = &c.value else {
                return Out::Undefined;
            };
            if let UValue::Arbitrary { value, data_type } = value {
                let t = data_type.clone().or_else(|| {
                    infer_data_type(value, &["color", "number", "length", "percentage"])
                });
                return match t.as_deref() {
                    Some("number") | Some("length") | Some("percentage") => {
                        if c.modifier.is_some() {
                            return Out::Undefined;
                        }
                        Out::Nodes(vec![d("stroke-width", value)])
                    }
                    _ => as_color(value, c.modifier.as_ref(), theme)
                        .map(|v| vec![d("stroke", v)])
                        .into(),
                };
            }
            if let Some(v) =
                resolve_theme_color(c, theme, &["--stroke", "--color"]).filter(|v| !v.is_empty())
            {
                return Out::Nodes(vec![d("stroke", v)]);
            }
            let v = named(c).unwrap();
            if let Some(w) = theme
                .resolve(Some(v), &["--stroke-width"], 0)
                .filter(|v| !v.is_empty())
            {
                return Out::Nodes(vec![d("stroke-width", w)]);
            } else if is_positive_integer(v) {
                return Out::Nodes(vec![d("stroke-width", v)]);
            }
            Out::Undefined
        }),
        Vec::new(),
    );

    for (n, v) in [
        ("contain", "contain"),
        ("cover", "cover"),
        ("fill", "fill"),
        ("none", "none"),
        ("scale-down", "scale-down"),
    ] {
        r.st(&format!("object-{n}"), &[("object-fit", v)]);
    }
    r.functional_utility(
        "object",
        Desc {
            theme_keys: vec!["--object-position"],
            handle: h(|v| vec![d("object-position", v)]),
            static_values: [
                ("top", "top"),
                ("top-left", "left top"),
                ("top-right", "right top"),
                ("bottom", "bottom"),
                ("bottom-left", "left bottom"),
                ("bottom-right", "right bottom"),
                ("left", "left"),
                ("right", "right"),
                ("center", "center"),
            ]
            .iter()
            .map(|(k, v)| (k.to_string(), vec![d("object-position", *v)]))
            .collect(),
            ..Default::default()
        },
    );
    for (name, property) in [
        ("p", "padding"),
        ("px", "padding-inline"),
        ("py", "padding-block"),
        ("ps", "padding-inline-start"),
        ("pe", "padding-inline-end"),
        ("pbs", "padding-block-start"),
        ("pbe", "padding-block-end"),
        ("pt", "padding-top"),
        ("pr", "padding-right"),
        ("pb", "padding-bottom"),
        ("pl", "padding-left"),
    ] {
        r.spacing_utility(
            name,
            &["--padding", "--spacing"],
            move |v| vec![d(property, v)],
            false,
            false,
            Vec::new(),
        );
    }
    for v in ["left", "center", "right", "justify", "start", "end"] {
        r.st(&format!("text-{v}"), &[("text-align", v)]);
    }
    r.spacing_utility(
        "indent",
        &["--text-indent", "--spacing"],
        |v| vec![d("text-indent", v)],
        true,
        false,
        Vec::new(),
    );
    for v in [
        "baseline",
        "top",
        "middle",
        "bottom",
        "text-top",
        "text-bottom",
        "sub",
        "super",
    ] {
        r.st(&format!("align-{v}"), &[("vertical-align", v)]);
    }
    r.functional_utility(
        "align",
        Desc {
            handle: h(|v| vec![d("vertical-align", v)]),
            ..Default::default()
        },
    );

    let font_weight_nodes = |v: &str| {
        vec![
            at_root(vec![property("--tw-font-weight", None, None)]),
            d("--tw-font-weight", v),
            d("font-weight", v),
        ]
    };
    r.u.functional(
        "font",
        Rc::new(move |c, ds| {
            let theme = &ds.theme;
            let Some(value) = &c.value else {
                return Out::Undefined;
            };
            if c.modifier.is_some() {
                return Out::Undefined;
            }
            if let UValue::Arbitrary { value, data_type } = value {
                let t = data_type
                    .clone()
                    .or_else(|| infer_data_type(value, &["number", "generic-name", "family-name"]));
                return Out::Nodes(match t.as_deref() {
                    Some("generic-name") | Some("family-name") => vec![d("font-family", value)],
                    _ => font_weight_nodes(value),
                });
            }
            let v = named(c).unwrap();
            if let Some((families, options)) = theme.resolve_with(
                v,
                &["--font"],
                &["--font-feature-settings", "--font-variation-settings"],
            ) {
                let opt = |k: &str| options.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone());
                return Out::Nodes(vec![
                    d("font-family", families),
                    crate::css::decl_opt("font-feature-settings", opt("--font-feature-settings")),
                    crate::css::decl_opt(
                        "font-variation-settings",
                        opt("--font-variation-settings"),
                    ),
                ]);
            }
            if let Some(w) = theme
                .resolve(Some(v), &["--font-weight"], 0)
                .filter(|v| !v.is_empty())
            {
                return Out::Nodes(font_weight_nodes(&w));
            }
            Out::Undefined
        }),
        Vec::new(),
    );
    r.functional_utility(
        "font-features",
        Desc {
            handle: h(|v| vec![d("font-feature-settings", v)]),
            ..Default::default()
        },
    );

    r.st("uppercase", &[("text-transform", "uppercase")]);
    r.st("lowercase", &[("text-transform", "lowercase")]);
    r.st("capitalize", &[("text-transform", "capitalize")]);
    r.st("normal-case", &[("text-transform", "none")]);
    r.st("italic", &[("font-style", "italic")]);
    r.st("not-italic", &[("font-style", "normal")]);
    r.st("underline", &[("text-decoration-line", "underline")]);
    r.st("overline", &[("text-decoration-line", "overline")]);
    r.st("line-through", &[("text-decoration-line", "line-through")]);
    r.st("no-underline", &[("text-decoration-line", "none")]);
    for v in [
        "normal",
        "ultra-condensed",
        "extra-condensed",
        "condensed",
        "semi-condensed",
        "semi-expanded",
        "expanded",
        "extra-expanded",
        "ultra-expanded",
    ] {
        r.st(&format!("font-stretch-{v}"), &[("font-stretch", v)]);
    }
    r.functional_utility(
        "font-stretch",
        Desc {
            bare: bare(|v, _, _| {
                let num = js_number(v.strip_suffix('%')?);
                if num.is_nan() || num.fract() != 0.0 || num < 0.0 || !(50.0..=200.0).contains(&num)
                {
                    return None;
                }
                Some(v.to_string())
            }),
            handle: h(|v| vec![d("font-stretch", v)]),
            ..Default::default()
        },
    );
    r.color_utility("placeholder", &["--placeholder-color", "--color"], |v| {
        vec![rule(
            "&::placeholder",
            vec![d("--tw-sort", "placeholder-color"), d("color", v)],
        )]
    });
    for v in ["solid", "double", "dotted", "dashed", "wavy"] {
        r.st(&format!("decoration-{v}"), &[("text-decoration-style", v)]);
    }
    r.st("decoration-auto", &[("text-decoration-thickness", "auto")]);
    r.st(
        "decoration-from-font",
        &[("text-decoration-thickness", "from-font")],
    );
    r.u.functional(
        "decoration",
        Rc::new(|c, ds| {
            let theme = &ds.theme;
            let Some(value) = &c.value else {
                return Out::Undefined;
            };
            if let UValue::Arbitrary { value, data_type } = value {
                let t = data_type
                    .clone()
                    .or_else(|| infer_data_type(value, &["color", "length", "percentage"]));
                return match t.as_deref() {
                    Some("length") | Some("percentage") => {
                        if c.modifier.is_some() {
                            return Out::Undefined;
                        }
                        Out::Nodes(vec![d("text-decoration-thickness", value)])
                    }
                    _ => as_color(value, c.modifier.as_ref(), theme)
                        .map(|v| vec![d("text-decoration-color", v)])
                        .into(),
                };
            }
            let v = named(c).unwrap();
            if let Some(t) = theme
                .resolve(Some(v), &["--text-decoration-thickness"], 0)
                .filter(|v| !v.is_empty())
            {
                if c.modifier.is_some() {
                    return Out::Undefined;
                }
                return Out::Nodes(vec![d("text-decoration-thickness", t)]);
            }
            if is_positive_integer(v) {
                if c.modifier.is_some() {
                    return Out::Undefined;
                }
                return Out::Nodes(vec![d("text-decoration-thickness", format!("{v}px"))]);
            }
            resolve_theme_color(c, theme, &["--text-decoration-color", "--color"])
                .filter(|v| !v.is_empty())
                .map(|v| vec![d("text-decoration-color", v)])
                .into()
        }),
        Vec::new(),
    );
    r.functional_utility(
        "animate",
        Desc {
            theme_keys: vec!["--animate"],
            handle: h(|v| vec![d("animation", v)]),
            static_values: sv(&[("none", &[("animation", "none")])]),
            ..Default::default()
        },
    );

    filters(r);
    transitions(r, theme);

    let leading_property = || at_root(vec![property("--tw-leading", None, None)]);
    r.spacing_utility(
        "leading",
        &["--leading", "--spacing"],
        move |v| {
            vec![
                leading_property(),
                d("--tw-leading", v),
                d("line-height", v),
            ]
        },
        false,
        false,
        vec![(
            "none".into(),
            vec![
                leading_property(),
                d("--tw-leading", "1"),
                d("line-height", "1"),
            ],
        )],
    );
    r.functional_utility(
        "tracking",
        Desc {
            supports_negative: true,
            theme_keys: vec!["--tracking"],
            handle: h(|v| {
                vec![
                    at_root(vec![property("--tw-tracking", None, None)]),
                    d("--tw-tracking", v),
                    d("letter-spacing", v),
                ]
            }),
            ..Default::default()
        },
    );
    r.st(
        "antialiased",
        &[
            ("-webkit-font-smoothing", "antialiased"),
            ("-moz-osx-font-smoothing", "grayscale"),
        ],
    );
    r.st(
        "subpixel-antialiased",
        &[
            ("-webkit-font-smoothing", "auto"),
            ("-moz-osx-font-smoothing", "auto"),
        ],
    );
    const NUMERIC: &str = "var(--tw-ordinal,) var(--tw-slashed-zero,) var(--tw-numeric-figure,) var(--tw-numeric-spacing,) var(--tw-numeric-fraction,)";
    let numeric_properties = || {
        at_root(vec![
            property("--tw-ordinal", None, None),
            property("--tw-slashed-zero", None, None),
            property("--tw-numeric-figure", None, None),
            property("--tw-numeric-spacing", None, None),
            property("--tw-numeric-fraction", None, None),
        ])
    };
    r.st("normal-nums", &[("font-variant-numeric", "normal")]);
    for (n, var) in [
        ("ordinal", "--tw-ordinal"),
        ("slashed-zero", "--tw-slashed-zero"),
        ("lining-nums", "--tw-numeric-figure"),
        ("oldstyle-nums", "--tw-numeric-figure"),
        ("proportional-nums", "--tw-numeric-spacing"),
        ("tabular-nums", "--tw-numeric-spacing"),
        ("diagonal-fractions", "--tw-numeric-fraction"),
        ("stacked-fractions", "--tw-numeric-fraction"),
    ] {
        r.static_utility(
            n,
            vec![
                numeric_properties(),
                d(var, n),
                d("font-variant-numeric", NUMERIC),
            ],
        );
    }

    let outline_properties = || at_root(vec![property("--tw-outline-style", Some("solid"), None)]);
    r.static_utility(
        "outline-hidden",
        vec![
            d("--tw-outline-style", "none"),
            d("outline-style", "none"),
            at_rule(
                "@media",
                "(forced-colors: active)",
                vec![
                    d("outline", "2px solid transparent"),
                    d("outline-offset", "2px"),
                ],
            ),
        ],
    );
    for v in ["none", "solid", "dashed", "dotted", "double"] {
        r.st(
            &format!("outline-{v}"),
            &[("--tw-outline-style", v), ("outline-style", v)],
        );
    }
    let outline_width = move |v: &str| {
        vec![
            outline_properties(),
            d("outline-style", "var(--tw-outline-style)"),
            d("outline-width", v),
        ]
    };
    r.u.functional(
        "outline",
        Rc::new(move |c, ds| {
            let theme = &ds.theme;
            let Some(value) = &c.value else {
                if c.modifier.is_some() {
                    return Out::Undefined;
                }
                return Out::Nodes(outline_width(
                    &theme
                        .get(&["--default-outline-width"])
                        .unwrap_or_else(|| "1px".into()),
                ));
            };
            if let UValue::Arbitrary { value, data_type } = value {
                let t = data_type.clone().or_else(|| {
                    infer_data_type(value, &["color", "length", "number", "percentage"])
                });
                return match t.as_deref() {
                    Some("length") | Some("number") | Some("percentage") => {
                        if c.modifier.is_some() {
                            return Out::Undefined;
                        }
                        Out::Nodes(outline_width(value))
                    }
                    _ => as_color(value, c.modifier.as_ref(), theme)
                        .map(|v| vec![d("outline-color", v)])
                        .into(),
                };
            }
            if let Some(v) = resolve_theme_color(c, theme, &["--outline-color", "--color"])
                .filter(|v| !v.is_empty())
            {
                return Out::Nodes(vec![d("outline-color", v)]);
            }
            if c.modifier.is_some() {
                return Out::Undefined;
            }
            let v = named(c).unwrap();
            if let Some(w) = theme
                .resolve(Some(v), &["--outline-width"], 0)
                .filter(|v| !v.is_empty())
            {
                return Out::Nodes(outline_width(&w));
            } else if is_positive_integer(v) {
                return Out::Nodes(outline_width(&format!("{v}px")));
            }
            Out::Undefined
        }),
        Vec::new(),
    );
    r.functional_utility(
        "outline-offset",
        Desc {
            supports_negative: true,
            theme_keys: vec!["--outline-offset"],
            bare: bare(|v, _, _| {
                if is_positive_integer(v) {
                    Some(format!("{v}px"))
                } else {
                    None
                }
            }),
            handle: h(|v| vec![d("outline-offset", v)]),
            ..Default::default()
        },
    );
    r.functional_utility(
        "opacity",
        Desc {
            theme_keys: vec!["--opacity"],
            bare: bare(|v, _, _| {
                if is_valid_opacity_value(v) {
                    Some(format!("{v}%"))
                } else {
                    None
                }
            }),
            handle: h(|v| vec![d("opacity", v)]),
            ..Default::default()
        },
    );
    r.functional_utility(
        "underline-offset",
        Desc {
            supports_negative: true,
            theme_keys: vec!["--text-underline-offset"],
            bare: bare(|v, _, _| {
                if is_positive_integer(v) {
                    Some(format!("{v}px"))
                } else {
                    None
                }
            }),
            handle: h(|v| vec![d("text-underline-offset", v)]),
            static_values: sv(&[("auto", &[("text-underline-offset", "auto")])]),
            ..Default::default()
        },
    );

    fn leading_modifier(m: &Modifier, theme: &Theme) -> Result<Option<String>, ()> {
        let mut modifier = if m.arbitrary {
            Some(m.value.clone())
        } else {
            theme.resolve(Some(&m.value), &["--leading"], 0)
        };
        if modifier.as_deref().is_none_or(|x| x.is_empty()) && is_valid_spacing_multiplier(&m.value)
        {
            if theme.resolve(None, &["--spacing"], 0).is_none() {
                return Err(());
            }
            modifier = Some(format!("--spacing({})", m.value));
        }
        if modifier.as_deref().is_none_or(|x| x.is_empty()) && m.value == "none" {
            modifier = Some("1".into());
        }
        Ok(modifier.filter(|x| !x.is_empty()))
    }
    r.u.functional(
        "text",
        Rc::new(|c, ds| {
            let theme = &ds.theme;
            let Some(value) = &c.value else {
                return Out::Undefined;
            };
            if let UValue::Arbitrary { value, data_type } = value {
                let t = data_type.clone().or_else(|| {
                    infer_data_type(
                        value,
                        &[
                            "color",
                            "length",
                            "percentage",
                            "absolute-size",
                            "relative-size",
                        ],
                    )
                });
                return match t.as_deref() {
                    Some("size")
                    | Some("length")
                    | Some("percentage")
                    | Some("absolute-size")
                    | Some("relative-size") => {
                        if let Some(m) = &c.modifier {
                            return match leading_modifier(m, theme) {
                                Err(()) | Ok(None) => Out::Null,
                                Ok(Some(lh)) => {
                                    Out::Nodes(vec![d("font-size", value), d("line-height", lh)])
                                }
                            };
                        }
                        Out::Nodes(vec![d("font-size", value)])
                    }
                    _ => as_color(value, c.modifier.as_ref(), theme)
                        .map(|v| vec![d("color", v)])
                        .into(),
                };
            }
            if let Some(v) = resolve_theme_color(c, theme, &["--text-color", "--color"])
                .filter(|v| !v.is_empty())
            {
                return Out::Nodes(vec![d("color", v)]);
            }
            let v = named(c).unwrap();
            if let Some((size, options)) = theme.resolve_with(
                v,
                &["--text"],
                &["--line-height", "--letter-spacing", "--font-weight"],
            ) {
                if let Some(m) = &c.modifier {
                    return match leading_modifier(m, theme) {
                        Err(()) | Ok(None) => Out::Null,
                        Ok(Some(lh)) => {
                            Out::Nodes(vec![d("font-size", size), d("line-height", lh)])
                        }
                    };
                }
                let opt = |k: &str| {
                    options
                        .iter()
                        .find(|(n, _)| n == k)
                        .map(|(_, v)| v.clone())
                        .filter(|v| !v.is_empty())
                };
                return Out::Nodes(vec![
                    d("font-size", size),
                    opt_decl(
                        "line-height",
                        opt("--line-height").map(|v| format!("var(--tw-leading, {v})")),
                    ),
                    opt_decl(
                        "letter-spacing",
                        opt("--letter-spacing").map(|v| format!("var(--tw-tracking, {v})")),
                    ),
                    opt_decl(
                        "font-weight",
                        opt("--font-weight").map(|v| format!("var(--tw-font-weight, {v})")),
                    ),
                ]);
            }
            Out::Undefined
        }),
        Vec::new(),
    );

    shadows(r, theme);

    r.u.functional(
        "@container",
        Rc::new(|c, _| {
            let value = match &c.value {
                None => "inline-size".to_string(),
                Some(UValue::Arbitrary { value, .. }) => value.clone(),
                Some(UValue::Named { value, .. }) if value == "normal" || value == "size" => {
                    value.clone()
                }
                _ => return Out::Undefined,
            };
            match &c.modifier {
                Some(m) => Out::Nodes(vec![
                    d("container-type", value),
                    d("container-name", m.value.clone()),
                ]),
                None => Out::Nodes(vec![d("container-type", value)]),
            }
        }),
        Vec::new(),
    );
    // @@NEXT@@
    let _ = (
        theme,
        value::parse as fn(&str) -> Vec<V>,
        replace_alpha as fn(&str, &str) -> String,
        arbitrary as fn(&Candidate) -> Option<(&str, Option<&str>)>,
        fraction as fn(&Candidate) -> Option<&str>,
    );
}

const FILTER: &str = "var(--tw-blur,) var(--tw-brightness,) var(--tw-contrast,) var(--tw-grayscale,) var(--tw-hue-rotate,) var(--tw-invert,) var(--tw-saturate,) var(--tw-sepia,) var(--tw-drop-shadow,)";
const BACKDROP: &str = "var(--tw-backdrop-blur,) var(--tw-backdrop-brightness,) var(--tw-backdrop-contrast,) var(--tw-backdrop-grayscale,) var(--tw-backdrop-hue-rotate,) var(--tw-backdrop-invert,) var(--tw-backdrop-opacity,) var(--tw-backdrop-saturate,) var(--tw-backdrop-sepia,)";

fn filter_properties() -> Node {
    at_root(vec![
        property("--tw-blur", None, None),
        property("--tw-brightness", None, None),
        property("--tw-contrast", None, None),
        property("--tw-grayscale", None, None),
        property("--tw-hue-rotate", None, None),
        property("--tw-invert", None, None),
        property("--tw-opacity", None, None),
        property("--tw-saturate", None, None),
        property("--tw-sepia", None, None),
        property("--tw-drop-shadow", None, None),
        property("--tw-drop-shadow-color", None, None),
        property("--tw-drop-shadow-alpha", Some("100%"), Some("<percentage>")),
        property("--tw-drop-shadow-size", None, None),
    ])
}

fn backdrop_properties() -> Node {
    at_root(vec![
        property("--tw-backdrop-blur", None, None),
        property("--tw-backdrop-brightness", None, None),
        property("--tw-backdrop-contrast", None, None),
        property("--tw-backdrop-grayscale", None, None),
        property("--tw-backdrop-hue-rotate", None, None),
        property("--tw-backdrop-invert", None, None),
        property("--tw-backdrop-opacity", None, None),
        property("--tw-backdrop-saturate", None, None),
        property("--tw-backdrop-sepia", None, None),
    ])
}

fn opt_decl(property: &str, value: Option<String>) -> Node {
    crate::css::decl_opt(property, value)
}

fn alpha_replaced(
    color: &str,
    alpha: Option<&str>,
    inject: &dyn Fn(&str) -> String,
    fallback: &std::cell::Cell<bool>,
) -> String {
    let Some(alpha) = alpha else {
        return inject(color);
    };
    if color.starts_with("current") {
        return inject(&with_alpha(color, alpha));
    }
    if color.starts_with("var(") || alpha.starts_with("var(") {
        fallback.set(true);
    }
    inject(&replace_alpha(color, alpha))
}

pub fn alpha_replaced_shadow_properties(
    property: &str,
    value: &str,
    alpha: Option<&str>,
    inject: &dyn Fn(&str) -> String,
    prefix: &str,
) -> Vec<Node> {
    let fallback = std::cell::Cell::new(false);
    let replaced = replace_shadow_colors(value, &|c| alpha_replaced(c, alpha, inject, &fallback));
    let apply_prefix = |x: &str| -> String {
        if prefix.is_empty() {
            return x.to_string();
        }
        segment(x, ',')
            .iter()
            .map(|v| format!("{} {}", prefix.trim(), v.trim()))
            .collect::<Vec<_>>()
            .join(", ")
    };
    if fallback.get() {
        vec![
            d(
                property,
                apply_prefix(&replace_shadow_colors(value, inject)),
            ),
            at_rule(
                "@supports",
                "(color: lab(from red l a b))",
                vec![d(property, apply_prefix(&replaced))],
            ),
        ]
    } else {
        vec![d(property, apply_prefix(&replaced))]
    }
}

fn alpha_replaced_drop_shadow_properties(
    property: &str,
    value: &str,
    alpha: Option<&str>,
    inject: &dyn Fn(&str) -> String,
) -> Vec<Node> {
    let fallback = std::cell::Cell::new(false);
    let replaced = segment(value, ',')
        .iter()
        .map(|v| {
            format!(
                "drop-shadow({})",
                replace_shadow_colors(v, &|c| alpha_replaced(c, alpha, inject, &fallback))
            )
        })
        .collect::<Vec<_>>()
        .join(" ");
    if fallback.get() {
        let plain = segment(value, ',')
            .iter()
            .map(|v| format!("drop-shadow({})", replace_shadow_colors(v, inject)))
            .collect::<Vec<_>>()
            .join(" ");
        vec![
            d(property, plain),
            at_rule(
                "@supports",
                "(color: lab(from red l a b))",
                vec![d(property, replaced)],
            ),
        ]
    } else {
        vec![d(property, replaced)]
    }
}

fn filters(r: &mut Reg) {
    r.u.functional(
        "filter",
        Rc::new(|c, _| {
            if c.modifier.is_some() {
                return Out::Undefined;
            }
            match &c.value {
                None => Out::Nodes(vec![filter_properties(), d("filter", FILTER)]),
                Some(UValue::Arbitrary { value, .. }) => Out::Nodes(vec![d("filter", value)]),
                Some(UValue::Named { value, .. }) if value == "none" => {
                    Out::Nodes(vec![d("filter", "none")])
                }
                _ => Out::Undefined,
            }
        }),
        Vec::new(),
    );
    r.u.functional(
        "backdrop-filter",
        Rc::new(|c, _| {
            if c.modifier.is_some() {
                return Out::Undefined;
            }
            match &c.value {
                None => Out::Nodes(vec![
                    backdrop_properties(),
                    d("-webkit-backdrop-filter", BACKDROP),
                    d("backdrop-filter", BACKDROP),
                ]),
                Some(UValue::Arbitrary { value, .. }) => Out::Nodes(vec![
                    d("-webkit-backdrop-filter", value),
                    d("backdrop-filter", value),
                ]),
                Some(UValue::Named { value, .. }) if value == "none" => Out::Nodes(vec![
                    d("-webkit-backdrop-filter", "none"),
                    d("backdrop-filter", "none"),
                ]),
                _ => Out::Undefined,
            }
        }),
        Vec::new(),
    );
    r.functional_utility(
        "blur",
        Desc {
            theme_keys: vec!["--blur"],
            handle: h(|v| {
                vec![
                    filter_properties(),
                    d("--tw-blur", format!("blur({v})")),
                    d("filter", FILTER),
                ]
            }),
            static_values: vec![(
                "none".into(),
                vec![
                    filter_properties(),
                    d("--tw-blur", " "),
                    d("filter", FILTER),
                ],
            )],
            ..Default::default()
        },
    );
    r.functional_utility(
        "backdrop-blur",
        Desc {
            theme_keys: vec!["--backdrop-blur", "--blur"],
            handle: h(|v| {
                vec![
                    backdrop_properties(),
                    d("--tw-backdrop-blur", format!("blur({v})")),
                    d("-webkit-backdrop-filter", BACKDROP),
                    d("backdrop-filter", BACKDROP),
                ]
            }),
            static_values: vec![(
                "none".into(),
                vec![
                    backdrop_properties(),
                    d("--tw-backdrop-blur", " "),
                    d("-webkit-backdrop-filter", BACKDROP),
                    d("backdrop-filter", BACKDROP),
                ],
            )],
            ..Default::default()
        },
    );
    // name, unit of a bare value, default, negative
    for (name, unit, default, negative) in [
        ("brightness", "%", None, false),
        ("contrast", "%", None, false),
        ("grayscale", "%", Some("100%"), false),
        ("hue-rotate", "deg", None, true),
        ("invert", "%", Some("100%"), false),
        ("saturate", "%", None, false),
        ("sepia", "%", Some("100%"), false),
    ] {
        let unit_bare = move || {
            bare(move |v, _, _| {
                if is_positive_integer(v) {
                    Some(format!("{v}{unit}"))
                } else {
                    None
                }
            })
        };
        let key: &'static str = Box::leak(format!("--{name}").into_boxed_str());
        let backdrop_key: &'static str = Box::leak(format!("--backdrop-{name}").into_boxed_str());
        r.functional_utility(
            name,
            Desc {
                supports_negative: negative,
                theme_keys: vec![key],
                bare: unit_bare(),
                default_value: default.map(|d| Some(d.to_string())),
                handle: h(move |v| {
                    vec![
                        filter_properties(),
                        d(&format!("--tw-{name}"), format!("{name}({v})")),
                        d("filter", FILTER),
                    ]
                }),
                ..Default::default()
            },
        );
        r.functional_utility(
            &format!("backdrop-{name}"),
            Desc {
                supports_negative: negative,
                theme_keys: vec![backdrop_key, key],
                bare: unit_bare(),
                default_value: default.map(|d| Some(d.to_string())),
                handle: h(move |v| {
                    vec![
                        backdrop_properties(),
                        d(&format!("--tw-backdrop-{name}"), format!("{name}({v})")),
                        d("-webkit-backdrop-filter", BACKDROP),
                        d("backdrop-filter", BACKDROP),
                    ]
                }),
                ..Default::default()
            },
        );
    }
    r.static_utility(
        "drop-shadow-none",
        vec![
            filter_properties(),
            d("--tw-drop-shadow", " "),
            d("filter", FILTER),
        ],
    );
    r.u.functional(
        "drop-shadow",
        Rc::new(|c, ds| {
            let theme = &ds.theme;
            let mut alpha: Option<String> = None;
            if let Some(m) = &c.modifier {
                if m.arbitrary {
                    alpha = Some(m.value.clone());
                } else if is_valid_opacity_value(&m.value) {
                    alpha = Some(format!("{}%", m.value));
                }
            }
            let inject = |color: &str| format!("var(--tw-drop-shadow-color, {color})");
            let Some(value) = &c.value else {
                let (Some(value), Some(resolved)) = (
                    theme.get(&["--drop-shadow"]),
                    theme.resolve(None, &["--drop-shadow"], 0),
                ) else {
                    return Out::Undefined;
                };
                let mut nodes = vec![
                    filter_properties(),
                    opt_decl("--tw-drop-shadow-alpha", alpha.clone()),
                ];
                nodes.extend(alpha_replaced_drop_shadow_properties(
                    "--tw-drop-shadow-size",
                    &value,
                    alpha.as_deref(),
                    &inject,
                ));
                nodes.push(d(
                    "--tw-drop-shadow",
                    segment(&resolved, ',')
                        .iter()
                        .map(|v| format!("drop-shadow({v})"))
                        .collect::<Vec<_>>()
                        .join(" "),
                ));
                nodes.push(d("filter", FILTER));
                return Out::Nodes(nodes);
            };
            if let UValue::Arbitrary { value, data_type } = value {
                let t = data_type
                    .clone()
                    .or_else(|| infer_data_type(value, &["color"]));
                if t.as_deref() == Some("color") {
                    let Some(v) = as_color(value, c.modifier.as_ref(), theme) else {
                        return Out::Undefined;
                    };
                    return Out::Nodes(vec![
                        filter_properties(),
                        d(
                            "--tw-drop-shadow-color",
                            with_alpha(&v, "var(--tw-drop-shadow-alpha)"),
                        ),
                        d("--tw-drop-shadow", "var(--tw-drop-shadow-size)"),
                    ]);
                }
                if c.modifier.is_some() && alpha.is_none() {
                    return Out::Undefined;
                }
                let mut nodes = vec![
                    filter_properties(),
                    opt_decl("--tw-drop-shadow-alpha", alpha.clone()),
                ];
                nodes.extend(alpha_replaced_drop_shadow_properties(
                    "--tw-drop-shadow-size",
                    value,
                    alpha.as_deref(),
                    &inject,
                ));
                nodes.push(d("--tw-drop-shadow", "var(--tw-drop-shadow-size)"));
                nodes.push(d("filter", FILTER));
                return Out::Nodes(nodes);
            }
            let v = named(c).unwrap();
            let raw = theme.get(&[&format!("--drop-shadow-{v}")]);
            let resolved = theme.resolve(Some(v), &["--drop-shadow"], 0);
            if let (Some(raw), Some(resolved)) = (
                raw.filter(|x| !x.is_empty()),
                resolved.filter(|x| !x.is_empty()),
            ) {
                if c.modifier.is_some() && alpha.is_none() {
                    return Out::Undefined;
                }
                let mut nodes = vec![
                    filter_properties(),
                    opt_decl("--tw-drop-shadow-alpha", alpha.clone()),
                ];
                nodes.extend(alpha_replaced_drop_shadow_properties(
                    "--tw-drop-shadow-size",
                    &raw,
                    alpha.as_deref(),
                    &inject,
                ));
                if alpha.is_some() {
                    nodes.push(d("--tw-drop-shadow", "var(--tw-drop-shadow-size)"));
                } else {
                    nodes.push(d(
                        "--tw-drop-shadow",
                        segment(&resolved, ',')
                            .iter()
                            .map(|v| format!("drop-shadow({v})"))
                            .collect::<Vec<_>>()
                            .join(" "),
                    ));
                }
                nodes.push(d("filter", FILTER));
                return Out::Nodes(nodes);
            }
            if let Some(color) = resolve_theme_color(c, theme, &["--drop-shadow-color", "--color"])
                .filter(|v| !v.is_empty())
            {
                if color == "inherit" {
                    return Out::Nodes(vec![
                        filter_properties(),
                        d("--tw-drop-shadow-color", "inherit"),
                        d("--tw-drop-shadow", "var(--tw-drop-shadow-size)"),
                    ]);
                }
                return Out::Nodes(vec![
                    filter_properties(),
                    d(
                        "--tw-drop-shadow-color",
                        with_alpha(&color, "var(--tw-drop-shadow-alpha)"),
                    ),
                    d("--tw-drop-shadow", "var(--tw-drop-shadow-size)"),
                ]);
            }
            Out::Undefined
        }),
        Vec::new(),
    );
    r.functional_utility(
        "backdrop-opacity",
        Desc {
            theme_keys: vec!["--backdrop-opacity", "--opacity"],
            bare: bare(|v, _, _| {
                if is_valid_opacity_value(v) {
                    Some(format!("{v}%"))
                } else {
                    None
                }
            }),
            handle: h(|v| {
                vec![
                    backdrop_properties(),
                    d("--tw-backdrop-opacity", format!("opacity({v})")),
                    d("-webkit-backdrop-filter", BACKDROP),
                    d("backdrop-filter", BACKDROP),
                ]
            }),
            ..Default::default()
        },
    );
}

fn transitions(r: &mut Reg, theme: &Theme) {
    let timing = format!(
        "var(--tw-ease, {})",
        theme
            .resolve(None, &["--default-transition-timing-function"], 0)
            .unwrap_or_else(|| "ease".into())
    );
    let duration = format!(
        "var(--tw-duration, {})",
        theme
            .resolve(None, &["--default-transition-duration"], 0)
            .unwrap_or_else(|| "0s".into())
    );
    let with = {
        let (t, du) = (timing.clone(), duration.clone());
        move |p: &str| {
            vec![
                d("transition-property", p),
                d("transition-timing-function", &t),
                d("transition-duration", &du),
            ]
        }
    };
    let w2 = with.clone();
    r.functional_utility(
        "transition",
        Desc {
            default_value: Some(Some(
                "color, background-color, border-color, outline-color, text-decoration-color, fill, stroke, --tw-gradient-from, --tw-gradient-via, --tw-gradient-to, opacity, box-shadow, transform, translate, scale, rotate, filter, -webkit-backdrop-filter, backdrop-filter, display, content-visibility, overlay, pointer-events".into(),
            )),
            theme_keys: vec!["--transition-property"],
            handle: h(move |v| w2(v)),
            static_values: vec![
                ("none".into(), vec![d("transition-property", "none")]),
                ("all".into(), with("all")),
                ("colors".into(), with("color, background-color, border-color, outline-color, text-decoration-color, fill, stroke, --tw-gradient-from, --tw-gradient-via, --tw-gradient-to")),
                ("opacity".into(), with("opacity")),
                ("shadow".into(), with("box-shadow")),
                ("transform".into(), with("transform, translate, scale, rotate")),
            ],
            ..Default::default()
        },
    );
    r.st(
        "transition-discrete",
        &[("transition-behavior", "allow-discrete")],
    );
    r.st("transition-normal", &[("transition-behavior", "normal")]);
    r.functional_utility(
        "delay",
        Desc {
            bare: bare(|v, _, _| {
                if is_positive_integer(v) {
                    Some(format!("{v}ms"))
                } else {
                    None
                }
            }),
            theme_keys: vec!["--transition-delay"],
            handle: h(|v| vec![d("transition-delay", v)]),
            ..Default::default()
        },
    );
    let duration_property = || at_root(vec![property("--tw-duration", None, None)]);
    r.static_utility(
        "duration-initial",
        vec![duration_property(), d("--tw-duration", "initial")],
    );
    r.u.functional(
        "duration",
        Rc::new(move |c, ds| {
            if c.modifier.is_some() {
                return Out::Undefined;
            }
            let value = match &c.value {
                None => return Out::Undefined,
                Some(UValue::Arbitrary { value, .. }) => Some(value.clone()),
                Some(UValue::Named { value, fraction }) => {
                    let mut v = ds.theme.resolve(
                        Some(fraction.as_deref().unwrap_or(value)),
                        &["--transition-duration"],
                        0,
                    );
                    if v.is_none() && is_positive_integer(value) {
                        v = Some(format!("{value}ms"));
                    }
                    v
                }
            };
            let Some(value) = value else {
                return Out::Undefined;
            };
            Out::Nodes(vec![
                duration_property(),
                d("--tw-duration", &value),
                d("transition-duration", &value),
            ])
        }),
        Vec::new(),
    );
    let ease_property = || at_root(vec![property("--tw-ease", None, None)]);
    r.functional_utility(
        "ease",
        Desc {
            theme_keys: vec!["--ease"],
            handle: h(move |v| {
                vec![
                    ease_property(),
                    d("--tw-ease", v),
                    d("transition-timing-function", v),
                ]
            }),
            static_values: vec![
                (
                    "initial".into(),
                    vec![ease_property(), d("--tw-ease", "initial")],
                ),
                (
                    "linear".into(),
                    vec![
                        ease_property(),
                        d("--tw-ease", "linear"),
                        d("transition-timing-function", "linear"),
                    ],
                ),
            ],
            ..Default::default()
        },
    );
    for (n, v) in [
        ("auto", "auto"),
        ("scroll", "scroll-position"),
        ("contents", "contents"),
        ("transform", "transform"),
    ] {
        r.st(&format!("will-change-{n}"), &[("will-change", v)]);
    }
    r.functional_utility(
        "will-change",
        Desc {
            handle: h(|v| vec![d("will-change", v)]),
            ..Default::default()
        },
    );
    r.st(
        "content-none",
        &[("--tw-content", "none"), ("content", "none")],
    );
    r.functional_utility(
        "content",
        Desc {
            theme_keys: vec!["--content"],
            handle: h(|v| {
                vec![
                    at_root(vec![property("--tw-content", Some("\"\""), None)]),
                    d("--tw-content", v),
                    d("content", "var(--tw-content)"),
                ]
            }),
            ..Default::default()
        },
    );
    const CONTAIN: &str = "var(--tw-contain-size,) var(--tw-contain-layout,) var(--tw-contain-paint,) var(--tw-contain-style,)";
    let contain_properties = || {
        at_root(vec![
            property("--tw-contain-size", None, None),
            property("--tw-contain-layout", None, None),
            property("--tw-contain-paint", None, None),
            property("--tw-contain-style", None, None),
        ])
    };
    r.st("contain-none", &[("contain", "none")]);
    r.st("contain-content", &[("contain", "content")]);
    r.st("contain-strict", &[("contain", "strict")]);
    for (n, var, v) in [
        ("size", "size", "size"),
        ("inline-size", "size", "inline-size"),
        ("layout", "layout", "layout"),
        ("paint", "paint", "paint"),
        ("style", "style", "style"),
    ] {
        r.static_utility(
            &format!("contain-{n}"),
            vec![
                contain_properties(),
                d(&format!("--tw-contain-{var}"), v),
                d("contain", CONTAIN),
            ],
        );
    }
    r.functional_utility(
        "contain",
        Desc {
            handle: h(|v| vec![d("contain", v)]),
            ..Default::default()
        },
    );
    r.st(
        "forced-color-adjust-none",
        &[("forced-color-adjust", "none")],
    );
    r.st(
        "forced-color-adjust-auto",
        &[("forced-color-adjust", "auto")],
    );
}

const BOX_SHADOW: &str = "var(--tw-inset-shadow), var(--tw-inset-ring-shadow), var(--tw-ring-offset-shadow), var(--tw-ring-shadow), var(--tw-shadow)";
const NULL_SHADOW: &str = "0 0 #0000";

fn box_shadow_properties() -> Node {
    at_root(vec![
        property("--tw-shadow", Some(NULL_SHADOW), None),
        property("--tw-shadow-color", None, None),
        property("--tw-shadow-alpha", Some("100%"), Some("<percentage>")),
        property("--tw-inset-shadow", Some(NULL_SHADOW), None),
        property("--tw-inset-shadow-color", None, None),
        property(
            "--tw-inset-shadow-alpha",
            Some("100%"),
            Some("<percentage>"),
        ),
        property("--tw-ring-color", None, None),
        property("--tw-ring-shadow", Some(NULL_SHADOW), None),
        property("--tw-inset-ring-color", None, None),
        property("--tw-inset-ring-shadow", Some(NULL_SHADOW), None),
        property("--tw-ring-inset", None, None),
        property("--tw-ring-offset-width", Some("0px"), Some("<length>")),
        property("--tw-ring-offset-color", Some("#fff"), None),
        property("--tw-ring-offset-shadow", Some(NULL_SHADOW), None),
    ])
}

fn text_shadow_properties() -> Node {
    at_root(vec![
        property("--tw-text-shadow-color", None, None),
        property("--tw-text-shadow-alpha", Some("100%"), Some("<percentage>")),
    ])
}

/// `text-shadow`, `shadow` and `inset-shadow`: one shape, three names.
struct Shadow {
    root: &'static str,
    properties: fn() -> Node,
    /// The property the shadow goes in, and its `--tw-…-color` / `-alpha` variables' stem.
    target: &'static str,
    stem: &'static str,
    theme_key: &'static str,
    color_keys: &'static [&'static str],
    /// `box-shadow` after the shadow, for box shadows.
    trailing: bool,
    none: fn() -> Vec<Node>,
    arbitrary_prefix: &'static str,
}

fn shadow_utility(r: &mut Reg, s: Shadow) {
    let s = Rc::new(s);
    r.u.functional(
        s.root,
        Rc::new(move |c, ds| {
            let theme = &ds.theme;
            let mut alpha: Option<String> = None;
            if let Some(m) = &c.modifier {
                if m.arbitrary {
                    alpha = Some(m.value.clone());
                } else if is_valid_opacity_value(&m.value) {
                    alpha = Some(format!("{}%", m.value));
                }
            }
            let color_var = format!("--tw-{}-color", s.stem);
            let alpha_var = format!("--tw-{}-alpha", s.stem);
            let inject = |color: &str| format!("var({color_var}, {color})");
            let shadow = |value: &str, prefix: &str| {
                let mut nodes = vec![(s.properties)(), opt_decl(&alpha_var, alpha.clone())];
                nodes.extend(alpha_replaced_shadow_properties(
                    s.target,
                    value,
                    alpha.as_deref(),
                    &inject,
                    prefix,
                ));
                if s.trailing {
                    nodes.push(d("box-shadow", BOX_SHADOW));
                }
                nodes
            };
            let colored = |v: &str| {
                vec![
                    (s.properties)(),
                    d(&color_var, with_alpha(v, &format!("var({alpha_var})"))),
                ]
            };
            let Some(value) = &c.value else {
                return match theme.get(&[s.theme_key]) {
                    Some(v) => Out::Nodes(shadow(&v, "")),
                    None => Out::Undefined,
                };
            };
            if let UValue::Arbitrary { value, data_type } = value {
                let t = data_type
                    .clone()
                    .or_else(|| infer_data_type(value, &["color"]));
                if t.as_deref() == Some("color") {
                    return as_color(value, c.modifier.as_ref(), theme)
                        .map(|v| colored(&v))
                        .into();
                }
                return Out::Nodes(shadow(value, s.arbitrary_prefix));
            }
            let v = named(c).unwrap();
            match v {
                "none" => {
                    if c.modifier.is_some() {
                        return Out::Undefined;
                    }
                    return Out::Nodes((s.none)());
                }
                "inherit" => {
                    if c.modifier.is_some() {
                        return Out::Undefined;
                    }
                    return Out::Nodes(vec![(s.properties)(), d(&color_var, "inherit")]);
                }
                _ => {}
            }
            if let Some(raw) = theme
                .get(&[&format!("{}-{v}", s.theme_key)])
                .filter(|x| !x.is_empty())
            {
                return Out::Nodes(shadow(&raw, ""));
            }
            resolve_theme_color(c, theme, s.color_keys)
                .filter(|v| !v.is_empty())
                .map(|v| colored(&v))
                .into()
        }),
        Vec::new(),
    );
}

fn shadows(r: &mut Reg, theme: &Theme) {
    r.static_utility(
        "text-shadow-initial",
        vec![
            text_shadow_properties(),
            d("--tw-text-shadow-color", "initial"),
        ],
    );
    shadow_utility(
        r,
        Shadow {
            root: "text-shadow",
            properties: text_shadow_properties,
            target: "text-shadow",
            stem: "text-shadow",
            theme_key: "--text-shadow",
            color_keys: &["--text-shadow-color", "--color"],
            trailing: false,
            none: || vec![text_shadow_properties(), d("text-shadow", "none")],
            arbitrary_prefix: "",
        },
    );
    r.static_utility(
        "shadow-initial",
        vec![box_shadow_properties(), d("--tw-shadow-color", "initial")],
    );
    shadow_utility(
        r,
        Shadow {
            root: "shadow",
            properties: box_shadow_properties,
            target: "--tw-shadow",
            stem: "shadow",
            theme_key: "--shadow",
            color_keys: &["--box-shadow-color", "--color"],
            trailing: true,
            none: || {
                vec![
                    box_shadow_properties(),
                    d("--tw-shadow", NULL_SHADOW),
                    d("box-shadow", BOX_SHADOW),
                ]
            },
            arbitrary_prefix: "",
        },
    );
    r.static_utility(
        "inset-shadow-initial",
        vec![
            box_shadow_properties(),
            d("--tw-inset-shadow-color", "initial"),
        ],
    );
    shadow_utility(
        r,
        Shadow {
            root: "inset-shadow",
            properties: box_shadow_properties,
            target: "--tw-inset-shadow",
            stem: "inset-shadow",
            theme_key: "--inset-shadow",
            color_keys: &["--box-shadow-color", "--color"],
            trailing: true,
            none: || {
                vec![
                    box_shadow_properties(),
                    d("--tw-inset-shadow", format!("inset {NULL_SHADOW}")),
                    d("box-shadow", BOX_SHADOW),
                ]
            },
            arbitrary_prefix: "inset",
        },
    );

    r.static_utility(
        "ring-inset",
        vec![box_shadow_properties(), d("--tw-ring-inset", "inset")],
    );
    let default_ring_color = theme
        .get(&["--default-ring-color"])
        .unwrap_or_else(|| "currentcolor".into());
    let ring_value = move |v: &str| {
        format!(
            "var(--tw-ring-inset,) 0 0 0 calc({v} + var(--tw-ring-offset-width)) var(--tw-ring-color, {default_ring_color})"
        )
    };
    let inset_ring_value =
        |v: &str| format!("inset 0 0 0 {v} var(--tw-inset-ring-color, currentcolor)");
    for (root, shadow_var, color_var, value_of, default) in [
        (
            "ring",
            "--tw-ring-shadow",
            "--tw-ring-color",
            Rc::new(ring_value) as Rc<dyn Fn(&str) -> String>,
            None,
        ),
        (
            "inset-ring",
            "--tw-inset-ring-shadow",
            "--tw-inset-ring-color",
            Rc::new(inset_ring_value) as Rc<dyn Fn(&str) -> String>,
            Some("1px"),
        ),
    ] {
        r.u.functional(
            root,
            Rc::new(move |c, ds| {
                let theme = &ds.theme;
                let width = |v: &str| {
                    vec![
                        box_shadow_properties(),
                        d(shadow_var, value_of(v)),
                        d("box-shadow", BOX_SHADOW),
                    ]
                };
                let Some(value) = &c.value else {
                    if c.modifier.is_some() {
                        return Out::Undefined;
                    }
                    let v = match default {
                        Some(d) => d.to_string(),
                        None => theme
                            .get(&["--default-ring-width"])
                            .unwrap_or_else(|| "1px".into()),
                    };
                    return Out::Nodes(width(&v));
                };
                if let UValue::Arbitrary { value, data_type } = value {
                    let t = data_type
                        .clone()
                        .or_else(|| infer_data_type(value, &["color", "length"]));
                    if t.as_deref() == Some("length") {
                        if c.modifier.is_some() {
                            return Out::Undefined;
                        }
                        return Out::Nodes(width(value));
                    }
                    return as_color(value, c.modifier.as_ref(), theme)
                        .map(|v| vec![d(color_var, v)])
                        .into();
                }
                if let Some(v) = resolve_theme_color(c, theme, &["--ring-color", "--color"])
                    .filter(|v| !v.is_empty())
                {
                    return Out::Nodes(vec![d(color_var, v)]);
                }
                if c.modifier.is_some() {
                    return Out::Undefined;
                }
                let v = named(c).unwrap();
                let mut w = theme.resolve(Some(v), &["--ring-width"], 0);
                if w.is_none() && is_positive_integer(v) {
                    w = Some(format!("{v}px"));
                }
                match w.filter(|x| !x.is_empty()) {
                    Some(w) => Out::Nodes(width(&w)),
                    None => Out::Undefined,
                }
            }),
            Vec::new(),
        );
    }
    const RING_OFFSET: &str =
        "var(--tw-ring-inset,) 0 0 0 var(--tw-ring-offset-width) var(--tw-ring-offset-color)";
    r.u.functional(
        "ring-offset",
        Rc::new(|c, ds| {
            let theme = &ds.theme;
            let Some(value) = &c.value else {
                return Out::Undefined;
            };
            if let UValue::Arbitrary { value, data_type } = value {
                let t = data_type
                    .clone()
                    .or_else(|| infer_data_type(value, &["color", "length"]));
                if t.as_deref() == Some("length") {
                    if c.modifier.is_some() {
                        return Out::Undefined;
                    }
                    return Out::Nodes(vec![
                        d("--tw-ring-offset-width", value),
                        d("--tw-ring-offset-shadow", RING_OFFSET),
                    ]);
                }
                return as_color(value, c.modifier.as_ref(), theme)
                    .map(|v| vec![d("--tw-ring-offset-color", v)])
                    .into();
            }
            let v = named(c).unwrap();
            if let Some(w) = theme
                .resolve(Some(v), &["--ring-offset-width"], 0)
                .filter(|x| !x.is_empty())
            {
                if c.modifier.is_some() {
                    return Out::Undefined;
                }
                return Out::Nodes(vec![
                    d("--tw-ring-offset-width", w),
                    d("--tw-ring-offset-shadow", RING_OFFSET),
                ]);
            } else if is_positive_integer(v) {
                if c.modifier.is_some() {
                    return Out::Undefined;
                }
                return Out::Nodes(vec![
                    d("--tw-ring-offset-width", format!("{v}px")),
                    d("--tw-ring-offset-shadow", RING_OFFSET),
                ]);
            }
            resolve_theme_color(c, theme, &["--ring-offset-color", "--color"])
                .filter(|v| !v.is_empty())
                .map(|v| vec![d("--tw-ring-offset-color", v)])
                .into()
        }),
        Vec::new(),
    );
}

const BARE_VALUE_DATA_TYPES: &[&str] = &["number", "integer", "ratio", "percentage"];

fn utility_root(name: &str) -> Option<&str> {
    let b = name.as_bytes();
    let mut i = 0;
    if b.first() == Some(&b'-') {
        i = 1;
    }
    if !b.get(i).is_some_and(|c| c.is_ascii_lowercase()) {
        return None;
    }
    i += 1;
    while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_' || b[i] == b'-') {
        i += 1;
    }
    Some(&name[..i])
}

pub fn is_valid_static_utility_name(name: &str) -> bool {
    let Some(root) = utility_root(name) else {
        return false;
    };
    let value = &name[root.len()..];
    if value.is_empty() {
        return !root.ends_with('-');
    }
    let vb = value.as_bytes();
    let digit_or_none = |c: Option<u8>| c.is_none_or(|c| c.is_ascii_digit());
    let previous = |i: usize| {
        if i > 0 {
            Some(vb[i - 1])
        } else {
            root.as_bytes().last().copied()
        }
    };
    let mut seen_slash = false;
    for i in 0..vb.len() {
        match vb[i] {
            b'%' => {
                if i != vb.len() - 1 || !digit_or_none(previous(i)) {
                    return false;
                }
            }
            b'/' => {
                if i == vb.len() - 1 || seen_slash {
                    return false;
                }
                seen_slash = true;
            }
            b'.' => {
                if !digit_or_none(previous(i)) || !digit_or_none(vb.get(i + 1).copied()) {
                    return false;
                }
            }
            b'_' | b'-' => {}
            c if c.is_ascii_alphanumeric() => {}
            _ => return false,
        }
    }
    true
}

pub fn is_valid_functional_utility_name(name: &str) -> bool {
    let Some(name) = name.strip_suffix("-*") else {
        return false;
    };
    utility_root(name).is_some_and(|root| root.len() == name.len())
}

/// Registers a `@utility` with the utilities, once its body is final.
pub type Registration = Box<dyn FnOnce(&mut Utilities)>;

/// Returns a `@utility`'s registration, or `None` when its name is not a utility's. Its body is read from `body` each
/// time, as `@apply` may still write into it; `--value(…)` is normalized in `nodes` first.
pub fn create_css_utility_shared(
    params: &str,
    nodes: &mut [Node],
    body: Rc<std::cell::RefCell<Vec<Node>>>,
) -> Option<Registration> {
    let name = unescape(params);
    if is_valid_functional_utility_name(&name) {
        normalize_value_functions(nodes);
        let root = name[..name.len() - 2].to_string();
        return Some(Box::new(move |u: &mut Utilities| {
            u.functional(
                &root,
                Rc::new(move |c, ds| css_utility(&body.borrow(), c, ds)),
                Vec::new(),
            );
        }));
    }
    if is_valid_static_utility_name(&name) {
        return Some(Box::new(move |u: &mut Utilities| {
            u.static_(
                &name,
                Rc::new(move |_, _| Out::Nodes(body.borrow().clone())),
            );
        }));
    }
    None
}

/// Normalizes `--value(--spacing)` into `--value(--spacing-*)` and the like, as Tailwind does.
fn normalize_value_functions(nodes: &mut [Node]) {
    use std::sync::LazyLock;
    static ESCAPED_STAR: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\\\*").unwrap());
    static TWO_KEYS: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"--(.*?)\s--(.*?)").unwrap());
    static SPACE: LazyLock<regex::Regex> = LazyLock::new(|| regex::Regex::new(r"\s+").unwrap());
    static STARS: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(-\*){2,}").unwrap());
    for node in nodes.iter_mut() {
        match node {
            Node::Decl { value: Some(v), .. } => {
                if !v.contains("--value(") && !v.contains("--modifier(") {
                    continue;
                }
                let mut ast = value::parse(v);
                fn visit(nodes: &mut [V]) {
                    for n in nodes.iter_mut() {
                        let V::Func(name, children) = n else { continue };
                        if name == "--spacing" {
                            visit(children);
                            continue;
                        }
                        if name != "--value" && name != "--modifier" {
                            visit(children);
                            continue;
                        }
                        let args: Vec<String> = segment(&value::to_css(children), ',')
                            .into_iter()
                            .map(|arg| {
                                let arg = ESCAPED_STAR.replace_all(&arg, "*").into_owned();
                                let arg = TWO_KEYS.replace_all(&arg, "--$1-*--$2").into_owned();
                                let arg = SPACE.replace_all(&arg, "").into_owned();
                                let mut arg = STARS.replace_all(&arg, "-*").into_owned();
                                if arg.starts_with("--")
                                    && !arg.contains('(')
                                    && !arg.contains("-*")
                                {
                                    arg.push_str("-*");
                                }
                                arg
                            })
                            .collect();
                        *children = value::parse(&args.join(","));
                    }
                }
                visit(&mut ast);
                *v = value::to_css(&ast);
            }
            Node::Rule { nodes, .. }
            | Node::AtRule { nodes, .. }
            | Node::Context { nodes, .. }
            | Node::AtRoot(nodes) => normalize_value_functions(nodes),
            _ => {}
        }
    }
}

/// What a candidate's value or modifier is, for `--value(…)` and `--modifier(…)`.
enum Given<'a> {
    None,
    Named {
        value: &'a str,
        fraction: Option<&'a str>,
    },
    Arbitrary {
        value: &'a str,
        data_type: Option<&'a str>,
    },
}

struct Resolved {
    nodes: Vec<V>,
    ratio: bool,
}

fn resolve_value_function(given: &Given, args: &[V], ds: &DesignSystem) -> Option<Resolved> {
    let plain = |nodes: Vec<V>| {
        Some(Resolved {
            nodes,
            ratio: false,
        })
    };
    if let Given::None = given {
        for arg in args {
            if let V::Func(name, nodes) = arg
                && name == "--default"
            {
                return plain(nodes.clone());
            }
        }
        return None;
    }
    for arg in args {
        let V::Word(w) = arg else { continue };
        match given {
            Given::Named { value, fraction } => {
                let quoted = (w.starts_with('\'') || w.starts_with('"'))
                    && w.len() >= 2
                    && w.as_bytes()[w.len() - 1] == w.as_bytes()[0];
                if quoted && &w[1..w.len() - 1] == *value {
                    return plain(value::parse(value));
                } else if quoted && !w.is_empty() {
                    continue;
                } else if w.starts_with("--") {
                    if let Some(key) = w.strip_suffix("-*") {
                        if let Some(r) = ds
                            .theme
                            .resolve(Some(value), &[key], 0)
                            .filter(|r| !r.is_empty())
                        {
                            return plain(value::parse(&r));
                        }
                    } else {
                        let mut keys: Vec<&str> = w.split("-*").collect();
                        if keys.len() <= 1 {
                            continue;
                        }
                        let first = keys.remove(0);
                        if let Some((_, options)) = ds.theme.resolve_with(value, &[first], &keys) {
                            let last = keys.last().unwrap();
                            if let Some((_, r)) = options
                                .iter()
                                .find(|(k, _)| k == last)
                                .filter(|(_, r)| !r.is_empty())
                            {
                                return plain(value::parse(r));
                            }
                        }
                    }
                } else {
                    if !BARE_VALUE_DATA_TYPES.contains(&w.as_str()) {
                        continue;
                    }
                    let resolved = if w == "ratio" {
                        fraction.unwrap_or("")
                    } else {
                        value
                    };
                    if resolved.is_empty() {
                        continue;
                    }
                    let Some(t) = infer_data_type(resolved, &[w.as_str()]) else {
                        continue;
                    };
                    let int = |s: &str| {
                        let n = js_number(s);
                        n.is_finite() && n.fract() == 0.0 && n >= 0.0
                    };
                    if t == "ratio" {
                        let parts = segment(resolved, '/');
                        if !int(&parts[0]) || !int(parts.get(1).map(|s| s.as_str()).unwrap_or("x"))
                        {
                            continue;
                        }
                        return Some(Resolved {
                            nodes: value::parse(&format!(
                                "{} / {}",
                                parts[0].trim(),
                                parts[1].trim()
                            )),
                            ratio: true,
                        });
                    } else if (t == "number" && !is_valid_spacing_multiplier(resolved))
                        || (t == "percentage"
                            && !is_positive_integer(&resolved[..resolved.len() - 1]))
                    {
                        continue;
                    }
                    return plain(value::parse(resolved));
                }
            }
            Given::Arbitrary { value, data_type } => {
                if !(w.starts_with('[') && w.ends_with(']') && w.len() >= 2) {
                    continue;
                }
                let want = &w[1..w.len() - 1];
                if want == "*" {
                    return plain(value::parse(value));
                }
                if let Some(t) = data_type {
                    if *t != want {
                        continue;
                    }
                    return plain(value::parse(value));
                }
                if infer_data_type(value, &[want]).is_some() {
                    return plain(value::parse(value));
                }
            }
            Given::None => {}
        }
    }
    None
}

/// Builds a functional `@utility` for one candidate.
fn css_utility(body: &[Node], c: &Candidate, ds: &DesignSystem) -> Out {
    let given_value = match &c.value {
        None => Given::None,
        Some(UValue::Named { value, fraction }) => Given::Named {
            value,
            fraction: fraction.as_deref(),
        },
        Some(UValue::Arbitrary { value, data_type }) => Given::Arbitrary {
            value,
            data_type: data_type.as_deref(),
        },
    };
    let given_modifier = match &c.modifier {
        None => Given::None,
        Some(m) if m.arbitrary => Given::Arbitrary {
            value: &m.value,
            data_type: None,
        },
        // A modifier has no fraction of its own: `--modifier(ratio)` reads its value.
        Some(m) => Given::Named {
            value: &m.value,
            fraction: Some(&m.value),
        },
    };
    struct State {
        used_value: bool,
        resolved_value: bool,
        used_modifier: bool,
        resolved_modifier: bool,
        resolved_ratio: bool,
    }
    let mut st = State {
        used_value: false,
        resolved_value: false,
        used_modifier: false,
        resolved_modifier: false,
        resolved_ratio: false,
    };

    // Declarations under a rule or at-rule; `marks` collects those that resolved a non-ratio `--value`.
    fn visit(
        nodes: &mut Vec<Node>,
        st: &mut State,
        gv: &Given,
        gm: &Given,
        ds: &DesignSystem,
        plain_value: &mut Vec<*const Node>,
    ) {
        let mut i = 0;
        while i < nodes.len() {
            if let Node::Decl { value: Some(v), .. } = &mut nodes[i] {
                if v.is_empty() {
                    i += 1;
                    continue;
                }
                let mut ast = value::parse(v);
                let mut remove = false;
                let mut was_plain = false;
                fn walk(
                    ast: &mut Vec<V>,
                    st: &mut State,
                    gv: &Given,
                    gm: &Given,
                    ds: &DesignSystem,
                    remove: &mut bool,
                    was_plain: &mut bool,
                ) -> bool {
                    let mut j = 0;
                    while j < ast.len() {
                        if let V::Func(name, children) = &mut ast[j] {
                            if name == "--value" {
                                st.used_value = true;
                                match resolve_value_function(gv, children, ds) {
                                    Some(r) => {
                                        st.resolved_value = true;
                                        if r.ratio {
                                            st.resolved_ratio = true;
                                        } else {
                                            *was_plain = true;
                                        }
                                        let n = r.nodes.len();
                                        ast.splice(j..j + 1, r.nodes);
                                        j += n;
                                        continue;
                                    }
                                    None => {
                                        *remove = true;
                                        return true;
                                    }
                                }
                            } else if name == "--modifier" {
                                st.used_modifier = true;
                                match resolve_value_function(gm, children, ds) {
                                    Some(r) => {
                                        st.resolved_modifier = true;
                                        let n = r.nodes.len();
                                        ast.splice(j..j + 1, r.nodes);
                                        j += n;
                                        continue;
                                    }
                                    None => {
                                        *remove = true;
                                        return true;
                                    }
                                }
                            } else if walk(children, st, gv, gm, ds, remove, was_plain) {
                                return true;
                            }
                        }
                        j += 1;
                    }
                    false
                }
                walk(&mut ast, st, gv, gm, ds, &mut remove, &mut was_plain);
                if remove {
                    nodes.remove(i);
                    continue;
                }
                *v = value::to_css(&ast);
                if was_plain {
                    plain_value.push(&nodes[i] as *const Node);
                }
            } else if let Node::Rule {
                nodes: children, ..
            }
            | Node::AtRule {
                nodes: children, ..
            } = &mut nodes[i]
            {
                visit(children, st, gv, gm, ds, plain_value);
            }
            i += 1;
        }
    }
    let mut nodes = body.to_vec();
    let mut plain_value: Vec<*const Node> = Vec::new();
    visit(
        &mut nodes,
        &mut st,
        &given_value,
        &given_modifier,
        ds,
        &mut plain_value,
    );

    if !st.used_value || !st.resolved_value {
        return Out::Null;
    }
    if st.used_modifier && !st.resolved_modifier && c.modifier.is_some() {
        return Out::Null;
    }
    if st.resolved_ratio && st.resolved_modifier {
        return Out::Null;
    }
    if c.modifier.is_some() && !st.resolved_ratio && !st.resolved_modifier {
        return Out::Null;
    }
    if st.resolved_ratio {
        fn drop(nodes: &mut Vec<Node>, marked: &[*const Node]) {
            nodes.retain(|n| !marked.contains(&(n as *const Node)));
            for n in nodes.iter_mut() {
                if let Node::Rule { nodes: c, .. } | Node::AtRule { nodes: c, .. } = n {
                    drop(c, marked);
                }
            }
        }
        drop(&mut nodes, &plain_value);
    }
    Out::Nodes(nodes)
}

/// Registers Tailwind 3's names that Tailwind 4 still takes (`compat/legacy-utilities.ts`).
pub fn register_legacy(u: &mut Utilities) {
    let mut r = Reg {
        u: std::mem::take(u),
    };
    for (v, dir) in [
        ("t", "top"),
        ("tr", "top right"),
        ("r", "right"),
        ("br", "bottom right"),
        ("b", "bottom"),
        ("bl", "bottom left"),
        ("l", "left"),
        ("tl", "top left"),
    ] {
        r.static_utility(
            &format!("bg-gradient-to-{v}"),
            vec![
                d("--tw-gradient-position", format!("to {dir} in oklab")),
                d(
                    "background-image",
                    "linear-gradient(var(--tw-gradient-stops))",
                ),
            ],
        );
    }
    r.st("bg-left-top", &[("background-position", "left top")]);
    r.st("bg-right-top", &[("background-position", "right top")]);
    r.st("bg-left-bottom", &[("background-position", "left bottom")]);
    r.st(
        "bg-right-bottom",
        &[("background-position", "right bottom")],
    );
    r.st("object-left-top", &[("object-position", "left top")]);
    r.st("object-right-top", &[("object-position", "right top")]);
    r.st("object-left-bottom", &[("object-position", "left bottom")]);
    r.st(
        "object-right-bottom",
        &[("object-position", "right bottom")],
    );
    r.u.functional(
        "max-w-screen",
        Rc::new(|c, ds| {
            let Some(v) = named(c) else {
                return Out::Undefined;
            };
            ds.theme
                .resolve(Some(v), &["--breakpoint"], 0)
                .filter(|v| !v.is_empty())
                .map(|v| vec![d("max-width", v)])
                .into()
        }),
        Vec::new(),
    );
    r.st("overflow-ellipsis", &[("text-overflow", "ellipsis")]);
    r.st(
        "decoration-slice",
        &[
            ("-webkit-box-decoration-break", "slice"),
            ("box-decoration-break", "slice"),
        ],
    );
    r.st(
        "decoration-clone",
        &[
            ("-webkit-box-decoration-break", "clone"),
            ("box-decoration-break", "clone"),
        ],
    );
    for (name, property) in [("flex-shrink", "flex-shrink"), ("flex-grow", "flex-grow")] {
        r.u.functional(
            name,
            Rc::new(move |c, _| {
                if c.modifier.is_some() {
                    return Out::Undefined;
                }
                match &c.value {
                    None => Out::Nodes(vec![d(property, "1")]),
                    Some(UValue::Arbitrary { value, .. }) => Out::Nodes(vec![d(property, value)]),
                    Some(UValue::Named { value, .. }) if is_positive_integer(value) => {
                        Out::Nodes(vec![d(property, value)])
                    }
                    _ => Out::Undefined,
                }
            }),
            Vec::new(),
        );
    }
    r.st("order-none", &[("order", "0")]);
    r.st("break-words", &[("overflow-wrap", "break-word")]);
    for (name, property) in [("start", "inset-inline-start"), ("end", "inset-inline-end")] {
        r.st(&format!("{name}-auto"), &[(property, "auto")]);
        r.st(&format!("{name}-full"), &[(property, "100%")]);
        r.st(&format!("-{name}-full"), &[(property, "-100%")]);
        r.st(&format!("{name}-px"), &[(property, "1px")]);
        r.st(&format!("-{name}-px"), &[(property, "-1px")]);
        for negative in [true, false] {
            r.u.functional(
                &if negative {
                    format!("-{name}")
                } else {
                    name.to_string()
                },
                Rc::new(move |c, ds| {
                    let theme = &ds.theme;
                    let neg = |v: String| {
                        if negative {
                            format!("calc({v} * -1)")
                        } else {
                            v
                        }
                    };
                    let (v, fraction) = match &c.value {
                        None => return Out::Undefined,
                        Some(UValue::Arbitrary { value, .. }) => {
                            if c.modifier.is_some() {
                                return Out::Undefined;
                            }
                            return Out::Nodes(vec![d(property, neg(value.clone()))]);
                        }
                        Some(UValue::Named { value, fraction }) => (value, fraction),
                    };
                    let mut value = theme.resolve(
                        Some(fraction.as_deref().unwrap_or(v)),
                        &["--inset", "--spacing"],
                        0,
                    );
                    if value.is_none()
                        && let Some(f) = fraction
                    {
                        let parts = segment(f, '/');
                        if !is_positive_integer(&parts[0])
                            || !is_positive_integer(parts.get(1).map(|s| s.as_str()).unwrap_or(""))
                        {
                            return Out::Undefined;
                        }
                        value = Some(format!("calc({f} * 100%)"));
                    }
                    if value.is_none()
                        && negative
                        && let Some(m) = theme.resolve(None, &["--spacing"], 0)
                        && is_valid_spacing_multiplier(v)
                    {
                        return Out::Nodes(vec![d(property, format!("calc({m} * -{v})"))]);
                    }
                    if value.is_none()
                        && let Some(m) = theme.resolve(None, &["--spacing"], 0)
                        && is_valid_spacing_multiplier(v)
                    {
                        value = Some(format!("calc({m} * {v})"));
                    }
                    match value {
                        Some(v) => Out::Nodes(vec![d(property, neg(v))]),
                        None => Out::Undefined,
                    }
                }),
                Vec::new(),
            );
        }
    }
    *u = r.u;
}

// @@FNS@@
