// How an app's code is cut into chunks for production, worked out from its own build: no app is the same, so nothing
// here knows one. Bun splits code at every `import()` and makes a chunk for each set of those that share a module,
// which for an app of many screens is dozens of tiny files. A first build's metafile is reduced here to where Bun put
// each module, and the core (src/chunk_plan.rs in the addon) decides:
//
// - which lazy parts are fetched together, as one chunk: those that share most of their code, up to a size cap, and
// - which modules several groups share go into the first chunk instead, within a budget of its own size.
//
// A second build then applies it: each `import()` of a part grouped with others imports the group and picks the part.
import { existsSync, readFileSync } from "node:fs";
import { extname, resolve } from "node:path";

type Meta = {
  inputs: Record<string, { bytes: number; imports?: { path: string; kind: string; original?: string; external?: boolean }[] }>;
  outputs: Record<string, { bytes: number; inputs?: Record<string, { bytesInOutput: number }>; imports?: { path: string; kind: string }[]; entryPoint?: string }>;
};

export type Plan = {
  /** Modules imported by the page's script from the start (by absolute path). */
  promote: string[];
  /** Groups of lazy parts fetched together, each its members' absolute paths. */
  groups: string[][];
  /** For the log: what was decided, in numbers. */
  said: string;
};

const abs = (p: string) => resolve(p.replace(/^[a-z-]+:/i, (m) => (/^[a-z]:$/i.test(m.slice(0, 2)) ? m : "")));
const base = (p: string) => p.split(/[\\/]/).pop()!;

/**
 * The plan for a first build (its metafile), whose page runs `script`; `core` is the addon. What only `onDemand` files
 * import with `import()` is grouped as the rest, but has no say in what the page loads first.
 */
export function planChunks(core: { planChunks(graph: string): string }, meta: Meta, script: string, onDemand: string[] = []): Plan {
  // Where Bun put each module, as it is: a package's re-exports (an icon library's index) cut to what is used.
  const size: Record<string, number> = {};
  const chunks: Record<string, { modules: string[]; imports: string[] }> = {};
  const chunkOf: Record<string, string> = {};
  for (const [path, out] of Object.entries(meta.outputs)) {
    const modules = Object.keys(out.inputs ?? {}).map(abs);
    for (const [m, i] of Object.entries(out.inputs ?? {})) size[abs(m)] = (size[abs(m)] ?? 0) + i.bytesInOutput;
    chunks[base(path)] = { modules, imports: (out.imports ?? []).filter((i) => i.kind !== "dynamic-import").map((i) => base(i.path)) };
    if (out.entryPoint) chunkOf[abs(out.entryPoint)] = base(path);
  }
  // What is imported with `import()`: Bun says it as the chunk it became (`./school-x1y2.js`), which says its module.
  const startOf = new Map(Object.entries(meta.outputs).filter(([, o]) => o.entryPoint).map(([p, o]) => [base(p), abs(o.entryPoint!)]));
  const dynamic = new Set<string>();
  const asked = new Set(onDemand.map((f) => resolve(f)));
  const byPage = new Set<string>();
  for (const [path, input] of Object.entries(meta.inputs)) {
    for (const i of input.imports ?? []) {
      if (i.kind !== "dynamic-import") continue;
      const start = i.external ? startOf.get(base(i.path)) : abs(i.path);
      if (!start) continue;
      dynamic.add(start);
      if (!asked.has(abs(path))) byPage.add(start);
    }
  }
  // The page's chunk: the one holding its script, or (a script of imports only has no bytes of its own) the page's.
  const first = Object.entries(chunks).find(([, c]) => c.modules.includes(resolve(script)))?.[0]
    ?? Object.entries(meta.outputs).find(([p, o]) => p.endsWith(".js") && /\.html$/.test(o.entryPoint ?? ""))?.[0];
  // What each module imports where it is: a module moved to the first chunk takes these with it.
  const deps: Record<string, string[]> = {};
  for (const [path, input] of Object.entries(meta.inputs)) {
    const d = (input.imports ?? []).filter((i) => i.kind !== "dynamic-import" && !i.external).map((i) => abs(i.path));
    if (d.length) deps[abs(path)] = d;
  }
  const onDemandParts = [...dynamic].filter((d) => !byPage.has(d));
  return JSON.parse(core.planChunks(JSON.stringify({ size, dynamic: [...dynamic], chunkOf, chunks, first: first && base(first), deps, onDemand: onDemandParts })));
}

/** The second build's plugin: the page's script imports the promoted modules, and each grouped `import()` its group. */
/** The module a dynamic import starts from: Bun says it as the chunk it became, which names its first module. */
function startOf(meta: Meta, i: { path: string; external?: boolean }): string | undefined {
  if (!i.external) return abs(i.path);
  const name = i.path.split(/[\\/]/).pop();
  const out = Object.entries(meta.outputs).find(([path]) => path.split(/[\\/]/).pop() === name)?.[1];
  return out?.entryPoint ? abs(out.entryPoint) : undefined;
}

export function planPlugin(plan: Plan, script: string, meta: Meta) {
  const scriptPath = resolve(script);
  const groupOf = new Map<string, number>();
  plan.groups.forEach((g, n) => g.forEach((m) => groupOf.set(m, n)));
  // Who imports a grouped part, and by what words: rewritten where it is written.
  const rewrites = new Map<string, { original: string; group: number; member: number }[]>();
  for (const [path, input] of Object.entries(meta.inputs)) {
    for (const i of input.imports ?? []) {
      const start = i.kind === "dynamic-import" && i.original ? startOf(meta, i) : undefined;
      const group = start ? groupOf.get(start) : undefined;
      if (group === undefined) continue;
      const list = rewrites.get(abs(path)) ?? [];
      list.push({ original: i.original!, group, member: plan.groups[group]!.indexOf(start!) });
      rewrites.set(abs(path), list);
    }
  }
  const loaders: Record<string, "ts" | "tsx" | "js" | "jsx"> = { ".ts": "ts", ".tsx": "tsx", ".js": "js", ".mjs": "js", ".jsx": "jsx" };
  return {
    name: "sluurp-chunk-plan",
    setup(build: any) {
      build.onResolve({ filter: /^sluurp:chunk\/\d+$/ }, (args: any) => ({ path: args.path, namespace: "sluurp-chunk" }));
      build.onLoad({ filter: /.*/, namespace: "sluurp-chunk" }, (args: any) => {
        const members = plan.groups[Number(args.path.slice("sluurp:chunk/".length))] ?? [];
        return { contents: members.map((m, k) => `export * as m${k} from ${JSON.stringify(m.replace(/\\/g, "/"))};`).join("\n") + "\n", loader: "js" };
      });
      build.onLoad({ filter: /\.(m?[jt]sx?)$/ }, (args: any) => {
        const path = resolve(args.path);
        const here = rewrites.get(path);
        if (!here && path !== scriptPath) return undefined;
        if (!existsSync(path)) return undefined;
        let contents = readFileSync(path, "utf8");
        for (const r of here ?? []) {
          const q = r.original.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
          contents = contents.replace(new RegExp(`(?<!typeof\\s*\\(?\\s*)\\bimport\\(\\s*(["'\`])${q}\\1\\s*\\)`, "g"), `import("sluurp:chunk/${r.group}").then((g) => g.m${r.member})`);
        }
        // Imported by name and kept where nothing can drop it: a bare import, or an unused one, of a package that says
        // it has no side effects is left out of the bundle.
        if (path === scriptPath && plan.promote.length) {
          contents = plan.promote.map((m, k) => `import * as __sluurpPromoted${k} from ${JSON.stringify(m.replace(/\\/g, "/"))};`).join("\n")
            + `\nglobalThis[Symbol.for("sluurp.promoted")] = [${plan.promote.map((_, k) => `__sluurpPromoted${k}`).join(", ")}];\n` + contents;
        }
        return { contents, loader: loaders[extname(path)] ?? "tsx" };
      });
    },
  };
}
