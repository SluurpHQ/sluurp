import { expect, test } from "@playwright/test";
import { SUPERUSER, boot } from "../support/server.js";

/** A server function's arguments checked against its parameters' types before its body runs. */

const PAGE = `type Size = "s" | "m";
interface Order { item: string; size: Size; count: number; note?: string }
export async function order(o: Order, when?: Date) {
  "use server";
  return { total: o.count * 2, size: o.size, year: when ? when.getUTCFullYear() : null };
}
export default function Home() { return <main>Shop</main>; }
`;

let app;
test.beforeAll(async () => { app = await boot({ files: { "routes/index.tsx": PAGE } }); });
test.afterAll(async () => app?.stop());

const call = (request, args) => request.post(`${app.url}/api/rpc`, { data: { path: "routes/index.tsx", name: "order", args } });

test("right arguments run it; wrong ones are answered 400, saying which part", async ({ request }) => {
  const ok = await call(request, [{ item: "tea", size: "m", count: "3" }, "2026-05-01T00:00:00Z"]);
  expect(ok.status()).toBe(200);
  expect(await ok.json()).toEqual({ total: 6, size: "m", year: 2026 });

  const wrong = await call(request, [{ item: "tea", size: "xl", count: 1 }]);
  expect(wrong.status()).toBe(400);
  const said = await wrong.json();
  expect(said.message).toContain("o.size should be \"s\" or \"m\"");

  const missing = await call(request, [{ size: "s", count: 1 }]);
  expect(missing.status()).toBe(400);
  expect((await missing.json()).message).toContain("o.item should be text, not nothing");

  expect((await call(request, [])).status()).toBe(400);
});

test("each is at its own address, its arguments by name, and in the API's description", async ({ request }) => {
  const named = await request.post(`${app.url}/api/rpc/routes/index.tsx/order`, { data: { o: { item: "tea", size: "s", count: 2 } } });
  expect(named.status()).toBe(200);
  expect(await named.json()).toEqual({ total: 4, size: "s", year: null });
  expect((await request.post(`${app.url}/api/rpc/routes/index.tsx/order`, { data: { o: { item: "tea", size: "xl", count: 2 } } })).status()).toBe(400);

  const auth = await (await request.post(`${app.url}/api/collections/_superusers/auth-with-password`, { data: { identity: SUPERUSER.email, password: SUPERUSER.password } })).json();
  const doc = await (await request.get(`${app.url}/api/openapi.json`, { headers: { Authorization: auth.token } })).json();
  const op = doc.paths["/api/rpc/routes/index.tsx/order"]?.post;
  expect(op).toBeTruthy();
  const body = op.requestBody.content["application/json"].schema;
  expect(body.required).toEqual(["o"]);
  expect(body.properties.o.properties.size).toEqual({ enum: ["s", "m"] });
  expect(body.properties.when).toEqual({ type: "string", format: "date-time" });
});
