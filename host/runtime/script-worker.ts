// One of the workers Sluurp's server code runs in (see scripts.ts): a run at a time, each handed in as a job. What
// the script asks of Sluurp goes to the core through the addon, by the run's token, and blocks this thread alone
// while the core answers; a call that runs more server code (a write that fires a hook) runs it in another worker.
import { join } from "node:path";
import { useCore, vfs, vfsPlugin } from "./vfs.ts";
import { tmpdir } from "node:os";

declare const self: Worker;
type Job = {
  token: number;
  kind: string;
  name: string;
  appRoot: string | null;
  source: string;
  request?: unknown;
  export?: string;
  argument?: unknown;
  /** The app modules the script imports, read with it (src/server_link.rs): its own path, and theirs. */
  set?: string;
  entry?: string;
  modules?: Record<string, string>;
};

const { workerData } = require("node:worker_threads");
const G = globalThis as any;
// Or the core across a pipe, for a core run without the host (its tests: see stdio-worker.ts).
// Where the server loaded it from (runtime/addon.ts).
const core = G.__sluurpCore ?? require(workerData.addon);
// The apps' plugins, from the core's store (runtime/vfs.ts): the same core, so the same store.
useCore(core);
// The preludes, once: they read `__sluurp_host` when called, and it is set for each run.
(0, eval)(core.scriptPrelude());

// Bun's fetch, asking Sluurp first where a script may go: public addresses, what Settings allows, and this script's
// own reach. Redirects are followed here, so each address on the way is asked about too.
const native = G.fetch.bind(G);

/**
 * The request made to the address Sluurp checked, when it checked one: a name looked up again could answer otherwise
 * (DNS rebinding). The name still goes as the Host and as TLS's server name, so the certificate is checked against it.
 */
function pinned(request: Request, address?: string): [Request, { tls?: { serverName: string } }] {
  if (!address) return [request, {}];
  const url = new URL(request.url);
  const name = url.hostname;
  url.hostname = address.includes(":") ? `[${address}]` : address;
  const headers = new Headers(request.headers);
  headers.set("host", url.port ? `${name}:${url.port}` : name);
  const made = new Request(url, { method: request.method, headers, body: request.body, signal: request.signal, redirect: "manual", duplex: "half" } as RequestInit);
  return [made, url.protocol === "https:" ? { tls: { serverName: name } } : {}];
}

// `publicOnly: true` holds a request to public addresses whatever the server allows (a link a user gave).
G.fetch = async (input: RequestInfo | URL, init: RequestInit & { publicOnly?: boolean } = {}) => {
  let request = new Request(input, init);
  const publicOnly = init.publicOnly === true;
  const follow = (init.redirect ?? request.redirect) === "follow";
  for (let hops = 0; hops <= 20; hops++) {
    const said = JSON.parse(G.__sluurp_host(JSON.stringify({ op: "fetchCheck", url: request.url, publicOnly })));
    if (!said.ok) throw new TypeError(said.error);
    const [made, options] = pinned(request, said.value?.address);
    const response: Response = await native(made, { redirect: "manual", ...options });
    // Answered as from the address asked for, not the one connected to.
    Object.defineProperty(response, "url", { value: request.url, configurable: true });
    Object.defineProperty(response, "redirected", { value: hops > 0, configurable: true });
    const to = response.headers.get("location");
    if (!follow || response.status < 300 || response.status > 399 || !to) return response;
    // A 303 (and a 301 or 302 after a POST) goes on as a GET without a body, as browsers do.
    const asGet = response.status === 303 || ((response.status === 301 || response.status === 302) && request.method === "POST");
    request = new Request(new URL(to, request.url), asGet ? { method: "GET", headers: request.headers } : request);
  }
  throw new TypeError("fetch: more than 20 redirects");
};

/** Each script's source, kept in memory (nothing is written to the app), with the app it is of. */
const scripts = new Map<string, { source: string; root: string; entry?: string }>();
const SCRIPT = "sluurp-script:";
/** The app modules scripts import, by their set and path (`set|lib/marks.ts`), with the app they are of. */
const modules = new Map<string, { source: string; root: string }>();
const MODULE = "sluurp-module:";
/** The script as a module Bun can import: from memory, its imports found from the app's folder. */
function fileOf(job: Job) {
  const key = `${job.name.replace(/[^\w-]+/g, "_")}-${Bun.hash(job.source).toString(36)}`;
  const root = job.appRoot ?? tmpdir();
  if (!scripts.has(key)) scripts.set(key, { source: job.source, root, entry: job.entry });
  // Its app modules (src/server_link.rs), by the names the core wrote its imports of them with: a set is named
  // by what it holds, so a module changed is another set, and nothing linked before is reused for it.
  if (job.set) for (const [path, source] of Object.entries(job.modules ?? {})) modules.set(`${job.set}|${path}`, { source, root });
  return SCRIPT + key;
}
/** The app a script or one of its modules is of: named with its prefix, or (an `import()` from inside it) without. */
const rootOf = (importer: string) => {
  // Bun hands an importer's path back with the system's separators: `\` on Windows, where the modules are keyed by `/`.
  const module = (key: string) => (modules.get(key) ?? modules.get(key.replace(/\\/g, "/")))?.root;
  // On Linux, a linked module's own `import()` comes back as a path: `/sluurp-module:<set>|<file>` (a leading `/`).
  // Read as it is, it was nobody's - a plugin's import() of another plugin (payments loading its provider) failed with
  // "imported from outside the app".
  importer = importer.replace(/^[\\/]+(?=sluurp-(?:module|script):)/, "");
  if (importer.startsWith(MODULE)) return module(importer.slice(MODULE.length));
  if (importer.startsWith(SCRIPT)) return scripts.get(importer.slice(SCRIPT.length))?.root;
  return module(importer) ?? scripts.get(importer)?.root;
};

// This worker's runtime plugins.
function registerPlugins() {
  // A plugin's imports: `plugin:name[@range][/file]` is that installed plugin's file (its main file without one),
  // refused when the installed version is outside the range; a plugin's `.wasm` is compiled by Sluurp.wasm.
  Bun.plugin({
    name: "sluurp-plugins",
    setup(build) {
      // A script from memory (see fileOf): its source, and what it imports found from its app's folder.
      build.onResolve({ filter: /.*/, namespace: "sluurp-script" }, (args) => ({ path: args.path.replace(SCRIPT, ""), namespace: "sluurp-script" }));
      // Compiled here, as written: TypeScript (JSX too, by its name), its types erased by Bun.
      build.onLoad({ filter: /.*/, namespace: "sluurp-script" }, (args) => {
        const script = scripts.get(args.path);
        return { contents: script?.source ?? "", loader: loaderOf(script?.entry) };
      });
      // An app module of a script's set, as the core named it: as written, its JSON imports inlined.
      build.onResolve({ filter: /.*/, namespace: "sluurp-module" }, (args) => ({ path: args.path.replace(MODULE, ""), namespace: "sluurp-module" }));
      build.onLoad({ filter: /.*/, namespace: "sluurp-module" }, (args) => {
        const path = args.path.split("|")[1];
        return { contents: modules.get(args.path)?.source ?? "", loader: loaderOf(path) };
      });
      build.onResolve({ filter: /^(?!plugin:)[^:]+$/ }, (args) => {
        if (!args.importer.startsWith(SCRIPT) && !args.importer.startsWith(MODULE)) return undefined;
        const root = rootOf(args.importer)!;
        return { path: /^\.\.?\//.test(args.path) ? join(root, args.path) : Bun.resolveSync(args.path, root) };
      });
      // Bun reads `plugin:` as a namespace, and hands the rest over by it.
      build.onResolve({ filter: /.*/, namespace: "plugin" }, (args) => {
        // The app's plugins: above a plugin's own file, or the app's own, for its server code.
        const parts = args.importer.split(/[\\/]/);
        const at = parts.lastIndexOf("plugins");
        const root = rootOf(args.importer);
        if (at < 0 && !root) throw new Error(`${args.path}: imported from outside the app (by ${args.importer || "nothing"})`);
        const dir = root ? join(root, "plugins") : parts.slice(0, at + 1).join("/");
        const spec = args.path.replace(/^plugin:/, "");
        const [head, ...rest] = spec.split("/");
        const [name, range = ""] = head!.split("@");
        const lock = JSON.parse(vfs.text(join(dir, "..", "_plugins.json")) ?? "{}");
        // Installed: in the store's record, or a plugin's folder of the app's own, by its plugin.json.
        const entry = lock.plugins?.[name!] ?? JSON.parse(vfs.text(join(dir, name!, "plugin.json")) ?? "null");
        if (!entry) throw new Error(`${name} is not installed (sluurp plugin add ${name})`);
        if (range && !Bun.semver.satisfies(entry.version ?? "0.0.0", range)) throw new Error(`${name}@${entry.version} is installed, not ${range}`);
        const file = rest.length ? rest.join("/") : (entry.main ?? "index.ts");
        if (file.includes("..")) throw new Error("a plugin's files only");
        return { path: join(dir, name!, file) };
      });
      build.onLoad({ filter: /[\\/]plugins[\\/].+\.wasm$/ }, async (args) => {
        const b64 = (vfs.read(args.path) ?? Buffer.alloc(0)).toString("base64");
        return { contents: `export default await Sluurp.wasm.compile(Uint8Array.from(atob(${JSON.stringify(b64)}), (c) => c.charCodeAt(0)));`, loader: "js" };
      });
    },
  });
  // A stored plugin's other files (its code, its imports of its own files): from the store.
  Bun.plugin(vfsPlugin());
}
registerPlugins();

/**
 * A script run once, in this worker of its own (it is ended after), for what it leaves: the globals it sets as a
 * browser would run it, or the names its default export has. The browser's stand-ins go first.
 */
async function probe(job: Job & Record<string, any>) {
  (0, eval)(job.standins);
  const before = new Set(Object.getOwnPropertyNames(globalThis));
  let names: string[] = [];
  try {
    const mod = await import(fileOf(job));
    if (job.probe === "exports") names = Object.keys(mod.default ?? {});
  } catch {
    // What throws stops the script: whatever it had set by then is the answer.
  }
  if (job.probe === "globals") names = Object.getOwnPropertyNames(globalThis).filter((k) => !before.has(k) && !k.startsWith("__"));
  return { ok: true, outcome: JSON.stringify(names) };
}

/**
 * A build plugin's export: read as it is, called with `args`, or one method of an exported object called with them.
 * Plain data in and out; what it threw is said, not raised.
 */
async function plugin(job: Job & Record<string, any>) {
  try {
    const mod = await import(job.file ? `${job.file}?at=${String(require("node:fs").statSync(job.file).mtimeMs).replace(".", "_")}` : fileOf(job));
    const value = mod[job.export!];
    const args = job.args === null || job.args === undefined ? null : Array.isArray(job.args) ? job.args : [job.args];
    let out;
    if (job.method) {
      if (!value || typeof value[job.method] !== "function") throw new Error(`${job.export} has no ${job.method}`);
      out = await value[job.method](...(args ?? []));
    } else if (args) {
      if (typeof value !== "function") throw new Error(`${job.export} is not a function`);
      out = await value(...args);
    } else out = value ?? null;
    return { ok: true, outcome: JSON.stringify({ value: out ?? null }) };
  } catch (e: any) {
    return { ok: true, outcome: JSON.stringify({ thrown: String(e?.message ?? e) }) };
  }
}

/**
 * A hook's export, called with the hook context: what it returned, what it queued to say once the write is done,
 * and what it threw (a `reject` among them), each for the core to read. A hook without the export says nothing.
 */
async function hook(job: Job) {
  G.__sluurp_after = [];
  try {
    const mod = await import(fileOf(job));
    // The collection's shape, as any Standard Schema (zod's, valibot's…): a record written that does not fit it is
    // refused with each issue and where it is, before the hook's own code.
    const shape = mod.input?.["~standard"];
    if (shape && (job.export === "beforeCreate" || job.export === "beforeUpdate")) {
      const checked = await shape.validate((job.argument as { record: unknown }).record);
      if (checked.issues) {
        const said = checked.issues
          .map((i: { message: string; path?: any[] }) => [(i.path ?? []).map((p: any) => String(typeof p === "object" ? p.key : p)).join("."), i.message].filter(Boolean).join(": "))
          .join("; ");
        return { ok: true, outcome: JSON.stringify({ thrown: `sluurp:reject:{400}${said}`, after: [] }) };
      }
    }
    const entry = mod[job.export!];
    if (typeof entry !== "function") return { ok: true, outcome: JSON.stringify({ value: null, after: [] }) };
    const value = await entry(G.__sluurp_hook_context(JSON.stringify(job.argument)));
    return { ok: true, outcome: JSON.stringify({ value: value ?? null, after: G.__sluurp_after }) };
  } catch (e: any) {
    return { ok: true, outcome: JSON.stringify({ thrown: String(e?.message ?? e), after: G.__sluurp_after }) };
  }
}

/** One step of a view (mount, load, render, handle, refresh, or its watch list), its answer as JSON. */
async function view(job: Job & Record<string, any>) {
  try {
    const mod = await import(fileOf(job));
    if (job.enforceRule) {
      const declared = JSON.parse(G.__sluurp_host(`declare:${JSON.stringify({ rule: mod.rule, method: mod.method, runAs: mod.runAs })}`));
      if (!declared.ok) throw Object.assign(new Error(declared.error), { status: declared.status });
    }
    const steps = mod.__sluurp_view;
    if (job.step === "watch") return { ok: true, outcome: JSON.stringify(steps.watch ?? []) };
    const entry = steps[job.step];
    // Only `render` is needed: a view with no state needs no mount, one with no interaction no handle.
    if (!entry) {
      if (job.step === "render") throw new Error(`${job.name} exports no render`);
      return { ok: true, outcome: JSON.stringify(job.state ?? null) };
    }
    const ctx = G.__sluurp_context(JSON.stringify(job.request));
    let out;
    try {
      if (job.step === "mount") out = await entry(ctx, job.payload);
      else if (job.step === "load") out = await entry(ctx);
      else if (job.step === "refresh") out = await entry(job.state, ctx);
      else if (job.step === "handle") out = await entry(job.event, job.payload, job.state, ctx);
      else {
        // A page component is handed the request's context as its props.
        G.__sluurp_page_context = ctx;
        out = await entry(job.state, G.html);
      }
    } catch (e: any) {
      throw new Error(`${job.name} ${job.step} failed: ${e?.message ?? e}`);
    }
    return { ok: true, outcome: JSON.stringify(out ?? null) };
  } catch (e: any) {
    return { ok: false, error: `${e?.status ? `${e.status} ` : ""}${e?.message ?? e}` };
  }
}

/** The loader for a file of code, by its name: TypeScript unless it says otherwise. */
const loaderOf = (path: string | undefined): "ts" | "tsx" | "js" | "jsx" => {
  const ext = path?.split(/[?#]/)[0]!.split(".").pop();
  return ext === "tsx" || ext === "jsx" || ext === "js" ? ext : ext === "mjs" || ext === "cjs" ? "js" : "ts";
};

/**
 * A file of code compiled for the core (src/functions.rs, `bun::transpile`): its types erased and its JSX made
 * React's, or, `minify`, as one module made small (names shortened, its imports left as they are) for a sealed
 * plugin. What does not compile says why.
 */
async function transpile(job: Job & Record<string, any>) {
  try {
    if (!job.minify) return { ok: true, outcome: JSON.stringify(new Bun.Transpiler({ loader: loaderOf(job.path) }).transformSync(job.source)) };
    const dir = join(tmpdir(), "sluurp-transpile");
    require("node:fs").mkdirSync(dir, { recursive: true });
    const file = join(dir, `${Bun.hash(job.source).toString(36)}.${loaderOf(job.path)}`);
    await Bun.write(file, job.source);
    const out = await Bun.build({
      entrypoints: [file],
      minify: true,
      target: "browser",
      format: "esm",
      throw: false,
      // The module alone: whatever it imports stays an import.
      plugins: [{ name: "alone", setup: (b) => void b.onResolve({ filter: /.*/ }, (a) => (a.kind === "entry-point-build" ? undefined : { path: a.path, external: true })) }],
    });
    require("node:fs").rmSync(file, { force: true });
    if (!out.success) throw new Error(out.logs.map(String).join("\n"));
    return { ok: true, outcome: JSON.stringify(await out.outputs[0]!.text()) };
  } catch (e: any) {
    return { ok: false, error: String(e?.message ?? e) };
  }
}

self.onmessage = async ({ data: job }: MessageEvent<Job>) => {
  G.__sluurp_host = (request: string) => core.hostCall(job.token, request);
  if (job.kind === "transpile") return self.postMessage(await transpile(job));
  if (job.kind === "hook") return self.postMessage(await hook(job));
  if (job.kind === "view") return self.postMessage(await view(job));
  if (job.kind === "plugin") return self.postMessage(await plugin(job));
  if (job.kind === "probe") return self.postMessage(await probe(job));
  try {
    const mod = await import(fileOf(job));
    // Its rule asked, its method and runAs taken, before anything of it runs.
    const declared = JSON.parse(G.__sluurp_host(`declare:${JSON.stringify({ rule: mod.rule, method: mod.method, runAs: mod.runAs })}`));
    if (!declared.ok) throw Object.assign(new Error(declared.error), { status: declared.status });
    const ctx = G.__sluurp_context(JSON.stringify(job.request));
    const out = await G.__sluurp_dispatch(mod, ctx);
    self.postMessage({ ok: true, outcome: JSON.stringify(out ?? null) });
  } catch (e: any) {
    self.postMessage({ ok: false, error: e?.status ? `${e.status} ${e.message}` : `${job.name}: ${e?.message ?? e}` });
  }
};

// A beat while this thread is free: one computing without end stops them, and is ended (scripts.ts); waiting does not.
const beat: () => void = G.__sluurpBeat ?? (() => self.postMessage({ beat: true }));
setInterval(beat, 250);
