import { test, expect } from "@playwright/test";
import { binary, SUPERUSER, swarmPort } from "../support/server.js";
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, mkdirSync, writeFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// A table an app makes with SQL of its own (a `.sql` migration, not a collection): made on the leader, and on every
// node by the log, its rows with it.
test("a swarm has the tables an app's SQL makes, on every node", async ({ request }) => {
  test.setTimeout(180000);
  const root = mkdtempSync(join(tmpdir(), "sluurp-swarm-sql-"));
  const port = await swarmPort();
  const web = port + 2000;
  const dir = (n) => join(root, `n${n}`);
  const app = (n) => join(root, `app${n}`);
  const cli = (n, ...args) => execFileSync(binary(), ["--dir", dir(n), ...args], { encoding: "utf8" });
  const env = { ...process.env, SLUURP_SWARM_TICK: "1" };
  const servers = {};
  const serve = (n, ...more) =>
    (servers[n] = spawn(binary(), ["--dir", dir(n), "serve", "--addr", `127.0.0.1:${web + n}`, "--public", app(n), ...more], { stdio: "ignore", env }));
  const poll = (fn, value, timeout = 60000) => expect.poll(async () => { try { return await fn(); } catch { return undefined; } }, { timeout, intervals: [500] }).toBe(value);
  try {
    for (const n of [1, 2, 3]) {
      mkdirSync(join(app(n), "migrations"), { recursive: true });
      writeFileSync(join(app(n), "index.html"), "<h1>app</h1>");
      writeFileSync(join(app(n), "migrations", "V1__ledger.sql"), "CREATE TABLE ledger (id TEXT PRIMARY KEY, amount INTEGER NOT NULL);\nINSERT INTO ledger (id, amount) VALUES ('opening', 5);\n");
    }
    const token = cli(1, "cluster", "init", "--cluster-addr", `127.0.0.1:${port + 1}`, "--name", "n1").match(/SLUURP1-[\w-]+/)[0];
    cli(1, "superuser", SUPERUSER.email, SUPERUSER.password);
    serve(1);
    await poll(() => cli(1, "cluster", "status").includes("leader"), true);
    for (const n of [2, 3]) serve(n, "--join", token, "--cluster-addr", `127.0.0.1:${port + n}`, "--node-id", `n${n}`);
    await poll(() => (cli(1, "cluster", "status").match(/voter/g) ?? []).length, 2);

    const amount = async (n) => {
      const signed = await request.post(`http://127.0.0.1:${web + n}/api/collections/_superusers/auth-with-password`, { data: { identity: SUPERUSER.email, password: SUPERUSER.password }, timeout: 3000 });
      const headers = { Authorization: `Bearer ${(await signed.json()).token}` };
      const res = await request.post(`http://127.0.0.1:${web + n}/api/sql`, { headers, data: { sql: "SELECT amount FROM ledger WHERE id = 'opening'" }, timeout: 3000 });
      return res.ok() && JSON.stringify(await res.json()).includes("5");
    };
    for (const n of [1, 2, 3]) await poll(() => amount(n), true);
  } finally {
    for (const s of Object.values(servers)) s.kill();
    await new Promise((r) => setTimeout(r, 500));
    rmSync(root, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  }
});
