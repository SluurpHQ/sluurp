import { expect, test } from "@playwright/test";
import { boot, reactPackage } from "../support/server.js";

/**
 * Lists answered here: a filter asked of rows in the browser gives the
 * server's answer, a list narrowing one the page holds is there at once, and
 * a write joins and leaves the lists its filter takes before the server says.
 */

const OPEN = { list: "", view: "", create: "", update: "", delete: "" };
const TASKS = [
  { id: "task0000000001", title: "Buy milk", done: false, votes: 1, note: null, tags: ["home"] },
  { id: "task0000000002", title: "Write report", done: true, votes: 3, note: "x", tags: ["work"] },
  { id: "task0000000003", title: "Buy bread", done: false, votes: 4, note: "y", tags: ["home", "food"] },
  { id: "task0000000004", title: "Call Bob", done: true, votes: 0, note: null, tags: [] },
  { id: "task0000000005", title: "Plan TRIP", done: false, votes: 2, note: "x", tags: ["work", "travel"] },
];
let app;
test.beforeAll(async () => {
  app = await boot({
    install: true,
    seed: {
      collections: [
        {
          name: "tasks",
          schema: [
            { name: "title", type: "text" },
            { name: "done", type: "bool" },
            { name: "votes", type: "number" },
            { name: "note", type: "text" },
            { name: "tags", type: "json" },
          ],
          rules: OPEN,
        },
      ],
      records: { tasks: TASKS },
    },
    files: {
      "index.html": `<!doctype html><html><body><p id="out">…</p>
<script type="module" src="/main.ts"></script></body></html>`,
      "main.ts": `import { Sluurp } from "@sluurp/client";
window.sluurp = new Sluurp();
window.sync = await import("@sluurp/client/sync");
document.getElementById("out").textContent = "ready";
`,
      "package.json": reactPackage(),
    },
  });
});
test.afterAll(async () => app?.stop());

const FILTERS = [
  "done = true",
  "done = false",
  "votes > 2",
  "votes >= 2 && done = false",
  'title ~ "BUY"',
  'title !~ "milk"',
  'title ^= "bu"',
  'title $= "trip"',
  "note = null",
  "note != null",
  'note != "x"',
  "!(votes > 2)",
  '!(note = "x")',
  "votes in (1, 3)",
  "votes not in (1, 3)",
  'tags ?= "home"',
  'tags ?!= "home"',
  'tags ?~ "wor"',
  'done = true || votes > 3 && title ~ "a"',
  'id = "task0000000001"',
  'title = "Buy milk"',
  'title > "M"',
  '(done = false || note = "x") && votes != 4',
];

test("a filter asked here answers as the server does", async ({ page, request }) => {
  await page.goto(app.url);
  await expect(page.locator("#out")).toHaveText("ready");
  for (const filter of FILTERS) {
    const res = await request.get(`${app.url}/api/collections/tasks/records`, { params: { filter, perPage: "100" } });
    expect(res.ok(), filter).toBeTruthy();
    const server = (await res.json()).items.map((r) => r.id).sort();
    const here = await page.evaluate(({ filter, rows }) => {
      const test = window.sync.matcher(filter);
      if (!test) return "not here";
      try {
        return rows.filter((r) => test(r)).map((r) => r.id).sort();
      } catch (e) {
        return "unsure";
      }
    }, { filter, rows: TASKS });
    expect(here, filter).toEqual(server);
  }
  // Left to the server: a relation path, a number against words.
  expect(await page.evaluate(() => window.sync.matcher('owner.name = "x"'))).toBeNull();
  expect(await page.evaluate(() => { try { window.sync.matcher("title = 5")({ title: "5" }); return "sure"; } catch { return "unsure"; } })).toBe("unsure");
});

test("a row read by itself says when it is known, so a missing one is missing only then", async ({ page }) => {
  await page.goto(app.url);
  await expect(page.locator("#out")).toHaveText("ready");
  const got = await page.evaluate(async () => {
    const tasks = window.sluurp.collection("tasks");
    const wait = (row) => new Promise((r) => { const t = setInterval(() => row.ready() && (clearInterval(t), r()), 20); });
    // Held by no list: asked for.
    const alone = window.sync.liveRow(tasks, "task0000000003");
    const readyAtOnce = alone.ready();
    await wait(alone);
    const missing = window.sync.liveRow(tasks, "nosuchtask0000");
    await wait(missing);
    return { readyAtOnce, title: alone()?.title, missing: missing() ?? "none" };
  });
  expect(got).toEqual({ readyAtOnce: false, title: "Buy bread", missing: "none" });
});

test("a window keeps its first rows as rows come and go, and grows on asking", async ({ page, request }) => {
  await page.goto(app.url);
  await expect(page.locator("#out")).toHaveText("ready");
  const titles = () => page.evaluate(() => window.top2().map((r) => r.title).join(", "));
  await page.evaluate(() => {
    window.top2 = window.sync.live(window.sluurp.collection("tasks"), { sort: "-votes", limit: 2 });
  });
  await expect.poll(titles).toBe("Buy bread, Write report");
  expect(await page.evaluate(() => window.top2.hasMore())).toBe(true);
  // A row that comes in at the top pushes the last one out.
  const made = await (await request.post(`${app.url}/api/collections/tasks/records`, { data: { title: "Big", done: false, votes: 9, tags: [] } })).json();
  await expect.poll(titles).toBe("Big, Buy bread");
  // It leaves: the next one moves in.
  await request.delete(`${app.url}/api/collections/tasks/records/${made.id}`);
  await expect.poll(titles).toBe("Buy bread, Write report");
  // One changed inside the window: sent again.
  await request.patch(`${app.url}/api/collections/tasks/records/task0000000002`, { data: { title: "Write the report" } });
  await expect.poll(titles).toBe("Buy bread, Write the report");
  // Longer: the rows it adds, and no more past it once all are in.
  await page.evaluate(() => window.top2.loadMore(10));
  await expect.poll(() => page.evaluate(() => window.top2().length)).toBe(5);
  expect(await page.evaluate(() => window.top2.hasMore())).toBe(false);
  // A window answered here from the whole list: at once.
  const here = await page.evaluate(async () => {
    const all = await window.sluurp.shaped("tasks", {});
    await new Promise((r) => { const t = setInterval(() => all.ready() && (clearInterval(t), r()), 20); });
    const low = await window.sluurp.shaped("tasks", { sort: "votes", limit: 2 });
    return { here: low.answeredHere, rows: low.rows().map((r) => r.votes), more: low.hasMore() };
  });
  expect(here.here).toBe(true);
  expect(here.more).toBe(true);
  expect(here.rows.length).toBe(2);
});

test("the inspector lists the page's synced lists, what they hold, and how they are read", async ({ page, request }) => {
  await page.goto(app.url);
  await expect(page.locator("#out")).toHaveText("ready");
  await page.evaluate(() => {
    window.votes = window.sync.live(window.sluurp.collection("tasks"), { filter: "votes > 1", sort: "-votes", limit: 3 });
  });
  await expect.poll(() => page.evaluate(() => window.votes.ready())).toBe(true);
  const headers = await app.auth(request);
  expect((await request.get(`${app.url}/api/sync/connections`)).status()).toBe(403);
  const got = await (await request.get(`${app.url}/api/sync/connections`, { headers })).json();
  const list = got.connections.flatMap((c) => c.shapes).find((s) => s.filter === "votes > 1");
  expect(list).toMatchObject({ collection: "tasks", sort: "-votes", limit: 3, rows: 3, scans: true });
  expect(list.plan.join(" ")).toContain("SCAN");
});

test("the lists an address read are asked for again when a link to it is about to be followed", async ({ page }) => {
  await page.goto(`${app.url}/#/one`);
  await expect(page.locator("#out")).toHaveText("ready");
  // The address #/two reads a list as it opens: noted.
  await page.evaluate(async () => {
    location.hash = "#/two";
    await new Promise((r) => setTimeout(r, 50));
    window.sync.live(window.sluurp.collection("tasks"), { filter: "votes >= 3", sort: "title" });
    await new Promise((r) => setTimeout(r, 700));
  });
  // The page loaded afresh at #/one, a link to #/two: resting on it asks for that list, before any click.
  const sent = [];
  page.on("websocket", (ws) => ws.on("framesent", (f) => sent.push(String(f.payload))));
  await page.evaluate(() => (location.hash = "#/one"));
  await page.reload();
  await expect(page.locator("#out")).toHaveText("ready");
  await page.evaluate(() => {
    const a = document.createElement("a");
    a.href = "#/two";
    a.id = "two";
    a.textContent = "Two";
    document.body.append(a);
    window.sync.live(window.sluurp.collection("tasks"), { filter: 'id = "x"' });
  });
  await expect.poll(() => sent.some((m) => m.includes('id = \\"x\\"'))).toBe(true);
  expect(sent.some((m) => m.includes("votes >= 3"))).toBe(false);
  await page.locator("#two").hover();
  await expect.poll(() => sent.some((m) => m.includes("votes >= 3"))).toBe(true);
});

test("a list narrowing one held is answered at once, and writes join and leave lists before the server says", async ({ page }) => {
  await page.goto(app.url);
  await expect(page.locator("#out")).toHaveText("ready");
  const got = await page.evaluate(async () => {
    const tasks = window.sluurp.collection("tasks");
    const all = await window.sluurp.shaped("tasks", {});
    await new Promise((r) => { const t = setInterval(() => all.ready() && (clearInterval(t), r()), 20); });
    const open = await window.sluurp.shaped("tasks", { filter: "done = false" });
    const out = { here: open.answeredHere, ready: open.ready(), open: open.rows().map((r) => r.id).sort() };
    // Done: gone from the open list at once, before the server has answered.
    const closing = tasks.update("task0000000001", { done: true });
    out.afterUpdate = open.rows().map((r) => r.id).sort();
    await closing;
    // Made here: in the list at once, under an id chosen here.
    const making = tasks.create({ title: "New one", done: false, votes: 0, note: null, tags: [] });
    out.afterCreate = open.rows().map((r) => r.title);
    const made = await making;
    await new Promise((r) => setTimeout(r, 2500));
    out.settled = open.rows().map((r) => r.title).sort();
    out.madeId = made.id;
    out.inAll = all.rows().some((r) => r.id === made.id);
    // Refused: out again.
    const bad = tasks.create({ title: "Bad", done: false, votes: "not a number", note: null, tags: [] }).catch(() => "refused");
    out.duringBad = open.rows().some((r) => r.title === "Bad");
    out.bad = await bad;
    out.afterBad = open.rows().some((r) => r.title === "Bad");
    return out;
  });
  expect(got.here).toBe(true);
  expect(got.ready).toBe(true);
  expect(got.open).toEqual(["task0000000001", "task0000000003", "task0000000005"]);
  expect(got.afterUpdate).toEqual(["task0000000003", "task0000000005"]);
  expect(got.afterCreate).toContain("New one");
  expect(got.settled).toEqual(["Buy bread", "New one", "Plan TRIP"]);
  expect(got.inAll).toBe(true);
  expect(got.bad).toBe("refused");
  expect(got.afterBad).toBe(false);
});
