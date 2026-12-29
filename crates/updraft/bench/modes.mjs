// The CLI's other ways in and out, both CLIs: to stdout, from stdin, with no input, and `--cwd`.
//   node modes.mjs
import { execFileSync, spawnSync } from "node:child_process";
import { readFileSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const tailwind = join(here, "node_modules", "@tailwindcss", "cli", "dist", "index.mjs");
const updraft = join(JSON.parse(execFileSync("cargo", ["metadata", "--format-version", "1", "--no-deps"], { cwd: here, encoding: "utf8", maxBuffer: 1 << 28 })).target_directory, "release", process.platform === "win32" ? "updraft.exe" : "updraft");
const fixture = join(here, "fixtures", "basic");
const out = join(here, "out");

const run = (cmd, args, input) => spawnSync(cmd, args, { cwd: fixture, input, encoding: "utf8" });
const tw = (args, input) => run("node", [tailwind, ...args], input);
const up = (args, input) => run(updraft, args, input);
const css = readFileSync(join(fixture, "input.css"), "utf8");

let same = 0;
const modes = [
  ["stdout", ["-i", "input.css"], undefined, (r) => r.stdout],
  ["stdout -o -", ["-i", "input.css", "-o", "-"], undefined, (r) => r.stdout],
  ["stdin", ["-i", "-"], css, (r) => r.stdout],
  ["no input", [], undefined, (r) => r.stdout],
  ["--cwd", ["--cwd", "..", "-i", "basic/input.css"], undefined, (r) => r.stdout],
  ["--minify to stdout", ["-i", "input.css", "--minify"], undefined, (r) => r.stdout],
  ["--map to stdout", ["-i", "input.css", "--map"], undefined, (r) => r.stdout],
  ["stdin --map --minify", ["-i", "-", "--map", "--minify"], css, (r) => r.stdout],
  ["missing input", ["-i", "nope.css"], undefined, (r) => `exit ${r.status}`],
];
for (const [name, args, input, read] of modes) {
  const a = read(tw(args, input));
  const b = read(up(args, input));
  const ok = a === b;
  same += ok;
  console.log(`${ok ? "same     " : "DIFFERENT"}  ${name}${ok ? "" : `\n--- tailwind\n${a.slice(0, 400)}\n--- updraft\n${b.slice(0, 400)}`}`);
}
console.log(`\n${same} of ${modes.length} modes the same`);
