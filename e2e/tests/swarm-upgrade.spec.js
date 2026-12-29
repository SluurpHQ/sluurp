import { test, expect } from "@playwright/test";
import { binary, SUPERUSER, swarmPort } from "../support/server.js";
import { execFileSync, execSync, spawnSync } from "node:child_process";
import { mkdtempSync, mkdirSync, writeFileSync, readFileSync, rmSync, existsSync, openSync, closeSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// `sluurp cluster upgrade`, as a deploy runs it: a release (binary and app folder) takes over from the running node,
// no write lost; and a release that fails before the handover is rolled back, the running node untouched.
const setup = async (label) => {
  const root = mkdtempSync(join(tmpdir(), `sluurp-upgrade-${label}-`));
  const port = await swarmPort();
  const web = port + 2000;
  const dir = (n) => join(root, `n${n}`);
  const app = (n) => join(root, `app${n}`);
  const cli = (n, ...args) => execFileSync(binary(), ["--dir", dir(n), ...args], { encoding: "utf8" });
  // The hooks a deploy would give: start a node detached (as a service would), and stop one by its pid file.
  const starter = join(root, "start.mjs");
  writeFileSync(starter, `import { spawn } from "node:child_process"; import { writeFileSync } from "node:fs";
const [pid, ...args] = process.argv.slice(2);
const child = spawn(${JSON.stringify(binary())}, args, { detached: true, stdio: "ignore", env: { ...process.env, SLUURP_SWARM_TICK: "1" } });
writeFileSync(pid, String(child.pid)); child.unref();`);
  const stopper = join(root, "stop.mjs");
  writeFileSync(stopper, `import { readFileSync } from "node:fs"; try { process.kill(Number(readFileSync(process.argv[2], "utf8"))); } catch {}`);
  const pid = (n) => join(root, `n${n}.pid`);
  const start = (n, extra = "") => `node "${starter}" "${pid(n)}" --dir "${dir(n)}" serve --addr 127.0.0.1:${web + n} --public "${app(n)}" ${extra}`;
  const stop = (n) => `node "${stopper}" "${pid(n)}"`;
  const migration = (n, name, collection) => {
    mkdirSync(join(app(n), "migrations"), { recursive: true });
    writeFileSync(join(app(n), "migrations", name), JSON.stringify({ collections: [{ name: collection, schema: [{ name: "title", type: "text" }] }] }));
  };
  const cleanup = async () => {
    for (const n of [1, 2]) if (existsSync(pid(n))) spawnSync("node", [stopper, pid(n)]);
    await new Promise((r) => setTimeout(r, 800));
    rmSync(root, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  };
  return { root, port, web, dir, app, cli, start, stop, migration, cleanup };
};

const api = (request, web) => {
  const headers = async (n) => {
    const res = await request.post(`http://127.0.0.1:${web + n}/api/collections/_superusers/auth-with-password`, { data: { identity: SUPERUSER.email, password: SUPERUSER.password }, timeout: 3000 });
    return { Authorization: `Bearer ${(await res.json()).token}` };
  };
  return {
    status: async (n, path) => (await request.get(`http://127.0.0.1:${web + n}${path}`, { headers: await headers(n).catch(() => ({})), timeout: 3000 })).status(),
    add: async (n, title) => (await request.post(`http://127.0.0.1:${web + n}/api/collections/notes/records`, { headers: await headers(n), data: { title }, timeout: 5000 })).status(),
    titles: async (n) => (await (await request.get(`http://127.0.0.1:${web + n}/api/collections/notes/records?perPage=50`, { headers: await headers(n), timeout: 3000 })).json()).items.map((r) => r.title).sort().join(","),
  };
};
const poll = (fn, value, timeout = 60000) => expect.poll(async () => { try { return await fn(); } catch { return undefined; } }, { timeout, intervals: [500] }).toBe(value);
// Its output to a file, not a pipe: the node the start hook leaves running would hold a pipe open (Windows passes
// handles on), and the upgrade would never seem to end.
const upgrade = (s, ...args) => {
  const log = join(s.root, `upgrade-${Date.now()}.log`);
  const fd = openSync(log, "w");
  const run = spawnSync(binary(), ["--dir", s.dir(1), "cluster", "upgrade", "--next", s.dir(2), "--cluster-addr", `127.0.0.1:${s.port + 2}`, "--web", `127.0.0.1:${s.web + 2}`, "--name", "n2", "--timeout", "60", ...args], { stdio: ["ignore", fd, fd], env: { ...process.env, SLUURP_SWARM_TICK: "1" } });
  closeSync(fd);
  const out = readFileSync(log, "utf8");
  return { status: run.status, stdout: out, stderr: "" };
};
const running = async (s, request) => {
  for (const n of [1, 2]) {
    mkdirSync(s.app(n), { recursive: true });
    writeFileSync(join(s.app(n), "index.html"), "<h1>app</h1>");
    s.migration(n, "V1__notes.json", "notes");
  }
  s.cli(1, "cluster", "init", "--cluster-addr", `127.0.0.1:${s.port + 1}`, "--name", "n1");
  s.cli(1, "superuser", SUPERUSER.email, SUPERUSER.password);
  execSync(s.start(1), { stdio: "ignore" });
  await poll(() => api(request, s.web).status(1, "/api/collections/notes"), 200);
};

test("cluster upgrade hands over to the new release without losing a write", async ({ request }) => {
  test.setTimeout(240000);
  const s = await setup("ok");
  const a = api(request, s.web);
  try {
    await running(s, request);
    expect(await a.add(1, "before")).toBe(201);
    s.migration(2, "V2__tags.json", "tags");
    const out = upgrade(s, "--start", s.start(2), "--stop", s.stop(2), "--stop-old", s.stop(1), "--check", "/api/health");
    expect(out.status, out.stdout + out.stderr).toBe(0);
    expect(out.stdout).toContain("upgraded");
    // The new release serves, with its model, every write, and takes more; the old node is gone.
    expect(await a.status(2, "/api/collections/tags")).toBe(200);
    expect(await a.titles(2)).toBe("before");
    expect(await a.add(2, "after")).toBe(201);
    await poll(() => a.status(1, "/api/health").then(() => "up", () => "down"), "down");
  } finally {
    await s.cleanup();
  }
});

test("a release that never becomes healthy is rolled back, and the running node goes on", async ({ request }) => {
  test.setTimeout(240000);
  const s = await setup("rollback");
  const a = api(request, s.web);
  try {
    await running(s, request);
    expect(await a.add(1, "before")).toBe(201);
    // The new release serves on another port than it says: its health check never answers.
    const broken = s.start(2).replace(`127.0.0.1:${s.web + 2}`, `127.0.0.1:${s.web + 3}`);
    const out = upgrade(s, "--start", broken, "--stop", s.stop(2), "--stop-old", s.stop(1));
    expect(out.status).not.toBe(0);
    expect(out.stdout + out.stderr).toContain("rolled back");
    // The old node still leads, alone, and takes writes.
    await poll(() => (s.cli(1, "cluster", "status").match(/^\s+n\d/gm) ?? []).length, 1);
    expect(await a.add(1, "after")).toBe(201);
    expect(await a.titles(1)).toBe("after,before");
  } finally {
    await s.cleanup();
  }
});
