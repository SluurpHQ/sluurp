import { test, expect } from "@playwright/test";
import { boot } from "../support/server.js";
import { readFileSync, existsSync } from "node:fs";
import { join } from "node:path";
import { homedir } from "node:os";

const WC = join(homedir(), "dev/sluurp-plugins/wordcount");

test("a plugin in Go compiled to WebAssembly, called from server code and imported as a file type", async ({ page, request }) => {
  test.skip(!existsSync(WC), "the wordcount example is not here");
  const app = await boot({
    files: {
      "plugins/wordcount/wordcount.ts": readFileSync(join(WC, "wordcount.ts")),
      "plugins/wordcount/engine.wasm": readFileSync(join(WC, "engine.wasm")),
      "plugins/wordcount/plugin.json": JSON.stringify({ name: "wordcount", version: "1.0.0", main: "wordcount.ts" }),
      "notes.words": "The cat sat. The cat ran!",
      "index.html": `<!doctype html><p id="out">…</p><script type="module">import wc from "./notes.words"; document.getElementById("out").textContent = JSON.stringify(wc);</script>`,
      "functions/count.ts": `import { count } from "plugin:wordcount";
export const rule = "";
export default async (ctx) => count(ctx.query.text);`,
    },
  });
  try {
    const res = await request.get(app.url + "/api/fn/count?text=" + encodeURIComponent("to be or not to be"));
    expect(await res.json()).toEqual({ words: 6, counts: { to: 2, be: 2, or: 1, not: 1 }, by: "go" });
    await page.goto(app.url + "/");
    await expect(page.locator("#out")).toHaveText(JSON.stringify({ by: "go", counts: { cat: 2, ran: 1, sat: 1, the: 2 }, words: 6 }));
  } finally {
    await app.stop();
  }
});

const JE = join(homedir(), "dev/sluurp-plugins/jseval");

test("a plugin in Rust compiled to WebAssembly: QuickJS of its own, for code the app does not trust", async ({ request }) => {
  test.skip(!existsSync(join(JE, "jseval.wasm")), "the jseval example is not built here");
  const app = await boot({
    files: {
      "plugins/jseval/jseval.ts": readFileSync(join(JE, "jseval.ts")),
      "plugins/jseval/jseval.wasm": readFileSync(join(JE, "jseval.wasm")),
      "plugins/jseval/plugin.json": JSON.stringify({ name: "jseval", version: "1.0.0", main: "jseval.ts" }),
      "index.html": "<p>jseval</p>",
      "functions/rule.ts": `import { run } from "plugin:jseval";
export const rule = "";
export default async () => ({
  total: await run("return input.lines.reduce((s, l) => s + l.qty * l.price, 0)", { lines: [{ qty: 2, price: 3 }, { qty: 1, price: 4 }] }),
  reach: await run("return [typeof Sluurp, typeof fetch, typeof setTimeout]"),
  broken: await run("return nope()").catch((e) => e.message),
});`,
    },
  });
  try {
    const res = await request.get(app.url + "/api/fn/rule");
    const body = await res.json();
    expect(res.status(), JSON.stringify(body)).toBe(200);
    expect(body.total).toBe(10);
    expect(body.reach).toEqual(["undefined", "undefined", "undefined"]);
    expect(body.broken).toContain("nope");
  } finally {
    await app.stop();
  }
});

// The kv example from SluurpHQ/plugins, built for this machine: a Go program the server talks to over CBOR.
const BIN = join(homedir(), "dev/sluurp-plugins/kv/bin/windows-x86_64/kv.exe");

test("a plugin that is a program: calls, transactions, Arrow tables", async ({ request }) => {
  test.skip(!existsSync(BIN), "the kv example is not built here");
  process.env.SLUURP_NATIVE_PLUGINS = "kv";
  const app = await boot({
    files: {
      "plugins/kv/plugin.json": JSON.stringify({ name: "kv", version: "1.0.0", run: "bin/{platform}/kv" }),
      "plugins/kv/bin/windows-x86_64/kv.exe": readFileSync(BIN),
      "index.html": "<p>kv</p>",
      "functions/kv.ts": `import kv, { get } from "plugin:kv@^1";
export const rule = "";
export default async function () {
  await kv.set("a", "1");
  await kv.transaction(async (tx) => { await tx.set("b", "2"); });
  try {
    await kv.transaction(async (tx) => { await tx.set("c", "3"); throw new Error("changed my mind"); });
  } catch {}
  const open = await kv.begin();
  await open.set("d", "4");
  const rows = await kv.table();
  return {
    a: await get("a"), b: await get("b"), c: await get("c"), d: await kv.get("d"),
    inside: await open.get("d"),
    rows: rows.map((r) => ({ ...r, big: typeof r.big + ":" + String(r.big) })),
  };
}`,
      "functions/after.ts": `import kv from "plugin:kv";
export const rule = "";
export default async () => ({ d: await kv.get("d") });`,
      "functions/stranger.ts": `import x from "plugin:nothere";
export const rule = "";
export default async () => x.hello();`,
    },
  });
  try {
    const res = await request.get(app.url + "/api/fn/kv");
    const body = await res.json();
    expect(res.status(), JSON.stringify(body)).toBe(200);
    expect(body).toMatchObject({ a: "1", b: "2", c: null, d: null, inside: "4" });
    expect(body.rows).toEqual([
      { key: "a", value: "1", big: "bigint:9007199254740993", price: "19.99" },
      { key: "b", value: "2", big: "bigint:9007199254740994", price: "20.00" },
    ]);
    // What the first call left open was rolled back when it ended.
    await expect.poll(async () => (await (await request.get(app.url + "/api/fn/after")).json()).d).toBe(null);
    const missing = await request.get(app.url + "/api/fn/stranger");
    expect(await missing.text()).toContain("plugin nothere is not installed");
  } finally {
    await app.stop();
  }
});
