// Tailwind's CLI and updraft on the same projects (`fixtures/<name>/input.css` and its sources): the same bytes, or
// where they part. `node compare.mjs [name] [--diff]`; build first with `cargo build --release --bin updraft`.
// A fixture's `flags` file holds more options; `MAPFILE` in it is a source map file next to the output.
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readdirSync, readFileSync, rmSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const tailwind = join(here, "node_modules", "@tailwindcss", "cli", "dist", "index.mjs");
const updraft = join(JSON.parse(execFileSync("cargo", ["metadata", "--format-version", "1", "--no-deps"], { cwd: here, encoding: "utf8", maxBuffer: 1 << 28 })).target_directory, "release", process.platform === "win32" ? "updraft.exe" : "updraft");
const out = join(here, "out");
for (const tool of ["tailwind", "updraft"]) mkdirSync(join(out, tool), { recursive: true });

const only = process.argv.slice(2).find((a) => !a.startsWith("--"));
const showDiff = process.argv.includes("--diff");
const sha = (file) => (existsSync(file) ? createHash("sha256").update(readFileSync(file)).digest("hex") : "missing");
const fixtures = readdirSync(join(here, "fixtures")).filter((n) => !only || n === only);

let same = 0;
for (const name of fixtures) {
  const dir = join(here, "fixtures", name);
  const flags = existsSync(join(dir, "flags")) ? readFileSync(join(dir, "flags"), "utf8").trim().split(/\s+/) : [];
  const files = (tool) => ({ css: join(out, tool, `${name}.css`), map: join(out, tool, `${name}.map`) });
  const args = (tool) => ["-i", join(dir, "input.css"), "-o", files(tool).css, "--cwd", dir, ...flags.map((f) => (f === "MAPFILE" ? files(tool).map : f))];
  for (const tool of ["tailwind", "updraft"]) for (const f of Object.values(files(tool))) rmSync(f, { force: true });
  execFileSync("node", [tailwind, ...args("tailwind")], { stdio: "ignore" });
  execFileSync(updraft, [...args("updraft"), "--silent"], { stdio: "inherit" });
  const pairs = [["css", files("tailwind").css, files("updraft").css]];
  if (flags.includes("MAPFILE")) pairs.push(["map", files("tailwind").map, files("updraft").map]);
  const ok = pairs.every(([, a, b]) => sha(a) === sha(b));
  same += ok;
  console.log(`${ok ? "same     " : "DIFFERENT"}  ${name}  ${sha(files("tailwind").css).slice(0, 12)}`);
  if (!ok && showDiff) {
    for (const [kind, a, b] of pairs) {
      if (sha(a) === sha(b)) continue;
      console.log(`--- ${kind}`);
      try {
        execFileSync("git", ["diff", "--no-index", "--no-color", "-U1", a, b], { stdio: "inherit" });
      } catch {}
    }
  }
}
console.log(`\n${same} of ${fixtures.length} byte for byte`);
process.exit(same === fixtures.length ? 0 : 1);
