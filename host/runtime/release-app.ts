// An app as production serves it: bundled (minified, its routes' code split into chunks of their own), kept in memory,
// each file compressed once (brotli, gzip) and served for good under a name that says its content. Bun's own HTML
// routes neither split by route nor compress what they send.
//
// Bundled ahead by `sluurp build` into the app's `dist/` folder, it is read from there: the server then needs
// neither the app's packages nor the time to bundle. Without one, it is bundled as the server starts.
import { existsSync, mkdirSync, readdirSync, readFileSync, renameSync, rmSync, statSync, utimesSync, writeFileSync } from "node:fs";
import { dirname, join, relative, resolve, sep } from "node:path";
import { planChunks, planPlugin } from "./chunk-plan.ts";
import { addonPath } from "./addon.ts";
import { twistShortNames } from "./twist.ts";
import { vfs } from "./vfs.ts";
import { CLIENT_IMPORTS, clientFile, clientVersion } from "./client-package.ts";
import { version as twistVersion } from "../twist-files.ts";
import { brotliCompress, constants, gzipSync } from "node:zlib";
import { promisify } from "node:util";

const brotli = promisify(brotliCompress);

type File = { body: Uint8Array<ArrayBuffer>; type: string; br?: Uint8Array<ArrayBuffer>; gz?: Uint8Array<ArrayBuffer>; locked?: string };

export type Release = {
  /** The page, as Bun wrote it: its scripts and styles at their addresses under `base`. */
  html: string;
  /** What `path` answers, compressed as `accept` allows; null for an address that is not one of the app's files. */
  serve(path: string, accept: string): Response | null;
};

/** Where `sluurp build` puts an app's bundle, in its own folder. */
const RELEASE = "dist";
/** What a bundle takes from the server that builds it (its client, its React): one made by another is made again. */
const RUNTIME = `${clientVersion}.${twistVersion}`;

/** The app's bundle: the one built ahead if there is one for this address, else built now. */
export async function releaseApp(app: string, base: string): Promise<Release> {
  const kept = readRelease(app, base);
  if (kept && !kept.stale) {
    console.log(`Serving ${app} as built ahead (${RELEASE}/)`);
    return served(kept.html, kept.files);
  }
  if (kept) console.error(`${app}/${RELEASE} ${kept.stale}: bundled again here (sluurp build makes it again)`);
  let made: Awaited<ReturnType<typeof bundled>>;
  try {
    made = await bundled(app, base);
  } catch (error) {
    // Where it cannot be (its packages are not here): the one built ahead, as it is, rather than none.
    if (!kept) throw error;
    console.error(`${app} could not be bundled here, so ${RELEASE}/ is served as it was built: ${(error as Error).message}`);
    return served(kept.html, kept.files);
  }
  const { html, files } = made;
  // Compressed once, in the background: until each is, it goes as it is.
  void (async () => {
    for (const file of files.values()) await compress(file);
  })();
  return served(html, files);
}

/** `sluurp build`: the app bundled and compressed into its `dist/` folder, for the server to serve as it is. */
export async function writeRelease(app: string, base: string): Promise<void> {
  const { html, files } = await bundled(app, base);
  // Its stylesheet too (as spa.ts builds it, from the app's styles.css or the one components.json names): what it
  // imports (shadcn/tailwind.css, tw-animate-css) is in node_modules here, and not on the server.
  const shadcn = existsSync(join(app, "components.json")) ? JSON.parse(readFileSync(join(app, "components.json"), "utf8")) : null;
  const sheet = join(app, shadcn?.tailwind?.css ?? "styles.css");
  if (existsSync(sheet)) {
    const css: string = require(addonPath()).tailwind(sheet, dirname(sheet));
    files.set(`${base}_app.css`, { body: new TextEncoder().encode(css), type: "text/css;charset=utf-8" });
  }
  const dir = join(app, RELEASE);
  rmSync(dir, { recursive: true, force: true });
  mkdirSync(dir, { recursive: true });
  writeFileSync(join(dir, "index.html"), html);
  const listed: Record<string, { type: string; br?: boolean; gz?: boolean }> = {};
  let bytes = 0;
  for (const [path, file] of files) {
    await compress(file);
    const name = path.slice(base.length);
    mkdirSync(dirname(join(dir, name)), { recursive: true });
    writeFileSync(join(dir, name), file.body);
    if (file.br) writeFileSync(join(dir, `${name}.br`), file.br);
    if (file.gz) writeFileSync(join(dir, `${name}.gz`), file.gz);
    listed[name] = { type: file.type, br: !!file.br, gz: !!file.gz };
    bytes += file.br?.length ?? file.body.length;
  }
  writeFileSync(join(dir, "release.json"), JSON.stringify({ base, runtime: RUNTIME, files: listed }, null, 1));
  console.log(`Built ${app} into ${RELEASE}/: ${files.size} files, ${Math.round(bytes / 1024)} kB compressed`);
}

/** The bundle built ahead, if it is for this address; `stale` says why it is not what this server would build now. */
function readRelease(app: string, base: string): { html: string; files: Map<string, File>; stale?: string } | null {
  const dir = join(app, RELEASE);
  if (!existsSync(join(dir, "release.json"))) return null;
  const made = JSON.parse(readFileSync(join(dir, "release.json"), "utf8")) as { base: string; runtime?: string; files: Record<string, { type: string; br?: boolean; gz?: boolean; sealed?: string[] }> };
  if (made.base !== base) {
    console.error(`${app}/${RELEASE} was built for ${made.base}, not ${base}: bundled again here`);
    return null;
  }
  // Built by another Sluurp (its client or React are not this one's), or before the app last changed.
  const newer = made.runtime === RUNTIME ? changedSince(app, statSync(join(dir, "release.json")).mtimeMs) : null;
  const stale = made.runtime !== RUNTIME ? "was built by another Sluurp (its client or React differ)" : newer ? `is older than ${newer}` : undefined;
  const files = new Map<string, File>();
  for (const [name, f] of Object.entries(made.files)) {
    const read = (file: string) => readFileSync(join(dir, file));
    try {
      files.set(`${base}${name}`, { body: read(name), type: f.type, br: f.br ? read(`${name}.br`) : undefined, gz: f.gz ? read(`${name}.gz`) : undefined });
    } catch (error) {
      console.error(`${app}/${RELEASE}/${name}: ${(error as Error).message}`);
      files.set(`${base}${name}`, { body: new Uint8Array(), type: f.type, locked: (error as Error).message });
    }
  }
  return { html: readFileSync(join(dir, "index.html"), "utf8"), files, stale };
}

/** A file of the app's own (not its bundle, packages or dot folders) changed after `since`, or none. */
function changedSince(app: string, since: number): string | null {
  const walk = (dir: string): string | null => {
    for (const e of readdirSync(dir, { withFileTypes: true })) {
      if (e.name.startsWith(".") || e.name === RELEASE || e.name === "node_modules") continue;
      const path = join(dir, e.name);
      if (e.isDirectory()) {
        const found = walk(path);
        if (found) return found;
      } else if (/\.(tsx?|jsx?|mjs|css|html|json|md)$/.test(e.name) && statSync(path).mtimeMs > since) return path.slice(app.length + 1).replace(/\\/g, "/");
    }
    return null;
  };
  return walk(app);
}

async function compress(file: File) {
  if (!/^(text\/|application\/(javascript|json)|image\/svg)/.test(file.type) || file.body.length < 1024) return;
  file.gz = gzipSync(file.body, { level: 9 });
  file.br = await brotli(file.body, { params: { [constants.BROTLI_PARAM_QUALITY]: 11, [constants.BROTLI_PARAM_SIZE_HINT]: file.body.length } });
}

/** A file of the app's with server functions, bundled with a call where each `"use server"` body is (the core's rpc). */
function serverBodiesOut(app: string) {
  const root = resolve(app);
  return {
    name: "sluurp-server-bodies-out",
    setup(build: any) {
      // The client is this server's own (its call protocol among it): never one installed beside the app.
      build.onResolve({ filter: CLIENT_IMPORTS }, (args: { path: string }) => {
        const file = clientFile(args.path, "browser");
        return file ? { path: file } : undefined;
      });
      build.onLoad({ filter: /\.(tsx|ts|jsx|js|mjs)$/ }, async (args: { path: string }) => {
        const toBrowser = (globalThis as any).__sluurpRpcForBrowser as ((source: string, path: string) => string) | undefined;
        const path = resolve(args.path);
        // (A plugin's file only the store has, a sealed one's opened code among them: the aliases plugin reads it.)
        if (!toBrowser || !path.startsWith(root + sep) || /[\\/]node_modules[\\/]/.test(path) || !existsSync(path)) return undefined;
        const text = await Bun.file(path).text();
        if (!text.includes("use server")) return undefined;
        const ext = path.split(".").pop()!;
        return { contents: toBrowser(text, relative(root, path).replace(/\\/g, "/")), loader: (ext === "mjs" ? "js" : ext) as any };
      });
    },
  };
}

/** The app's bundle, built with the plugin Bun's own serving uses; its errors thrown, each with where it is. */
async function bundled(app: string, base: string): Promise<{ html: string; files: Map<string, File>; inputs: Map<string, string[]> }> {
  const config = /--config=(\S+)/.exec(process.env.BUN_OPTIONS ?? "")?.[1];
  const plugins = [twistShortNames(), serverBodiesOut(app), ...(config ? [(await import(join(dirname(config), "aliases-plugin.js"))).default] : [])];
  const bundle = (extra: any[]) =>
    Bun.build({
      entrypoints: [join(app, "index.html")],
      plugins: [...extra, ...plugins],
      minify: true,
      splitting: true,
      target: "browser",
      publicPath: base,
      naming: { entry: "[name].[ext]", chunk: "_app/[name]-[hash].[ext]", asset: "_app/[name]-[hash].[ext]" },
      define: { "process.env.NODE_ENV": JSON.stringify("production") },
      metafile: true,
      throw: false,
    });
  const failed = (r: any) => new Error(r.logs.map((l: any) => (l.position ? `${l.message} (${l.position.file}:${l.position.line})` : String(l))).join("\n") || "no error given");
  // Built once to see the app's module graph, then again cut as that graph says (see chunk-plan.ts).
  const first = await bundle([]);
  if (!first.success) throw failed(first);
  let r = first;
  const script = /<script[^>]+type=["']module["'][^>]*src=["']\.?\/?([^"']+)["']/i.exec(readFileSync(join(app, "index.html"), "utf8"))?.[1];
  if (script && first.metafile) {
    const planning = performance.now();
    const plan = planChunks(require(addonPath()), first.metafile as any, join(app, script));
    const planned = performance.now() - planning;
    const second = await bundle([planPlugin(plan, join(app, script), first.metafile as any)]);
    if (second.success) {
      r = second;
      console.log(`Bundled ${app}: ${plan.said}; planned in ${Math.round(planned)} ms`);
    } else console.error(`Bundled ${app} as Bun splits it: the planned chunks did not build.\n${failed(second).message}`);
  }

  let html = "";
  const files = new Map<string, File>();
  // What each output is made of, by its address: the modules the metafile lists for it.
  const inputs = new Map<string, string[]>();
  const outputs = Object.entries<any>((r.metafile as any)?.outputs ?? {}).map(([k, v]) => [k.replace(/\\/g, "/").replace(/^\.\//, ""), Object.keys(v.inputs ?? {})] as const);
  for (const out of r.outputs) {
    const name = out.path.replace(/\\/g, "/").replace(/^\.\//, "");
    if (name.endsWith(".html")) {
      html = await out.text();
      continue;
    }
    files.set(`${base}${name}`, { body: new Uint8Array(await out.arrayBuffer()), type: out.type || "application/octet-stream" });
    inputs.set(`${base}${name}`, outputs.find(([k]) => k === name || k.endsWith(`/${name}`))?.[1] ?? []);
  }
  return { html, files, inputs };
}

function served(html: string, files: Map<string, File>): Release {
  return {
    html,
    serve(path, accept) {
      const file = files.get(path);
      if (!file) return null;
      if (file.locked) return new Response(file.locked, { status: 403, headers: { "content-type": "text/plain; charset=utf-8" } });
      const [body, encoding] = file.br && /\bbr\b/.test(accept) ? [file.br, "br"] : file.gz && /\bgzip\b/.test(accept) ? [file.gz, "gzip"] : [file.body, null];
      // Named by its content (under _app/): kept for good; the stylesheet's name is always the same: asked again.
      const kept = path.includes("/_app/");
      const headers: Record<string, string> = { "content-type": file.type, "cache-control": kept ? "public, max-age=31536000, immutable" : "public, max-age=0, must-revalidate", vary: "Accept-Encoding" };
      if (encoding) headers["content-encoding"] = encoding;
      return new Response(body, { headers });
    },
  };
}

/**
 * What a server runs, in one file: the folders given (each with its dist/), and migrations/ beside them, packed into
 * dist/<name>-<when>-<commit>.tar.gz at the root of their repository (else of the folder holding them); their data and
 * tests left out. A folder whose code runs on the server (routes/: pages drawn there) takes its packages, installed
 * flat for `target` (as `linux-x64`; this machine's by default); one served from its dist/ needs none. The exit code.
 */
export async function pack(folders: string[], target?: string): Promise<number> {
  const { basename, relative } = await import("node:path");
  const { mkdtempSync } = await import("node:fs");
  const { tmpdir } = await import("node:os");
  const git = (cwd: string, cmd: string[]) => Bun.spawnSync(["git", ...cmd], { cwd, stdout: "pipe", stderr: "ignore" });
  const top = git(folders[0]!, ["rev-parse", "--show-toplevel"]);
  const repo = top.success ? top.stdout.toString().trim() : null;
  const inside = (f: string) => repo && !relative(repo, f).startsWith("..");
  const at = repo && folders.every(inside) ? repo : commonParent(folders);
  const rel = (f: string) => relative(at, f).replace(/\\/g, "/") || ".";
  // The migrations beside the apps, and their demo data (made only where SLUURP_DEMO says so).
  const beside = ["migrations", "demo"].filter((d) => existsSync(join(at, d)) && !folders.map(rel).includes("."));
  const parts = [...new Set([...folders.map(rel), ...beside])];
  const head = git(at, ["rev-parse", "--short", "HEAD"]);
  const dirty = git(at, ["status", "--porcelain", "--", ...parts]).stdout.toString().trim() !== "";
  const commit = head.success ? head.stdout.toString().trim() + (dirty ? "-dirty" : "") : "";
  const when = new Date().toISOString().replace(/[-:]/g, "").replace(/\..*$/, "").replace("T", "-");
  const name = [basename(at), when, commit].filter(Boolean).join("-");
  const [os, cpu] = (target ?? `${process.platform === "win32" ? "windows" : process.platform}-${process.arch}`).split("-");

  // A copy to pack, the folders as they are here without what stays here.
  // Beside the app, under dist/ (a folder kept from a virus scanner's reading is then this one too).
  mkdirSync(join(at, "dist", ".pack"), { recursive: true });
  const stage = mkdtempSync(join(at, "dist", ".pack", "stage-"));
  const excluded = [".git", ".pack", "node_modules", ".sluurp", "sluurp_data", "tests", "e2e", "*.tar.gz", "dist/build.json"].flatMap((e) => ["--exclude", e]);
  // Every path relative, from the folder: a tar reads `C:\…` as a host to reach.
  const copy = Bun.spawnSync(["tar", "-cf", "-", ...excluded, ...parts], { cwd: at, stdout: "pipe", stderr: "inherit" });
  if (!copy.success) return 1;
  if (!Bun.spawnSync(["tar", "-xf", "-"], { cwd: stage, stdin: copy.stdout, stderr: "inherit" }).success) return 1;
  // Packages installed before, kept by what names them (package.json, bun.lock, the target): packed from there, not
  // installed again, nor copied (fresh files are slow to read on Windows, its scanner reading each first).
  const cache = join(at, "dist", ".pack", "packages");
  const cached: [string, string][] = [];
  for (const part of parts) {
    const dir = join(stage, part);
    if (!existsSync(join(dir, "routes")) || !existsSync(join(dir, "package.json"))) continue;
    const lock = existsSync(join(dir, "bun.lock")) ? readFileSync(join(dir, "bun.lock"), "utf8") : "";
    const key = Bun.hash(`${os}-${cpu}\n${readFileSync(join(dir, "package.json"), "utf8")}\n${lock}`).toString(36);
    const kept = join(cache, key);
    cached.push([kept, part]);
    if (existsSync(join(kept, part, "node_modules"))) {
      console.log(`  ${part}: its packages, for ${os}-${cpu} (unchanged, installed before)`);
      continue;
    }
    // Packages named by where they are here (a file: or a .tgz beside it) are named whole, for the copy.
    const pkg = JSON.parse(readFileSync(join(dir, "package.json"), "utf8"));
    let moved = false;
    for (const [n, v] of Object.entries<string>(pkg.dependencies ?? {})) {
      // Not one at an address (`https://…/x.tgz`): that is fetched as it is.
      if (/^(file:|\.|\/)/.test(v) || (/\.tgz$/.test(v) && !/^[a-z][a-z+.-]*:\/\//i.test(v))) (pkg.dependencies[n] = resolve(join(at, part), v.replace(/^file:/, ""))), (moved = true);
    }
    if (moved) {
      writeFileSync(join(dir, "package.json"), JSON.stringify(pkg, null, 2) + "\n");
      rmSync(join(dir, "bun.lock"), { force: true });
    }
    const install = Bun.spawnSync([process.execPath, "install", "--production", "--linker=hoisted", `--os=${os === "windows" ? "win32" : os}`, `--cpu=${cpu}`, "--no-save", "--no-progress"], { cwd: dir, env: { ...process.env, BUN_BE_BUN: "1" }, stdout: "ignore", stderr: "inherit" });
    if (!install.success) return 1;
    mkdirSync(join(kept, part), { recursive: true });
    renameSync(join(dir, "node_modules"), join(kept, part, "node_modules"));
    console.log(`  ${part}: its packages, for ${os}-${cpu}`);
  }
  // The three newest sets kept, the others removed.
  if (existsSync(cache))
    readdirSync(cache)
      .map((d) => [d, statSync(join(cache, d)).mtimeMs] as const)
      .sort((a, b) => b[1] - a[1])
      .slice(3)
      .filter(([d]) => !cached.some(([k]) => k === join(cache, d)))
      .forEach(([d]) => rmSync(join(cache, d), { recursive: true, force: true }));
  for (const [kept] of cached) utimesSync(kept, new Date(), new Date());
  mkdirSync(join(stage, "dist"), { recursive: true });
  writeFileSync(join(stage, "dist", "build.json"), JSON.stringify({ name, when: new Date().toISOString(), commit, target: `${os}-${cpu}`, parts }, null, 1));
  mkdirSync(join(at, "dist"), { recursive: true });
  const file = join(at, "dist", `${name}.tar.gz`);
  const packages = cached.flatMap(([kept, part]) => ["-C", kept, `${part}/node_modules`]);
  const tar = Bun.spawnSync(["tar", "-czf", "-", ...parts, "dist/build.json", ...packages], { cwd: stage, stdout: Bun.file(file), stderr: "inherit" });
  rmSync(stage, { recursive: true, force: true });
  if (!tar.success) return 1;
  console.log(`Packed ${file}: ${Math.round(Bun.file(file).size / 1024)} kB`);
  // The three newest builds kept, older ones removed.
  readdirSync(join(at, "dist"))
    .filter((f) => f.startsWith(`${basename(at)}-`) && f.endsWith(".tar.gz"))
    .map((f) => [f, statSync(join(at, "dist", f)).mtimeMs] as const)
    .sort((a, b) => b[1] - a[1])
    .slice(3)
    .forEach(([f]) => rmSync(join(at, "dist", f), { force: true }));
  return 0;
}

/** The deepest folder holding every one of these. */
function commonParent(folders: string[]): string {
  const split = folders.map((f) => f.split(/[\\/]/));
  const out: string[] = [];
  for (let i = 0; split.every((p) => i < p.length - 1 && p[i] === split[0]![i]); i++) out.push(split[0]![i]!);
  return out.join("/") || "/";
}
