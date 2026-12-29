// Tailwind v4 itself on the same work as `cargo run --release --example bench`:
//   generate: every candidate of Tailwind's own tests to a stylesheet (a compiler made afresh each run, as a
//             first build; and again on a warm compiler, which Tailwind caches);
//   scan:     the classes in a folder of sources, with Tailwind's Rust scanner (@tailwindcss/oxide).
//
//   cd bench && npm install && node tailwind.mjs [sources]
import { readFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { compile } from "@tailwindcss/node";
import { Scanner } from "@tailwindcss/oxide";

const here = dirname(fileURLToPath(import.meta.url));
const data = JSON.parse(readFileSync(join(here, "..", "data", "tailwind-conformance.json"), "utf8"));
const candidates = [...new Set(data.cases.flatMap((c) => c.candidates))];
const median = (xs) => xs.sort((a, b) => a - b)[Math.floor(xs.length / 2)];
const css = `@import "tailwindcss/theme.css" layer(theme);\n@import "tailwindcss/utilities.css" layer(utilities);\n`;
const runs = 30;

let cold = [], warm = [], more = [], bytes = 0;
for (let i = 0; i < runs; i++) {
  const t = performance.now();
  const compiler = await compile(css, { base: here, onDependency: () => {} });
  const out = compiler.build(candidates);
  cold.push(performance.now() - t);
  bytes = out.length;
  const t2 = performance.now();
  compiler.build(candidates);
  warm.push(performance.now() - t2);
  // One class more, as after an edit: new to this compiler.
  const t3 = performance.now();
  compiler.build([...candidates, `mt-[${1000 + i}px]`]);
  more.push(performance.now() - t3);
}
console.log(`generate  ${candidates.length} candidates, from scratch  ${median(cold).toFixed(2)} ms (median of ${runs})  ${Math.round(bytes / 1024)} kB`);
console.log(`generate  the same again                 ${median(warm).toFixed(3)} ms`);
console.log(`generate  one class more                 ${median(more).toFixed(2)} ms`);

const dir = resolve(process.argv[2] ?? join(here, "..", "..", "..", "client", "kit"));
let scans = [], found = 0;
for (let i = 0; i < runs; i++) {
  const t = performance.now();
  const scanner = new Scanner({ sources: [{ base: dir, pattern: "**/*.{ts,tsx,js,jsx,html}", negated: false }] });
  found = scanner.scan().length;
  scans.push(performance.now() - t);
}
console.log(`scan      ${dir}  ${median(scans).toFixed(2)} ms (median of ${runs}, reading files included)  ${found} candidates`);
