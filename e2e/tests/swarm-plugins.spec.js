import { test, expect } from "@playwright/test";
import { binary, SUPERUSER, swarmPort } from "../support/server.js";
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, mkdirSync, writeFileSync, existsSync, rmSync, readdirSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// A plugin installed on one node is on every node: its files kept by the swarm and their list agreed, each node's
// folder made to match. A dev tool is never taken, and a node that lost its copy gets it back.
test("a swarm's nodes all get the plugins installed on it, but not its dev tools", async ({ request }) => {
  test.setTimeout(180000);
  const root = mkdtempSync(join(tmpdir(), "sluurp-swarm-plugins-"));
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
  // A registry of its own, two plugins: one with an admin screen, and a dev tool.
  const registry = join(root, "registry").replace(/\\/g, "/");
  const git = (...args) => execFileSync("git", ["-C", registry, ...args], { encoding: "utf8" });
  const plugin = (name, meta, files) => {
    mkdirSync(join(registry, name), { recursive: true });
    writeFileSync(join(registry, name, "plugin.json"), JSON.stringify({ name, version: "0.1.0", description: `${name}, for the test.`, sluurp: ">=0.3.0", deps: {}, ...meta }, null, 2));
    writeFileSync(join(registry, name, "CHANGELOG.md"), "# Changelog\n\n## 0.1.0\n\n- First.\n");
    for (const [path, text] of Object.entries(files)) {
      mkdirSync(join(registry, name, path, ".."), { recursive: true });
      writeFileSync(join(registry, name, path), text);
    }
  };
  try {
    mkdirSync(registry, { recursive: true });
    git("init", "-q");
    git("-c", "user.email=t@t", "-c", "user.name=t", "commit", "-q", "--allow-empty", "-m", "init");
    plugin("swarmshelf", {}, { "admin/swarmshelf.tsx": "export default () => \"shelf\";\n" });
    plugin("swarmtool", { dev: true }, { "admin/swarmtool.tsx": "export default () => \"tool\";\n" });
    git("add", "-A");
    git("-c", "user.email=t@t", "-c", "user.name=t", "commit", "-q", "-m", "two plugins");
    for (const name of ["swarmshelf", "swarmtool"]) execFileSync(binary(), ["plugin", "release", name, "--registry", registry], { encoding: "utf8", env: { ...process.env, GIT_AUTHOR_NAME: "t", GIT_AUTHOR_EMAIL: "t@t", GIT_COMMITTER_NAME: "t", GIT_COMMITTER_EMAIL: "t@t" } });
    for (const n of [1, 2, 3]) {
      mkdirSync(app(n), { recursive: true });
      writeFileSync(join(app(n), "index.html"), "<h1>app</h1>");
    }
    const token = cli(1, "cluster", "init", "--cluster-addr", `127.0.0.1:${port + 1}`, "--name", "n1").match(/SLUURP1-[\w-]+/)[0];
    cli(1, "superuser", SUPERUSER.email, SUPERUSER.password);
    serve(1);
    await poll(() => cli(1, "cluster", "status").includes("leader"), true);
    for (const n of [2, 3]) serve(n, "--join", token, "--cluster-addr", `127.0.0.1:${port + n}`, "--node-id", `n${n}`);
    await poll(() => cli(1, "cluster", "status").trim().split("\n").length, 4);
    // Each node's web port answering: Bun, in front, listens a moment after the core has joined.
    for (const n of [1, 2, 3]) await poll(async () => (await request.get(`http://127.0.0.1:${web + n}/api/health`)).ok(), true);

    const signed = await request.post(`http://127.0.0.1:${web + 1}/api/collections/_superusers/auth-with-password`, { data: { identity: SUPERUSER.email, password: SUPERUSER.password } });
    const headers = { Authorization: `Bearer ${(await signed.json()).token}` };
    // Changing plugins on a follower: forwarded to the leader, as every write is.
    const added = await request.post(`http://127.0.0.1:${web + 2}/api/plugins/registries`, { headers, data: { add: registry } });
    expect(added.status(), await added.text()).toBe(200);
    const installed = await request.post(`http://127.0.0.1:${web + 2}/api/plugins/install`, { headers, data: { specs: ["swarmshelf", "swarmtool"] } });
    expect(installed.status(), await installed.text()).toBe(200);

    // Kept in each node's store, never in the app's folder (see src/vfs.rs): asked of each node, which serves them from memory.
    const has = async (n, path) => (await request.get(`http://127.0.0.1:${web + n}/plugins/${path}`)).status() === 200;
    // On every node: the shelf, its admin screen served; the tool, a dev tool, only where it was installed.
    let leader;
    await poll(async () => {
      for (const n of [1, 2, 3]) if (await has(n, "swarmtool/plugin.json")) leader = n;
      return !!leader;
    }, true);
    for (const n of [1, 2, 3]) {
      await poll(() => has(n, "swarmshelf/admin/swarmshelf.tsx"), true);
      if (n !== leader) expect(await has(n, "swarmtool/plugin.json")).toBe(false);
      expect(existsSync(join(app(n), "plugins", "swarmshelf"))).toBe(false);
    }

    // Removed on the cluster: gone from every node.
    const removed = await request.post(`http://127.0.0.1:${web + 3}/api/plugins/remove`, { headers, data: { names: ["swarmshelf"] } });
    expect(removed.status(), await removed.text()).toBe(200);
    for (const n of [1, 2, 3]) {
      await expect.poll(() => has(n, "swarmshelf/plugin.json"), { message: `node ${n} (leader ${leader})`, timeout: 60000, intervals: [500] }).toBe(false);
    }
  } finally {
    for (const s of Object.values(servers)) s.kill();
    await new Promise((r) => setTimeout(r, 500));
    rmSync(root, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  }
});
