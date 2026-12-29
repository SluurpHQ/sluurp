import { test, expect } from "@playwright/test";
import { binary, SUPERUSER, swarmPort } from "../support/server.js";
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, openSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { DatabaseSync } from "node:sqlite";

// One writer, every node reads the same. Writes made through any node land on the leader, in one order;
// each transaction reaches every node whole; nothing a client was told is written is ever lost, the
// leader killed mid-burst included; a node that was away comes back identical to the others.
test("a swarm keeps one copy of the truth on every node", async ({ request }) => {
  test.setTimeout(240000);
  const root = mkdtempSync(join(tmpdir(), "sluurp-swarm-data-"));
  const port = await swarmPort();
  const web = port + 2000;
  const dir = (n) => join(root, `n${n}`);
  const cli = (n, ...args) => execFileSync(binary(), ["--dir", dir(n), ...args], { encoding: "utf8" });
  const env = { ...process.env, SLUURP_SWARM_TICK: "1" };
  const servers = {};
  const logs = (n) => openSync(join(process.env.SWARM_LOGS ?? root, `n${n}.log`), "a");
  const serve = (n, ...more) => (servers[n] = spawn(binary(), ["--dir", dir(n), "serve", "--addr", `127.0.0.1:${web + n}`, ...more], { stdio: ["ignore", logs(n), logs(n)], env }));
  const poll = (fn, value, timeout = 30000) => expect.poll(async () => { try { return await fn(); } catch { return undefined; } }, { timeout, intervals: [200] }).toEqual(value);
  const api = (n) => `http://127.0.0.1:${web + n}/api`;
  const auth = {};
  const signIn = async (n) => {
    const res = await request.post(`${api(n)}/collections/_superusers/auth-with-password`, { data: { identity: SUPERUSER.email, password: SUPERUSER.password } });
    return (auth[n] = { Authorization: `Bearer ${(await res.json()).token}` });
  };
  const get = async (n, path) => {
    const res = await request.get(`${api(n)}${path}`, { headers: auth[n] });
    return res.status() === 200 ? res.json() : res.status();
  };
  const all = async (n, collection) => {
    const res = await get(n, `/collections/${collection}/records?perPage=500`);
    return typeof res === "number" ? res : res.items.map(({ id, title, likes, code }) => ({ id, title, likes, code })).sort((p, q) => (p.id < q.id ? -1 : 1));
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
    for (const n of [1, 2, 3]) await poll(async () => (await request.get(`${api(n)}/health`)).ok(), true);
    for (const n of [1, 2, 3]) await signIn(n);

    // A collection made through a node that does not lead: passed to the leader, made everywhere.
    const made = await request.post(`${api(2)}/collections`, { headers: auth[2], data: { name: "notes", schema: [{ name: "title", type: "text" }, { name: "likes", type: "number" }, { name: "code", type: "text", unique: true }] } });
    expect(made.status(), await made.text()).toBe(201);
    for (const n of [1, 2, 3]) await poll(async () => Array.isArray(await all(n, "notes")), true);

    // Written through n3, read at once from n2 with what the write answered: read your writes, anywhere.
    const wrote = await request.post(`${api(3)}/collections/notes/records`, { headers: auth[3], data: { title: "first", likes: 0 } });
    expect(wrote.ok(), await wrote.text()).toBe(true);
    const first = await wrote.json();
    const seen = wrote.headers()["x-sluurp-seen"];
    expect(seen).toBeTruthy();
    const fresh = await request.get(`${api(2)}/collections/notes/records/${first.id}`, { headers: { ...auth[2], "X-Sluurp-Seen": seen } });
    expect(fresh.status()).toBe(200);

    // Isolation: sixty `likes+: 1` through three nodes at once, each applied to the one before it, on the
    // one writer. Exactly sixty, on every node.
    const bumps = await Promise.all([1, 2, 3].flatMap((n) => Array.from({ length: 20 }, () => request.patch(`${api(n)}/collections/notes/records/${first.id}`, { headers: auth[n], data: { "likes+": 1 } }))));
    expect(bumps.every((r) => r.ok())).toBe(true);
    for (const n of [1, 2, 3]) await poll(async () => (await get(n, `/collections/notes/records/${first.id}`)).likes, 60);

    // Consistency: one unique value asked for through two nodes at once. One write takes it, the other is
    // refused, and every node has the same one record.
    const race = await Promise.all([1, 2].map((n) => request.post(`${api(n)}/collections/notes/records`, { headers: auth[n], data: { title: `code from n${n}`, code: "A" } })));
    expect(race.filter((r) => r.ok()).length).toBe(1);
    const holders = async (n) => (await all(n, "notes")).filter((r) => r.code === "A").map((r) => r.id);
    const winner = (await race.find((r) => r.ok()).json()).id;
    for (const n of [1, 2, 3]) await poll(() => holders(n), [winner]);

    // Atomicity: a batch whose last request fails leaves nothing behind, anywhere; one that succeeds
    // lands whole.
    const before = (await all(1, "notes")).length;
    const failed = await request.post(`${api(2)}/batch`, { headers: auth[2], data: { requests: [
      { method: "POST", url: "/api/collections/notes/records", body: { title: "batch one" } },
      { method: "POST", url: "/api/collections/notes/records", body: { title: "batch two" } },
      { method: "POST", url: "/api/collections/notes/records", body: { title: "taken", code: "A" } },
    ] } });
    expect(failed.ok()).toBe(false);
    const done = await request.post(`${api(3)}/batch`, { headers: auth[3], data: { requests: Array.from({ length: 10 }, (_, i) => ({ method: "POST", url: "/api/collections/notes/records", body: { title: `whole ${i}` } })) } });
    expect(done.ok(), await done.text()).toBe(true);
    for (const n of [1, 2, 3]) {
      await poll(async () => (await all(n, "notes")).length, before + 10);
      expect((await all(n, "notes")).some((r) => r.title?.startsWith("batch"))).toBe(false);
    }

    // Durability: writes keep coming through the nodes that stay while the leader is killed outright.
    // Every write that was answered as done is on every node afterwards.
    const lead = leader();
    expect([1, 2, 3]).toContain(lead);
    const others = [1, 2, 3].filter((n) => n !== lead);
    const acknowledged = [];
    let writing = true;
    const writer = (async () => {
      for (let i = 0; writing; i++) {
        const n = others[i % 2];
        try {
          const res = await request.post(`${api(n)}/collections/notes/records`, { headers: auth[n], data: { title: `burst ${i}` }, timeout: 20000 });
          if (res.ok()) acknowledged.push((await res.json()).id);
        } catch {}
      }
    })();
    await new Promise((r) => setTimeout(r, 1500));
    servers[lead].kill("SIGKILL");
    delete servers[lead];
    await new Promise((r) => setTimeout(r, 6000));
    writing = false;
    await writer;
    expect(acknowledged.length).toBeGreaterThan(5);
    for (const n of others) {
      await poll(async () => { const ids = new Set((await all(n, "notes")).map((r) => r.id)); return acknowledged.every((id) => ids.has(id)); }, true);
    }

    // The old leader comes back as a follower and ends identical to the others, row for row.
    serve(lead);
    await signIn(lead).catch(() => {});
    await poll(async () => { await signIn(lead); return true; }, true);
    const truth = await all(others[0], "notes");
    for (const n of [1, 2, 3]) await poll(() => all(n, "notes"), truth);

    // The leader compares every node's copy with its own: all the same, nothing said. A copy changed
    // behind the cluster's back (a file edited by hand) is found, named, and takes the leader's copy.
    const now = leader();
    const status = () => cli(now, "cluster", "status");
    await new Promise((r) => setTimeout(r, 7000));
    expect(status()).not.toContain("differs");
    const drifting = [1, 2, 3].find((n) => n !== now);
    const tampered = new DatabaseSync(join(dir(drifting), "default.db"));
    tampered.exec(`UPDATE notes SET title = 'edited by hand' WHERE id = '${first.id}'`);
    tampered.close();
    await poll(() => status().includes(`the copy on n${drifting} differs`), true);
    await poll(async () => (await get(drifting, `/collections/notes/records/${first.id}`)).title, "first");
    await poll(() => status().includes("differs"), false);

    // A room across nodes: connected to two nodes, in the same topic, each hears the other.
    const [x, y] = others;
    const socket = (n) =>
      new Promise((resolve, reject) => {
        const t = auth[n].Authorization.slice(7);
        const ws = new WebSocket(`ws://127.0.0.1:${web + n}/api/ws?token=${t}`);
        const heard = [];
        ws.onmessage = (e) => heard.push(JSON.parse(e.data));
        ws.onopen = () => resolve({ ws, heard, send: (m) => ws.send(JSON.stringify(m)) });
        ws.onerror = reject;
      });
    const topic = `notes:${first.id}`;
    const [a, b] = [await socket(x), await socket(y)];
    a.send({ type: "join", topic });
    b.send({ type: "join", topic });
    // The same person on both nodes: one member, wherever they connect.
    await poll(() => b.heard.filter((m) => m.type === "presence" && m.topic === topic).pop()?.members.length, 1);
    a.send({ type: "emit", topic, event: "typing", data: { on: true } });
    await poll(() => b.heard.some((m) => m.type === "emit" && m.event === "typing" && m.data?.on === true), true);
    a.ws.close();
    b.ws.close();

    // A delete through any node goes everywhere.
    const gone = await request.delete(`${api(x)}/collections/notes/records/${first.id}`, { headers: auth[x] });
    expect(gone.status()).toBeLessThan(300);
    for (const n of [1, 2, 3]) await poll(() => get(n, `/collections/notes/records/${first.id}`), 404);
  } finally {
    for (const s of Object.values(servers)) s.kill();
    await new Promise((r) => setTimeout(r, 500));
    if (process.env.SWARM_KEEP) console.log("kept", root); else rmSync(root, { recursive: true, force: true, maxRetries: 5 });
  }
});
