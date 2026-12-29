// Run a dev server on the Bun host, from a copy.
//
// Windows keeps a running executable (and a loaded addon) locked, so a dev
// server started from the build's own files makes every later `cargo build`
// fail with "Access is denied" until it is stopped. This builds the core as
// the addon, once, in the one shared target directory, compiles the Bun host
// around it, and runs a copy of both, one folder per port.
//
// Node rather than a shell script: the preview pane runs `bash` under WSL,
// where a Windows .exe will not execute at all.
//
//   node scripts/dev-server.mjs 8092 [--public DIR] [--release]
//
// Bun takes requests on the port given; the core listens on that port + 1000.
// A debug build, by default: the kit and the admin are read from disk, so an
// edit to them shows on reload, as an app's files do. `--release` builds what
// ships, with those files compiled in — for measuring speed.

import { spawn, spawnSync } from "node:child_process";
import { copyFileSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const [port, ...given] = process.argv.slice(2);
const debug = !given.includes("--release");
const rest = given.filter((a) => a !== "--release");
const profile = debug ? "debug" : "release";
const windows = process.platform === "win32";
if (!port) {
  console.error("usage: node scripts/dev-server.mjs PORT [--public DIR]");
  process.exit(2);
}

const run = (cmd, args, cwd, env = process.env) => {
  const done = spawnSync(cmd, args, { cwd, env, stdio: "inherit", shell: windows });
  if (done.status !== 0) process.exit(done.status ?? 1);
};

// Where Cargo builds, as it says: one folder shared by every crate when a .cargo/config.toml above names it.
const target = JSON.parse(spawnSync("cargo", ["metadata", "--format-version", "1", "--no-deps"], { cwd: root, encoding: "utf8", maxBuffer: 1 << 28, shell: windows }).stdout).target_directory;
run("cargo", ["build", "--quiet", ...(debug ? [] : ["--release"])], join(root, "host", "addon"));

// One folder per port, so two servers do not lock each other's copy either.
const folder = join(target, "run", port);
mkdirSync(folder, { recursive: true });
const exe = join(folder, windows ? "sluurp.exe" : "sluurp");
// The release's admin, built into the executable: `--release` builds it (scripts/build-admin.ts); a debug build
// serves the admin from its source tree, and needs only that there is a list of its files, empty.
const adminFiles = join(root, "host", "admin-dist", "files.ts");
if (!debug) run("bun", ["scripts/build-admin.ts"], root);
else if (!existsSync(adminFiles)) {
  mkdirSync(dirname(adminFiles), { recursive: true });
  writeFileSync(adminFiles, "// No admin built into a debug build: it is served from admin/.\nexport const files: Record<string, string> = {};\n");
}
// Twist's sources, embedded (this copy is given SLUURP_TWIST, so it reads them from beside).
run("bun", ["scripts/embed-twist.ts"], root);
run("bun", ["build", "--compile", "--compile-autoload-tsconfig", "--compile-autoload-package-json", "main.ts", "runtime/script-worker.ts", "--outfile", exe], join(root, "host"));
const addon = windows ? "sluurp_addon.dll" : process.platform === "darwin" ? "libsluurp_addon.dylib" : "libsluurp_addon.so";
copyFileSync(join(target, profile, addon), join(folder, "sluurp.node"));

// The sealed plugins' keys this machine holds (as e2e servers get them, e2e/support/server.js in an app): a dev data
// folder is a server of its own, never granted, so without them it cannot open Board, Pages and the rest.
const keys = process.env.E2E_PLUGIN_KEYS ?? join(homedir(), ".sluurp-plus", "plugin-keys.json");
if (existsSync(keys)) {
  const file = join(folder, "plugin-keys.json");
  writeFileSync(file, JSON.stringify({ settings: { "plugin-keys": readFileSync(keys, "utf8") } }));
  const held = spawnSync(exe, ["import", file], { cwd: root, encoding: "utf8" });
  rmSync(file);
  if (held.status !== 0) console.error(`the plugin keys were not taken in: ${held.stderr.trim()}`);
}

const child = spawn(exe, ["serve", "--addr", `127.0.0.1:${Number(port) + 1000}`, "--front", port, ...rest], {
  cwd: root,
  stdio: "inherit",
  // Features still being refined: on here, off on a deployed server.
  // (Twist, beside Sluurp: a compiled host has no source tree to find it from.)
  env: { SLUURP_PREVIEW: "sites,motion", SLUURP_TWIST: join(root, "..", "twist"), ...process.env },
});
for (const signal of ["SIGINT", "SIGTERM"]) {
  process.on(signal, () => child.kill(signal));
}
child.on("exit", (code) => process.exit(code ?? 0));
