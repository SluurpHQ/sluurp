import { test, expect } from "@playwright/test";
import { binary, SUPERUSER, swarmPort } from "../support/server.js";
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync, openSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// The task queue in a swarm: one queue on every node, its work spread across them (a handler that may run
// anywhere), every task done once, and none lost when the leader dies in the middle.
test("a swarm shares a task queue's work, and keeps it through a failover", async ({ request }) => {
  test.setTimeout(240000);
  const root = mkdtempSync(join(tmpdir(), "sluurp-swarm-tasks-"));
  const app = join(root, "app");
  mkdirSync(join(app, "queues"), { recursive: true });
  mkdirSync(join(app, "functions"), { recursive: true });
  writeFileSync(join(app, "queues", "compute.js"), `export const anywhere = true;
export const concurrency = 3;
export default async function (ctx) {
  await new Promise((r) => setTimeout(r, ctx.body.payload.ms));
  return { square: ctx.body.payload.n ** 2 };
}
`);
  writeFileSync(join(app, "functions", "fill.js"), `export default async function (ctx) {
  const { from, count, ms } = ctx.body;
  for (let n = from; n < from + count; n++) ctx.queue("compute").add({ n, ms }, { key: "n" + n });
  return { added: count };
}
`);
  const port = await swarmPort();
  const web = port + 2000;
  const dir = (n) => join(root, `n${n}`);
  const cli = (n, ...args) => execFileSync(binary(), ["--dir", dir(n), ...args], { encoding: "utf8" });
  const env = { ...process.env, SLUURP_SWARM_TICK: "1" };
  const servers = {};
  const logs = (n) => openSync(join(process.env.SWARM_LOGS ?? root, `n${n}.log`), "a");
  const serve = (n, ...more) => (servers[n] = spawn(binary(), ["--dir", dir(n), "serve", "--addr", `127.0.0.1:${web + n}`, "--public", app, ...more], { stdio: ["ignore", logs(n), logs(n)], env }));
  const poll = (fn, value, timeout = 60000) => expect.poll(async () => { try { return await fn(); } catch { return undefined; } }, { timeout, intervals: [300] }).toEqual(value);
  const api = (n) => `http://127.0.0.1:${web + n}/api`;
  const auth = {};
  const signIn = async (n) => {
    const res = await request.post(`${api(n)}/collections/_superusers/auth-with-password`, { data: { identity: SUPERUSER.email, password: SUPERUSER.password } });
    return (auth[n] = { Authorization: `Bearer ${(await res.json()).token}` });
  };
  const tasks = async (n) => {
    const res = await request.get(`${api(n)}/collections/_tasks/records?perPage=500`, { headers: auth[n] });
    return (await res.json()).items;
  };
  const leader = () => {
    for (const n of Object.keys(servers).map(Number)) {
      try { const s = cli(n, "cluster", "status"); const row = s.split("\n").find((l) => /^\s+n\d\s/.test(l) && /\sleader\s/.test(l)); if (row) return Number(row.trim().split(/\s+/)[0].slice(1)); } catch {}
    }
    return undefined;
  };
  try {
    const token = cli(1, "cluster", "init", "--cluster-addr", `127.0.0.1:${port + 1}`, "--name", "n1").match(/SLUURP1-[\w-]+/)[0];
    for (const n of [1, 2, 3]) cli(n, "superuser", SUPERUSER.email, SUPERUSER.password);
    serve(1);
    await poll(() => cli(1, "cluster", "status").includes("leader"), true);
    for (const n of [2, 3]) serve(n, "--join", token, "--cluster-addr", `127.0.0.1:${port + n}`, "--node-id", `n${n}`);
    await poll(() => (cli(1, "cluster", "status").match(/voter/g) ?? []).length, 2);
    // (Joined is not listening: each node's web server waited for too.)
    for (const n of [1, 2, 3]) await poll(async () => (await request.get(`http://127.0.0.1:${web + n}/api/health`)).ok(), true);
    for (const n of [1, 2, 3]) await signIn(n);

    // Forty tasks, added through a node that does not lead; done on more than one node, each once.
    const fill = await request.post(`${api(2)}/fn/fill`, { headers: auth[2], data: { from: 0, count: 40, ms: 300 } });
    expect(fill.ok(), await fill.text()).toBe(true);
    await poll(async () => (await tasks(3)).filter((t) => t.status === "succeeded").length, 40);
    const done = await tasks(1);
    expect(done.every((t) => t.attempt === 1 && t.result.square === t.payload.n ** 2)).toBe(true);
    const runners = new Set(done.map((t) => t.lease_owner.split("-")[0]));
    expect(runners.size, `ran on ${[...runners]}`).toBeGreaterThan(1);

    // Thirty slower ones; the leader killed while they run. All done anyway, by the nodes left.
    await request.post(`${api(2)}/fn/fill`, { headers: auth[2], data: { from: 100, count: 30, ms: 1500 } });
    await poll(async () => (await tasks(2)).some((t) => t.status === "running"), true);
    const old = leader();
    servers[old].kill("SIGKILL");
    delete servers[old];
    const alive = Object.keys(servers).map(Number);
    await poll(() => leader() !== undefined && leader() !== old, true);
    for (const n of alive) await signIn(n);
    await poll(async () => (await tasks(alive[0])).filter((t) => t.status === "succeeded").length, 70, 120000);
  } finally {
    for (const s of Object.values(servers)) s.kill("SIGKILL");
    await new Promise((r) => setTimeout(r, 500));
    try { rmSync(root, { recursive: true, force: true }); } catch {}
  }
});
