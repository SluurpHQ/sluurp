// Both CLIs on real projects: `node real.mjs <folder> [more folders…] [--minify]`, each scanned as the working folder
// with `@import "tailwindcss";` (or the folder's own stylesheet with `--input path/in/folder.css`).
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { basename, dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const tailwind = join(here, "node_modules", "@tailwindcss", "cli", "dist", "index.mjs");
const updraft = join(JSON.parse(execFileSync("cargo", ["metadata", "--format-version", "1", "--no-deps"], { cwd: here, encoding: "utf8", maxBuffer: 1 << 28 })).target_directory, "release", process.platform === "win32" ? "updraft.exe" : "updraft");
const out = join(here, "out", "real");
mkdirSync(out, { recursive: true });
const args = process.argv.slice(2);
const flags = args.filter((a) => a === "--minify" || a === "--optimize");
const inputAt = args.indexOf("--input");
const ownInput = inputAt >= 0 ? args[inputAt + 1] : null;
const folders = args.filter((a, i) => !a.startsWith("--") && (inputAt < 0 || i !== inputAt + 1));
const sha = (f) => createHash("sha256").update(readFileSync(f)).digest("hex").slice(0, 12);

const input = join(out, "input.css");
writeFileSync(input, '@import "tailwindcss";\n');
let same = 0;
for (const folder of folders) {
  const cwd = resolve(folder);
  const name = basename(cwd);
  const i = ownInput ? resolve(cwd, ownInput) : input;
  const theirs = join(out, `${name}.tailwind.css`);
  const ours = join(out, `${name}.updraft.css`);
  let t0 = performance.now();
  execFileSync("node", [tailwind, "-i", i, "-o", theirs, "--cwd", cwd, ...flags], { stdio: "ignore" });
  let t1 = performance.now();
  execFileSync(updraft, ["-i", i, "-o", ours, "--cwd", cwd, "--silent", ...flags], { stdio: "inherit" });
  let t2 = performance.now();
  const ok = sha(ours) === sha(theirs);
  same += ok;
  console.log(`${ok ? "same     " : "DIFFERENT"}  ${name}  ${readFileSync(theirs).length} bytes  tailwind ${Math.round(t1 - t0)}ms, updraft ${Math.round(t2 - t1)}ms`);
}
console.log(`\n${same} of ${folders.length} the same`);
