import { expect, test } from "@playwright/test";
import { boot, reactPackage } from "../support/server.js";

/**
 * `expand` in a synced list: marks read live with their pupil embedded. The
 * pupil renamed on the server, the mark itself untouched, the page shows the
 * new name — the row sent again because a record it shows changed.
 */

const OPEN = { list: "", view: "", create: "", update: "", delete: "" };
let app;
test.beforeAll(async () => {
  app = await boot({
    install: true,
    seed: {
      collections: [
        { name: "pupils", schema: [{ name: "name", type: "text" }], rules: OPEN },
        { name: "marks", schema: [{ name: "value", type: "number" }, { name: "pupil", type: "relation", relation: "pupils" }], rules: OPEN },
      ],
      records: {
        pupils: [{ id: "pupil000000001", name: "Lisa" }],
        marks: [{ id: "mark0000000001", value: 10, pupil: "pupil000000001" }],
      },
    },
    files: {
      "index.html": `<!doctype html><html><body><p id="out">…</p>
<script type="module" src="/main.ts"></script></body></html>`,
      "main.ts": `import { Sluurp } from "@sluurp/client";
import { live } from "@sluurp/client/sync";
import { effect } from "@sluurp/twist/signals";
const marks = live(new Sluurp().collection("marks"), { expand: "pupil" });
effect(() => { document.getElementById("out").textContent = marks().map((m) => m.value + " " + (m.expand?.pupil?.name ?? "?")).join(", "); });
`,
      "package.json": reactPackage(),
    },
  });
});
test.afterAll(async () => app?.stop());

test("a live list with expand shows a related record's change", async ({ page, request }) => {
  await page.goto(app.url);
  await expect(page.locator("#out")).toHaveText("10 Lisa");
  const res = await request.patch(`${app.url}/api/collections/pupils/records/pupil000000001`, { data: { name: "Lisa Simpson" } });
  expect(res.ok()).toBeTruthy();
  await expect(page.locator("#out")).toHaveText("10 Lisa Simpson");
});
