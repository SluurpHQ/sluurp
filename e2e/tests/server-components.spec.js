import { expect, test } from "@playwright/test";
import { boot, reactPackage } from "../support/server.js";

/**
 * Server components and client components (see host/runtime/rsc.ts): a route is an async server component that reads
 * through `sluurp` as the person asking; a "use client" component is drawn on the server and hydrated in the browser,
 * given what the server sends (a Date stays a Date) and JSX the server drew; a "use server" function it calls runs on
 * the server. What waits in a <Suspense> streams after the page's shell. A route that answers requests itself is a
 * small REST API, serving JSON.
 */

const LAYOUT = `export default function Layout({ children }) {
  return <html lang="en"><head><meta charSet="utf-8" /><title>Shop</title></head><body>{children}</body></html>;
}
`;

const PAGE = `import { Suspense } from "react";
import { Counter } from "../components/counter.tsx";

async function Slow() {
  await new Promise((r) => setTimeout(r, 1500));
  return <p id="slow">slow done</p>;
}

async function Health({ sluurp }) {
  const health = await sluurp.fetch("/api/health");
  return <p id="health">{health.status}</p>;
}

export default async function Home({ sluurp }) {
  const when = await new Promise((r) => setTimeout(() => r("later"), 10));
  return (
    <main>
      <h1>Server {when}</h1>
      <Health sluurp={sluurp} />
      <Counter start={2} at={new Date(0)}>
        <em id="inside">drawn on the server</em>
      </Counter>
      <Suspense fallback={<p id="wait">waiting</p>}>
        <Slow />
      </Suspense>
    </main>
  );
}
`;

// A REST API of the app's own: JSON in, JSON out, its input checked by its own code.
const ITEMS = `const items = [{ id: 1, name: "tea" }];

export function GET() {
  return Response.json(items);
}

export async function POST(req: Request) {
  const { name } = await req.json();
  if (typeof name !== "string" || !name) return Response.json({ message: "name is needed" }, { status: 400 });
  const item = { id: items.length + 1, name };
  items.push(item);
  return Response.json(item, { status: 201 });
}
`;

const COUNTER = `"use client";
import { useState } from "react";

export async function double(n: number) {
  "use server";
  return n * 2;
}

export function Counter({ start, at, children }) {
  const [n, setN] = useState(start);
  return (
    <div>
      <button id="add" onClick={() => setN(n + 1)}>Add</button> <span id="count">{n}</span> <span id="year">{at.getUTCFullYear()}</span>
      <button id="double" onClick={async () => setN(await double(n))}>Double</button>
      {children}
    </div>
  );
}
`;

let app;
test.beforeAll(async () => {
  app = await boot({
    install: true,
    files: {
      "package.json": reactPackage(),
      "routes/_layout.tsx": LAYOUT,
      "routes/index.tsx": PAGE,
      "components/counter.tsx": COUNTER,
      "routes/v1/items.ts": ITEMS,
    },
  });
});
test.afterAll(async () => app?.stop());

test("a route is drawn on the server, and its client component is hydrated", async ({ page, request }) => {
  // Streamed: the shell (its <Suspense> showing its fallback) before the slow part is in.
  const res = await fetch(app.url + "/", { headers: { accept: "text/html" } });
  const reader = res.body.getReader();
  const decoder = new TextDecoder();
  const started = Date.now();
  let first = "";
  // Until the shell is in: a page that ends without it (an error page) fails here rather than waiting for ever.
  while (!first.includes('id="wait"')) {
    const part = await reader.read();
    if (part.done) throw new Error(`the page ended without its shell:\n${first}`);
    first += decoder.decode(part.value);
  }
  expect(Date.now() - started).toBeLessThan(1200);
  expect(first).not.toContain("slow done");
  let html = first;
  for (let next = await reader.read(); !next.done; next = await reader.read()) html += decoder.decode(next.value);
  expect(html).toContain("slow done");
  // On the server: the async route, what it read, and the client component drawn there with its props.
  expect(html).toContain("Server <!-- -->later");
  expect(html).toContain('<p id="health">ok</p>');
  expect(html).toMatch(/<sluurp-react data-c="\w+#Counter"/);
  expect(html).toContain('<span id="count">2</span>');
  expect(html).not.toContain("useState");

  // In the browser: hydrated, its state its own; the server's JSX kept; a server function called.
  await page.goto(app.url + "/");
  await expect(page.locator("#year")).toHaveText("1970");
  await expect(async () => {
    await page.locator("#add").click();
    await expect(page.locator("#count")).not.toHaveText("2", { timeout: 500 });
  }).toPass();
  await expect(page.locator("#count")).toHaveText("3");
  await expect(page.locator("#inside")).toHaveText("drawn on the server");
  await page.locator("#double").click();
  await expect(page.locator("#count")).toHaveText("6");
  await expect(page.locator("#slow")).toHaveText("slow done");
});

test("a route that answers requests is a REST API serving JSON", async ({ request }) => {
  const listed = await request.get(app.url + "/v1/items");
  expect(listed.status()).toBe(200);
  expect(listed.headers()["content-type"]).toContain("application/json");
  expect(await listed.json()).toEqual([{ id: 1, name: "tea" }]);
  const made = await request.post(app.url + "/v1/items", { data: { name: "milk" } });
  expect(made.status()).toBe(201);
  expect(await made.json()).toEqual({ id: 2, name: "milk" });
  expect((await (await request.get(app.url + "/v1/items")).json()).map((i) => i.name)).toEqual(["tea", "milk"]);
  const refused = await request.post(app.url + "/v1/items", { data: {} });
  expect(refused.status()).toBe(400);
  expect((await refused.json()).message).toBe("name is needed");
  // A method it does not answer: said so, with those it does.
  const wrong = await request.delete(app.url + "/v1/items");
  expect(wrong.status()).toBe(405);
  expect(wrong.headers()["allow"]).toContain("POST");
});
