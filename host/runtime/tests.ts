// An app's tests, run in the browser (`sluurp test`, the admin's Tests screen): the page they run in, Sluurp's test
// library and runner, and each test file of the app bundled with its imports, `sluurp/test` the one shared module.
import { resolve, sep } from "node:path";
import { texts } from "./embedded.ts";

const { testLibrary: library, testRunner: runner } = texts;

const LIBRARY = "/_sluurp/test.js";
const js = (text: string) => new Response(text, { headers: { "content-type": "text/javascript; charset=utf-8", "cache-control": "no-cache" } });
const strip = (source: string) => new Bun.Transpiler({ loader: "ts" }).transformSync(source);
const shared = (source: string) => source.replace(/(["'])sluurp\/test\1/g, `"${LIBRARY}"`);

const PAGE = `<!doctype html><html><head><meta charset="utf-8"><title>Tests</title></head><body style="margin:0;height:100vh"><script type="module">import { serveRunner } from "/_sluurp/test-runner.js"; serveRunner();</script></body></html>`;

/** What the host answers of an app's tests, or null. `roots` are the apps served, by where. */
export function tests(roots: { prefix: string; dir: string }[]) {
  return async (req: Request): Promise<Response | null> => {
    const path = new URL(req.url).pathname;
    if (path === "/_/test-runner") return new Response(PAGE, { headers: { "content-type": "text/html; charset=utf-8" } });
    if (path === LIBRARY) return js(strip(library));
    if (path === "/_sluurp/test-runner.js") return js(shared(strip(runner)));
    if (!/\.test\.(tsx?|jsx?)$/.test(path)) return null;
    const root = [...roots].sort((a, b) => b.prefix.length - a.prefix.length).find((r) => r.prefix === "" || path.startsWith(r.prefix + "/"));
    if (!root) return null;
    const dir = resolve(root.dir);
    const file = resolve(dir, "." + path.slice(root.prefix.length));
    if (!file.startsWith(dir + sep) || !(await Bun.file(file).exists())) return null;
    const out = await Bun.build({
      entrypoints: [file],
      target: "browser",
      format: "esm",
      plugins: [{ name: "sluurp-test", setup: (b) => void b.onResolve({ filter: /^sluurp\/test$/ }, () => ({ path: LIBRARY, external: true })) }],
    });
    if (!out.success) return js(`throw new Error(${JSON.stringify(out.logs.map(String).join("\n"))});`);
    return js(await out.outputs[0]!.text());
  };
}
