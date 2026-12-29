import { test, expect } from "@playwright/test";
import { binary, SUPERUSER, swarmPort } from "../support/server.js";
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, mkdirSync, writeFileSync, rmSync, openSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// The data model is the leader's to make: followers never migrate, they wait until the leader has made the model
// their code is for. Upgraded one node at a time, followers first, nothing serves new code against an old model.
test("a swarm upgrades node by node, and only the leader migrates", async ({ request }) => {
  test.setTimeout(240000);
  const root = mkdtempSync(join(tmpdir(), "sluurp-swarm-migrations-"));
  const port = await swarmPort();
  const web = port + 2000;
  const dir = (n) => join(root, `n${n}`);
  const app = (n) => join(root, `app${n}`);
  const cli = (n, ...args) => execFileSync(binary(), ["--dir", dir(n), ...args], { encoding: "utf8" });
  const env = { ...process.env, SLUURP_SWARM_TICK: "1" };
  const servers = {};
  const serve = (n, ...more) =>
    (servers[n] = spawn(binary(), ["--dir", dir(n), "serve", "--addr", `127.0.0.1:${web + n}`, "--public", app(n), ...more], { stdio: process.env.SWARM_LOGS ? ["ignore", openSync(join(process.env.SWARM_LOGS, `m${n}.log`), "a"), openSync(join(process.env.SWARM_LOGS, `m${n}.log`), "a")] : "ignore", env }));
  const stop = async (n) => {
    servers[n].kill();
    await new Promise((r) => servers[n].once("exit", r));
  };
  const poll = (fn, value, timeout = 60000) => expect.poll(async () => { try { return await fn(); } catch { return undefined; } }, { timeout, intervals: [500] }).toBe(value);
  const migration = (n, name, collection) => {
    mkdirSync(join(app(n), "migrations"), { recursive: true });
    writeFileSync(join(app(n), "migrations", name), JSON.stringify({ collections: [{ name: collection, schema: [{ name: "title", type: "text" }] }] }));
  };
  const headers = async (n) => {
    const res = await request.post(`http://127.0.0.1:${web + n}/api/collections/_superusers/auth-with-password`, { data: { identity: SUPERUSER.email, password: SUPERUSER.password }, timeout: 3000 });
    return { Authorization: `Bearer ${(await res.json()).token}` };
  };
  const has = async (n, collection) => (await request.get(`http://127.0.0.1:${web + n}/api/collections/${collection}`, { headers: await headers(n), timeout: 3000 })).status() === 200;
  const leader = () => cli(1 in servers && servers[1].exitCode === null ? 1 : 2, "cluster", "status").match(/leader (\S+)/)?.[1];
  try {
    for (const n of [1, 2, 3]) {
      mkdirSync(app(n), { recursive: true });
      writeFileSync(join(app(n), "index.html"), "<h1>app</h1>");
      migration(n, "V1__notes.json", "notes");
    }
    const token = cli(1, "cluster", "init", "--cluster-addr", `127.0.0.1:${port + 1}`, "--name", "n1").match(/SLUURP1-[\w-]+/)[0];
    cli(1, "superuser", SUPERUSER.email, SUPERUSER.password);
    serve(1);
    await poll(() => cli(1, "cluster", "status").includes("leader"), true);
    for (const n of [2, 3]) serve(n, "--join", token, "--cluster-addr", `127.0.0.1:${port + n}`, "--node-id", `n${n}`);
    await poll(() => (cli(1, "cluster", "status").match(/voter/g) ?? []).length, 2);
    // The leader made the model; the followers have it through the log.
    for (const n of [1, 2, 3]) await poll(() => has(n, "notes"), true);

    // Followers first: each, with the next migration, waits for the leader to make it.
    for (const n of [2, 3]) {
      await stop(n);
      migration(n, "V2__tags.json", "tags");
      serve(n);
      await new Promise((r) => setTimeout(r, 3000));
      await expect(has(n, "notes")).rejects.toThrow();
    }
    // The cluster says who waits, and on what.
    await poll(() => (cli(1, "cluster", "status").match(/waiting for the leader's data model/g) ?? []).length, 2);
    // The leader last: it goes, a node with the new code leads and makes the model, and every node serves again.
    await stop(1);
    migration(1, "V2__tags.json", "tags");
    for (const n of [2, 3]) await poll(() => has(n, "tags"), true, 90000);
    serve(1);
    await poll(() => has(1, "tags"), true, 90000);
    for (const n of [1, 2, 3]) expect(await has(n, "notes")).toBe(true);
  } finally {
    for (const s of Object.values(servers)) s.kill();
    await new Promise((r) => setTimeout(r, 500));
    rmSync(root, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  }
});
