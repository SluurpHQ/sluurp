// The React admin for a release build: bundled once here, embedded in the executable, and served at /_/.
//
//   bun scripts/build-admin.ts
//
// Each app's extensions (its admin/ folder's and its plugins') are not known here: the server bundles them when it
// starts, against the modules this bundle shares on `globalThis.__sluurpAdmin` (React, the kit, the admin's own),
// listed with their export names in shared.json. Its stylesheet is built here too; the extensions' classes are added
// to it when the server starts.

import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { dirname, join, relative, resolve } from "node:path";
import { tmpdir } from "node:os";
import { planChunks, planPlugin } from "../host/runtime/chunk-plan.ts";
import { REACT_IMPORTS, reactFor, signalsFile } from "../host/runtime/react-runtime.ts";
import { CLIENT_IMPORTS, clientFile } from "../host/runtime/client-package.ts";

const root = resolve(import.meta.dir, "..");
const admin = join(root, "admin");
const kit = join(root, "kit");
const out = join(root, "host", "admin-dist");
const release = join(admin, ".release");

/** Every module under `dir` (not node_modules, tests, stories files or types), relative to `base`. */
const walk = (dir: string, base: string): string[] =>
  !existsSync(dir)
    ? []
    : readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
        if (e.name === "node_modules" || e.name.startsWith(".")) return [];
        const path = join(dir, e.name);
        if (e.isDirectory()) return walk(path, base);
        return /\.(tsx?|jsx?)$/.test(e.name) && !/\.(test|spec|d)\.\w+$/.test(e.name) ? [relative(base, path).replace(/\\/g, "/")] : [];
      });

// What an extension may import, by the name it imports it as: `@/…` (the admin's files first, then the kit's, as the
// admin's tsconfig has them) and the packages the admin draws with.
const shared = new Map<string, string>();
for (const f of [...walk(join(kit, "components"), kit), ...walk(join(kit, "lib"), kit), ...walk(join(kit, "hooks"), kit), ...walk(join(kit, "stories"), kit)])
  shared.set(`@/${f.replace(/\.(tsx?|jsx?)$/, "").replace(/\/index$/, "")}`, join(kit, f));
// (Not the entry, nor the words' table: a release has its own, and the full one is development's.)
for (const f of walk(admin, admin).filter((f) => f !== "main.tsx" && f !== "i18n-table.ts"))
  shared.set(`@/${f.replace(/\.(tsx?|jsx?)$/, "").replace(/\/index$/, "")}`, join(admin, f));
// Sluurp's client too: an extension (a plugin's) uses the admin's, signed in as the admin is, with no copy of its own
// to install in the app.
const CLIENT = ["", "/sync", "/e2e", "/i18n", "/palettes", "/cursors", "/live", "/rpc", "/serial", "/test"].map((s) => `@sluurp/client${s}`);
const PACKAGES = ["react", "react-dom", "react-dom/client", "react/jsx-runtime", "react/jsx-dev-runtime", "@sluurp/twist/signals", "@sluurp/react", ...CLIENT, "lucide-react", "cn"];
// React's names answered by Twist, as every app's are, and the one copy of the signals.
// Sluurp's client the server's own copy too, as every app's is.
const own = (spec: string) =>
  spec === "@sluurp/twist/signals" ? signalsFile() : REACT_IMPORTS.test(spec) ? reactFor(spec, admin) : (CLIENT_IMPORTS.test(spec) && clientFile(spec, "browser")) || browserEntry(spec);
/**
 * A package's file as the browser build resolves it: its ES module when it has one. (Bun's own resolving takes `main`,
 * lucide-react's CommonJS, which cannot be shaken: every icon went into the first chunk, 984 kB.)
 */
function browserEntry(spec: string) {
  const pkg = Bun.resolveSync(`${spec}/package.json`, admin);
  const json = JSON.parse(readFileSync(pkg, "utf8"));
  const entry = !json.exports && (typeof json.browser === "string" ? json.browser : json.module);
  return entry ? join(dirname(pkg), entry) : Bun.resolveSync(spec, admin);
}
for (const p of PACKAGES) shared.set(p, own(p));

// Each one's export names: read from its source (a package's from loading it here).
const transpiler = new Bun.Transpiler({ loader: "tsx" });
const names: Record<string, string[]> = {};
for (const [spec, path] of shared) {
  if (PACKAGES.includes(spec)) names[spec] = Object.keys(await import(path)).filter((n) => n !== "module.exports");
  else {
    try {
      names[spec] = transpiler.scan(readFileSync(path, "utf8")).exports;
    } catch {
      names[spec] = [];
    }
  }
}

// The registry: each shared module by the name an extension imports it as, loaded only when the app's extensions
// use it (the server says which, in extensions.json); then the extensions' bundle, which reads them from the page.
// Imported all at once, they were the first chunk's bulk, extensions or not.
rmSync(release, { recursive: true, force: true });
mkdirSync(release, { recursive: true });
const specs = [...shared.keys()];
writeFileSync(
  join(release, "registry-map.ts"),
  "// Made by scripts/build-admin.ts: how each module the admin shares with extensions is loaded, by the name they import.\n" +
    `export const sharedWith = (given: Record<string, any>): Record<string, () => Promise<unknown>> => {\n` +
    `const shared: Record<string, () => Promise<unknown>> = {\n` +
    specs.filter((s) => s !== "lucide-react").map((s) => `  ${JSON.stringify(s)}: () => import(${JSON.stringify(shared.get(s)!.replace(/\\/g, "/"))}),\n`).join("") +
    `  // Every icon, for the extensions: a file of its own (see below), its React the page's, so loaded after it.\n` +
    `  "lucide-react": () => (given.react ? Promise.resolve(given.react) : shared.react!().then((m) => (given.react = m))).then(() => import(/* @vite-ignore */ String("/_/lucide.js"))),\n` +
    `}\n` +
    `return shared\n` +
    `}\n`,
);
writeFileSync(
  join(release, "registry.ts"),
  "// Made by scripts/build-admin.ts: the app's extensions, given the admin's modules they import (registry-map.ts, loaded only\n" +
    "// when they need some).\n" +
    `import { extensions, loadScopes } from "@/extensions"\n` +
    `import { loadAfresh } from "@/load"\n` +
    `const given = ((globalThis as any).__sluurpAdmin = {} as Record<string, any>)\n` +
    `let shared: Promise<Record<string, () => Promise<unknown>>> | null = null\n` +
    `const give = (needs: string[]) => {\n` +
    `  const missing = needs.filter((s) => !given[s])\n` +
    `  if (!missing.length) return Promise.resolve()\n` +
    `  return (shared ??= import("./registry-map").then((m) => m.sharedWith(given))).then((all) => Promise.all(missing.filter((s) => all[s]).map((s) => all[s]!().then((m) => (given[s] = m)))))\n` +
    `}\n` +
    `// The app's extensions, bundled by the server against these: added once they are here, as a hot update adds them.\n` +
    `const fetched = (v = "") =>\n` +
    `  fetch("/_/extensions.json" + v)\n` +
    `    .then((r) => { if (!r.ok) throw new Error("extensions.json: " + r.status); return r.json() as Promise<{ needs: string[]; key: string }> })\n` +
    `    .then(({ needs, key }) => give(needs).then(() => key))\n` +
    `    .then((key) => import(/* @vite-ignore */ String("/_/extensions.js?k=" + key)))\n` +
    `const put = (m: any) => (extensions.set(m.default), loadScopes(m.default))\n` +
    `const warn = (e: unknown) => console.warn("[sluurp] extensions:", e)\n` +
    `// At start, a load that fails (the server restarting, a deploy) loads the admin afresh, as a screen's code does:\n` +
    `// never an admin without its extensions until somebody reloads it.\n` +
    `loadAfresh(() => fetched()).then(put, warn)\n` +
    `// While developing: an extension or a story saved is bundled again and put in place, the page kept.\n` +
    `addEventListener("sluurp:changed", (e) => { if (/^(admin|plugins\\/[^/]+\\/admin)\\/|\\.stories\\.(tsx|jsx|ts|js)$/.test((e as CustomEvent).detail.path)) (e.preventDefault(), fetched("?v=" + Date.now()).then(put, warn)) })\n`,
);
// The admin's words: English with the page, each other language a file fetched when a reader chooses it.
const words = JSON.parse(readFileSync(join(admin, "i18n.json"), "utf8")) as Record<string, any>;
const tongues: string[] = words.locales ?? [...new Set(Object.values(words).flatMap((e: any) => (e && typeof e === "object" && !Array.isArray(e) ? Object.keys(e) : [])))];
mkdirSync(join(release, "i18n"), { recursive: true });
const english: Record<string, unknown> = { locales: tongues };
const byTongue: Record<string, Record<string, string>> = {};
for (const [key, entry] of Object.entries(words)) {
  if (key === "locales" || !entry || typeof entry !== "object") continue;
  if (entry.en !== undefined) english[key] = { en: entry.en };
  for (const [l, text] of Object.entries(entry as Record<string, string>)) if (l !== "en") (byTongue[l] ??= {})[key] = text;
}
for (const [l, texts] of Object.entries(byTongue)) writeFileSync(join(release, "i18n", `${l}.json`), JSON.stringify(texts));
writeFileSync(
  join(release, "i18n-table.ts"),
  "// Made by scripts/build-admin.ts: English with the page, the other languages fetched when chosen.\n" +
    `import english from "./i18n/en.json" with { type: "json" }\n` +
    `export const table: Record<string, unknown> = english\n` +
    `export const languages: Record<string, () => Promise<Record<string, string>>> = {\n` +
    Object.keys(byTongue).map((l) => `  ${JSON.stringify(l)}: () => import("./i18n/${l}.json").then((m) => m.default),\n`).join("") +
    `}\n`,
);
writeFileSync(join(release, "i18n", "en.json"), JSON.stringify(english));
writeFileSync(join(release, "no-extensions.ts"), "// The release's extensions arrive later (see registry.ts): none to start with.\nexport default []\n");
writeFileSync(join(release, "no-stories.ts"), "export default []\n");
writeFileSync(join(release, "main.tsx"), `import "./registry"\nimport "../main"\n`);

// The page, with the registry first.
const html = readFileSync(join(admin, "index.html"), "utf8").replace(/src="\.\/main\.tsx"/, 'src="./.release/main.tsx"');
if (!html.includes(".release/main.tsx")) throw new Error("admin/index.html: its script is not ./main.tsx");
writeFileSync(join(admin, "index.release.html"), html);

// Bundled with the aliases the dev server uses (`@/` the admin's, then the kit's), the extensions to come later.
const isFile = (p: string) => {
  try {
    return statSync(p).isFile();
  } catch {
    return false;
  }
};
const resolveAlias = (spec: string) => {
  for (const base of [admin, kit]) for (const end of ["", ".ts", ".tsx", ".js", "/index.ts", "/index.tsx"]) if (isFile(join(base, spec.slice(2)) + end)) return join(base, spec.slice(2)) + end;
  return null;
};
// The core's addon (the newest build of it): it plans the chunks, and Updraft builds the stylesheet.
const target: string = JSON.parse(Bun.spawnSync(["cargo", "metadata", "--format-version", "1", "--no-deps"], { cwd: join(root, "host", "addon") }).stdout.toString()).target_directory;
const addon = ["sluurp_addon.dll", "libsluurp_addon.so", "libsluurp_addon.dylib"].flatMap((n) => ["debug", "release"].map((p) => join(target, p, n))).filter(existsSync).sort((a, b) => statSync(b).mtimeMs - statSync(a).mtimeMs)[0];
if (!addon) throw new Error("build the addon first: cargo build in host/addon");
const copy = join(tmpdir(), `sluurp-addon-${process.pid}.node`);
copyFileSync(addon, copy);
const core = require(copy);

// Built twice, as an app is (host/runtime/release-app.ts): the first build's chunks planned, then built as planned.
const aliases = {
  name: "sluurp-admin-release",
  setup(build: any) {
    build.onResolve({ filter: /^sluurp:extensions$/ }, () => ({ path: join(release, "no-extensions.ts") }));
    build.onResolve({ filter: /^sluurp:stories$/ }, () => ({ path: join(release, "no-stories.ts") }));
    build.onResolve({ filter: /^\.\/i18n-table$/ }, (args: any) => (resolve(args.importer) === resolve(admin, "i18n.ts") ? { path: join(release, "i18n-table.ts") } : undefined));
    build.onResolve({ filter: /^@\// }, (args: any) => {
      const p = resolveAlias(args.path);
      return p ? { path: p } : undefined;
    });
    build.onResolve({ filter: REACT_IMPORTS }, (args: any) => ({ path: reactFor(args.path, admin) }));
    build.onResolve({ filter: /^@sluurp\/(twist\/)?signals$/ }, () => ({ path: signalsFile() }));
    build.onResolve({ filter: CLIENT_IMPORTS }, (args: any) => {
      const file = clientFile(args.path, "browser");
      return file ? { path: file } : undefined;
    });
  },
};
const bundle = (plugins: any[], write: boolean) => Bun.build({
  entrypoints: [join(admin, "index.release.html")],
  outdir: write ? out : undefined,
  metafile: true,
  minify: true,
  splitting: true,
  sourcemap: "none",
  target: "browser",
  define: { "process.env.NODE_ENV": '"production"' },
  plugins: [aliases, ...plugins],
});
const first = await bundle([], false);
if (!first.success) {
  for (const l of first.logs) console.error(l);
  process.exit(1);
}
const script = join(release, "main.tsx");
// The registry's kit modules load only when an app's extensions ask for them: no say in the admin's first chunk.
const plan = planChunks(core, first.metafile as any, script, [join(release, "registry-map.ts")]);
// Written into an empty folder: every file in it is embedded, so an earlier build's chunks would ship too.
rmSync(out, { recursive: true, force: true });
const result = await bundle([planPlugin(plan, script, first.metafile as any)], true);
console.log(`admin: ${plan.said}`);
if (!result.success) {
  for (const l of result.logs) console.error(l);
  process.exit(1);
}
rmSync(join(admin, "index.release.html"));

// The icons the extensions may use, every one: built apart, or Bun keeps them all in the admin's first chunk (the
// registry's import of the whole set and the admin's own imports of a few are one module there). Its React is the
// page's, as an extension's is.
const react = names["react"]!.filter((n) => n !== "default" && /^[A-Za-z_$][\w$]*$/.test(n));
const icons = await Bun.build({
  entrypoints: [shared.get("lucide-react")!],
  target: "browser",
  format: "esm",
  minify: true,
  define: { "process.env.NODE_ENV": '"production"' },
  plugins: [
    {
      name: "sluurp-admin-react",
      setup(build: any) {
        build.onResolve({ filter: /^react$/ }, () => ({ path: "react", namespace: "sluurp-admin" }));
        build.onLoad({ filter: /.*/, namespace: "sluurp-admin" }, () => ({
          contents: `const m = globalThis.__sluurpAdmin.react;\nexport default m.default;\nexport const { ${react.join(", ")} } = m;\n`,
          loader: "js",
        }));
      },
    },
  ],
});
if (!icons.success) {
  for (const l of icons.logs) console.error(l);
  process.exit(1);
}
writeFileSync(join(out, "lucide.js"), await icons.outputs[0]!.text());

// Its stylesheet: Updraft over the admin's and the kit's files.
writeFileSync(join(out, "_app.css"), core.tailwind(join(admin, "styles.css"), admin));
// And its theme, whole (shadcn's part read in, Tailwind's left to Updraft, which has it): the server builds the
// stylesheet from it again with the extensions' classes, the admin's read from its bundle.
const kitStyles = readFileSync(join(kit, "styles.css"), "utf8").replace(/@import\s+["']shadcn\/tailwind\.css["'];?/, () => readFileSync(Bun.resolveSync("shadcn/tailwind.css", kit), "utf8"));
const adminStyles = readFileSync(join(admin, "styles.css"), "utf8").replace(/^@(import|source)\s.*$/gm, "");
writeFileSync(join(out, "theme.css"), `${kitStyles}\n${adminStyles}`);
writeFileSync(join(out, "shared.json"), JSON.stringify({ names }));

// What the executable embeds: each file, by its path under /_/.
const files = walk(out, out).length ? readdirSync(out, { recursive: true, withFileTypes: true }).filter((e) => e.isFile() && e.name !== "files.ts").map((e) => relative(out, join(e.parentPath, e.name)).replace(/\\/g, "/")) : [];
writeFileSync(
  join(out, "files.ts"),
  "// Made by scripts/build-admin.ts: the release's admin, embedded in the executable.\n" +
    "// @ts-nocheck: Bun's file imports, which TypeScript does not know (the exports are typed).\n" +
    files.map((f, i) => `import f${i} from ${JSON.stringify(`./${f}`)} with { type: "file" };\n`).join("") +
    `export const files: Record<string, string> = { ${files.map((f, i) => `${JSON.stringify(f)}: f${i}`).join(", ")} };\n`,
);
console.log(`admin: ${files.length} files in ${relative(root, out)}, ${specs.length} shared modules`);

// What an extension's editor reads for `@/…`: the admin's and the kit's declarations, made from their sources and
// embedded, written into each app's .sluurp/admin while developing (host/runtime/client-package.ts).
const types = join(root, "host", "admin-types");
rmSync(types, { recursive: true, force: true });
const tsgo = join(root, "host", "packages", "node_modules", ".bin", process.platform === "win32" ? "tsgo.exe" : "tsgo");
const emitted = Bun.spawnSync([tsgo, "-p", admin, "--declaration", "--emitDeclarationOnly", "--noEmit", "false", "--rootDir", root, "--outDir", types], { stdout: "pipe", stderr: "pipe" });
const declared = existsSync(types) ? readdirSync(types, { recursive: true, withFileTypes: true }).filter((e) => e.isFile() && e.name.endsWith(".d.ts")).map((e) => relative(types, join(e.parentPath, e.name)).replace(/\\/g, "/")) : [];
if (!declared.length) {
  console.error(`admin: no declarations made\n${emitted.stdout}${emitted.stderr}`);
  process.exit(1);
}
writeFileSync(
  join(types, "files.ts"),
  "// Made by scripts/build-admin.ts: the admin's and the kit's declarations, for extensions' editors.\n" +
    "// @ts-nocheck: Bun's file imports, which TypeScript does not know (the exports are typed).\n" +
    declared.map((f, i) => `import f${i} from ${JSON.stringify(`./${f}`)} with { type: "file" };\n`).join("") +
    `export const files: Record<string, string> = { ${declared.map((f, i) => `${JSON.stringify(f)}: f${i}`).join(", ")} };\n`,
);
console.log(`admin: ${declared.length} declarations in ${relative(root, types)}`);
