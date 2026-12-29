// The core's store of an app's plugins (src/vfs.rs), for Bun: a stored plugin's files are in memory, not in the app's
// `plugins/` folder, so what Bun loads from there (server code's `plugin:` imports, the admin's extensions) is read
// through the core. Without the core (a worker of the core's tests), from the disk.
import type { BunPlugin } from "bun";
import { existsSync, readdirSync, readFileSync, statSync } from "node:fs";
import { dirname, extname, join } from "node:path";

type Core = {
  vfsRead(path: string): Buffer | null;
  vfsIsFile(path: string): boolean;
  vfsIsDir(path: string): boolean;
  vfsReadDir(path: string): { name: string; dir: boolean }[];
  /** Why a sealed plugin of the app at `root` doesn't open here; null when it does, or isn't sealed. */
  sealedLocked?(root: string, plugin: string): string | null;
};

const G = globalThis as any;

/** The core this process reads plugins through: given once, kept on the page for a module loaded again. */
export function useCore(core: Core) {
  G.__sluurpVfsCore = core;
}
// One that can answer: a pipe to the core (its tests' workers) cannot, and the disk answers then.
const core = (): Core | null => (typeof G.__sluurpVfsCore?.vfsRead === "function" ? G.__sluurpVfsCore : null);

const onDisk = (path: string, dir: boolean) => {
  try {
    const s = statSync(path);
    return dir ? s.isDirectory() : s.isFile();
  } catch {
    return false;
  }
};

export const vfs = {
  read(path: string): Buffer | null {
    const c = core();
    if (c) return c.vfsRead(path);
    return onDisk(path, false) ? readFileSync(path) : null;
  },
  text(path: string): string | null {
    return vfs.read(path)?.toString("utf8") ?? null;
  },
  isFile(path: string): boolean {
    return core()?.vfsIsFile(path) ?? onDisk(path, false);
  },
  isDir(path: string): boolean {
    return core()?.vfsIsDir(path) ?? onDisk(path, true);
  },
  readdir(path: string): { name: string; dir: boolean }[] {
    const c = core();
    if (c) return c.vfsReadDir(path);
    if (!onDisk(path, true)) return [];
    return readdirSync(path, { withFileTypes: true }).map((e) => ({ name: e.name, dir: e.isDirectory() }));
  },
};

/** A file only the store has: a stored plugin's, not on the disk. */
export const stored = (path: string) => !existsSync(path) && vfs.isFile(path);

const ENDINGS = ["", ".ts", ".tsx", ".js", ".jsx", ".mjs", "/index.ts", "/index.tsx", "/index.js"];
const LOADERS: Record<string, "ts" | "tsx" | "js" | "jsx" | "json" | "css" | "text"> = { ts: "ts", mts: "ts", tsx: "tsx", js: "js", mjs: "js", jsx: "jsx", json: "json", css: "css" };

/** For Bun (a runtime plugin, a build): a stored plugin's files loaded from the store, its relative imports found there. */
export function vfsPlugin(): BunPlugin {
  return {
    name: "sluurp-vfs",
    setup(build) {
      build.onResolve({ filter: /^\.\.?\// }, (args) => {
        if (!args.importer || !stored(args.importer)) return undefined;
        const base = join(dirname(args.importer), args.path);
        for (const end of ENDINGS) if (vfs.isFile(base + end)) return { path: base + end };
        return undefined;
      });
      // Named whole (the admin's list of extensions): found in the store, as no file on the disk is.
      build.onResolve({ filter: /^([A-Za-z]:)?[\\/].*[\\/]plugins[\\/]/ }, (args) => {
        const path = args.path.replace(/\?.*$/, "");
        return stored(path) ? { path } : undefined;
      });
      build.onLoad({ filter: /[\\/]plugins[\\/]/ }, (args) => {
        // On the disk, read from there: Bun at run time (Bun.plugin) takes no "not mine" from a hook, as a build does.
        // Without the address's query: a module imported again after a change is asked for with `?at=…`.
        const path = args.path.replace(/\?.*$/, "");
        const bytes = stored(path) ? vfs.read(path) : existsSync(path) ? readFileSync(path) : null;
        if (!bytes) throw new Error(`${path} doesn't exist`);
        // As Bun reads a file of the disk: by its import's `type` or its extension, else an asset (a font, a picture),
        // its bytes as they are.
        const given = (args as { with?: Record<string, string> }).with?.type;
        const loader = (given === "file" ? undefined : given === "text" || given === "json" ? given : LOADERS[extname(path).slice(1)]) ?? (extname(path) === ".txt" ? "text" : "file");
        return loader === "file" ? { contents: new Uint8Array(bytes), loader } : { contents: bytes.toString("utf8"), loader };
      });
    },
  };
}
