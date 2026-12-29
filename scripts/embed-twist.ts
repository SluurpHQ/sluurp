// Twist's sources for the executable (host/build.ts runs this): host/twist-files.ts names each file of ../twist/src,
// embedded as it is, so a compiled sluurp with no Twist beside it writes them out once and runs every app on them.
//
//   bun scripts/embed-twist.ts

import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, relative, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const twist = resolve(root, "..", "twist");
const src = join(twist, "src");
const out = join(root, "host", "twist-files.ts");

const walk = (dir: string): string[] =>
  readdirSync(dir, { withFileTypes: true }).flatMap((e) => {
    const path = join(dir, e.name);
    if (e.isDirectory()) return e.name === "node_modules" ? [] : walk(path);
    return /\.(ts|tsx|js|json)$/.test(e.name) && !e.name.endsWith(".d.ts") ? [path] : [];
  });
const files = walk(src).map((f) => relative(twist, f).replace(/\\/g, "/"));
// (Which Twist, by its contents: the files are written out under it, once per version.)
let hash = 0n;
for (const f of files) hash = Bun.hash(readFileSync(join(twist, f)), hash) as bigint;
const version = hash.toString(36);
writeFileSync(
  out,
  "// Made by scripts/embed-twist.ts: Twist's sources, embedded in the executable.\n" +
    "// @ts-nocheck: Bun's file imports, which TypeScript does not know (the exports are typed).\n" +
    files.map((f, i) => `import f${i} from ${JSON.stringify(`../../twist/${f}`)} with { type: "file" };\n`).join("") +
    `export const version = ${JSON.stringify(version)};\n` +
    `export const files: Record<string, string> = { ${files.map((f, i) => `${JSON.stringify(f)}: f${i}`).join(", ")} };\n`,
);
console.log(`twist: ${files.length} files (${version}) in ${relative(root, out)}`);
