// The kit's gallery, `bun dev/server.ts`: every story on one page, hot-updated by Bun as files change, styled by
// Updraft. The core is the debug build's addon (`cargo build` in host/addon). The data stories ask a Sluurp
// server: SLUURP_URL, or one on this machine's usual dev port.
import { basename, join } from "node:path";
import { copyFileSync, existsSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { execFileSync } from "node:child_process";
import type { ServerWebSocket } from "bun";
import { tailwind } from "../../host/runtime/updraft.ts";
import page from "./index.html";

// Loaded from a copy, so the build can replace the original while this runs.
const built = join(JSON.parse(execFileSync("cargo", ["metadata", "--format-version", "1", "--no-deps"], { cwd: import.meta.dir, encoding: "utf8", maxBuffer: 1 << 28 })).target_directory, "debug", "sluurp_addon.dll");
const copy = join(tmpdir(), `sluurp-core-${statSync(built).mtimeMs}.node`);
if (!existsSync(copy)) copyFileSync(built, copy);
const addon = { exports: {} as any };
process.dlopen(addon, copy);
const kit = join(import.meta.dir, "..");
const sluurp = process.env.SLUURP_URL ?? "http://127.0.0.1:19007";

/** A browser's socket, joined to one on the Sluurp server; what comes before that one opens waits. */
type Pipe = { url: string; far?: WebSocket; waiting: (string | Uint8Array<ArrayBuffer>)[] };

const server = Bun.serve({
  port: Number(process.env.PORT ?? 19020),
  development: { hmr: true, console: true },
  routes: {
    "/": page,
    "/api/*": async (req, srv) => {
      const url = new URL(req.url);
      const target = new URL(url.pathname + url.search, sluurp);
      if (req.headers.get("upgrade")?.toLowerCase() === "websocket") {
        target.protocol = target.protocol === "https:" ? "wss:" : "ws:";
        return srv.upgrade(req, { data: { url: target.href, waiting: [] } satisfies Pipe }) ? undefined : new Response("Not upgraded", { status: 400 });
      }
      const res = await fetch(target, { method: req.method, headers: req.headers, body: req.body, redirect: "manual" });
      // fetch has already decoded the body: its old encoding and length no longer hold.
      const headers = new Headers(res.headers);
      headers.delete("content-encoding");
      headers.delete("content-length");
      return new Response(res.body, { status: res.status, headers });
    },
    // The registry `bun run registry` built, for `bunx shadcn add` in an app being developed beside the kit.
    "/r/:name": (req) => new Response(Bun.file(join(kit, "public/r", basename(req.params.name)))),
    "/kit.css": async () => new Response(await tailwind(addon.exports, join(kit, "styles.css")), { headers: { "content-type": "text/css", "cache-control": "no-store" } }),
    // The demo sites beside the kit (../../sluurp-demosites), drawn by ?render&site=…: the kit's styles and theirs.
    "/demosites.css": async () => new Response(await tailwind(addon.exports, join(kit, "..", "..", "sluurp-demosites", "styles.css")), { headers: { "content-type": "text/css", "cache-control": "no-store" } }),
  },
  websocket: {
    open(ws: ServerWebSocket<Pipe>) {
      const far = new WebSocket(ws.data.url);
      far.binaryType = "arraybuffer";
      far.onopen = () => {
        for (const m of ws.data.waiting.splice(0)) far.send(m);
      };
      far.onmessage = (e) => ws.send(typeof e.data === "string" ? e.data : new Uint8Array(e.data as ArrayBuffer));
      far.onclose = (e) => ws.close(e.code === 1005 ? 1000 : e.code, e.reason);
      ws.data.far = far;
    },
    message(ws: ServerWebSocket<Pipe>, given) {
      const m = typeof given === "string" ? given : Uint8Array.from(given);
      const far = ws.data.far;
      if (far?.readyState === WebSocket.OPEN) far.send(m);
      else ws.data.waiting.push(m);
    },
    close(ws: ServerWebSocket<Pipe>) {
      ws.data.far?.close();
    },
  },
});
console.log(`Kit gallery on ${server.url}`);
