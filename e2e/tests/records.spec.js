import { expect, test } from "@playwright/test";
import { boot, reactPackage } from "../support/server.js";

/**
 * useLive: a collection's records as a query kept current. A record added,
 * changed or removed on the server shows on the page with nothing reloaded;
 * one outside its filter never does.
 */

const OPEN = { list: "", view: "", create: "", update: "", delete: "" };
let app;
test.beforeAll(async () => {
  app = await boot({
    install: true,
    seed: {
      collections: [{ name: "notes", schema: [{ name: "title", type: "text" }, { name: "shown", type: "bool" }], rules: OPEN }],
      records: { notes: [{ id: "note0000000001", title: "First", shown: true }] },
    },
    files: {
      "package.json": reactPackage(),
      "routes/index.tsx": `"use client";
import { useLive } from "@sluurp/react";
export default function Notes() {
  const { rows, ready } = useLive("notes", { filter: "shown = true", sort: "title" });
  if (ready && !rows.length) return <p className="none">None</p>;
  return <div>{rows.map((n) => <p className="note" key={n.id}>{n.title}</p>)}</div>;
}
`,
    },
  });
});
test.afterAll(async () => app?.stop());

test("a live list follows its query as records change", async ({ page, request }) => {
  await page.goto(app.url);
  const notes = page.locator(".note");
  await expect(notes).toHaveText(["First"]);

  const add = (data) => request.post(`${app.url}/api/collections/notes/records`, { data });
  await add({ title: "Second", shown: true });
  await add({ title: "Hidden", shown: false });
  await expect(notes).toHaveText(["First", "Second"]);

  await request.patch(`${app.url}/api/collections/notes/records/note0000000001`, { data: { title: "A first" } });
  await expect(notes).toHaveText(["A first", "Second"]);

  const all = (await (await request.get(`${app.url}/api/collections/notes/records?filter=${encodeURIComponent("shown = true")}`)).json()).items;
  for (const n of all) await request.delete(`${app.url}/api/collections/notes/records/${n.id}`);
  await expect(page.locator(".none")).toHaveText("None");
});
