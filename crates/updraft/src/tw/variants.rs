//! Tailwind's variants (`variants.ts`): registered in Tailwind's order, which is the order they sort in.

use std::collections::HashMap;
use std::rc::Rc;

use indexmap::IndexMap;

use super::candidate::Variant;
use super::compile::apply_variant;
use super::design::DesignSystem;
use super::selector::is_attribute_selector;
use super::theme::Theme;
use super::utils::{compare_breakpoints, is_positive_integer, segment};
use super::value::{self, V};
use crate::css::{self, Node, Walk, at_rule, decl, rule, rule_or_at};

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum VKind {
    Static,
    Functional,
    Compound,
}

pub const NEVER: u8 = 0;
pub const AT_RULES: u8 = 1 << 0;
pub const STYLE_RULES: u8 = 1 << 1;

/// A variant's effect on the rule it wraps; `None` when it does not apply.
pub type ApplyFn = Rc<dyn Fn(&mut Node, &Variant, &DesignSystem) -> Option<()>>;
pub type CompareFn = Rc<dyn Fn(&Variant, &Variant, &Theme) -> i32>;

#[derive(Clone)]
pub struct Entry {
    pub kind: VKind,
    pub order: u32,
    pub apply: ApplyFn,
    pub compounds_with: u8,
    pub compounds: u8,
}

#[derive(Default)]
pub struct Variants {
    pub compare_fns: HashMap<u32, CompareFn>,
    pub variants: IndexMap<String, Entry>,
    group_order: Option<u32>,
    last_order: u32,
}

/// Returns the nodes a rule or at-rule wraps.
pub fn nodes_of(node: &mut Node) -> &mut Vec<Node> {
    node.children_mut().expect("a rule")
}

pub fn take_nodes(node: &mut Node) -> Vec<Node> {
    std::mem::take(nodes_of(node))
}

impl Variants {
    pub fn static_(
        &mut self,
        name: &str,
        apply: ApplyFn,
        compounds: Option<u8>,
        order: Option<u32>,
    ) {
        self.set(
            name,
            VKind::Static,
            apply,
            NEVER,
            compounds.unwrap_or(STYLE_RULES),
            order,
        );
    }

    pub fn functional(&mut self, name: &str, apply: ApplyFn, compounds: Option<u8>) {
        self.set(
            name,
            VKind::Functional,
            apply,
            NEVER,
            compounds.unwrap_or(STYLE_RULES),
            None,
        );
    }

    pub fn compound(&mut self, name: &str, compounds_with: u8, apply: ApplyFn) {
        self.set(
            name,
            VKind::Compound,
            apply,
            compounds_with,
            STYLE_RULES,
            None,
        );
    }

    /// Registers a `@custom-variant` with a body: the body, with the rule in place of its `@slot`.
    pub fn from_ast(&mut self, name: &str, ast: Vec<Node>) {
        let mut selectors = Vec::new();
        let mut uses_at_variant = false;
        let mut copy = ast.clone();
        css::visit(&mut copy, &mut |node| {
            match node {
                Node::Rule { selector, .. } => selectors.push(selector.clone()),
                Node::AtRule { name, .. } if name == "@variant" => uses_at_variant = true,
                Node::AtRule { name, params, .. } if name != "@slot" => {
                    selectors.push(format!("{name} {params}"))
                }
                _ => {}
            }
            Walk::Continue
        });
        let compounds = compounds_for_selectors(&selectors);
        self.static_(
            name,
            Rc::new(move |r, _, ds| {
                let mut body = ast.clone();
                css::fresh_ids(&mut body);
                if uses_at_variant {
                    substitute_at_variant(&mut body, ds).ok()?;
                }
                substitute_at_slot(&mut body, &take_nodes(r));
                *nodes_of(r) = body;
                Some(())
            }),
            Some(compounds),
            None,
        );
    }

    pub fn group(&mut self, f: impl FnOnce(&mut Self), compare: Option<CompareFn>) {
        let order = self.next_order();
        self.group_order = Some(order);
        if let Some(c) = compare {
            self.compare_fns.insert(order, c);
        }
        f(self);
        self.group_order = None;
    }

    pub fn has(&self, name: &str) -> bool {
        self.variants.contains_key(name)
    }

    pub fn get(&self, name: &str) -> Option<&Entry> {
        self.variants.get(name)
    }

    pub fn kind(&self, name: &str) -> Option<VKind> {
        self.variants.get(name).map(|e| e.kind)
    }

    pub fn compounds_with(&self, parent: &str, child: &Variant) -> bool {
        let Some(parent) = self.variants.get(parent) else {
            return false;
        };
        let child_compounds = match child {
            Variant::Arbitrary { selector, .. } => {
                compounds_for_selectors(std::slice::from_ref(selector))
            }
            other => match self.variants.get(other.root()) {
                Some(e) => e.compounds,
                None => return false,
            },
        };
        if parent.kind != VKind::Compound {
            return false;
        }
        if child_compounds == NEVER || parent.compounds_with == NEVER {
            return false;
        }
        parent.compounds_with & child_compounds != 0
    }

    pub fn compare(&self, a: Option<&Variant>, z: Option<&Variant>, theme: &Theme) -> i32 {
        let (a, z) = match (a, z) {
            (Some(a), Some(z)) if std::ptr::eq(a, z) => return 0,
            (None, None) => return 0,
            (None, _) => return -1,
            (_, None) => return 1,
            (Some(a), Some(z)) => (a, z),
        };
        match (a, z) {
            (Variant::Arbitrary { selector: x, .. }, Variant::Arbitrary { selector: y, .. }) => {
                return if x < y { -1 } else { 1 };
            }
            (Variant::Arbitrary { .. }, _) => return 1,
            (_, Variant::Arbitrary { .. }) => return -1,
            _ => {}
        }
        let a_order = self.variants[a.root()].order;
        let z_order = self.variants[z.root()].order;
        if a_order != z_order {
            return a_order as i32 - z_order as i32;
        }
        if let (
            Variant::Compound {
                variant: av,
                modifier: am,
                ..
            },
            Variant::Compound {
                variant: zv,
                modifier: zm,
                ..
            },
        ) = (a, z)
        {
            let order = self.compare(Some(av), Some(zv), theme);
            if order != 0 {
                return order;
            }
            return match (am, zm) {
                (Some(x), Some(y)) => {
                    if x.value < y.value {
                        -1
                    } else {
                        1
                    }
                }
                (Some(_), None) => 1,
                (None, Some(_)) => -1,
                (None, None) => 0,
            };
        }
        if let Some(f) = self.compare_fns.get(&a_order) {
            return f(a, z, theme);
        }
        if a.root() != z.root() {
            return if a.root() < z.root() { -1 } else { 1 };
        }
        let value = |v: &Variant| match v {
            Variant::Functional { value, .. } => value.clone(),
            _ => None,
        };
        let (av, zv) = (value(a), value(z));
        let Some(av) = av else { return -1 };
        let Some(zv) = zv else { return 1 };
        if av.arbitrary && !zv.arbitrary {
            return 1;
        }
        if !av.arbitrary && zv.arbitrary {
            return -1;
        }
        if av.value < zv.value { -1 } else { 1 }
    }

    fn set(
        &mut self,
        name: &str,
        kind: VKind,
        apply: ApplyFn,
        compounds_with: u8,
        compounds: u8,
        order: Option<u32>,
    ) {
        if let Some(existing) = self.variants.get_mut(name) {
            existing.kind = kind;
            existing.apply = apply;
            existing.compounds = compounds;
        } else {
            let order = match order {
                Some(o) => o,
                None => {
                    self.last_order = self.next_order();
                    self.last_order
                }
            };
            self.variants.insert(
                name.to_string(),
                Entry {
                    kind,
                    order,
                    apply,
                    compounds_with,
                    compounds,
                },
            );
        }
    }

    fn next_order(&self) -> u32 {
        self.group_order.unwrap_or(self.last_order + 1)
    }
}

pub fn compounds_for_selectors(selectors: &[String]) -> u8 {
    let mut compounds = NEVER;
    for sel in selectors {
        if sel.starts_with('@') {
            if !sel.starts_with("@media")
                && !sel.starts_with("@supports")
                && !sel.starts_with("@container")
            {
                return NEVER;
            }
            compounds |= AT_RULES;
            continue;
        }
        if sel.contains("::") {
            return NEVER;
        }
        compounds |= STYLE_RULES;
    }
    compounds
}

/// Returns whether `name` matches `@?[a-z0-9][a-zA-Z0-9_-]*` without ending in `_` or `-`.
pub fn is_valid_variant_name(name: &str) -> bool {
    let rest = name.strip_prefix('@').unwrap_or(name);
    let b = rest.as_bytes();
    let Some(first) = b.first() else { return false };
    if !(first.is_ascii_lowercase() || first.is_ascii_digit()) {
        return false;
    }
    if !b
        .iter()
        .all(|c| c.is_ascii_alphanumeric() || *c == b'_' || *c == b'-')
    {
        return false;
    }
    !matches!(b.last(), Some(b'_' | b'-'))
}

fn static_variant(variants: &mut Variants, name: &str, selectors: &[&str], compounds: Option<u8>) {
    let selectors: Vec<String> = selectors.iter().map(|s| s.to_string()).collect();
    let compounds = compounds.unwrap_or_else(|| compounds_for_selectors(&selectors));
    variants.static_(
        name,
        Rc::new(move |r, _, _| {
            let nodes = take_nodes(r);
            *nodes_of(r) = selectors
                .iter()
                .map(|s| rule_or_at(s, nodes.clone()))
                .collect();
            Some(())
        }),
        Some(compounds),
        None,
    );
}

fn negate_conditions(rule_name: &str, conditions: Vec<String>) -> Vec<String> {
    conditions
        .into_iter()
        .map(|condition| {
            if rule_name == "@container" {
                let mut ast = value::parse(condition.trim());
                let is_fn = |v: &V| matches!(v, V::Func(..));
                if !ast.is_empty() && is_fn(&ast[0]) {
                    return format!("not {condition}");
                } else if ast.len() >= 3 && ast[0].is_word("not") && is_fn(&ast[2]) {
                    ast.drain(0..2);
                    return value::to_css(&ast);
                } else if ast.len() >= 5
                    && matches!(ast[0], V::Word(_))
                    && ast[2].is_word("not")
                    && is_fn(&ast[4])
                {
                    ast.drain(2..4);
                    return value::to_css(&ast);
                } else if ast.len() >= 3
                    && matches!(&ast[0], V::Word(w) if w != "not")
                    && is_fn(&ast[2])
                {
                    ast.splice(1..1, [V::Sep(" ".into()), V::Word("not".into())]);
                    return value::to_css(&ast);
                }
                return format!("not {condition}");
            }
            let condition = condition.trim().to_string();
            let parts = segment(&condition, ' ');
            if parts[0] == "not" {
                return parts[1..].join(" ");
            }
            format!("not {condition}")
        })
        .collect()
}

fn negate_at_rule(name: &str, params: &str) -> Option<Node> {
    if !["@media", "@supports", "@container"].contains(&name) {
        return None;
    }
    let conditions = segment(params, ',');
    if conditions.len() > 1 {
        return None;
    }
    Some(at_rule(
        name,
        negate_conditions(name, conditions).join(", "),
        Vec::new(),
    ))
}

fn negate_selector(selector: &str) -> Option<String> {
    if selector.contains("::") {
        return None;
    }
    let selectors: Vec<String> = segment(selector, ',')
        .into_iter()
        .map(|s| s.replace('&', "*"))
        .collect();
    Some(format!("&:not({})", selectors.join(", ")))
}

/// Collects the leaves of a tree in walk order, each with the rules and at-rules above it (itself included).
fn leaves(node: &Node, path: &mut Vec<Node>, out: &mut Vec<Vec<Node>>) {
    match node {
        Node::Rule { nodes, .. } | Node::AtRule { nodes, .. } => {
            path.push(node.shallow());
            if nodes.is_empty() {
                out.push(path.clone());
            } else {
                for n in nodes {
                    leaves(n, path, out);
                }
            }
            path.pop();
        }
        Node::Context { nodes, .. } | Node::AtRoot(nodes) => {
            path.push(node.shallow());
            for n in nodes {
                leaves(n, path, out);
            }
            path.pop();
        }
        _ => {}
    }
}

/// Builds `group-*` and `peer-*`: the rule's selectors moved onto the marker class.
fn marker_variant(
    r: &mut Node,
    variant: &Variant,
    theme: &Theme,
    marker: &str,
    combinator: &str,
) -> Option<()> {
    let Variant::Compound {
        variant: inner,
        modifier,
        ..
    } = variant
    else {
        return None;
    };
    if matches!(&**inner, Variant::Arbitrary { relative: true, .. }) {
        return None;
    }
    let prefix = theme
        .prefix
        .as_ref()
        .map(|p| format!("{p}\\:"))
        .unwrap_or_default();
    let variant_selector = match modifier {
        Some(m) => format!(":where(.{prefix}{marker}\\/{})", m.value),
        None => format!(":where(.{prefix}{marker})"),
    };
    rewrite_rules(r, &|selector| {
        let mut selector = selector.replace('&', &variant_selector);
        if segment(&selector, ',').len() > 1 {
            selector = format!(":is({selector})");
        }
        format!("&:is({selector}{combinator}*)")
    })
}

/// Rewrites every rule's selector, none of them nested in another rule; `None` when one is.
fn rewrite_rules(r: &mut Node, f: &dyn Fn(&str) -> String) -> Option<()> {
    let mut did_apply = false;
    let mut v = vec![std::mem::replace(r, css::comment(""))];
    css::walk(&mut v, &mut |node, path| {
        let Node::Rule { selector, .. } = node else {
            return Walk::Continue;
        };
        if path.iter().any(|p| p.is_rule()) {
            did_apply = false;
            return Walk::Stop;
        }
        *selector = f(selector);
        did_apply = true;
        Walk::Continue
    });
    *r = v.pop().unwrap();
    if did_apply { Some(()) } else { None }
}

fn quote_attribute_value(input: &str) -> String {
    if input.contains('=') {
        let parts = segment(input, '=');
        let attribute = &parts[0];
        let value = parts[1..].join("=").trim().to_string();
        if value.starts_with('\'') || value.starts_with('"') {
            return input.to_string();
        }
        let vb = value.as_bytes();
        if vb.len() > 1 {
            let trailing = vb[vb.len() - 1];
            if vb[vb.len() - 2] == b' ' && matches!(trailing, b'i' | b'I' | b's' | b'S') {
                return format!(
                    "{attribute}=\"{}\" {}",
                    &value[..value.len() - 2],
                    trailing as char
                );
            }
        }
        return format!("{attribute}=\"{value}\"");
    }
    input.to_string()
}

pub fn create_variants(theme: &Theme) -> Variants {
    let mut variants = Variants::default();
    let v = &mut variants;

    static_variant(v, "*", &[":is(& > *)"], Some(NEVER));
    static_variant(v, "**", &[":is(& *)"], Some(NEVER));

    v.compound(
        "not",
        STYLE_RULES | AT_RULES,
        Rc::new(|r, variant, _| {
            let Variant::Compound {
                variant: inner,
                modifier,
                ..
            } = variant
            else {
                return None;
            };
            if matches!(&**inner, Variant::Arbitrary { relative: true, .. }) || modifier.is_some() {
                return None;
            }
            let mut found = Vec::new();
            leaves(r, &mut Vec::new(), &mut found);
            let mut did_apply = false;
            let mut result: Option<Node> = None;
            'leaves: for path in found {
                let at_rules: Vec<&Node> = path.iter().filter(|n| n.is_at_rule()).collect();
                let style_rules: Vec<&Node> = path.iter().filter(|n| n.is_rule()).collect();
                if at_rules.len() > 1 || style_rules.len() > 1 {
                    break;
                }
                let mut rules = Vec::new();
                for n in &style_rules {
                    let Node::Rule { selector, .. } = n else {
                        continue;
                    };
                    match negate_selector(selector) {
                        Some(s) => rules.push(rule(s, Vec::new())),
                        None => {
                            did_apply = false;
                            break 'leaves;
                        }
                    }
                }
                for n in &at_rules {
                    let Node::AtRule { name, params, .. } = n else {
                        continue;
                    };
                    match negate_at_rule(name, params) {
                        Some(a) => rules.push(a),
                        None => {
                            did_apply = false;
                            break 'leaves;
                        }
                    }
                }
                result = Some(rule("&", rules));
                did_apply = true;
            }
            if let Some(res) = result {
                *r = res;
            }
            if let Node::Rule {
                selector, nodes, ..
            } = r
                && selector == "&"
                && nodes.len() == 1
            {
                *r = nodes.pop().unwrap();
            }
            if did_apply { Some(()) } else { None }
        }),
    );

    v.compound(
        "group",
        STYLE_RULES,
        Rc::new(|r, variant, ds| marker_variant(r, variant, &ds.theme, "group", " ")),
    );
    v.compound(
        "peer",
        STYLE_RULES,
        Rc::new(|r, variant, ds| marker_variant(r, variant, &ds.theme, "peer", " ~ ")),
    );

    static_variant(v, "first-letter", &["&::first-letter"], None);
    static_variant(v, "first-line", &["&::first-line"], None);
    static_variant(
        v,
        "marker",
        &[
            "& *::marker",
            "&::marker",
            "& *::-webkit-details-marker",
            "&::-webkit-details-marker",
        ],
        None,
    );
    static_variant(v, "selection", &["& *::selection", "&::selection"], None);
    static_variant(v, "file", &["&::file-selector-button"], None);
    static_variant(v, "placeholder", &["&::placeholder"], None);
    static_variant(v, "backdrop", &["&::backdrop"], None);
    static_variant(v, "details-content", &["&::details-content"], None);

    fn content_properties() -> Node {
        Node::AtRoot(vec![at_rule(
            "@property",
            "--tw-content",
            vec![
                decl("syntax", "\"*\""),
                decl("initial-value", "\"\""),
                decl("inherits", "false"),
            ],
        )])
    }
    for (name, pseudo) in [("before", "&::before"), ("after", "&::after")] {
        v.static_(
            name,
            Rc::new(move |r, _, _| {
                let mut nodes = vec![content_properties(), decl("content", "var(--tw-content)")];
                nodes.extend(take_nodes(r));
                *nodes_of(r) = vec![rule(pseudo, nodes)];
                Some(())
            }),
            Some(NEVER),
            None,
        );
    }

    for (name, sel) in [
        ("first", "&:first-child"),
        ("last", "&:last-child"),
        ("only", "&:only-child"),
        ("odd", "&:nth-child(odd)"),
        ("even", "&:nth-child(even)"),
        ("first-of-type", "&:first-of-type"),
        ("last-of-type", "&:last-of-type"),
        ("only-of-type", "&:only-of-type"),
        ("visited", "&:visited"),
        ("target", "&:target"),
        ("open", "&:is([open], :popover-open, :open)"),
        ("default", "&:default"),
        ("checked", "&:checked"),
        ("indeterminate", "&:indeterminate"),
        ("placeholder-shown", "&:placeholder-shown"),
        ("autofill", "&:autofill"),
        ("optional", "&:optional"),
        ("required", "&:required"),
        ("valid", "&:valid"),
        ("invalid", "&:invalid"),
        ("user-valid", "&:user-valid"),
        ("user-invalid", "&:user-invalid"),
        ("in-range", "&:in-range"),
        ("out-of-range", "&:out-of-range"),
        ("read-only", "&:read-only"),
        ("empty", "&:empty"),
        ("focus-within", "&:focus-within"),
    ] {
        static_variant(v, name, &[sel], None);
    }
    v.static_(
        "hover",
        Rc::new(|r, _, _| {
            let nodes = take_nodes(r);
            *nodes_of(r) = vec![rule(
                "&:hover",
                vec![at_rule("@media", "(hover: hover)", nodes)],
            )];
            Some(())
        }),
        None,
        None,
    );
    for (name, sel) in [
        ("focus", "&:focus"),
        ("focus-visible", "&:focus-visible"),
        ("active", "&:active"),
        ("enabled", "&:enabled"),
        ("disabled", "&:disabled"),
        ("inert", "&:is([inert], [inert] *)"),
    ] {
        static_variant(v, name, &[sel], None);
    }

    v.compound(
        "in",
        STYLE_RULES,
        Rc::new(|r, variant, _| {
            if variant.modifier().is_some() {
                return None;
            }
            rewrite_rules(r, &|s| format!(":where({}) &", s.replace('&', "*")))
        }),
    );
    v.compound(
        "has",
        STYLE_RULES,
        Rc::new(|r, variant, _| {
            if variant.modifier().is_some() {
                return None;
            }
            rewrite_rules(r, &|s| format!("&:has({})", s.replace('&', "*")))
        }),
    );

    v.functional(
        "aria",
        Rc::new(|r, variant, _| {
            let Variant::Functional {
                value: Some(value),
                modifier: None,
                ..
            } = variant
            else {
                return None;
            };
            let selector = if value.arbitrary {
                format!("[aria-{}]", quote_attribute_value(&value.value))
            } else {
                format!("[aria-{}=\"true\"]", value.value)
            };
            if !is_attribute_selector(&selector) {
                return None;
            }
            let nodes = take_nodes(r);
            *nodes_of(r) = vec![rule(format!("&{selector}"), nodes)];
            Some(())
        }),
        None,
    );
    v.functional(
        "data",
        Rc::new(|r, variant, _| {
            let Variant::Functional {
                value: Some(value),
                modifier: None,
                ..
            } = variant
            else {
                return None;
            };
            let selector = format!("[data-{}]", quote_attribute_value(&value.value));
            if !is_attribute_selector(&selector) {
                return None;
            }
            let nodes = take_nodes(r);
            *nodes_of(r) = vec![rule(format!("&{selector}"), nodes)];
            Some(())
        }),
        None,
    );
    for (name, pseudo) in [
        ("nth", "nth-child"),
        ("nth-last", "nth-last-child"),
        ("nth-of-type", "nth-of-type"),
        ("nth-last-of-type", "nth-last-of-type"),
    ] {
        v.functional(
            name,
            Rc::new(move |r, variant, _| {
                let Variant::Functional {
                    value: Some(value),
                    modifier: None,
                    ..
                } = variant
                else {
                    return None;
                };
                if !value.arbitrary && !is_positive_integer(&value.value) {
                    return None;
                }
                let nodes = take_nodes(r);
                *nodes_of(r) = vec![rule(format!("&:{pseudo}({})", value.value), nodes)];
                Some(())
            }),
            None,
        );
    }

    v.functional(
        "supports",
        Rc::new(|r, variant, _| {
            let Variant::Functional {
                value: Some(value),
                modifier: None,
                ..
            } = variant
            else {
                return None;
            };
            let mut value = value.value.clone();
            static FUNC: std::sync::LazyLock<regex::Regex> =
                std::sync::LazyLock::new(|| regex::Regex::new(r"^[\w-]*\s*\(").unwrap());
            static WORDS: std::sync::LazyLock<regex::Regex> =
                std::sync::LazyLock::new(|| regex::Regex::new(r"\b(and|or|not)\b").unwrap());
            let nodes = take_nodes(r);
            if FUNC.is_match(&value) {
                let query = WORDS.replace_all(&value, " $1 ").into_owned();
                *nodes_of(r) = vec![at_rule("@supports", query, nodes)];
                return Some(());
            }
            if !value.contains(':') {
                value = format!("{value}: var(--tw)");
            }
            if !value.starts_with('(') || !value.ends_with(')') {
                value = format!("({value})");
            }
            *nodes_of(r) = vec![at_rule("@supports", value, nodes)];
            Some(())
        }),
        Some(AT_RULES),
    );

    static_variant(
        v,
        "motion-safe",
        &["@media (prefers-reduced-motion: no-preference)"],
        None,
    );
    static_variant(
        v,
        "motion-reduce",
        &["@media (prefers-reduced-motion: reduce)"],
        None,
    );
    static_variant(
        v,
        "contrast-more",
        &["@media (prefers-contrast: more)"],
        None,
    );
    static_variant(
        v,
        "contrast-less",
        &["@media (prefers-contrast: less)"],
        None,
    );

    // Breakpoints: `max-*`, then `sm` … and `min-*`.
    fn resolved_breakpoint(variant: &Variant, theme: &Theme) -> Option<String> {
        match variant {
            Variant::Static { root } => theme.resolve_value(Some(root), &["--breakpoint"]),
            Variant::Functional {
                value, modifier, ..
            } => {
                let value = value.as_ref()?;
                if modifier.is_some() {
                    return None;
                }
                let v = if value.arbitrary {
                    Some(value.value.clone())
                } else {
                    theme.resolve_value(Some(&value.value), &["--breakpoint"])
                };
                let v = v.filter(|v| !v.is_empty())?;
                if v.contains("var(") {
                    return None;
                }
                Some(v)
            }
            _ => None,
        }
    }
    fn resolved_width(variant: &Variant, theme: &Theme) -> Option<String> {
        match variant {
            Variant::Functional { value, .. } => {
                let value = value.as_ref()?;
                let v = if value.arbitrary {
                    Some(value.value.clone())
                } else {
                    theme.resolve_value(Some(&value.value), &["--container"])
                };
                let v = v.filter(|v| !v.is_empty())?;
                if v.contains("var(") {
                    return None;
                }
                Some(v)
            }
            _ => None,
        }
    }
    fn compare_breakpoint_variants(
        a: &Variant,
        z: &Variant,
        asc: bool,
        lookup: fn(&Variant, &Theme) -> Option<String>,
        theme: &Theme,
    ) -> i32 {
        if std::ptr::eq(a, z) {
            return 0;
        }
        let Some(av) = lookup(a, theme) else {
            return if asc { -1 } else { 1 };
        };
        let Some(zv) = lookup(z, theme) else {
            return if asc { 1 } else { -1 };
        };
        compare_breakpoints(&av, &zv, asc)
    }

    v.group(
        |v| {
            v.functional(
                "max",
                Rc::new(|r, variant, ds| {
                    if variant.modifier().is_some() {
                        return None;
                    }
                    let value = resolved_breakpoint(variant, &ds.theme)?;
                    let nodes = take_nodes(r);
                    *nodes_of(r) = vec![at_rule("@media", format!("(width < {value})"), nodes)];
                    Some(())
                }),
                Some(AT_RULES),
            );
        },
        Some(Rc::new(|a, z, theme| {
            compare_breakpoint_variants(a, z, false, resolved_breakpoint, theme)
        })),
    );

    let breakpoints: Vec<(String, String)> = theme
        .namespace("--breakpoint")
        .into_iter()
        .filter_map(|(k, v)| k.map(|k| (k, v)))
        .collect();
    v.group(
        |v| {
            for (key, value) in breakpoints {
                v.static_(
                    &key,
                    Rc::new(move |r, _, _| {
                        let nodes = take_nodes(r);
                        *nodes_of(r) =
                            vec![at_rule("@media", format!("(width >= {value})"), nodes)];
                        Some(())
                    }),
                    Some(AT_RULES),
                    None,
                );
            }
            v.functional(
                "min",
                Rc::new(|r, variant, ds| {
                    if variant.modifier().is_some() {
                        return None;
                    }
                    let value = resolved_breakpoint(variant, &ds.theme)?;
                    let nodes = take_nodes(r);
                    *nodes_of(r) = vec![at_rule("@media", format!("(width >= {value})"), nodes)];
                    Some(())
                }),
                Some(AT_RULES),
            );
        },
        Some(Rc::new(|a, z, theme| {
            compare_breakpoint_variants(a, z, true, resolved_breakpoint, theme)
        })),
    );

    fn container(op: &'static str) -> ApplyFn {
        Rc::new(move |r, variant, ds| {
            let value = resolved_width(variant, &ds.theme)?;
            let params = match variant.modifier() {
                Some(m) => format!("{} (width {op} {value})", m.value),
                None => format!("(width {op} {value})"),
            };
            let nodes = take_nodes(r);
            *nodes_of(r) = vec![at_rule("@container", params, nodes)];
            Some(())
        })
    }
    v.group(
        |v| v.functional("@max", container("<"), Some(AT_RULES)),
        Some(Rc::new(|a, z, theme| {
            compare_breakpoint_variants(a, z, false, resolved_width, theme)
        })),
    );
    v.group(
        |v| {
            v.functional("@", container(">="), Some(AT_RULES));
            v.functional("@min", container(">="), Some(AT_RULES));
        },
        Some(Rc::new(|a, z, theme| {
            compare_breakpoint_variants(a, z, true, resolved_width, theme)
        })),
    );

    for (name, sel) in [
        ("portrait", "@media (orientation: portrait)"),
        ("landscape", "@media (orientation: landscape)"),
        ("ltr", "&:where(:dir(ltr), [dir=\"ltr\"], [dir=\"ltr\"] *)"),
        ("rtl", "&:where(:dir(rtl), [dir=\"rtl\"], [dir=\"rtl\"] *)"),
        ("dark", "@media (prefers-color-scheme: dark)"),
        ("starting", "@starting-style"),
        ("print", "@media print"),
        ("forced-colors", "@media (forced-colors: active)"),
        ("inverted-colors", "@media (inverted-colors: inverted)"),
        ("pointer-none", "@media (pointer: none)"),
        ("pointer-coarse", "@media (pointer: coarse)"),
        ("pointer-fine", "@media (pointer: fine)"),
        ("any-pointer-none", "@media (any-pointer: none)"),
        ("any-pointer-coarse", "@media (any-pointer: coarse)"),
        ("any-pointer-fine", "@media (any-pointer: fine)"),
        ("noscript", "@media (scripting: none)"),
    ] {
        static_variant(v, name, &[sel], None);
    }

    variants
}

/// Replaces `@slot` with the rule's nodes, lifting `@keyframes` and `@property` to the top level.
pub fn substitute_at_slot(ast: &mut Vec<Node>, nodes: &[Node]) {
    css::visit(ast, &mut |node| {
        if node.is_at_rule_named("@slot") {
            return Walk::ReplaceSkip(nodes.to_vec());
        }
        if let Node::AtRule {
            name,
            params,
            nodes,
            ..
        } = node
            && (name == "@keyframes" || name == "@property")
        {
            let inner = at_rule(name.clone(), params.clone(), std::mem::take(nodes));
            *node = Node::AtRoot(vec![inner]);
            return Walk::Skip;
        }
        Walk::Continue
    });
}

/// Writes `@variant hover { … }` out as the variant makes it.
pub fn substitute_at_variant(ast: &mut Vec<Node>, ds: &DesignSystem) -> Result<bool, String> {
    let mut used = false;
    let mut error: Option<String> = None;
    css::visit(ast, &mut |node| {
        let Node::AtRule {
            name,
            params,
            nodes: body,
            ..
        } = node
        else {
            return Walk::Continue;
        };
        if name != "@variant" {
            return Walk::Continue;
        }
        let mut out = Vec::new();
        let compound = segment(params, ',');
        let body = std::mem::take(body);
        for (idx, c) in compound.iter().enumerate() {
            // The last uses the nodes themselves, the others copies.
            let mut copy = body.clone();
            if idx + 1 < compound.len() {
                css::fresh_ids(&mut copy);
            }
            let mut node = rule("&", copy);
            let stacked = segment(c, ':');
            for v in stacked.iter().rev() {
                let v = v.trim();
                if v.is_empty() {
                    error = Some("Cannot use `@variant` with empty variant".into());
                    return Walk::Stop;
                }
                let Some(parsed) = ds.parse_variant(v) else {
                    error = Some(format!("Cannot use `@variant` with unknown variant: {v}"));
                    return Walk::Stop;
                };
                if apply_variant(&mut node, &parsed, ds, 0).is_none() {
                    error = Some(format!("Cannot use `@variant` with variant: {v}"));
                    return Walk::Stop;
                }
            }
            match node {
                Node::Rule {
                    selector, nodes, ..
                } if selector == "&" => out.extend(nodes),
                other => out.push(other),
            }
        }
        used = true;
        Walk::Replace(out)
    });
    match error {
        Some(e) => Err(e),
        None => Ok(used),
    }
}
