import { expect, test } from "@playwright/test";
import { boot } from "../support/server.js";

/**
 * sluurp-nav: a page reached by a click brings its own stylesheets, loaded before its content is shown, so it is never
 * seen unstyled.
 */

const page = (title, css, body) => `<!doctype html><html><head><title>${title}</title>${css ? `<link rel="stylesheet" href="/${css}">` : ""}
<script type="module" src="/sluurp-nav.js"></script></head>
<body sluurp-nav><main sluurp-partial="page">${body}</main></body></html>`;

let app;
test.beforeAll(async () => {
  app = await boot({
    files: {
      "index.html": page("Home", "", `<a id="go" href="/other.html">Other</a>`),
      "other.html": page("Other", "other.css", `<p id="styled">Styled</p>`),
      "other.css": ".x {} #styled { color: rgb(255, 0, 0); }",
    },
  });
});
test.afterAll(async () => app?.stop());

test("a page navigated to is styled by its own stylesheet as it appears", async ({ page: p }) => {
  await p.goto(app.url);
  // The colour the content has the moment it is put in the page.
  await p.evaluate(() => {
    new MutationObserver(() => {
      const el = document.getElementById("styled");
      if (el && !globalThis.firstColour) globalThis.firstColour = getComputedStyle(el).color;
    }).observe(document.body, { childList: true, subtree: true });
  });
  await p.locator("#go").click();
  await expect(p.locator("#styled")).toBeVisible();
  expect(await p.evaluate(() => globalThis.firstColour)).toBe("rgb(255, 0, 0)");
  // Still the page it was, swapped in place.
  expect(await p.evaluate(() => performance.getEntriesByType("navigation").length)).toBe(1);
});
