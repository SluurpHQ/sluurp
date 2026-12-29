import { test, expect } from "@playwright/test";
import { binary, SUPERUSER, swarmPort } from "../support/server.js";
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// Sluurp's own data travels as a collection's records do: what one node writes of it (here a person's encryption
// keys, a device asking to be let in) every node has, whichever node it was written through; and a row of a
// table keyed other than by `id` changes and goes on every node.
test("a swarm's nodes all have Sluurp's own data, not only the collections'", async ({ request }) => {
  test.setTimeout(180000);
  const root = mkdtempSync(join(tmpdir(), "sluurp-swarm-own-"));
  const port = await swarmPort();
  const web = port + 2000;
  const dir = (n) => join(root, `n${n}`);
  const api = (n) => `http://127.0.0.1:${web + n}/api`;
  const cli = (n, ...args) => execFileSync(binary(), ["--dir", dir(n), ...args], { encoding: "utf8" });
  const env = { ...process.env, SLUURP_SWARM_TICK: "1" };
  const servers = {};
  const serve = (n, ...more) => (servers[n] = spawn(binary(), ["--dir", dir(n), "serve", "--addr", `127.0.0.1:${web + n}`, ...more], { stdio: "ignore", env }));
  const poll = (fn, value, timeout = 30000) => expect.poll(async () => { try { return await fn(); } catch { return undefined; } }, { timeout, intervals: [300] }).toEqual(value);
  const auth = {};
  const signIn = async (n) => {
    const res = await request.post(`${api(n)}/collections/_superusers/auth-with-password`, { data: { identity: SUPERUSER.email, password: SUPERUSER.password } });
    return (auth[n] = { Authorization: `Bearer ${(await res.json()).token}` });
  };
  const get = async (n, path) => (await request.get(`${api(n)}${path}`, { headers: auth[n] })).json();
  try {
    const token = cli(1, "cluster", "init", "--cluster-addr", `127.0.0.1:${port + 1}`, "--name", "n1").match(/SLUURP1-[\w-]+/)[0];
    cli(1, "superuser", SUPERUSER.email, SUPERUSER.password);
    serve(1);
    await poll(() => cli(1, "cluster", "status").includes("leader"), true);
    for (const n of [2, 3]) serve(n, "--join", token, "--cluster-addr", `127.0.0.1:${port + n}`, "--node-id", `n${n}`);
    await poll(() => (cli(1, "cluster", "status").match(/voter/g) ?? []).length, 2);
    for (const n of [1, 2, 3]) await poll(async () => !!(await signIn(n)).Authorization, true);

    // Keys set through a follower: on every node (a table keyed by its person, not by `id`).
    const set = await request.put(`${api(2)}/e2e/me`, { headers: auth[2], data: { public: JSON.stringify({ k: "one" }), backup: "backup-one" } });
    expect(set.status(), await set.text()).toBe(200);
    for (const n of [1, 2, 3]) await poll(async () => (await get(n, "/e2e/me")).public, JSON.stringify({ k: "one" }));
    // Replaced: the row changes in place, everywhere.
    const again = await request.put(`${api(3)}/e2e/me`, { headers: auth[3], data: { public: JSON.stringify({ k: "two" }), backup: "backup-two", replace: true } });
    expect(again.status(), await again.text()).toBe(200);
    for (const n of [1, 2, 3]) await poll(async () => (await get(n, "/e2e/me")).backup, "backup-two");

    // A device asking in, through one node: listed on all; let go through another: gone from all.
    const asked = await request.post(`${api(3)}/e2e/devices`, { headers: auth[3], data: { public: JSON.stringify({ d: 1 }), name: "phone", words: "apple river stone" } });
    expect(asked.status(), await asked.text()).toBe(200);
    for (const n of [1, 2, 3]) await poll(async () => (await get(n, "/e2e/devices")).items?.length, 1);
    const id = (await get(1, "/e2e/devices")).items[0].id;
    const gone = await request.delete(`${api(1)}/e2e/devices/${id}`, { headers: auth[1] });
    expect(gone.status(), await gone.text()).toBe(200);
    for (const n of [1, 2, 3]) await poll(async () => (await get(n, "/e2e/devices")).items?.length, 0);
  } finally {
    for (const s of Object.values(servers)) s.kill();
    await new Promise((r) => setTimeout(r, 500));
    rmSync(root, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  }
});
