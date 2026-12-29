// Where the core (the addon) is loaded from: a sluurp.node beside the executable (a debug build, in development),
// else the one compiled into it, written out once per version under the temp folder. Bun's own extraction writes
// the same file on every start, and processes starting together (a server and a command beside it) then fail to
// load it; this one is written to a file of its own and renamed into place, and loaded where it already is.
import { existsSync, readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";

// Compiled, the addon is in the executable; run from source, Bun refuses to import a .node file, and it is beside.
const compiled = /\$bunfs|~BUN|%7EBUN/i.test(import.meta.url);
const embedded: string = compiled ? (await import("../sluurp.node", { with: { type: "file" } })).default : join(import.meta.dir, "..", "sluurp.node");

let found: string | null = null;

export function addonPath(): string {
  if (found) return found;
  const beside = join(dirname(process.execPath), "sluurp.node");
  if (existsSync(beside)) return (found = beside);
  // Run from source: the file itself.
  if (!compiled) return (found = embedded);
  const bytes = readFileSync(embedded);
  const out = join(tmpdir(), `sluurp-${Bun.hash(bytes).toString(36)}.node`);
  if (!existsSync(out)) {
    const part = `${out}.${process.pid}.part`;
    writeFileSync(part, bytes);
    try {
      renameSync(part, out);
    } catch {
      // Another process put it there first.
      rmSync(part, { force: true });
    }
  }
  return (found = out);
}
