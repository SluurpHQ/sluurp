// A rough measure of what a Sluurp server does per second, end to end over
// HTTP on this machine: a release build, a fresh data directory, one
// collection with an index, and a public rule so no sign-in sits in the way.
//
//     cargo build --release
//     node scripts/bench.mjs
//
// It says what it measured, and on what: numbers from somebody else's
// machine are a guess about yours.
import { execFileSync, spawn } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir, cpus, totalmem } from "node:os";
import { join, resolve, dirname } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const exe = join(JSON.parse(execFileSync("cargo", ["metadata", "--format-version", "1", "--no-deps"], { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 })).target_directory, "release", process.platform === "win32" ? "sluurp.exe" : "sluurp");
const dir = mkdtempSync(join(tmpdir(), "sluurp-bench-"));
const port = 18000 + Math.floor(Math.random() * 1000);
const base = `http://127.0.0.1:${port}`;
const EMAIL = "bench@example.com";
const PASSWORD = "a-long-bench-password";

const run = (args) => new Promise((ok, fail) => {
  const p = spawn(exe, ["--dir", dir, ...args], { stdio: "ignore" });
  p.on("exit", (code) => (code === 0 ? ok() : fail(new Error(`${args[0]} exited ${code}`))));
});
await run(["superuser", EMAIL, PASSWORD]);
const server = spawn(exe, ["--dir", dir, "serve", "--addr", `127.0.0.1:${port}`], { stdio: "ignore" });
const stop = () => { server.kill(); try { rmSync(dir, { recursive: true, force: true }); } catch {} };
process.on("exit", stop);

for (let i = 0; ; i++) {
  try { if ((await fetch(`${base}/api/health`)).ok) break; } catch {}
  if (i > 100) throw new Error("the server did not start");
  await new Promise((r) => setTimeout(r, 100));
}

const json = { "content-type": "application/json" };
const admin = await (await fetch(`${base}/api/collections/_superusers/auth-with-password`, {
  method: "POST", headers: json, body: JSON.stringify({ identity: EMAIL, password: PASSWORD }),
})).json();
const as = { ...json, Authorization: `Bearer ${admin.token}` };
const made = await fetch(`${base}/api/collections`, {
  method: "POST", headers: as,
  body: JSON.stringify({
    name: "items",
    schema: [{ name: "title", type: "text" }, { name: "group", type: "number" }, { name: "done", type: "bool" }],
    indexes: [{ name: "idx_items_group", fields: ["group"] }],
    rules: { list: "", view: "", create: "", update: "", delete: "" },
  }),
});
if (!made.ok) throw new Error(`collection: ${made.status} ${await made.text()}`);

const url = `${base}/api/collections/items/records`;
/** `n` calls of `one`, `width` at a time; per second, and the median and 99th percentile in ms. */
async function measure(n, width, one) {
  const took = [];
  let next = 0;
  const started = performance.now();
  await Promise.all(Array.from({ length: width }, async () => {
    while (next < n) {
      const i = next++;
      const t = performance.now();
      const res = await one(i);
      if (!res.ok) throw new Error(`${res.status} ${await res.text()}`);
      await res.arrayBuffer();
      took.push(performance.now() - t);
    }
  }));
  const seconds = (performance.now() - started) / 1000;
  took.sort((a, b) => a - b);
  const at = (q) => took[Math.min(took.length - 1, Math.floor(q * took.length))].toFixed(2);
  return { perSecond: Math.round(n / seconds), p50: at(0.5), p99: at(0.99) };
}

const ids = [];
const results = {};
results["create, one at a time"] = await measure(2000, 1, (i) =>
  fetch(url, { method: "POST", headers: json, body: JSON.stringify({ title: `item ${i}`, group: i % 100, done: false }) }).then(async (r) => {
    const body = await r.clone().json();
    ids.push(body.id);
    return r;
  }));
results["create, 32 at once"] = await measure(8000, 32, (i) =>
  fetch(url, { method: "POST", headers: json, body: JSON.stringify({ title: `more ${i}`, group: i % 100, done: i % 2 === 0 }) }));
results["read by id, 32 at once"] = await measure(20000, 32, (i) => fetch(`${url}/${ids[i % ids.length]}`));
results["list, filtered on an index, 32 at once"] = await measure(10000, 32, (i) =>
  fetch(`${url}?filter=${encodeURIComponent(`group = ${i % 100}`)}&perPage=20`));
results["aggregate (count by group), 32 at once"] = await measure(2000, 32, () =>
  fetch(`${base}/api/collections/items/aggregate?op=count&group=group`));

console.log(`Sluurp, release build · ${cpus()[0].model.trim()} × ${cpus().length} · ${Math.round(totalmem() / 2 ** 30)} GB · ${process.platform}`);
console.log(`10,000 rows in one collection, over HTTP on 127.0.0.1\n`);
for (const [what, r] of Object.entries(results)) {
  console.log(`${what.padEnd(42)} ${String(r.perSecond).padStart(7)}/s   p50 ${r.p50} ms   p99 ${r.p99} ms`);
}
stop();
process.exit(0);
