// sluurp.exe on Bun: the core as a Node-API addon (host/addon), and Bun compiled around it in one file.
// `bun host/build.ts` from the repository; the result is host/dist/sluurp(.exe).
import { $ } from "bun";
import { existsSync } from "node:fs";
import { join } from "node:path";

const here = import.meta.dir;
const root = join(here, "..");
const windows = process.platform === "win32";

// Where Cargo builds, as it says: host/addon's own workspace target directory, or CARGO_TARGET_DIR when set.
const target: string = JSON.parse(await $`cargo metadata --format-version 1 --no-deps`.cwd(join(here, "addon")).text()).target_directory;
await $`cargo build --release`.cwd(join(here, "addon"));
const built = join(target, "release", windows ? "sluurp_addon.dll" : process.platform === "darwin" ? "libsluurp_addon.dylib" : "libsluurp_addon.so");
await Bun.write(join(here, "sluurp.node"), Bun.file(built));

// Sluurp's client, built and embedded: every app's `@sluurp/client` and `@sluurp/react` are this server's own (the
// admin's too, so before it).
await $`bun host/packages/pack.ts`.cwd(root);
await $`bun scripts/embed-client.ts`.cwd(root);

// The React admin, bundled as it is now: the executable embeds host/admin-dist, and an older one would ship.
await $`bun scripts/build-admin.ts`.cwd(root);

// Twist's sources, embedded: a server with no Twist beside it runs its apps on them.
await $`bun scripts/embed-twist.ts`.cwd(root);

// The Bun in the executable: our fork's where it is built (its dev server fixes for Windows, oven-sh/bun#47976–#47979), as
// SLUURP_BUN says or in ../bun beside sluurp-all; else this one. Of this Bun's version, or the build stops.
const fork = process.env.SLUURP_BUN ?? join(root, "..", "..", "bun", "build", "release", windows ? "bun.exe" : "bun");
const runtime = existsSync(fork) ? fork : null;
if (runtime) {
  const version = (await $`${runtime} --version`.text()).trim();
  if (version !== Bun.version) throw new Error(`${runtime} is Bun ${version}, this is ${Bun.version}: build it again, or run this with it`);
  console.log(`Bun in the executable: ${runtime}`);
}

// Read at run time, as the app's are: its tsconfig.json (`@/…`) and package.json (its packages' exports).
// The script worker too: a worker's file is only in the executable when it is an entry point of its own.
await $`${process.execPath} build --compile ${runtime ? ["--compile-executable-path", runtime] : []} --compile-autoload-tsconfig --compile-autoload-package-json main.ts runtime/script-worker.ts --outfile ${join("dist", windows ? "sluurp.exe" : "sluurp")}`.cwd(here);
