// How an app's code is cut into chunks for production: the algorithm of host/runtime/chunk-plan.ts, which reduces a
// first build's metafile to the graph below and builds again as planned here. No app is the same, so nothing here
// knows one: lazy parts that share most of their code are fetched together, up to a cap, and what several groups
// share goes into the page's first chunk, within a budget.
use std::collections::{HashMap, HashSet};

use napi::bindgen_prelude::*;
use napi_derive::napi;
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct Chunk {
    /** The modules in it, by absolute path. */
    modules: Vec<String>,
    /** The chunks it imports statically, by name. */
    imports: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Graph {
    /** Each module's size as written to the bundle, whichever chunk it went to. */
    size: HashMap<String, u64>,
    /** The modules imported with `import()` anywhere. */
    dynamic: Vec<String>,
    /** The chunk each such module starts. */
    chunk_of: HashMap<String, String>,
    chunks: HashMap<String, Chunk>,
    /** The page's own chunk. */
    first: Option<String>,
    /** Each module's static imports, by absolute path: what it brings with it wherever it goes. */
    #[serde(default)]
    deps: HashMap<String, Vec<String>>,
    /** Lazy parts imported only on demand (another bundle may ask for them): grouped, but no say in what the page loads. */
    #[serde(default)]
    on_demand: HashSet<String>,
}

#[derive(Serialize)]
struct Plan {
    promote: Vec<String>,
    groups: Vec<Vec<String>>,
    said: String,
}

#[napi]
pub fn plan_chunks(graph: String) -> Result<String> {
    let g: Graph = serde_json::from_str(&graph).map_err(|e| Error::from_reason(e.to_string()))?;
    serde_json::to_string(&plan(&g)).map_err(|e| Error::from_reason(e.to_string()))
}

fn plan(g: &Graph) -> Plan {
    let size = |m: &str| g.size.get(m).copied().unwrap_or(0);
    let weight = |set: &HashSet<usize>, names: &[String]| set.iter().map(|&i| size(&names[i])).sum::<u64>();

    // Modules by number, for sets that are cheap to compare.
    let mut names: Vec<String> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    fn id(m: &str, names: &mut Vec<String>, index: &mut HashMap<String, usize>) -> usize {
        *index.entry(m.to_string()).or_insert_with(|| {
            names.push(m.to_string());
            names.len() - 1
        })
    }

    // The chunks a chunk loads with it (itself and its static imports), stopping at `stop`.
    let reach = |start: &str, stop: &HashSet<String>| -> HashSet<String> {
        let mut seen = HashSet::new();
        let mut todo = vec![start.to_string()];
        while let Some(name) = todo.pop() {
            if stop.contains(&name) || !g.chunks.contains_key(&name) || !seen.insert(name.clone()) {
                continue;
            }
            todo.extend(g.chunks[&name].imports.iter().cloned());
        }
        seen
    };
    let none = HashSet::new();
    let entry_chunks = g.first.as_deref().map(|f| reach(f, &none)).unwrap_or_default();
    let mut entry: HashSet<usize> = HashSet::new();
    for c in &entry_chunks {
        for m in &g.chunks[c].modules {
            entry.insert(id(m, &mut names, &mut index));
        }
    }
    let entry_bytes = weight(&entry, &names);

    // The lazy parts: what is imported with `import()`, not already loaded with the page, each with the code it loads.
    let mut roots: Vec<String> = Vec::new();
    for r in &g.dynamic {
        if roots.contains(r) || !g.chunk_of.contains_key(r) {
            continue;
        }
        if index.get(r).is_some_and(|i| entry.contains(i)) {
            continue;
        }
        roots.push(r.clone());
    }
    let mut groups: Vec<(Vec<String>, HashSet<usize>)> = roots
        .iter()
        .map(|r| {
            let mut code = HashSet::new();
            for c in reach(&g.chunk_of[r], &entry_chunks) {
                for m in &g.chunks[&c].modules {
                    code.insert(id(m, &mut names, &mut index));
                }
            }
            (vec![r.clone()], code)
        })
        .collect();

    // Fetched together when they share most of their code, or when both are too small to be worth a request of their
    // own: greedily, the best pair first, while a group stays under the cap — a quarter of the first chunk, between 40
    // and 200 kB. Shared is measured against the larger: whichever is opened first loads the other's too, so a small
    // part is never tied to a large one it happens to use some of.
    let cap = (entry_bytes / 4).clamp(40_000, 200_000);
    let tiny = cap / 10;
    let mut weights: Vec<u64> = groups.iter().map(|(_, c)| weight(c, &names)).collect();
    loop {
        let mut best: Option<(f64, usize, usize)> = None;
        for i in 0..groups.len() {
            for j in i + 1..groups.len() {
                let (wa, wb) = (weights[i], weights[j]);
                let (small, large) = if groups[i].1.len() <= groups[j].1.len() { (&groups[i].1, &groups[j].1) } else { (&groups[j].1, &groups[i].1) };
                let shared: u64 = small.iter().filter(|m| large.contains(m)).map(|&m| size(&names[m])).sum();
                if wa + wb - shared > cap {
                    continue;
                }
                let overlap = shared as f64 / wa.max(wb).max(1) as f64;
                let both_small = wa.max(wb) <= tiny;
                if overlap < 0.5 && !both_small {
                    continue;
                }
                let score = overlap + if both_small { 1.0 - wa.max(wb) as f64 / tiny as f64 } else { 0.0 };
                if best.is_none_or(|(s, _, _)| score > s) {
                    best = Some((score, i, j));
                }
            }
        }
        let Some((_, i, j)) = best else { break };
        let (mb, cb) = groups.remove(j);
        weights.remove(j);
        let (ma, ca) = &mut groups[i];
        ma.extend(mb);
        ca.extend(cb);
        weights[i] = weight(ca, &names);
    }

    // What several groups share: loaded with the page instead, rather than a chunk of its own for each set of groups
    // that share it — what is small (under 4 kB) when two share it, as a request costs more than its bytes; anything
    // when a third of them do. The most shared first, within a quarter of the first chunk. Only what is safe to run
    // early: a package's code, or a file whose top level only declares.
    // Counted over the groups the page itself may open: parts imported only on demand have no say.
    let mut used: HashMap<usize, usize> = HashMap::new();
    let mut voting = 0usize;
    for (members, code) in &groups {
        if members.iter().all(|m| g.on_demand.contains(m)) {
            continue;
        }
        voting += 1;
        for &m in code {
            *used.entry(m).or_default() += 1;
        }
    }
    let mut order: Vec<(usize, usize)> = used.into_iter().collect();
    order.sort_by(|a, b| b.1.cmp(&a.1).then(size(&names[b.0]).cmp(&size(&names[a.0]))).then(names[a.0].cmp(&names[b.0])));
    let third = voting.div_ceil(3);
    let mut budget = entry_bytes / 4;
    let mut promote = Vec::new();
    let mut moved = 0;
    // What the page loads already, and what a promotion brings with it that it does not: the module and everything it
    // imports, so its cost is what the first chunk grows by.
    let mut loaded: HashSet<String> = entry.iter().map(|&i| names[i].clone()).collect();
    let brings = |start: &str, loaded: &HashSet<String>| -> Vec<String> {
        let mut seen: HashSet<String> = HashSet::new();
        let mut todo = vec![start.to_string()];
        while let Some(m) = todo.pop() {
            if loaded.contains(&m) || !seen.insert(m.clone()) {
                continue;
            }
            if let Some(d) = g.deps.get(&m) {
                todo.extend(d.iter().cloned());
            }
        }
        seen.into_iter().collect()
    };
    for (m, n) in order {
        let path = &names[m];
        if n < 2 || loaded.contains(path) || !is_script(path) {
            continue;
        }
        let new = brings(path, &loaded);
        let cost: u64 = new.iter().map(|p| size(p)).sum();
        // (Nothing of its own in the bundle, only re-exports — an icon library's index: nothing to move.)
        if cost == 0 || (cost > 4096 && n < third) || cost > budget || !new.iter().all(|p| quiet(p)) {
            continue;
        }
        budget -= cost;
        moved += cost;
        loaded.extend(new);
        promote.push(path.clone());
    }

    let kb = |n: u64| format!("{} kB", (n as f64 / 1024.0).round());
    let said = format!(
        "{} lazy parts in {} groups (cap {}); {} shared modules ({}) moved to the first chunk of {}",
        roots.len(),
        groups.len(),
        kb(cap),
        promote.len(),
        kb(moved),
        kb(entry_bytes)
    );
    Plan { promote, groups: groups.into_iter().filter(|(m, _)| m.len() > 1).map(|(m, _)| m).collect(), said }
}

fn is_script(path: &str) -> bool {
    [".js", ".mjs", ".jsx", ".ts", ".mts", ".tsx"].iter().any(|e| path.ends_with(e))
}

/** A package's code, or a file whose top level only declares: nothing it does as it loads. */
fn quiet(path: &str) -> bool {
    path.contains("/node_modules/") || path.contains("\\node_modules\\") || std::fs::read_to_string(path).is_ok_and(|s| declares_only(&s))
}

/**
 * Whether a module's top level only declares: every line starting a statement an import, an export, a declaration
 * (const, let, function, class, type, interface, enum) — nothing called as it loads.
 */
fn declares_only(source: &str) -> bool {
    const DECLARING: [&str; 13] = ["import", "export", "const", "let", "var", "function", "async function", "class", "abstract class", "type", "interface", "enum", "declare"];
    source.lines().all(|line| {
        let Some(c) = line.chars().next() else { return true };
        if !(c.is_ascii_alphabetic() || c == '_' || c == '$' || c == '(' || c == '[') {
            return true;
        }
        DECLARING.iter().any(|w| line.strip_prefix(w).is_some_and(|rest| !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_' || c == '$')))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn declares() {
        assert!(declares_only("import x from 'y'\nexport const a = 1\n// note\n  foo()\n"));
        assert!(!declares_only("Sluurp.extend('x', f)\n"));
        assert!(!declares_only("try {\n} catch {}\n"));
        assert!(!declares_only("constant()\n"));
    }

    #[test]
    fn groups_and_promotes() {
        // Two screens sharing most of their code go together; an icon both groups use goes to the page, and not the
        // library's index it came through (re-exports only: none of its bytes in the bundle).
        let g: Graph = serde_json::from_value(serde_json::json!({
            "size": { "/a.tsx": 30000, "/b.tsx": 30000, "/ab.ts": 60000, "/c.tsx": 50000, "/node_modules/icon.mjs": 200, "/node_modules/index.mjs": 0, "/main.tsx": 800000 },
            "dynamic": ["/a.tsx", "/b.tsx", "/c.tsx"],
            "chunkOf": { "/a.tsx": "a", "/b.tsx": "b", "/c.tsx": "c" },
            "chunks": {
                "main": { "modules": ["/main.tsx"], "imports": [] },
                "a": { "modules": ["/a.tsx"], "imports": ["ab", "icon"] },
                "b": { "modules": ["/b.tsx"], "imports": ["ab"] },
                "c": { "modules": ["/c.tsx"], "imports": ["icon"] },
                "ab": { "modules": ["/ab.ts"], "imports": [] },
                "icon": { "modules": ["/node_modules/icon.mjs", "/node_modules/index.mjs"], "imports": [] }
            },
            "first": "main"
        }))
        .unwrap();
        let p = plan(&g);
        assert_eq!(p.groups.len(), 1);
        let mut ab = p.groups[0].clone();
        ab.sort();
        assert_eq!(ab, ["/a.tsx", "/b.tsx"]);
        assert_eq!(p.promote, ["/node_modules/icon.mjs"]);
    }

    #[test]
    fn parts_imported_on_demand_have_no_say() {
        // Three parts only another bundle asks for share a chart; the page's own one screen does not use it.
        let g: Graph = serde_json::from_value(serde_json::json!({
            "size": { "/a.tsx": 30000, "/b.tsx": 30000, "/c.tsx": 30000, "/s.tsx": 30000, "/node_modules/chart.mjs": 3000, "/main.tsx": 400000 },
            "dynamic": ["/a.tsx", "/b.tsx", "/c.tsx", "/s.tsx"],
            "chunkOf": { "/a.tsx": "a", "/b.tsx": "b", "/c.tsx": "c", "/s.tsx": "s" },
            "chunks": {
                "main": { "modules": ["/main.tsx"], "imports": [] },
                "a": { "modules": ["/a.tsx"], "imports": ["chart"] },
                "b": { "modules": ["/b.tsx"], "imports": ["chart"] },
                "c": { "modules": ["/c.tsx"], "imports": ["chart"] },
                "s": { "modules": ["/s.tsx"], "imports": [] },
                "chart": { "modules": ["/node_modules/chart.mjs"], "imports": [] }
            },
            "first": "main"
        }))
        .unwrap();
        assert_eq!(plan(&g).promote, ["/node_modules/chart.mjs"], "asked for by the page, it would be moved");
        let mut g = g;
        g.on_demand = ["/a.tsx", "/b.tsx", "/c.tsx"].map(String::from).into();
        assert!(plan(&g).promote.is_empty());
    }

    #[test]
    fn a_promotion_costs_what_it_brings() {
        // A chart every screen uses is small, the library it imports is not: moved to the page, it would take the
        // library with it, over the first chunk's budget (a quarter of 100 kB).
        let g: Graph = serde_json::from_value(serde_json::json!({
            "size": { "/a.tsx": 30000, "/b.tsx": 30000, "/c.tsx": 30000, "/node_modules/chart.mjs": 200, "/node_modules/lib.mjs": 60000, "/main.tsx": 100000 },
            "dynamic": ["/a.tsx", "/b.tsx", "/c.tsx"],
            "chunkOf": { "/a.tsx": "a", "/b.tsx": "b", "/c.tsx": "c" },
            "chunks": {
                "main": { "modules": ["/main.tsx"], "imports": [] },
                "a": { "modules": ["/a.tsx"], "imports": ["charts"] },
                "b": { "modules": ["/b.tsx"], "imports": ["charts"] },
                "c": { "modules": ["/c.tsx"], "imports": ["charts"] },
                "charts": { "modules": ["/node_modules/chart.mjs", "/node_modules/lib.mjs"], "imports": [] }
            },
            "first": "main",
            "deps": { "/node_modules/chart.mjs": ["/node_modules/lib.mjs"] }
        }))
        .unwrap();
        assert!(plan(&g).promote.is_empty());
    }
}
