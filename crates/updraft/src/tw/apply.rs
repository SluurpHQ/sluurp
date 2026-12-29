//! Tailwind's `@apply` (`apply.ts`): each class written out in place, `@utility` bodies first when they are used.

use indexmap::IndexMap;

use super::candidate::Kind;
use super::compile::compile_candidates;
use super::design::DesignSystem;
use super::utils::segment;
use crate::css::{self, Node, Walk};

fn roots_of(params: &str, ds: &DesignSystem) -> Vec<String> {
    let mut out = Vec::new();
    for candidate in params.split_whitespace() {
        for c in ds.parse_candidate(candidate).iter() {
            if c.kind != Kind::Arbitrary {
                out.push(c.root.clone());
            }
        }
    }
    out
}

fn utility_name(params: &str) -> String {
    params.strip_suffix("-*").unwrap_or(params).to_string()
}

/// Collects the top-level `@utility` nodes (inside context nodes only), in order, as their path and name.
pub fn utility_nodes(ast: &[Node], path: &mut Vec<usize>, out: &mut Vec<(Vec<usize>, String)>) {
    for (i, n) in ast.iter().enumerate() {
        path.push(i);
        match n {
            Node::AtRule { name, params, .. } if name == "@utility" => {
                out.push((path.clone(), params.clone()))
            }
            Node::Context { nodes, .. } => utility_nodes(nodes, path, out),
            _ => {}
        }
        path.pop();
    }
}

fn node_at<'a>(ast: &'a mut [Node], path: &[usize]) -> &'a mut Node {
    let (first, rest) = path.split_first().unwrap();
    let mut node = &mut ast[*first];
    for &i in rest {
        node = &mut node.children_mut().unwrap()[i];
    }
    node
}

fn has_apply(nodes: &[Node]) -> bool {
    nodes
        .iter()
        .any(|n| n.is_at_rule_named("@apply") || n.children().is_some_and(|c| has_apply(c)))
}

/// Writes `@apply` out. `sync` is told when a `@utility` body changed, so the utility uses the new one.
pub fn substitute_at_apply(
    ast: &mut Vec<Node>,
    ds: &DesignSystem,
    sync: &mut dyn FnMut(&[Node]),
) -> Result<bool, String> {
    // `@apply` inside `@keyframes` is an error.
    let mut error = None;
    let mut used = false;
    css::walk(ast, &mut |node, path| {
        if let Node::AtRule { name, nodes, .. } = node {
            if name == "@keyframes" {
                if has_apply(nodes) {
                    error = Some("You cannot use `@apply` inside `@keyframes`.".to_string());
                    return Walk::Stop;
                }
                return Walk::Skip;
            }
            if name == "@apply" && !path.is_empty() {
                used = true;
            }
        }
        Walk::Continue
    });
    if let Some(e) = error {
        return Err(e);
    }
    // A top-level `@apply` has the root as its parent in Tailwind.
    if ast.iter().any(|n| n.is_at_rule_named("@apply")) {
        used = true;
    }

    // `@utility` bodies that use `@apply`, in an order where each comes after those it applies.
    let mut utilities = Vec::new();
    utility_nodes(ast, &mut Vec::new(), &mut utilities);
    let mut definitions: IndexMap<String, Vec<usize>> = IndexMap::new();
    for (i, (_, params)) in utilities.iter().enumerate() {
        definitions.entry(utility_name(params)).or_default().push(i);
    }
    let mut deps: Vec<Vec<String>> = Vec::new();
    let mut applying: Vec<bool> = Vec::new();
    for (path, _) in &utilities {
        let node = node_at(ast, path);
        let mut d = Vec::new();
        let mut any = false;
        let mut body = node.children().cloned().unwrap_or_default();
        css::visit(&mut body, &mut |child| {
            if let Node::AtRule { name, params, .. } = child
                && name == "@apply"
            {
                any = true;
                d.extend(roots_of(params, ds));
            }
            Walk::Continue
        });
        deps.push(d);
        applying.push(any);
    }
    let mut order: Vec<usize> = Vec::new();
    let mut seen = vec![false; utilities.len()];
    let mut wip = vec![false; utilities.len()];
    // A depth-first walk: what it needs is passed down rather than bundled, as Tailwind's own walk does.
    #[allow(clippy::too_many_arguments)]
    fn visit(
        i: usize,
        path: &mut Vec<usize>,
        deps: &[Vec<String>],
        definitions: &IndexMap<String, Vec<usize>>,
        applying: &[bool],
        seen: &mut [bool],
        wip: &mut [bool],
        order: &mut Vec<usize>,
        utilities: &[(Vec<usize>, String)],
    ) -> Result<(), String> {
        if seen[i] {
            return Ok(());
        }
        if wip[i] {
            let pos = path.iter().position(|p| *p == i).unwrap_or(0);
            let next = path[(pos + 1) % path.len().max(1)];
            return Err(format!(
                "You cannot `@apply` the `{}` utility here because it creates a circular dependency.",
                utility_name(&utilities[next].1)
            ));
        }
        wip[i] = true;
        for dep in &deps[i] {
            for &j in definitions.get(dep).map(|v| v.as_slice()).unwrap_or(&[]) {
                if !applying[j] {
                    continue;
                }
                path.push(i);
                visit(
                    j,
                    path,
                    deps,
                    definitions,
                    applying,
                    seen,
                    wip,
                    order,
                    utilities,
                )?;
                path.pop();
            }
        }
        seen[i] = true;
        wip[i] = false;
        order.push(i);
        Ok(())
    }
    for i in 0..utilities.len() {
        if applying[i] {
            visit(
                i,
                &mut Vec::new(),
                &deps,
                &definitions,
                &applying,
                &mut seen,
                &mut wip,
                &mut order,
                &utilities,
            )?;
        }
    }
    for i in order {
        let node = node_at(ast, &utilities[i].0);
        let nodes = node.children_mut().unwrap();
        apply_in(nodes, ds)?;
        sync(ast);
    }
    // Then everything else.
    apply_in(ast, ds)?;
    sync(ast);
    Ok(used)
}

fn apply_in(nodes: &mut Vec<Node>, ds: &DesignSystem) -> Result<(), String> {
    let mut error = None;
    css::visit(nodes, &mut |child| {
        let Node::AtRule {
            name,
            params,
            nodes: body,
            src,
        } = child
        else {
            return Walk::Continue;
        };
        if name != "@apply" {
            return Walk::Continue;
        }
        let tokens: Vec<&str> = params.split_whitespace().collect();
        let dashed: Vec<&str> = tokens
            .iter()
            .copied()
            .filter(|t| t.starts_with("--"))
            .collect();
        let normal: Vec<&str> = tokens
            .iter()
            .copied()
            .filter(|t| !t.starts_with("--"))
            .collect();
        if !dashed.is_empty() {
            if normal.is_empty() {
                return Walk::Skip;
            }
            error = Some(format!(
                "You cannot use `@apply` with both mixins and utilities. Please move `@apply {}` into a separate rule.",
                dashed.join(" ")
            ));
            return Walk::Stop;
        }
        if !body.is_empty() && !normal.is_empty() {
            error = Some(format!(
                "The rule `@apply {}` must not have a body.",
                normal.join(" ")
            ));
            return Walk::Stop;
        }
        let mut candidates: Vec<String> = Vec::new();
        for t in tokens {
            if !candidates.iter().any(|c| c == t) {
                candidates.push(t.to_string());
            }
        }
        let mut invalid: Option<String> = None;
        let compiled = compile_candidates(&candidates, ds, false, &mut |c| {
            if invalid.is_none() {
                invalid = Some(c.to_string());
            }
        });
        if let Some(c) = invalid {
            error = Some(invalid_message(&c, ds));
            return Walk::Stop;
        }
        // Each class's place in `@apply …`, its last one when it is there twice.
        let mut offsets: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
        let mut at = 0;
        for (i, part) in split_keeping_whitespace(params).iter().enumerate() {
            if i % 2 == 0 {
                offsets.insert(part, at);
            }
            at += part.len();
        }
        let mut out = Vec::new();
        for (mut node, candidate) in compiled {
            css::fresh_ids(std::slice::from_mut(&mut node));
            let loc = match (src.as_ref(), offsets.get(candidate.as_str())) {
                (Some(s), Some(offset)) => {
                    let start = s.start + 7 + offset;
                    Some(css::Loc {
                        source: s.source.clone(),
                        start,
                        end: start + candidate.len(),
                    })
                }
                _ => src.clone(),
            };
            css::set_src(std::slice::from_mut(&mut node), &loc);
            match node {
                Node::Rule { nodes, .. } => out.extend(nodes),
                other => out.push(other),
            }
        }
        Walk::Replace(out)
    });
    match error {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Splits `params` into words with the whitespace between them, as `params.split(/(\s+)/g)` does.
fn split_keeping_whitespace(params: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut in_space = false;
    for (i, c) in params.char_indices() {
        if c.is_whitespace() != in_space {
            out.push(&params[start..i]);
            start = i;
            in_space = !in_space;
        }
    }
    out.push(&params[start..]);
    out
}

fn invalid_message(candidate: &str, ds: &DesignSystem) -> String {
    if let Some(p) = &ds.theme.prefix
        && !candidate.starts_with(p.as_str())
    {
        return format!(
            "Cannot apply unprefixed utility class `{candidate}`. Did you mean `{p}:{candidate}`?"
        );
    }
    if ds.invalid_candidates.borrow().contains(candidate) {
        return format!(
            "Cannot apply utility class `{candidate}` because it has been explicitly disabled: https://tailwindcss.com/docs/detecting-classes-in-source-files#explicitly-excluding-classes"
        );
    }
    let mut parts = segment(candidate, ':');
    if parts.len() > 1 {
        let utility = parts.pop().unwrap();
        let works =
            |c: &str| !compile_candidates(&[c.to_string()], ds, true, &mut |_| {}).is_empty();
        if works(&utility) {
            let unknown: Vec<String> = parts
                .iter()
                .filter(|v| !works(&format!("{v}:[--tw-variant-check:1]")))
                .map(|v| format!("`{v}`"))
                .collect();
            if unknown.len() == 1 {
                return format!(
                    "Cannot apply utility class `{candidate}` because the {} variant does not exist.",
                    unknown[0]
                );
            } else if unknown.len() > 1 {
                let list = match unknown.len() {
                    2 => format!("{} and {}", unknown[0], unknown[1]),
                    n => format!("{}, and {}", unknown[..n - 1].join(", "), unknown[n - 1]),
                };
                return format!(
                    "Cannot apply utility class `{candidate}` because the {list} variants do not exist."
                );
            }
        }
    }
    if ds.theme.values.is_empty() {
        return format!(
            "Cannot apply unknown utility class `{candidate}`. Are you using CSS modules or similar and missing `@reference`? https://tailwindcss.com/docs/functions-and-directives#reference-directive"
        );
    }
    format!("Cannot apply unknown utility class `{candidate}`")
}
