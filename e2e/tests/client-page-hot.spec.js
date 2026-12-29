import { expect, test } from "@playwright/test";
import { boot, reactPackage } from "../support/server.js";

/**
 * A route that is itself a client component ("use client"), served while developing: drawn on the server as a client
 * component (not called as a server one, which its hooks cannot be), then hydrated, its state its own.
 */

const PAGE = `"use client";
import { useState } from "react";

function Counter() {
  const [n, setN] = useState(0);
  return <p><button onClick={() => setN(n + 1)}>Add</button> <span className="count">Count {n}</span></p>;
}

export default function Home() {
  return <main><h1>Home</h1><Counter /></main>;
}
`;

let app;
test.beforeAll(async () => {
  app = await boot({ hot: true, install: true, files: { "package.json": reactPackage(), "routes/index.tsx": PAGE } });
});
test.afterAll(async () => app?.stop());

test("a client component page is drawn and hydrated while developing", async ({ page }) => {
  const html = await (await fetch(app.url + "/", { headers: { accept: "text/html" } })).text();
  expect(html).toContain("<h1");
  expect(html).not.toContain("resolveDispatcher");
  await page.goto(app.url + "/");
  await expect(async () => {
    await page.getByRole("button", { name: "Add" }).click();
    await expect(page.locator(".count")).not.toHaveText("Count 0", { timeout: 500 });
  }).toPass();
  await expect(page.locator(".count")).toHaveText("Count 1");
});
