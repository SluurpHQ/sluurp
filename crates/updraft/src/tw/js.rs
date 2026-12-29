//! JavaScript values, for the parts of Tailwind that work in JavaScript terms: configs, plugins and the theme they
//! read.
//!
//! A [`JsHost`] runs `@plugin` and `@config` modules in a JavaScript engine and turns its values into [`J`] and back.
//! Functions on either side stay callable from the other.

use std::any::Any;
use std::path::PathBuf;
use std::rc::Rc;

use indexmap::IndexMap;

use super::utils::{js_num_str, js_number};

/// A JavaScript value.
#[derive(Clone)]
pub enum J {
    /// `undefined`.
    Undefined,
    /// `null`.
    Null,
    /// A boolean.
    Bool(bool),
    /// A number.
    Num(f64),
    /// A string.
    Str(String),
    /// An array.
    Arr(Vec<J>),
    /// A plain object.
    Obj(JObj),
    /// A function, from either side.
    Fn(Rc<Function>),
}

/// A function's body: called with `this` and the arguments.
pub type Call = dyn Fn(&J, &[J]) -> Result<J, String>;

/// A function: Rust's (given to JavaScript) or JavaScript's (called from Rust), with its own properties.
pub struct Function {
    /// What calling it runs.
    pub call: Rc<Call>,
    /// Its own properties (a plugin's `__isOptionsFunction`, say).
    pub props: JObj,
    /// The host's own handle when the function came from JavaScript.
    pub origin: Option<Rc<dyn Any>>,
}

/// An object with JavaScript's key order: integer keys ascending, then the others as inserted.
#[derive(Clone, Default)]
pub struct JObj {
    map: IndexMap<String, J>,
}

/// Returns whether `k` is an array index as JavaScript has them (`"0"` to `"4294967294"`, no leading zeros).
pub fn is_index(k: &str) -> bool {
    !k.is_empty()
        && (k == "0" || (!k.starts_with('0') && k.bytes().all(|c| c.is_ascii_digit())))
        && k.len() <= 10
        && k.parse::<u64>().is_ok_and(|n| n < 4294967295)
}

impl JObj {
    /// Returns an empty object.
    pub fn new() -> JObj {
        JObj::default()
    }
    /// Returns the keys in JavaScript's order (`Object.keys`).
    pub fn keys(&self) -> Vec<String> {
        let mut ints: Vec<&String> = self.map.keys().filter(|k| is_index(k)).collect();
        ints.sort_by_key(|k| k.parse::<u64>().unwrap());
        let mut out: Vec<String> = ints.into_iter().cloned().collect();
        out.extend(self.map.keys().filter(|k| !is_index(k)).cloned());
        out
    }
    /// Returns the entries in JavaScript's order (`Object.entries`).
    pub fn entries(&self) -> Vec<(String, J)> {
        self.keys()
            .into_iter()
            .map(|k| {
                let v = self.map[&k].clone();
                (k, v)
            })
            .collect()
    }
    /// Returns the value at `k`.
    pub fn get(&self, k: &str) -> Option<&J> {
        self.map.get(k)
    }
    /// Returns the value at `k`, to change.
    pub fn get_mut(&mut self, k: &str) -> Option<&mut J> {
        self.map.get_mut(k)
    }
    /// Sets `k` to `v`, keeping its place if it was there.
    pub fn set(&mut self, k: &str, v: J) {
        match self.map.get_mut(k) {
            Some(slot) => *slot = v,
            None => {
                self.map.insert(k.to_string(), v);
            }
        }
    }
    /// Removes `k`.
    pub fn remove(&mut self, k: &str) {
        self.map.shift_remove(k);
    }
    /// Returns whether `k` is set.
    pub fn has(&self, k: &str) -> bool {
        self.map.contains_key(k)
    }
    /// Returns how many keys it has.
    pub fn len(&self) -> usize {
        self.map.len()
    }
    /// Returns whether it has no keys.
    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
    /// Returns it with `k` set to `v`, for building objects inline.
    pub fn with(mut self, k: &str, v: J) -> JObj {
        self.set(k, v);
        self
    }
}

impl J {
    /// Returns a string value.
    pub fn str(s: impl Into<String>) -> J {
        J::Str(s.into())
    }
    /// Returns whether it is `null` or `undefined`.
    pub fn is_nullish(&self) -> bool {
        matches!(self, J::Undefined | J::Null)
    }
    /// Returns whether it is `undefined`.
    pub fn is_undefined(&self) -> bool {
        matches!(self, J::Undefined)
    }
    /// Returns whether it is a plain object (`isPlainObject`): not an array, not a function.
    pub fn is_plain_object(&self) -> bool {
        matches!(self, J::Obj(_))
    }
    /// Returns whether `typeof value === 'object'`: objects, arrays and null.
    pub fn is_object_like(&self) -> bool {
        matches!(self, J::Obj(_) | J::Arr(_) | J::Null)
    }
    /// Returns whether it is a function.
    pub fn is_fn(&self) -> bool {
        matches!(self, J::Fn(_))
    }
    /// Returns the string, if it is one.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            J::Str(s) => Some(s),
            _ => None,
        }
    }
    /// Returns the object, if it is a plain one.
    pub fn as_obj(&self) -> Option<&JObj> {
        match self {
            J::Obj(o) => Some(o),
            _ => None,
        }
    }
    /// Returns the array, if it is one.
    pub fn as_arr(&self) -> Option<&Vec<J>> {
        match self {
            J::Arr(a) => Some(a),
            _ => None,
        }
    }
    /// Returns whether it is truthy, as JavaScript decides.
    pub fn truthy(&self) -> bool {
        match self {
            J::Undefined | J::Null => false,
            J::Bool(b) => *b,
            J::Num(n) => *n != 0.0 && !n.is_nan(),
            J::Str(s) => !s.is_empty(),
            _ => true,
        }
    }
    /// Converts it to a string, as `String(value)` does.
    pub fn to_js_string(&self) -> String {
        match self {
            J::Undefined => "undefined".into(),
            J::Null => "null".into(),
            J::Bool(b) => b.to_string(),
            J::Num(n) => js_num_str(*n),
            J::Str(s) => s.clone(),
            J::Arr(a) => a
                .iter()
                .map(|v| {
                    if v.is_nullish() {
                        String::new()
                    } else {
                        v.to_js_string()
                    }
                })
                .collect::<Vec<_>>()
                .join(","),
            J::Obj(_) => "[object Object]".into(),
            J::Fn(_) => "function () { [native code] }".into(),
        }
    }
    /// Converts it to a number, as `Number(value)` does.
    pub fn to_number(&self) -> f64 {
        match self {
            J::Undefined => f64::NAN,
            J::Null => 0.0,
            J::Bool(b) => *b as u8 as f64,
            J::Num(n) => *n,
            J::Str(s) => js_number(s),
            J::Arr(a) if a.is_empty() => 0.0,
            J::Arr(a) if a.len() == 1 => a[0].to_number(),
            _ => f64::NAN,
        }
    }
    /// Returns `value[key]`: own properties, array indexes and `length`, and a function's properties.
    pub fn get(&self, key: &str) -> J {
        match self {
            J::Obj(o) => o.get(key).cloned().unwrap_or(J::Undefined),
            J::Arr(a) => {
                if key == "length" {
                    return J::Num(a.len() as f64);
                }
                if is_index(key) {
                    return a
                        .get(key.parse::<usize>().unwrap())
                        .cloned()
                        .unwrap_or(J::Undefined);
                }
                J::Undefined
            }
            J::Str(s) => {
                if key == "length" {
                    return J::Num(s.encode_utf16().count() as f64);
                }
                J::Undefined
            }
            J::Fn(f) => f.props.get(key).cloned().unwrap_or(J::Undefined),
            _ => J::Undefined,
        }
    }
    /// Returns whether it has `key` as an own property (`Object.hasOwn`).
    pub fn has_own(&self, key: &str) -> bool {
        match self {
            J::Obj(o) => o.has(key),
            J::Arr(a) => is_index(key) && key.parse::<usize>().is_ok_and(|i| i < a.len()),
            J::Fn(f) => f.props.has(key),
            _ => false,
        }
    }
    /// Returns whether `key in value`.
    pub fn has_key(&self, key: &str) -> bool {
        self.has_own(key) || matches!(self, J::Arr(_)) && key == "length"
    }
    /// Calls a function value.
    pub fn call(&self, args: &[J]) -> Result<J, String> {
        match self {
            J::Fn(f) => (f.call)(&J::Undefined, args),
            _ => Err(format!("{} is not a function", self.to_js_string())),
        }
    }
    /// Returns the entries of an object or an array (`Object.entries`).
    pub fn entries(&self) -> Vec<(String, J)> {
        match self {
            J::Obj(o) => o.entries(),
            J::Arr(a) => a
                .iter()
                .enumerate()
                .map(|(i, v)| (i.to_string(), v.clone()))
                .collect(),
            J::Fn(f) => f.props.entries(),
            J::Str(s) => s
                .chars()
                .enumerate()
                .map(|(i, c)| (i.to_string(), J::Str(c.to_string())))
                .collect(),
            _ => Vec::new(),
        }
    }
    /// Returns the keys of an object or an array (`Object.keys`).
    pub fn keys(&self) -> Vec<String> {
        self.entries().into_iter().map(|(k, _)| k).collect()
    }
}

/// Returns a Rust function as a JavaScript value.
pub fn native(f: impl Fn(&J, &[J]) -> Result<J, String> + 'static) -> J {
    J::Fn(Rc::new(Function {
        call: Rc::new(f),
        props: JObj::new(),
        origin: None,
    }))
}

/// Returns a Rust function with properties of its own as a JavaScript value.
pub fn native_with(props: JObj, f: impl Fn(&J, &[J]) -> Result<J, String> + 'static) -> J {
    J::Fn(Rc::new(Function {
        call: Rc::new(f),
        props,
        origin: None,
    }))
}

/// Returns argument `i`, or `undefined` when there are fewer.
pub fn arg(args: &[J], i: usize) -> J {
    args.get(i).cloned().unwrap_or(J::Undefined)
}

/// A module the host loaded for `@plugin` or `@config`: where it is, its folder, what it exports.
pub struct Module {
    /// Its file.
    pub path: PathBuf,
    /// The folder its own imports resolve from.
    pub base: PathBuf,
    /// Its default export.
    pub export: J,
}

/// The JavaScript engine: loads `@plugin` and `@config` modules (`loadModule`).
pub trait JsHost {
    /// Loads the module `id` from the folder `base`. `hint` is `"plugin"` or `"config"`, as Tailwind's `loadModule`
    /// is told.
    ///
    /// # Errors
    ///
    /// Returns a message when the module cannot be found or fails to run.
    fn load_module(&self, id: &str, base: &std::path::Path, hint: &str) -> Result<Module, String>;
}
