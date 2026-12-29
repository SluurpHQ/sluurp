// Server components and client components, as React Server Components have them, rendered here.
//
// A route (`routes/*.tsx`) and what it draws are server components: run here only, `async` when they wait for data,
// never sent to the browser. A component exported by a file that starts with "use client" is a client component: where
// a server component draws one, it is rendered here too, and in the page it is wrapped in <sluurp-react> with its props,
// for the browser to hydrate (its module bundled with the others, React shared). JSX a server component hands a client
// component (its children, or any prop) is drawn here and given as HTML.
//
// The server pass is ours (`resolve`): server components are called (and awaited), and what is left (HTML tags and
// client components) is drawn by React. The browser's side is <sluurp-react>, which imports its module and hydrates.
import { REACT_IMPORTS, ownReactImports, reactFor, signalsFile } from "./react-runtime.ts";
import { plugin } from "bun";
import { readFileSync, statSync } from "node:fs";
import { join, relative, resolve as resolvePath } from "node:path";
import { files as embedded } from "./embedded.ts";
import { CLIENT_IMPORTS, clientFile, ownClientImports } from "./client-package.ts";
// The serializer, as the browser gets it (the file above) and as the server uses it (loaded from that file).
const { stringify } = await import(embedded.serial);
import { clientBridge, importsOther, isSolidStyle, toSolidStyle, twistShortNames } from "./twist.ts";

/** A client component's mark: its module and export (`<hash>#Button`). */
const CLIENT = "$$sluurpClient";

/**
 * In development, counted up whenever a file of the app changes: each import between the app's own files carries it
 * (`./x.tsx?v=3`), so a route imported again has every module under it as it is now (Bun keeps a module it loaded
 * for good, by its address).
 */
let generation = 0;
export const currentGeneration = () => generation;
export function changed() {
  generation++;
}
/** A file's imports of the app's own files at this generation: loaded again after any change. */
export const atGeneration = (read: string) =>
  read.replace(/(\bfrom\s*|\bimport\s*\(?\s*)(["'])(\.\.?\/[^"'?]+)\2/g, (_, lead, q, spec) => `${lead}${q}${spec}?v=${generation}${q}`);

/** The client modules seen here, by the hash they are fetched as. */
const modules = new Map<string, string>();
/** Each one's file from the app's folder (`components/cart.tsx`): what an edit names, in development. */
const files = new Map<string, string>();
const hashOf = (path: string) => Bun.hash(path).toString(36);

/**
 * Marks every export of an app's "use client" file as a client component, as it is loaded here: its source is not
 * changed, only told what it is at its end (a module imports itself, to see its exports as they were made).
 */
/** What these loaders ask of the core: a type argument's schema written into its call (see ts_schema.rs). */
type Given = { schemaGiven(source: string, path: string): string | null; designMarks(source: string, name: string): string | null };

/** While developing, each JSX element marked with where it is written (for Hawkeye), from the file as written: before any rewrite moves its offsets. */
export const marked = (core: Given, root: string, path: string, read: string) => core.designMarks(read, relative(root, path).replace(/\\/g, "/")) ?? read;

export function clientComponents(app: string, core: Given, developing = false) {
  const root = resolvePath(app);
  plugin({
    name: "sluurp-client-components",
    setup(build) {
      // The app's own files only (Bun's runtime plugins load what they match: they cannot hand a file back).
      const within = root.replace(/[.*+?^${}()|[\]\\]/g, "\\$&").replace(/\\\\/g, "[\\\\/]");
      // Not an island (islands/<name>.tsx): pages.ts wraps those, and the first hook that matches a file is the one.
      const filter = new RegExp(`^${within}[\\\\/](?!node_modules[\\\\/])(?!(?:.*[\\\\/])?islands[\\\\/][\\w-]+\\.tsx(\\?.*)?$)(?:(?![\\\\/]node_modules[\\\\/]).)*\\.(tsx|jsx|ts|js)(\\?.*)?$`, "i");
      build.onLoad({ filter }, async (args) => {
        const path = args.path.split("?")[0]!;
        const loader = path.endsWith(".tsx") ? "tsx" : path.endsWith(".jsx") ? "jsx" : path.endsWith(".ts") ? "ts" : "js";
        // React's JSX, whatever tsconfig.json is beside the folder Sluurp was started in (a file's own pragma wins).
        // Each `schemaOf<T>()`, `mock<T>()`, `ctx.ai<T>(…)` given its type's schema, which Bun's compiling erases.
        let read = await Bun.file(path).text();
        if (developing) read = marked(core, root, path, read);
        read = core.schemaGiven(read, path) ?? read;
        if (developing) read = atGeneration(read);
        // Sluurp's React on: its imports of React's modules are ours; and of Sluurp's client, this server's.
        read = ownClientImports(ownReactImports(read, app));
        // A Solid-style file (Twist): compiled, its JSX and Solid's API Twist's server build; the rest React's JSX.
        const source = isSolidStyle(read)
          ? await toSolidStyle(read, path, "server")
          : (loader === "tsx" || loader === "jsx") && !read.includes("@jsxImportSource") ? `/** @jsxImportSource react */ ${read}` : read;
        if (!/^\s*(\/\/[^\n]*\n|\/\*[\s\S]*?\*\/\s*)*["']use client["']/.test(source)) return { contents: source, loader };
        const id = hashOf(path);
        modules.set(id, path);
        files.set(id, relative(root, path).replace(/\\/g, "/"));
        // Itself as it was loaded (with its generation, in development): the same module, not another copy.
        const self = JSON.stringify(args.path.replace(/\\/g, "/"));
        return {
          loader,
          contents: `${source}
import * as __sluurpSelf from ${self};
for (const [__k, __v] of Object.entries(__sluurpSelf)) if (typeof __v === "function" || (__v && typeof __v === "object" && "$$typeof" in __v)) __v[${JSON.stringify(CLIENT)}] = ${JSON.stringify(id)} + "#" + __k;
`,
        };
      });
    },
  });
}

type ReactLike = typeof import("react");

/** JSX handed to a client component, drawn here: given to it as HTML, in a tag that holds it as it is. */
const HTML = "sluurp-html";

/**
 * What a server component has not drawn yet, while its data comes: React waits for it with `use`, so the page's shell
 * goes first and what is inside a <Suspense> follows as it is ready (`renderToReadableStream`). One per pending part,
 * made once, so React finds the same promise each time it asks.
 */
function pending(React: ReactLike, promise: Promise<any>) {
  return React.createElement(Pending, { promise, use: (React as any).use });
}
function Pending({ promise, use }: { promise: Promise<any>; use: (p: Promise<any>) => any }) {
  return use(promise);
}

/**
 * The server pass: server components called (all at once, their data asked for side by side), the tree left of HTML
 * tags and client components, each client component in its <sluurp-react>; what a server component still waits for
 * is left for React to wait for (`pending`). `renderStatic` draws JSX a server component gives a client component.
 */
export function resolve(React: ReactLike, node: any, renderStatic: (node: any) => Promise<string>): any {
  if (node == null || typeof node === "boolean" || typeof node === "string" || typeof node === "number") return node;
  if (Array.isArray(node)) return node.map((n) => resolve(React, n, renderStatic));
  if (typeof node.then === "function") return pending(React, Promise.resolve(node).then((v) => resolve(React, v, renderStatic)));
  if (!React.isValidElement(node)) return node;
  const el: any = node;
  const type = el.type;
  const mark: string | undefined = type?.[CLIENT];
  if (mark) {
    const entries = Object.entries(el.props ?? {});
    const make = (given: Record<string, unknown>, sent: Record<string, unknown>) => {
      let props: string;
      try {
        props = stringify(sent);
      } catch (e: any) {
        throw new Error(`a client component (${mark}) is given what cannot be sent to the browser: ${e?.message ?? e}`);
      }
      return React.createElement("sluurp-react", { key: el.key, "data-c": mark, "data-f": files.get(mark.split("#")[0]!), "data-props": props, style: { display: "contents" } }, React.createElement(type, given));
    };
    if (!entries.some(([, v]) => isJsx(React, v))) return make(el.props ?? {}, el.props ?? {});
    // Its JSX props as the browser will have them: drawn here (once their data is in), given as HTML.
    return pending(
      React,
      (async () => {
        const given: Record<string, unknown> = {};
        const sent: Record<string, unknown> = {};
        for (const [k, v] of entries) {
          if (!isJsx(React, v)) {
            given[k] = sent[k] = v;
            continue;
          }
          const html = await renderStatic(resolve(React, v, renderStatic));
          given[k] = React.createElement(HTML, { style: { display: "contents" }, dangerouslySetInnerHTML: { __html: html } });
          sent[k] = { $$html: html };
        }
        return make(given, sent);
      })(),
    );
  }
  // A Solid-style component (Twist): drawn by React's renderer through Twist's server host, as it is.
  if (type?.[Symbol.for("twist.component")]) return el;
  if (typeof type === "function" && !(type.prototype && type.prototype.isReactComponent)) {
    // A server component: what it draws, now or once its data is in.
    return resolve(React, type(el.props), renderStatic);
  }
  // An island (pages.ts wraps each in <sluurp-react data-island>): React draws it, hooks and all, as it is.
  if (type === "sluurp-react") return el;
  // An HTML tag, a fragment, a <Suspense>, a provider: its children passed over, the rest as it is.
  if (el.props && "children" in el.props) {
    const children = resolve(React, el.props.children, renderStatic);
    return React.cloneElement(el, undefined, ...(Array.isArray(children) ? children : [children]));
  }
  return el;
}

/**
 * A page React streams, finished as the core finishes its pages (import map, client-side navigation, hot reload): the
 * core's `finish` given the page's <head> and an empty body once the shell has it, and what it adds put in place as
 * the page goes out (to the head, the <body> tag, and before </body>); `end` too, before </body>.
 */
export function finishStream(stream: ReadableStream<Uint8Array>, finish: (html: string) => Promise<string>, end: string): ReadableStream<Uint8Array> {
  const SPLIT = "<!--sluurp-split-->";
  const encoder = new TextEncoder();
  const decoder = new TextDecoder();
  const reader = stream.getReader();
  return new ReadableStream<Uint8Array>({
    async start(out) {
      let buffer = "";
      let done = false;
      while (!done && !buffer.includes("</head>")) {
        const next = await reader.read();
        done = next.done;
        if (next.value) buffer += decoder.decode(next.value, { stream: true });
      }
      const at = buffer.indexOf("</head>");
      if (at < 0) {
        // No document of its own (a page without an <html> layout): finished whole.
        while (!done) {
          const next = await reader.read();
          done = next.done;
          if (next.value) buffer += decoder.decode(next.value, { stream: true });
        }
        out.enqueue(encoder.encode(await finish(buffer.includes("</body>") ? buffer.replace("</body>", `${end}</body>`) : buffer + end)));
        out.close();
        return;
      }
      const finished = await finish(`${buffer.slice(0, at + 7)}<body>${SPLIT}</body></html>`);
      const [top, bottom = ""] = finished.split(SPLIT);
      const headEnd = top!.indexOf("</head>") + 7;
      const bodyTag = /^\s*<body([^>]*)>/.exec(top!.slice(headEnd));
      const atBodyStart = bodyTag ? top!.slice(headEnd + bodyTag[0].length) : "";
      const beforeBodyEnd = bottom.replace(/<\/body>\s*<\/html>\s*$/, "") + end;
      // The rest of what React sent so far: its <body> tag given the core's attributes and what goes at its start.
      let rest = buffer.slice(at + 7).replace(/<body([^>]*)>/, (_, own) => `<body${own}${bodyTag?.[1] ?? ""}>${atBodyStart}`);
      out.enqueue(encoder.encode(top!.slice(0, headEnd)));
      // Held back a little, so </body> is seen whole when it comes.
      const push = (text: string, last: boolean) => {
        rest += text;
        const close = rest.lastIndexOf("</body>");
        if (close >= 0) {
          out.enqueue(encoder.encode(rest.slice(0, close) + beforeBodyEnd));
          rest = rest.slice(close);
        }
        if (last) {
          out.enqueue(encoder.encode(rest));
          rest = "";
        } else if (rest.length > 16) {
          out.enqueue(encoder.encode(rest.slice(0, -16)));
          rest = rest.slice(-16);
        }
      };
      push("", done);
      while (!done) {
        const next = await reader.read();
        done = next.done;
        push(next.value ? decoder.decode(next.value, { stream: true }) : "", done);
      }
      out.close();
    },
  });
}

const isJsx = (React: ReactLike, v: unknown): boolean => React.isValidElement(v) || (Array.isArray(v) && v.some((x) => isJsx(React, x)));

/** Where the browser fetches a client module (`/_rsc/<hash>.js`). */
export const CLIENT_PATH = "/_rsc/";

/** The app's islands (islands/<name>.tsx) as entries of the same build: each entry's source, by name. */
export type IslandEntries = { stamp(): string; entries(): Promise<Map<string, string>> };

/**
 * Every client module seen and every island, bundled together for the browser (one React, one Twist, and what they
 * share in chunks of their own), each with a `mount(element, …)` that hydrates its component where the server drew
 * it. From memory: nothing is written into the app. Built again when one of them changes.
 */
export function clientBundles(app: string, core: Given & { rpcForBrowser(source: string, path: string): string }, developing = false, islands?: IslandEntries) {
  let built: { stamp: string; files: Promise<Map<string, { text: string; type: string }>> } | null = null;
  // Its modules and the files they import may have changed: built again at a new generation.
  const stampOf = () => `${generation}|` + [...modules.values()].map((p) => `${p}:${statSync(p).mtimeMs}`).sort().join("|") + "|" + (islands?.stamp() ?? "");
  return function files() {
    const stamp = stampOf();
    if (built?.stamp === stamp) return built.files;
    const ids = [...modules.keys()];
    const files = (async () => {
      const placed = islands ? await islands.entries() : new Map<string, string>();
      // None seen yet (no page drawn since the server started) and no islands: nothing to build.
      if (!ids.length && !placed.size) return new Map<string, { text: string; type: string }>();
      const out = await Bun.build({
        entrypoints: [...ids.map((id) => `sluurp-rsc:${id}`), ...[...placed.keys()].map((n) => `sluurp-rsc:island-${n}`)],
        splitting: true,
        // While developing: readable, with the sources in the browser's devtools and errors pointing at them.
        minify: !developing,
        sourcemap: developing ? "inline" : "none",
        target: "browser",
        publicPath: CLIENT_PATH,
        naming: { entry: "[name].[ext]", chunk: "chunk-[hash].[ext]", asset: "[name]-[hash].[ext]" },
        define: { "process.env.NODE_ENV": JSON.stringify("production") },
        plugins: [
          ...(developing ? [] : [twistShortNames()]),
          {
            name: "sluurp-rsc",
            setup(build) {
              build.onResolve({ filter: /^sluurp-rsc:/ }, (args) => ({ path: args.path.slice("sluurp-rsc:".length), namespace: "sluurp-rsc" }));
              // What an entry imports (React, the client module): from the app's folder.
              build.onResolve({ filter: REACT_IMPORTS }, (args) => ({ path: reactFor(args.path, app) }));
              // Sluurp's client is this server's own (its call protocol among it).
              build.onResolve({ filter: CLIENT_IMPORTS }, (args) => {
                const file = clientFile(args.path, "browser");
                return file ? { path: file } : undefined;
              });
              // One copy of the signals, Twist's (not one of the app's).
              build.onResolve({ filter: /^@sluurp\/(twist\/)?signals$/ }, () => ({ path: signalsFile() }));
              // A "use server" function a client component calls: its body left on the server, a call to it here (the
              // core's own rewrite), made by the app's @sluurp/client/rpc.
              const root = resolvePath(app);
              build.onLoad({ filter: /\.(tsx|jsx|ts|js)$/ }, async (args) => {
                if (!args.path.startsWith(root) || /[\\/]node_modules[\\/]/.test(args.path)) return undefined;
                const written = await Bun.file(args.path).text();
                // Marked as on the server, or the page it hydrates would not match.
                const read = developing ? marked(core, root, args.path, written) : written;
                // A type argument's schema written into its call, as on the server.
                const given = core.schemaGiven(read, args.path);
                let source = given ?? read;
                // A Solid-style file: compiled, its JSX and Solid's API Twist's (the browser's build).
                const solid = isSolidStyle(source);
                // One kind importing the other: the bridge, so either can render the other (none in an app of one kind).
                const bridge = importsOther(source, args.path, root) ? clientBridge() : "";
                if (solid) source = await toSolidStyle(source, args.path, "client");
                if (!solid && !bridge && !source.includes("use server") && given === null && read === written) return undefined;
                source = bridge + source;
                const loader = args.path.endsWith(".tsx") ? "tsx" : args.path.endsWith(".jsx") ? "jsx" : args.path.endsWith(".ts") ? "ts" : "js";
                return { contents: source.includes("use server") ? core.rpcForBrowser(source, relative(root, args.path).replace(/\\/g, "/")) : source, loader };
              });
              build.onLoad({ filter: /^island-/, namespace: "sluurp-rsc" }, (args) => ({
                loader: "tsx",
                resolveDir: app,
                contents: placed.get(args.path.slice("island-".length))!,
              }));
              build.onLoad({ filter: /.*/, namespace: "sluurp-rsc" }, (args) => ({
                loader: "js",
                resolveDir: app,
                // React mounts it: a Solid-style module needs the bridge.
                contents: (isSolidStyle(readFileSync(modules.get(args.path)!, "utf8")) ? clientBridge() : "") + `import * as M from ${JSON.stringify(modules.get(args.path)!.replace(/\\/g, "/"))};
import { createElement } from "react";
import { createRoot, hydrateRoot } from "react-dom/client";
import { parse } from "@sluurp/client/serial";
// JSX the server drew, given back as the HTML it is.
const revive = (v) => v && typeof v === "object" && "$$html" in v ? createElement("${HTML}", { style: { display: "contents" }, dangerouslySetInnerHTML: { __html: v.$$html } }) : v;
export function mount(el, name, fresh) {
  const props = Object.fromEntries(Object.entries(parse(el.dataset.props || "[{}]")).map(([k, v]) => [k, revive(v)]));
  if (!fresh) return hydrateRoot(el, createElement(M[name], props));
  const root = createRoot(el);
  root.render(createElement(M[name], props));
  return root;
}
`,
              }));
            },
          },
        ],
      });
      if (!out.success) throw new Error(out.logs.join("\n"));
      const map = new Map<string, { text: string; type: string }>();
      // An entry is named as it was asked for (`sluurp-rsc:<hash>.js`): served as `<hash>.js`.
      for (const o of out.outputs) map.set(o.path.split(/[\\/]/).pop()!.replace(/^sluurp-rsc:/, ""), { text: await o.text(), type: o.type });
      // The CSS an entry's components import (React Bits' GradientBlinds.css), put on the page by its code.
      for (const [file, css] of map) {
        if (!file.endsWith(".css")) continue;
        const js = map.get(file.replace(/\.css$/, ".js"));
        if (js) js.text = `document.head.append(Object.assign(document.createElement("style"), { textContent: ${JSON.stringify(css.text)} }));\n` + js.text;
      }
      return map;
    })();
    built = { stamp, files };
    return files;
  };
}

/** <sluurp-react data-c="<hash>#Name">: its module imported and its component hydrated there; unmounted when it goes. */
export const RUNTIME = `// An island is a wrapper only: its content is what lays out.
if (!document.getElementById("sluurp-react-style")) {
  const style = document.createElement("style");
  style.id = "sluurp-react-style";
  style.textContent = "sluurp-react{display:contents}";
  document.head.append(style);
}
if (!customElements.get("sluurp-react")) customElements.define("sluurp-react", class extends HTMLElement {
  connectedCallback() {
    if (this.__mounted || this.__waiting) return;
    // When it wakes: at once, when scrolled near (\`client="visible"\`), when a media query holds
    // (\`client="media:(min-width: 800px)"\`), or never (\`client="never"\`: its markup is all there is).
    const when = this.getAttribute("client") || "";
    if (when === "never") return;
    const wake = () => {
      this.__waiting = null;
      this.wake();
    };
    // A wrapper has no box of its own (display: contents): what it holds is watched.
    const seen = this.firstElementChild;
    if (when === "visible" && seen && "IntersectionObserver" in window) {
      const io = new IntersectionObserver((all) => all.some((e) => e.isIntersecting) && (io.disconnect(), wake()), { rootMargin: "200px" });
      io.observe(seen);
      this.__waiting = () => io.disconnect();
      return;
    }
    if (when.startsWith("media:")) {
      const query = matchMedia(when.slice("media:".length));
      if (!query.matches) {
        const change = () => query.matches && (query.removeEventListener("change", change), wake());
        query.addEventListener("change", change);
        this.__waiting = () => query.removeEventListener("change", change);
        return;
      }
    }
    this.wake();
  }
  wake() {
    const c = this.dataset.c;
    let loading = null;
    if (c) {
      const [file, name] = c.split("#");
      loading = import("${CLIENT_PATH}" + file + ".js").then((m) => m.mount(this, name));
    } else {
      // An island (islands/<name>.tsx), as before.
      const island = this.dataset.island || this.getAttribute("src");
      if (island) loading = import("${CLIENT_PATH}island-" + island + ".js").then((m) => m.mount(this));
    }
    if (!loading) return;
    // Live once mounted; a broken one keeps what it showed and says why, its neighbours untouched.
    this.__mounted = loading.then(
      (root) => (this.setAttribute("data-hydrated", ""), root),
      (error) => {
        this.setAttribute("data-island-error", String(error?.message ?? error));
        console.error(error);
      },
    );
  }
  disconnectedCallback() {
    queueMicrotask(() => {
      if (this.isConnected) return;
      this.__waiting?.();
      this.__waiting = null;
      const mounted = this.__mounted;
      this.__mounted = null;
      Promise.resolve(mounted).then((root) => root?.unmount?.());
    });
  }
});
// In development: a client component's file changed, so it is mounted again with its module as it is now (the page
// around it is drawn again by the server, see the core's hot script; the others keep their state).
if (!window.__sluurpReactHot) {
  window.__sluurpReactHot = true;
  addEventListener("sluurp:changed", (e) => {
    const path = e.detail?.path || "";
    if (!/\.(tsx|jsx|ts|js)$/.test(path)) return;
    const v = Date.now();
    for (const el of document.querySelectorAll("sluurp-react[data-c]")) {
      if (el.dataset.f !== path) continue;
      const [file, name] = el.dataset.c.split("#");
      Promise.resolve(el.__mounted).then((root) => {
        root?.unmount?.();
        el.__mounted = import("${CLIENT_PATH}" + file + ".js?v=" + v).then((m) => m.mount(el, name, true));
      });
    }
    // Islands placed in markup (<sluurp-react src>), drawn only here: an island or a file it may import changed, so
    // each is mounted again from its bundle as it is now. Nothing else to do for a page the server did not draw.
    if (/^routes\\//.test(path)) return;
    const placed = [...document.querySelectorAll("sluurp-react[src]:not([data-c]):not([data-island])")];
    for (const el of placed) {
      Promise.resolve(el.__mounted).then((root) => {
        root?.unmount?.();
        el.__mounted = import("${CLIENT_PATH}island-" + el.getAttribute("src") + ".js?v=" + v).then((m) => m.mount(el));
      });
    }
    if (placed.length && !document.querySelector('meta[name="sluurp-rendered"]')) e.preventDefault();
  });
}`;

/** The app's file a route is, from the app's folder: for errors. */
export const named = (app: string, path: string) => relative(app, path).replace(/\\/g, "/");
