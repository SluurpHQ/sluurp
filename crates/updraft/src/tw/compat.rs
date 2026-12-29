//! Tailwind's JavaScript compatibility layer (`compat/`): configs and plugins (`@config`, `@plugin`), and
//! `theme(colors.red.500)` and other dot paths, read from the v3 default theme merged with the CSS theme and any
//! configs. Ported from plugin-functions.ts, config/resolve-config.ts, config/create-compat-config.ts,
//! config/deep-merge.ts, apply-config-to-theme.ts, apply-keyframes-to-theme.ts, apply-compat-hooks.ts,
//! theme-variants.ts, screens-config.ts, container.ts and dark-mode.ts.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use super::design::DesignSystem;
use super::js::{J, JObj, arg, native, native_with};
use super::theme;
use super::utilities::with_alpha;
use super::utils::{compare_breakpoints, is_positive_integer, js_number, segment, unescape};
use crate::css::{Loc, Node, at_rule, decl};

/// A theme function as the default theme's functions get it: `theme('spacing')`.
pub type ThemeFn<'a> = dyn Fn(&str) -> J + 'a;

/// A part of an object literal: `key: value`, `...value`, or `...bareSomething`.
pub enum P {
    Kv(&'static str, J),
    Spread(J),
    Bare(&'static str),
}

pub fn s(v: &str) -> J {
    J::Str(v.to_string())
}

/// Wraps a function of the default theme, `({ theme }) => …`.
pub fn func(f: impl Fn(&ThemeFn) -> J + 'static) -> J {
    native(move |_, args| {
        let theme = arg(args, 0).get("theme");
        let t = |p: &str| theme.call(&[J::str(p)]).unwrap_or(J::Undefined);
        Ok(f(&t))
    })
}

/// Builds an object as JavaScript's `{ … }` does.
pub fn obj(parts: Vec<P>) -> J {
    let mut o = JObj::new();
    for p in parts {
        match p {
            P::Kv(k, v) => o.set(k, v),
            P::Spread(v) => {
                for (k, v) in v.entries() {
                    o.set(&k, v);
                }
            }
            // `...colors` is the v3 palette, which the compat config replaces.
            P::Bare("colors") => {}
            P::Bare(name) => o.set("__BARE_VALUE__", bare_value(name)),
        }
    }
    J::Obj(o)
}

/// Returns one of the default theme's `bareValues(…)` handlers, which are given `{ value, fraction }`.
fn bare_value(name: &'static str) -> J {
    native(move |_, args| {
        let v = arg(args, 0);
        let value = v.get("value").as_str().unwrap_or("").to_string();
        let out = match name {
            "bareIntegers" => is_positive_integer(&value).then(|| value.clone()),
            "barePercentages" => is_positive_integer(&value).then(|| format!("{value}%")),
            "barePixels" => is_positive_integer(&value).then(|| format!("{value}px")),
            "bareMilliseconds" => is_positive_integer(&value).then(|| format!("{value}ms")),
            "bareDegrees" => is_positive_integer(&value).then(|| format!("{value}deg")),
            "bareAspectRatio" => match v.get("fraction") {
                J::Str(f) => {
                    let parts = segment(&f, '/');
                    (is_positive_integer(&parts[0])
                        && is_positive_integer(parts.get(1).map(|s| s.as_str()).unwrap_or("")))
                    .then_some(f)
                }
                _ => None,
            },
            "bareRepeatValues" => {
                let n = js_number(&value);
                (n.is_finite() && n.fract() == 0.0 && n >= 0.0)
                    .then(|| format!("repeat({value}, minmax(0, 1fr))"))
            }
            _ => None,
        };
        Ok(out.map(J::Str).unwrap_or(J::Undefined))
    })
}

// ------------------------------------------------------------------ key paths

/// Splits a key path: `a.b[c.d].e` becomes `["a", "b", "c.d", "e"]`.
pub fn to_key_path(path: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in segment(path, '.') {
        if !part.contains('[') {
            out.push(part);
            continue;
        }
        let mut current = 0;
        while let Some(l) = part[current..].find('[').map(|i| i + current) {
            let Some(r) = part[l..].find(']').map(|i| i + l) else {
                break;
            };
            if l > current {
                out.push(part[current..l].to_string());
            }
            out.push(part[l + 1..r].to_string());
            current = r + 1;
        }
        if current < part.len() {
            out.push(part[current..].to_string());
        }
    }
    out
}

const SPECIAL_DEFAULT_KEYS: &[(&str, &str)] = &[
    ("borderWidth", "border-width"),
    ("outlineWidth", "outline-width"),
    ("ringColor", "ring-color"),
    ("ringWidth", "ring-width"),
    ("transitionDuration", "transition-duration"),
    ("transitionTimingFunction", "transition-timing-function"),
];

const OLD_TO_NEW_NAMESPACE: &[(&str, &str)] = &[
    ("animation", "animate"),
    ("aspectRatio", "aspect"),
    ("borderRadius", "radius"),
    ("boxShadow", "shadow"),
    ("colors", "color"),
    ("containers", "container"),
    ("fontFamily", "font"),
    ("fontSize", "text"),
    ("letterSpacing", "tracking"),
    ("lineHeight", "leading"),
    ("maxWidth", "container"),
    ("screens", "breakpoint"),
    ("transitionTimingFunction", "ease"),
];

fn kebab(part: &str) -> String {
    let b: Vec<char> = part.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        if i + 1 < b.len() && b[i].is_ascii_lowercase() && b[i + 1].is_ascii_uppercase() {
            out.push(b[i]);
            out.push('-');
            out.push(b[i + 1].to_ascii_lowercase());
            i += 2;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

pub fn key_path_to_css_property(path: &[String]) -> Option<String> {
    let first = path.first().map(|s| s.as_str()).unwrap_or("");
    if let Some((_, special)) = SPECIAL_DEFAULT_KEYS.iter().find(|(k, _)| *k == first)
        && path.get(1).map(|s| s.as_str()) == Some("DEFAULT")
    {
        return Some(format!("default-{special}"));
    }
    if first == "container" {
        return None;
    }
    for part in path {
        if part.is_empty()
            || !part
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'%' | b'/' | b'.'))
        {
            return None;
        }
    }
    let mut path: Vec<String> = path.to_vec();
    if let Some((_, ns)) = OLD_TO_NEW_NAMESPACE.iter().find(|(k, _)| *k == first) {
        path[0] = ns.to_string();
    }
    let n = path.len();
    let parts: Vec<String> = path
        .iter()
        .enumerate()
        .map(|(i, p)| {
            if p == "1" && i != n - 1 {
                String::new()
            } else {
                p.clone()
            }
        })
        .enumerate()
        .map(|(i, p)| {
            let p = p.replace('.', "_");
            if i == 0 || p.starts_with('-') || p == "lineHeight" {
                kebab(&p)
            } else {
                p
            }
        })
        .enumerate()
        .filter(|(i, p)| p != "DEFAULT" || *i != n - 1)
        .map(|(_, p)| p)
        .collect();
    Some(parts.join("-"))
}

// ------------------------------------------------------------------ reading the CSS theme

/// Returns the CSS theme's value for a key path, and its options (a number, a tuple's, or an object of them).
fn read_from_css(ds: &DesignSystem, path: &[String]) -> (J, J) {
    let t = &ds.theme;
    if path.len() == 1 && path[0].starts_with("--") {
        let v = t.get(&[path[0].as_str()]).map(J::Str).unwrap_or(J::Null);
        return (v, J::Num(t.get_options(&path[0]) as f64));
    }
    let theme_key = key_path_to_css_property(path).unwrap_or_else(|| "null".into());
    let ns = t.namespace(&format!("--{theme_key}"));
    if ns.is_empty() {
        return (J::Null, J::Num(theme::NONE as f64));
    }
    let mut map: indexmap::IndexMap<Option<String>, J> = indexmap::IndexMap::new();
    let mut options: indexmap::IndexMap<Option<String>, J> = indexmap::IndexMap::new();
    let mut nested: indexmap::IndexMap<Option<String>, Vec<(String, String, u32)>> =
        indexmap::IndexMap::new();
    for (key, value) in &ns {
        match key {
            Some(k) if k.contains("--") => {
                let idx = k.find("--").unwrap();
                let main = &k[..idx];
                // `-x` as `X`: camel case.
                let rest: Vec<char> = k[idx + 2..].chars().collect();
                let mut nested_key = String::new();
                let mut j = 0;
                while j < rest.len() {
                    if rest[j] == '-' && rest.get(j + 1).is_some_and(|c| c.is_ascii_lowercase()) {
                        nested_key.push(rest[j + 1].to_ascii_uppercase());
                        j += 2;
                        continue;
                    }
                    nested_key.push(rest[j]);
                    j += 1;
                }
                let o = t.get_options(&format!("--{theme_key}{k}"));
                let entry = nested
                    .entry(if main.is_empty() {
                        None
                    } else {
                        Some(main.to_string())
                    })
                    .or_default();
                match entry.iter_mut().find(|(n, _, _)| *n == nested_key) {
                    Some(e) => *e = (nested_key, value.clone(), o),
                    None => entry.push((nested_key, value.clone(), o)),
                }
            }
            _ => {
                map.insert(key.clone(), J::Str(value.clone()));
                let name = match key {
                    None => format!("--{theme_key}"),
                    Some(k) => format!("--{theme_key}-{k}"),
                };
                options.insert(key.clone(), J::Num(t.get_options(&name) as f64));
            }
        }
    }
    let base_options = t.get_options(&format!("--{theme_key}")) as f64;
    for (key, extra) in nested {
        let Some(J::Str(value)) = map.get(&key).cloned() else {
            continue;
        };
        let mut extra_obj = JObj::new();
        let mut extra_options = JObj::new();
        for (k, v, o) in extra {
            extra_obj.set(&k, J::Str(v));
            extra_options.set(&k, J::Num(o as f64));
        }
        map.insert(key.clone(), J::Arr(vec![J::Str(value), J::Obj(extra_obj)]));
        options.insert(
            key,
            J::Arr(vec![J::Num(base_options), J::Obj(extra_options)]),
        );
    }
    let mut obj = JObj::new();
    let mut options_obj = JObj::new();
    for (k, v) in map {
        obj.set(&k.unwrap_or_else(|| "DEFAULT".into()), v);
    }
    for (k, v) in options {
        options_obj.set(&k.unwrap_or_else(|| "DEFAULT".into()), v);
    }
    if path.last().map(|s| s.as_str()) == Some("DEFAULT") {
        return (
            obj.get("DEFAULT").cloned().unwrap_or(J::Null),
            options_obj
                .get("DEFAULT")
                .cloned()
                .unwrap_or(J::Num(theme::NONE as f64)),
        );
    }
    if obj.has("DEFAULT") && obj.len() == 1 {
        return (
            obj.get("DEFAULT").cloned().unwrap(),
            options_obj
                .get("DEFAULT")
                .cloned()
                .unwrap_or(J::Num(theme::NONE as f64)),
        );
    }
    obj.set("__CSS_VALUES__", J::Obj(options_obj.clone()));
    (J::Obj(obj), J::Obj(options_obj))
}

/// Reads a key path as `get()` of plugin-functions.ts does: a missing key is joined with the next one (`red.500` as
/// `red-500`).
fn get(obj: &J, path: &[String]) -> J {
    let mut path: Vec<String> = path.to_vec();
    let mut cur = obj.clone();
    let mut i = 0;
    while i < path.len() {
        let key = path[i].clone();
        let is_object = matches!(cur, J::Obj(_) | J::Arr(_));
        if !is_object || !cur.has_own(&key) {
            if i + 1 >= path.len() {
                return J::Undefined;
            }
            path[i + 1] = format!("{key}-{}", path[i + 1]);
            i += 1;
            continue;
        }
        cur = cur.get(&key);
        i += 1;
    }
    cur
}

fn flag(options: &J, f: u32) -> bool {
    let n = options.to_number();
    n.is_finite() && (n as i64 as u32) & f != 0
}

/// Returns a theme function over the CSS theme and a config's theme, as `createThemeFn` does.
pub fn theme_fn(
    ds: &DesignSystem,
    config: &J,
    resolve: &dyn Fn(J) -> J,
    path: &str,
    default: J,
) -> J {
    let (path, modifier) = match path.rfind('/') {
        Some(i) => (
            path[..i].trim().to_string(),
            Some(path[i + 1..].trim().to_string()),
        ),
        None => (path.to_string(), None),
    };
    let keypath = to_key_path(&path);
    let (css_value, options) = read_from_css(ds, &keypath);
    let found = get(
        if config.is_nullish() {
            &J::Null
        } else {
            config
        },
        &keypath,
    );
    let mut config_value = resolve(if found.is_nullish() { J::Null } else { found });
    if let J::Str(v) = &config_value {
        config_value = J::Str(v.replacen("<alpha-value>", "1", 1));
    }
    let resolved: J = (|| {
        // `typeof cssValue !== 'object'`: a string (null is an object in JavaScript).
        if let J::Str(_) = css_value {
            if matches!(options, J::Num(_)) && flag(&options, theme::DEFAULT) {
                return if config_value.is_nullish() {
                    css_value
                } else {
                    config_value
                };
            }
            return css_value;
        }
        if let J::Obj(cfg) = &config_value {
            let mut copy = cfg.clone();
            let mut css_obj = match &css_value {
                J::Obj(o) => Some(o.clone()),
                J::Arr(_) => None,
                _ => None,
            };
            let config_options = config_value.get("__CSS_VALUES__");
            if css_value.is_nullish() && cfg.has("__CSS_VALUES__") {
                let mut local = JObj::new();
                for k in config_options.keys() {
                    local.set(&k, config_value.get(&k));
                    copy.remove(&k);
                }
                css_obj = Some(local);
            }
            if let Some(css) = css_obj {
                for key in css.keys() {
                    if key == "__CSS_VALUES__" {
                        continue;
                    }
                    let parts: Vec<String> = key.split('-').map(|s| s.to_string()).collect();
                    if flag(&config_options.get(&key), theme::DEFAULT)
                        && !get(&J::Obj(copy.clone()), &parts).is_undefined()
                    {
                        continue;
                    }
                    copy.set(
                        &unescape(&key),
                        css.get(&key).cloned().unwrap_or(J::Undefined),
                    );
                }
            }
            return J::Obj(copy);
        }
        if let (J::Arr(css), J::Arr(opts), J::Arr(cfg)) = (&css_value, &options, &config_value) {
            let mut base = css.first().cloned().unwrap_or(J::Undefined);
            let mut extra = css.get(1).cloned().unwrap_or(J::Undefined);
            if flag(&opts[0], theme::DEFAULT) {
                let b = cfg.first().cloned().unwrap_or(J::Undefined);
                if !b.is_nullish() {
                    base = b;
                }
            }
            if let J::Obj(e) = &mut extra {
                for key in e.keys() {
                    if flag(
                        &opts.get(1).cloned().unwrap_or(J::Undefined).get(&key),
                        theme::DEFAULT,
                    ) {
                        let v = cfg.get(1).cloned().unwrap_or(J::Undefined).get(&key);
                        if !v.is_nullish() {
                            e.set(&key, v);
                        }
                    }
                }
            }
            return J::Arr(vec![base, extra]);
        }
        if let J::Obj(o) = &css_value
            && o.has("DEFAULT")
        {
            return o.get("DEFAULT").cloned().unwrap();
        }
        if css_value.is_nullish() {
            config_value
        } else {
            css_value
        }
    })();
    let resolved = match (modifier.filter(|m| !m.is_empty()), resolved) {
        (Some(m), J::Str(v)) => J::Str(with_alpha(&v, &m)),
        (_, r) => r,
    };
    if resolved.is_nullish() {
        default
    } else {
        resolved
    }
}

// ------------------------------------------------------------------ merging configs

fn merge_theme_extension(theme_value: &J, extension: &J) -> Option<J> {
    if let J::Arr(t) = theme_value
        && t.first().is_some_and(|f| f.is_plain_object())
    {
        let mut out = t.clone();
        match extension {
            J::Arr(e) => out.extend(e.iter().cloned()),
            other => out.push(other.clone()),
        }
        return Some(J::Arr(out));
    }
    if let J::Arr(e) = extension {
        if e.first().is_some_and(|f| f.is_plain_object()) && theme_value.is_plain_object() {
            let mut out = vec![theme_value.clone()];
            out.extend(e.iter().cloned());
            return Some(J::Arr(out));
        }
        return Some(extension.clone());
    }
    None
}

/// Returns an object's own keys with their values, as `Reflect.ownKeys` gives them.
fn own_entries(v: &J) -> Vec<(String, J)> {
    match v {
        J::Arr(a) => {
            let mut e: Vec<(String, J)> = a
                .iter()
                .enumerate()
                .map(|(i, v)| (i.to_string(), v.clone()))
                .collect();
            e.push(("length".into(), J::Num(a.len() as f64)));
            e
        }
        other => other.entries(),
    }
}

/// Merges `sources` into `target` as `deepMerge` does with `mergeThemeExtension`.
fn deep_merge(target: &mut JObj, sources: &[J]) {
    for source in sources {
        if source.is_nullish() {
            continue;
        }
        for (k, sv) in own_entries(source) {
            let tv = target.get(&k).cloned().unwrap_or(J::Undefined);
            if let Some(merged) = merge_theme_extension(&tv, &sv) {
                target.set(&k, merged);
            } else if !tv.is_plain_object() || !sv.is_plain_object() {
                target.set(&k, sv);
            } else {
                let mut inner = JObj::new();
                deep_merge(&mut inner, &[tv, sv]);
                target.set(&k, J::Obj(inner));
            }
        }
    }
}

pub struct ConfigFile {
    pub path: Option<String>,
    pub base: String,
    pub config: J,
    pub reference: bool,
    pub src: Option<Loc>,
}

#[derive(Clone)]
pub struct PluginWithConfig {
    pub handler: J,
    pub reference: bool,
    pub src: Option<Loc>,
}

#[derive(Clone)]
pub struct ContentFile {
    pub base: String,
    pub pattern: Option<String>,
    pub raw: J,
}

pub struct ResolvedConfig {
    pub blocklist: Vec<String>,
    pub prefix: String,
    pub important: J,
    pub dark_mode: J,
    pub theme: Rc<RefCell<JObj>>,
    pub plugins: Vec<PluginWithConfig>,
    pub content: Vec<ContentFile>,
}

impl ResolvedConfig {
    /// Returns the config as JavaScript sees it (`config()` of the plugin API).
    pub fn to_j(&self) -> J {
        let mut o = JObj::new();
        o.set(
            "blocklist",
            J::Arr(self.blocklist.iter().map(J::str).collect()),
        );
        o.set("future", J::Obj(JObj::new()));
        o.set("experimental", J::Obj(JObj::new()));
        o.set("prefix", J::str(&self.prefix));
        o.set("important", self.important.clone());
        o.set("darkMode", self.dark_mode.clone());
        o.set("theme", J::Obj(self.theme.borrow().clone()));
        o.set(
            "plugins",
            J::Arr(self.plugins.iter().map(|p| p.handler.clone()).collect()),
        );
        let files: Vec<J> = self
            .content
            .iter()
            .map(|f| match &f.pattern {
                Some(p) => J::Obj(
                    JObj::new()
                        .with("base", J::str(&f.base))
                        .with("pattern", J::str(p)),
                ),
                None => f.raw.clone(),
            })
            .collect();
        o.set("content", J::Obj(JObj::new().with("files", J::Arr(files))));
        J::Obj(o)
    }
}

struct Ctx {
    configs: Vec<J>,
    plugins: Vec<(J, Option<J>, bool, Option<Loc>)>,
    content: Vec<ContentFile>,
}

fn extract_configs(ctx: &mut Ctx, file: &ConfigFile) -> Result<(), String> {
    let config = &file.config;
    let mut plugins: Vec<(J, Option<J>, bool, Option<Loc>)> = Vec::new();
    for plugin in config.get("plugins").as_arr().cloned().unwrap_or_default() {
        if plugin.has_key("__isOptionsFunction") {
            let made = plugin.call(&[])?;
            let config = made.get("config");
            plugins.push((
                made.get("handler"),
                (!config.is_nullish()).then_some(config),
                file.reference,
                file.src.clone(),
            ));
        } else if plugin.has_key("handler") {
            let config = plugin.get("config");
            plugins.push((
                plugin.get("handler"),
                (!config.is_nullish()).then_some(config),
                file.reference,
                file.src.clone(),
            ));
        } else {
            plugins.push((plugin, None, file.reference, file.src.clone()));
        }
    }
    let presets = config.get("presets");
    if let J::Arr(p) = &presets {
        if p.is_empty() {
            return Err("Error in the config file/plugin/preset. An empty preset (`preset: []`) is not currently supported.".into());
        }
        for preset in p {
            extract_configs(
                ctx,
                &ConfigFile {
                    path: file.path.clone(),
                    base: file.base.clone(),
                    config: preset.clone(),
                    reference: file.reference,
                    src: file.src.clone(),
                },
            )?;
        }
    }
    for plugin in plugins {
        ctx.plugins.push(plugin.clone());
        if let Some(config) = plugin.1 {
            extract_configs(
                ctx,
                &ConfigFile {
                    path: file.path.clone(),
                    base: file.base.clone(),
                    config,
                    reference: plugin.2,
                    src: plugin.3.or(file.src.clone()),
                },
            )?;
        }
    }
    let content = config.get("content");
    let files = match &content {
        J::Arr(a) => a.clone(),
        J::Undefined | J::Null => Vec::new(),
        other => other.get("files").as_arr().cloned().unwrap_or_default(),
    };
    for f in files {
        if f.is_object_like() {
            ctx.content.push(ContentFile {
                base: f.get("base").as_str().unwrap_or("").to_string(),
                pattern: f.get("pattern").as_str().map(str::to_string),
                raw: f.clone(),
            });
        } else {
            ctx.content.push(ContentFile {
                base: file.base.clone(),
                pattern: Some(f.to_js_string()),
                raw: f.clone(),
            });
        }
    }
    ctx.configs.push(config.clone());
    Ok(())
}

/// Returns the theme function a config's functions get: `theme(path, default)`, with `.theme` and `.colors` on it.
fn config_theme_fn(ds: *const DesignSystem, theme: Rc<RefCell<JObj>>) -> J {
    let make = move || -> J {
        let theme = theme.clone();
        native(move |_, args| {
            // SAFETY: the design system outlives the config resolution that calls this.
            let ds = unsafe { &*ds };
            let path = arg(args, 0).to_js_string();
            let config = J::Obj(theme.borrow().clone());
            let resolve = |v: J| resolve_value(v, &config_theme_fn(ds, theme.clone()));
            Ok(theme_fn(ds, &config, &resolve, &path, arg(args, 1)))
        })
    };
    let f = make();
    let props = JObj::new()
        .with("theme", make())
        .with("colors", super::colors::colors());
    let J::Fn(inner) = f else { unreachable!() };
    J::Fn(Rc::new(super::js::Function {
        call: inner.call.clone(),
        props,
        origin: None,
    }))
}

/// Resolves a config value as `resolveValue` of resolve-config.ts does: a function is called with the theme function.
fn resolve_value(value: J, theme: &J) -> J {
    match &value {
        J::Fn(_) => {
            let r = value
                .call(std::slice::from_ref(theme))
                .unwrap_or(J::Undefined);
            if r.is_nullish() { J::Null } else { r }
        }
        J::Undefined => J::Null,
        _ => value,
    }
}

pub fn resolve_config(
    ds: &DesignSystem,
    files: &[ConfigFile],
) -> Result<(ResolvedConfig, Vec<String>), String> {
    let mut ctx = Ctx {
        configs: Vec::new(),
        plugins: Vec::new(),
        content: Vec::new(),
    };
    for f in files {
        extract_configs(&mut ctx, f)?;
    }
    let mut result = ResolvedConfig {
        blocklist: Vec::new(),
        prefix: String::new(),
        important: J::Bool(false),
        dark_mode: J::Null,
        theme: Rc::new(RefCell::new(JObj::new())),
        plugins: Vec::new(),
        content: Vec::new(),
    };
    for config in &ctx.configs {
        if config.has_key("darkMode") && !config.get("darkMode").is_undefined() {
            result.dark_mode = match config.get("darkMode") {
                J::Undefined => J::Null,
                v => v,
            };
        }
        if config.has_key("prefix") && !config.get("prefix").is_undefined() {
            result.prefix = match config.get("prefix") {
                J::Null => String::new(),
                v => v.to_js_string(),
            };
        }
        if config.has_key("blocklist") && !config.get("blocklist").is_undefined() {
            result.blocklist = config
                .get("blocklist")
                .as_arr()
                .map(|a| a.iter().map(|v| v.to_js_string()).collect())
                .unwrap_or_default();
        }
        if config.has_key("important") && !config.get("important").is_undefined() {
            result.important = match config.get("important") {
                J::Null => J::Bool(false),
                v => v,
            };
        }
    }

    // mergeTheme
    let mut replaced = Vec::new();
    let theme = result.theme.clone();
    let mut extend: indexmap::IndexMap<String, Vec<J>> = indexmap::IndexMap::new();
    for config in &ctx.configs {
        let t = config.get("theme");
        let e = t.get("extend");
        for k in t.keys() {
            if k != "extend" && !replaced.contains(&k) {
                replaced.push(k.clone());
            }
        }
        for (k, v) in t.entries() {
            theme.borrow_mut().set(&k, v);
        }
        for (k, v) in e.entries() {
            extend.entry(k).or_default().push(v);
        }
    }
    theme.borrow_mut().remove("extend");
    let theme_arg = config_theme_fn(ds, theme.clone());
    for (key, extensions) in extend {
        let mut values = vec![theme.borrow().get(&key).cloned().unwrap_or(J::Undefined)];
        values.extend(extensions);
        theme.borrow_mut().set(
            &key,
            native(move |_, args| {
                let t = arg(args, 0);
                let resolved: Vec<J> = values
                    .iter()
                    .map(|v| resolve_value(v.clone(), &t))
                    .collect();
                let mut out = JObj::new();
                deep_merge(&mut out, &resolved);
                Ok(J::Obj(out))
            }),
        );
    }
    let keys = theme.borrow().keys();
    for key in keys {
        let v = theme.borrow().get(&key).cloned().unwrap_or(J::Undefined);
        let r = resolve_value(v, &theme_arg);
        theme.borrow_mut().set(&key, r);
    }
    let screens_value = theme.borrow().get("screens").cloned();
    if let Some(J::Obj(screens)) = screens_value {
        let mut screens = screens;
        for key in screens.keys() {
            let screen = screens.get(&key).cloned().unwrap_or(J::Undefined);
            if !screen.truthy() || !matches!(screen, J::Obj(_) | J::Arr(_)) {
                continue;
            }
            if screen.has_key("raw") || screen.has_key("max") || !screen.has_key("min") {
                continue;
            }
            screens.set(&key, screen.get("min"));
        }
        theme.borrow_mut().set("screens", J::Obj(screens));
    }
    result.plugins = ctx
        .plugins
        .into_iter()
        .map(|(handler, _, reference, src)| PluginWithConfig {
            handler,
            reference,
            src,
        })
        .collect();
    result.content = ctx.content;
    Ok((result, replaced))
}

/// Returns the compat config: the v3 default theme, its namespaces filled from the CSS theme.
fn compat_config(ds: &DesignSystem) -> J {
    let mut theme = match super::default_theme::default_theme() {
        J::Obj(o) => o,
        _ => JObj::new(),
    };
    let from = |ns: &'static str| {
        native(move |_, args| {
            let t = arg(args, 0).get("theme");
            Ok(obj(vec![P::Spread(
                t.call(&[J::str(ns), J::Obj(JObj::new())])?,
            )]))
        })
    };
    theme.set(
        "colors",
        native(|_, args| {
            arg(args, 0)
                .get("theme")
                .call(&[J::str("color"), J::Obj(JObj::new())])
        }),
    );
    let duration = ds
        .theme
        .get(&["--default-transition-duration"])
        .map(J::Str)
        .unwrap_or(J::Null);
    let timing = ds
        .theme
        .get(&["--default-transition-timing-function"])
        .map(J::Str)
        .unwrap_or(J::Null);
    let extend = JObj::new()
        .with("fontSize", from("text"))
        .with("boxShadow", from("shadow"))
        .with("animation", from("animate"))
        .with("aspectRatio", from("aspect"))
        .with("borderRadius", from("radius"))
        .with("screens", from("breakpoint"))
        .with("letterSpacing", from("tracking"))
        .with("lineHeight", from("leading"))
        .with(
            "transitionDuration",
            J::Obj(JObj::new().with("DEFAULT", duration)),
        )
        .with(
            "transitionTimingFunction",
            J::Obj(JObj::new().with("DEFAULT", timing)),
        )
        .with("maxWidth", from("container"));
    theme.set("extend", J::Obj(extend));
    J::Obj(JObj::new().with("theme", J::Obj(theme)))
}

fn dark_mode_plugin() -> J {
    native(|_, args| {
        let api = arg(args, 0);
        let dark_mode = api.get("config").call(&[J::str("darkMode"), J::Null])?;
        let (mut mode, mut selector) = match &dark_mode {
            J::Arr(a) => (
                a.first().cloned().unwrap_or(J::Undefined),
                a.get(1).cloned().unwrap_or(J::Undefined),
            ),
            other => (other.clone(), J::Undefined),
        };
        if selector.is_undefined() {
            selector = J::str(".dark");
        }
        if mode.as_str() == Some("variant") {
            let formats = match &selector {
                J::Arr(_) | J::Fn(_) => selector.clone(),
                J::Str(s) => J::Arr(vec![J::str(s)]),
                _ => J::Undefined,
            };
            if let J::Arr(list) = &formats {
                for format in list {
                    let f = format.to_js_string();
                    if f == ".dark" {
                        mode = J::Bool(false);
                        eprintln!(
                            "When using `variant` for `darkMode`, you must provide a selector.\nExample: `darkMode: [\"variant\", \".your-selector &\"]`"
                        );
                    } else if !f.contains('&') {
                        mode = J::Bool(false);
                        eprintln!(
                            "When using `variant` for `darkMode`, your selector must contain `&`.\nExample `darkMode: [\"variant\", \".your-selector &\"]`"
                        );
                    }
                }
            }
            selector = formats;
        }
        let add = api.get("addVariant");
        let sel = selector.to_js_string();
        match mode.as_str() {
            Some("selector") => {
                add.call(&[J::str("dark"), J::str(format!("&:where({sel}, {sel} *)"))])?;
            }
            Some("media") => {
                add.call(&[
                    J::str("dark"),
                    J::str("@media (prefers-color-scheme: dark)"),
                ])?;
            }
            Some("variant") => {
                add.call(&[J::str("dark"), selector])?;
            }
            Some("class") => {
                add.call(&[J::str("dark"), J::str(format!("&:is({sel} *)"))])?;
            }
            _ => {}
        }
        Ok(J::Undefined)
    })
}

/// Returns the theme `resolveConfig` makes of the compat config: what dot paths read when no config or plugin is used.
pub fn resolved_config_theme(ds: &DesignSystem) -> J {
    let files = vec![
        ConfigFile {
            path: None,
            base: String::new(),
            config: compat_config(ds),
            reference: true,
            src: None,
        },
        ConfigFile {
            path: None,
            base: String::new(),
            config: J::Obj(JObj::new().with("plugins", J::Arr(vec![dark_mode_plugin()]))),
            reference: true,
            src: None,
        },
    ];
    match resolve_config(ds, &files) {
        Ok((r, _)) => J::Obj(r.theme.borrow().clone()),
        Err(_) => J::Obj(JObj::new()),
    }
}

/// Resolves a theme value by dot path, as `designSystem.resolveThemeValue` does once upgraded for them.
pub fn resolve_theme_value(ds: &DesignSystem, path: &str) -> Option<String> {
    let config = ds.compat_theme(|| resolved_config_theme(ds));
    let value = theme_fn(ds, &config, &|v| v, path, J::Undefined);
    match value {
        J::Arr(a) if a.len() == 2 => Some(a[0].to_js_string()),
        J::Arr(a) => Some(
            a.iter()
                .map(|v| v.to_js_string())
                .collect::<Vec<_>>()
                .join(", "),
        ),
        J::Obj(o) if o.has("DEFAULT") => o.get("DEFAULT").map(|d| d.to_js_string()),
        J::Str(s) => Some(s),
        _ => None,
    }
}

// ------------------------------------------------------------------ configs into the design system

fn is_valid_theme_primitive(v: &J) -> bool {
    matches!(v, J::Str(_) | J::Num(_))
}

fn is_valid_theme_tuple(v: &J) -> bool {
    let J::Arr(a) = v else { return false };
    if a.len() != 2 || !is_valid_theme_primitive(&a[0]) {
        return false;
    }
    let J::Obj(o) = &a[1] else { return false };
    o.entries().iter().all(|(_, v)| is_valid_theme_primitive(v))
}

/// Returns the theme's primitive values by key path, as `themeableValues` does.
fn themeable_values(theme: &JObj) -> Vec<(Vec<String>, J)> {
    let mut out = Vec::new();
    fn walk(obj: &J, path: &[String], out: &mut Vec<(Vec<String>, J)>) {
        for (key, value) in own_entries(obj) {
            if value.is_nullish() {
                continue;
            }
            let mut key_path = path.to_vec();
            key_path.push(key);
            if is_valid_theme_primitive(&value) {
                out.push((key_path, value));
                continue;
            }
            if is_valid_theme_tuple(&value) {
                let J::Arr(a) = &value else { unreachable!() };
                out.push((key_path.clone(), a[0].clone()));
                for (k, v) in own_entries(&a[1]) {
                    let mut p = key_path.clone();
                    p.push(format!("-{k}"));
                    out.push((p, v));
                }
                continue;
            }
            if let J::Arr(a) = &value
                && a.iter().all(|v| matches!(v, J::Str(_)))
            {
                if key_path[0] == "fontSize" {
                    out.push((key_path.clone(), a.first().cloned().unwrap_or(J::Undefined)));
                    if a.len() >= 2 {
                        let mut p = key_path.clone();
                        p.push("-line-height".into());
                        out.push((p, a[1].clone()));
                    }
                } else {
                    out.push((
                        key_path,
                        J::str(
                            a.iter()
                                .map(|v| v.to_js_string())
                                .collect::<Vec<_>>()
                                .join(", "),
                        ),
                    ));
                }
                continue;
            }
            if !matches!(value, J::Arr(_) | J::Obj(_)) {
                continue;
            }
            walk(&value, &key_path, out);
        }
    }
    walk(&J::Obj(theme.clone()), &[], &mut out);
    out
}

/// Resolves a theme value as `resolveThemeValue` of apply-config-to-theme.ts does.
fn theme_value_of(value: &J, sub: Option<&str>) -> Option<String> {
    match value {
        J::Arr(a) if a.len() == 2 && a[1].is_object_like() => match sub {
            Some(s) => {
                let v = a[1].get(s);
                (!v.is_nullish()).then(|| v.to_js_string())
            }
            None => Some(a[0].to_js_string()),
        },
        J::Arr(a) if sub.is_none() => Some(
            a.iter()
                .map(|v| v.to_js_string())
                .collect::<Vec<_>>()
                .join(", "),
        ),
        J::Str(s) if sub.is_none() => Some(s.clone()),
        _ => None,
    }
}

pub fn apply_config_to_theme(ds: &mut DesignSystem, theme: &JObj, replaced: &[String]) {
    for key in replaced {
        let Some(name) = key_path_to_css_property(std::slice::from_ref(key)) else {
            continue;
        };
        ds.theme
            .clear_namespace(&format!("--{name}"), theme::DEFAULT);
    }
    for (path, value) in themeable_values(theme) {
        let mut value = value;
        if let J::Str(s) = &value {
            value = J::Str(s.replace("<alpha-value>", "1"));
        }
        if path[0] == "opacity" {
            let n = match &value {
                J::Str(s) => super::utils::js_parse_float(s),
                J::Num(n) => *n,
                _ => f64::NAN,
            };
            if (0.0..=1.0).contains(&n) {
                value = J::Str(format!("{}%", super::utils::js_num_str(n * 100.0)));
            }
        }
        let Some(name) = key_path_to_css_property(&path) else {
            continue;
        };
        let _ = ds.theme.add(
            &format!("--{name}"),
            &value.to_js_string(),
            theme::INLINE | theme::REFERENCE | theme::DEFAULT,
            None,
        );
    }
    if theme.has("fontFamily") {
        let options = theme::INLINE | theme::DEFAULT;
        let family = theme.get("fontFamily").cloned().unwrap_or(J::Undefined);
        for (which, prefix) in [("sans", "default"), ("mono", "default-mono")] {
            let v = family.get(which);
            if let Some(f) = theme_value_of(&v, None).filter(|f| !f.is_empty())
                && ds.theme.has_default(&format!("--font-{which}"))
            {
                let _ = ds
                    .theme
                    .add(&format!("--{prefix}-font-family"), &f, options, None);
                let fs = theme_value_of(&v, Some("fontFeatureSettings"))
                    .unwrap_or_else(|| "normal".into());
                let _ = ds.theme.add(
                    &format!("--{prefix}-font-feature-settings"),
                    &fs,
                    options,
                    None,
                );
                let fv = theme_value_of(&v, Some("fontVariationSettings"))
                    .unwrap_or_else(|| "normal".into());
                let _ = ds.theme.add(
                    &format!("--{prefix}-font-variation-settings"),
                    &fv,
                    options,
                    None,
                );
            }
        }
    }
}

pub fn apply_keyframes_to_theme(ds: &mut DesignSystem, theme: &JObj) {
    if let Some(keyframes) = theme.get("keyframes") {
        for (name, frames) in keyframes.entries() {
            ds.theme.add_keyframes(at_rule(
                "@keyframes",
                name,
                super::plugin_api::object_to_ast(&frames),
            ));
        }
    }
}

/// Registers `theme.aria`, `theme.supports` and `theme.data` as names for those variants' values.
pub fn register_theme_variant_overrides(ds: &mut DesignSystem, theme: &JObj) {
    for (key, variant) in [("aria", "aria"), ("supports", "supports"), ("data", "data")] {
        let Some(values) = theme.get(key).cloned() else {
            continue;
        };
        if values.keys().is_empty() {
            continue;
        }
        let Some(core) = ds.variants.get(variant).cloned() else {
            continue;
        };
        let apply = core.apply.clone();
        ds.variants.functional(
            variant,
            Rc::new(move |r, v, ds| {
                if let super::candidate::Variant::Functional {
                    root,
                    value: Some(val),
                    modifier,
                } = v
                    && !val.arbitrary
                    && values.has_own(&val.value)
                {
                    let replaced = super::candidate::Variant::Functional {
                        root: root.clone(),
                        modifier: modifier.clone(),
                        value: Some(super::candidate::VValue {
                            arbitrary: true,
                            value: values.get(&val.value).to_js_string(),
                        }),
                    };
                    return apply(r, &replaced, ds);
                }
                apply(r, v, ds)
            }),
            Some(core.compounds),
        );
    }
}

fn build_media_query(values: &J) -> String {
    let list: Vec<J> = match values {
        J::Arr(a) => a.clone(),
        other => vec![other.clone()],
    };
    list.iter()
        .filter_map(|value| {
            let screen = match value {
                J::Str(s) => J::Obj(JObj::new().with("min", J::str(s))),
                v if v.truthy() && v.is_object_like() => v.clone(),
                _ => return None,
            };
            if screen.has_key("raw") {
                return Some(screen.get("raw").to_js_string());
            }
            let mut query = String::new();
            if !screen.get("max").is_undefined() {
                query.push_str(&format!("{} >= ", screen.get("max").to_js_string()));
            }
            query.push_str("width");
            if !screen.get("min").is_undefined() {
                query.push_str(&format!(" >= {}", screen.get("min").to_js_string()));
            }
            Some(format!("({query})"))
        })
        .filter(|q| !q.is_empty())
        .collect::<Vec<_>>()
        .join(", ")
}

pub fn register_screens_config(ds: &mut DesignSystem, theme: &JObj) {
    let screens = theme
        .get("screens")
        .cloned()
        .filter(|s| s.truthy())
        .unwrap_or(J::Obj(JObj::new()));
    let core_order = ds.variants.get("min").map(|v| v.order).unwrap_or(0);
    let mut additional: Vec<(String, String)> = Vec::new();
    for (name, value) in screens.entries() {
        let core = ds.variants.has(&name);
        let css_value = ds.theme.resolve_value(Some(&name), &["--breakpoint"]);
        if core
            && css_value.is_some_and(|v| !v.is_empty())
            && !ds.theme.has_default(&format!("--breakpoint-{name}"))
        {
            continue;
        }
        let defer = !matches!(value, J::Str(_));
        let query = build_media_query(&value);
        if defer {
            additional.push((name, query));
        } else {
            insert_screen(ds, &name, query, core_order);
        }
    }
    if additional.is_empty() {
        return;
    }
    let n = additional.len() as u32;
    for (_, v) in ds.variants.variants.iter_mut() {
        if v.order > core_order {
            v.order += n;
        }
    }
    let fns: Vec<(u32, super::variants::CompareFn)> = ds.variants.compare_fns.drain().collect();
    for (key, f) in fns {
        ds.variants
            .compare_fns
            .insert(if key > core_order { key + n } else { key }, f);
    }
    for (index, (name, query)) in additional.into_iter().enumerate() {
        insert_screen(ds, &name, query, core_order + index as u32 + 1);
    }
}

fn insert_screen(ds: &mut DesignSystem, name: &str, query: String, order: u32) {
    ds.variants.static_(
        name,
        Rc::new(move |r, _, _| {
            let nodes = super::variants::take_nodes(r);
            *super::variants::nodes_of(r) = vec![at_rule("@media", query.clone(), nodes)];
            Some(())
        }),
        None,
        Some(order),
    );
}

pub fn register_container_compat(ds: &mut DesignSystem, theme: &JObj) {
    let container = theme
        .get("container")
        .cloned()
        .filter(|c| c.truthy())
        .unwrap_or(J::Obj(JObj::new()));
    if !container.is_plain_object() {
        return;
    }
    let rules = container_rules(&container, ds);
    if rules.is_empty() {
        return;
    }
    ds.utilities.static_(
        "container",
        Rc::new(move |_, _| {
            let mut nodes = rules.clone();
            crate::css::fresh_ids(&mut nodes);
            super::utilities::Out::Nodes(nodes)
        }),
    );
}

fn container_rules(container: &J, ds: &DesignSystem) -> Vec<Node> {
    let center = container.get("center");
    let padding = container.get("padding");
    let screens = container.get("screens");
    let mut rules = Vec::new();
    let mut overwrites: Option<indexmap::IndexMap<String, Node>> = None;
    if center.truthy() {
        rules.push(decl("margin-inline", "auto"));
    }
    if matches!(padding, J::Str(_)) || (padding.is_plain_object() && padding.has_key("DEFAULT")) {
        let p = if let J::Str(s) = &padding {
            s.clone()
        } else {
            padding.get("DEFAULT").to_js_string()
        };
        rules.push(decl("padding-inline", p));
    }
    if screens.is_object_like() && !screens.is_nullish() {
        let mut map = indexmap::IndexMap::new();
        let mut breakpoints: Vec<(Option<String>, String)> =
            ds.theme.namespace("--breakpoint").into_iter().collect();
        breakpoints.sort_by(|a, z| compare_breakpoints(&a.1, &z.1, true).cmp(&0));
        if let Some((key, _)) = breakpoints.first() {
            let key = key.clone().unwrap_or_else(|| "null".into());
            rules.push(at_rule(
                "@media",
                format!("(width >= --theme(--breakpoint-{key}))"),
                vec![decl("max-width", "none")],
            ));
        }
        for (key, value) in screens.entries() {
            let value = if value.is_object_like() {
                if value.has_key("min") {
                    value.get("min")
                } else {
                    continue;
                }
            } else {
                value
            };
            let v = value.to_js_string();
            map.insert(
                key,
                at_rule(
                    "@media",
                    format!("(width >= {v})"),
                    vec![decl("max-width", v.clone())],
                ),
            );
        }
        overwrites = Some(map);
    }
    if padding.is_plain_object() {
        let mut breakpoints: Vec<(String, String, J)> = padding
            .entries()
            .into_iter()
            .filter(|(k, _)| k != "DEFAULT")
            .map(|(k, v)| {
                let bp = ds
                    .theme
                    .resolve_value(Some(&k), &["--breakpoint"])
                    .unwrap_or_default();
                (k, bp, v)
            })
            .collect();
        breakpoints.sort_by(|a, z| compare_breakpoints(&a.1, &z.1, true).cmp(&0));
        for (key, _, value) in breakpoints {
            match &mut overwrites {
                Some(map) => {
                    if let Some(Node::AtRule { nodes, .. }) = map.get_mut(&key) {
                        nodes.push(decl("padding-inline", value.to_js_string()));
                    }
                }
                None => rules.push(at_rule(
                    "@media",
                    format!("(width >= theme(--breakpoint-{key}))"),
                    vec![decl("padding-inline", value.to_js_string())],
                )),
            }
        }
    }
    if let Some(map) = overwrites {
        rules.extend(map.into_values());
    }
    rules
}

// ------------------------------------------------------------------ @plugin and @config

/// A `@plugin` as read from the stylesheet: its path, where it was, its options.
pub struct PluginPath {
    pub id: String,
    pub base: String,
    pub reference: bool,
    pub src: Option<Loc>,
    pub options: Option<J>,
}

pub struct ConfigPath {
    pub id: String,
    pub base: String,
    pub reference: bool,
    pub src: Option<Loc>,
}

/// A plugin as an `@plugin` gives it: its path, the folder it resolves from, the plugin itself, its options,
/// whether it came in by reference, and where it was written.
pub type PluginEntry = (String, String, J, Option<J>, bool, Option<Loc>);

/// Reads configs and plugins, runs the plugins and applies their configs, as `upgradeToFullPluginSupport` does.
pub fn upgrade(
    ds: &mut DesignSystem,
    base: &str,
    ast: &mut Vec<Node>,
    sources: &mut Vec<super::Source>,
    configs: Vec<ConfigFile>,
    plugins: Vec<PluginEntry>,
) -> Result<u32, String> {
    let mut features = 0u32;
    let mut plugin_configs = Vec::new();
    for (path, plugin_base, plugin, options, reference, src) in plugins {
        let config = match options {
            None => J::Obj(JObj::new().with("plugins", J::Arr(vec![plugin]))),
            Some(options) => {
                if !plugin.has_key("__isOptionsFunction") {
                    return Err(format!("The plugin \"{path}\" does not accept options"));
                }
                let made = plugin.call(&[options])?;
                J::Obj(JObj::new().with("plugins", J::Arr(vec![made])))
            }
        };
        plugin_configs.push(ConfigFile {
            path: Some(path),
            base: plugin_base,
            config,
            reference,
            src,
        });
    }
    let mut user: Vec<ConfigFile> = plugin_configs;
    user.extend(configs);

    let mut all = vec![ConfigFile {
        path: None,
        base: base.to_string(),
        config: compat_config(ds),
        reference: true,
        src: None,
    }];
    for c in &user {
        all.push(ConfigFile {
            path: c.path.clone(),
            base: c.base.clone(),
            config: c.config.clone(),
            reference: c.reference,
            src: c.src.clone(),
        });
    }
    all.push(ConfigFile {
        path: None,
        base: base.to_string(),
        config: J::Obj(JObj::new().with("plugins", J::Arr(vec![dark_mode_plugin()]))),
        reference: true,
        src: None,
    });
    let (resolved, _) = resolve_config(ds, &all)?;
    let (resolved_user, replaced) = resolve_config(ds, &user)?;
    let resolved = Rc::new(resolved);

    // Dot paths read the full config from now on.
    ds.set_compat_theme(J::Obj(resolved.theme.borrow().clone()));

    let ds_ptr: *mut DesignSystem = ds;
    let ast_ptr: *mut Vec<Node> = ast;
    let features_cell = Rc::new(std::cell::Cell::new(0u32));
    for plugin in &resolved.plugins {
        let api = super::plugin_api::build(
            ds_ptr,
            ast_ptr,
            resolved.clone(),
            features_cell.clone(),
            plugin.reference,
            plugin.src.clone(),
        );
        plugin.handler.call(&[api])?;
    }
    features |= features_cell.get();

    let theme = resolved_user.theme.borrow().clone();
    apply_config_to_theme(ds, &theme, &replaced);
    apply_keyframes_to_theme(ds, &theme);
    register_theme_variant_overrides(ds, &theme);
    register_screens_config(ds, &theme);
    register_container_compat(ds, &theme);

    if ds.theme.prefix.is_none() && !resolved.prefix.is_empty() {
        let mut prefix = resolved.prefix.clone();
        if prefix.ends_with('-') {
            prefix.pop();
            eprintln!(
                "The prefix \"{prefix}\" is invalid. Prefixes must be lowercase ASCII letters (a-z) only and is written as a variant before all utilities. We have fixed up the prefix for you. Remove the trailing `-` to silence this warning."
            );
        }
        if prefix.is_empty() || !prefix.bytes().all(|c| c.is_ascii_lowercase()) {
            return Err(format!(
                "The prefix \"{prefix}\" is invalid. Prefixes must be lowercase ASCII letters (a-z) only."
            ));
        }
        ds.theme.prefix = Some(prefix);
    }
    if !ds.important && matches!(resolved.important, J::Bool(true)) {
        ds.important = true;
    }
    if let J::Str(wrapping) = &resolved.important {
        let wrapping = wrapping.clone();
        crate::css::walk(ast, &mut |node, path| {
            let Node::Context { context, .. } = node else {
                return crate::css::Walk::Continue;
            };
            if !context.utilities {
                return crate::css::Walk::Continue;
            }
            if let Some(Node::Rule { selector, .. }) = crate::css::parent_of(path)
                && *selector == wrapping
            {
                return crate::css::Walk::Stop;
            }
            let inner = node.clone();
            crate::css::Walk::ReplaceStop(vec![crate::css::rule(wrapping.clone(), vec![inner])])
        });
    }
    for c in &resolved.blocklist {
        ds.invalid_candidates.borrow_mut().insert(c.clone());
    }
    for file in &resolved.content {
        if file.pattern.is_none() {
            return Err(format!(
                "Error in the config file/plugin/preset. The `content` key contains a `raw` entry:\n\n{}\n\nThis feature is not currently supported.",
                file.raw.to_js_string()
            ));
        }
        let mut pattern = file.pattern.clone().unwrap();
        let mut negated = false;
        if let Some(rest) = pattern.strip_prefix('!') {
            negated = true;
            pattern = rest.to_string();
        }
        sources.push(super::Source {
            base: PathBuf::from(&file.base),
            pattern,
            negated,
        });
    }
    Ok(features)
}

/// Parses a `@plugin`'s options into JavaScript values: `null`, booleans, numbers, quoted strings and lists.
pub fn plugin_options(nodes: &[Node]) -> Result<Option<J>, String> {
    let mut options = JObj::new();
    for n in nodes {
        let Node::Decl {
            property, value, ..
        } = n
        else {
            return Err(format!(
                "Unexpected `@plugin` option:\n\n{}\n\n`@plugin` options must be a flat list of declarations.",
                crate::css::to_css(std::slice::from_ref(n))
            ));
        };
        let Some(value) = value else { continue };
        let mut parts = Vec::new();
        for part in segment(value, ',') {
            let part = part.trim();
            let v = if part == "null" {
                J::Null
            } else if part == "true" {
                J::Bool(true)
            } else if part == "false" {
                J::Bool(false)
            } else if !js_number(part).is_nan() {
                J::Num(js_number(part))
            } else if (part.starts_with('"') && part.ends_with('"')
                || part.starts_with('\'') && part.ends_with('\''))
                && part.len() >= 2
            {
                J::str(&part[1..part.len() - 1])
            } else if part.starts_with('{') && part.ends_with('}') {
                return Err(format!(
                    "Unexpected `@plugin` option: Value of declaration `{}` is not supported.\n\nUsing an object as a plugin option is currently only supported in JavaScript configuration files.",
                    crate::css::to_css(std::slice::from_ref(n)).trim()
                ));
            } else {
                J::str(part)
            };
            parts.push(v);
        }
        options.set(
            property,
            if parts.len() == 1 {
                parts.pop().unwrap()
            } else {
                J::Arr(parts)
            },
        );
    }
    Ok(if options.is_empty() {
        None
    } else {
        Some(J::Obj(options))
    })
}

/// Returns the arguments object a JavaScript callback is given, kept here for the plugin API.
pub fn native_object(props: JObj) -> J {
    native_with(props, |_, _| Ok(J::Undefined))
}
