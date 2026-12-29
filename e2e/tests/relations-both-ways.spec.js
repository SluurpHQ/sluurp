import { expect, test } from "@playwright/test";
import { boot, reactPackage } from "../support/server.js";

/**
 * A relation the other way: a post's comments (`comments_via_post`),
 * embedded with their own order and limit, filtered on, and kept current in
 * a synced list when a comment is added.
 */

const OPEN = { list: "", view: "", create: "", update: "", delete: "" };
let app;
test.beforeAll(async () => {
  app = await boot({
    install: true,
    seed: {
      collections: [
        { name: "posts", schema: [{ name: "title", type: "text" }], rules: OPEN },
        {
          name: "comments",
          schema: [{ name: "post", type: "relation", relation: "posts" }, { name: "author", type: "text" }, { name: "n", type: "number" }],
          rules: OPEN,
        },
      ],
      records: {
        posts: [{ id: "post0000000001", title: "One" }, { id: "post0000000002", title: "Two" }],
        comments: [
          { id: "comm0000000001", post: "post0000000001", author: "ann", n: 1 },
          { id: "comm0000000002", post: "post0000000001", author: "bob", n: 2 },
          { id: "comm0000000003", post: "post0000000001", author: "cid", n: 3 },
          { id: "comm0000000004", post: "post0000000002", author: "bob", n: 4 },
        ],
      },
    },
    files: {
      "index.html": `<!doctype html><html><body><p id="out">…</p>
<script type="module" src="/main.ts"></script></body></html>`,
      "main.ts": `import { Sluurp } from "@sluurp/client";
import { live } from "@sluurp/client/sync";
import { effect } from "@sluurp/twist/signals";
const posts = live(new Sluurp().collection("posts"), { sort: "title", expand: { comments_via_post: { sort: "-n", limit: 2 } } });
effect(() => { document.getElementById("out").textContent = posts().map((p) => p.title + ": " + (p.expand?.comments_via_post ?? []).map((c) => c.author).join(" ")).join(" | "); });
`,
      "package.json": reactPackage(),
    },
  });
});
test.afterAll(async () => app?.stop());

test("a post's comments are embedded, newest two each, and kept current", async ({ page, request }) => {
  await page.goto(app.url);
  await expect(page.locator("#out")).toHaveText("One: cid bob | Two: bob");
  const res = await request.post(`${app.url}/api/collections/comments/records`, { data: { post: "post0000000002", author: "dee", n: 9 } });
  expect(res.ok()).toBeTruthy();
  await expect(page.locator("#out")).toHaveText("One: cid bob | Two: dee bob");
  // Moved to the other post: gone from one, and in the other once it ranks there.
  await request.patch(`${app.url}/api/collections/comments/records/comm0000000003`, { data: { post: "post0000000002" } });
  await expect(page.locator("#out")).toHaveText("One: bob ann | Two: dee bob");
  await request.patch(`${app.url}/api/collections/comments/records/comm0000000003`, { data: { n: 7 } });
  await expect(page.locator("#out")).toHaveText("One: bob ann | Two: dee cid");
});

test("the object form over the API, and a filter on the records pointing back", async ({ request }) => {
  const expand = JSON.stringify({ comments_via_post: { filter: 'author = "bob"' } });
  const list = await (await request.get(`${app.url}/api/collections/posts/records`, { params: { sort: "title", expand } })).json();
  expect(list.items.map((p) => p.expand.comments_via_post.map((c) => c.author))).toEqual([["bob"], ["bob"]]);
  const withAnn = await (await request.get(`${app.url}/api/collections/posts/records`, { params: { filter: 'comments_via_post.author = "ann"' } })).json();
  expect(withAnn.items.map((p) => p.title)).toEqual(["One"]);
  const bad = await request.get(`${app.url}/api/collections/posts/records`, { params: { expand: "nothing_via_post" } });
  expect(bad.status()).toBe(400);
});
