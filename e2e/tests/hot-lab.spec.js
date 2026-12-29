import { expect, test } from "@playwright/test";
import { readdirSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { join, relative } from "node:path";
import { fileURLToPath } from "node:url";
import { boot, reactPackage } from "../support/server.js";

/**
 * Hot reload, edit by edit: the hot lab (`e2e/hot-lab/app`, React bundled by
 * Bun) served from a copy with hot reload on, and each of its files edited in
 * turn — a component, a helper beside it, a child in another file, plain
 * modules one and two imports away, modules importing each other, JSON, a
 * stylesheet, a CSS module. Every edit must show without a reload and leave
 * every count as it was.
 */

const LAB = fileURLToPath(new URL("../hot-lab/app", import.meta.url));

function filesOf(dir, into = {}) {
  for (const name of readdirSync(dir)) {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) filesOf(path, into);
    else into[relative(LAB, path).replaceAll("\\", "/")] = readFileSync(path, "utf8");
  }
  return into;
}

const EDITS = [
  "scenarios/counter.tsx",
  "scenarios/helper.tsx",
  "scenarios/list.tsx",
  "scenarios/child.tsx",
  "scenarios/shared.ts",
  "scenarios/deep-words.ts",
  "scenarios/cycle-b.ts",
  "scenarios/cycle-a.ts",
  "scenarios/i18n.json",
  "scenarios/keyed.tsx",
  "scenarios/card.module.css",
  "lab.css",
];

let app;
test.beforeAll(async () => {
  app = await boot({ files: { ...filesOf(LAB), "package.json": reactPackage() }, install: true, hot: true });
});
test.afterAll(async () => app?.stop());

/** The marker the page shows for a file: a stylesheet's in `::after`. */
const shown = (page, file) =>
  page.evaluate((file) => {
    const mark = document.querySelector(`[data-file="${file}"] [data-v]`);
    if (!mark) return null;
    return file.endsWith(".css") ? getComputedStyle(mark, "::after").content.replace(/"/g, "") : mark.textContent;
  }, file);
/** Every count still one, as set when the page opened. */
const kept = (page) =>
  page.evaluate(() => {
    const counts = [...document.querySelectorAll("[data-count]")].map((n) => n.textContent);
    return counts.length > 0 && counts.every((c) => c === "1");
  });

test("every kind of edit swaps in place and keeps the page's state", async ({ page }) => {
  test.setTimeout(90_000);
  await page.goto(app.url);
  await expect(page.locator("[data-file]").first()).toBeVisible();
  for (const b of await page.locator("[data-bump]").all()) await b.click();
  expect(await kept(page)).toBe(true);
  const booted = await page.evaluate(() => globalThis.__boot);
  const same = async (what) => {
    expect(await page.evaluate(() => globalThis.__boot), `${what} reloaded the page`).toBe(booted);
    expect(await kept(page), `${what} lost the page's state`).toBe(true);
  };
  const shows = (file, v) => expect.poll(() => shown(page, file), { message: `${file} shows ${v}` }).toBe(v);

  for (const file of EDITS) {
    await test.step(file, async () => {
      const path = join(app.appDir, file);
      const before = readFileSync(path, "utf8");
      const next = Number(before.match(/v:(\d+)/)[1]) + 1;
      writeFileSync(path, before.replace(/v:\d+/, `v:${next}`));
      await shows(file, `v:${next}`);
      await same(file);
    });
  }

  const overlay = page.locator("#sluurp-overlay");
  const grow = join(app.appDir, "scenarios/grow.tsx");
  const extra = join(app.appDir, "scenarios/extra.ts");
  const counter = join(app.appDir, "scenarios/counter.tsx");
  const growing = readFileSync(grow, "utf8");
  const counting = readFileSync(counter, "utf8");

  await test.step("a file added, then imported", async () => {
    writeFileSync(extra, 'export const EXTRA = "v:5";\n');
    await page.waitForTimeout(800);
    await same("adding a file");
    writeFileSync(grow, 'import { EXTRA } from "./extra.ts";\n' + growing.replace('{"v:1"}', "{EXTRA}"));
    await shows("scenarios/grow.tsx", "v:5");
    await same("importing an added file");
  });
  await test.step("let go of, and deleted", async () => {
    writeFileSync(grow, growing.replace("v:1", "v:6"));
    await shows("scenarios/grow.tsx", "v:6");
    rmSync(extra);
    await page.waitForTimeout(800);
    await same("deleting a file");
  });
  await test.step("an import of a file that is not there, then fixed", async () => {
    writeFileSync(counter, 'import "./missing.ts";\n' + counting);
    await expect(overlay).toBeAttached();
    await same("an unresolved import");
    writeFileSync(counter, counting.replace(/v:\d+/, "v:7"));
    await shows("scenarios/counter.tsx", "v:7");
    await expect(overlay).not.toBeAttached();
    await same("fixing an unresolved import");
  });
  await test.step("an importer saved before the file it imports", async () => {
    const later = join(app.appDir, "scenarios/later.ts");
    writeFileSync(grow, 'import { LATER } from "./later.ts";\n' + growing.replace('{"v:1"}', "{LATER}"));
    await expect(overlay).toBeAttached();
    writeFileSync(later, 'export const LATER = "v:9";\n');
    await shows("scenarios/grow.tsx", "v:9");
    await expect(overlay).not.toBeAttached();
    await same("an importer saved first");
  });
  await test.step("a syntax error, then fixed", async () => {
    writeFileSync(counter, counting.replace("return (", "return ((("));
    await expect(overlay).toBeAttached();
    await same("a syntax error");
    writeFileSync(counter, counting.replace(/v:\d+/, "v:8"));
    await shows("scenarios/counter.tsx", "v:8");
    await expect(overlay).not.toBeAttached();
    await same("fixing a syntax error");
  });
});
