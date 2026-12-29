/**
 * `cn` (`client/sluurp-cn.js`) on classes its table does not know, where the
 * group is worked out from the name. The table is the server's
 * `/_/tw-groups.js`; here it is empty, so every answer is the guess.
 *
 *     node --test tests/client/*.test.ts
 */
import { test } from "node:test";
import assert from "node:assert/strict";
import { registerHooks } from "node:module";

// The one import cn has is a URL the server answers; in Node it is an empty table.
registerHooks({
  resolve(specifier, context, next) {
    if (specifier === "/_/tw-groups.js") {
      return { url: "data:text/javascript,export const GROUPS = {};", shortCircuit: true };
    }
    return next(specifier, context);
  },
});
const { cn } = await import("../../client/sluurp-cn.js");

test("a bracketed colour replaces a named one, and the other way round", () => {
  assert.equal(cn("bg-transparent", "bg-[color:var(--x)]"), "bg-[color:var(--x)]");
  assert.equal(cn("bg-white", "bg-[var(--x)]"), "bg-[var(--x)]");
  assert.equal(cn("bg-[var(--x)]", "bg-transparent"), "bg-transparent");
  assert.equal(cn("text-white", "text-[var(--c)]"), "text-[var(--c)]");
  assert.equal(cn("border-white", "border-[var(--c)]"), "border-[var(--c)]");
  assert.equal(cn("hover:bg-white", "hover:bg-[#fff]"), "hover:bg-[#fff]");
});

test("a size is not a colour, whatever the family", () => {
  assert.equal(cn("text-sm", "text-[length:var(--f)]"), "text-[length:var(--f)]");
  assert.equal(cn("text-sm", "text-[var(--c)]"), "text-sm text-[var(--c)]");
  assert.equal(cn("text-[length:var(--f)]", "text-white"), "text-[length:var(--f)] text-white");
  assert.equal(cn("bg-white", "bg-[image:var(--i)]"), "bg-white bg-[image:var(--i)]");
  assert.equal(cn("bg-[url(/a.png)]", "bg-[image:var(--i)]"), "bg-[image:var(--i)]");
});

test("a name that could mean two things is left alone", () => {
  assert.equal(cn("text-primary", "text-lead"), "text-primary text-lead");
  assert.equal(cn("bg-muted", "bg-[var(--x)]"), "bg-muted bg-[var(--x)]");
});
