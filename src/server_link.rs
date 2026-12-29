//! Imports between an app's own server modules.
//!
//! ```ts
//! // functions/grade.ts
//! import { average } from "../lib/marks.ts";
//! ```
//!
//! A function, hook, view, job or agent that imports another of the app's files
//! brings it along: every app module it reaches is read here, the way the entry
//! was (the directory being served, or the published channel), and kept as a
//! module set. The entry names the set on a line of its own (see [`MARK`]); the
//! job that runs it carries the set to the host, where Bun links the modules
//! (host/runtime/script-worker.ts). What runs was all read before it started, as
//! one snapshot of the app.
//!
//! Only relative imports are the app's: `./x`, `../lib/x`. Each may leave its
//! extension off, name `.js` for a `.ts` file, or name a directory with an
//! `index`. Anything else is left as written. A file with no relative module
//! imports names no set, so the common case costs nothing.

use futures::future::BoxFuture;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, LazyLock, Mutex};

/// Reads one of the app's files by its path, as written.
pub type Read<'r> = dyn Fn(String) -> BoxFuture<'r, Option<String>> + Send + Sync + 'r;

/// The line an entry ends with when it imports app modules: the set it was read with.
pub const MARK: &str = "//# sluurpModules=";

/// An entry's app modules, by their paths in the app.
#[derive(Debug)]
pub struct ModuleSet {
    /// Its name, as the modules' imports of each other write it.
    pub id: String,
    pub entry: String,
    pub modules: BTreeMap<String, String>,
}

/// Sets made, by their id; the oldest go once there are many.
static SETS: LazyLock<Mutex<HashMap<u64, Arc<ModuleSet>>>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// The files an import may name, most likely first.
pub fn candidates(path: &str) -> Vec<String> {
    let mut out = vec![path.to_string()];
    out.extend(crate::transpile::ts_twin(path));
    if !path.rsplit('/').next().unwrap_or("").contains('.') {
        for ext in ["ts", "tsx", "js", "jsx"] {
            out.push(format!("{path}.{ext}"));
        }
        for ext in ["ts", "js"] {
            out.push(format!("{path}/index.{ext}"));
        }
    }
    out
}

/// A module as the host is handed it: as written (Bun compiles it), its JSON imports inlined and its `plugin:` ones
/// called through the host.
async fn prepare(path: &str, raw: String, read: &Read<'_>) -> String {
    // A type argument's schema written into its call (`schemaOf<T>()`, `ctx.ai<T>(…)`): Bun erases the type.
    let raw = crate::ts_schema::given(&raw, path).unwrap_or(raw);
    let code = crate::linking::plugin_imports(raw, path);
    let mut files = HashMap::new();
    for needed in crate::linking::needs(&code, path) {
        if let Some(text) = read(needed.clone()).await {
            files.insert(needed, text);
        }
    }
    crate::linking::inline(code, path, &files)
}

/// Code made here rather than read from a file (a server function's module), named as the file it was taken from,
/// so the host compiles it as that kind of file (TypeScript, JSX).
pub fn named(entry: &str, code: String) -> String {
    let code = crate::ts_schema::given(&code, entry).unwrap_or(code);
    keep(entry, code, BTreeMap::new())
}

/// The file at `entry` (already read, as `raw`), prepared, naming the set of app modules it imports, directly or
/// not: none, for most, and the set says the entry's name, which the host compiles it by.
pub async fn link(entry: &str, raw: String, read: &Read<'_>) -> String {
    let code = prepare(entry, raw, read).await;
    // Every module reachable, read once.
    let mut modules: BTreeMap<String, String> = BTreeMap::new();
    let mut queue = vec![(entry.to_string(), code.clone())];
    while let Some((path, source)) = queue.pop() {
        for want in crate::linking::modules(&source, &path) {
            let all = candidates(&want);
            if all.iter().any(|c| c == entry || modules.contains_key(c)) {
                continue;
            }
            for candidate in all {
                if let Some(raw) = read(candidate.clone()).await {
                    let prepared = prepare(&candidate, raw, read).await;
                    modules.insert(candidate.clone(), prepared.clone());
                    queue.push((candidate, prepared));
                    break;
                }
            }
        }
    }
    keep(entry, code, modules)
}

/// The set of `entry` (prepared, as `code`) and its `modules`, kept: the entry naming it.
fn keep(entry: &str, code: String, modules: BTreeMap<String, String>) -> String {
    // Named by what it holds: a module changed is another set, so nothing linked before is reused for it.
    let id = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        entry.hash(&mut h);
        code.hash(&mut h);
        modules.hash(&mut h);
        h.finish()
    };
    // Each relative import written as the module it resolved to, in the set (`sluurp-module:<set>|lib/x.ts`): Bun
    // resolves no relative import of a module it was handed from memory, but one named this way it asks the host for.
    let code = resolved(&code, entry, id, &modules);
    let modules = modules.iter().map(|(path, source)| (path.clone(), resolved(source, path, id, &modules))).collect();
    if let Ok(mut sets) = SETS.lock() {
        if sets.len() > 256 {
            sets.clear();
        }
        sets.insert(id, Arc::new(ModuleSet { id: format!("{id:x}"), entry: entry.to_string(), modules }));
    }
    format!("{code}\n{MARK}{id:x}\n")
}

/// Where a script's modules are, as Bun is handed them (see host/runtime/script-worker.ts).
pub const NAMESPACE: &str = "sluurp-module";

/// `source` (the module at `path`) with each relative import of an app module written as the one in `modules` it
/// resolved to. One the set does not hold is left as written, and fails as it would have.
fn resolved(source: &str, path: &str, id: u64, modules: &BTreeMap<String, String>) -> String {
    let mut out = source.to_string();
    // Last first, so the earlier offsets still hold.
    for import in crate::linking::module_imports(source, path).into_iter().rev() {
        let Some(found) = candidates(&import.resolved).into_iter().find(|c| modules.contains_key(c)) else {
            continue;
        };
        out.replace_range(import.start..import.end, &serde_json::to_string(&format!("{NAMESPACE}:{id:x}|{found}")).expect("a string"));
    }
    out
}

/// The set a prepared entry names, if it names one still kept.
pub fn set_of(source: &str) -> Option<Arc<ModuleSet>> {
    // Its own line, with what a caller adds after it (a view's export) left out.
    let at = source.rfind(MARK)? + MARK.len();
    let line = source[at..].lines().next().unwrap_or("");
    let id = u64::from_str_radix(line.trim(), 16).ok()?;
    SETS.lock().ok()?.get(&id).cloned()
}

/// A job carrying its script's module set, when the script names one: `entry` and `modules` beside its `source`.
pub fn attach(job: &mut serde_json::Value) {
    let Some(set) = job.get("source").and_then(|s| s.as_str()).and_then(set_of) else {
        return;
    };
    job["set"] = serde_json::json!(set.id);
    job["entry"] = serde_json::json!(set.entry);
    job["modules"] = serde_json::json!(set.modules);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reader(
        files: &'static [(&'static str, &'static str)],
    ) -> impl Fn(String) -> BoxFuture<'static, Option<String>> + Send + Sync {
        move |path: String| {
            let found = files
                .iter()
                .find(|(p, _)| *p == path)
                .map(|(_, s)| s.to_string());
            Box::pin(async move { found })
        }
    }

    #[tokio::test]
    async fn a_module_brings_the_modules_it_imports() {
        let read = reader(&[
            (
                "lib/marks.ts",
                "import { round } from \"./round\";\nexport const average = (xs: number[]): number => round(xs.reduce((a, b) => a + b, 0) / xs.length);\n",
            ),
            (
                "lib/round/index.ts",
                "import scale from \"../../scale.json\";\nexport const round = (x: number) => Math.round(x * scale.by) / scale.by;\n",
            ),
            ("scale.json", "{\"by\": 10}"),
        ]);
        let entry = "import { average } from \"../lib/marks.js\";\nimport { html } from \"sluurp/ui\";\nexport const rule = \"\";\nexport default async () => ({ average: average([1, 2, 2]), html });\n";
        let out = link("functions/grade.ts", entry.into(), &read).await;
        // The entry names its set, its app imports written as the modules they resolved to, others as written.
        let set = set_of(&out).expect("a set");
        assert!(out.contains(&format!("\"sluurp-module:{}|lib/marks.ts\"", set.id)), "{out}");
        assert!(out.contains("from \"sluurp/ui\""), "{out}");
        assert_eq!(set.entry, "functions/grade.ts");
        assert_eq!(set.modules.keys().collect::<Vec<_>>(), ["lib/marks.ts", "lib/round/index.ts"]);
        assert!(set.modules["lib/marks.ts"].contains(&format!("\"sluurp-module:{}|lib/round/index.ts\"", set.id)), "{:?}", set.modules);
        // Each module as written (the host compiles it), its JSON inlined.
        assert!(set.modules["lib/marks.ts"].contains(": number[]"), "{:?}", set.modules);
        assert!(set.modules["lib/round/index.ts"].contains(r#""by":10"#), "{:?}", set.modules);
    }

    #[tokio::test]
    async fn a_module_alone_names_only_itself() {
        let read = reader(&[]);
        let entry = "export default async (): Promise<number> => 1;\n";
        let out = link("functions/one.ts", entry.into(), &read).await;
        assert!(out.starts_with(entry), "{out}");
        let set = set_of(&out).expect("a set");
        assert_eq!(set.entry, "functions/one.ts");
        assert!(set.modules.is_empty());
    }

    #[tokio::test]
    async fn a_job_carries_its_set() {
        let read = reader(&[("lib/two.ts", "export const two = 2;\n")]);
        let out = link("functions/x.ts", "import { two } from \"../lib/two\";\nexport default () => two;\n".into(), &read).await;
        // As a view's job has it: something after the entry.
        let mut job = serde_json::json!({ "source": format!("{out}\nexport const after = 1;\n") });
        attach(&mut job);
        assert_eq!(job["entry"], "functions/x.ts");
        assert!(job["modules"]["lib/two.ts"].as_str().unwrap().contains("two = 2"));
    }
}
