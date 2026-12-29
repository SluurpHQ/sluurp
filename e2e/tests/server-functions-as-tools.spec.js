import { expect, test } from "@playwright/test";
import { createServer } from "node:http";
import { SUPERUSER, boot, pluginFiles } from "../support/server.js";

/**
 * An app's "use server" functions given to the model as tools: described by their doc comment and their
 * parameters' types, run on the server as the person asking. A small OpenAI-compatible model stands in: it
 * calls the tool, then says what the tool answered.
 */

const PAGE = `"use client";
/** Doubles a number of apples. */
export async function double(n: number) {
  "use server";
  return { apples: n * 2 };
}
export default function Home() { return <main>Shop</main>; }
`;

let app, model, asked = [];
test.beforeAll(async () => {
  model = createServer((req, res) => {
    let body = "";
    req.on("data", (c) => (body += c));
    req.on("end", () => {
      const got = JSON.parse(body);
      asked.push(got);
      const last = got.messages[got.messages.length - 1];
      const message = last.role === "tool"
        ? { role: "assistant", content: `The tool said ${last.content}` }
        : { role: "assistant", content: null, tool_calls: [{ id: "c1", type: "function", function: { name: "double", arguments: '{"n": "21"}' } }] };
      res.setHeader("Content-Type", "application/json");
      res.end(JSON.stringify({ choices: [{ message }] }));
    });
  });
  await new Promise((ok) => model.listen(0, "127.0.0.1", ok));
  app = await boot({ files: { "routes/index.tsx": PAGE, ...pluginFiles("ai") } });
});
test.afterAll(async () => { await app?.stop(); model?.close(); });

test("the model calls a server function, and answers with what it returned", async ({ request }) => {
  const auth = await (await request.post(`${app.url}/api/collections/_superusers/auth-with-password`, { data: { identity: SUPERUSER.email, password: SUPERUSER.password } })).json();
  const headers = { Authorization: auth.token };
  const set = await request.put(`${app.url}/api/ai`, { headers, data: { provider: "openai", model: "stand-in", base_url: `http://127.0.0.1:${model.address().port}/v1`, api_key: "", effort: "", daily_per_person: 0 } });
  expect(set.ok(), await set.text()).toBe(true);

  const said = await request.post(`${app.url}/api/ai/chat`, { headers, data: { turns: [{ role: "user", text: "Double 21 apples" }], tools: [{ path: "routes/index.tsx", name: "double" }] } });
  expect(said.ok()).toBe(true);
  expect((await said.json()).text).toBe('The tool said {"apples":42}');

  const tool = asked[0].tools[0].function;
  expect(tool.name).toBe("double");
  expect(tool.description).toBe("Doubles a number of apples.");
  expect(tool.parameters).toEqual({ type: "object", properties: { n: { type: "number" } }, required: ["n"] });
});
