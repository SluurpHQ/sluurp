//! The official Tailwind plugins, ported to Rust: what `@plugin "@tailwindcss/typography"` and the others load.

pub mod aspect_ratio;
pub mod container_queries;
pub mod forms;
pub mod svg;
pub mod typography;
mod typography_styles;

use std::path::Path;

use super::js::{J, JObj, JsHost, Module, arg, native, native_with};

/// Loads the official plugins by name; anything else (a JavaScript plugin or `@config`) is refused.
pub struct Builtin;

/// Returns the package an id names (`@tailwindcss/forms`), also given as a path into `node_modules`.
pub(crate) fn package_of(id: &str) -> Option<&'static str> {
    let id = id.trim_end_matches('/').replace('\\', "/");
    let id = id
        .strip_suffix("/index.js")
        .or(id.strip_suffix("/src/index.js"))
        .unwrap_or(&id)
        .to_string();
    [
        "@tailwindcss/typography",
        "@tailwindcss/forms",
        "@tailwindcss/aspect-ratio",
        "@tailwindcss/container-queries",
    ]
    .into_iter()
    .find(|p| id == *p || id.ends_with(&format!("node_modules/{p}")))
}

impl JsHost for Builtin {
    fn load_module(&self, id: &str, base: &Path, hint: &str) -> Result<Module, String> {
        let export = match (hint, package_of(id)) {
            ("plugin", Some("@tailwindcss/aspect-ratio")) => aspect_ratio::plugin(),
            ("plugin", Some("@tailwindcss/container-queries")) => container_queries::plugin(),
            ("plugin", Some("@tailwindcss/forms")) => forms::plugin(),
            ("plugin", Some("@tailwindcss/typography")) => typography::plugin(),
            ("plugin", _) => {
                return Err(format!(
                    "Cannot load plugin \"{id}\": updraft runs the official Tailwind plugins only, not JavaScript."
                ));
            }
            _ => {
                return Err(format!(
                    "Cannot load config \"{id}\": updraft does not run JavaScript configs; use `@theme` in CSS."
                ));
            }
        };
        Ok(Module {
            path: base.join(id),
            base: base.to_path_buf(),
            export,
        })
    }
}

/// Builds an object from pairs, in order.
pub fn o(pairs: Vec<(&str, J)>) -> J {
    let mut obj = JObj::new();
    for (k, v) in pairs {
        obj.set(k, v);
    }
    J::Obj(obj)
}

pub fn s(v: &str) -> J {
    J::str(v)
}

/// Makes a plugin, as `plugin(handler, config)` does.
pub fn plugin(handler: impl Fn(&J) -> Result<(), String> + 'static, config: J) -> J {
    o(vec![
        (
            "handler",
            native(move |_, args| handler(&arg(args, 0)).map(|_| J::Undefined)),
        ),
        ("config", config),
    ])
}

/// Makes a plugin with options, as `plugin.withOptions(handler, config)` does.
pub fn with_options(
    handler: impl Fn(&J, &J) -> Result<(), String> + Clone + 'static,
    config: impl Fn(&J) -> J + 'static,
) -> J {
    let props = JObj::new().with("__isOptionsFunction", J::Bool(true));
    native_with(props, move |_, args| {
        let options = arg(args, 0);
        let options = if options.is_undefined() {
            J::Obj(JObj::new())
        } else {
            options
        };
        let h = handler.clone();
        let opts = options.clone();
        Ok(o(vec![
            ("__options", options.clone()),
            (
                "handler",
                native(move |_, a| h(&arg(a, 0), &opts).map(|_| J::Undefined)),
            ),
            ("config", config(&options)),
        ]))
    })
}

/// Calls `api.name(args…)`.
pub fn call(api: &J, name: &str, args: &[J]) -> Result<J, String> {
    api.get(name).call(args)
}
