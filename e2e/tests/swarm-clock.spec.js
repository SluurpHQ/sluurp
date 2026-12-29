import { test, expect } from "@playwright/test";
import { binary, SUPERUSER, swarmPort } from "../support/server.js";
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, mkdirSync, writeFileSync, rmSync, openSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// A statement is never run again on another node: a node applies the pages the leader's SQLite wrote. So what a
// non-deterministic function said is said once — `CURRENT_TIMESTAMP` as a column's default, an expression default
// that reads the clock, a trigger's `strftime`, `random()` and `randomblob` — and a node that joins later, or
// restarts, gets the leader's values, not its own. (What this guards against is rqlite's failure: statements
// replicated, and each node evaluating `datetime('now')` for itself.)
const SQL = `CREATE TABLE clocked (
  id TEXT PRIMARY KEY,
  made TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
  rnd REAL NOT NULL,
  blob TEXT NOT NULL
);
CREATE TABLE clocked_log (
  id TEXT PRIMARY KEY,
  note TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
CREATE TRIGGER clocked_touch AFTER UPDATE OF made ON clocked
BEGIN
  INSERT INTO clocked_log (id) VALUES (NEW.id);
END;
INSERT INTO clocked (id, rnd, blob) VALUES ('once', random(), hex(randomblob(16)));
UPDATE clocked SET made = made WHERE id = 'once';
`;

test("every node has the same answer to what time it is", async ({ request }) => {
  test.setTimeout(300000);
  const root = mkdtempSync(join(tmpdir(), "sluurp-swarm-clock-"));
  const port = await swarmPort();
  const web = port + 2000;
  const dir = (n) => join(root, `n${n}`);
  const app = (n) => join(root, `app${n}`);
  const cli = (n, ...args) => execFileSync(binary(), ["--dir", dir(n), ...args], { encoding: "utf8" });
  const env = { ...process.env, SLUURP_SWARM_TICK: "1" };
  const servers = {};
  const logs = (n) => openSync(join(process.env.SWARM_LOGS ?? root, `n${n}.log`), "a");
  const serve = (n, ...more) => (servers[n] = spawn(binary(), ["--dir", dir(n), "serve", "--addr", `127.0.0.1:${web + n}`, ...more], { stdio: ["ignore", logs(n), logs(n)], env }));
  const poll = (fn, value, timeout = 60000) => expect.poll(async () => { try { return await fn(); } catch { return undefined; } }, { timeout, intervals: [500] }).toEqual(value);
  const api = (n) => `http://127.0.0.1:${web + n}/api`;
  const auth = {};
  const signIn = async (n) => {
    const res = await request.post(`${api(n)}/collections/_superusers/auth-with-password`, { data: { identity: SUPERUSER.email, password: SUPERUSER.password } });
    return (auth[n] = { Authorization: `Bearer ${(await res.json()).token}` });
  };
  // What a node's own file holds, as that node reads it.
  const rows = async (n) => {
    const ask = async (sql) => {
      const res = await request.post(`${api(n)}/sql`, { headers: auth[n], data: { sql }, timeout: 5000 });
      if (!res.ok()) throw new Error(await res.text());
      return JSON.stringify(await res.json());
    };
    return { clocked: await ask("SELECT id, made, rnd, blob FROM clocked"), log: await ask("SELECT id, note FROM clocked_log") };
  };
  const status = () => cli(1, "cluster", "status");
  // The node the cluster says leads, while there is one (an election under way has none for a moment).
  const leaderName = () => {
    const line = status().trim().split("\n").find((l) => /^\s+n\d\s/.test(l) && /\sleader\s/.test(l));
    return line ? line.trim().split(/\s+/)[0].slice(1) : undefined;
  };
  // The nodes as the admin's Queues screen reads them: the engine each said it runs, and its role.
  const nodes = async () => {
    const res = await request.get(`${api(1)}/admin/queues/overview?minutes=5`, { headers: auth[1] });
    if (!res.ok()) throw new Error(await res.text());
    return (await res.json()).nodes;
  };
  try {
    // The same app on every node: its migration is the one thing that runs the statements above.
    for (const n of [1, 2, 3, 4]) {
      mkdirSync(join(app(n), "migrations"), { recursive: true });
      writeFileSync(join(app(n), "index.html"), "<h1>app</h1>");
      writeFileSync(join(app(n), "migrations", "V1__clocked.sql"), SQL);
    }
    const token = cli(1, "cluster", "init", "--cluster-addr", `127.0.0.1:${port + 1}`, "--name", "n1").match(/SLUURP1-[\w-]+/)[0];
    cli(1, "superuser", SUPERUSER.email, SUPERUSER.password);
    serve(1, "--public", app(1));
    await poll(() => leaderName() !== undefined, true);
    for (const n of [2, 3]) serve(n, "--public", app(n), "--join", token, "--cluster-addr", `127.0.0.1:${port + n}`, "--node-id", `n${n}`);
    await poll(() => (status().match(/voter/g) ?? []).length, 2);
    for (const n of [1, 2, 3]) await signIn(n);

    // The migration ran once, on the leader: what it stored is the leader's answer.
    await poll(async () => (await rows(1)).clocked.includes("once"), true);
    const truth = await rows(1);
    expect(truth.clocked).toMatch(/\d{4}-\d{2}-\d{2} \d{2}:\d{2}:\d{2}/);
    expect(truth.log).toMatch(/\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}\.\d{3}Z/);
    // The trigger fired once, not once per node.
    expect(truth.log.match(/\d{4}-\d{2}-\d{2}T/g).length).toBe(1);
    for (const n of [2, 3]) await poll(() => rows(n), truth);

    // Nothing re-evaluates them later: the page-for-page comparison over the whole file says nothing.
    await new Promise((r) => setTimeout(r, 7000));
    expect(status()).not.toContain("differs");

    // A node that joins later is handed the copy the others have: the clock the leader read when it made the
    // default, and the random numbers it drew, not this node's own.
    serve(4, "--public", app(4), "--join", token, "--cluster-addr", `127.0.0.1:${port + 4}`, "--node-id", "n4");
    await poll(() => status().includes("n4"), true, 120000);
    await poll(async () => { await signIn(4); return true; }, true, 120000);
    await poll(() => rows(4), truth, 120000);

    // The node that wrote it, stopped and started again: the same values.
    await poll(() => leaderName() !== undefined, true, 60000);
    const lead = leaderName();
    servers[lead].kill();
    delete servers[lead];
    await new Promise((r) => setTimeout(r, 4000));
    serve(Number(lead), "--public", app(Number(lead)));
    await poll(async () => { await signIn(Number(lead)); return true; }, true, 60000);
    for (const n of [1, 2, 3, 4]) await poll(() => rows(n), truth);

    // Every node runs the same SQLite, as each one said: a node reads the leader's pages with it.
    await poll(async () => new Set((await nodes()).map((n) => n.sqlite)).size, 1);
    expect((await nodes()).every((n) => /^3\.\d+\.\d+$/.test(n.sqlite))).toBe(true);
    expect((await nodes()).filter((n) => n.sqlite_behind === true)).toEqual([]);
    expect(status()).not.toContain("differs");
  } finally {
    for (const s of Object.values(servers)) s.kill();
    await new Promise((r) => setTimeout(r, 500));
    if (process.env.SWARM_KEEP) console.log("kept", root); else rmSync(root, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  }
});
