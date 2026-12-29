#!/usr/bin/env node
// The type-check gate CI runs: `tsc --noEmit` over the whole tree (the
// tsconfig the server writes), held to the error count in
// .github/coverage.json. A ratchet: the count may fall, never rise; when it
// falls, the gate says so and the baseline is lowered in the same change.
//
//   node scripts/typecheck-gate.mjs

import { spawnSync } from "node:child_process";
import { appendFileSync, existsSync, readFileSync } from "node:fs";

// TypeScript's own entry point, run by this Node: no shell, the same on every OS.
const run = spawnSync(process.execPath, ["e2e/node_modules/typescript/lib/tsc.js", "-p", ".", "--noEmit", "--pretty", "false"], {
  encoding: "utf8",
  maxBuffer: 1 << 28,
});
const errors = (run.stdout + run.stderr).split(/\r?\n/).filter((l) => /error TS\d+/.test(l));
// tsc exits 0 with no errors and 2 with some; anything else (not found, a
// broken tsconfig) is the gate not running, which is a failure, not a pass.
if (run.error || ![0, 2].includes(run.status ?? -1) || (run.status === 2 && errors.length === 0)) {
  console.error("::error::tsc did not run:", run.error?.message ?? "", (run.stderr || run.stdout).slice(0, 2000));
  process.exit(1);
}
const baseline = existsSync(".github/coverage.json") ? JSON.parse(readFileSync(".github/coverage.json", "utf8")).tsc : null;

const out = [`### Type check\n\n${errors.length} error(s)${baseline == null ? "" : `, baseline ${baseline}`}`];
let failed = false;
if (baseline != null && errors.length > baseline) {
  failed = true;
  out.push(`\n❌ ${errors.length - baseline} new type error(s):\n\n\`\`\`\n${errors.slice(0, 40).join("\n")}\n\`\`\``);
} else if (baseline != null && errors.length < baseline) {
  out.push(`\n✅ Fewer than the baseline: lower "tsc" to ${errors.length} in .github/coverage.json.`);
} else {
  out.push("\n✅");
}
console.log(out.join("\n"));
if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, out.join("\n") + "\n");
process.exit(failed ? 1 : 0);
