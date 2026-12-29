//! Tailwind CSS 4.3.3's compiler, ported from its source (`packages/tailwindcss/src`).
//!
//! [`compile()`] reads a stylesheet as Tailwind's `index.ts` does, and [`Compiler::build`] writes it out with the
//! utilities for a set of class names, as Tailwind's CLI does before any `--minify`.
//!
//! The modules hidden from these docs are the port itself, one for each of Tailwind's source files; their names say
//! which.

#[doc(hidden)]
pub mod apply;
#[doc(hidden)]
pub mod candidate;
#[doc(hidden)]
pub mod colors;
#[doc(hidden)]
pub mod compat;
#[doc(hidden)]
pub mod compile;
#[doc(hidden)]
pub mod default_theme;
#[doc(hidden)]
pub mod design;
#[doc(hidden)]
pub mod functions;
pub mod js;
#[doc(hidden)]
pub mod optimize;
#[doc(hidden)]
pub mod plugin_api;
#[doc(hidden)]
pub mod plugins;
#[doc(hidden)]
pub mod property_order;
#[cfg(feature = "quickjs")]
pub mod quickjs;
#[doc(hidden)]
pub mod selector;
pub mod sourcemap;
#[doc(hidden)]
pub mod theme;
#[doc(hidden)]
pub mod utilities;
#[doc(hidden)]
pub mod utils;
#[doc(hidden)]
pub mod value;
#[doc(hidden)]
pub mod variants;

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use indexmap::IndexMap;

use crate::css::{self, Ctx, Node, Walk, at_rule, decl, rule};
use design::DesignSystem;
use utils::{escape, expand, segment, unescape};

/// The version of Tailwind CSS this compiler is ported from.
pub const VERSION: &str = "4.3.3";

/// A stylesheet found for an `@import`.
pub struct Loaded {
    /// Its file.
    pub path: PathBuf,
    /// The folder its own imports resolve from.
    pub base: PathBuf,
    /// Its text.
    pub content: String,
}

/// Finds the stylesheet an `@import` names (its first argument), from the folder of the importing one (its second).
pub type Loader<'a> = &'a dyn Fn(&str, &Path) -> Result<Loaded, String>;

/// A place to look for classes, from an `@source`: a glob in a folder, or one to leave out.
#[derive(Debug, Clone, PartialEq)]
pub struct Source {
    /// The folder the pattern is in.
    pub base: PathBuf,
    /// A glob, relative to `base`.
    pub pattern: String,
    /// Whether it leaves files out (`@source not …`).
    pub negated: bool,
}

/// Where the scan for classes starts, from `source(…)` on `@import "tailwindcss"`.
#[derive(Debug, Clone, PartialEq)]
pub enum Root {
    /// No `source(…)`: the folder the CLI runs in.
    Auto,
    /// `source(none)`: only the `@source`s.
    None,
    /// `source("…")`: a folder of its own.
    Path {
        /// The folder.
        base: PathBuf,
        /// A glob in it.
        pattern: String,
    },
}

const AT_APPLY: u32 = 1;
const AT_IMPORT: u32 = 2;
const JS_PLUGIN_COMPAT: u32 = 4;
const THEME_FUNCTION: u32 = 8;
const UTILITIES: u32 = 16;
const VARIANTS: u32 = 32;
const AT_THEME: u32 = 64;

/// A stylesheet read and ready to build, for any set of classes.
///
/// Made by [`compile()`]; its [`sources`](Self::sources) and [`root`](Self::root) say where to look for classes.
pub struct Compiler {
    input: String,
    ds: Box<DesignSystem>,
    ast: Vec<Node>,
    features: u32,
    has_utilities: bool,
    /// The `@source`s, in the order they were written.
    pub sources: Vec<Source>,
    /// Where the scan starts.
    pub root: Root,
    all_valid: indexmap::IndexSet<String>,
    /// Whether nodes carry where they came from (`from` given), for a source map.
    track: bool,
    from: Option<String>,
    utilities_src: Option<css::Loc>,
}

// ------------------------------------------------------------------ @import

/// An `@import`'s address, and its `layer(…)`, `supports(…)` and media conditions.
type ImportParams = (String, Option<String>, Option<String>, Option<String>);

fn parse_import_params(params: &[value::V]) -> Result<Option<ImportParams>, String> {
    use value::V;
    let mut uri: Option<String> = None;
    let mut layer: Option<String> = None;
    let mut media: Option<String> = None;
    let mut supports: Option<String> = None;
    for (i, node) in params.iter().enumerate() {
        if matches!(node, V::Sep(_)) {
            continue;
        }
        if let V::Word(w) = node
            && uri.is_none()
        {
            if w.is_empty() || (!w.starts_with('"') && !w.starts_with('\'')) {
                return Ok(None);
            }
            uri = Some(w[1..w.len().saturating_sub(1).max(1)].to_string());
            continue;
        }
        if let V::Func(name, _) = node
            && name.eq_ignore_ascii_case("url")
        {
            return Ok(None);
        }
        if uri.is_none() {
            return Ok(None);
        }
        let is_layer = match node {
            V::Word(w) | V::Func(w, _) => w.eq_ignore_ascii_case("layer"),
            _ => false,
        };
        if is_layer {
            if layer.is_some() {
                return Ok(None);
            }
            if supports.is_some() {
                return Err("`layer(…)` in an `@import` should come before any other functions or conditions".into());
            }
            layer = Some(match node {
                V::Func(_, nodes) => value::to_css(nodes),
                _ => String::new(),
            });
            continue;
        }
        if let V::Func(name, nodes) = node
            && name.eq_ignore_ascii_case("supports")
        {
            if supports.is_some() {
                return Ok(None);
            }
            supports = Some(value::to_css(nodes));
            continue;
        }
        media = Some(value::to_css(&params[i..]));
        break;
    }
    Ok(uri.map(|u| (u, layer, media, supports)))
}

fn substitute_at_imports(
    ast: &mut Vec<Node>,
    base: &Path,
    load: Loader,
    depth: usize,
    track: bool,
) -> Result<bool, String> {
    let mut used = false;
    let mut error: Option<String> = None;
    css::visit(ast, &mut |node| {
        let Node::AtRule {
            name,
            params,
            src: import_src,
            ..
        } = node
        else {
            return Walk::Continue;
        };
        if name != "@import" && name != "@reference" {
            return Walk::Continue;
        }
        let parsed = match parse_import_params(&value::parse(params)) {
            Ok(p) => p,
            Err(e) => {
                error = Some(e);
                return Walk::Stop;
            }
        };
        let Some((uri, layer, mut media, supports)) = parsed else {
            return Walk::Continue;
        };
        if name == "@reference" {
            media = Some("reference".into());
        }
        used = true;
        if uri.starts_with("data:") || uri.starts_with("http://") || uri.starts_with("https://") {
            return Walk::Continue;
        }
        if depth > 100 {
            error = Some(format!(
                "Exceeded maximum recursion depth while resolving `{uri}` in `{}`)",
                base.display()
            ));
            return Walk::Stop;
        }
        let loaded = match load(&uri, base) {
            Ok(l) => l,
            Err(e) => {
                error = Some(e);
                return Walk::Stop;
            }
        };
        let source = track.then(|| {
            Rc::new(css::Source {
                file: Some(path_str(&loaded.path)),
                code: loaded.content.clone(),
            })
        });
        let mut imported = match css::parse_with(&loaded.content, source) {
            Ok(a) => a,
            Err(e) => {
                error = Some(e);
                return Walk::Stop;
            }
        };
        if let Err(e) = substitute_at_imports(&mut imported, &loaded.base, load, depth + 1, track) {
            error = Some(e);
            return Walk::Stop;
        }
        let mut root = vec![Node::Context {
            context: Ctx {
                base: Some(path_str(&loaded.base)),
                ..Default::default()
            },
            nodes: imported,
        }];
        if let Some(l) = layer {
            root = vec![at_rule("@layer", l, root).with_src(import_src.clone())];
        }
        if let Some(m) = media {
            root = vec![at_rule("@media", m, root).with_src(import_src.clone())];
        }
        if let Some(s) = supports {
            let s = if s.starts_with('(') {
                s
            } else {
                format!("({s})")
            };
            root = vec![at_rule("@supports", s, root).with_src(import_src.clone())];
        }
        Walk::ReplaceSkip(vec![Node::Context {
            context: Ctx::default(),
            nodes: root,
        }])
    });
    match error {
        Some(e) => Err(e),
        None => Ok(used),
    }
}

fn path_str(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

// ------------------------------------------------------------------ parseCss

fn theme_options(params: &str) -> (u32, Option<String>) {
    let mut options = theme::NONE;
    let mut prefix = None;
    for option in segment(params, ' ') {
        match option.as_str() {
            "reference" => options |= theme::REFERENCE,
            "inline" => options |= theme::INLINE,
            "default" => options |= theme::DEFAULT,
            "static" => options |= theme::STATIC,
            o if o.starts_with("prefix(") && o.ends_with(')') => {
                prefix = Some(o[7..o.len() - 1].to_string())
            }
            _ => {}
        }
    }
    (options, prefix)
}

fn quoted(path: &str) -> bool {
    let b = path.as_bytes();
    match b.first() {
        Some(b'"') => b.len() >= 2 && b[b.len() - 1] == b'"',
        Some(b'\'') => b.len() >= 2 && b[b.len() - 1] == b'\'',
        _ => false,
    }
}

enum CustomVariant {
    Selectors { style: Vec<String>, at: Vec<String> },
    Body(Vec<Node>),
}

/// `@custom-variant` bodies and `@utility` bodies, as the AST has them now: the utilities read them when used.
type Bodies = Rc<RefCell<Vec<Rc<RefCell<Vec<Node>>>>>>;

/// Reads `input` as Tailwind's compiler does, its imports found by `load` from `base`.
///
/// # Errors
///
/// Returns Tailwind's message when the input does not compile: an import `load` cannot find, an unknown `@apply`
/// class, a malformed `@theme`.
pub fn compile(input: &str, base: &Path, load: Loader) -> Result<Compiler, String> {
    compile_from(input, base, load, None, None)
}

/// Like [`compile()`], each node knowing it came from the file `from` (for a source map), with `host` to load and
/// run `@plugin` and `@config` modules.
///
/// # Errors
///
/// As [`compile()`], and when the host fails to load or run a module.
pub fn compile_from(
    input: &str,
    base: &Path,
    load: Loader,
    from: Option<&str>,
    host: Option<&dyn js::JsHost>,
) -> Result<Compiler, String> {
    let track = from.is_some();
    let source = from.map(|f| {
        Rc::new(css::Source {
            file: Some(f.to_string()),
            code: input.to_string(),
        })
    });
    let parsed = css::parse_with(input, source)?;
    let mut ast = vec![Node::Context {
        context: Ctx {
            base: Some(path_str(base)),
            ..Default::default()
        },
        nodes: parsed,
    }];
    let mut features = 0;
    if substitute_at_imports(&mut ast, base, load, 0, track)? {
        features |= AT_IMPORT;
    }

    let mut important = false;
    let mut theme = theme::Theme::default();
    let mut custom_variants: IndexMap<String, CustomVariant> = IndexMap::new();
    let mut variant_deps: IndexMap<String, Vec<String>> = IndexMap::new();
    let mut custom_utilities: Vec<(String, Vec<Node>)> = Vec::new();
    let mut have_theme_rule = false;
    let mut theme_rule_src: Option<css::Loc> = None;
    let mut utilities_src: Option<css::Loc> = None;
    let mut has_utilities = false;
    let mut sources: Vec<Source> = Vec::new();
    let mut inline_candidates: Vec<String> = Vec::new();
    let mut ignored_candidates: Vec<String> = Vec::new();
    let mut root = Root::Auto;
    let mut error: Option<String> = None;

    css::walk(&mut ast, &mut |node, path| {
        let ctx = css::context_of(path);
        let has_parent = css::parent_of(path).is_some();
        let Node::AtRule {
            name,
            params,
            nodes,
            src,
        } = node
        else {
            return Walk::Continue;
        };

        if name == "@tailwind" && (params == "utilities" || params.starts_with("utilities")) {
            if has_utilities || ctx.is_reference() {
                return Walk::Replace(Vec::new());
            }
            for param in segment(params, ' ') {
                if let Some(p) = param.strip_prefix("source(") {
                    let p = &p[..p.len().saturating_sub(1)];
                    if p == "none" {
                        root = Root::None;
                        continue;
                    }
                    if !quoted(p) {
                        error = Some("`source(…)` paths must be quoted.".into());
                        return Walk::Stop;
                    }
                    let b = ctx
                        .source_base
                        .clone()
                        .or(ctx.base.clone())
                        .unwrap_or_default();
                    root = Root::Path {
                        base: PathBuf::from(b),
                        pattern: p[1..p.len() - 1].to_string(),
                    };
                }
            }
            has_utilities = true;
            utilities_src = src.clone();
            features |= UTILITIES;
            return Walk::ReplaceSkip(vec![Node::Context {
                context: Ctx {
                    utilities: true,
                    ..Default::default()
                },
                nodes: Vec::new(),
            }]);
        }

        if name == "@utility" {
            if has_parent {
                error = Some("`@utility` cannot be nested.".into());
                return Walk::Stop;
            }
            if nodes.is_empty() {
                error = Some(format!(
                    "`@utility {params}` is empty. Utilities should include at least one property."
                ));
                return Walk::Stop;
            }
            let n = unescape(params);
            if !utilities::is_valid_functional_utility_name(&n)
                && !utilities::is_valid_static_utility_name(&n)
            {
                error = Some(if !params.ends_with("-*") && params.ends_with('*') {
                    format!(
                        "`@utility {params}` defines an invalid utility name. A functional utility must end in `-*`."
                    )
                } else if !params.ends_with("-*") && params.contains('*') {
                    format!(
                        "`@utility {params}` defines an invalid utility name. The dynamic portion marked by `-*` must appear once at the end."
                    )
                } else {
                    format!(
                        "`@utility {params}` defines an invalid utility name. Utilities should be alphanumeric and start with a lowercase letter."
                    )
                });
                return Walk::Stop;
            }
            custom_utilities.push((params.clone(), Vec::new()));
        }

        if name == "@source" {
            if !nodes.is_empty() {
                error = Some("`@source` cannot have a body.".into());
                return Walk::Stop;
            }
            if has_parent {
                error = Some("`@source` cannot be nested.".into());
                return Walk::Stop;
            }
            let mut not = false;
            let mut inline = false;
            let mut p = params.as_str();
            if let Some(rest) = p.strip_prefix("not ") {
                not = true;
                p = rest;
            }
            let owned;
            if let Some(rest) = p.strip_prefix("inline(") {
                inline = true;
                owned = rest[..rest.len().saturating_sub(1)].trim().to_string();
                p = &owned;
            }
            if !quoted(p) {
                error = Some("`@source` paths must be quoted.".into());
                return Walk::Stop;
            }
            let s = &p[1..p.len() - 1];
            if inline {
                for part in segment(s, ' ') {
                    match expand(&part) {
                        Ok(all) => {
                            for c in all {
                                if not {
                                    ignored_candidates.push(c)
                                } else {
                                    inline_candidates.push(c)
                                }
                            }
                        }
                        Err(e) => {
                            error = Some(e);
                            return Walk::Stop;
                        }
                    }
                }
            } else {
                sources.push(Source {
                    base: PathBuf::from(ctx.base.clone().unwrap_or_default()),
                    pattern: s.to_string(),
                    negated: not,
                });
            }
            return Walk::ReplaceSkip(Vec::new());
        }

        if name == "@variant" && !has_parent {
            let mut slot = nodes.is_empty();
            if !slot {
                let mut copy = nodes.clone();
                css::visit(&mut copy, &mut |c| {
                    if c.is_at_rule_named("@slot") {
                        slot = true;
                        return Walk::Stop;
                    }
                    Walk::Continue
                });
            }
            if slot {
                *name = "@custom-variant".into();
            }
        }

        if name == "@custom-variant" {
            if has_parent {
                error = Some("`@custom-variant` cannot be nested.".into());
                return Walk::Stop;
            }
            let parts = segment(params, ' ');
            let vname = parts[0].clone();
            let selector = parts.get(1).cloned().filter(|s| !s.is_empty());
            if !variants::is_valid_variant_name(&vname) {
                error = Some(format!(
                    "`@custom-variant {vname}` defines an invalid variant name. Variants should only contain alphanumeric, dashes, or underscore characters and start with a lowercase letter or number."
                ));
                return Walk::Stop;
            }
            if !nodes.is_empty() && selector.is_some() {
                error = Some(format!(
                    "`@custom-variant {vname}` cannot have both a selector and a body."
                ));
                return Walk::Stop;
            }
            if nodes.is_empty() {
                let Some(selector) = selector else {
                    error = Some(format!(
                        "`@custom-variant {vname}` has no selector or body."
                    ));
                    return Walk::Stop;
                };
                let inner = &selector[1..selector.len().saturating_sub(1).max(1)];
                let selectors = segment(inner, ',');
                if selectors.is_empty() || selectors.iter().any(|s| s.trim().is_empty()) {
                    error = Some(format!(
                        "`@custom-variant {vname} ({})` selector is invalid.",
                        selectors.join(",")
                    ));
                    return Walk::Stop;
                }
                let mut style = Vec::new();
                let mut at = Vec::new();
                for s in selectors {
                    let s = s.trim().to_string();
                    if s.starts_with('@') {
                        at.push(s)
                    } else {
                        style.push(s)
                    }
                }
                custom_variants.insert(vname.clone(), CustomVariant::Selectors { style, at });
                variant_deps.insert(vname, Vec::new());
            } else {
                let mut deps = Vec::new();
                let mut copy = nodes.clone();
                css::visit(&mut copy, &mut |c| {
                    if let Node::AtRule { name, params, .. } = c
                        && name == "@variant"
                    {
                        deps.push(params.clone());
                    }
                    Walk::Continue
                });
                custom_variants.insert(vname.clone(), CustomVariant::Body(nodes.clone()));
                variant_deps.insert(vname, deps);
            }
            return Walk::ReplaceSkip(Vec::new());
        }

        if name == "@media" {
            let params_list = segment(params, ' ');
            let mut unknown = Vec::new();
            for param in &params_list {
                if let Some(p) = param.strip_prefix("source(") {
                    let p = p[..p.len().saturating_sub(1)].to_string();
                    let source_base = ctx.base.clone();
                    css::visit(nodes, &mut |child| {
                        if let Node::AtRule { name, params, .. } = child
                            && name == "@tailwind"
                            && params == "utilities"
                        {
                            params.push_str(&format!(" source({p})"));
                            let c = child.clone();
                            return Walk::ReplaceStop(vec![Node::Context {
                                context: Ctx {
                                    source_base: source_base.clone(),
                                    ..Default::default()
                                },
                                nodes: vec![c],
                            }]);
                        }
                        Walk::Continue
                    });
                } else if let Some(p) = param.strip_prefix("theme(") {
                    let theme_params = p[..p.len().saturating_sub(1)].to_string();
                    let reference = theme_params.contains("reference");
                    let mut bad = false;
                    css::visit(nodes, &mut |child| match child {
                        Node::Context { .. } => Walk::Continue,
                        Node::AtRule { name, params, .. } => {
                            if name == "@theme" {
                                params.push(' ');
                                params.push_str(&theme_params);
                                return Walk::Skip;
                            }
                            Walk::Continue
                        }
                        _ => {
                            if reference {
                                bad = true;
                                return Walk::Stop;
                            }
                            Walk::Continue
                        }
                    });
                    if bad {
                        error = Some("Files imported with `@import \"…\" theme(reference)` must only contain `@theme` blocks.\nUse `@reference \"…\";` instead.".into());
                        return Walk::Stop;
                    }
                } else if let Some(p) = param.strip_prefix("prefix(") {
                    let prefix = p[..p.len().saturating_sub(1)].to_string();
                    css::visit(nodes, &mut |child| {
                        if let Node::AtRule { name, params, .. } = child
                            && name == "@theme"
                        {
                            params.push_str(&format!(" prefix({prefix})"));
                            return Walk::Skip;
                        }
                        Walk::Continue
                    });
                } else if param == "important" {
                    important = true;
                } else if param == "reference" {
                    let inner = std::mem::take(nodes);
                    *nodes = vec![Node::Context {
                        context: Ctx {
                            reference: Some(true),
                            ..Default::default()
                        },
                        nodes: inner,
                    }];
                } else {
                    unknown.push(param.clone());
                }
            }
            if !unknown.is_empty() {
                *params = unknown.join(" ");
            } else if !params_list.is_empty() {
                return Walk::Replace(std::mem::take(nodes));
            }
            return Walk::Continue;
        }

        if name == "@theme" {
            let (mut options, prefix) = theme_options(params);
            features |= AT_THEME;
            if ctx.is_reference() {
                options |= theme::REFERENCE;
            }
            if let Some(p) = prefix {
                if p.is_empty() || !p.bytes().all(|c| c.is_ascii_lowercase()) {
                    error = Some(format!(
                        "The prefix \"{p}\" is invalid. Prefixes must be lowercase ASCII letters (a-z) only."
                    ));
                    return Walk::Stop;
                }
                theme.prefix = Some(p);
            }
            for child in nodes.iter() {
                match child {
                    Node::AtRule { name, .. } if name == "@keyframes" => {
                        theme.add_keyframes(child.clone())
                    }
                    Node::Comment { .. } => {}
                    Node::Decl {
                        property,
                        value,
                        src: decl_src,
                        ..
                    } if property.starts_with("--") => {
                        if let Err(e) = theme.add(
                            &unescape(property),
                            value.as_deref().unwrap_or(""),
                            options,
                            decl_src.clone(),
                        ) {
                            error = Some(e);
                            return Walk::Stop;
                        }
                    }
                    _ => {
                        let snippet = css::to_css(&[at_rule(
                            name.clone(),
                            params.clone(),
                            vec![child.clone()],
                        )]);
                        let lines: Vec<&str> = snippet.split('\n').collect();
                        let n = lines.len();
                        let marked: Vec<String> = lines
                            .iter()
                            .enumerate()
                            .map(|(i, l)| {
                                format!("{} {l}", if i == 0 || i + 2 >= n { ' ' } else { '>' })
                            })
                            .collect();
                        error = Some(format!(
                            "`@theme` blocks must only contain custom properties or `@keyframes`.\n\n{}",
                            marked.join("\n")
                        ));
                        return Walk::Stop;
                    }
                }
            }
            if !have_theme_rule {
                have_theme_rule = true;
                theme_rule_src = src.clone();
                return Walk::ReplaceSkip(vec![Node::Context {
                    context: Ctx {
                        theme_rule: true,
                        ..Default::default()
                    },
                    nodes: Vec::new(),
                }]);
            }
            return Walk::ReplaceSkip(Vec::new());
        }
        Walk::Continue
    });
    if let Some(e) = error {
        return Err(e);
    }

    // Boxed: plugins keep a pointer to it.
    let mut ds = Box::new(DesignSystem::new(theme));
    ds.important = important;
    for c in &ignored_candidates {
        ds.invalid_candidates.borrow_mut().insert(c.clone());
    }

    // `@plugin` and `@config` (applyCompatibilityHooks).
    let mut plugin_paths: Vec<(compat::PluginPath, Option<js::J>)> = Vec::new();
    let mut config_paths: Vec<compat::ConfigPath> = Vec::new();
    css::walk(&mut ast, &mut |node, path| {
        let ctx = css::context_of(path);
        let has_parent = css::parent_of(path).is_some();
        let Node::AtRule {
            name,
            params,
            nodes,
            src,
        } = node
        else {
            return Walk::Continue;
        };
        if name == "@plugin" {
            if has_parent {
                error = Some("`@plugin` cannot be nested.".into());
                return Walk::Stop;
            }
            let id = params
                .get(1..params.len().saturating_sub(1))
                .unwrap_or("")
                .to_string();
            if id.is_empty() {
                error = Some("`@plugin` must have a path.".into());
                return Walk::Stop;
            }
            let options = match compat::plugin_options(nodes) {
                Ok(o) => o,
                Err(e) => {
                    error = Some(e);
                    return Walk::Stop;
                }
            };
            let base = ctx.base.clone().unwrap_or_default();
            plugin_paths.push((
                compat::PluginPath {
                    id,
                    base,
                    reference: ctx.is_reference(),
                    src: src.clone(),
                    options: None,
                },
                options,
            ));
            features |= JS_PLUGIN_COMPAT;
            return Walk::Replace(Vec::new());
        }
        if name == "@config" {
            if !nodes.is_empty() {
                error = Some("`@config` cannot have a body.".into());
                return Walk::Stop;
            }
            if has_parent {
                error = Some("`@config` cannot be nested.".into());
                return Walk::Stop;
            }
            let id = params
                .get(1..params.len().saturating_sub(1))
                .unwrap_or("")
                .to_string();
            config_paths.push(compat::ConfigPath {
                id,
                base: ctx.base.clone().unwrap_or_default(),
                reference: ctx.is_reference(),
                src: src.clone(),
            });
            features |= JS_PLUGIN_COMPAT;
            return Walk::Replace(Vec::new());
        }
        Walk::Continue
    });
    if let Some(e) = error.take() {
        return Err(e);
    }
    utilities::register_legacy(&mut ds.utilities);
    if !plugin_paths.is_empty() || !config_paths.is_empty() {
        // No host given: the official plugins natively, anything else on QuickJS when it is built in.
        #[cfg(feature = "quickjs")]
        let fallback = quickjs::QuickJs::new()?;
        #[cfg(not(feature = "quickjs"))]
        let fallback = plugins::Builtin;
        let host: &dyn js::JsHost = host.unwrap_or(&fallback);
        let mut configs = Vec::new();
        for c in config_paths {
            let loaded = host.load_module(&c.id, Path::new(&c.base), "config")?;
            configs.push(compat::ConfigFile {
                path: Some(c.id),
                base: path_str(&loaded.base),
                config: loaded.export,
                reference: c.reference,
                src: c.src,
            });
        }
        let mut plugins = Vec::new();
        for (p, options) in plugin_paths {
            let loaded = host.load_module(&p.id, Path::new(&p.base), "plugin")?;
            plugins.push((
                p.id,
                path_str(&loaded.base),
                loaded.export,
                options,
                p.reference,
                p.src,
            ));
        }
        features |= compat::upgrade(
            &mut ds,
            &path_str(base),
            &mut ast,
            &mut sources,
            configs,
            plugins,
        )?;
    }

    // Custom variants: each first registered where it was seen, then made in the order they depend on.
    for name in custom_variants.keys() {
        ds.variants
            .static_(name, Rc::new(|_, _, _| Some(())), None, None);
    }
    let order = utils::topological_sort(&variant_deps).map_err(|(path, start)| {
        let mut out = String::new();
        for (i, name) in path.iter().enumerate() {
            let next = path.get(i + 1).cloned().unwrap_or(start.clone());
            out.push_str(&format!(
                "@custom-variant {name} {{\n  @variant {next} {{ … }}\n}}\n"
            ));
        }
        let out = out.replacen(
            &format!("@custom-variant {start} {{"),
            &format!("@custom-variant {start} {{ /* ← */"),
            1,
        );
        format!("Circular dependency detected in custom variants:\n\n{out}")
    })?;
    for name in order {
        let Some(v) = custom_variants.get(&name) else {
            continue;
        };
        match v {
            CustomVariant::Selectors { style, at } => {
                let (style, at) = (style.clone(), at.clone());
                let mut all = style.clone();
                all.extend(at.clone());
                let compounds = variants::compounds_for_selectors(&all);
                ds.variants.static_(
                    &name,
                    Rc::new(move |r, _, _| {
                        let body = variants::take_nodes(r);
                        let mut nodes = Vec::new();
                        if !style.is_empty() {
                            nodes.push(rule(style.join(", "), body.clone()));
                        }
                        for s in &at {
                            nodes.push(css::rule_or_at(s, body.clone()));
                        }
                        *variants::nodes_of(r) = nodes;
                        Some(())
                    }),
                    Some(compounds),
                    None,
                );
            }
            CustomVariant::Body(body) => ds.variants.from_ast(&name, body.clone()),
        }
    }

    // Custom utilities, whose bodies the AST keeps (and `@apply` updates) until they are taken out.
    let bodies: Bodies = Rc::new(RefCell::new(Vec::new()));
    {
        let mut found = Vec::new();
        apply::utility_nodes(&ast, &mut Vec::new(), &mut found);
        for (path, params) in found {
            let node = node_at(&mut ast, &path);
            let nodes = node.children_mut().unwrap();
            let handle = Rc::new(RefCell::new(Vec::new()));
            if let Some(register) =
                utilities::create_css_utility_shared(&params, nodes, handle.clone())
            {
                register(&mut ds.utilities);
            }
            *handle.borrow_mut() = nodes.clone();
            bodies.borrow_mut().push(handle);
        }
    }
    let _ = custom_utilities;

    // The theme's variables where the first `@theme` was.
    let mut decls = Vec::new();
    for (key, value) in ds.theme.entries() {
        if value.options.get() & theme::REFERENCE != 0 {
            continue;
        }
        decls.push(decl(escape(&key), value.value.clone()).with_src(value.src.clone()));
    }
    let keyframes = ds.theme.keyframes.clone();
    css::visit(&mut ast, &mut |node| {
        if let Node::Context { context, .. } = node
            && context.theme_rule
        {
            let theme = Node::Context {
                context: Ctx {
                    theme: Some(true),
                    ..Default::default()
                },
                nodes: decls.clone(),
            };
            return Walk::ReplaceStop(vec![
                rule(":root, :host", vec![theme]).with_src(theme_rule_src.clone()),
            ]);
        }
        Walk::Continue
    });
    if have_theme_rule {
        for k in keyframes {
            ast.push(Node::Context {
                context: Ctx {
                    theme: Some(true),
                    ..Default::default()
                },
                nodes: vec![Node::AtRoot(vec![k])],
            });
        }
    }

    let sync = |ast: &[Node]| {
        let mut found = Vec::new();
        apply::utility_nodes(ast, &mut Vec::new(), &mut found);
        let bodies = bodies.borrow();
        for (i, (path, _)) in found.iter().enumerate() {
            if let Some(handle) = bodies.get(i) {
                let mut node: &Node = &ast[path[0]];
                for &j in &path[1..] {
                    node = &node.children().unwrap()[j];
                }
                *handle.borrow_mut() = node.children().cloned().unwrap_or_default();
            }
        }
    };

    if variants::substitute_at_variant(&mut ast, &ds)? {
        features |= VARIANTS;
    }
    if functions::substitute_functions(&mut ast, &ds)? {
        features |= THEME_FUNCTION;
    }
    sync(&ast);
    if apply::substitute_at_apply(&mut ast, &ds, &mut |a| sync(a))? {
        features |= AT_APPLY;
    }

    // `@utility` out, now that its `@apply` is written out.
    css::visit(&mut ast, &mut |node| match node {
        Node::AtRule { name, .. } if name == "@utility" => Walk::Replace(Vec::new()),
        Node::AtRule { .. } => Walk::Skip,
        _ => Walk::Continue,
    });

    ast.insert(
        0,
        css::comment(format!(
            "! tailwindcss v{VERSION} | MIT License | https://tailwindcss.com "
        )),
    );

    let invalid = ds.invalid_candidates.borrow().clone();
    let all_valid = inline_candidates
        .into_iter()
        .filter(|c| !invalid.contains(c))
        .collect();
    Ok(Compiler {
        input: input.to_string(),
        ds,
        ast,
        features,
        has_utilities,
        sources,
        root,
        all_valid,
        track,
        from: from.map(str::to_string),
        utilities_src,
    })
}

fn node_at<'a>(ast: &'a mut [Node], path: &[usize]) -> &'a mut Node {
    let (first, rest) = path.split_first().unwrap();
    let mut node = &mut ast[*first];
    for &i in rest {
        node = &mut node.children_mut().unwrap()[i];
    }
    node
}

impl Compiler {
    /// Returns the stylesheet with the utilities for `candidates`, printed as Tailwind prints it.
    ///
    /// Names that are no utility are left out. A stylesheet without `@import "tailwindcss"` or any Tailwind feature
    /// comes back as it was read.
    pub fn build(&mut self, candidates: &[String]) -> String {
        if self.features == 0 {
            return self.input.clone();
        }
        let out = self.optimized(candidates);
        css::to_css(&out)
    }

    /// Like [`build`](Self::build), with the source map Tailwind's `buildSourceMap()` makes, as JSON.
    pub fn build_with_map(&mut self, candidates: &[String]) -> (String, String) {
        if self.features == 0 {
            // The input, unchanged, maps onto itself.
            let source = self.track.then(|| {
                Rc::new(css::Source {
                    file: self.from.clone(),
                    code: self.input.clone(),
                })
            });
            let ast = css::parse_with(&self.input, source).unwrap_or_default();
            let mut printed = Vec::new();
            fn each(nodes: &[Node], printed: &mut Vec<css::Printed>) {
                for n in nodes {
                    if let Some(src) = n.src() {
                        printed.push(css::Printed {
                            src: Some(src.clone()),
                            start: src.start,
                            end: src.end,
                            id: None,
                        });
                    }
                    if let Some(c) = n.children() {
                        each(c, printed);
                    }
                }
            }
            each(&ast, &mut printed);
            return (
                self.input.clone(),
                sourcemap::source_map(&printed, &self.input),
            );
        }
        let out = self.optimized(candidates);
        let (css, printed) = css::to_css_tracked(&out);
        let map = sourcemap::source_map(&printed, &css);
        (css, map)
    }

    fn optimized(&mut self, candidates: &[String]) -> Vec<Node> {
        let mut ast = self.ast.clone();
        if self.has_utilities {
            // Every class seen so far, as a watching compiler keeps them.
            for c in candidates {
                if self.ds.invalid_candidates.borrow().contains(c) {
                    continue;
                }
                if c.starts_with("--") {
                    self.ds.theme.mark_used_variable(c);
                } else {
                    self.all_valid.insert(c.clone());
                }
            }
            let all: Vec<String> = self.all_valid.iter().cloned().collect();
            let mut invalid = Vec::new();
            let mut nodes: Vec<Node> =
                compile::compile_candidates(&all, &self.ds, true, &mut |c| {
                    invalid.push(c.to_string())
                })
                .into_iter()
                .map(|(n, _)| n)
                .collect();
            if self.track {
                css::default_src(&mut nodes, &self.utilities_src);
            }
            for c in invalid {
                self.ds.invalid_candidates.borrow_mut().insert(c);
            }
            let mut nodes = Some(nodes);
            css::visit(&mut ast, &mut |node| {
                if let Node::Context {
                    context,
                    nodes: children,
                } = node
                    && context.utilities
                {
                    *children = nodes.take().unwrap_or_default();
                    return Walk::Stop;
                }
                Walk::Continue
            });
        }
        optimize::optimize_ast(ast, &self.ds, optimize::POLYFILL_ALL)
    }
}
