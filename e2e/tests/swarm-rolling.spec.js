import { test, expect } from "@playwright/test";
import { binary, SUPERUSER, swarmPort } from "../support/server.js";
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// A rolling deploy on one machine: the release starts as a second node beside the running one, waits for its data
// model, takes the lead and migrates; the old node steps aside (its code is behind the model) and leaves. Every write,
// before and during the handover, is still there after it.
test("a release takes over from the running node without losing a write", async ({ request }) => {
  test.setTimeout(240000);
  const root = mkdtempSync(join(tmpdir(), "sluurp-swarm-rolling-"));
  const port = await swarmPort();
  const web = port + 2000;
  const dir = (n) => join(root, `n${n}`);
  const app = (n) => join(root, `app${n}`);
  const cli = (n, ...args) => execFileSync(binary(), ["--dir", dir(n), ...args], { encoding: "utf8" });
  const env = { ...process.env, SLUURP_SWARM_TICK: "1" };
  const servers = {};
  const serve = (n, ...more) =>
    (servers[n] = spawn(binary(), ["--dir", dir(n), "serve", "--addr", `127.0.0.1:${web + n}`, "--public", app(n), ...more], { stdio: "ignore", env }));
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
  const status = async (n, path) => (await request.get(`http://127.0.0.1:${web + n}${path}`, { headers: await headers(n).catch(() => ({})), timeout: 3000 })).status();
  const add = async (n, title) => (await request.post(`http://127.0.0.1:${web + n}/api/collections/notes/records`, { headers: await headers(n), data: { title }, timeout: 5000 })).status();
  const titles = async (n) => (await (await request.get(`http://127.0.0.1:${web + n}/api/collections/notes/records?perPage=50`, { headers: await headers(n), timeout: 3000 })).json()).items.map((r) => r.title).sort().join(",");
  try {
    for (const n of [1, 2]) {
      mkdirSync(app(n), { recursive: true });
      writeFileSync(join(app(n), "index.html"), "<h1>app</h1>");
      migration(n, "V1__notes.json", "notes");
    }
    // The running release: one node, as production is.
    const token = cli(1, "cluster", "init", "--cluster-addr", `127.0.0.1:${port + 1}`, "--name", "n1").match(/SLUURP1-[\w-]+/)[0];
    cli(1, "superuser", SUPERUSER.email, SUPERUSER.password);
    serve(1);
    await poll(() => status(1, "/api/collections/notes"), 200);
    expect(await add(1, "before")).toBe(201);

    // The new release beside it, with a new migration: it joins, copies the data, and waits for its model.
    migration(2, "V2__tags.json", "tags");
    serve(2, "--join", token, "--cluster-addr", `127.0.0.1:${port + 2}`, "--node-id", "n2");
    await poll(() => (cli(1, "cluster", "status").match(/voter|leader/g) ?? []).length, 2);
    await poll(() => cli(1, "cluster", "status").includes("waiting for the leader's data model"), true);
    // Meanwhile the old node still takes writes; they reach the new one through the log.
    expect(await add(1, "during")).toBe(201);

    // The handover: the new release leads, and makes its model (asked again until it has caught up enough to vote).
    await poll(() => (cli(2, "cluster", "lead"), true), true);
    await poll(() => status(2, "/api/collections/tags"), 200, 90000);
    // The old node's code is behind the model now: it serves no API rather than write to it.
    await poll(() => status(1, "/api/collections/notes"), 503);
    // It leaves, and is stopped.
    cli(1, "cluster", "leave");
    await poll(() => (cli(2, "cluster", "status").match(/^\s+n\d/gm) ?? []).length, 1);
    await stop(1);

    // Every write is there, and the new release takes more.
    expect(await titles(2)).toBe("before,during");
    expect(await add(2, "after")).toBe(201);
    expect(await titles(2)).toBe("after,before,during");
  } finally {
    for (const s of Object.values(servers)) s.kill();
    await new Promise((r) => setTimeout(r, 500));
    rmSync(root, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  }
});
