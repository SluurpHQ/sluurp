//! A [`JsHost`] on QuickJS: `@plugin` and `@config` modules run inside the process, as Tailwind's CLI runs them in
//! Node.
//!
//! Modules are found as Node finds them (relative files, then packages in `node_modules` by their `exports`, `main`
//! or `index.js`), and may be CommonJS or ES modules. `tailwindcss/plugin`, `tailwindcss/colors` and
//! `tailwindcss/defaultTheme` are built in, and so are the official plugins, which run natively.
//!
//! Values cross as [`J`]: a function from either side stays callable from the other. A JavaScript function called
//! from Rust while JavaScript is already running (a plugin calling `matchUtilities`, whose `values` call back) runs
//! in the context that is open rather than opening another.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::rc::Rc;

use rquickjs::function::{Args, Rest, This};
use rquickjs::loader::{ImportAttributes, Loader, Resolver};
use rquickjs::{Context, Ctx, Function, Module as JsModule, Object, Persistent, Runtime, Value, qjs};

use super::js::{self, J, JObj, JsHost, Module};
use super::plugins;

thread_local! {
    /// The context open on this thread, while JavaScript runs: a call back into JavaScript uses it.
    static OPEN: Cell<Option<NonNull<qjs::JSContext>>> = const { Cell::new(None) };
}

/// Runs `@plugin` and `@config` modules on QuickJS.
pub struct QuickJs {
    context: Rc<Context>,
}

/// Where a module name leads.
enum Found {
    /// A module Updraft provides: `tailwindcss/plugin` and the others.
    Builtin(&'static str),
    /// A file.
    File(PathBuf),
}

/// `tailwindcss/plugin`, as Tailwind's `plugin.ts` makes it.
const PLUGIN: &str = r#"(() => {
  function createPlugin(handler, config) {
    return { handler, config };
  }
  createPlugin.withOptions = function (pluginFunction, configFunction = () => ({})) {
    function optionsFunction(options) {
      return { __options: options, handler: pluginFunction(options), config: configFunction(options) };
    }
    optionsFunction.__isOptionsFunction = true;
    optionsFunction.__pluginFunction = pluginFunction;
    optionsFunction.__configFunction = configFunction;
    return optionsFunction;
  };
  createPlugin.default = createPlugin;
  return createPlugin;
})()"#;

/// `require()`, built over the host's own `__updraft_resolve`, `__updraft_builtin` and `__updraft_compile`.
const PRELUDE: &str = r#"(() => {
  const cache = Object.create(null);
  globalThis.__updraft_require = function makeRequire(dir) {
    return function require(id) {
      const found = __updraft_resolve(id, dir);
      if (found.builtin) return __updraft_builtin(found.builtin);
      if (cache[found.path]) return cache[found.path].exports;
      if (found.path.endsWith(".json")) return JSON.parse(__updraft_read(found.path));
      const module = { exports: {} };
      cache[found.path] = module;
      __updraft_compile(found.path)(module.exports, makeRequire(found.dir), module, found.path, found.dir);
      return module.exports;
    };
  };
  globalThis.console = globalThis.console || {
    log: (...a) => __updraft_log(a.map(String).join(" ")),
    warn: (...a) => __updraft_log(a.map(String).join(" ")),
    error: (...a) => __updraft_log(a.map(String).join(" ")),
  };
  globalThis.process = globalThis.process || { env: {} };
})()"#;

impl QuickJs {
    /// Returns a host with a fresh runtime.
    ///
    /// # Errors
    ///
    /// Returns a message when QuickJS cannot start.
    pub fn new() -> Result<QuickJs, String> {
        let runtime = Runtime::new().map_err(|e| e.to_string())?;
        runtime.set_loader(NodeResolver, NodeLoader);
        let context = Rc::new(Context::full(&runtime).map_err(|e| e.to_string())?);
        let host = QuickJs { context };
        host.enter(|ctx| install(ctx, &host.context))?;
        Ok(host)
    }

    /// Runs `f` in the context, the one already open on this thread if JavaScript is running.
    fn enter<R>(&self, f: impl FnOnce(&Ctx) -> Result<R, String>) -> Result<R, String> {
        enter(&self.context, f)
    }
}

/// Runs `f` in `context`, the one already open on this thread if JavaScript is running.
fn enter<R>(context: &Context, f: impl FnOnce(&Ctx) -> Result<R, String>) -> Result<R, String> {
    if let Some(raw) = OPEN.with(Cell::get) {
        // SAFETY: `raw` is the context of a `Context::with` further up this thread's stack, whose lock is held.
        let ctx = unsafe { Ctx::from_raw(raw) };
        return f(&ctx);
    }
    context.with(|ctx| {
        OPEN.with(|o| o.set(Some(ctx.as_raw())));
        let out = f(&ctx);
        OPEN.with(|o| o.set(None));
        out
    })
}

/// Turns a JavaScript exception into its message and stack.
fn describe(ctx: &Ctx, e: rquickjs::Error) -> String {
    if !matches!(e, rquickjs::Error::Exception) {
        return e.to_string();
    }
    let thrown = ctx.catch();
    if let Some(obj) = thrown.as_object() {
        let message: String = obj.get("message").unwrap_or_default();
        let stack: String = obj.get("stack").unwrap_or_default();
        return if stack.is_empty() { message } else { format!("{message}\n{stack}") };
    }
    thrown.as_string().and_then(|s| s.to_string().ok()).unwrap_or_else(|| "JavaScript threw".into())
}

/// Installs the globals `require()` is built over, then the prelude.
fn install<'js>(ctx: &Ctx<'js>, context: &Rc<Context>) -> Result<(), String> {
    let g = ctx.globals();
    let err = |e| describe(ctx, e);
    g.set(
        "__updraft_resolve",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, id: String, dir: String| -> rquickjs::Result<Object<'js>> {
            let out = Object::new(ctx.clone())?;
            match resolve(&id, Path::new(&dir)) {
                Some(Found::Builtin(name)) => out.set("builtin", name)?,
                Some(Found::File(path)) => {
                    out.set("dir", path.parent().map(slash).unwrap_or_default())?;
                    out.set("path", slash(&path))?;
                }
                None => {
                    return Err(rquickjs::Exception::throw_message(&ctx, &format!("Cannot find module '{id}' from '{dir}'")));
                }
            }
            Ok(out)
        })
        .map_err(err)?,
    )
    .map_err(err)?;
    g.set(
        "__updraft_read",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, path: String| -> rquickjs::Result<String> {
            std::fs::read_to_string(&path).map_err(|e| rquickjs::Exception::throw_message(&ctx, &format!("{path}: {e}")))
        })
        .map_err(err)?,
    )
    .map_err(err)?;
    g.set(
        "__updraft_compile",
        Function::new(ctx.clone(), |ctx: Ctx<'js>, path: String| -> rquickjs::Result<Value<'js>> {
            let source = std::fs::read_to_string(&path).map_err(|e| rquickjs::Exception::throw_message(&ctx, &format!("{path}: {e}")))?;
            let wrapped = format!("(function (exports, require, module, __filename, __dirname) {{\n{source}\n}})");
            let mut options = rquickjs::context::EvalOptions::default();
            options.filename = Some(path);
            options.strict = false;
            ctx.eval_with_options(wrapped, options)
        })
        .map_err(err)?,
    )
    .map_err(err)?;
    let shared = context.clone();
    g.set(
        "__updraft_builtin",
        Function::new(ctx.clone(), move |ctx: Ctx<'js>, name: String| -> rquickjs::Result<Value<'js>> {
            builtin(&ctx, &name, &shared)
        })
        .map_err(err)?,
    )
    .map_err(err)?;
    g.set("__updraft_log", Function::new(ctx.clone(), |line: String| eprintln!("{line}")).map_err(err)?).map_err(err)?;
    ctx.eval::<(), _>(PRELUDE).map_err(err)?;
    Ok(())
}

/// Returns a built-in module's exports.
fn builtin<'js>(ctx: &Ctx<'js>, name: &str, context: &Rc<Context>) -> rquickjs::Result<Value<'js>> {
    match name {
        "tailwindcss/plugin" => ctx.eval(PLUGIN),
        "tailwindcss/colors" => Ok(to_js(ctx, &super::colors::colors(), context)),
        "tailwindcss/defaultTheme" => Ok(to_js(ctx, &super::default_theme::default_theme(), context)),
        "@tailwindcss/aspect-ratio" => Ok(to_js(ctx, &plugins::aspect_ratio::plugin(), context)),
        "@tailwindcss/container-queries" => Ok(to_js(ctx, &plugins::container_queries::plugin(), context)),
        "@tailwindcss/forms" => Ok(to_js(ctx, &plugins::forms::plugin(), context)),
        "@tailwindcss/typography" => Ok(to_js(ctx, &plugins::typography::plugin(), context)),
        _ => Err(rquickjs::Exception::throw_message(ctx, &format!("no built-in module {name}"))),
    }
}

/// Writes a path with forward slashes, as module names are compared.
fn slash(p: &Path) -> String {
    p.to_string_lossy().replace('\\', "/")
}

/// Returns the built-in module `id` names, if it is one.
fn builtin_name(id: &str) -> Option<&'static str> {
    // An official plugin by any path to its package (`../node_modules/@tailwindcss/forms`) runs natively.
    if let Some(official) = plugins::package_of(id) {
        return Some(official);
    }
    let id = id.strip_suffix(".js").unwrap_or(id);
    [
        "tailwindcss/plugin",
        "tailwindcss/colors",
        "tailwindcss/defaultTheme",
        "@tailwindcss/aspect-ratio",
        "@tailwindcss/container-queries",
        "@tailwindcss/forms",
        "@tailwindcss/typography",
    ]
    .into_iter()
    .find(|b| *b == id)
}

/// Finds a module as Node does: a built-in, a file (with `.js`, `.cjs`, `.mjs`, `.json` or `/index.js` tried), or a
/// package in the nearest `node_modules` that has it.
fn resolve(id: &str, dir: &Path) -> Option<Found> {
    if let Some(b) = builtin_name(id) {
        return Some(Found::Builtin(b));
    }
    let file = |p: PathBuf| -> Option<PathBuf> {
        if p.is_file() {
            return Some(p);
        }
        for ext in ["js", "cjs", "mjs", "json"] {
            let mut with = p.clone().into_os_string();
            with.push(format!(".{ext}"));
            let with = PathBuf::from(with);
            if with.is_file() {
                return Some(with);
            }
        }
        ["index.js", "index.cjs", "index.mjs"].iter().map(|i| p.join(i)).find(|i| i.is_file())
    };
    if id.starts_with("./") || id.starts_with("../") || Path::new(id).is_absolute() {
        return file(dir.join(id)).map(|p| Found::File(dunce::canonicalize(&p).unwrap_or(p)));
    }
    // A package, and a path in it.
    let n = if id.starts_with('@') { 2 } else { 1 };
    let mut parts = id.splitn(n + 1, '/');
    let name: Vec<&str> = parts.by_ref().take(n).collect();
    let (name, sub) = (name.join("/"), parts.next());
    let mut at = Some(dir);
    while let Some(d) = at {
        let package = d.join("node_modules").join(&name);
        if package.is_dir() {
            let manifest: serde_json::Value = std::fs::read_to_string(package.join("package.json"))
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or_default();
            let key = sub.map_or(".".to_string(), |s| format!("./{s}"));
            let exported = exported(&manifest["exports"], &key);
            let target = match (exported, sub) {
                (Some(e), _) => e,
                (None, Some(s)) => s.to_string(),
                (None, None) => manifest["main"].as_str().unwrap_or("index.js").to_string(),
            };
            if let Some(p) = file(package.join(target.trim_start_matches("./"))) {
                return Some(Found::File(dunce::canonicalize(&p).unwrap_or(p)));
            }
        }
        at = d.parent();
    }
    None
}

/// Returns what a package's `exports` gives for `key`, under the conditions Node uses for `require` and `import`.
fn exported(exports: &serde_json::Value, key: &str) -> Option<String> {
    let entry = match exports {
        serde_json::Value::String(s) if key == "." => return Some(s.clone()),
        serde_json::Value::Object(m) if m.keys().any(|k| k.starts_with('.')) => m.get(key)?,
        serde_json::Value::Object(_) if key == "." => exports,
        _ => return None,
    };
    condition(entry)
}

/// Picks the first condition Node would take: `require`, then `node`, then `import`, then `default`.
fn condition(entry: &serde_json::Value) -> Option<String> {
    match entry {
        serde_json::Value::String(s) => Some(s.clone()),
        serde_json::Value::Object(m) => ["require", "node", "import", "default"].iter().find_map(|k| condition(m.get(*k)?)),
        _ => None,
    }
}

/// Returns whether a file is an ES module, as jiti (which Tailwind loads modules with) decides: by its own syntax,
/// importing or exporting at the top level, whatever its package's `"type"` says; `.mjs` and `.cjs` by their names.
fn is_esm(path: &Path, source: &str) -> bool {
    match path.extension().and_then(|e| e.to_str()) {
        Some("mjs") => return true,
        Some("cjs") | Some("json") => return false,
        _ => {}
    }
    source.lines().any(|l| {
        let l = l.trim_start();
        l.starts_with("import ") || l.starts_with("import{") || l.starts_with("export ") || l.starts_with("export{")
    })
}

/// Resolves the names an ES module imports: a built-in as `updraft:` and its name, else the file's path.
struct NodeResolver;

impl Resolver for NodeResolver {
    fn resolve<'js>(&mut self, _ctx: &Ctx<'js>, base: &str, name: &str, _: Option<ImportAttributes<'js>>) -> rquickjs::Result<String> {
        let dir = Path::new(base).parent().unwrap_or(Path::new("."));
        match resolve(name, dir) {
            Some(Found::Builtin(b)) => Ok(format!("updraft:{b}")),
            Some(Found::File(p)) => Ok(slash(&p)),
            None => Err(rquickjs::Error::new_resolving(base, name)),
        }
    }
}

/// Loads what an ES module imports: a built-in or a CommonJS file as a module whose default export is its
/// `module.exports`, an ES module as it is.
struct NodeLoader;

impl Loader for NodeLoader {
    fn load<'js>(&mut self, ctx: &Ctx<'js>, name: &str, _: Option<ImportAttributes<'js>>) -> rquickjs::Result<JsModule<'js>> {
        let quoted = serde_json::to_string(name).unwrap_or_default();
        if let Some(b) = name.strip_prefix("updraft:") {
            let quoted = serde_json::to_string(b).unwrap_or_default();
            return JsModule::declare(ctx.clone(), name, format!("export default globalThis.__updraft_builtin({quoted});\n"));
        }
        let source = std::fs::read_to_string(name).map_err(|e| rquickjs::Error::new_loading_message(name, e.to_string()))?;
        if is_esm(Path::new(name), &source) {
            return JsModule::declare(ctx.clone(), name, source);
        }
        let dir = serde_json::to_string(&Path::new(name).parent().map(slash).unwrap_or_default()).unwrap_or_default();
        JsModule::declare(ctx.clone(), name, format!("export default globalThis.__updraft_require({dir})({quoted});\n"))
    }
}

impl JsHost for QuickJs {
    fn load_module(&self, id: &str, base: &Path, hint: &str) -> Result<Module, String> {
        let found = resolve(id, base).ok_or_else(|| format!("Can't resolve '{id}' in '{}'", base.display()))?;
        let path = match &found {
            Found::Builtin(_) => base.join(id),
            Found::File(p) => p.clone(),
        };
        let export = self.enter(|ctx| {
            let value: Value = match &found {
                Found::Builtin(b) => builtin(ctx, b, &self.context).map_err(|e| describe(ctx, e))?,
                Found::File(p) => {
                    let source = std::fs::read_to_string(p).map_err(|e| format!("{}: {e}", p.display()))?;
                    if is_esm(p, &source) {
                        let module = JsModule::declare(ctx.clone(), slash(p), source).map_err(|e| describe(ctx, e))?;
                        let (module, promise) = module.eval().map_err(|e| describe(ctx, e))?;
                        promise.finish::<()>().map_err(|e| describe(ctx, e))?;
                        module.get("default").map_err(|e| describe(ctx, e))?
                    } else {
                        let require: Function = ctx
                            .eval::<Function, _>(format!(
                                "globalThis.__updraft_require({})",
                                serde_json::to_string(&p.parent().map(slash).unwrap_or_default()).unwrap_or_default()
                            ))
                            .map_err(|e| describe(ctx, e))?;
                        require.call((slash(p),)).map_err(|e| describe(ctx, e))?
                    }
                }
            };
            Ok(to_j(ctx, value, &self.context, 0))
        })?;
        let _ = hint;
        Ok(Module {
            base: path.parent().map(Path::to_path_buf).unwrap_or_else(|| base.to_path_buf()),
            path,
            export,
        })
    }
}

/// A JavaScript function kept for calling from Rust, with the context it belongs to.
struct Kept {
    function: Persistent<Function<'static>>,
    context: Rc<Context>,
}

/// Converts a JavaScript value to a [`J`]: a function becomes one Rust can call, with its own properties.
fn to_j<'js>(ctx: &Ctx<'js>, v: Value<'js>, context: &Rc<Context>, depth: usize) -> J {
    if depth > 64 {
        return J::Undefined;
    }
    if v.is_undefined() {
        J::Undefined
    } else if v.is_null() {
        J::Null
    } else if let Some(b) = v.as_bool() {
        J::Bool(b)
    } else if let Some(n) = v.as_number() {
        J::Num(n)
    } else if let Some(s) = v.as_string() {
        J::Str(s.to_string().unwrap_or_default())
    } else if let Some(a) = v.as_array() {
        J::Arr(a.iter::<Value>().filter_map(Result::ok).map(|x| to_j(ctx, x, context, depth + 1)).collect())
    } else if let Some(f) = v.as_function() {
        let props = own(ctx, f.as_object().expect("a function is an object"), context, depth);
        let kept = Rc::new(Kept {
            function: Persistent::save(ctx, f.clone()),
            context: context.clone(),
        });
        let call = {
            let kept = kept.clone();
            move |this: &J, args: &[J]| -> Result<J, String> {
                enter(&kept.context, |ctx| {
                    let f = kept.function.clone().restore(ctx).map_err(|e| describe(ctx, e))?;
                    let mut a = Args::new(ctx.clone(), args.len());
                    a.this(to_js(ctx, this, &kept.context)).map_err(|e| describe(ctx, e))?;
                    for x in args {
                        a.push_arg(to_js(ctx, x, &kept.context)).map_err(|e| describe(ctx, e))?;
                    }
                    let out: Value = f.call_arg(a).map_err(|e| describe(ctx, e))?;
                    Ok(to_j(ctx, out, &kept.context, 0))
                })
            }
        };
        J::Fn(Rc::new(js::Function {
            call: Rc::new(call),
            props,
            origin: Some(kept),
        }))
    } else if let Some(o) = v.as_object() {
        J::Obj(own(ctx, o, context, depth))
    } else {
        J::Undefined
    }
}

/// Converts an object's own enumerable properties, in their order.
fn own<'js>(ctx: &Ctx<'js>, o: &Object<'js>, context: &Rc<Context>, depth: usize) -> JObj {
    let mut out = JObj::new();
    for key in o.keys::<String>().filter_map(Result::ok) {
        if let Ok(v) = o.get::<_, Value>(key.as_str()) {
            out.set(&key, to_j(ctx, v, context, depth + 1));
        }
    }
    out
}

/// Converts a [`J`] to a JavaScript value: a Rust function becomes one JavaScript can call, and a JavaScript function
/// that went through Rust comes back as itself.
fn to_js<'js>(ctx: &Ctx<'js>, j: &J, context: &Rc<Context>) -> Value<'js> {
    let make = || -> rquickjs::Result<Value<'js>> {
        Ok(match j {
            J::Undefined => Value::new_undefined(ctx.clone()),
            J::Null => Value::new_null(ctx.clone()),
            J::Bool(b) => Value::new_bool(ctx.clone(), *b),
            J::Num(n) => Value::new_number(ctx.clone(), *n),
            J::Str(s) => rquickjs::String::from_str(ctx.clone(), s)?.into_value(),
            J::Arr(items) => {
                let a = rquickjs::Array::new(ctx.clone())?;
                for (i, x) in items.iter().enumerate() {
                    a.set(i, to_js(ctx, x, context))?;
                }
                a.into_value()
            }
            J::Obj(o) => {
                let out = Object::new(ctx.clone())?;
                for (k, v) in o.entries() {
                    out.set(k, to_js(ctx, &v, context))?;
                }
                out.into_value()
            }
            J::Fn(f) => {
                if let Some(kept) = f.origin.as_ref().and_then(|o| o.downcast_ref::<Kept>()) {
                    return Ok(kept.function.clone().restore(ctx)?.into_value());
                }
                let rust = f.clone();
                let shared = context.clone();
                let function = Function::new(ctx.clone(), move |ctx: Ctx<'js>, this: This<Value<'js>>, args: Rest<Value<'js>>| -> rquickjs::Result<Value<'js>> {
                    let this = to_j(&ctx, this.0, &shared, 0);
                    let args: Vec<J> = args.0.into_iter().map(|a| to_j(&ctx, a, &shared, 0)).collect();
                    match (rust.call)(&this, &args) {
                        Ok(out) => Ok(to_js(&ctx, &out, &shared)),
                        Err(message) => Err(rquickjs::Exception::throw_message(&ctx, &message)),
                    }
                })?;
                for (k, v) in f.props.entries() {
                    function.set(k, to_js(ctx, &v, context))?;
                }
                function.into_value()
            }
        })
    };
    make().unwrap_or_else(|_| Value::new_undefined(ctx.clone()))
}
