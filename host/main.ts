// Bun hosting Sluurp. `sluurp bun …` is Bun's own command line (`sluurp bun -v`, `sluurp bun add zod`), and
// `sluurp bunx …` its package runner (`sluurp bunx cowsay hi`); anything
// else is Sluurp's (`sluurp serve`, `sluurp cluster init`), run by its core from the addon on a thread of its own.
// `--front <port>`: Bun's HTTP server takes requests there and hands each to Sluurp's router, in this process.
import { addonPath } from "./runtime/addon.ts";
import { revalidate } from "./runtime/revalidate.ts";
import { freePort } from "./runtime/free-port.ts";
import { notePeer, peerOf } from "./runtime/peers.ts";

let args = process.argv.slice(2);

if (args[0] === "bun" || args[0] === "bunx") {
  // This executable is Bun too: told so, it acts as the `bun` command; `bunx` is `bun x`.
  const bun = Bun.spawn([process.execPath, ...(args[0] === "bunx" ? ["x"] : []), ...args.slice(1)], { env: { ...process.env, BUN_BE_BUN: "1" }, stdio: ["inherit", "inherit", "inherit"] });
  process.exit(await bun.exited);
}

const at = args.indexOf("--front");
let front = at >= 0 ? Number(args[at + 1]) : null;
if (at >= 0) args = [...args.slice(0, at), ...args.slice(at + 2)];
// `sluurp serve`: Bun in front, at the address asked for, and the core behind it on a port of its own on this
// machine. The core's banner says Bun's address (SLUURP_FRONT); a process started again for development keeps it.
const command = args.find((a, i) => !a.startsWith("-") && args[i - 1] !== "--dir");
if (front === null && command === "serve") {
  const i = args.indexOf("--addr");
  const asked = i >= 0 ? args[i + 1]! : "127.0.0.1:8090";
  const cut = asked.lastIndexOf(":");
  const host = asked.slice(0, cut).replace(/^\[|\]$/g, "") || "127.0.0.1";
  front = Number(asked.slice(cut + 1)) || freePort(host);
  const inner = `127.0.0.1:${freePort()}`;
  args = i >= 0 ? args.map((a, k) => (k === i + 1 ? inner : a)) : [...args, "--addr", inner];
  process.env.SLUURP_FRONT = `${host.includes(":") ? `[${host}]` : host}:${front}`;
}
// `sluurp build --public app [--public reports=reports]`: each React app bundled into its dist/ folder, set up as
// `serve` sets it up (started again in its folder, with the bundler's aliases); then the whole of what a server runs
// (the folders given, with their bundles, and migrations/ beside them) in one tagged dist/<name>-<when>-<commit>.tar.gz,
// without their packages. Nothing listens.
if (front === null && command === "build") front = -1;
// Where Bun listens: the host asked for, or every address (`--front` alone, as development has it).
const frontHost = process.env.SLUURP_FRONT ? process.env.SLUURP_FRONT.slice(0, process.env.SLUURP_FRONT.lastIndexOf(":")).replace(/^\[|\]$/g, "") : undefined;

// Folders given whole, and the data's folder named: a React app is served from its own folder (Bun watches, and
// finds new files, only under the folder the process started in), and the core must still find what was given here.
const { isAbsolute, resolve } = require("node:path");
const whole = (p: string) => (/^\w+:\/\//.test(p) || isAbsolute(p) ? p : resolve(p));
// A repository given as an app (`--public https://github.com/you/app@v2`): cloned, or pulled, here by the core first,
// and its folder given on, as everything after reads a folder.
// Its packages installed too (as bun.lock has them, when it has one), for the app to be bundled as it starts.
const folderOf = (p: string) => {
  if (!/^[\w+.-]+:\/\/|^git@/.test(p)) return whole(p);
  const dir: string = require(addonPath()).gitSource(p, process.cwd());
  const { existsSync } = require("node:fs");
  if (existsSync(require("node:path").join(dir, "package.json"))) {
    const frozen = existsSync(require("node:path").join(dir, "bun.lock")) ? ["--frozen-lockfile"] : [];
    const done = Bun.spawnSync([process.execPath, "install", ...frozen], { cwd: dir, env: { ...process.env, BUN_BE_BUN: "1" }, stdout: "ignore", stderr: "inherit" });
    if (!done.success) throw new Error(`bun install in ${dir} failed`);
  }
  return dir;
};
args = args.map((a, i) => (args[i - 1] === "--dir" ? whole(a) : args[i - 1] === "--public" ? a.replace(/^([\w-]+=)?(.*)$/, (_: string, name = "", dir: string) => name + folderOf(dir)) : a));
if (front && args[0] === "serve" && !args.includes("--dir")) args.push("--dir", resolve("sluurp_data"));
const publics = args.flatMap((a, i) => (a === "--public" && args[i + 1] ? [args[i + 1]!] : []));
const app = publics.find((p) => !/^[\w-]+=/.test(p)) ?? null;
// Sluurp's own admin in React (a debug build's source tree), and the kit it draws on: bundled beside the app.
const adminDir: string | null = (() => {
  if (!front || process.env.SLUURP_REACT_APP) return null;
  const core = require(addonPath());
  return core.adminDir?.() ?? null;
})();
const { isReactApp, usesReact, bunConfig, commonFolder, extensionFolders, linkedPlugins } = await import("./runtime/spa.ts");
// Bun watches only what is under the folder the process starts in: it starts in the one holding everything it
// bundles (the app, the admin, the kit, each plugin where it really is), so an edit to any of them is a hot update.
const reactApp = app && isReactApp(app) ? app : null;
// Its code in React (a single-page app, or routes and islands): its tsconfig and packages are the ones Bun uses.
const reactCode = app && usesReact(app) ? app : null;
// The React apps mounted beside it (`--public reports=reports`), each at /<name>/: bundled by Bun as the app is.
const reactMounts = publics.flatMap((p) => {
  const m = /^([\w-]+)=(.+)$/.exec(p);
  return m && isReactApp(m[2]!) ? [{ name: m[1]!, dir: m[2]! }] : [];
});
// And what the app is part of and reaches outside its folder: the project above it (the nearest folder with a
// package.json: its stylesheet, its fonts) and the folders its tsconfig.json paths name (a kit beside it), so an edit
// there is a hot update too, not one seen only after a restart.
const reachedFrom = (dir: string): string[] => {
  const path = require("node:path"), fs = require("node:fs");
  const out: string[] = [];
  for (let up = path.dirname(path.resolve(dir)); up !== path.dirname(up); up = path.dirname(up)) {
    if (fs.existsSync(path.join(up, "package.json"))) {
      out.push(up);
      break;
    }
  }
  try {
    const ts = JSON.parse(fs.readFileSync(path.join(dir, "tsconfig.json"), "utf8").replace(/\/\/[^\n]*|\/\*[\s\S]*?\*\//g, "").replace(/,(\s*[}\]])/g, "$1"));
    const base = path.resolve(dir, ts.compilerOptions?.baseUrl ?? ".");
    for (const targets of Object.values(ts.compilerOptions?.paths ?? {}) as string[][]) {
      for (const t of targets) {
        const at = path.resolve(base, t.replace(/\/?\*.*$/, ""));
        const folder = fs.existsSync(at) && fs.statSync(at).isDirectory() ? at : path.dirname(at);
        if (fs.existsSync(folder)) out.push(folder.includes(`${path.sep}node_modules${path.sep}`) ? folder.slice(0, folder.indexOf(`${path.sep}node_modules${path.sep}`)) : folder);
      }
    }
  } catch {}
  return out;
};
const folders: string[] = [...(reactCode ? [reactCode] : []), ...reactMounts.map((m) => m.dir), ...(adminDir ? [adminDir, require("node:path").join(adminDir, "..", "kit")] : [])];
// Only where Bun starts (what it watches), not more roots for the bundler's aliases.
const home = folders.length ? commonFolder([...folders, ...(reactCode ? reachedFrom(reactCode) : []), ...(app ? linkedPlugins(app) : [])]) : null;
if (front && home && !process.env.SLUURP_REACT_APP) {
  // It starts again in its folder, everything it was given said whole, with the bundler set up for the app
  // (its import aliases read from the disk each time: Bun's own keep a folder as it first saw it).
  // Run by `bun host/main.ts`, the script is named again; compiled, the executable is the script.
  const entry = /^bun(\.exe)?$/i.test(require("node:path").basename(process.execPath)) ? [process.argv[1]!] : [];
  const start = () => {
    // Bun reads one tsconfig.json for every file: the app's, or the admin's when it is the only React app or the
    // app has none (Bun compiles TypeScript with it, and one named that is not there fails every file).
    const own = [reactCode, adminDir].filter(Boolean).map((d) => require("node:path").join(d!, "tsconfig.json")).find((f) => require("node:fs").existsSync(f));
    const tsconfig = own ? ` --tsconfig-override=${own}` : "";
    // React found from that folder too, through NODE_PATH (it has no node_modules of its own): Bun turns Fast Refresh
    // on only when React resolves from where it starts.
    // Only mounted apps (`--public todos=…`, no app at /): the first one's.
    const reactHome = reactCode ?? adminDir ?? reactMounts[0]?.dir;
    const nodePath = [reactHome && require("node:path").join(reactHome, "node_modules"), process.env.NODE_PATH].filter(Boolean).join(require("node:path").delimiter);
    const env = { ...process.env, NODE_PATH: nodePath, SLUURP_REACT_APP: "1",BUN_OPTIONS: `${process.env.BUN_OPTIONS ?? ""} --config=${bunConfig(folders, { admin: adminDir, app })}${tsconfig}`.trim() };
    return Bun.spawn([process.execPath, ...entry, ...args, "--front", String(front)], { cwd: home, env, stdio: ["inherit", "inherit", "inherit"] });
  };
  let child = start();
  let restarting = false;
  for (const signal of ["SIGINT", "SIGTERM"] as const) process.on(signal, () => child.kill(signal));
  // In development, a package added or removed starts it again: Bun's bundler never sees a package that arrives
  // in node_modules while it runs.
  if (!args.includes("--no-hot-reload")) {
    const { watch } = require("node:fs");
    let soon: Timer | undefined;
    for (const dir of new Set([...(reactApp ? [reactApp] : []), ...(adminDir ? [require("node:path").join(adminDir, "..")] : [])]))
      watch(dir, (_: string, file: string | null) => {
        if (!file || !/^(package\.json|bun\.lockb?)$/.test(String(file))) return;
        clearTimeout(soon);
        soon = setTimeout(async () => {
          restarting = true;
          console.log("  package.json changed: starting again");
          child.kill();
          await child.exited;
          child = start();
          restarting = false;
        }, 300);
      });
  }
  for (;;) {
    const code = await child.exited;
    if (!restarting) process.exit(code);
    await Bun.sleep(400);
  }
}

if (command === "build") {
  const { writeRelease } = await import("./runtime/release-app.ts");
  if (!publics.length) {
    console.error("sluurp build: no folder given (--public DIR, --public NAME=DIR)");
    process.exit(1);
  }
  // The apps' plugins made ready as their server makes them, the sealed ones opened with the keys this data folder
  // holds: what is bundled is what the server would bundle.
  const core = require(addonPath());
  (await import("./runtime/vfs.ts")).useCore(core);
  const dir = args.includes("--dir") ? ["--dir", args[args.indexOf("--dir") + 1]!] : [];
  if ((await core.startSluurp([...dir, "prepare", ...publics.flatMap((p) => ["--public", p])])) !== 0) process.exit(1);
  if (reactApp) await writeRelease(reactApp, "/");
  for (const m of reactMounts) await writeRelease(m.dir, `/${m.name}/`);
  // A routes app's /_/tw.css, made here where its stylesheets' packages are (shadcn's variants, say) and served from
  // dist/ by a server that has none of them.
  for (const dir of publics.map((p) => p.replace(/^[\w-]+=/, ""))) {
    const { existsSync, mkdirSync, writeFileSync } = require("node:fs"), { join } = require("node:path");
    if (!existsSync(join(dir, "routes"))) continue;
    mkdirSync(join(dir, "dist"), { recursive: true });
    writeFileSync(join(dir, "dist", "tw.css"), require(addonPath()).appStylesheet(dir));
    console.log(`Built ${dir}'s stylesheet into dist/tw.css`);
  }
  process.exit(await (await import("./runtime/release-app.ts")).pack(publics.map((p) => p.replace(/^[\w-]+=/, "")), /--target[= ](\S+)/.exec(args.join(" "))?.[1]));
}

// `sluurp static`: the app served as `serve` serves it (Bun rendering its pages) on a free port of this machine, with
// data of its own, and the core reading the site from it.
let staticServer: ReturnType<typeof Bun.spawn> | null = null;
if (command === "static" && !args.includes("--from")) {
  const addr = `127.0.0.1:${freePort()}`;
  const data = require("node:fs").mkdtempSync(require("node:path").join(require("node:os").tmpdir(), "sluurp-static-"));
  const entry = /^bun(\.exe)?$/i.test(require("node:path").basename(process.execPath)) ? [process.argv[1]!] : [];
  const given = publics.flatMap((p) => ["--public", p]);
  staticServer = Bun.spawn([process.execPath, ...entry, "serve", ...given, "--addr", addr, "--dir", data, "--no-hot-reload"], { stdout: "ignore", stderr: "inherit", env: { ...process.env, SLUURP_STATIC_BUILD: "1" } });
  // A static site needs no licence: neither process says anything about one.
  process.env.SLUURP_STATIC_BUILD = "1";
  const origin = `http://${addr}`;
  let up = false;
  for (let i = 0; i < 600 && !up; i++) {
    up = await fetch(origin).then(() => true, () => false);
    if (!up) await Bun.sleep(100);
  }
  if (!up) {
    staticServer.kill();
    console.error("sluurp static: the app did not start");
    process.exit(1);
  }
  args.push("--from", origin);
}

// The core, from where runtime/addon.ts says.
const sluurp = require(addonPath());
// The core's store of the apps' plugins, for what Bun loads from them (runtime/vfs.ts).
(await import("./runtime/vfs.ts")).useCore(sluurp);
// Server code (functions, hooks, jobs, views) runs on Bun, in workers, before the core takes its first request.
const { useBunForScripts } = await import("./runtime/scripts.ts");
useBunForScripts(sluurp, addonPath(), command === "serve" ? 4 : 0);
// Its command done, the process is too, as sluurp.exe's was: the workers and the host's listeners would keep it.
void sluurp.startSluurp(args).then(async (code: number) => {
  staticServer?.kill();
  // A new app's editor has the client from the start, as `serve` writes it (its tsconfig names .sluurp/packages).
  const made = command === "create" && code === 0 ? args.slice(args.indexOf("create") + 1).find((a) => !a.startsWith("-")) : undefined;
  if (made) await (await import("./runtime/client-package.ts")).writeEditorCopy(resolve(made));
  process.exit(code);
});

if (front) {
  // Sluurp's own beside the apps, and every page finished alike (runtime/own.ts).
  const dev = !args.includes("--no-hot-reload");
  const served = publics.map((p) => { const m = /^([\w-]+)=(.+)$/.exec(p); return m ? { prefix: `/${m[1]}`, dir: m[2]! } : { prefix: "", dir: p }; });
  const ours = (await import("./runtime/own.ts")).own(sluurp, served, dev);
  // While developing, Sluurp's client for each app's editor: in its .sluurp/packages, as its tsconfig names it.
  if (dev) {
    const { writeEditorCopy } = await import("./runtime/client-package.ts");
    for (const { dir } of served) {
      try {
        await writeEditorCopy(dir);
      } catch (e) {
        console.warn(`The client for ${dir}'s editor was not written: ${e}`);
      }
    }
  }
  const finish = async (path: string, html: string, host?: string) => ours.finish(path, html, host);
  const sluurpFinished = Object.assign(Object.create(sluurp), { finish });
  // An app's pages, when `--public` names an app with routes: rendered here, by React and the core's Markdown.
  // The main app is the `--public DIR`; each `--public NAME=DIR` is mounted at /NAME/ and stays the core's.
  const mounts = publics.flatMap((p) => /^([\w-]+)=/.exec(p)?.[1] ?? []);
  const mounted = (path: string) => mounts.some((m) => path === `/${m}` || path.startsWith(`/${m}/`));
  // For the React apps' bundler plugin (runtime/aliases-plugin.js): their `"use server"` bodies made calls.
  (globalThis as any).__sluurpRpcForBrowser = sluurp.rpcForBrowser;
  const core = {
    markdown: sluurp.markdown,
    highlight: sluurp.highlight,
    finish,
    handle: sluurp.handle,
    rpcForBrowser: sluurp.rpcForBrowser,
    schemaGiven: sluurp.schemaGiven,
    designMarks: sluurp.designMarks,
    async text(path: string) {
      const answer = await sluurp.handle("GET", path, [], [], "127.0.0.1:0");
      return answer ? new TextDecoder().decode(answer.body) : "";
    },
  };
  const { pages, handlers, serverRendered } = await import("./runtime/pages.ts");
  // Pages drawn here: an app with routes and React (server and client components, see runtime/rsc.ts), or with the
  // html`` layouts of before.
  const page = app && ((await Bun.file(`${app}/routes/_layout.js`).exists()) || serverRendered(app)) ? await pages(app, core) : null;
  // An app's routes that answer requests themselves (`routes/contact.ts` exporting POST), where it draws no pages
  // of its own (a React app): answered before the app's page.
  const routes = app && !page && require("node:fs").existsSync(`${app}/routes`) ? handlers(app) : null;
  const { isReactApp, spa, storedClasses, keepExtensions, keepStories, adminCache } = await import("./runtime/spa.ts");
  // The apps' plugins read from the store first: the admin's extensions and stylesheet are made from them.
  await sluurp.vfsReady();
  const react = app && !page && isReactApp(app) ? await spa(app, sluurpFinished, dev, () => `http://127.0.0.1:${front}`) : null;
  // Sluurp's own admin in React: from its source tree in a debug build (hot-updated; at the root when it is the only
  // app, to develop it), else the one the executable holds; at /_/.
  const adminDir: string | null = sluurp.adminDir?.() ?? null;
  // Developing the admin beside an app: its extensions and the app's stories, kept in memory for Bun's bundler.
  if (adminDir && isReactApp(adminDir) && app) {
    adminCache(adminDir);
    keepExtensions(app);
    keepStories(app);
  }
  const mountedApps = await Promise.all(reactMounts.map(async (m) => ({ name: m.name, spa: await spa(m.dir, sluurpFinished, dev, () => `http://127.0.0.1:${front}`, `/${m.name}/`) })));
  const admin = adminDir && isReactApp(adminDir)
    ? await spa(adminDir, sluurpFinished, dev, () => `http://127.0.0.1:${front}`, app ? "/_/" : "/", app ? extensionFolders(app) : [], app ? storedClasses(app) : "")
    : await (await import("./runtime/admin-release.ts")).releasedAdmin(sluurpFinished, app, (await import("./admin-dist/files.ts")).files, dev);
  // What streams (WebSockets, server-sent events) goes to the core's own listener, piped as it comes.
  const addr = args[args.indexOf("--addr") + 1] ?? "127.0.0.1:8090";
  type Pipe = { url: string; protocols: string[]; headers: Record<string, string>; up?: WebSocket; queued: any[] };
  // (HEAD requests already tried as they are: see fetch.)
  const headAsked = new WeakSet<Request>();
  // A stream reaches the core from this machine: who it came from said as a proxy says it, which the core believes
  // from here (its address list for administrators, logs, limits).
  const forwardedFor = (req: Request, server: any) => {
    const peer = server.requestIP(req)?.address;
    const said = req.headers.get("x-forwarded-for");
    return [said, peer].filter(Boolean).join(", ");
  };
  Bun.serve<Pipe, any>({
    port: front,
    hostname: frontHost,
    // Off: an answer may take long (a model thinking, a report), and the core's own limits end what runs too long.
    idleTimeout: 0,
    development: dev && (react || admin || mountedApps.length) ? { hmr: true, console: true } : false,
    routes: { ...(react?.routes ?? {}), ...(admin && "routes" in admin ? (admin.routes ?? {}) : {}), ...Object.assign({}, ...mountedApps.map((m) => m.spa.routes ?? {})) },
    websocket: {
      open(ws) {
        const up = new WebSocket(ws.data.url, { protocols: ws.data.protocols, headers: ws.data.headers } as any);
        up.binaryType = "arraybuffer";
        up.onopen = () => { for (const m of ws.data.queued) up.send(m); ws.data.queued = []; };
        up.onmessage = (e) => ws.send(e.data);
        up.onclose = (e) => ws.close(e.code === 1005 ? 1000 : e.code, e.reason);
        up.onerror = () => ws.close(1011);
        ws.data.up = up;
      },
      message(ws, m) {
        if (ws.data.up?.readyState === WebSocket.OPEN) ws.data.up.send(m);
        else ws.data.queued.push(m);
      },
      close(ws) { ws.data.up?.close(); },
    },
    // Every answer of Bun's own with a fingerprint, and "not modified" for a browser that holds it (see revalidate.ts).
    fetch: async function answered(req, server): Promise<Response | undefined> {
      // A scanner shut out, or a path only scanners ask for: answered before anything else (see the core's guard).
      const peer = server.requestIP(req);
      const from = peer ? `${peer.address}:${peer.port}` : "127.0.0.1:0";
      notePeer(req, from);
      const refused = sluurp.guard(new URL(req.url).pathname, [...req.headers], from);
      if (refused) return new Response(null, { status: refused });
      return revalidate(req, await serve(req, server));
    async function serve(req: Request, server: any): Promise<Response | undefined> {
      // A HEAD nothing answers itself (pages and apps answer GET): as GET, its status and headers, no body.
      if (req.method === "HEAD" && !headAsked.has(req)) {
        headAsked.add(req);
        const head = await serve(req, server);
        if (head && head.status !== 404 && head.status !== 405) return head;
        const asGet = new Request(req.url, { method: "GET", headers: req.headers, signal: req.signal });
        notePeer(asGet, peerOf(req));
        const got = await serve(asGet, server);
        return got && new Response(null, { status: got.status, statusText: got.statusText, headers: got.headers });
      }
      const url = new URL(req.url);
      if (req.headers.get("upgrade")?.toLowerCase() === "websocket") {
        const protocols = (req.headers.get("sec-websocket-protocol") ?? "").split(",").map((p) => p.trim()).filter(Boolean);
        const headers = protocols.length ? { "sec-websocket-protocol": protocols[0] } : undefined;
        if (server.upgrade(req, { data: { url: `ws://${addr}${url.pathname}${url.search}`, protocols, headers: { ...Object.fromEntries(["cookie", "authorization", "origin", "user-agent", "cf-connecting-ip", "x-real-ip", "forwarded"].flatMap((h) => (req.headers.get(h) ? [[h, req.headers.get(h)!]] : []))), "x-forwarded-for": forwardedFor(req, server) }, queued: [] }, headers })) return;
        return new Response("WebSocket expected", { status: 400 });
      }
      const own = await ours.handle(req);
      if (own) return own;
      let drawn = (admin && (await admin.handle(req))) || (!mounted(url.pathname) && ((page && (await page(req))) || (routes && (await routes(req))) || (react && (await react.handle(req)))));
      for (const m of mountedApps) if (!drawn && url.pathname.startsWith(`/${m.name}/`)) drawn = await m.spa.handle(req);
      if (drawn) return drawn;
      // An answer that comes as it is written (events, or lines of JSON: a model's words, an admin's bridge): piped,
      // never held until it ends.
      if (/text\/event-stream|application\/x-ndjson/.test(req.headers.get("accept") ?? "")) {
        const sent = new Headers(req.headers);
        sent.set("x-forwarded-for", forwardedFor(req, server));
        const res = await fetch(`http://${addr}${url.pathname}${url.search}`, { method: req.method, headers: sent, body: req.body, signal: req.signal });
        // fetch has already undone the core's compression: its encoding and length no longer hold.
        const headers = new Headers(res.headers);
        headers.delete("content-encoding");
        headers.delete("content-length");
        return new Response(res.body, { status: res.status, headers });
      }
      const body = req.body ? new Uint8Array(await req.arrayBuffer()) : new Uint8Array();
      const peer = server.requestIP(req);
      // A page asked for comes uncompressed, to be finished here.
      const asksPage = (req.headers.get("accept") ?? "").includes("text/html");
      const sent = [...req.headers].filter(([n]) => !(asksPage && n.toLowerCase() === "accept-encoding"));
      const answer = await sluurp.handle(req.method, url.pathname + url.search, sent, [...body], peer ? `${peer.address}:${peer.port}` : "127.0.0.1:0");
      if (!answer) return new Response("Sluurp is starting", { status: 503 });
      const headers = new Headers();
      for (const [name, value] of answer.headers) headers.append(name, value);
      // A page the core drew (Markdown, routes/*.js, an app's own HTML), finished as the host's are.
      if (headers.get("content-type")?.startsWith("text/html") && !headers.get("content-encoding")) {
        headers.delete("content-length");
        return new Response(ours.finish(url.pathname, new TextDecoder().decode(answer.body), url.host), { status: answer.status, headers });
      }
      return new Response(answer.body, { status: answer.status, headers });
    }
    },
  });
  console.log(`Bun in front on http://${process.env.SLUURP_FRONT ?? `127.0.0.1:${front}`}`);
} else setInterval(() => {}, 1 << 30);
