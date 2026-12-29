/**
 * The React admin of a release build: its files embedded in the executable (see scripts/build-admin.ts), served at
 * /_/. The app's extensions (its admin/ folder's and its plugins') are bundled when the server starts, against the
 * modules the admin shares on `globalThis.__sluurpAdmin`, and its stylesheet is built then with their classes too.
 */
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { extensionFolders, keepExtensions, keepStories, storedClasses } from "./spa.ts";
import { vfsPlugin } from "./vfs.ts";

type Core = { tailwind(input: string, base: string): string; finish(path: string, html: string, host?: string): Promise<string> };

const TYPES: Record<string, string> = { js: "text/javascript", css: "text/css", html: "text/html; charset=utf-8", svg: "image/svg+xml", json: "application/json", woff2: "font/woff2", png: "image/png" };
const typeOf = (name: string) => TYPES[name.split(".").pop() ?? ""] ?? "application/octet-stream";

/** A shared module, as the extensions' bundle has it: what the admin put on the page, by its export names. */
function shim(spec: string, names: string[]) {
  const named = names.filter((n) => n !== "default" && /^[A-Za-z_$][\w$]*$/.test(n));
  return `const m = globalThis.__sluurpAdmin[${JSON.stringify(spec)}];\nif (!m) throw new Error(${JSON.stringify(`The admin shares no ${spec}`)});\nexport default m.default;\n${named.length ? `export const { ${named.join(", ")} } = m;\n` : ""}`;
}

/** What the extensions' bundle is: its code, and the admin's modules it reads from the page (loaded first there). */
type Bundled = { code: string; needs: string[] };

/** The app's extensions as one module for the page, their imports of the admin's modules taken from it. */
async function bundleExtensions(app: string, names: Record<string, string[]>, dev: boolean): Promise<Bundled> {
  const needs = new Set<string>();
  // Both made in memory (see spa.ts): read by name.
  const entry = keepExtensions(app, false);
  keepStories(app, false);
  const virtual: Map<string, string> = (globalThis as any).__sluurpVirtual;
  const result = await Bun.build({
    entrypoints: [entry],
    target: "browser",
    format: "esm",
    minify: true,
    // While developing, its map inline: a play that fails is placed on its story file's line (the Storyboard's Tests).
    sourcemap: dev ? "inline" : "none",
    // An extension that does not build is said below, and the admin starts without the extensions: not thrown.
    throw: false,
    define: { "process.env.NODE_ENV": '"production"' },
    plugins: [
      vfsPlugin(),
      {
        name: "sluurp-admin-shared",
        setup(build) {
          build.onResolve({ filter: /^sluurp:(extensions|stories)$/ }, (args) => ({ path: args.path, namespace: "sluurp-virtual" }));
          build.onLoad({ filter: /.*/, namespace: "sluurp-virtual" }, (args) => ({ contents: virtual.get(args.path) ?? "export default [];", loader: "js", resolveDir: app }));
          // Whatever runtime a plugin's tsconfig names for its JSX: an extension is React.
          build.onResolve({ filter: /^[^./][^/]*(\/[^/]+)?\/jsx-(dev-)?runtime$/ }, (args) => ({ path: args.path.endsWith("jsx-dev-runtime") ? "react/jsx-dev-runtime" : "react/jsx-runtime", namespace: "sluurp-admin" }));
          // The kit's own files, as a plugin's React code names them: the admin's copy of the kit.
          build.onResolve({ filter: /^@sluurp\/kit\/.+$/ }, (args) => {
            const spec = `@/${args.path.slice("@sluurp/kit/".length).replace(/\.(tsx?|jsx?)$/, "")}`;
            return { path: spec, namespace: names[spec] ? "sluurp-admin" : "sluurp-missing" };
          });
          // (The signals by either name: published plugins still import them as @sluurp/signals.)
          build.onResolve({ filter: /^(@\/.*|react(-dom)?(\/.*)?|@sluurp\/((twist\/)?signals|react|client(\/[\w-]+)?)|lucide-react|cn)$/ }, (args) => {
            const spec = args.path === "@sluurp/signals" ? "@sluurp/twist/signals" : args.path;
            return names[spec] ? { path: spec, namespace: "sluurp-admin" } : spec.startsWith("@/") ? { path: spec, namespace: "sluurp-missing" } : undefined;
          });
          build.onLoad({ filter: /.*/, namespace: "sluurp-admin" }, (args) => (needs.add(args.path), { contents: shim(args.path, names[args.path] ?? []), loader: "js" }));
          build.onLoad({ filter: /.*/, namespace: "sluurp-missing" }, (args) => ({ contents: `throw new Error(${JSON.stringify(`The admin has no ${args.path}`)});`, loader: "js" }));
        },
      },
    ],
  });
  if (!result.success) {
    console.error("[sluurp] the admin's extensions could not be bundled:");
    for (const l of result.logs) console.error(l);
    return { code: "export default [];", needs: [] };
  }
  return { code: await result.outputs[0]!.text(), needs: [...needs].sort() };
}

/** The admin, from what the executable holds; null when it holds none (a build without it). */
export async function releasedAdmin(core: Core, app: string | null, files: Record<string, string>, dev = false, base = "/_/") {
  if (!files["index.release.html"]) return null;
  const names: Record<string, string[]> = JSON.parse(await Bun.file(files["shared.json"]!).text()).names;
  // Its files on disk once, where Updraft can read them: the stylesheet's theme, and the bundle it reads classes from.
  const dir = join(tmpdir(), `sluurp-admin-${Bun.hash(Object.keys(files).join()).toString(36)}`);
  mkdirSync(dir, { recursive: true });
  for (const [name, path] of Object.entries(files)) if (/\.(css|js)$/.test(name) && !existsSync(join(dir, name))) await Bun.write(join(dir, name), Bun.file(path));
  const none: Bundled = { code: "export default [];", needs: [] };
  const extensions = app ? await bundleExtensions(app, names, dev) : none;
  // extensions.json names a build (`key`, its code's hash) and what it needs; the page then asks for that build's code.
  // While developing, a build as the files are now each time the page asks (it asks again when one is saved).
  const keyOf = (b: Bundled) => Bun.hash(b.code).toString(36);
  const builds = new Map<string, Bundled>([[keyOf(extensions), extensions]]);
  const latest = async () => {
    if (!dev || !app) return extensions;
    const made = await bundleExtensions(app, names, dev);
    builds.clear();
    builds.set(keyOf(made), made);
    return made;
  };
  let css: string;
  try {
    const classes = app ? storedClasses(app) : "";
    const sources = [dir, ...(app ? extensionFolders(app) : [])].map((d) => `@source "${d.replace(/\\/g, "/")}";`).join("\n") + (classes ? `\n@source inline(${JSON.stringify(classes)});` : "");
    writeFileSync(join(dir, "entry.css"), `@import "./theme.css";\n${sources}\n`);
    css = core.tailwind(join(dir, "entry.css"), dir);
  } catch (e) {
    console.warn("[sluurp] the admin's stylesheet, as built:", e);
    css = await Bun.file(files["_app.css"]!).text();
  }
  const page = (await Bun.file(files["index.release.html"]!).text()).replace(/<head>/i, (h) => `${h}<link rel="stylesheet" href="${base}_app.css">`);
  return {
    async handle(req: Request): Promise<Response | null> {
      const url = new URL(req.url);
      if (req.method !== "GET" || !url.pathname.startsWith(base)) return null;
      const name = url.pathname.slice(base.length);
      if (name === "" || name === "index.html") return new Response(await core.finish(url.pathname, page), { headers: { "content-type": TYPES.html!, "cache-control": "no-cache" } });
      if (name === "_app.css") return new Response(css, { headers: { "content-type": TYPES.css!, "cache-control": "no-cache" } });
      if (name === "extensions.json") {
        const made = await latest();
        return Response.json({ needs: made.needs, key: keyOf(made) }, { headers: { "cache-control": "no-cache" } });
      }
      if (name === "extensions.js") {
        const made = builds.get(url.searchParams.get("k") ?? "") ?? (await latest());
        return new Response(made.code, { headers: { "content-type": TYPES.js!, "cache-control": "no-cache" } });
      }
      const path = files[name];
      // Its bundle's files are named by their content: kept for good. What the stylesheet and the extensions are made
      // from here (theme.css, shared.json, the page) is not served: /_/theme.css is the apps' theme, the core's.
      const input = name === "index.release.html" || name === "theme.css" || name === "shared.json";
      return path && !input ? new Response(Bun.file(path), { headers: { "content-type": typeOf(name), "cache-control": "public, max-age=31536000, immutable" } }) : null;
    },
  };
}
