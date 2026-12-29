// The React every app gets, in the browser and on the server: Twist's (React's API on signals, its own repository).
// Only the module names React has are mapped (one Twist does not answer is the app's own); the code importing them is
// not changed. Which file answers which name is Twist's to say (twist/modules.js).
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { REACT, SIGNALS } from "../../../twist/modules.js";
import { files } from "./embedded.ts";

/**
 * Twist: where SLUURP_TWIST says, else beside Sluurp, else (a compiled sluurp on a server, with no Twist beside it) its
 * own copy, embedded in the executable and written out once.
 */
const beside = process.env.SLUURP_TWIST ?? join(import.meta.dir, "..", "..", "..", "twist");
export const twistDir = existsSync(join(beside, "src")) ? beside : await embeddedTwist();
async function embeddedTwist() {
  const { files, version } = await import("../twist-files.ts");
  const dir = join(tmpdir(), "sluurp-twist", version);
  for (const [path, file] of Object.entries(files)) {
    const to = join(dir, path);
    if (existsSync(to)) continue;
    mkdirSync(dirname(to), { recursive: true });
    writeFileSync(to, readFileSync(file));
  }
  return dir;
}
/** Twist's sources. */
export const domSrc = join(twistDir, "src");

/** The module names ours answer (for a bundler plugin that maps them all up front). */
export const OWN_REACT_MODULES = Object.keys(REACT);

/** The imports reactFor answers: React's, the store shim libraries import, and react-redux (ours replace them). */
export const REACT_IMPORTS = /^(react(-dom|-redux)?|use-sync-external-store)(\/.*)?$/;

/** Twist's file for a name of `table`'s (the browser's, or the server's), or undefined. */
export const twistFile = (table: Record<string, string[]>, name: string, server: boolean) => (table[name] ? join(domSrc, table[name]![server ? 1 : 0]!) : undefined);
/**
 * Twist's signals: the one copy Sluurp's React and its SDK share. A compiled sluurp, with no Twist beside it, has its own
 * copy, written out once (a bundler reads no file inside the executable).
 */
export const signalsFile = () => (existsSync(domSrc) ? twistFile(SIGNALS, "@sluurp/twist/signals", false)! : (written ??= writeSignals()));
let written: string | undefined;
function writeSignals() {
  const text = readFileSync(files.reactive, "utf8");
  const dir = join(tmpdir(), "sluurp-signals");
  mkdirSync(dir, { recursive: true });
  const file = join(dir, Bun.hash(text).toString(36) + ".js");
  if (!existsSync(file)) writeFileSync(file, text);
  return file;
}

/**
 * A module's imports of React's modules made Twist's, by rewriting them: Bun's runtime plugins cannot redirect a package
 * name, only load a file.
 */
export function ownReactImports(source: string, app: string): string {
  // One copy of the signals, Twist's (published plugins still import it as @sluurp/signals).
  source = source.replace(/(["'])@sluurp\/(?:twist\/)?signals\1/g, JSON.stringify(signalsFile().replace(/\\/g, "/")));
  return source.replace(/(\bfrom\s*|\bimport\s*\(\s*|\brequire\s*\(\s*|\bimport\s+)(["'])((?:react(?:-dom|-redux)?|use-sync-external-store)(?:\/[\w./-]*)?)\2/g, (all: string, lead: string, q: string, spec: string) =>
      (REACT as Record<string, string[]>)[spec] ? `${lead}${q}${twistFile(REACT, spec, true)!.replace(/\\/g, "/")}${q}` : all,
    );
}

/** Where `react…` resolves for the browser bundle of the app in `app`. */
export function reactFor(path: string, app: string): string {
  return twistFile(REACT, path, false) ?? Bun.resolveSync(path, app);
}
