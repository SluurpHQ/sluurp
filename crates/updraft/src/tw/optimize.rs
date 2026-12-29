//! Tailwind's `optimizeAst` and `handleNesting` (`ast.ts`): the tree as it is printed, theme variables only if
//! used, `color-mix()` and `@property` fallbacks, nesting flattened where a rule declares nothing itself.

use std::collections::{HashMap, HashSet};

use super::design::DesignSystem;
use super::selector::{self, S};
use super::theme;
use super::utils::{extract_used_variables, segment};
use super::value::{self, V};
use crate::css::{Loc, Node, at_rule, decl, rule};

pub const POLYFILL_AT_PROPERTY: u8 = 1;
pub const POLYFILL_COLOR_MIX: u8 = 2;
pub const POLYFILL_ALL: u8 = 3;

const THEME_MARK: char = '\u{1}';
const MIX_MARK: char = '\u{2}';

#[derive(Clone, Default)]
struct Flags {
    theme: bool,
    reference: bool,
    keyframes: bool,
    supports_color_mix: bool,
}

struct State<'a> {
    ds: &'a DesignSystem,
    polyfills: u8,
    at_roots: Vec<Node>,
    seen_at_properties: HashSet<String>,
    /// Theme variable declarations, by mark: their property and the id of the node list they are in.
    theme_vars: Vec<(String, usize)>,
    /// Theme `@keyframes` lifted to the top level: their index among `at_roots`.
    keyframes: Vec<usize>,
    used_keyframes: HashSet<String>,
    fallbacks_root: Vec<Node>,
    fallbacks_universal: Vec<Node>,
    dependencies: HashMap<String, Vec<String>>,
    next_mark: usize,
    next_list: usize,
}

fn mark(property: &str, m: char, id: usize) -> String {
    format!("{m}{id}{m}{property}")
}

/// Returns a declaration's property without its mark, and the mark's id.
fn unmark(property: &str, m: char) -> Option<(usize, &str)> {
    let rest = property.strip_prefix(m)?;
    let end = rest.find(m)?;
    Some((rest[..end].parse().ok()?, &rest[end + m.len_utf8()..]))
}

fn transform(
    node: Node,
    parent: &mut Vec<Node>,
    list: usize,
    flags: &Flags,
    depth: usize,
    st: &mut State,
) {
    match node {
        Node::Decl {
            property,
            value,
            important,
            src,
            id,
        } => {
            let Some(value) = value else { return };
            if property == "--tw-sort" {
                return;
            }
            let mut property = property;
            let is_var = property.starts_with("--");
            if flags.theme && is_var && value == "initial" {
                return;
            }
            if value.contains("var(") {
                if flags.theme && is_var {
                    for v in extract_used_variables(&value) {
                        st.dependencies.entry(v).or_default().push(property.clone());
                    }
                } else {
                    st.ds.track_used_variables(&value);
                }
            }
            if property == "animation" {
                for name in keyframe_names(&value) {
                    st.used_keyframes.insert(name);
                }
            }
            if flags.theme && is_var && !flags.keyframes {
                let id = st.theme_vars.len();
                st.theme_vars.push((property.clone(), list));
                property = mark(&property, THEME_MARK, id);
            }
            if st.polyfills & POLYFILL_COLOR_MIX != 0
                && !flags.supports_color_mix
                && !flags.keyframes
                && value.contains("color-mix(")
            {
                st.next_mark += 1;
                property = mark(&property, MIX_MARK, st.next_mark);
            }
            parent.push(Node::Decl {
                property,
                value: Some(value),
                important,
                src,
                id,
            });
        }
        Node::Rule {
            selector,
            nodes,
            src,
        } => {
            st.next_list += 1;
            let id = st.next_list;
            let mut out = Vec::new();
            for child in nodes {
                transform(child, &mut out, id, flags, depth + 1, st);
            }
            if !out.is_empty() {
                parent.push(Node::Rule {
                    selector,
                    nodes: out,
                    src,
                });
            }
        }
        Node::AtRule {
            name,
            params,
            nodes,
            src,
        } if name == "@property" && depth == 0 => {
            if st.seen_at_properties.contains(&params) {
                return;
            }
            if st.polyfills & POLYFILL_AT_PROPERTY != 0 {
                let mut initial: Option<String> = None;
                let mut inherits = false;
                for n in &nodes {
                    if let Node::Decl {
                        property, value, ..
                    } = n
                    {
                        if property == "initial-value" {
                            initial = value.clone();
                        } else if property == "inherits" {
                            inherits = value.as_deref() == Some("true");
                        }
                    }
                }
                let fallback = decl(params.clone(), initial.unwrap_or_else(|| "initial".into()))
                    .with_src(src.clone());
                if inherits {
                    st.fallbacks_root.push(fallback);
                } else {
                    st.fallbacks_universal.push(fallback);
                }
            }
            st.seen_at_properties.insert(params.clone());
            st.next_list += 1;
            let id = st.next_list;
            let mut out = Vec::new();
            for child in nodes {
                transform(child, &mut out, id, flags, depth + 1, st);
            }
            parent.push(Node::AtRule {
                name,
                params,
                nodes: out,
                src,
            });
        }
        Node::AtRule {
            name,
            params,
            nodes,
            src,
        } => {
            let mut flags = flags.clone();
            if name == "@keyframes" {
                flags.keyframes = true;
            } else if name == "@supports" && params.contains("color-mix(") {
                flags.supports_color_mix = true;
            }
            st.next_list += 1;
            let id = st.next_list;
            let mut out = Vec::new();
            for child in nodes {
                transform(child, &mut out, id, &flags, depth + 1, st);
            }
            if !out.is_empty()
                || matches!(
                    name.as_str(),
                    "@layer" | "@charset" | "@custom-media" | "@namespace" | "@import" | "@apply"
                )
            {
                parent.push(Node::AtRule {
                    name,
                    params,
                    nodes: out,
                    src,
                });
            }
        }
        Node::AtRoot(nodes) => {
            for child in nodes {
                let theme_keyframes = flags.theme && child.is_at_rule_named("@keyframes");
                let mut out = Vec::new();
                transform(child, &mut out, 0, flags, 0, st);
                for n in out {
                    if theme_keyframes && n.is_at_rule_named("@keyframes") {
                        st.keyframes.push(st.at_roots.len());
                    }
                    st.at_roots.push(n);
                }
            }
        }
        Node::Context { context, nodes } => {
            if context.is_reference() {
                return;
            }
            let mut flags = flags.clone();
            if let Some(t) = context.theme {
                flags.theme = t;
            }
            if let Some(r) = context.reference {
                flags.reference = r;
            }
            for child in nodes {
                transform(child, parent, list, &flags, depth, st);
            }
        }
        c @ Node::Comment { .. } => parent.push(c),
    }
}

fn keyframe_names(value: &str) -> Vec<String> {
    value
        .split(|c: char| c.is_whitespace() || c == ',')
        .map(|s| s.to_string())
        .collect()
}

fn is_variable_used(
    variable: &str,
    ds: &DesignSystem,
    deps: &HashMap<String, Vec<String>>,
    seen: &mut HashSet<String>,
) -> bool {
    if !seen.insert(variable.to_string()) {
        return true;
    }
    let options = ds.theme.get_options(variable);
    if options & (theme::STATIC | theme::USED) != 0 {
        return true;
    }
    for d in deps.get(variable).map(|v| v.as_slice()).unwrap_or(&[]) {
        if is_variable_used(d, ds, deps, seen) {
            return true;
        }
    }
    false
}

/// Returns the path (indexes) to the declaration with a theme mark, and its position in its list.
fn marked_id(property: &str, m: char) -> Option<usize> {
    let inner = unmark(property, MIX_MARK)
        .map(|(_, r)| r)
        .unwrap_or(property);
    if m == MIX_MARK {
        return unmark(property, MIX_MARK).map(|(i, _)| i);
    }
    unmark(inner, m).map(|(i, _)| i)
}

fn find_marked(nodes: &[Node], m: char, id: usize, path: &mut Vec<usize>) -> bool {
    for (i, n) in nodes.iter().enumerate() {
        path.push(i);
        match n {
            Node::Decl { property, .. } if marked_id(property, m) == Some(id) => return true,
            Node::Rule { nodes, .. } | Node::AtRule { nodes, .. }
                if find_marked(nodes, m, id, path) =>
            {
                return true;
            }
            _ => {}
        }
        path.pop();
    }
    false
}

fn list_at<'a>(ast: &'a mut Vec<Node>, path: &[usize]) -> &'a mut Vec<Node> {
    let mut list = ast;
    for &i in path {
        list = list[i].children_mut().unwrap();
    }
    list
}

fn strip_marks(nodes: &mut [Node]) {
    for n in nodes {
        match n {
            Node::Decl { property, .. } => {
                for m in [THEME_MARK, MIX_MARK] {
                    if let Some((_, rest)) = unmark(property, m) {
                        *property = rest.to_string();
                    }
                }
                for m in [THEME_MARK, MIX_MARK] {
                    if let Some((_, rest)) = unmark(property, m) {
                        *property = rest.to_string();
                    }
                }
            }
            Node::Rule { nodes, .. } | Node::AtRule { nodes, .. } => strip_marks(nodes),
            _ => {}
        }
    }
}

pub fn optimize_ast(ast: Vec<Node>, ds: &DesignSystem, polyfills: u8) -> Vec<Node> {
    let mut st = State {
        ds,
        polyfills,
        at_roots: Vec::new(),
        seen_at_properties: HashSet::new(),
        theme_vars: Vec::new(),
        keyframes: Vec::new(),
        used_keyframes: HashSet::new(),
        fallbacks_root: Vec::new(),
        fallbacks_universal: Vec::new(),
        dependencies: HashMap::new(),
        next_mark: 0,
        next_list: 0,
    };
    let mut new_ast = Vec::new();
    for node in ast {
        transform(node, &mut new_ast, 0, &Flags::default(), 0, &mut st);
    }

    // Unused theme variables out, and the rule they leave empty with the at-rules around it.
    let mut lists: Vec<usize> = Vec::new();
    for (_, l) in &st.theme_vars {
        if !lists.contains(l) {
            lists.push(*l);
        }
    }
    'next: for list in lists {
        let ids: Vec<usize> = st
            .theme_vars
            .iter()
            .enumerate()
            .filter(|(_, (_, l))| *l == list)
            .map(|(i, _)| i)
            .collect();
        for id in ids {
            let property = st.theme_vars[id].0.clone();
            if is_variable_used(&property, ds, &st.dependencies, &mut HashSet::new()) {
                if property.starts_with(&ds.theme.prefix_key("--animate-")) {
                    let mut path = Vec::new();
                    if find_marked(&new_ast, THEME_MARK, id, &mut path) {
                        let (last, parents) = path.split_last().unwrap();
                        if let Node::Decl { value: Some(v), .. } =
                            &list_at(&mut new_ast, parents)[*last]
                        {
                            for name in keyframe_names(v) {
                                st.used_keyframes.insert(name);
                            }
                        }
                    }
                }
                continue;
            }
            let mut path = Vec::new();
            if !find_marked(&new_ast, THEME_MARK, id, &mut path) {
                continue;
            }
            let (last, parents) = path.split_last().unwrap();
            let parent = list_at(&mut new_ast, parents);
            parent.remove(*last);
            if parent.is_empty() {
                // The rule holding the list, then each at-rule (or the root) holding what was removed.
                if parents.is_empty() {
                    continue 'next;
                }
                let mut chain = parents.to_vec();
                while let Some(idx) = chain.pop() {
                    let holder_is_root = chain.is_empty();
                    if !holder_is_root {
                        let holder_path = chain.clone();
                        let holder = {
                            let (l, p) = holder_path.split_last().unwrap();
                            &list_at(&mut new_ast, p)[*l]
                        };
                        if !holder.is_at_rule() {
                            break;
                        }
                    }
                    list_at(&mut new_ast, &chain).remove(idx);
                }
                continue 'next;
            }
        }
    }

    // Unused theme keyframes out.
    let mut drop: Vec<usize> = st.keyframes.iter().copied().filter(|&i| !matches!(&st.at_roots[i], Node::AtRule { params, .. } if st.used_keyframes.contains(params))).collect();
    drop.sort();
    for i in drop.into_iter().rev() {
        st.at_roots.remove(i);
    }
    new_ast.append(&mut st.at_roots);

    if polyfills & POLYFILL_COLOR_MIX != 0 {
        color_mix_fallbacks(&mut new_ast, ds);
    }
    strip_marks(&mut new_ast);

    if polyfills & POLYFILL_AT_PROPERTY != 0 {
        let mut fallback_ast = Vec::new();
        if !st.fallbacks_root.is_empty() {
            let src = st.fallbacks_root[0].src().cloned();
            fallback_ast
                .push(rule(":root, :host", std::mem::take(&mut st.fallbacks_root)).with_src(src));
        }
        if !st.fallbacks_universal.is_empty() {
            let src = st.fallbacks_universal[0].src().cloned();
            fallback_ast.push(
                rule(
                    "*, ::before, ::after, ::backdrop",
                    std::mem::take(&mut st.fallbacks_universal),
                )
                .with_src(src),
            );
        }
        if !fallback_ast.is_empty() {
            let src = fallback_ast[0].src().cloned();
            let first = new_ast
                .iter()
                .position(|n| {
                    !matches!(n, Node::Comment { .. })
                        && !n.is_at_rule_named("@charset")
                        && !n.is_at_rule_named("@import")
                })
                .unwrap_or(new_ast.len());
            new_ast.insert(
                first,
                at_rule("@layer", "properties", Vec::new()).with_src(src.clone()),
            );
            new_ast.push(
                at_rule(
                    "@layer",
                    "properties",
                    vec![at_rule(
                        "@supports",
                        "((-webkit-hyphens: none) and (not (margin-trim: inline))) or ((-moz-orient: inline) and (not (color:rgb(from red r g b))))",
                        fallback_ast,
                    )
                    .with_src(src.clone())],
                )
                .with_src(src),
            );
        }
    }
    handle_nesting(new_ast)
}

/// Writes each marked `color-mix()` declaration as a fallback with inlined colours, then itself under `@supports`.
fn color_mix_fallbacks(nodes: &mut Vec<Node>, ds: &DesignSystem) {
    let mut i = 0;
    while i < nodes.len() {
        match &mut nodes[i] {
            Node::Decl {
                property,
                value: Some(v),
                important,
                src,
                id,
            } => {
                if let Some((_, rest)) = unmark(property, MIX_MARK) {
                    let rest = rest.to_string();
                    let (important, src, id) = (*important, src.clone(), *id);
                    let original = v.clone();
                    if let Some(fallback) = color_mix_fallback(&original, ds) {
                        let declaration = Node::Decl {
                            property: rest.clone(),
                            value: Some(original),
                            important,
                            src: src.clone(),
                            id,
                        };
                        let fb = Node::Decl {
                            property: rest,
                            value: Some(fallback),
                            important,
                            src: src.clone(),
                            id: crate::css::next_id(),
                        };
                        let query = at_rule(
                            "@supports",
                            "(color: color-mix(in lab, red, red))",
                            vec![declaration],
                        )
                        .with_src(src);
                        nodes.splice(i..i + 1, [fb, query]);
                        i += 2;
                        continue;
                    }
                }
            }
            Node::Rule { nodes: c, .. } | Node::AtRule { nodes: c, .. } => {
                color_mix_fallbacks(c, ds)
            }
            _ => {}
        }
        i += 1;
    }
}

fn color_mix_fallback(input: &str, ds: &DesignSystem) -> Option<String> {
    let mut ast = value::parse(input);
    let mut requires = false;
    value::walk(&mut ast, &mut |node| {
        let V::Func(name, children) = node else {
            return value::Walk::Continue;
        };
        if name != "color-mix" {
            return value::Walk::Continue;
        }
        let mut unresolvable = false;
        let mut currentcolor = false;
        value::walk(children, &mut |n| {
            if let V::Word(w) = n
                && w.to_lowercase() == "currentcolor"
            {
                currentcolor = true;
                requires = true;
                return value::Walk::Continue;
            }
            let mut var_node: Option<V> = Some(n.clone());
            let mut inlined: Option<String> = None;
            let mut seen: HashSet<String> = HashSet::new();
            while let Some(v) = var_node.take() {
                let V::Func(fname, fchildren) = &v else {
                    return value::Walk::Continue;
                };
                if fname != "var" {
                    return value::Walk::Continue;
                }
                let Some(V::Word(first)) = fchildren.first() else {
                    return value::Walk::Continue;
                };
                if !seen.insert(first.clone()) {
                    unresolvable = true;
                    return value::Walk::Continue;
                }
                requires = true;
                let Some(color) = ds
                    .theme
                    .resolve_value(None, &[first.as_str()])
                    .filter(|c| !c.is_empty())
                else {
                    unresolvable = true;
                    return value::Walk::Continue;
                };
                if color.to_lowercase() == "currentcolor" {
                    currentcolor = true;
                    return value::Walk::Continue;
                }
                if color.starts_with("var(") {
                    var_node = value::parse(&color).into_iter().next();
                }
                inlined = Some(color);
            }
            value::Walk::Replace(vec![V::Word(inlined.unwrap_or_default())])
        });
        if unresolvable || currentcolor {
            let Some(sep) = children
                .iter()
                .position(|n| matches!(n, V::Sep(s) if s.trim().contains(',')))
            else {
                return value::Walk::Continue;
            };
            let Some(first) = children.get(sep + 1).cloned() else {
                return value::Walk::Continue;
            };
            return value::Walk::Replace(vec![first]);
        } else if requires
            && let Some(V::Word(space)) = children.get_mut(2)
            && matches!(space.as_str(), "oklab" | "oklch" | "lab" | "lch")
        {
            *space = "srgb".into();
        }
        value::Walk::Continue
    });
    if !requires {
        return None;
    }
    Some(value::to_css(&ast))
}

// ------------------------------------------------------------------ handleNesting

const HOISTABLE: &[&str] = &[
    "@container",
    "@layer",
    "@media",
    "@page",
    "@starting-style",
    "@supports",
    "@view-transition",
];
const DROPPABLE_IF_EMPTY: &[&str] = &[
    "@container",
    "@media",
    "@page",
    "@starting-style",
    "@supports",
    "@view-transition",
];

/// Where emitted nodes go: a list in the result (by the path of the node holding it), or nowhere.
enum Target {
    None,
    Orphan,
    Path(Vec<usize>),
}

struct Nesting {
    selectors: Vec<(String, Option<Loc>)>,
    at_rules: Vec<(String, String, Option<Loc>)>,
    target: Target,
    seen: HashSet<String>,
    dedupe: Vec<Vec<usize>>,
    result: Vec<Node>,
    cache: HashMap<String, Vec<S>>,
}

pub fn handle_nesting(ast: Vec<Node>) -> Vec<Node> {
    let mut n = Nesting {
        selectors: Vec::new(),
        at_rules: Vec::new(),
        target: Target::None,
        seen: HashSet::new(),
        dedupe: Vec::new(),
        result: Vec::new(),
        cache: HashMap::new(),
    };
    for node in ast {
        n.visit(node);
    }
    let mut result = std::mem::take(&mut n.result);
    let mut done: Vec<Vec<usize>> = Vec::new();
    for path in n.dedupe {
        if done.contains(&path) {
            continue;
        }
        done.push(path.clone());
        let list = list_at(&mut result, &path);
        let mut seen = HashSet::new();
        let mut i = list.len();
        while i > 0 {
            i -= 1;
            if let Node::Decl {
                property,
                value,
                important,
                ..
            } = &list[i]
            {
                let id = format!(
                    "{property}\0{}\0{important}",
                    value.as_deref().unwrap_or("undefined")
                );
                if !seen.insert(id) {
                    list.remove(i);
                }
            }
        }
    }
    result
}

impl Nesting {
    fn parsed(&mut self, s: &str) -> Vec<S> {
        self.cache
            .entry(s.to_string())
            .or_insert_with(|| selector::parse(s))
            .clone()
    }

    fn is_list(&mut self, s: &str) -> bool {
        let ast = self.parsed(s);
        ast.len() == 1 && matches!(ast[0], S::List(_))
    }

    fn visit(&mut self, node: Node) {
        match node {
            Node::Rule {
                selector,
                nodes,
                src,
            } => {
                self.target = Target::None;
                if self.selectors.is_empty() {
                    if selector.contains('&') {
                        let mut ast = selector::parse(&selector);
                        let mut changed = false;
                        replace_top_nesting(&mut ast, &mut changed);
                        self.selectors.push((
                            if changed {
                                selector::to_css(&ast)
                            } else {
                                selector.clone()
                            },
                            src,
                        ));
                    } else {
                        self.selectors.push((selector.clone(), src));
                    }
                } else {
                    if selector == "&" {
                        for child in nodes {
                            self.visit(child);
                        }
                        return;
                    }
                    let last = self.selectors.last().unwrap().0.clone();
                    let parts = segment(&selector, ',');
                    let mut out = Vec::new();
                    for part in parts {
                        out.push(self.nest(&part, &last));
                    }
                    self.selectors.push((out.join(", "), src));
                }
                if nodes.iter().any(|c| matches!(c, Node::Decl { .. })) {
                    for child in nodes {
                        self.emit(child);
                    }
                } else {
                    for child in nodes {
                        self.visit(child);
                    }
                }
                self.target = Target::None;
                self.selectors.pop();
            }
            Node::AtRule {
                name,
                params,
                nodes,
                src,
            } => {
                self.target = Target::None;
                if nodes.is_empty() && !DROPPABLE_IF_EMPTY.contains(&name.as_str()) {
                    self.emit(Node::AtRule {
                        name,
                        params,
                        nodes,
                        src,
                    });
                    return;
                }
                if HOISTABLE.contains(&name.as_str()) {
                    self.at_rules.push((name, params, src));
                    for child in nodes {
                        self.visit(child);
                    }
                    self.target = Target::None;
                    self.at_rules.pop();
                } else {
                    self.emit(Node::AtRule {
                        name,
                        params,
                        nodes,
                        src,
                    });
                }
            }
            Node::Decl { .. } | Node::Comment { .. } => self.emit(node),
            Node::Context { nodes, .. } | Node::AtRoot(nodes) => {
                for child in nodes {
                    self.visit(child);
                }
            }
        }
    }

    /// Joins a nested selector with `&` (or the parent in front) into one selector.
    fn nest(&mut self, part: &str, last: &str) -> String {
        if !part.contains('&') {
            let prefix = if self.is_list(last) {
                format!(":is({last})")
            } else {
                last.to_string()
            };
            return format!("{prefix} {part}");
        }
        let mut ast = selector::parse(part);
        let parent_ast = self.parsed(last);
        let p = Parent {
            last,
            is_list: parent_ast.len() == 1 && matches!(parent_ast[0], S::List(_)),
            first_complex: matches!(parent_ast.first(), Some(S::Complex(_))),
            first_universal_or_type: parent_ast
                .first()
                .is_some_and(|f| selector::is_universal(f) || selector::is_type_selector(f)),
        };
        let mut changed = false;
        substitute_nesting(&mut ast, &p, &mut changed, None, false);
        if changed {
            return selector::to_css(&ast);
        }
        let prefix = if self.is_list(last) {
            format!(":is({last})")
        } else {
            last.to_string()
        };
        format!("{prefix} {part}")
    }

    fn emit(&mut self, node: Node) {
        match &self.target {
            Target::Orphan => {
                if let Node::Decl { property, .. } = &node
                    && !self.seen.insert(property.clone())
                {}
                return;
            }
            Target::Path(path) => {
                let path = path.clone();
                if let Node::Decl { property, .. } = &node {
                    if self.seen.contains(property) {
                        self.dedupe.push(path.clone());
                    } else {
                        self.seen.insert(property.clone());
                    }
                }
                list_at(&mut self.result, &path).push(node);
                return;
            }
            Target::None => {}
        }

        if self.selectors.is_empty() && self.at_rules.is_empty() {
            if let (
                Some(Node::AtRule {
                    name: ln,
                    params: lp,
                    nodes: lnodes,
                    ..
                }),
                Node::AtRule {
                    name,
                    params,
                    nodes,
                    ..
                },
            ) = (self.result.last(), &node)
                && lnodes.is_empty()
                && nodes.is_empty()
                && ln == name
                && lp == params
            {
                return;
            }
            self.result.push(node);
            return;
        }

        self.seen.clear();
        if let Node::Decl { property, .. } = &node {
            self.seen.insert(property.clone());
        }

        // Into the at-rules already emitted last, as far as they are the same.
        let mut target_path: Vec<usize> = Vec::new();
        let mut offset = 0;
        {
            let mut list: &Vec<Node> = &self.result;
            if let Some(Node::AtRule { .. }) = list.last() {
                for (name, params, _) in &self.at_rules {
                    match list.last() {
                        Some(Node::AtRule {
                            name: n,
                            params: p,
                            nodes,
                            ..
                        }) if n == name && p == params => {
                            target_path.push(list.len() - 1);
                            offset += 1;
                            list = nodes;
                        }
                        _ => break,
                    }
                }
            }
        }

        let mut nodes = vec![node];
        let mut root: Option<Node> = None;
        if let Some((sel, src)) = self.selectors.last().cloned() {
            if self.at_rules.len() <= offset {
                let target = list_at(&mut self.result, &target_path);
                if let Some(Node::Rule {
                    selector,
                    nodes: existing,
                    ..
                }) = target.last_mut()
                    && *selector == sel
                {
                    existing.append(&mut nodes);
                    let mut path = target_path.clone();
                    path.push(target.len() - 1);
                    self.dedupe.push(path.clone());
                    self.target = Target::Path(path);
                    return;
                }
            }
            root = Some(rule(sel, std::mem::take(&mut nodes)).with_src(src));
        }
        // The path, inside the new root, of the list the next nodes go to.
        let mut inner: Vec<usize> = Vec::new();
        let rule_built = root.is_some();
        for i in (offset..self.at_rules.len()).rev() {
            let (name, params, src) = self.at_rules[i].clone();
            root = Some(
                match root.take() {
                    Some(r) => {
                        inner.insert(0, 0);
                        at_rule(name, params, vec![r])
                    }
                    None => at_rule(name, params, std::mem::take(&mut nodes)),
                }
                .with_src(src),
            );
        }
        let target = list_at(&mut self.result, &target_path);
        match root {
            Some(r) => {
                target.push(r);
                let mut path = target_path.clone();
                path.push(target.len() - 1);
                path.extend(inner);
                let _ = rule_built;
                self.target = Target::Path(path);
            }
            None => {
                target.append(&mut nodes);
                self.target = Target::Orphan;
            }
        }
    }
}

/// Replaces `&` at the top of a selector (no parent rule) with `:scope`.
fn replace_top_nesting(ast: &mut [S], changed: &mut bool) {
    for n in ast {
        match n {
            S::Selector(v) if v == "&" => {
                *v = ":scope".into();
                *changed = true;
            }
            S::List(c) | S::Complex(c) | S::Compound(c) | S::Func(_, c) => {
                replace_top_nesting(c, changed)
            }
            _ => {}
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum PKind {
    List,
    Complex,
    Compound,
    Func,
}

struct Parent<'a> {
    last: &'a str,
    is_list: bool,
    first_complex: bool,
    first_universal_or_type: bool,
}

/// Replaces `&` with the parent selector, keeping `:is()` only where dropping it would change the meaning. `kind` is
/// what holds `nodes`; `not_first` says that holder is a compound that is not its complex selector's first.
fn substitute_nesting(
    nodes: &mut Vec<S>,
    p: &Parent,
    changed: &mut bool,
    kind: Option<PKind>,
    not_first: bool,
) {
    let mut i = 0;
    while i < nodes.len() {
        // Enter.
        if matches!(&nodes[i], S::Selector(v) if v == "&") {
            *changed = true;
            let last_index = nodes.len() - 1;
            let mut value = format!(":is({})", p.last);
            match kind {
                None => {}
                Some(_) if p.is_list => {}
                Some(PKind::Complex) => {
                    if i == 0 || !p.first_complex {
                        value = p.last.to_string();
                    }
                }
                Some(PKind::Compound) => {
                    let keep = (p.first_complex && not_first)
                        || nodes[i + 1..]
                            .iter()
                            .any(|s| selector::is_universal(s) || selector::is_type_selector(s));
                    if !keep && (i == 0 || !(p.first_complex || p.first_universal_or_type)) {
                        value = p.last.to_string();
                    }
                    let _ = last_index;
                }
                Some(PKind::Func) => value = p.last.to_string(),
                Some(PKind::List) => {}
            }
            nodes[i] = S::Selector(value);
        }
        // Children.
        let holder = kind;
        match &mut nodes[i] {
            S::List(c) => substitute_nesting(c, p, changed, Some(PKind::List), false),
            S::Complex(c) => substitute_nesting(c, p, changed, Some(PKind::Complex), false),
            S::Compound(c) => substitute_nesting(
                c,
                p,
                changed,
                Some(PKind::Compound),
                holder == Some(PKind::Complex) && i != 0,
            ),
            S::Func(_, c) => substitute_nesting(c, p, changed, Some(PKind::Func), false),
            _ => {}
        }
        // Exit: `*:hover` is `:hover`, but `*|div` keeps its `*`.
        if i == 0
            && nodes.len() > 1
            && kind == Some(PKind::Compound)
            && selector::is_universal(&nodes[0])
        {
            let namespace = matches!(&nodes[1], S::Selector(next) if next.starts_with('|'));
            if !namespace {
                nodes.remove(0);
                continue;
            }
        }
        i += 1;
    }
}
