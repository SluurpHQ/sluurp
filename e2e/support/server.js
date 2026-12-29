import { spawn, spawnSync } from "node:child_process";
import { mkdtempSync, mkdirSync, rmSync, writeFileSync, existsSync, readdirSync, readFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const here = fileURLToPath(new URL(".", import.meta.url));
export const REPO = resolve(here, "..", "..");

const EXE = process.platform === "win32" ? "sluurp.exe" : "sluurp";

/** Whether `port` can be listened on here now. */
const free = (port) =>
  new Promise((done) => {
    const s = createServer().once("error", () => done(false));
    s.listen(port, "127.0.0.1", () => s.close(() => done(true)));
  });

/**
 * A swarm test's base port: it and the next ten (cluster addresses), base + 100 on, and base + 2000 on (web) all free
 * now. Picked at random below Windows' ephemeral range and checked, so tests running at once never share one.
 */
export async function swarmPort() {
  for (;;) {
    const base = 15000 + Math.floor(Math.random() * 2400) * 10;
    const ports = [0, 100, 2000].flatMap((at) => Array.from({ length: 10 }, (_, i) => base + at + i));
    if ((await Promise.all(ports.map(free))).every(Boolean)) return base;
  }
}

/**
 * Sluurp as people run it: Bun around the core (`bun host/build.ts`), which
 * runs server code. The core's own binary cannot.
 */
export function binary() {
  if (process.env.SLUURP_BIN) return process.env.SLUURP_BIN;
  const host = join(REPO, "host", "dist", EXE);
  if (existsSync(host)) return host;
  throw new Error(
    `No sluurp binary. Run \`bun host/build.ts\` in ${REPO} first, or set SLUURP_BIN.`,
  );
}

/** Run a CLI subcommand against a data directory, failing loudly. */
export function cli(dataDir, args) {
  const done = spawnSync(binary(), ["--dir", dataDir, ...args], {
    cwd: REPO,
    encoding: "utf8",
  });
  if (done.status !== 0) {
    throw new Error(
      `sluurp ${args.join(" ")} exited ${done.status}\n${done.stdout}\n${done.stderr}`,
    );
  }
  return done.stdout;
}

export const SUPERUSER = {
  email: "admin@example.test",
  password: "a-test-password",
};

/**
 * Start a server for an app (`--public`), on a throwaway data directory with
 * a superuser, so a test run cannot disturb whatever the developer has open.
 */
// E2E_HOT=1 runs every server as development does, hot reload on: the
// libraries pre-bundled, modules at content addresses.
const HOT = process.env.E2E_HOT === "1";

export async function start({ app, bundle = false, hot = HOT } = {}) {
  if (!app) throw new Error("start({ app }): which app to serve");
  const dataDir = mkdtempSync(join(tmpdir(), "sluurp-e2e-"));
  cli(dataDir, ["superuser", SUPERUSER.email, SUPERUSER.password]);

  const args = [
    "--dir", dataDir,
    "serve",
    "--addr", "127.0.0.1:0",
    "--public", app,
    // Hot reload watches the source tree and is not what these tests are
    // about; leaving it on adds a file watcher and an SSE stream per page.
    // On for those that are: what development serves (see dev-reload.spec.js).
    ...(hot ? [] : ["--no-hot-reload"]),
  ];
  const { child, url } = await listen(args, 30000, bundle ? { SLUURP_BUNDLE: "1" } : {});

  return {
    url,
    dataDir,
    cli: (args_) => cli(dataDir, args_),
    async stop() {
      child.kill();
      // Windows holds the SQLite file until the process is really gone, so
      // removing the directory before then fails with EBUSY.
      //
      // Not unref'd: in the runner's own process the child is the last thing
      // keeping the event loop alive at teardown, and unref'ing it let Node
      // exit — code 0, no summary, no report — while this was still waiting.
      await new Promise((r) => (child.exitCode === null ? child.once("exit", r) : r()));
      try {
        rmSync(dataDir, { recursive: true, force: true });
      } catch {
        // A leftover temp directory is not worth failing a test run over.
      }
    },
  };
}

/**
 * Start `sluurp` on port 0 and resolve once it says where it is listening.
 *
 * The operating system picks the port as the server binds it. Asking for a
 * free port first and handing it over was a race under a full parallel run:
 * between the probe letting go and the server binding, another worker's
 * server — or one of the browsers' own outgoing sockets, drawn from the same
 * range — could take it. The server then exited on the bind, and the poll
 * waiting for it ran until the test timed out, or got its answer from
 * somebody else's server.
 */
function listen(args, timeout = 30000, env = {}) {
  // Not bundled for production by default, though these servers run without
  // hot reload: each would spend a couple of seconds of CPU on it at start,
  // across every worker. The bundle has tests of its own (bundle.spec.js).
  const child = spawn(binary(), args, { cwd: REPO, stdio: ["ignore", "pipe", "pipe"], env: { SLUURP_PREVIEW: "sites,motion", ...process.env, SLUURP_BUNDLE: "0", ...env } });
  let log = "";
  const heard = (d) => (log += d);
  child.stdout.on("data", heard);
  child.stderr.on("data", heard);
  // E2E_LOG=1: what the servers say, as they say it.
  if (process.env.E2E_LOG) for (const s of [child.stdout, child.stderr]) s.on("data", (d) => process.stderr.write(d));
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => {
      child.kill();
      reject(new Error(`sluurp did not start within ${timeout}ms\n${log}`));
    }, timeout);
    const bound = () => {
      // Logged once Bun, in front, listens: the core's banner comes before it is ready.
      const port = /Bun in front on http:\/\/(?:127\.0\.0\.1|localhost):(\d+)/.exec(log)?.[1];
      const found = port && [null, `http://127.0.0.1:${port}`];
      if (!found) return;
      clearTimeout(timer);
      child.stdout.off("data", bound);
      child.stderr.off("data", bound);
      resolve({ child, url: found[1], log: () => log });
    };
    child.stdout.on("data", bound);
    child.stderr.on("data", bound);
    child.on("exit", (code) => {
      clearTimeout(timer);
      if (code !== 0 && code !== null) console.error(`sluurp exited ${code}\n${log}`);
      reject(new Error(`sluurp exited ${code} before listening\n${log}`));
    });
  });
}

/**
 * Boot an isolated instance with an app and a seed the test supplies.
 *
 * This is the honest way to test a behaviour that depends on data: rather than
 * asserting against whatever the shared fixture happens to contain, a test
 * declares the world it needs and gets a server containing exactly that and
 * nothing else. Its own port, its own database, its own directory of files —
 * so it cannot be affected by, or affect, anything else in the run.
 *
 *     const app = await boot({
 *       seed: { collections: [{ name: "items", schema: [...] }] },
 *       files: { "index.html": "<!doctype html>…" },
 *     });
 *     await page.goto(app.url);
 */
/**
 * Plugins from the plugins' repositories beside this one, as `boot`'s files: `plugins/<name>/…`. A Pro plugin's
 * source is in sluurp-plugins-pro (the public repository has only what describes it).
 */
export function pluginFiles(...names) {
  const out = {};
  for (const name of names) {
    const pro = join(REPO, "..", "sluurp-plugins-pro", name);
    const root = existsSync(join(pro, "plugin.json")) ? pro : join(REPO, "..", "sluurp-plugins", name);
    for (const file of readdirSync(root, { recursive: true, withFileTypes: true })) {
      if (!file.isFile()) continue;
      const path = join(file.parentPath, file.name);
      out[`plugins/${name}/${path.slice(root.length + 1).replace(/\\/g, "/")}`] = readFileSync(path);
    }
  }
  return out;
}

/**
 * A React app's package.json for `boot({ install: true })`: React. Sluurp's client comes with the binary under test,
 * as every app's does. `more` adds others.
 */
export function reactPackage(more = {}) {
  return JSON.stringify({
    name: "app",
    private: true,
    dependencies: {
      react: "^19.1.0",
      "react-dom": "^19.1.0",
      ...more,
    },
  });
}

export async function boot({ seed, files = {}, superuser = SUPERUSER, hot = HOT, serveArgs = [], install = false } = {}) {
  const root = mkdtempSync(join(tmpdir(), "sluurp-app-"));
  const dataDir = join(root, "data");
  const appDir = join(root, "app");
  mkdirSync(dataDir);
  mkdirSync(appDir);

  for (const [name, contents] of Object.entries(files)) {
    const target = join(appDir, name);
    mkdirSync(dirname(target), { recursive: true });
    writeFileSync(target, contents);
  }

  // The app's packages (its package.json's), before it is served: `install: true`.
  if (install) {
    const done = spawnSync("bun", ["install"], { cwd: appDir, encoding: "utf8", shell: process.platform === "win32" });
    if (done.status !== 0) throw new Error(`bun install in the app failed\n${done.stdout}\n${done.stderr}`);
  }
  cli(dataDir, ["superuser", superuser.email, superuser.password]);
  if (seed) {
    const seedFile = join(root, "seed.json");
    writeFileSync(seedFile, typeof seed === "string" ? seed : JSON.stringify(seed, null, 2));
    cli(dataDir, ["import", seedFile]);
  }

  const { child, url, log } = await listen(
    // Hot reload only for the tests about it: a watcher and a stream per page otherwise.
    ["--dir", dataDir, "serve", "--addr", "127.0.0.1:0", "--public", appDir, ...(hot ? [] : ["--no-hot-reload"]), ...serveArgs],
  );
  const port = Number(new URL(url).port);

  return {
    url,
    port,
    dataDir,
    appDir,
    superuser,
    log,
    cli: (args) => cli(dataDir, args),
    /** Sign in and return an Authorization header for that caller. */
    async auth(request, who, collection = "_superusers") {
      const identity = who?.email ?? superuser.email;
      const password = who?.password ?? superuser.password;
      const res = await request.post(`${url}/api/collections/${collection}/auth-with-password`, {
        data: { identity, password },
      });
      if (!res.ok()) throw new Error(`sign in as ${identity}: ${res.status()}`);
      return { Authorization: `Bearer ${(await res.json()).token}` };
    },
    async stop() {
      child.kill();
      await new Promise((r) => (child.exitCode === null ? child.once("exit", r) : r()));
      try {
        rmSync(root, { recursive: true, force: true });
      } catch {
        // A leftover temp directory is not worth failing a test run over.
      }
    },
  };
}
