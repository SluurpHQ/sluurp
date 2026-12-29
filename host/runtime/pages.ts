// An app's pages on Bun, by Sluurp's conventions: routes/*.tsx (React components rendered on the server),
// routes/**/*.md (Markdown, rendered by Sluurp's core), wrapped in the _layout.js of their folder and each folder
// above it. Islands come two ways: a React component a route uses (hydrated where it drew it), and
// <sluurp-island src="name"> written by a layout: behaviour for what the server drew, `name(props, element)`
// called on it when the page loads. Bun's islands are <sluurp-react>; an island still written for Sluurp's own JSX
// (it imports @sluurp/twist/signals, sluurp/kit…) stays a <sluurp-island> for the core's runtime. Every page is then
// finished by the core as its own are (import map, that runtime, client-side navigation, hot reload).
// What has no page route is the core's (styles, files, the API).
import { REACT_IMPORTS, ownReactImports, reactFor, twistFile } from "./react-runtime.ts";
import { REACT } from "../../../twist/modules.js";
import { clientBridge, isSolidStyle, serverBridges, toSolidStyle } from "./twist.ts";
import { plugin } from "bun";
import { changed as appChanged, atGeneration, CLIENT_PATH, marked, clientBundles, clientComponents, currentGeneration, finishStream, resolve as serverPass, RUNTIME as CLIENT_RUNTIME } from "./rsc.ts";
import { dirname, join, relative, resolve } from "node:path";
import { readFileSync, readdirSync, statSync } from "node:fs";
import { streamed } from "./revalidate.ts";
import { ownClientImports } from "./client-package.ts";
import { peerOf } from "./peers.ts";
import { AsyncLocalStorage } from "node:async_hooks";

// An island module, with the query a module imported again carries (`?at=…`, `?v=…`).
const ISLAND = /[\\/]islands[\\/]([\w-]+)\.tsx(\?.*)?$/;

type Core = {
  markdown(source: string, dir?: string, app?: string, name?: string): { front: any; html: string };
  highlight(code: string, lang: string): string[][];
  finish(path: string, html: string, host?: string): Promise<string>;
  handle(method: string, path: string, headers: string[][], body: Uint8Array | number[], peer: string): Promise<{ status: number; headers: string[][]; body: Uint8Array } | null>;
  rpcForBrowser(source: string, path: string): string;
  schemaGiven(source: string, path: string): string | null;
  designMarks(source: string, name: string): string | null;
};

/**
 * Sluurp, for a server component: the API answered by the core in this process, as whoever asked for the page (their
 * cookie, their token), so the collections' rules are theirs. `fetch(path, { method, body })` for any of it, and each
 * collection's records: `sluurp.collection("posts").list({ sort: "-created" })`.
 */
export function serverClient(req: Request, core: Core) {
  const theirs = [...req.headers].filter(([k]) => ["cookie", "authorization", "accept-language", "x-sluurp-app"].includes(k.toLowerCase()));
  const call = async (path: string, init: { method?: string; body?: unknown } = {}) => {
    const body = init.body === undefined ? new Uint8Array() : new TextEncoder().encode(JSON.stringify(init.body));
    const headers = init.body === undefined ? theirs : [...theirs, ["content-type", "application/json"]];
    const answer = await core.handle(init.method ?? "GET", path, headers, Array.from(body), peerOf(req));
    if (!answer) throw new Error(`${path}: nothing answers there`);
    const text = new TextDecoder().decode(answer.body);
    const value = text ? JSON.parse(text) : null;
    if (answer.status >= 400) throw Object.assign(new Error(value?.message ?? `${path} answered ${answer.status}`), { status: answer.status });
    return value;
  };
  const records = (name: string) => `/api/collections/${encodeURIComponent(name)}/records`;
  return {
    fetch: call,
    collection: (name: string) => ({
      list: (query: Record<string, string | number> = {}) => call(`${records(name)}?${new URLSearchParams(Object.entries(query).map(([k, v]) => [k, String(v)]))}`),
      get: (id: string) => call(`${records(name)}/${encodeURIComponent(id)}`),
      create: (body: unknown) => call(records(name), { method: "POST", body }),
      update: (id: string, body: unknown) => call(`${records(name)}/${encodeURIComponent(id)}`, { method: "PATCH", body }),
      delete: (id: string) => call(`${records(name)}/${encodeURIComponent(id)}`, { method: "DELETE" }),
      count: async (filter?: string) => (await call(`${records(name)}?${new URLSearchParams({ perPage: "1", ...(filter ? { filter } : {}) })}`)).totalItems as number,
    }),
  };
}

/** The page being drawn's Sluurp, as whoever asked for it: `server` in a "use server" function called while drawing. */
const asking = new AsyncLocalStorage<ReturnType<typeof serverClient>>();
(globalThis as any).server ??= new Proxy({}, {
  get(_, key) {
    const now = asking.getStore();
    if (!now) throw new Error("server: only while a page is drawn, or in server code");
    return (now as any)[key];
  },
});

/** In development, a route or layout as it is on disk now: imported again once it changes (by when it changed). */
const developing = !process.argv.includes("--no-hot-reload");
// The stamp without its decimal point: Bun takes a query with a dot in it for the file's extension, and then loads
// the module past its plugins (a client component was drawn as a server one).
const stamp = (path: string) => String(statSync(path).mtimeMs).replace(".", "_");
const fresh = (path: string) => (developing ? import(`${path}?at=${stamp(path)}&v=${currentGeneration()}`) : import(path));

const METHODS = ["GET", "POST", "PUT", "PATCH", "DELETE"];

/** A Standard Schema (https://standardschema.dev): zod's, valibot's, arktype's, or `schemaOf<T>()`. */
type Schema = { "~standard": { validate: (value: unknown) => { value?: unknown; issues?: readonly { message: string; path?: readonly (PropertyKey | { key: PropertyKey })[] }[] } | Promise<any> } };

/** Where an issue is, as `email` or `items.0.name`. */
const where = (path: readonly (PropertyKey | { key: PropertyKey })[] = []) =>
  path.map((p) => String(typeof p === "object" && p !== null ? p.key : p)).join(".");

/** What a request carries: its JSON or its form, or the query for one without a body. */
async function given(req: Request, url: URL) {
  if (req.method === "GET" || req.method === "HEAD") return Object.fromEntries(url.searchParams);
  const type = req.headers.get("content-type") ?? "";
  if (type.includes("application/json")) return req.json();
  if (type.includes("form")) return Object.fromEntries((await req.formData()) as any);
  const text = await req.text();
  return text ? JSON.parse(text) : {};
}

/**
 * An app's routes that answer requests themselves, as Fresh, Hono and Next.js have them: `routes/contact.ts`
 * exporting `POST(req, { params, url, input })`. HEAD is answered by GET, OPTIONS with the methods there are, and
 * a method the route does not answer with 405. A route exporting `input` (any Standard Schema) has what it is sent
 * checked first: a 400 with each issue and where it is, or the checked value as `input`. Null where no route
 * answers (a page to draw, or nothing here).
 */
const scanners = { ts: new Bun.Transpiler({ loader: "ts" }), tsx: new Bun.Transpiler({ loader: "tsx" }) };
const exportsOf = (path: string, code: string): string[] => scanners[path.endsWith(".tsx") ? "tsx" : "ts"].scan(code).exports;

export function handlers(app: string) {
  const routes = resolve(app, "routes");
  const router = new Bun.FileSystemRouter({ style: "nextjs", dir: routes, fileExtensions: [".tsx", ".ts"] });
  return async function answer(req: Request): Promise<Response | null> {
    const url = new URL(req.url);
    const match = router.match(url.pathname);
    if (!match || /[\\/]_/.test(match.filePath.slice(routes.length))) return null;
    // Its exports read first, without running it: a page (a component, its JSX the app's own) is not loaded here.
    const exported = exportsOf(match.filePath, await Bun.file(match.filePath).text());
    if (!METHODS.some((m) => exported.includes(m))) return null;
    const route = await fresh(match.filePath);
    const has = METHODS.filter((m) => typeof route[m] === "function");
    // A page (a .tsx with only its component) is drawn, not answered.
    if (!has.length) return null;
    const allow = [...has, ...(has.includes("GET") ? ["HEAD"] : []), "OPTIONS"].join(", ");
    if (req.method === "OPTIONS" && !route.OPTIONS) return new Response(null, { status: 204, headers: { allow } });
    const method = req.method === "HEAD" && !route.HEAD ? "GET" : req.method;
    const handle = route[method];
    if (typeof handle !== "function") {
      // A page's own GET is its component's.
      if (method === "GET" && match.filePath.endsWith(".tsx")) return null;
      return Response.json({ status: 405, message: `${req.method} is not answered here; ${has.join(", ")} is` }, { status: 405, headers: { allow } });
    }
    let input: unknown;
    const schema: Schema | undefined = route.input;
    if (schema?.["~standard"]) {
      let value: unknown;
      try {
        value = await given(req.clone(), url);
      } catch {
        return Response.json({ status: 400, message: "The request's body could not be read." }, { status: 400 });
      }
      const checked = await schema["~standard"].validate(value);
      if (checked.issues) {
        const issues = checked.issues.map((i: { message: string; path?: any[] }) => ({ path: where(i.path), message: i.message }));
        const message = issues.map((i: { path: string; message: string }) => (i.path ? `${i.path}: ${i.message}` : i.message)).join("; ");
        return Response.json({ status: 400, message, issues }, { status: 400 });
      }
      input = checked.value;
    }
    const response: Response = await handle(req, { params: match.params, url, input });
    return req.method === "HEAD" ? new Response(null, response) : response;
  };
}

/** Whether an app's pages are React's, drawn here: it has `routes/` with a page in it, and React among its packages. */
export function serverRendered(app: string): boolean {
  const routes = join(app, "routes");
  try {
    const pkg = JSON.parse(require("node:fs").readFileSync(join(app, "package.json"), "utf8"));
    if (!(pkg.dependencies?.react ?? pkg.devDependencies?.react)) return false;
    // Markdown pages too: their islands are React's.
    return readdirSync(routes, { recursive: true }).some((f) => /\.(tsx|md)$/.test(String(f)));
  } catch {
    return false;
  }
}

export async function pages(app: string, core: Core) {
  // Twist's React on the server too: React's own package files answer with Twist's, so the app's libraries load as
  // they are (their CommonJS too) and get Twist wherever they import React (the app's own files are rewritten as
  // rsc.ts loads them).
  plugin({
    name: "sluurp-own-react",
    setup(b) {
      b.onLoad({ filter: /[\\/]node_modules[\\/](react|react-dom|react-redux|use-sync-external-store)[\\/][^\\/]*\.(m?js|cjs)$/ }, (args) => {
        const m = /[\\/]node_modules[\\/](react|react-dom|react-redux|use-sync-external-store)[\\/]([^\\/]*)\.(m?js|cjs)$/.exec(args.path)!;
        const spec = m[2] === "index" ? m[1] : `${m[1]}/${m[2]}`;
        const file = twistFile(REACT, spec, true);
        if (!file) return undefined as any;
        const at = JSON.stringify(file.replace(/\\/g, "/"));
        return { contents: `import * as all from ${at};\nexport * from ${at};\nexport default all.default ?? all;\n`, loader: "js" };
      });
    },
  });
  // The React the browser gets (Twist's): one runtime on both sides.
  const React = await import(reactFor("react", app));
  const { renderToReadableStream } = await import(reactFor("react-dom/server", app));
  // Solid-style components (Twist) drawn in React pages, and signals followed across the two.
  await serverBridges(React, (await import(reactFor("react-dom/server", app))).renderToString);
  /** A tree drawn whole, once everything in it has its data: for JSX handed to a client component, and html`` layouts. */
  const drawWhole = async (node: any) => {
    const stream = await renderToReadableStream(node);
    await stream.allReady;
    return new Response(stream).text();
  };
  // Server components and "use client" ones (see rsc.ts).
  clientComponents(app, core, developing);
  const clientFiles = clientBundles(app, core, developing, { stamp: () => islandStamp(), entries: () => islandEntries() });
  // In development, any of the app's files changed: its modules loaded again at the next generation (see rsc.ts).
  if (developing) {
    require("node:fs").watch(app, { recursive: true }, (_: string, file: string | null) => {
      if (!file || /(^|[\\/])node_modules[\\/]/.test(file)) return;
      if (/\.(tsx|jsx|ts|js)$/.test(file)) appChanged();
      // A page added or taken away: the routes read again (Bun's router keeps the folder as it first saw it).
      if (/^routes[\\/]/.test(file)) router.reload();
    });
  }
  (globalThis as any).highlight = core.highlight;
  // On the server, an island renders inside <sluurp-island>, with what it was given, for the browser to take over.
  const used = new Set<string>();
  plugin({
    name: "sluurp-islands",
    setup(build) {
      build.onLoad({ filter: ISLAND }, async (args) => {
        const name = ISLAND.exec(args.path)![1];
        const file = args.path.split("?")[0]!;
        // Marked as in the browser's build, or the page it hydrates would not match.
        const written = developing ? marked(core, resolve(app), file, await Bun.file(file).text()) : await Bun.file(file).text();
        // Its components as they are now, as for any other file of the app.
        const current = developing ? atGeneration(written) : written;
        const source = isSolidStyle(current) ? await toSolidStyle(current, file, "server") : current;
        const own = /export\s+default\s+function\s+(\w+)/.exec(source)?.[1];
        if (!own) return { contents: ownClientImports(ownReactImports(source, app)), loader: "tsx" };
        const contents = source.replace(/export\s+default\s+function\s+/, "function ") + `
import { createElement as __h } from "react";
export default function Island(props: any) {
  globalThis.__sluurpIslandUsed?.(${JSON.stringify(name)});
  return __h("sluurp-react", { "data-island": ${JSON.stringify(name)}, "data-props": JSON.stringify(props ?? {}), style: { display: "contents" } }, __h(${own}, props));
}
`;
        return { contents: ownClientImports(ownReactImports(contents, app)), loader: "tsx" };
      });
    },
  });
  (globalThis as any).__sluurpIslandUsed = (name: string) => used.add(name);

  const routes = resolve(app, "routes");
  const router = new Bun.FileSystemRouter({ style: "nextjs", dir: routes, fileExtensions: [".tsx", ".ts", ".md"] });
  const answer = handlers(app);
  type Layout = (state: any, html: any) => Raw;
  /** The layouts around a page: its folder's, then each folder's above it, up to routes/. */
  const layoutsOf = async (file: string) => {
    const found: { dir: string; render: Layout }[] = [];
    for (let dir = dirname(resolve(file)); dir.startsWith(routes); dir = dirname(dir)) {
      const path = join(dir, "_layout.js");
      if (await Bun.file(path).exists()) found.push({ dir, render: (await fresh(path)).render });
      if (dir === routes) break;
    }
    return found;
  };
  /** The React layouts around a page (`_layout.tsx`, a server component given `children`): innermost first. */
  const reactLayoutsOf = async (file: string) => {
    const found: any[] = [];
    for (let dir = dirname(resolve(file)); dir.startsWith(routes); dir = dirname(dir)) {
      const path = join(dir, "_layout.tsx");
      if (await Bun.file(path).exists()) found.push((await fresh(path)).default);
      if (dir === routes) break;
    }
    return found;
  };
  /** The Markdown pages in a folder and under it: url and frontmatter, for a layout's contents (state.pages). */
  const pagesUnder = (dir: string) => {
    const out: any[] = [];
    const walk = (d: string) => {
      for (const name of readdirSync(d)) {
        const path = join(d, name);
        if (statSync(path).isDirectory()) walk(path);
        else if (name.endsWith(".md") && !name.startsWith("_")) {
          const front = core.markdown(require("node:fs").readFileSync(path, "utf8")).front ?? {};
          const url = "/" + relative(routes, path).replace(/\\/g, "/").replace(/\.md$/, "").replace(/(^|\/)index$/, "");
          out.push({ ...front, url: url === "/" ? "/" : url.replace(/\/$/, "") });
        }
      }
    };
    walk(dir);
    return out;
  };
  /** The app's islands that are Bun's, as entries of the client build (see rsc.ts): one React and one Twist. */
  const islandsDir = join(app, "islands");
  const islandStamp = () => {
    try {
      return readdirSync(islandsDir).map((f) => `${f}:${statSync(join(islandsDir, f)).mtimeMs}`).join("|");
    } catch {
      return "";
    }
  };
  async function islandEntries() {
    // Each island's entry, made in memory (nothing written into the app).
    const entries = new Map<string, string>();
    const names = islandStamp() ? readdirSync(islandsDir) : [];
    for (const f of names.filter((f) => f.endsWith(".tsx") && !f.includes(".stories."))) {
      const name = f.slice(0, -4);
      if (!(await isBuns(name))) continue;
      // React mounts it: a Solid-style island needs the bridge.
      entries.set(name, (isSolidStyle(readFileSync(join(islandsDir, f), "utf8")) ? clientBridge() : "") + `import Island from ${JSON.stringify(join(islandsDir, f).replace(/\\/g, "/"))};
import { createElement } from "react";
import { createRoot, hydrateRoot } from "react-dom/client";
/** Woken by <sluurp-react> (see RUNTIME): a component a route drew is hydrated; a behaviour (props, element) is
 * run on the element; a component placed in markup is rendered into it. */
export function mount(el) {
  const props = JSON.parse(el.getAttribute(el.dataset.island ? "data-props" : "props") || "{}");
  if (el.dataset.island) return hydrateRoot(el, createElement(Island, props));
  if (Island.length >= 2) return void Island(props, el);
  // A component that throws as it draws: its fallback put back, and why said on the element (see RUNTIME).
  const fallback = el.innerHTML;
  const root = createRoot(el, {
    onUncaughtError(error) {
      queueMicrotask(() => {
        root.unmount();
        el.innerHTML = fallback;
        el.removeAttribute("data-hydrated");
        el.setAttribute("data-island-error", String(error?.message ?? error));
      });
    },
  });
  root.render(createElement(Island, props));
  return root;
}
`);
    }
    return entries;
  }

  /** Whether an island is Bun's to run: not written for Sluurp's own JSX. */
  // Kept per file version, so an island rewritten while serving is judged again.
  const ours = new Map<string, { at: number; buns: boolean }>();
  const isBuns = async (name: string) => {
    const file = Bun.file(join(app, "islands", `${name}.tsx`));
    const at = (await file.exists()) ? file.lastModified : 0;
    if (ours.get(name)?.at !== at) {
      const text = at ? await file.text() : "";
      ours.set(name, { at, buns: !!text && !/from\s+["']sluurp\/(reactive|kit|ui|ui\/jsx-runtime)/.test(text) && !/from\s+["']sluurp\/kit\//.test(text) });
    }
    return ours.get(name)!.buns;
  };
  /** <sluurp-island src="x"> … </sluurp-island> made <sluurp-react src="x"> … </sluurp-react> where x is Bun's. */
  const claimIslands = async (html: string, used: Set<string>) => {
    const tags = [...html.matchAll(/<sluurp-island\b[^>]*>|<\/sluurp-island>/g)];
    const stack: boolean[] = [];
    let out = "", at = 0;
    for (const t of tags) {
      const open = !t[0].startsWith("</");
      let rename = false;
      if (open) {
        const name = /\ssrc="([\w-]+)"/.exec(t[0])?.[1];
        rename = !!name && (await isBuns(name));
        if (rename) used.add(name!);
        stack.push(rename);
      } else rename = stack.pop() ?? false;
      out += html.slice(at, t.index) + (rename ? t[0].replace("sluurp-island", "sluurp-react") : t[0]);
      at = t.index! + t[0].length;
    }
    return out + html.slice(at);
  };

  return (req: Request) => asking.run(serverClient(req, core), () => draw(req));
  async function draw(req: Request): Promise<Response | null> {
    const url = new URL(req.url);
    if (url.pathname === CLIENT_PATH + "runtime.js") {
      return new Response(CLIENT_RUNTIME, { headers: { "content-type": "text/javascript; charset=utf-8", "cache-control": "no-cache" } });
    }
    if (url.pathname.startsWith(CLIENT_PATH)) {
      const all = await clientFiles();
      const file = all.get(url.pathname.slice(CLIENT_PATH.length));
      if (!file) return new Response(`no such client module (there are: ${[...all.keys()].join(", ")})`, { status: 404 });
      const forever = url.pathname.includes("/chunk-");
      return new Response(file.text, { headers: { "content-type": "text/javascript; charset=utf-8", "cache-control": forever ? "public, max-age=31536000, immutable" : "no-cache" } });
    }
    const answered = await answer(req);
    if (answered) return answered;
    let match = router.match(url.pathname);
    if (match && /[\\/]_/.test(match.filePath.slice(join(app, "routes").length))) match = null;
    // A .ts route only answers; it has no page to draw.
    if (match?.filePath.endsWith(".ts")) return null;
    if (req.method !== "GET") return null;
    // An address no page has, asked for as a page (not a file, not the API): routes/404.tsx, with its status.
    let status = 200;
    if (!match) {
      const page = (req.headers.get("accept") ?? "").includes("text/html") && !url.pathname.startsWith("/api/");
      const missing = page && !/\.\w+$/.test(url.pathname) && (await Bun.file(join(routes, "404.tsx")).exists());
      if (!missing) return null;
      match = { filePath: join(routes, "404.tsx"), params: {} } as unknown as NonNullable<typeof match>;
      status = 404;
    }
    used.clear();
    let content: string, data: any = {};
    if (match.filePath.endsWith(".md")) {
      const page = core.markdown(await Bun.file(match.filePath).text(), join(match.filePath, ".."), app, relative(app, match.filePath).replace(/\\/g, "/"));
      data = page.front ?? {};
      content = page.html;
    } else {
      const route = await fresh(match!.filePath);
      data = route.data ?? {};
      // The route and its React layouts, server components: called here, the client components in them marked for
      // the browser, what they wait for left for React to wait for (see rsc.ts).
      const plain = { url: url.pathname, params: match.params, query: Object.fromEntries(url.searchParams) };
      const props = { ...plain, sluurp: serverClient(req, core) };
      // A page or layout that is a client component ("use client") is sent to the browser with its props: those it
      // can be sent, not the server's own client.
      const own = (c: any, given: object) => (c?.["$$sluurpClient"] ? { ...plain, ...("data" in given ? { data } : {}) } : given);
      let tree: any = React.createElement(route.default, own(route.default, props));
      for (const Layout of await reactLayoutsOf(match.filePath)) tree = React.createElement(Layout, own(Layout, { ...props, data }), tree);
      const drawn = serverPass(React, tree, drawWhole);
      // React's layouts alone: streamed, the shell first and each <Suspense> part as its data comes.
      if (!(await layoutsOf(match.filePath)).length) {
        let failed: unknown = null;
        const stream = await renderToReadableStream(drawn, { onError: (e: unknown) => void (failed ??= e) }).catch((e: unknown) => {
          failed = e;
          return null;
        });
        if (!stream) return new Response(`<!doctype html><pre>${escape(String((failed as any)?.stack ?? failed))}</pre>`, { status: 500, headers: { "content-type": "text/html; charset=utf-8" } });
        const end = `<script type="module" src="${CLIENT_PATH}runtime.js"></script>`;
        // Said to be drawn on the server: an edit draws it again from here (the core's hot script), not a reload.
        const finish = (html: string) => core.finish(url.pathname, html.replace("</head>", '<meta name="sluurp-rendered" content="server"></head>'), url.host);
        // Streamed, its parts as their data comes: never held whole to be fingerprinted.
        return streamed(new Response(finishStream(stream, finish, end), { status, headers: { "content-type": "text/html; charset=utf-8", "cache-control": "no-cache" } }));
      }
      content = await drawWhole(drawn);
    }
    let wrapped: Raw = raw(content);
    for (const { dir, render } of await layoutsOf(match.filePath)) {
      wrapped = render({ url: url.pathname, data, content: wrapped, pages: pagesUnder(dir) }, tag);
    }
    // The islands the layouts placed: Bun's become <sluurp-react>, Sluurp's own stay for the core's runtime.
    let drawn = await claimIslands(wrapped.html, used);
    // The runtime on every page (a page navigated to without a reload may bring islands), and this page's islands
    // fetched at once rather than one after another.
    const scripts = `<script type="module" src="${CLIENT_PATH}runtime.js"></script>` + [...used].map((n) => `<link rel="modulepreload" href="${CLIENT_PATH}island-${n}.js">`).join("");
    // (A page with no layout has no </body>: at its end.)
    drawn = drawn.includes("</body>") ? drawn.replace("</body>", `${scripts}</body>`) : drawn + scripts;
    const html = await core.finish(url.pathname, drawn, url.host);
    return new Response(html, { status, headers: { "content-type": "text/html; charset=utf-8" } });
  };
}

/** The layout's `html` tag: values escaped, what is already HTML (raw, or another html`…`) as it is. */
class Raw { constructor(readonly html: string) {} toString() { return this.html; } }
const raw = (html: string) => new Raw(html);
const escape = (v: unknown) => String(v ?? "").replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;").replace(/"/g, "&quot;");
/** Markup a layout marks as such: html`…`, html.raw(str), or the core's raw(str) (`{ __raw }`, as its layouts write it). */
const isRaw = (x: unknown): x is { __raw: unknown } => !!x && typeof x === "object" && "__raw" in x;
function tag(strings: TemplateStringsArray, ...values: unknown[]) {
  let out = strings[0];
  values.forEach((v, i) => {
    const put = (x: unknown): string => (x instanceof Raw ? x.html : isRaw(x) ? String(x.__raw) : Array.isArray(x) ? x.map(put).join("") : x === false || x == null ? "" : escape(x));
    out += put(v) + strings[i + 1];
  });
  return raw(out);
}
tag.raw = (markup: unknown) => raw(String(markup ?? ""));
// (The core's layouts call raw() as a global: the same here.)
(globalThis as any).raw ??= (markup: unknown) => ({ __raw: String(markup) });
