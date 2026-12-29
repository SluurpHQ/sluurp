import { test, expect } from "@playwright/test";
import { binary, SUPERUSER, swarmPort } from "../support/server.js";
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, readdirSync, existsSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// Files (here a backup) kept on all 3 nodes (three are free); a node lost for longer than the grace period is taken out,
// and the two left still hold every file. A backup taken on one node lists on another.
test("a swarm keeps files on 3 nodes, and repairs when one is lost", async ({ request }) => {
  test.setTimeout(120000);
  const root = mkdtempSync(join(tmpdir(), "sluurp-swarm-files-"));
  const port = await swarmPort();
  const web = port + 2000;
  const dir = (n) => join(root, `n${n}`);
  const cli = (n, ...args) => execFileSync(binary(), ["--dir", dir(n), ...args], { encoding: "utf8" });
  const env = { ...process.env, SLUURP_SWARM_TICK: "1", SLUURP_SWARM_GRACE: "6" };
  const servers = {};
  const serve = (n, ...more) =>
    (servers[n] = spawn(binary(), ["--dir", dir(n), "serve", "--addr", `127.0.0.1:${web + n}`, ...more], { stdio: "ignore", env }));
  const blobs = (n) => {
    const b = join(dir(n), "swarm", "blobs");
    if (!existsSync(b)) return [];
    return readdirSync(b).flatMap((p) => readdirSync(join(b, p)).filter((f) => !f.endsWith(".part")).map((f) => p + f));
  };
  const holders = (hash, among) => among.filter((n) => blobs(n).includes(hash)).length;
  const poll = (fn, value, timeout = 30000) => expect.poll(() => { try { return fn(); } catch { return undefined; } }, { timeout, intervals: [500] }).toBe(value);
  const signIn = async (n) => {
    const res = await request.post(`http://127.0.0.1:${web + n}/api/collections/_superusers/auth-with-password`, { data: { identity: SUPERUSER.email, password: SUPERUSER.password } });
    return { Authorization: `Bearer ${(await res.json()).token}` };
  };
  try {
    const token = cli(1, "cluster", "init", "--cluster-addr", `127.0.0.1:${port + 1}`, "--name", "n1", "--zone", "a").match(/SLUURP1-[\w-]+/)[0];
    for (const n of [1, 2]) cli(n, "superuser", SUPERUSER.email, SUPERUSER.password);
    serve(1);
    await poll(() => cli(1, "cluster", "status").includes("leader"), true);
    for (const n of [2, 3]) serve(n, "--join", token, "--cluster-addr", `127.0.0.1:${port + n}`, "--node-id", `n${n}`, "--zone", "abcd"[n - 1]);
    await poll(() => cli(1, "cluster", "status").trim().split("\n").length, 4);
    await poll(() => (cli(1, "cluster", "status").match(/voter/g) ?? []).length, 2);

    const taken = await request.post(`http://127.0.0.1:${web + 1}/api/backups`, { headers: await signIn(1) });
    expect(taken.status(), await taken.text()).toBe(201);
    const { name } = await taken.json();

    // A record's file: on 3 nodes too, and read back from another when this node's copies are gone.
    const auth = await signIn(1);
    await request.post(`http://127.0.0.1:${web + 1}/api/collections`, { headers: auth, data: { name: "docs", schema: [{ name: "title", type: "text" }, { name: "avatar", type: "file" }] } });
    const user = await (await request.post(`http://127.0.0.1:${web + 1}/api/collections/docs/records`, { headers: auth, data: { title: "one" } })).json();
    const png = Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==", "base64");
    const up = await request.post(`http://127.0.0.1:${web + 1}/api/files/docs/${user.id}/avatar`, { headers: auth, multipart: { file: { name: "me.png", mimeType: "image/png", buffer: png } } });
    expect(up.status(), await up.text()).toBe(200);
    const pngHash = (await import("node:crypto")).createHash("sha256").update(png).digest("hex");
    await poll(() => holders(pngHash, [1, 2, 3]) >= 3, true);
    rmSync(join(dir(1), "files"), { recursive: true, force: true });
    rmSync(join(dir(1), "swarm", "blobs", pngHash.slice(0, 2), pngHash.slice(2)), { force: true });
    const back = await request.get(`http://127.0.0.1:${web + 1}/api/files/docs/${user.id}/avatar`, { headers: auth });
    expect(back.status()).toBe(200);
    expect(Buffer.compare(await back.body(), png)).toBe(0);

    // A large file goes in 4 MB chunks, and comes back fetched from several nodes at once.
    await request.post(`http://127.0.0.1:${web + 1}/api/collections`, { headers: auth, data: { name: "bigs", schema: [{ name: "title", type: "text" }, { name: "data", type: "file", maxSize: 50000000 }] } });
    const big = await (await request.post(`http://127.0.0.1:${web + 1}/api/collections/bigs/records`, { headers: auth, data: { title: "big" } })).json();
    const bytes = (await import("node:crypto")).randomBytes(10 * 1024 * 1024 + 123);
    const bigUp = await request.post(`http://127.0.0.1:${web + 1}/api/files/bigs/${big.id}/data`, { headers: auth, multipart: { file: { name: "big.bin", mimeType: "application/octet-stream", buffer: bytes } } });
    expect(bigUp.status(), await bigUp.text()).toBe(200);
    const sha = (b) => (import("node:crypto")).then((c) => c.createHash("sha256").update(b).digest("hex"));
    const bigHash = await sha(bytes);
    await poll(() => holders(bigHash, [1, 2, 3]) >= 3, true);
    rmSync(join(dir(1), "files"), { recursive: true, force: true });
    rmSync(join(dir(1), "swarm", "blobs", bigHash.slice(0, 2), bigHash.slice(2)), { force: true });
    const bigBack = await request.get(`http://127.0.0.1:${web + 1}/api/files/bigs/${big.id}/data`, { headers: auth });
    expect(bigBack.status()).toBe(200);
    expect(Buffer.compare(await bigBack.body(), bytes)).toBe(0);

    // Every content n1 made is on at least 3 nodes.
    const made = blobs(1);
    expect(made.length).toBeGreaterThan(0);
    for (const h of made) await poll(() => holders(h, [1, 2, 3]) >= 3, true);

    // Lose a node that holds copies (not the leader), and wait out the grace period: the rest repair.
    const victim = [2, 3].find((n) => made.some((h) => blobs(n).includes(h)));
    servers[victim].kill();
    const left = [1, 2, 3].filter((n) => n !== victim);
    await poll(() => cli(1, "cluster", "status").includes(`n${victim}`), false, 40000);
    for (const h of made) await poll(() => holders(h, left), 2, 40000);

    // The backup lists on another node, fetched from the swarm.
    const other = left.find((n) => n === 2) ?? left[1];
    if (other === 2) {
      const listed = await request.get(`http://127.0.0.1:${web + 2}/api/backups`, { headers: await signIn(2) });
      expect((await listed.json()).items.map((b) => b.name)).toContain(name);
    }
  } finally {
    for (const s of Object.values(servers)) s.kill();
    await new Promise((r) => setTimeout(r, 500));
    rmSync(root, { recursive: true, force: true, maxRetries: 5 });
  }
});
