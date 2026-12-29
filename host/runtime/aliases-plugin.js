// A Bun bundler plugin for the React apps' dev server: their import aliases (tsconfig `paths`, such as shadcn's `@/*`)
// resolved from the disk each time, so a file made while the server runs is found. Each import is resolved with the
// aliases of the folder it is written in (the app, Sluurp's admin, the kit the admin is built from), so `@/…` in one
// never reaches into another. Written beside aliases.json (each folder and its aliases) by the host, and named in the
// bunfig it starts Bun with.
//
// It also answers `sluurp:extensions` and `sluurp:stories` with the modules the host keeps of them in memory (the admin's
// extensions: each file in the app's `admin/` folder and in each plugin's). Those files are the admin's: React and
// `@/…` in them are the admin's own. A stored plugin's files (in the core's store, not the app's folder; see
// runtime/vfs.ts) are loaded through the core.
import { existsSync, readdirSync, readFileSync, realpathSync, statSync } from "node:fs";
import { dirname, join, resolve, sep } from "node:path";

const config = JSON.parse(readFileSync(join(import.meta.dir, "aliases.json"), "utf8"));
const roots = config.roots
  .map(({ app, aliases }) => ({ app: resolve(app), aliases }))
  // The deepest first: a folder inside another is its own.
  .sort((a, b) => b.app.length - a.app.length);
const admin = config.admin ? resolve(config.admin) : null;
const app = config.app ? resolve(config.app) : null;
const extensions = config.extensions ?? null;
const stories = config.stories ?? null;
const signals = config.signals ?? null;
// React's module names, each Twist's.
const react = config.react ?? null;
// Sluurp's client (@sluurp/client…, @sluurp/react), each name the server's own copy.
const client = config.client ?? null;
const ENDINGS = ["", ".ts", ".tsx", ".js", ".jsx", ".mjs", "/index.ts", "/index.tsx", "/index.js"];
// On the disk, or a plugin's file the store has (a plugin installed from a registry, a sealed one's opened code).
const file = (path) => {
  try {
    return statSync(path).isFile();
  } catch {
    return stored(path);
  }
};
const literal = (text) => text.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
const compile = (from) => {
  const star = from.indexOf("*");
  return { star, filter: new RegExp(star < 0 ? `^${literal(from)}$` : `^${literal(from.slice(0, star))}(.*)${literal(from.slice(star + 1))}$`) };
};
const inside = (path, dir) => path === dir || path.startsWith(dir + sep);

// The core, for a stored plugin's files: in this process (set by host/main.ts).
const core = () => globalThis.__sluurpVfsCore ?? null;
const stored = (path) => !existsSync(path) && !!core()?.vfsIsFile(path);
/** A file's text, from the disk or else the store. */
const textOf = (path) => (stored(path) ? core().vfsRead(path).toString("utf8") : readFileSync(path, "utf8"));
/** The folders extensions are on the disk: the app's `admin/`, then each linked plugin's. */
const extensionDirs = () => {
  if (!app) return [];
  const plugins = join(app, "plugins");
  const each = existsSync(plugins) ? readdirSync(plugins).map((p) => ({ dir: join(plugins, p, "admin"), plugin: p })) : [];
  return [{ dir: join(app, "admin"), plugin: null }, ...each].filter((d) => existsSync(d.dir));
};
// A plugin linked into the app (a junction, a symlink) is read from where it really is: both places are its. A stored
// one's files are under the app's `plugins/`, in memory.
const isExtension = (path) =>
  (app && inside(path, join(app, "plugins")) && stored(path)) || extensionDirs().some((d) => inside(path, d.dir) || inside(path, realpathSync(d.dir)));

/**
 * A Sluurp package, by the link to it in a `node_modules` above the admin rather than where Bun keeps it: a package
 * installed from a local file is kept in a folder named with its relative path (`@sluurp+react@..+host+…`), and Bun's
 * bundler refuses a plugin's path with `..` in it, though it is only a folder's name.
 */
function linked(spec) {
  const m = /^(@sluurp\/[\w-]+)(\/.*)?$/.exec(spec);
  if (!m) return null;
  for (let dir = admin; ; dir = join(dir, "..")) {
    const pkg = join(dir, "node_modules", m[1]);
    if (existsSync(join(pkg, "package.json"))) {
      const meta = JSON.parse(readFileSync(join(pkg, "package.json"), "utf8"));
      const sub = m[2] ? `.${m[2]}` : ".";
      const exported = meta.exports?.[sub];
      const entry = typeof exported === "string" ? exported : (exported?.import ?? exported?.default ?? (sub === "." ? (meta.module ?? meta.main ?? "index.js") : sub));
      for (const end of ENDINGS) if (file(join(pkg, entry) + end)) return join(pkg, entry) + end;
      return null;
    }
    if (join(dir, "..") === dir) return null;
  }
}

/**
 * The files of an app loaded with its page: its `index.html`'s module script and every file of the app's that one
 * imports statically, and so on — not what a dynamic `import()` fetches when it is needed (a screen, a plugin).
 */
function loadedWithPage(dir) {
  const root = roots.find((r) => r.app === resolve(dir));
  const html = readFileSync(join(dir, "index.html"), "utf8");
  const start = /<script[^>]+type=["']module["'][^>]*src=["']\.?\/?([^"']+)["']/i.exec(html)?.[1];
  const seen = new Set();
  const visit = (path) => {
    if (!path || seen.has(path) || !inside(path, resolve(dir)) || inside(path, join(dir, "node_modules"))) return;
    seen.add(path);
    const source = textOf(path);
    for (const m of source.matchAll(/^\s*(?:import|export)\s+(?:type\s+)?(?:[^'";]*?\s+from\s+)?["']([^"']+)["']/gm)) {
      if (/^\s*(?:import|export)\s+type\b/.test(m[0])) continue;
      const spec = m[1];
      let base = null;
      if (spec.startsWith(".")) base = join(dirname(path), spec);
      else for (const [from, to] of root?.aliases ?? []) {
        const { star, filter } = compile(from);
        const hit = filter.exec(spec);
        if (hit) base = join(root.app, to[0].replace("*", star < 0 ? "" : hit[1]));
        if (base) break;
      }
      if (!base) continue;
      const found = ENDINGS.map((end) => base + end).find(file);
      if (found) visit(resolve(found));
    }
  };
  if (start) visit(resolve(join(dir, start)));
  return [...seen];
}

export default {
  name: "sluurp-aliases",
  setup(build) {
    if (react) build.onResolve({ filter: /^(react(-dom|-redux)?|use-sync-external-store)(\/.*)?$/ }, (args) => (react[args.path] ? { path: react[args.path] } : undefined));
    // One copy of the signals (Twist's): two would run each other's effects.
    // (Published plugins still import it as @sluurp/signals: the same one copy.)
    if (signals) build.onResolve({ filter: /^@sluurp\/(twist\/)?signals$/ }, () => ({ path: signals }));
    if (client) build.onResolve({ filter: /^@sluurp\/(client|react)(\/[\w-]+)?$/ }, (args) => (client[args.path] ? { path: client[args.path] } : undefined));
    // One handler for every pattern any folder has; which folder's apply depends on who imports.
    // React aside: a module of React's that so much as passes through a plugin's resolver is one Bun's hot updates
    // cannot accept, so every edit reloads the page. Each file has the React beside it; an extension the admin's (below).
    const patterns = [...new Set(roots.flatMap((r) => r.aliases.map(([from]) => from)))].filter((p) => !/^react(-dom)?(\/\*)?$/.test(p) && !/^\*/.test(p));
    for (const from of patterns) {
      const { filter } = compile(from);
      build.onResolve({ filter }, (args) => {
        const importer = args.importer ? resolve(args.importer) : "";
        // An extension's imports are the admin's.
        const root = admin && isExtension(importer) ? roots.find((r) => r.app === admin) : roots.find((r) => inside(importer, r.app));
        if (!root) return undefined;
        const entry = root.aliases.find(([f]) => f === from);
        if (!entry) return undefined;
        const { star } = compile(from);
        const rest = star < 0 ? "" : filter.exec(args.path)[1];
        for (const target of entry[1]) {
          const base = join(root.app, target.replace("*", rest));
          for (const end of ENDINGS) if (file(base + end)) return { path: base + end };
        }
        return undefined;
      });
    }
    // An app's words, split as it is bundled: `sluurp:i18n/except:billing,chat` is its `i18n.json` without those groups
    // (keys before their first `.` or `|`) — but for the few of theirs that the files loaded with the page name — and `sluurp:i18n/billing,chat` is just those groups, for the screens that use them.
    // `sluurp:i18n-version` is a hash of the file, for the server to say when what it publishes is no different.
    build.onResolve({ filter: /^sluurp:i18n(-version|\/[\w:,-]+)$/ }, (args) => {
      const importer = args.importer ? resolve(args.importer) : "";
      const root = roots.find((r) => inside(importer, r.app));
      return root ? { path: `${join(root.app, "i18n.json")}#${args.path.slice("sluurp:i18n".length)}`, namespace: "sluurp-i18n" } : undefined;
    });
    build.onLoad({ filter: /.*/, namespace: "sluurp-i18n" }, (args) => {
      const [file, spec] = args.path.split("#");
      const text = readFileSync(file, "utf8");
      if (spec === "-version") return { contents: `export default ${JSON.stringify(new Bun.CryptoHasher("sha256").update(text).digest("hex"))};\n`, loader: "js" };
      const table = JSON.parse(text);
      const group = (key) => key.split(/[.|]/)[0];
      const except = spec.startsWith("/except:");
      const groups = new Set(spec.slice(except ? 8 : 1).split(",").filter(Boolean));
      const picked = {};
      if (except) {
        // The keys of the groups left out that the files loaded with the page name, as written: kept.
        const eager = loadedWithPage(dirname(file)).map(textOf);
        const named = (key) => eager.some((t) => t.includes(`"${key}"`) || t.includes(`"${key}|`) || t.includes(`'${key}'`));
        for (const [key, entry] of Object.entries(table)) if (key === "locales" || !groups.has(group(key)) || named(key)) picked[key] = entry;
      } else {
        for (const [key, entry] of Object.entries(table)) if (groups.has(group(key))) picked[key] = entry;
      }
      return { contents: `export default ${JSON.stringify(picked)};\n`, loader: "js" };
    });

    // A stored plugin's files: from the core, and its relative imports found there.
    const ends = ["", ".ts", ".tsx", ".js", ".jsx", ".mjs", "/index.ts", "/index.tsx", "/index.js"];
    // Its relative imports made whole here, each the stored file it names (loaded by this again): a hook on relative
    // paths breaks this bundler's own (an app's `./main.tsx` is no longer found), however little it takes.
    const loaders = { ts: "ts", tsx: "tsx", js: "js", jsx: "jsx", mjs: "js", json: "json", css: "css" };
    // Named whole (the extensions' list, or made whole below): found in the store, as no file on the disk is.
    build.onResolve({ filter: /^([A-Za-z]:)?[\\/].*[\\/]plugins[\\/]/ }, (args) => (stored(resolve(args.path)) ? { path: resolve(args.path) } : undefined));
    build.onLoad({ filter: /[\\/]plugins[\\/]/ }, (args) => {
      if (!stored(args.path)) return undefined;
      const bytes = core().vfsRead(args.path);
      if (!bytes) return undefined;
      const ext = args.path.split(".").pop();
      // As Bun reads a file of the disk (see vfs.ts): by its import's `type` or its extension, else an asset (a font,
      // a picture), its bytes as they are.
      const given = args.with?.type;
      const loader = (given === "file" ? undefined : given === "text" || given === "json" ? given : loaders[ext]) ?? (ext === "txt" ? "text" : "file");
      if (loader === "file") return { contents: new Uint8Array(bytes), loader };
      let contents = bytes.toString("utf8");
      if (/^(ts|tsx|js|jsx|mjs)$/.test(ext)) {
        const whole = (spec) => {
          const base = join(dirname(args.path), spec);
          const found = ends.map((end) => base + end).find((p) => core().vfsIsFile(p));
          return found ? found.replace(/\\/g, "/") : spec;
        };
        contents = contents.replace(/(\bfrom\s*|\bimport\s*\(?\s*)(["'])(\.\.?\/[^"']+)\2/g, (_, lead, q, spec) => `${lead}${q}${whole(spec)}${q}`);
        if (admin && isExtension(args.path)) contents = theAdmins(contents);
      }
      return { contents, loader };
    });

    if (!admin) return;

    // The kit's own files, whoever imports them (a plugin's React code, drawn in an app and in the admin alike): never
    // an app's shadcn copies, so the same component is the same module everywhere.
    const kitDir = join(admin, "..", "kit");
    build.onResolve({ filter: /^@sluurp\/kit\/.+$/ }, (args) => {
      const base = join(kitDir, args.path.slice("@sluurp/kit/".length));
      for (const end of ENDINGS) if (file(base + end)) return { path: base + end };
      return undefined;
    });
    // One React on the admin's page: an extension's code (a plugin's editor) meets the admin's components there, and two
    // copies of React do not share hooks. Its imports of React, and its JSX, are made the admin's as it is loaded: never
    // through a resolver (see above).
    // (With Sluurp's React on: that one, which the admin's own code gets too.)
    const adminReact = react ? "react" : dirname(Bun.resolveSync("react/package.json", admin)).replace(/\\/g, "/");
    const reactPath = (spec) => (react?.[spec] ?? Bun.resolveSync(spec, admin)).replace(/\\/g, "/");
    const theAdmins = (text) =>
      `/** @jsxImportSource ${adminReact} */\n` +
      text.replace(/(\bfrom\s*|\bimport\s*\(?\s*)(["'])(react|react-dom)(\/[^"']*)?\2/g, (_, lead, q, name, sub) => `${lead}${q}${reactPath(name + (sub ?? ""))}${q}`);
    const ownCode = (path) => /\.(tsx|ts|jsx|js|mjs)$/.test(path);
    const story = (path) => app && inside(path, app) && /\.stories\.(tsx|jsx|ts|js)$/.test(path);
    // On the disk: the app's `admin/` and `*.stories.tsx` files, and each linked plugin's `admin/`, wherever it is.
    if (app) {
      const dirs = [join(app, "admin"), ...extensionDirs().flatMap((d) => [d.dir, realpathSync(d.dir)])];
      const under = [...new Set(dirs)].map((d) => literal(d.replace(/\\/g, "/")).replace(/\//g, "[\\\\/]")).join("|");
      const filter = new RegExp(`^(${under})[\\\\/].*\\.(tsx|ts|jsx|js|mjs)$|\\.stories\\.(tsx|jsx|ts|js)$`, "i");
      build.onLoad({ filter }, (args) => {
        const path = resolve(args.path);
        if (stored(path) || !(isExtension(path) || story(path))) return undefined;
        const ext = path.split(".").pop();
        return { contents: theAdmins(readFileSync(path, "utf8")), loader: ext === "mjs" ? "js" : ext };
      });
    }
    // A file of the app's with server functions: what the browser gets has a call where each `"use server"` body is
    // (the core's rpc, which the host hands over), never the body itself.
    if (app) {
      const filter = new RegExp(`^${literal(app.replace(/\\/g, "/")).replace(/\//g, "[\\\\/]")}[\\\\/].*\\.(tsx|ts|jsx|js|mjs)$`, "i");
      build.onLoad({ filter }, (args) => {
        const toBrowser = globalThis.__sluurpRpcForBrowser;
        const path = resolve(args.path);
        if (!toBrowser || /[\\/]node_modules[\\/]/.test(path) || stored(path)) return undefined;
        const text = readFileSync(path, "utf8");
        if (!text.includes("use server")) return undefined;
        const ext = path.split(".").pop();
        return { contents: toBrowser(text, path.slice(app.length + 1).replace(/\\/g, "/")), loader: ext === "mjs" ? "js" : ext };
      });
    }
    // React, and the admin's packages, in an extension: the admin's copies.
    // Sluurp's packages by one path for every file, so each is loaded once: their signals are one set of signals.
    build.onResolve({ filter: /^@sluurp\/[\w-]+(\/.*)?$/ }, (args) => {
      const importer = args.importer ? resolve(args.importer) : "";
      if (!isExtension(importer) && !roots.some((r) => inside(importer, r.app) && r.app !== app)) return undefined;
      const path = linked(args.path);
      return path ? { path } : undefined;
    });
    // lucide-react as its one-file build, for every file: its ESM entry is a barrel Bun trims to the icons it saw used,
    // and some it misses (an extension's, resolved here) come back undefined. The copy beside the importer.
    build.onResolve({ filter: /^lucide-react$/ }, (args) => {
      const from = args.importer && isExtension(resolve(args.importer)) ? admin : args.importer ? dirname(resolve(args.importer)) : admin;
      return { path: join(dirname(Bun.resolveSync("lucide-react/package.json", from)), "dist", "cjs", "lucide-react.js") };
    });
    // Every package an extension names (React, cn, …): the admin's copy, the one the admin itself draws with. Its JSX
    // too, whatever the tsconfig beside the plugin says: an extension is React.
    // (Not react-refresh, which Bun adds itself: a plugin that so much as matches it leaves it unresolved.)
    build.onResolve({ filter: /^(?![./]|@\/|sluurp:|react-refresh|react($|\/)|react-dom($|\/))[^:]+$/ }, (args) => {
      // An app's story file too: it is drawn in the admin's Storyboard, with the admin's React.
      const importer = args.importer ? resolve(args.importer) : "";
      if (!importer || !(isExtension(importer) || (app && inside(importer, app) && /\.stories\.(tsx|jsx|ts|js)$/.test(importer)))) return undefined;
      return { path: Bun.resolveSync(args.path, admin) };
    });

    // The extensions and the app's own stories (for the Storyboard): the host's modules of them, in memory, or none.
    const virtual = () => globalThis.__sluurpVirtual ?? new Map();
    // As the files the host keeps of them (under the temp folder): this bundler loads a module only from a file.
    const asFile = (name, wanted) => {
      const file = wanted && globalThis.__sluurpVirtualFiles?.get(name);
      return file ? { path: file } : { path: name, namespace: wanted ? "sluurp-virtual" : "sluurp-none" };
    };
    build.onResolve({ filter: /^sluurp:extensions$/ }, () => asFile("sluurp:extensions", extensions));
    build.onResolve({ filter: /^sluurp:stories$/ }, () => asFile("sluurp:stories", stories));
    // Its imports are whole paths: an extension's file, wherever it is.
    build.onLoad({ filter: /.*/, namespace: "sluurp-virtual" }, (args) => ({ contents: virtual().get(args.path) ?? "export default [];\n", loader: "js", resolveDir: app ?? undefined }));
    build.onLoad({ filter: /.*/, namespace: "sluurp-none" }, () => ({ contents: "export default [];\n", loader: "js" }));

  },
};
