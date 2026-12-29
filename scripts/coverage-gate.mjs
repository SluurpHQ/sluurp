#!/usr/bin/env node
// The coverage gate CI runs on every push and pull request.
//
//   node scripts/coverage-gate.mjs rust.lcov [--base origin/main]
//
// Two checks, from one lcov file:
//
// - Total line coverage may not fall more than 0.1 point below the baseline
//   in .github/coverage.json. It is a ratchet: when coverage rises, the gate
//   says so, and the baseline is raised in the same pull request.
// - With --base, the lines a pull request adds or changes under src/ must be
//   at least 80% covered: new code comes with its tests, whatever the total.
//
// Writes a summary to $GITHUB_STEP_SUMMARY when there is one.

import { execFileSync } from "node:child_process";
import { appendFileSync, existsSync, readFileSync } from "node:fs";
import { relative, resolve } from "node:path";

const NEW_CODE_MINIMUM = 80;
const SLACK = 0.1;

const args = process.argv.slice(2);
const lcovPath = args.find((a) => !a.startsWith("--"));
const base = args.includes("--base") ? args[args.indexOf("--base") + 1] : null;
if (!lcovPath) {
  console.error("usage: coverage-gate.mjs FILE.lcov [--base REF]");
  process.exit(2);
}

// file → line → hits
const covered = new Map();
let file = null;
for (const line of readFileSync(lcovPath, "utf8").split(/\r?\n/)) {
  if (line.startsWith("SF:")) {
    file = relative(process.cwd(), resolve(line.slice(3))).replaceAll("\\", "/");
    if (!covered.has(file)) covered.set(file, new Map());
  } else if (line.startsWith("DA:") && file) {
    const [n, hits] = line.slice(3).split(",");
    const lines = covered.get(file);
    lines.set(Number(n), Math.max(lines.get(Number(n)) ?? 0, Number(hits)));
  } else if (line === "end_of_record") {
    file = null;
  }
}

let found = 0;
let hit = 0;
for (const lines of covered.values()) {
  for (const hits of lines.values()) {
    found++;
    if (hits > 0) hit++;
  }
}
const total = found ? (100 * hit) / found : 0;
const out = [];
const say = (s) => {
  console.log(s);
  out.push(s);
};
let failed = false;

say(`### Coverage\n\nRust lines: **${total.toFixed(2)}%** (${hit} of ${found})`);

const baselineFile = ".github/coverage.json";
const baseline = existsSync(baselineFile) ? JSON.parse(readFileSync(baselineFile, "utf8")).rust : null;
if (baseline == null) {
  say(`\nNo baseline yet: add \`{ "rust": ${total.toFixed(2)} }\` to ${baselineFile}.`);
} else if (total < baseline - SLACK) {
  say(`\n❌ Below the baseline of ${baseline}%: add tests for what lost coverage.`);
  failed = true;
} else if (total > baseline + 0.5) {
  say(`\n✅ Above the baseline of ${baseline}%: raise it to ${total.toFixed(2)} in ${baselineFile}.`);
} else {
  say(`\n✅ At the baseline of ${baseline}%.`);
}

if (base) {
  // Lines added or changed under src/, from the diff against the base.
  const diff = execFileSync("git", ["diff", "--unified=0", `${base}...HEAD`, "--", "src"], { encoding: "utf8", maxBuffer: 1 << 28 });
  const changed = new Map();
  let at = null;
  for (const line of diff.split("\n")) {
    if (line.startsWith("+++ ")) {
      at = line.startsWith("+++ b/") ? line.slice(6) : null;
    } else if (line.startsWith("@@") && at) {
      const m = line.match(/\+(\d+)(?:,(\d+))?/);
      if (!m) continue;
      const start = Number(m[1]);
      const count = m[2] === undefined ? 1 : Number(m[2]);
      if (!changed.has(at)) changed.set(at, []);
      for (let n = start; n < start + count; n++) changed.get(at).push(n);
    }
  }
  // Only lines coverage knows as code count: comments and blank lines are neither.
  let newFound = 0;
  let newHit = 0;
  const misses = [];
  for (const [path, lines] of changed) {
    const known = covered.get(path);
    if (!known) continue;
    const missed = [];
    for (const n of lines) {
      if (!known.has(n)) continue;
      newFound++;
      if (known.get(n) > 0) newHit++;
      else missed.push(n);
    }
    if (missed.length) misses.push(`${path}: ${missed.length} line(s), from ${missed[0]}`);
  }
  if (newFound === 0) {
    say(`\nNew code: no measurable lines changed under src/.`);
  } else {
    const pct = (100 * newHit) / newFound;
    const ok = pct >= NEW_CODE_MINIMUM;
    say(`\nNew code: **${pct.toFixed(1)}%** of ${newFound} changed lines covered (minimum ${NEW_CODE_MINIMUM}%) ${ok ? "✅" : "❌"}`);
    if (!ok) {
      failed = true;
      say("\nUncovered changes:\n\n" + misses.slice(0, 30).map((m) => `- ${m}`).join("\n"));
    }
  }
}

if (process.env.GITHUB_STEP_SUMMARY) appendFileSync(process.env.GITHUB_STEP_SUMMARY, out.join("\n") + "\n");
process.exit(failed ? 1 : 0);
