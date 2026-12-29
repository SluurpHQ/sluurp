//! Tailwind's plugin API (`compat/plugin-api.ts`): what a JavaScript plugin gets, `addUtilities`, `matchUtilities`,
//! `addVariant`, `matchVariant`, `addBase`, `theme` and `config`, over the design system.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::LazyLock;

use indexmap::IndexMap;
use regex::Regex;

use super::candidate::{Candidate, UValue, Variant};
use super::compat::{ResolvedConfig, theme_fn, to_key_path};
use super::design::DesignSystem;
use super::js::{J, JObj, arg, native};
use super::selector::{self, S};
use super::utilities::{Out, with_alpha};
use super::utils::{escape, infer_data_type, js_number, segment};
use super::variants::{self, compounds_for_selectors, nodes_of, take_nodes};
use crate::css::{self, Loc, Node, Walk, at_rule, decl, rule_or_at};

static IS_VALID_UTILITY_NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-z@][a-zA-Z0-9/%._-]*$").unwrap());

const AT_APPLY: u32 = 1;
const THEME_FUNCTION: u32 = 8;

/// CSS-in-JS as nodes: camelCase properties in kebab-case, nested objects as rules.
pub fn object_to_ast(rules: &J) -> Vec<Node> {
    let list: Vec<J> = match rules {
        J::Arr(a) => a.clone(),
        other => vec![other.clone()],
    };
    let mut ast = Vec::new();
    for r in &list {
        for (name, value) in r.entries() {
            match &value {
                J::Undefined | J::Null | J::Bool(false) => continue,
                J::Arr(items) => {
                    for item in items {
                        match item {
                            J::Str(s) => ast.push(decl(name.clone(), s.clone())),
                            other => ast.push(rule_or_at(&name, object_to_ast(other))),
                        }
                    }
                }
                J::Obj(_) => ast.push(rule_or_at(&name, object_to_ast(&value))),
                _ => {
                    let mut name = name.clone();
                    if !name.starts_with("--") {
                        if value.as_str() == Some("@slot") {
                            ast.push(rule_or_at(&name, vec![at_rule("@slot", "", Vec::new())]));
                            continue;
                        }
                        let mut kebab = String::new();
                        for c in name.chars() {
                            if c.is_ascii_uppercase() {
                                kebab.push('-');
                            }
                            kebab.push(c);
                        }
                        name = kebab.to_lowercase();
                    }
                    ast.push(decl(name, value.to_js_string()));
                }
            }
        }
    }
    ast
}

fn parse_variant_value(resolved: &J, nodes: &[Node]) -> Vec<Node> {
    let list: Vec<String> = match resolved {
        J::Arr(a) => a.iter().map(|v| v.to_js_string()).collect(),
        other => vec![other.to_js_string()],
    };
    let mut out = Vec::new();
    for r in list {
        if r.trim().ends_with('}') {
            let updated = r.replacen('}', "{@slot}}", 1);
            let mut ast = css::parse(&updated).unwrap_or_default();
            variants::substitute_at_slot(&mut ast, nodes);
            out.extend(ast);
        } else {
            out.push(rule_or_at(&r, nodes.to_vec()));
        }
    }
    out
}

/// Paths to the selector nodes `pick` wants, walking as `walk()` does; `skip` leaves a function out.
fn find_selectors(
    nodes: &[S],
    path: &mut Vec<usize>,
    out: &mut Vec<Vec<usize>>,
    pick: &dyn Fn(&str) -> bool,
    skip: &dyn Fn(&str) -> bool,
) {
    for (i, node) in nodes.iter().enumerate() {
        path.push(i);
        match node {
            S::Selector(v) if pick(v) => out.push(path.clone()),
            S::Func(name, _) if skip(name) => {}
            S::List(c) | S::Complex(c) | S::Compound(c) | S::Func(_, c) => {
                find_selectors(c, path, out, pick, skip)
            }
            _ => {}
        }
        path.pop();
    }
}

fn selector_at<'a>(nodes: &'a mut [S], path: &[usize]) -> &'a mut S {
    let node = &mut nodes[path[0]];
    if path.len() == 1 {
        return node;
    }
    match node {
        S::List(c) | S::Complex(c) | S::Compound(c) | S::Func(_, c) => selector_at(c, &path[1..]),
        _ => unreachable!(),
    }
}

fn map_selectors(selector: &str, f: &dyn Fn(&str) -> Option<String>) -> String {
    let mut ast = selector::parse(selector);
    let mut paths = Vec::new();
    find_selectors(
        &ast,
        &mut Vec::new(),
        &mut paths,
        &|v| f(v).is_some(),
        &|_| false,
    );
    for p in paths {
        if let S::Selector(v) = selector_at(&mut ast, &p) {
            *v = f(v).unwrap();
        }
    }
    selector::to_css(&ast)
}

fn replace_nested_class_name_references(ast: &mut Vec<Node>, utility: &str, raw: &str) {
    let from = format!(".{utility}");
    let to = format!(".{}", escape(raw));
    css::visit(ast, &mut |node| {
        if let Node::Rule { selector, .. } = node {
            *selector = map_selectors(selector, &|v| (v == from).then(|| to.clone()));
        }
        Walk::Continue
    });
}

/// Returns whether `a < b` in JavaScript, for the values `matchVariant` sorts.
fn js_less(a: &J, b: &J) -> bool {
    match (a, b) {
        (J::Str(x), J::Str(y)) => x.encode_utf16().lt(y.encode_utf16()),
        _ => a.to_number() < b.to_number(),
    }
}

struct Api {
    ds: *mut DesignSystem,
    ast: *mut Vec<Node>,
    config: Rc<ResolvedConfig>,
    features: Rc<Cell<u32>>,
    reference: bool,
    src: Option<Loc>,
}

impl Api {
    // SAFETY: the design system is boxed and outlives every plugin and utility made from it; the API is only used
    // while compiling, on one thread, and no two borrows from it are held at once.
    #[allow(clippy::mut_from_ref)]
    fn ds(&self) -> &mut DesignSystem {
        unsafe { &mut *self.ds }
    }

    fn add_base(&self, css: &J) -> Result<J, String> {
        if self.reference {
            return Ok(J::Undefined);
        }
        let mut nodes = object_to_ast(css);
        if super::functions::substitute_functions(&mut nodes, self.ds())? {
            self.features.set(self.features.get() | THEME_FUNCTION);
        }
        let mut layer = vec![at_rule("@layer", "base", nodes)];
        css::set_src(&mut layer, &self.src);
        // SAFETY: the stylesheet is only extended while the plugins run.
        unsafe { (*self.ast).extend(layer) };
        Ok(J::Undefined)
    }

    fn add_variant(&self, name: &str, variant: &J) -> Result<J, String> {
        if !variants::is_valid_variant_name(name) {
            return Err(format!(
                "`addVariant('{name}')` defines an invalid variant name. Variants should only contain alphanumeric, dashes, or underscore characters and start with a lowercase letter or number."
            ));
        }
        fn key_includes(o: &J, search: &str) -> bool {
            o.entries()
                .iter()
                .any(|(k, v)| k.contains(search) || (v.is_object_like() && key_includes(v, search)))
        }
        match variant {
            J::Str(s) if s.contains(":merge(") => return Ok(J::Undefined),
            J::Arr(a) if a.iter().any(|v| v.to_js_string().contains(":merge(")) => {
                return Ok(J::Undefined);
            }
            J::Obj(_) if key_includes(variant, ":merge(") => return Ok(J::Undefined),
            _ => {}
        }
        match variant {
            J::Str(_) | J::Arr(_) => {
                let selectors: Vec<String> = match variant {
                    J::Arr(a) => a.iter().map(|v| v.to_js_string()).collect(),
                    other => vec![other.to_js_string()],
                };
                let v = variant.clone();
                self.ds().variants.static_(
                    name,
                    Rc::new(move |r, _, _| {
                        let nodes = take_nodes(r);
                        *nodes_of(r) = parse_variant_value(&v, &nodes);
                        Some(())
                    }),
                    Some(compounds_for_selectors(&selectors)),
                    None,
                );
            }
            J::Obj(_) => self.ds().variants.from_ast(name, object_to_ast(variant)),
            _ => {}
        }
        Ok(J::Undefined)
    }

    fn match_variant(&self, name: &str, f: J, options: J) -> Result<J, String> {
        let sample = f.call(&[J::str("a"), J::Obj(JObj::new().with("modifier", J::Null))]);
        match &sample {
            Ok(J::Str(s)) if s.contains(":merge(") => return Ok(J::Undefined),
            Ok(J::Arr(a)) if a.iter().any(|r| r.to_js_string().contains(":merge(")) => {
                return Ok(J::Undefined);
            }
            _ => {}
        }
        let values = options.get("values");
        let default_keys: Vec<String> = if values.is_nullish() {
            Vec::new()
        } else {
            values.keys()
        };
        let resolve = {
            let f = f.clone();
            move |value: J,
                  modifier: Option<&super::candidate::Modifier>,
                  nodes: &[Node]|
                  -> Option<Vec<Node>> {
                let modifier = modifier.map(|m| J::str(&m.value)).unwrap_or(J::Null);
                let resolved = f
                    .call(&[value, J::Obj(JObj::new().with("modifier", modifier))])
                    .ok()?;
                Some(parse_variant_value(&resolved, nodes))
            }
        };
        let apply_values = values.clone();
        let apply: variants::ApplyFn = Rc::new(move |r, variant, _| {
            let Variant::Functional {
                value, modifier, ..
            } = variant
            else {
                return None;
            };
            let nodes = nodes_of(r).clone();
            let out = match value {
                None => {
                    if !apply_values.is_nullish() && apply_values.has_key("DEFAULT") {
                        resolve(apply_values.get("DEFAULT"), modifier.as_ref(), &nodes)?
                    } else {
                        return None;
                    }
                }
                Some(v) if v.arbitrary => resolve(J::str(&v.value), modifier.as_ref(), &nodes)?,
                Some(v) if !apply_values.is_nullish() => {
                    if !apply_values.has_own(&v.value) {
                        return None;
                    }
                    let default = apply_values.get(&v.value);
                    if !matches!(default, J::Str(_)) {
                        return None;
                    }
                    resolve(default, modifier.as_ref(), &nodes)?
                }
                _ => return None,
            };
            *nodes_of(r) = out;
            Some(())
        });
        let sort = options.get("sort");
        let compare: variants::CompareFn = Rc::new(move |a, z, _| {
            let (
                Variant::Functional {
                    value: av,
                    modifier: am,
                    ..
                },
                Variant::Functional {
                    value: zv,
                    modifier: zm,
                    ..
                },
            ) = (a, z)
            else {
                return 0;
            };
            let a_key = av
                .as_ref()
                .map(|v| v.value.clone())
                .unwrap_or_else(|| "DEFAULT".into());
            let z_key = zv
                .as_ref()
                .map(|v| v.value.clone())
                .unwrap_or_else(|| "DEFAULT".into());
            let lookup = |k: &str| {
                let v = if !values.is_nullish() && values.has_own(k) {
                    values.get(k)
                } else {
                    J::Undefined
                };
                if v.is_nullish() { J::str(k) } else { v }
            };
            let (a_value, z_value) = (lookup(&a_key), lookup(&z_key));
            if sort.is_fn() {
                let m = |m: &Option<super::candidate::Modifier>| {
                    m.as_ref().map(|m| J::str(&m.value)).unwrap_or(J::Null)
                };
                let r = sort.call(&[
                    J::Obj(JObj::new().with("value", a_value).with("modifier", m(am))),
                    J::Obj(JObj::new().with("value", z_value).with("modifier", m(zm))),
                ]);
                let n = r.map(|v| v.to_number()).unwrap_or(0.0);
                return if n < 0.0 {
                    -1
                } else if n > 0.0 {
                    1
                } else {
                    0
                };
            }
            let order = |k: &str| {
                default_keys
                    .iter()
                    .position(|d| d == k)
                    .unwrap_or(default_keys.len()) as i32
            };
            let (ao, zo) = (order(&a_key), order(&z_key));
            if ao != zo {
                return ao - zo;
            }
            if js_less(&a_value, &z_value) { -1 } else { 1 }
        });
        let name = name.to_string();
        self.ds()
            .variants
            .group(move |v| v.functional(&name, apply, None), Some(compare));
        Ok(J::Undefined)
    }

    fn add_utilities(&self, utilities: &J) -> Result<J, String> {
        let list: Vec<J> = match utilities {
            J::Arr(a) => a.clone(),
            other => vec![other.clone()],
        };
        let mut utils: IndexMap<String, Vec<Node>> = IndexMap::new();
        for u in &list {
            for (name, css_value) in u.entries() {
                for selector in segment(&name, ',') {
                    let name = selector.trim().to_string();
                    if name.starts_with("@keyframes ") {
                        if !self.reference {
                            let mut keyframes = vec![rule_or_at(&name, object_to_ast(&css_value))];
                            css::set_src(&mut keyframes, &self.src);
                            // SAFETY: as in `add_base`.
                            unsafe { (*self.ast).extend(keyframes) };
                        }
                        continue;
                    }
                    let mut ast = selector::parse(&name);
                    let mut paths = Vec::new();
                    find_selectors(
                        &ast,
                        &mut Vec::new(),
                        &mut paths,
                        &|v| v.starts_with('.') && IS_VALID_UTILITY_NAME.is_match(&v[1..]),
                        &|f| f == ":not" || f == ":nth-child" || f == ":nth-last-child",
                    );
                    for p in &paths {
                        let node = selector_at(&mut ast, p);
                        let S::Selector(value) = node.clone() else {
                            unreachable!()
                        };
                        *node = S::Selector("&".into());
                        let selector = selector::to_css(&ast);
                        *selector_at(&mut ast, p) = S::Selector(value.clone());
                        let contents = if selector == "&" {
                            object_to_ast(&css_value)
                        } else {
                            vec![rule_or_at(&selector, object_to_ast(&css_value))]
                        };
                        utils
                            .entry(value[1..].to_string())
                            .or_default()
                            .extend(contents);
                    }
                    if paths.is_empty() {
                        return Err(format!(
                            "`addUtilities({{ '{name}' : … }})` defines an invalid utility selector. Utilities must be a single class name and start with a lowercase letter, eg. `.scrollbar-none`."
                        ));
                    }
                }
            }
        }
        for (class_name, mut ast) in utils {
            if let Some(prefix) = self.ds().theme.prefix.clone() {
                css::visit(&mut ast, &mut |node| {
                    if let Node::Rule { selector, .. } = node {
                        *selector = map_selectors(selector, &|v| {
                            v.starts_with('.')
                                .then(|| format!(".{prefix}\\:{}", &v[1..]))
                        });
                    }
                    Walk::Continue
                });
            }
            let features = self.features.clone();
            let name = class_name.clone();
            self.ds().utilities.static_(
                &class_name,
                Rc::new(move |candidate: &Candidate, ds: &DesignSystem| {
                    let mut cloned = ast.clone();
                    css::fresh_ids(&mut cloned);
                    replace_nested_class_name_references(&mut cloned, &name, &candidate.raw);
                    if super::apply::substitute_at_apply(&mut cloned, ds, &mut |_| {})
                        .unwrap_or(false)
                    {
                        features.set(features.get() | AT_APPLY);
                    }
                    Out::Nodes(cloned)
                }),
            );
        }
        Ok(J::Undefined)
    }

    fn match_utilities(&self, utilities: &J, options: &J) -> Result<J, String> {
        let types: Vec<String> = match options.get("type") {
            J::Arr(a) => a.iter().map(|v| v.to_js_string()).collect(),
            t if t.truthy() => vec![t.to_js_string()],
            _ => vec!["any".into()],
        };
        for (name, f) in utilities.entries() {
            if !IS_VALID_UTILITY_NAME.is_match(&name) {
                return Err(format!(
                    "`matchUtilities({{ '{name}' : … }})` defines an invalid utility name. Utilities should be alphanumeric and start with a lowercase letter, eg. `scrollbar`."
                ));
            }
            let make = |negative: bool| -> super::utilities::CompileFn {
                let (types, options, f, name, features) = (
                    types.clone(),
                    options.clone(),
                    f.clone(),
                    name.clone(),
                    self.features.clone(),
                );
                Rc::new(move |candidate: &Candidate, ds: &DesignSystem| {
                    if let Some(UValue::Arbitrary { data_type, value }) = &candidate.value
                        && !types.is_empty()
                        && !types.iter().any(|t| t == "any")
                    {
                        if let Some(dt) = data_type
                            && !types.contains(dt)
                        {
                            return Out::Undefined;
                        }
                        let refs: Vec<&str> = types.iter().map(|s| s.as_str()).collect();
                        if data_type.is_none() && infer_data_type(value, &refs).is_none() {
                            return Out::Undefined;
                        }
                    }
                    let is_color = types.iter().any(|t| t == "color");
                    let mut ignore_modifier = false;
                    let mut values = options.get("values");
                    if values.is_nullish() {
                        values = J::Obj(JObj::new());
                    }
                    if is_color {
                        let mut merged = JObj::new()
                            .with("inherit", J::str("inherit"))
                            .with("transparent", J::str("transparent"))
                            .with("current", J::str("currentcolor"));
                        for (k, v) in values.entries() {
                            merged.set(&k, v);
                        }
                        values = J::Obj(merged);
                    }
                    let value: J = match &candidate.value {
                        None => {
                            let d = values.get("DEFAULT");
                            if d.is_undefined() { J::Null } else { d }
                        }
                        Some(UValue::Arbitrary { value, .. }) => J::str(value),
                        Some(UValue::Named {
                            fraction: Some(fr), ..
                        }) if values.has_own(fr) => {
                            ignore_modifier = true;
                            values.get(fr)
                        }
                        Some(UValue::Named { value, .. }) if values.has_own(value) => {
                            values.get(value)
                        }
                        Some(UValue::Named { value, fraction })
                            if values.get("__BARE_VALUE__").truthy() =>
                        {
                            let arg = JObj::new()
                                .with("kind", J::str("named"))
                                .with("value", J::str(value))
                                .with("fraction", fraction.clone().map(J::Str).unwrap_or(J::Null));
                            let v = values
                                .get("__BARE_VALUE__")
                                .call(&[J::Obj(arg)])
                                .unwrap_or(J::Undefined);
                            let v = if v.is_undefined() { J::Null } else { v };
                            ignore_modifier =
                                fraction.is_some() && v.as_str().is_some_and(|s| s.contains('/'));
                            v
                        }
                        _ => J::Null,
                    };
                    if matches!(value, J::Null) {
                        return Out::Undefined;
                    }
                    let modifiers = options.get("modifiers");
                    let modifier: Option<String> = match &candidate.modifier {
                        None => None,
                        Some(m) if modifiers.as_str() == Some("any") || m.arbitrary => {
                            Some(m.value.clone())
                        }
                        Some(m) if !modifiers.is_nullish() && modifiers.has_own(&m.value) => {
                            Some(modifiers.get(&m.value).to_js_string())
                        }
                        Some(m) if is_color && !js_number(&m.value).is_nan() => {
                            Some(format!("{}%", m.value))
                        }
                        _ => None,
                    };
                    if candidate.modifier.is_some() && modifier.is_none() && !ignore_modifier {
                        return if matches!(candidate.value, Some(UValue::Arbitrary { .. })) {
                            Out::Null
                        } else {
                            Out::Undefined
                        };
                    }
                    let mut value = value;
                    if let (true, Some(m)) = (is_color, &modifier) {
                        value = J::Str(with_alpha(&value.to_js_string(), m));
                    }
                    if negative {
                        value = J::Str(format!("calc({} * -1)", value.to_js_string()));
                    }
                    let extra =
                        JObj::new().with("modifier", modifier.map(J::Str).unwrap_or(J::Null));
                    let Ok(result) = f.call(&[value, J::Obj(extra)]) else {
                        return Out::Undefined;
                    };
                    let mut ast = object_to_ast(&result);
                    replace_nested_class_name_references(&mut ast, &name, &candidate.raw);
                    if super::apply::substitute_at_apply(&mut ast, ds, &mut |_| {}).unwrap_or(false)
                    {
                        features.set(features.get() | AT_APPLY);
                    }
                    Out::Nodes(ast)
                })
            };
            if options.get("supportsNegativeValues").truthy() {
                let c = make(true);
                self.ds()
                    .utilities
                    .functional(&format!("-{name}"), c, types.clone());
            }
            let c = make(false);
            self.ds().utilities.functional(&name, c, types.clone());
        }
        Ok(J::Undefined)
    }
}

/// Builds the API object a plugin's handler gets.
pub fn build(
    ds: *mut DesignSystem,
    ast: *mut Vec<Node>,
    config: Rc<ResolvedConfig>,
    features: Rc<Cell<u32>>,
    reference: bool,
    src: Option<Loc>,
) -> J {
    let api = Rc::new(Api {
        ds,
        ast,
        config,
        features,
        reference,
        src,
    });
    let mut o = JObj::new();
    let a = api.clone();
    o.set("addBase", native(move |_, args| a.add_base(&arg(args, 0))));
    let a = api.clone();
    o.set(
        "addVariant",
        native(move |_, args| a.add_variant(&arg(args, 0).to_js_string(), &arg(args, 1))),
    );
    let a = api.clone();
    o.set(
        "matchVariant",
        native(move |_, args| {
            a.match_variant(&arg(args, 0).to_js_string(), arg(args, 1), arg(args, 2))
        }),
    );
    for key in ["addUtilities", "addComponents"] {
        let a = api.clone();
        o.set(key, native(move |_, args| a.add_utilities(&arg(args, 0))));
    }
    for key in ["matchUtilities", "matchComponents"] {
        let a = api.clone();
        o.set(
            key,
            native(move |_, args| a.match_utilities(&arg(args, 0), &arg(args, 1))),
        );
    }
    let a = api.clone();
    o.set(
        "theme",
        native(move |_, args| {
            let theme = J::Obj(a.config.theme.borrow().clone());
            Ok(theme_fn(
                a.ds(),
                &theme,
                &|v| v,
                &arg(args, 0).to_js_string(),
                arg(args, 1),
            ))
        }),
    );
    o.set("prefix", native(|_, args| Ok(arg(args, 0))));
    let a = api.clone();
    let whole = std::cell::RefCell::new(None::<J>);
    o.set(
        "config",
        native(move |_, args| {
            let obj = whole
                .borrow_mut()
                .get_or_insert_with(|| a.config.to_j())
                .clone();
            let path = arg(args, 0);
            let default = arg(args, 1);
            if !path.truthy() {
                return Ok(obj);
            }
            let mut cur = obj;
            for key in to_key_path(&path.to_js_string()) {
                let next = cur.get(&key);
                if next.is_undefined() {
                    return Ok(default);
                }
                cur = next;
            }
            Ok(if cur.is_nullish() { default } else { cur })
        }),
    );
    J::Obj(o)
}
