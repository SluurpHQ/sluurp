import { expect, test } from "@playwright/test";
import { boot, reactPackage } from "../support/server.js";

/** `schemaOf<T>()` and `mock<T>()`: a type of the file as data, read where the call is written. */

const PAGE = `"use client";
import { mock, schemaOf } from "@sluurp/client/schema";
interface Pupil { name: string; email: string; age: number; class: "4A" | "4B"; note?: string }
export default function Home() {
  const pupils = mock<Pupil>(3);
  return <main>
    <pre id="schema">{JSON.stringify(schemaOf<Pupil>())}</pre>
    <pre id="mock">{JSON.stringify(pupils)}</pre>
  </main>;
}
`;

let app;
test.beforeAll(async () => { app = await boot({ install: true, files: { "package.json": reactPackage(), "routes/index.tsx": PAGE } }); });
test.afterAll(async () => app?.stop());

test("a type becomes its schema, and plausible values of it", async ({ page }) => {
  await page.goto(`${app.url}/`);
  const schema = JSON.parse(await page.locator("#schema").textContent());
  expect(schema.required).toEqual(["name", "email", "age", "class"]);
  expect(schema.properties.class).toEqual({ enum: ["4A", "4B"] });
  const pupils = JSON.parse(await page.locator("#mock").textContent());
  expect(pupils).toHaveLength(3);
  for (const p of pupils) {
    expect(p.name).toMatch(/^[A-Z]\w+ [A-Z]\w+$/);
    expect(p.email).toMatch(/@example\.com$/);
    expect(["4A", "4B"]).toContain(p.class);
    expect(typeof p.age).toBe("number");
  }
});
