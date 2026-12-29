// The registry where sluurp.org serves it: public/r copied into the website's r/ folder (../../sluurp-website, or the
// folder given), whole, so an item taken out is gone there too.
//
//   bun run publish [path/to/website]
import { cpSync, existsSync, rmSync } from "node:fs";
import { join, resolve } from "node:path";

const site = resolve(process.argv[2] ?? join(import.meta.dir, "..", "..", "..", "sluurp-website"));
if (!existsSync(join(site, "routes"))) throw new Error(`${site} is not the website`);
const out = join(site, "r");
rmSync(out, { recursive: true, force: true });
cpSync(join(import.meta.dir, "..", "public", "r"), out, { recursive: true });
console.log(`registry → ${out}`);
