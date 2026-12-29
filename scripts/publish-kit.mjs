// Publishes the kit's sources to SluurpHQ/kit (checked out beside this repo, ../sluurp-kit), tagged with the
// version: the components as client/kit has them, and registry.json from the binary. Stories stay here.
// Usage: node scripts/publish-kit.mjs [--push]
import { execFileSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
const out = resolve(root, "..", "sluurp-kit");
const bin = join(JSON.parse(execFileSync("cargo", ["metadata", "--format-version", "1", "--no-deps"], { cwd: root, encoding: "utf8", maxBuffer: 1 << 28 })).target_directory, "debug", process.platform === "win32" ? "sluurp.exe" : "sluurp");
if (!existsSync(join(out, ".git"))) throw new Error(`clone SluurpHQ/kit to ${out} first`);

const registry = JSON.parse(execFileSync(bin, ["add", "kit/registry.json"], { encoding: "utf8" }));
const dir = join(out, "kit");
rmSync(dir, { recursive: true, force: true });
mkdirSync(dir, { recursive: true });
for (const { file } of Object.values(registry.components)) copyFileSync(join(root, "client", "kit", file), join(dir, file));
writeFileSync(join(out, "registry.json"), JSON.stringify(registry, null, 2) + "\n");
console.log(`${Object.keys(registry.components).length} components, version ${registry.version}`);

const git = (...args) => execFileSync("git", ["-C", out, ...args], { encoding: "utf8" }).trim();
git("add", "-A");
if (git("status", "--porcelain")) git("commit", "-q", "-m", `Kit ${registry.version}`);
const tag = `v${registry.version}`;
if (!git("tag", "--list", tag)) git("tag", tag);
else git("tag", "-f", tag);
if (process.argv.includes("--push")) {
  git("push", "-q", "origin", "HEAD");
  git("push", "-q", "-f", "origin", tag);
  console.log(`pushed ${tag}`);
}
