//! Tailwind's candidate compiler (`compile.ts`): each class as a rule, sorted as Tailwind sorts them.

use std::rc::Rc;

use super::candidate::{Candidate, Kind, Variant};
use super::design::DesignSystem;
use super::functions::substitute_functions;
use super::property_order;
use super::utilities::{Out, as_color};
use super::utils::{compare, escape};
use super::variants::{nodes_of, substitute_at_variant, take_nodes};
use crate::css::{self, Node, Walk, at_rule, rule};

/// A set of variant positions read as one number, as Tailwind's BigInt is.
#[derive(Default, Clone, PartialEq, Eq)]
pub struct Bits(Vec<u64>);

impl Bits {
    fn set(&mut self, bit: usize) {
        if self.0.len() <= bit / 64 {
            self.0.resize(bit / 64 + 1, 0);
        }
        self.0[bit / 64] |= 1 << (bit % 64);
    }
}

impl Ord for Bits {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let n = self.0.len().max(other.0.len());
        for i in (0..n).rev() {
            let (a, b) = (
                self.0.get(i).copied().unwrap_or(0),
                other.0.get(i).copied().unwrap_or(0),
            );
            if a != b {
                return a.cmp(&b);
            }
        }
        std::cmp::Ordering::Equal
    }
}

impl PartialOrd for Bits {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

pub struct Sorting {
    pub order: Vec<usize>,
    pub count: usize,
    pub variants: Bits,
    pub candidate: String,
}

/// Returns the rules for a set of class names in Tailwind's order; `invalid` gets the names that made nothing.
pub fn compile_candidates(
    raw: &[String],
    ds: &DesignSystem,
    respect_important: bool,
    invalid: &mut dyn FnMut(&str),
) -> Vec<(Node, String)> {
    let mut matches: Vec<(String, Rc<Vec<Candidate>>)> = Vec::new();
    for c in raw {
        if ds.invalid_candidates.borrow().contains(c) {
            invalid(c);
            continue;
        }
        let parsed = ds.parse_candidate(c);
        if parsed.is_empty() {
            invalid(c);
            continue;
        }
        matches.push((c.clone(), parsed));
    }

    let order_map = ds.variant_order();
    let mut nodes: Vec<(Node, Sorting)> = Vec::new();
    for (raw, candidates) in matches {
        let mut found = false;
        for candidate in candidates.iter() {
            let rules = compile_ast_nodes(candidate, ds, respect_important);
            if rules.is_empty() {
                continue;
            }
            found = true;
            for (node, (order, count)) in rules {
                let mut variants = Bits::default();
                for v in &candidate.variants {
                    variants.set(order_map.get(&Rc::as_ptr(v)).copied().unwrap_or(0) as usize);
                }
                nodes.push((
                    node,
                    Sorting {
                        order,
                        count,
                        variants,
                        candidate: raw.clone(),
                    },
                ));
            }
        }
        if !found {
            invalid(&raw);
        }
    }

    nodes.sort_by(|(_, a), (_, z)| {
        if a.variants != z.variants {
            return a.variants.cmp(&z.variants);
        }
        let mut offset = 0;
        while offset < a.order.len() && offset < z.order.len() && a.order[offset] == z.order[offset]
        {
            offset += 1;
        }
        let ai = a
            .order
            .get(offset)
            .map(|v| *v as f64)
            .unwrap_or(f64::INFINITY);
        let zi = z
            .order
            .get(offset)
            .map(|v| *v as f64)
            .unwrap_or(f64::INFINITY);
        let by_property = ai - zi;
        if by_property != 0.0 && !by_property.is_nan() {
            return by_property.partial_cmp(&0.0).unwrap();
        }
        z.count
            .cmp(&a.count)
            .then_with(|| compare(&a.candidate, &z.candidate))
    });
    nodes.into_iter().map(|(n, s)| (n, s.candidate)).collect()
}

/// Returns a candidate's rules with its variants applied, each with its property sort.
pub fn compile_ast_nodes(
    candidate: &Candidate,
    ds: &DesignSystem,
    respect_important: bool,
) -> Vec<(Node, (Vec<usize>, usize))> {
    // A utility's nodes are new objects each time in Tailwind: new identities.
    let mut asts = compile_base_utility(candidate, ds);
    for ast in asts.iter_mut() {
        css::fresh_ids(ast);
    }
    if asts.is_empty() {
        return Vec::new();
    }
    let respect_important = ds.important && respect_important;
    let selector = format!(".{}", escape(&candidate.raw));
    let mut rules = Vec::new();
    for mut nodes in asts {
        let sort = property_sort(&nodes);
        if candidate.important || respect_important {
            apply_important(&mut nodes);
        }
        let mut node = rule(selector.clone(), nodes);
        for variant in &candidate.variants {
            if apply_variant(&mut node, variant, ds, 0).is_none() {
                return Vec::new();
            }
        }
        rules.push((node, sort));
    }
    // Functions in arbitrary values, and `@variant` from plugins, worked out; a failure drops the candidate.
    let (mut nodes, sorts): (Vec<Node>, Vec<_>) = rules.into_iter().unzip();
    if substitute_functions(&mut nodes, ds).is_err()
        || substitute_at_variant(&mut nodes, ds).is_err()
    {
        return Vec::new();
    }
    nodes.into_iter().zip(sorts).collect()
}

pub fn apply_variant(
    node: &mut Node,
    variant: &Variant,
    ds: &DesignSystem,
    depth: usize,
) -> Option<()> {
    if let Variant::Arbitrary { selector, relative } = variant {
        if *relative && depth == 0 {
            return None;
        }
        let nodes = take_nodes(node);
        *nodes_of(node) = vec![css::rule_or_at(selector, nodes)];
        return Some(());
    }
    let apply = ds.variants.get(variant.root())?.apply.clone();
    if let Variant::Compound {
        root,
        variant: inner,
        ..
    } = variant
    {
        let mut isolated = at_rule("@slot", "", Vec::new());
        apply_variant(&mut isolated, inner, ds, depth + 1)?;
        if root == "not" && nodes_of(&mut isolated).len() > 1 {
            return None;
        }
        for child in nodes_of(&mut isolated).iter_mut() {
            if !matches!(child, Node::Rule { .. } | Node::AtRule { .. }) {
                return None;
            }
            apply(child, variant, ds)?;
        }
        let body = take_nodes(node);
        let mut children = take_nodes(&mut isolated);
        css::visit(&mut children, &mut |child| match child {
            Node::Rule { nodes, .. } | Node::AtRule { nodes, .. } if nodes.is_empty() => {
                *nodes = body.clone();
                Walk::Skip
            }
            _ => Walk::Continue,
        });
        *nodes_of(node) = children;
        return Some(());
    }
    apply(node, variant, ds)
}

fn is_fallback(types: &[String]) -> bool {
    types.len() > 1 && types.iter().any(|t| t == "any")
}

fn compile_base_utility(candidate: &Candidate, ds: &DesignSystem) -> Vec<Vec<Node>> {
    if candidate.kind == Kind::Arbitrary {
        let mut value = Some(candidate.arbitrary_value.clone());
        if let Some(m) = &candidate.modifier {
            value = as_color(&candidate.arbitrary_value, Some(m), &ds.theme);
        }
        return match value {
            Some(v) => vec![vec![css::decl(candidate.property.clone(), v)]],
            None => Vec::new(),
        };
    }
    let utilities = ds.utilities.get(&candidate.root);
    let functional = candidate.kind == Kind::Functional;
    let mut asts = Vec::new();
    for pass in [false, true] {
        for u in utilities.iter().filter(|u| is_fallback(&u.types) == pass) {
            if u.functional != functional {
                continue;
            }
            match (u.compile)(candidate, ds) {
                Out::Undefined => continue,
                Out::Null => {
                    if !u.types.is_empty() {
                        return asts;
                    }
                    continue;
                }
                Out::Nodes(n) => asts.push(n),
            }
        }
        if !asts.is_empty() {
            return asts;
        }
    }
    asts
}

fn apply_important(ast: &mut [Node]) {
    for node in ast {
        match node {
            Node::AtRoot(_) => continue,
            Node::Decl { important, .. } => *important = true,
            Node::Rule { nodes, .. } | Node::AtRule { nodes, .. } => apply_important(nodes),
            _ => {}
        }
    }
}

/// Returns the properties a utility sets, as indexes of Tailwind's order, and how many declarations it has.
pub fn property_sort(nodes: &[Node]) -> (Vec<usize>, usize) {
    let mut order: Vec<usize> = Vec::new();
    let mut count = 0;
    let mut queue: std::collections::VecDeque<&Node> = nodes.iter().collect();
    let mut seen_tw_sort = false;
    while let Some(node) = queue.pop_front() {
        match node {
            Node::Decl {
                property, value, ..
            } => {
                let Some(value) = value else { continue };
                count += 1;
                if seen_tw_sort {
                    continue;
                }
                if property == "--tw-sort"
                    && let Some(i) = property_order::index_of(value)
                {
                    if !order.contains(&i) {
                        order.push(i);
                    }
                    seen_tw_sort = true;
                    continue;
                }
                if let Some(i) = property_order::index_of(property)
                    && !order.contains(&i)
                {
                    order.push(i);
                }
            }
            Node::Rule { nodes, .. } | Node::AtRule { nodes, .. } => queue.extend(nodes.iter()),
            _ => {}
        }
    }
    order.sort();
    (order, count)
}
