// Sluurp's client, built into the executable (scripts/embed-client.ts) and nowhere else: it goes with the server it
// talks to, so it is never installed. Made from the one copy of its sources in client/ and types/, built to JavaScript
// with declarations: `bun host/packages/pack.ts`.
//   @sluurp/client   client/sluurp.js, and its sync, e2e, i18n (sluurp-i18n-core.ts), palettes, cursors, schema, live, rpc and serial
//   @sluurp/react    useSignal, useLive, useRow, useModel (its own source, react/index.ts)
import { $ } from "bun";
import { readdirSync, rmSync } from "node:fs";
import { join } from "node:path";

const here = import.meta.dir;
const root = join(here, "..", "..");
const client = join(root, "client");

/** A module's types: the body of its `declare module "name" { … }` in types/. */
const declared = async (file: string, name: string) => {
  const text = await Bun.file(join(root, "types", file)).text();
  const open = text.indexOf(`declare module "${name}" {`);
  const next = text.indexOf("\ndeclare module ", open + 1);
  return text.slice(text.indexOf("{", open) + 1, text.lastIndexOf("}", next < 0 ? text.length : next)).trim() + "\n";
};

/** Sluurp's own import names, as the packages are named. */
const scoped = (source: string) =>
  source
    .replace(/(["'])sluurp\/(sync|e2e|rpc|serial|palettes|cursors|schema)\1/g, '"@sluurp/client/$2"')
    .replace(/(["'])sluurp\1/g, '"@sluurp/client"');
const copy = async (from: string, to: string) => Bun.write(to, scoped(await Bun.file(from).text()));

// Made afresh, nothing kept from an earlier build: the client's version is its files (see embed-client.ts).
for (const name of ["client", "react"]) {
  for (const f of readdirSync(join(here, name))) if (f !== "package.json" && !(name === "react" && f === "index.ts")) rmSync(join(here, name, f), { recursive: true });
}

await copy(join(client, "sluurp.js"), join(here, "client", "index.js"));
await Bun.write(join(here, "client", "index.d.ts"), scoped(await declared("sluurp-client.d.ts", "sluurp")));
await copy(join(client, "sluurp-sync.ts"), join(here, "client", "sync.ts"));
await copy(join(client, "sluurp-e2e.ts"), join(here, "client", "e2e.ts"));
await copy(join(client, "sluurp-i18n-core.ts"), join(here, "client", "i18n.ts"));
await copy(join(client, "sluurp-palettes.ts"), join(here, "client", "palettes.ts"));
await copy(join(client, "sluurp-cursors.ts"), join(here, "client", "cursors.ts"));
await copy(join(client, "sluurp-schema.ts"), join(here, "client", "schema.ts"));
// What a story's play and an app's tests use: queries, userEvent, expect, steps.
await copy(join(client, "sluurp-test.ts"), join(here, "client", "test.ts"));
// Live views: on the package's own client, so a page bundling both loads one.
await Bun.write(join(here, "client", "live.js"), scoped(await Bun.file(join(client, "sluurp-live.js")).text()).replace(/(["'])\.\/sluurp\.js\1/g, '"@sluurp/client"'));
await copy(join(client, "sluurp-rpc.js"), join(here, "client", "rpc.js"));
await copy(join(client, "sluurp-serial.js"), join(here, "client", "serial.js"));

// Each TypeScript module as JavaScript (imports kept, nothing bundled in), and its declarations beside it.
for (const source of ["client/sync.ts", "client/e2e.ts", "client/i18n.ts", "client/palettes.ts", "client/cursors.ts", "client/schema.ts", "client/test.ts", "react/index.ts"]) {
  const out = await Bun.build({ entrypoints: [join(here, source)], target: "browser", packages: "external", format: "esm" });
  if (!out.success) throw new Error(out.logs.join("\n"));
  await Bun.write(join(here, source.replace(/\.ts$/, ".js")), await out.outputs[0]!.text());
}
await $`${join(here, "node_modules", ".bin", "tsgo")} -p ${join(here, "tsconfig.json")}`;

