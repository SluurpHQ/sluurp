// A React app on Bun: its index.html bundled by Bun (with React Fast Refresh in development, so an edit shows
// without a reload or a rebuild of anything else), the stylesheet its components.json names (shadcn's own setting)
// built by Updraft and put first in its head, built again as its files change. An app is one when its package.json
// depends on React and it has an index.html; the rest (the API, files) stays the core's.
import { existsSync, mkdirSync, readdirSync, readFileSync, realpathSync, watch, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, relative, resolve, sep } from "node:path";
import { tailwind } from "./updraft.ts";
import { releaseApp, type Release } from "./release-app.ts";
import { vfs } from "./vfs.ts";
// Its source, written out for Bun to load: compiled into the host, it is not a file of its own.
import { texts } from "./embedded.ts";
import { OWN_REACT_MODULES, reactFor, signalsFile } from "./react-runtime.ts";
import { clientFile, clientSpecs } from "./client-package.ts";

type Core = { tailwind(input: string, base: string): string; finish(path: string, html: string, host?: string): Promise<string> };

/** Whether `app` is a React app with a page of its own. */
/** Where each of the app's plugins on the disk really is: a plugin linked in (a junction, a symlink) is kept elsewhere. */
export function linkedPlugins(app: string): string[] {
  const dir = join(app, "plugins");
  if (!existsSync(dir)) return [];
  return readdirSync(dir).filter((p) => existsSync(join(dir, p))).map((p) => realpathSync(join(dir, p)));
}

/** Modules made here and kept in memory, by the name they are imported as (`sluurp:extensions`): the app has no file of them. */
const virtual: Map<string, string> = ((globalThis as any).__sluurpVirtual ??= new Map());
/**
 * The same, as files, for Bun's development bundler, which loads a module only from a file under the folder it runs in
 * (one from a plugin's namespace, or from the temp folder, fails there): in the admin's own `node_modules/.cache`
 * (Sluurp's source, where the admin is developed), never in the app's folder.
 */
const virtualFiles: Map<string, string> = ((globalThis as any).__sluurpVirtualFiles ??= new Map());
/** Where the admin being developed is (set by host/main.ts): its cache holds those files. */
export function adminCache(admin: string) {
  (globalThis as any).__sluurpAdminDir = admin;
}
function keep(name: string, app: string, text: string) {
  virtual.set(name, text);
  const admin: string | undefined = (globalThis as any).__sluurpAdminDir;
  // Not under `node_modules`: Bun takes what is there for a package's, neither watched nor part of hot updates, and an
  // extension's edit could not reach the admin's `accept` of the list through it.
  const base = admin ? join(admin, ".sluurp", "modules") : join(tmpdir(), "sluurp-bun", "modules");
  const file = join(base, Bun.hash(app).toString(36), `${name.replace(/\W+/g, "-")}.ts`);
  mkdirSync(dirname(file), { recursive: true });
  if (!existsSync(file) || readFileSync(file, "utf8") !== text) writeFileSync(file, text);
  virtualFiles.set(name, file);
}

/** The deepest folder holding all of these. */
export function commonFolder(paths: string[]): string {
  const split = paths.map((p) => resolve(p).split(sep));
  const first = split[0]!;
  let n = 0;
  while (n < first.length && split.every((s) => s[n]?.toLowerCase() === first[n]!.toLowerCase())) n++;
  return first.slice(0, n).join(sep) || sep;
}

/** An app written in React: its package.json names React (a single-page app or routes and islands). */
export function usesReact(app: string) {
  if (!existsSync(join(app, "package.json"))) return false;
  const pkg = JSON.parse(readFileSync(join(app, "package.json"), "utf8"));
  return !!(pkg.dependencies?.react ?? pkg.devDependencies?.react);
}

export function isReactApp(app: string) {
  return existsSync(join(app, "index.html")) && usesReact(app);
}

/** JSON with comments and trailing commas, as tsconfig.json is written: both taken out, strings left as they are. */
function jsonc(text: string) {
  let out = "";
  for (let i = 0; i < text.length; i++) {
    const c = text[i]!;
    if (c === '"') {
      let j = i + 1;
      while (j < text.length && text[j] !== '"') j += text[j] === "\\" ? 2 : 1;
      out += text.slice(i, j + 1);
      i = j;
    } else if (c === "/" && text[i + 1] === "/") i = text.indexOf("\n", i) < 0 ? text.length : text.indexOf("\n", i) - 1;
    else if (c === "/" && text[i + 1] === "*") i = text.indexOf("*/", i + 2) + 1;
    else out += c;
  }
  return JSON.parse(out.replace(/,(\s*[}\]])/g, "$1"));
}

/** The app's import aliases: its tsconfig's `paths` (such as shadcn's `@/*`), each pattern with one `*` at most. */
function aliasesOf(app: string): [string, string[]][] {
  try {
    return Object.entries((jsonc(readFileSync(join(app, "tsconfig.json"), "utf8")).compilerOptions?.paths ?? {}) as Record<string, string[]>);
  } catch {
    return [];
  }
}

// Written for the admin before React: left out until it is ported.
const CLASSIC = /from\s+["'](sluurp\/(kit|ui|reactive|admin)|sluurp\/admin\/)/;

/**
 * The admin's extensions, as a module importing each: the files of the app's `admin/` folder and of each plugin's
 * (from the core's store, see vfs.ts). Kept in memory as `sluurp:extensions`, made again whenever an extension is
 * added, taken away, or ported. Returns the name it is imported as.
 */
export function keepExtensions(app: string, watching = true): string {
  const name = "sluurp:extensions";
  const dirs = () => {
    const plugins = join(app, "plugins");
    const each = vfs.readdir(plugins).filter((p) => p.dir).map((p) => ({ dir: join(plugins, p.name, "admin"), plugin: p.name as string | null }));
    return [{ dir: join(app, "admin"), plugin: null as string | null }, ...each].filter((d) => vfs.isDir(d.dir));
  };
  const write = () => {
    const found: { name: string; plugin: string | null; path: string }[] = [];
    for (const { dir, plugin } of dirs()) {
      for (const name of vfs.readdir(dir).filter((e) => !e.dir).map((e) => e.name).sort()) {
        if (!/\.(tsx|ts|jsx|js)$/.test(name) || name.includes(".test.")) continue;
        const path = join(dir, name);
        if (CLASSIC.test(vfs.text(path) ?? "")) continue;
        const stem = name.replace(/\.\w+$/, "");
        // An app's `admin/report.tsx` is "report"; a plugin's own file (named after it, or index) is the plugin's name.
        found.push({ name: plugin ? (stem === plugin || stem === "index" ? plugin : `${plugin}-${stem}`) : stem, plugin, path });
      }
    }
    const text =
      "// Made by Sluurp: the admin's extensions. Not to be edited.\n" +
      found.map((e, i) => `import * as e${i} from ${JSON.stringify(e.path.replace(/\\/g, "/"))};\n`).join("") +
      `export default [${found.map((e, i) => `{ name: ${JSON.stringify(e.name)}, plugin: ${JSON.stringify(e.plugin)}, module: e${i} }`).join(", ")}];\n`;
    keep(name, app, text);
  };
  write();
  if (!watching) return name;
  let soon: Timer | undefined;
  // The plugins where they really are too: a plugin linked in is not watched through its link.
  for (const dir of new Set([join(app, "admin"), join(app, "plugins"), ...linkedPlugins(app).map((p) => join(p, "admin"))])) {
    if (!existsSync(dir)) continue;
    watch(dir, { recursive: true }, (_, file) => {
      if (file && !/\.(tsx|ts|jsx|js)$/.test(String(file))) return;
      clearTimeout(soon);
      soon = setTimeout(write, 100);
    });
  }
  return name;
}

/**
 * Bun's settings for serving React apps: a bunfig naming a plugin that resolves each folder's import aliases from the
 * disk each time, so a file made while the server runs is found (Bun's own resolution keeps a folder as it first saw
 * it). `folders` are the app, Sluurp's admin and the kit it is built from: an import uses the aliases of the folder
 * it is written in. The admin's extensions are found in `app` (its `admin/` folder and its plugins'). Written to the
 * system's temporary folder at each start: the app has no file of its own for it.
 */
export function bunConfig(folders: string[], { admin = null, app = null }: { admin?: string | null; app?: string | null } = {}): string {
  const dir = join(tmpdir(), "sluurp-bun", Bun.hash([...folders, admin, app].join("|")).toString(36));
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "aliases-plugin.js"), texts.aliasesPlugin);
  // The admin's extensions and the app's stories, by the names they are imported as: made in memory by the process
  // that serves them (see `keepExtensions`), none without both an admin and an app.
  const extensions = admin && app ? "sluurp:extensions" : null;
  const stories = admin && app ? "sluurp:stories" : null;
  // Where each of React's modules is Twist's.
  const react = Object.fromEntries(OWN_REACT_MODULES.map((m) => [m, reactFor(m, app ?? dir)]));
  // And Sluurp's client, the server's own copy.
  const client = Object.fromEntries(clientSpecs().map((s) => [s, clientFile(s, "browser")]));
  writeFileSync(join(dir, "aliases.json"), JSON.stringify({ roots: folders.map((f) => ({ app: f, aliases: aliasesOf(f) })), admin, app, extensions, stories, react, client, signals: signalsFile() }));
  const config = join(dir, "bunfig.toml");
  writeFileSync(config, `[serve.static]\nplugins = [${JSON.stringify(join(dir, "aliases-plugin.js").replace(/\\/g, "/"))}]\n`);
  return config;
}

/**
 * Why Bun's page came back empty: in production Bun bundles it once and says nothing when that fails. Built again
 * here, with the same plugin and settings, for its errors and where each is.
 */
async function whyEmpty(app: string): Promise<string> {
  const config = /--config=(\S+)/.exec(process.env.BUN_OPTIONS ?? "")?.[1];
  const plugins = config ? [(await import(join(dirname(config), "aliases-plugin.js"))).default] : [];
  const r = await Bun.build({ entrypoints: [join(app, "index.html")], plugins, minify: true, target: "browser", throw: false, outdir: join(tmpdir(), "sluurp-why") });
  return r.logs.map((l: any) => (l.position ? `${l.message} (${l.position.file}:${l.position.line})` : String(l))).join("\n") || "no error given";
}

/**
 * Bun's page, once Bun has finished bundling it. While it bundles anew (a file added), it still hands out the page it
 * had, whose script now only says "reload": a page loaded then reloads over and over until the browser stops it, and
 * stays blank. In development the page is asked again until its script is a real one (two minutes at most).
 */
async function current(server: string, route: string, dev: boolean): Promise<string> {
  for (let waited = 0; ; waited += 250) {
    const html = await (await fetch(`${server}${route}`)).text();
    const script = dev && /src="(\/_bun\/client\/[^"]+\.js)"/.exec(html)?.[1];
    if (!script || waited >= 120_000) return html;
    // Its first bytes are enough: the stub is a line, a real script megabytes.
    const reader = (await fetch(`${server}${script}`)).body!.getReader();
    const first = new TextDecoder().decode((await reader.read()).value ?? new Uint8Array());
    void reader.cancel();
    if (!first.startsWith("try{location.reload()}")) return html;
    await Bun.sleep(250);
  }
}

/**
 * A stylesheet that is `entry` with `sources` scanned for classes too, and `classes` (stored plugins' words, see
 * `storedClasses`) as they are: written to the temp folder, where Updraft reads it, never into the app.
 */
function withSources(entry: string, sources: string[], classes: string): string {
  const out = join(tmpdir(), "sluurp-css", Bun.hash(entry + sources.join("|")).toString(36), "admin.css");
  const slash = (p: string) => p.replace(/\\/g, "/");
  const inline = classes ? `@source inline(${JSON.stringify(classes)});\n` : "";
  const text = `/* Made by Sluurp: the admin's stylesheet, and its extensions scanned for classes. Not to be edited. */\n@import "${slash(entry)}";\n${sources.map((s) => `@source "${slash(s)}";\n`).join("")}${inline}`;
  mkdirSync(dirname(out), { recursive: true });
  if (!existsSync(out) || readFileSync(out, "utf8") !== text) writeFileSync(out, text);
  return out;
}

/** Whether a word's brackets close, as every class's do: one that opens a `[` and does not (`glyphs[src.slice`) would
 *  run on into the words after it in `@source inline()`, and their classes would be lost. */
const balanced = (word: string) => {
  let depth = 0;
  for (const c of word) {
    if (c === "[" || c === "(") depth++;
    else if (c === "]" || c === ")") depth--;
    if (depth < 0) return false;
  }
  return depth === 0;
};

/** The words of the stored plugins' admin code (in memory, where Updraft cannot scan): candidates for classes. */
export function storedClasses(app: string): string {
  const words = new Set<string>();
  const walk = (dir: string) => {
    for (const e of vfs.readdir(dir)) {
      const path = join(dir, e.name);
      if (e.dir) walk(path);
      else if (/\.(tsx|ts|jsx|js)$/.test(e.name) && !existsSync(path)) for (const w of (vfs.text(path) ?? "").split(/[\s"'`{}()<>;,]+/)) if (/^[\w:@[\]\/.#%!&*-]+$/.test(w) && w.length < 80 && balanced(w)) words.add(w);
    }
  };
  for (const p of vfs.readdir(join(app, "plugins")).filter((p) => p.dir)) {
    walk(join(app, "plugins", p.name, "admin"));
    // A sealed one's code cannot be read for them: its release lists them (classes.txt).
    for (const w of (vfs.text(join(app, "plugins", p.name, "classes.txt")) ?? "").split(/\s+/)) if (w) words.add(w);
  }
  return [...words].join(" ");
}

/**
 * The app's own stories (each `*.stories.tsx` under it, its packages and plugins aside), as one module the
 * admin's Storyboard imports as `sluurp:stories`: kept in step while the server runs.
 */
export function keepStories(app: string, watching = true): string {
  const name = "sluurp:stories";
  const skip = /(^|[\\/])(node_modules|\.sluurp|\.git|plugins|dist|target)([\\/]|$)/;
  const find = (dir: string, rel = ""): string[] =>
    readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
      const at = rel ? `${rel}/${e.name}` : e.name;
      if (skip.test(at)) return [];
      if (e.isDirectory()) return find(join(dir, e.name), at);
      return /\.stories\.(tsx|jsx|ts|js)$/.test(e.name) ? [at] : [];
    });
  const write = () => {
    const files = find(app).sort();
    const text =
      "// Made by Sluurp: the app's stories, for the admin's Storyboard. Not to be edited.\n" +
      files.map((f, i) => `import * as s${i} from ${JSON.stringify(join(app, f).replace(/\\/g, "/"))};\n`).join("") +
      `export default [${files.map((f, i) => `{ path: ${JSON.stringify(f)}, module: s${i} }`).join(", ")}];\n`;
    keep(name, app, text);
  };
  write();
  if (!watching) return name;
  let soon: Timer | undefined;
  watch(app, { recursive: true }, (_, file) => {
    if (!file || !/\.stories\.(tsx|jsx|ts|js)$/.test(String(file)) || skip.test(String(file))) return;
    clearTimeout(soon);
    soon = setTimeout(write, 100);
  });
  return name;
}

/** Where an app's admin extensions are on the disk: its `admin/` folder and each linked plugin's, where each really is. */
export function extensionFolders(app: string): string[] {
  const plugins = join(app, "plugins");
  const each = existsSync(plugins) ? readdirSync(plugins).map((p) => join(plugins, p, "admin")) : [];
  return [join(app, "admin"), ...each].filter((d) => existsSync(d)).map((d) => realpathSync(d));
}

/**
 * Serves the React app in `app` at `base` (`/` for the app; `/_/` for Sluurp's own admin, beside it): its page for
 * every address under `base` that is not a file's, its stylesheet at `${base}_app.css`.
 */
export async function spa(app: string, core: Core, dev: boolean, self: () => string, base = "/", sources: string[] = [], classes = "") {
  const own = base === "/";
  const pageRoute = own ? "/_app/page" : `/_app/page${base.replace(/\W+/g, "-").replace(/-$/, "")}`;
  const cssPath = `${base}_app.css`;
  let told: Promise<void> | null = null;
  const page = (await import(join(app, "index.html"))).default;
  const shadcn = existsSync(join(app, "components.json")) ? JSON.parse(readFileSync(join(app, "components.json"), "utf8")) : null;
  const own_entry = join(app, shadcn?.tailwind?.css ?? "styles.css");
  const styled = existsSync(own_entry);
  // Folders whose files use classes too (the admin's extensions, wherever each plugin really is), and the stored
  // plugins' words: the stylesheet is built from one that imports the app's and names them (see `withSources`).
  const entry = styled && (sources.length || classes) ? withSources(own_entry, sources, classes) : own_entry;

  // Built once in production; in development, again on the first ask after a change.
  let css: Promise<string> | null = null;
  const changed = new Set<ReadableStreamDefaultController>();
  if (dev && styled) {
    let soon: Timer | undefined;
    // The app's folder, and those its stylesheet imports from outside it (the admin's `@import "../kit/styles.css"`):
    // their rules, and the classes their files use, are in it too.
    const imported = [...readFileSync(own_entry, "utf8").matchAll(/@import\s+["'](\.[^"']+)["']/g)].map((m) => dirname(resolve(dirname(own_entry), m[1]!)));
    const folders = [app, ...imported.filter((d) => !resolve(d).startsWith(resolve(app))), ...sources];
    for (const folder of new Set(folders)) watch(folder, { recursive: true }, (_, file) => {
      if (!file || /(^|[\\/])(node_modules|\.git|\.sluurp)([\\/]|$)/.test(String(file))) return;
      clearTimeout(soon);
      soon = setTimeout(() => {
        css = null;
        for (const c of changed) c.enqueue("data: changed\n\n");
      }, 60);
    });
  }
  // In development: the stylesheet swapped for a new one once that has loaded, so a class just written is styled.
  // One stream per tab: a page framed in it hears the change from the page around it (a browser keeps six connections
  // to a server, and frames each holding one leave the next frames waiting).
  const restyle = `<script>{const b=new BroadcastChannel("sluurp-css${cssPath}"),swap=()=>{const all=[...document.querySelectorAll("link[data-app-css]")],o=all[all.length-1],n=o.cloneNode();n.href="${cssPath}?"+Date.now();n.onload=()=>all.forEach(l=>l.remove());o.after(n)};let top;try{top=parent===window||parent.location.origin!==location.origin}catch{top=true}b.onmessage=swap;if(top)new EventSource("${cssPath}/changes").onmessage=()=>{swap();b.postMessage(1)}}</script>`;
  // In development: Bun sends hot updates to a page by the route it says it is at (`n` and its address, matched against
  // Bun's pages). This page is Bun's at `pageRoute`, served at another address: it says so.
  // And a page whose script was only Bun's "reload" (it bundled anew between this page and its script being asked
  // for) loads again, a little later each time, rather than staying blank: the real script sets Bun's hot runtime.
  const route = `<script>{const s=WebSocket.prototype.send;WebSocket.prototype.send=function(d){return s.call(this,typeof d==="string"&&d[0]==="n"&&this.url.endsWith("/_bun/hmr")?"n${pageRoute}":d)};addEventListener("load",()=>{const k="sluurp.reloads",n=+sessionStorage.getItem(k)||0;if(globalThis[Symbol.for("bun:hmr")])return sessionStorage.removeItem(k);if(n<20){sessionStorage.setItem(k,n+1);setTimeout(()=>location.reload(),300*(n+1))}})}</script>`;
  const head = (dev ? route : "") + (styled ? `<link rel="stylesheet" href="${cssPath}" data-app-css>` : "") + (dev && styled ? restyle : "");

  // In production, the app bundled here as the server starts (split, compressed, kept for good); in development,
  // Bun's own route, which updates as files change.
  const release: Promise<Release | null> | null = dev
    ? null
    : releaseApp(app, base).catch((error) => (console.error(`The app in ${app} could not be bundled:\n${error.message ?? error}`), null));

  return {
    /** Bun's own routes, in development: the bundled page, asked for by `handle`, which finishes it. */
    routes: dev ? { [pageRoute]: page } : {},
    async handle(req: Request): Promise<Response | null> {
      const url = new URL(req.url);
      const built = release && (await release);
      if (built) {
        const file = built.serve(url.pathname, req.headers.get("accept-encoding") ?? "");
        if (file) return file;
      }
      if (url.pathname === cssPath && styled) {
        css ??= tailwind(core, entry);
        return new Response(await css, { headers: { "content-type": "text/css", "cache-control": dev ? "no-store" : "public, max-age=0, must-revalidate" } });
      }
      // In development, the kit's story files as written, for the admin's Storyboard to show (its Source).
      const story = dev && url.pathname.startsWith(`${base}_stories/`) && /^[\w-]+\.tsx?$/.exec(url.pathname.slice(base.length + 9))?.[0];
      if (story) {
        const file = join(app, "..", "kit", "stories", story);
        return existsSync(file) ? new Response(readFileSync(file, "utf8"), { headers: { "content-type": "text/plain; charset=utf-8", "cache-control": "no-store" } }) : new Response("", { status: 404 });
      }
      if (url.pathname === `${cssPath}/changes` && dev) {
        let me: ReadableStreamDefaultController;
        let beat: Timer;
        // A comment now and then: Bun ends a connection idle for ten seconds.
        const body = new ReadableStream({
          start: (c) => {
            changed.add((me = c));
            beat = setInterval(() => c.enqueue(": still here\n\n"), 8000);
          },
          cancel: () => {
            changed.delete(me);
            clearInterval(beat);
          },
        });
        return new Response(body, { headers: { "content-type": "text/event-stream", "cache-control": "no-store" } });
      }
      // The page, for its own address and any other one not a file's and not the core's (/api, anything /_…): the
      // app routes it.
      if (req.method !== "GET" || /\.\w+$/.test(url.pathname)) return null;
      // At the root, every address the app routes; under its base (the admin's /_/, beside an app), only the base
      // itself: the core answers the rest of /_/ (its endpoints, its files).
      if (own ? /^\/(api(\/|$)|_)/.test(url.pathname) : url.pathname !== base) return null;
      const bundled = release ? ((await release)?.html ?? "") : await current(self(), pageRoute, dev);
      if (!bundled) {
        told ??= whyEmpty(app).then((why) => console.error(`The app in ${app} could not be bundled:\n${why}`));
        return new Response("The app could not be bundled: the server's log says why.", { status: 500 });
      }
      const drawn = bundled.replace(/<head>/i, (h) => h + head);
      // The page is finished by the core as its own pages are, wherever it is mounted: its import map and runtime, so a
      // screen still written for Sluurp's own JSX (a plugin's) mounts in the React app while it waits to be ported,
      // and while developing the debug overlay in place of Bun's.
      const html = await core.finish(url.pathname, drawn, url.host);
      // Asked again each visit (its scripts' names change with each build), and kept for back and forward.
      return new Response(html, { headers: { "content-type": "text/html; charset=utf-8", "cache-control": dev ? "no-store" : "no-cache" } });
    },
  };
}
