// Sluurp's client for the executable (host/build.ts runs this, after `bun host/packages/pack.ts`):
// host/client-files.ts names each file of @sluurp/client and @sluurp/react as built, embedded as it is, so every app
// imports the client of the server it runs on, with nothing to install.
//
//   bun scripts/embed-client.ts

import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join, relative, resolve } from "node:path";

const root = resolve(import.meta.dir, "..");
const packages = join(root, "host", "packages");
const out = join(root, "host", "client-files.ts");

const files = ["client", "react"].flatMap((name) =>
  readdirSync(join(packages, name))
    .filter((f) => /\.(js|d\.ts)$/.test(f) || f === "package.json")
    .map((f) => `${name}/${f}`),
);
if (!files.includes("client/index.js") || !files.includes("react/index.js")) throw new Error("the client is not built: bun host/packages/pack.ts");
// (Which client, by its contents: it is written out under it, once per version.)
let hash = 0n;
for (const f of files) hash = Bun.hash(readFileSync(join(packages, f)), hash) as bigint;
const version = hash.toString(36);
writeFileSync(
  out,
  "// Made by scripts/embed-client.ts: Sluurp's client (@sluurp/client, @sluurp/react), embedded in the executable.\n" +
    "// @ts-nocheck: Bun's file imports, which TypeScript does not know (the exports are typed).\n" +
    files.map((f, i) => `import f${i} from ${JSON.stringify(`./packages/${f}`)} with { type: "file" };\n`).join("") +
    `export const version = ${JSON.stringify(version)};\n` +
    `export const files: Record<string, string> = { ${files.map((f, i) => `${JSON.stringify(f)}: f${i}`).join(", ")} };\n`,
);
console.log(`client: ${files.length} files (${version}) in ${relative(root, out)}`);
