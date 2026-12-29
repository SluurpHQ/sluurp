import { test, expect } from "@playwright/test";
import { binary, SUPERUSER, swarmPort } from "../support/server.js";
import { spawn, execFileSync } from "node:child_process";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

// A swarm with a bucket: a file uploaded through one node is read through another, a file replaced or deleted is
// replaced or gone on every node (no node serves the copy it cached), and the bucket follows. Needs an S3-compatible
// server: SLUURP_TEST_S3 (`http://127.0.0.1:9000`, e.g. SeaweedFS `server -s3`, MinIO); skipped without it.
const S3 = process.env.SLUURP_TEST_S3;

test("a swarm with a bucket keeps files the same on every node", async ({ request }) => {
  test.skip(!S3, "set SLUURP_TEST_S3 to an S3-compatible endpoint");
  test.setTimeout(180000);
  const root = mkdtempSync(join(tmpdir(), "sluurp-swarm-s3-"));
  const bucket = `sluurp-test-${Date.now()}`;
  await request.put(`${S3}/${bucket}`);
  const port = await swarmPort();
  const web = port + 2000;
  const dir = (n) => join(root, `n${n}`);
  const cli = (n, ...args) => execFileSync(binary(), ["--dir", dir(n), ...args], { encoding: "utf8" });
  const env = {
    ...process.env, SLUURP_SWARM_TICK: "1",
    SLUURP_S3_BUCKET: bucket, SLUURP_S3_ENDPOINT: S3, SLUURP_S3_REGION: "us-east-1",
    SLUURP_S3_ACCESS_KEY_ID: process.env.SLUURP_TEST_S3_KEY ?? "test", SLUURP_S3_SECRET_ACCESS_KEY: process.env.SLUURP_TEST_S3_SECRET ?? "test",
  };
  const servers = {};
  const serve = (n, ...more) =>
    (servers[n] = spawn(binary(), ["--dir", dir(n), "serve", "--addr", `127.0.0.1:${web + n}`, ...more], { stdio: "ignore", env }));
  const poll = (fn, value, timeout = 30000) => expect.poll(async () => { try { return await fn(); } catch { return undefined; } }, { timeout, intervals: [500] }).toBe(value);
  const signIn = async (n) => {
    const res = await request.post(`http://127.0.0.1:${web + n}/api/collections/_superusers/auth-with-password`, { data: { identity: SUPERUSER.email, password: SUPERUSER.password } });
    return { Authorization: `Bearer ${(await res.json()).token}` };
  };
  const read = async (n, id) => {
    const res = await request.get(`http://127.0.0.1:${web + n}/api/files/docs/${id}/attachment`, { headers: await signIn(n) });
    return res.status() === 200 ? (await res.body()).toString() : res.status();
  };
  const upload = async (n, id, text) =>
    (await request.post(`http://127.0.0.1:${web + n}/api/files/docs/${id}/attachment`, { headers: await signIn(n), multipart: { file: { name: "note.txt", mimeType: "text/plain", buffer: Buffer.from(text) } } })).status();
  const inBucket = async () => ((await (await request.get(`${S3}/${bucket}?list-type=2`)).text()).match(/<Key>[^<]*note_/g) ?? []).length;
  try {
    const token = cli(1, "cluster", "init", "--cluster-addr", `127.0.0.1:${port + 1}`, "--name", "n1").match(/SLUURP1-[\w-]+/)[0];
    cli(1, "superuser", SUPERUSER.email, SUPERUSER.password);
    serve(1);
    await poll(() => cli(1, "cluster", "status").includes("leader"), true);
    serve(2, "--join", token, "--cluster-addr", `127.0.0.1:${port + 2}`, "--node-id", "n2");
    await poll(() => (cli(1, "cluster", "status").match(/voter|leader/g) ?? []).length, 2);

    const auth = await signIn(1);
    await request.post(`http://127.0.0.1:${web + 1}/api/collections`, { headers: auth, data: { name: "docs", schema: [{ name: "title", type: "text" }, { name: "attachment", type: "file" }] } });
    const doc = await (await request.post(`http://127.0.0.1:${web + 1}/api/collections/docs/records`, { headers: auth, data: { title: "one" } })).json();

    // Uploaded through one node, read through the other, and in the bucket.
    expect(await upload(1, doc.id, "first")).toBe(200);
    await poll(() => read(2, doc.id), "first");
    expect(await inBucket()).toBe(1);

    // Replaced under the same name: the other node serves the new one, not the copy it cached.
    expect(await upload(1, doc.id, "second")).toBe(200);
    await poll(() => read(2, doc.id), "second");
    await poll(() => read(1, doc.id), "second");

    // Replaced through the other node: the first one follows.
    expect(await upload(2, doc.id, "third")).toBe(200);
    await poll(() => read(1, doc.id), "third");
    // Each replaced file left the bucket: only the latest is there.
    expect(await inBucket()).toBe(1);

    // Deleted: gone on every node. Its file stays in the bucket while the record is in the bin, for an Undo.
    const del = await request.delete(`http://127.0.0.1:${web + 1}/api/collections/docs/records/${doc.id}`, { headers: auth });
    expect([200, 204]).toContain(del.status());
    await poll(() => read(2, doc.id), 404);
    expect(await inBucket()).toBe(1);
  } finally {
    for (const s of Object.values(servers)) s.kill();
    await new Promise((r) => setTimeout(r, 500));
    rmSync(root, { recursive: true, force: true, maxRetries: 20, retryDelay: 250 });
  }
});
