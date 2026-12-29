// The kit as a shadcn registry: `bun dev/registry.ts` writes registry.json from the files themselves (an item for
// each of our components, libs and hooks, its dependencies read from its imports), then `shadcn build` writes
// public/r. Installed with `bunx shadcn add @sluurp/<name>`.
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, extname, join } from "node:path";

const kit = join(import.meta.dir, "..");
const pkg = JSON.parse(readFileSync(join(kit, "package.json"), "utf8"));
const PEERS = new Set(["react", "react-dom"]);
// shadcn's own, come with its items: named as shadcn names them.
const SHADCN = new Set(["use-mobile"]);

type Kind = "component" | "lib" | "hook" | "file";
const folders: [string, Kind][] = [["components/sluurp", "component"], ["lib", "lib"], ["hooks", "hook"]];
const found = folders.flatMap(([dir, kind]) =>
  readdirSync(join(kit, dir))
    .filter((f) => /\.(tsx?|css)$/.test(f) && !SHADCN.has(basename(f, extname(f))))
    // A stylesheet of ours (typeset.css) is a file of its own, imported as it is.
    .map((f) => ({ path: `${dir}/${f}`, name: basename(f, extname(f)), kind: f.endsWith(".css") ? ("file" as const) : kind })),
);
const components = new Set(found.filter((f) => f.kind === "component").map((f) => f.name));
// A lib named as a component is an item of its own, `<name>-lib`: in the component's item, shadcn's install pointed
// imports of the lib at the component.
const itemOf = (spec: string) => {
  const lib = spec.match(/^@\/lib\/(.+)$/);
  const name = spec.replace(/^@\/(?:components\/sluurp|lib|hooks)\//, "").replace(/\.css$/, "");
  return lib && components.has(name) ? `${name}-lib` : name;
};

// Static imports, side-effect ones, `import("…")` loaded when needed, and a stylesheet's `@import`s.
const imports = (path: string) => {
  const text = readFileSync(join(kit, path), "utf8");
  const found = path.endsWith(".css")
    ? text.matchAll(/^\s*@import\s+["']([^"']+)["']/gm)
    : text.matchAll(/^\s*(?:import|export)(?:[^"']*?from)?\s*["']([^"']+)["']|\bimport\(\s*["']([^"']+)["']\s*\)/gm);
  return [...found].map((m) => (m[1] ?? m[2])!);
};
const npm = (spec: string) => (spec.startsWith("@") ? spec.split("/").slice(0, 2).join("/") : spec.split("/")[0]!);

const items = found
  .map((f) => ({ ...f, name: f.kind === "lib" && components.has(f.name) ? `${f.name}-lib` : f.name }))
  .map((f) => {
    const files = [f.path];
    const dependencies = new Set<string>();
    const registry = new Set<string>();
    for (const file of files)
      for (const spec of imports(file)) {
        const ui = spec.match(/^@\/components\/ui\/(.+)$/);
        const ours = spec.match(/^@\/(?:components\/sluurp|lib|hooks)\/(.+)$/);
        if (ui) registry.add(ui[1]!);
        else if (ours && SHADCN.has(ours[1]!)) registry.add(ours[1]!);
        else if (ours) itemOf(spec) !== f.name && registry.add(`@sluurp/${itemOf(spec)}`);
        else if (!spec.startsWith(".") && !spec.startsWith("@/") && !spec.startsWith("node:") && !PEERS.has(npm(spec))) {
          const name = npm(spec);
          const version = pkg.dependencies?.[name];
          dependencies.add(version && /^[\^~\d]/.test(version) ? `${name}@${version}` : name);
        }
      }
    return {
      name: f.name,
      type: `registry:${f.kind}`,
      title: f.name.replace(/-/g, " ").replace(/^./, (c) => c.toUpperCase()),
      ...(dependencies.size ? { dependencies: [...dependencies].sort() } : {}),
      ...(registry.size ? { registryDependencies: [...registry].sort() } : {}),
      // Ours land in components/sluurp/ as they are here (plugins import them from there), not flattened into components/.
      files: files.map((path) => ({ path, type: `registry:${path.startsWith("lib/") ? "lib" : path.startsWith("hooks/") ? "hook" : f.kind}`, ...(path.startsWith("components/sluurp/") ? { target: path } : {}) })),
    };
  });

writeFileSync(
  join(kit, "registry.json"),
  JSON.stringify({ $schema: "https://ui.shadcn.com/schema/registry.json", name: "sluurp", homepage: "https://sluurp.org", items }, null, 2) + "\n",
);
console.log(`registry.json: ${items.length} items`);
