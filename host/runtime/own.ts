// What the host serves of Sluurp's own beside the apps: the theme and its fonts, the files a page loads by address
// (hot reload, client-side navigation, measuring), hot reload's events, and every page finished alike (the hot
// reload client while developing, which app it is, client-side navigation where asked, a CSP nonce).
import { watch, readFileSync, existsSync, statSync } from "node:fs";
import { join, relative, resolve, sep } from "node:path";
import { FRAME_HANDS, MARK } from "./page-tags.ts";
import themeCss from "../../client/theme/theme.css" with { type: "file" };
import { files } from "./embedded.ts";
import { versionAssets } from "./asset-versions.ts";
import { fonts } from "./theme-fonts.ts";
import { tests } from "./tests.ts";
import { streamed } from "./revalidate.ts";

type Core = { onProblem?(cb: (said: string) => void): void; filesChanged?(paths: string[]): void };

/** The apps served, by where: `""` for the app at `/`, `/todos` for one mounted there. */
export type Served = { prefix: string; dir: string }[];

const SCRIPTS: Record<string, string> = {
  "/sluurp.js": files.client,
  "/sluurp-live.js": files.live,
  "/sluurp-reactive.js": files.reactive,
  "/sluurp-nav.js": files.nav,
  "/sluurp-measure.js": files.measure,
};
const NONCE = "{{csp-nonce}}";
const ANY_CHANGE = "*";

export function own(core: Core, served: Served, dev: boolean) {
  const roots = served.map((s) => ({ prefix: s.prefix, dir: resolve(s.dir) }));
  const listeners = new Set<(event: string, data: string, id?: string) => void>();
  const feed = new Set<(line: string) => void>();
  const send = (event: string, data: string, id?: string) => listeners.forEach((l) => l(event, data, id));
  if (dev) {
    core.onProblem?.((said) => send("problem", said));
    for (const r of roots) watchApp(r.dir, core, send);
  }

  const testing = tests(roots);
  const file = (path: string, type: string, cache: string) => new Response(Bun.file(path), { headers: { "content-type": type, "cache-control": cache } });

  async function handle(req: Request): Promise<Response | null> {
    const url = new URL(req.url);
    const path = url.pathname;
    if (path === "/_/theme.css") return file(themeCss, "text/css; charset=utf-8", "no-cache");
    if (path.startsWith("/_/fonts/")) {
      const font = fonts[path.slice("/_/fonts/".length)];
      return font ? file(font, "font/woff2", "public, max-age=31536000, immutable") : new Response("no such font", { status: 404 });
    }
    if (SCRIPTS[path]) return file(SCRIPTS[path]!, "text/javascript; charset=utf-8", "no-cache");
    const tested = await testing(req);
    if (tested) return tested;
    if (!dev) return null;
    if (path === "/_sluurp/hot.js") {
      const map = Object.fromEntries(roots.map((r) => [r.prefix, r.dir.replaceAll("\\", "/")]));
      return new Response(`const ROOTS = ${JSON.stringify(map)};\n${await Bun.file(files.hotClient).text()}`, { headers: { "content-type": "text/javascript; charset=utf-8", "cache-control": "no-cache" } });
    }
    if (path === "/_sluurp/hot") return events(req, listeners);
    if (path === "/_sluurp/hot/report" && req.method === "POST") return report(await req.json(), feed);
    if (path === "/_sluurp/hot/feed") return following(req, feed);
    if (path.startsWith("/_sluurp/source/")) return source(path.slice("/_sluurp/source".length), roots);
    return null;
  }

  /** A page as it is sent: once only, a mounted app's page being finished by its own app first. `host` is the one asked. */
  function finish(path: string, html: string, host?: string): string {
    if (html.includes('src="/_sluurp/hot.js') || html.includes('<meta name="sluurp-app"')) return html;
    html = versionAssets(html, roots, host);
    const mount = roots.filter((r) => r.prefix && (path === r.prefix || path.startsWith(r.prefix + "/"))).map((r) => r.prefix.slice(1))[0];
    let added = dev ? FRAME_HANDS + MARK : "";
    if (mount) added += `<meta name="sluurp-app" content="${mount}">`;
    if (dev) added += `<script type="module" src="/_sluurp/hot.js${mount ? `?app=${mount}` : ""}"></script>`;
    if (usesNavigation(html) && !/src=["']\/sluurp-nav\.js["']/.test(html)) added += `<script type="module" src="/sluurp-nav.js"></script>`;
    if (!added && !html.includes(NONCE)) return html;
    const done = atHead(html, added);
    return done.includes(NONCE) ? withNonce(done) : done;
  }

  return { handle, finish };
}

/** Client-side navigation asked for: `sluurp-nav` on an element (not `="false"`), and a `sluurp-partial` region to swap. */
function usesNavigation(html: string) {
  if (!html.includes("sluurp-partial")) return false;
  return [...html.matchAll(/sluurp-nav(?!\.js)(="false"|='false')?/g)].some((m) => !m[1]);
}

/** Markup at the top of `<head>`, after a page's own import map if it has one. */
function atHead(html: string, added: string) {
  const map = html.search(/type=["']importmap["']/);
  if (map >= 0) {
    const end = html.indexOf("</script>", map);
    if (end >= 0) return html.slice(0, end + 9) + added + html.slice(end + 9);
  }
  const head = html.indexOf("<head>");
  return head >= 0 ? html.slice(0, head + 6) + added + html.slice(head + 6) : added + html;
}

/** A new nonce for the page each time it is sent, on every tag that runs or styles, and for what the page makes. */
function withNonce(html: string) {
  const nonce = Buffer.from(crypto.getRandomValues(new Uint8Array(16))).toString("hex");
  const first = `<meta property="csp-nonce" nonce="${nonce}"><script nonce="${nonce}">(()=>{const n=document.currentScript.nonce;const make=Document.prototype.createElement;Document.prototype.createElement=function(t,o){const e=make.call(this,t,o);if(/^(script|style|link)$/i.test(t))e.nonce=n;return e}})()</script>`;
  const placed = html.replaceAll(NONCE, nonce);
  const head = placed.indexOf("<head>");
  const withFirst = head >= 0 ? placed.slice(0, head + 6) + first + placed.slice(head + 6) : first + placed;
  return withFirst.replace(/<(script|style|link)\b(?![^>]*\bnonce=)/gi, `<$1 nonce="${nonce}"`);
}

/** Hot reload's events: each settled change (`changed`, the file or files, by when and what they now hold), and what
 * went wrong in server code (`problem`). */
function events(req: Request, listeners: Set<(event: string, data: string, id?: string) => void>) {
  let listener: (event: string, data: string, id?: string) => void;
  const stream = new ReadableStream({
    start(c) {
      const enc = new TextEncoder();
      listener = (event, data, id) => c.enqueue(enc.encode(`event: ${event}\n${id ? `id: ${id}\n` : ""}data: ${data}\n\n`));
      listeners.add(listener);
      const beat = setInterval(() => c.enqueue(enc.encode(": \n\n")), 15000);
      req.signal.addEventListener("abort", () => { clearInterval(beat); listeners.delete(listener); c.close(); });
    },
  });
  return new Response(stream, { headers: { "content-type": "text/event-stream", "cache-control": "no-cache" } });
}

/** Watches an app's folder: the events of one save gathered until it goes quiet, then the files named as served. */
function watchApp(dir: string, core: Core, send: (event: string, data: string, id?: string) => void) {
  const page = (p: string) => !p.split(/[\\/]/).some((part) => (part.startsWith(".") && part !== "." && part !== "..") || part === "node_modules" || part === "dist") && /\.(tsx?|jsx?|mjs|css|json|md|html|svg)$/.test(p);
  let seen = new Set<string>();
  let timer: Timer | null = null;
  let first = 0;
  try {
    watch(dir, { recursive: true }, (_, name) => {
      if (!name || !page(name)) return;
      if (!timer) first = Date.now();
      seen.add(join(dir, name));
      if (timer) clearTimeout(timer);
      timer = setTimeout(() => {
        timer = null;
        const files = [...seen];
        seen = new Set();
        const there = files.filter((f) => existsSync(f) && statSync(f).isFile());
        // As the page names them: the path in its app's folder.
        const named = (f: string) => relative(dir, f).split(sep).join("/");
        let changed = there.map(named).sort();
        // A file taken away, alone: named with a leading "-", so a page that never loaded it does nothing.
        if (!changed.length) changed = files.length === 1 ? [`-${named(files[0]!)}`] : [];
        const print = there.length === 1 ? Bun.hash(readFileSync(there[0]!)).toString(16) : "";
        core.filesChanged?.(changed);
        send("changed", changed.length === 1 ? changed[0]! : changed.length ? changed.join("|") : ANY_CHANGE, `${first}:${print}`);
      }, 30);
    });
  } catch (e) {
    console.warn(`hot reload: cannot watch ${dir}: ${e}`);
  }
}

/** What a page did with a change, printed where the server's output is read, and told to whoever follows the feed. */
function report(r: { path: string; kind: string; ms: number; why?: string }, feed: Set<(line: string) => void>) {
  const what: Record<string, string> = { swap: "swapped in place", css: "stylesheet swapped", same: "saved unchanged, nothing to do", unused: "not used by the page, nothing to do", broken: "did not load, shown in the overlay; the page kept" };
  const path = !r.path || r.path === ANY_CHANGE ? "files" : r.path;
  if (r.kind === "reload") console.log(`  \x1b[33mhot\x1b[0m ${path} \x1b[33mpage reloaded\x1b[0m in ${r.ms} ms${r.why ? ` \x1b[2m(${r.why})\x1b[0m` : ""}`);
  else console.log(`  \x1b[32mhot\x1b[0m ${path} \x1b[2m${what[r.kind] ?? "page reloaded"} in\x1b[0m ${r.ms} ms`);
  feed.forEach((f) => f(`${r.kind} ${path} ${r.ms}ms${r.why ? `: ${r.why}` : ""}`));
  return new Response(null, { status: 204 });
}

/** Each report as a line, as it happens: an agent editing code learns whether its edit swapped in place or reloaded. */
function following(req: Request, feed: Set<(line: string) => void>) {
  let line: (l: string) => void;
  const stream = new ReadableStream({
    start(c) {
      const enc = new TextEncoder();
      c.enqueue(enc.encode("following hot reload\n"));
      line = (l) => c.enqueue(enc.encode(l + "\n"));
      feed.add(line);
      req.signal.addEventListener("abort", () => { feed.delete(line); c.close(); });
    },
  });
  return streamed(new Response(stream, { headers: { "content-type": "text/plain; charset=utf-8", "cache-control": "no-cache" } }));
}

/** A file of an app being served, as written, for the error overlay to show the lines around a failure. */
function source(path: string, roots: { prefix: string; dir: string }[]) {
  const root = [...roots].sort((a, b) => b.prefix.length - a.prefix.length).find((r) => r.prefix === "" || path.startsWith(r.prefix + "/"));
  if (!root || path.split("/").some((p) => p === ".." || p.startsWith("."))) return new Response(null, { status: 404 });
  const file = resolve(root.dir, "." + path.slice(root.prefix.length));
  if (!file.startsWith(root.dir + sep) || !existsSync(file)) return new Response(null, { status: 404 });
  return new Response(Bun.file(file), { headers: { "content-type": "text/plain; charset=utf-8", "cache-control": "no-store" } });
}
