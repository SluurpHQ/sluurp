import { expect, test } from "@playwright/test";
import { readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { boot, reactPackage } from "../support/server.js";

/**
 * An admin extension edited while the admin shows it: the app's own (`admin/`) and a plugin's
 * (`plugins/<name>/admin/`), each running on the admin's React though the app has its own. The edit shows
 * without a reload; with Fast Refresh (the admin from source), the screen keeps its state.
 */

const screen = (title) => `import * as React from "react";

export const title = "${title}";

export default function Screen() {
  const [n, setN] = React.useState(0);
  return (
    <div>
      <span data-v>{"v:1"}</span>
      <button data-bump onClick={() => setN(n + 1)}>Add</button>
      <span data-count>{n}</span>
    </div>
  );
}
`;

let app;
test.beforeAll(async () => {
  app = await boot({
    hot: true,
    install: true,
    files: {
      "package.json": reactPackage(),
      "index.html": "<!doctype html><html><body>app</body></html>",
      "admin/notes.tsx": screen("Notes"),
      "plugins/tally/plugin.json": JSON.stringify({ name: "tally", version: "0.1.0", description: "Counts.", sluurp: ">=0.3.0" }),
      "plugins/tally/admin/tally.tsx": screen("Tally"),
    },
  });
});
test.afterAll(async () => app?.stop());

test.beforeEach(async ({ page, request }) => {
  const signed = await (await request.post(`${app.url}/api/collections/_superusers/auth-with-password`, { data: { identity: app.superuser.email, password: app.superuser.password } })).json();
  await page.addInitScript((auth) => localStorage.setItem("sluurp.admin.auth.default", JSON.stringify(auth)), { token: signed.token, record: signed.record });
});

for (const [name, file] of [["notes", "admin/notes.tsx"], ["tally", "plugins/tally/admin/tally.tsx"]]) {
  test(`${file}, edited while shown, swaps in and keeps its state`, async ({ page }) => {
    await page.goto(`${app.url}/_/#/${name}`);
    await expect(page.locator("[data-v]")).toHaveText("v:1");
    await page.locator("[data-bump]").click();
    await expect(page.locator("[data-count]")).toHaveText("1");
    await page.evaluate(() => (globalThis.__kept = true));
    // The admin from source (a debug build) is on Bun's dev server, with Fast Refresh: the screen's state is kept.
    // A release's admin is production React: the screen is drawn again.
    const refreshes = await page.evaluate(() => !!globalThis[Symbol.for("bun:hmr")]);

    // Twice: a second save is where a missed change used to show.
    for (const v of ["v:2", "v:3"]) {
      const path = join(app.appDir, file);
      writeFileSync(path, readFileSync(path, "utf8").replace(/v:\d+/, v));
      await expect(page.locator("[data-v]")).toHaveText(v);
      if (refreshes) await expect(page.locator("[data-count]")).toHaveText("1");
      expect(await page.evaluate(() => globalThis.__kept), "the page reloaded").toBe(true);
    }
  });
}
