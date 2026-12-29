// Solid-style files of an app (Twist's Solid 2): told apart by what they import, and loaded through
// Twist's compile pass with Twist as their JSX and their `solid-js` / `@solidjs/web`, on the server its server build.
// Everything else stays React's.
import { existsSync, readFileSync, statSync } from "node:fs";
import { dirname, join } from "node:path";
import { REACT, SIGNALS, SOLID, SOLID_STYLE } from "../../../twist/modules.js";
import { domSrc, twistFile } from "./react-runtime.ts";

import { addonPath } from "./addon.ts";

// The compile pass: Twist's (its compiler crate, through the addon).
let compile: ((source: string, path: string) => string) | null = null;
const compiler = async () => (compile ??= require(addonPath()).twistCompile);

const twist = (f: string) => join(domSrc, "twist", f).replace(/\\/g, "/");

/** Whether a file is written Solid-style: it imports Solid's API, or names it as its JSX. */
export const isSolidStyle = (source: string) => SOLID_STYLE.test(source);

/** A Solid-style file as it runs on `side`: compiled, its JSX and imports Twist's. */
export async function toSolidStyle(source: string, path: string, side: "server" | "client"): Promise<string> {
  const server = side === "server";
  const out = (await compiler())(source.replace(/\/\*\*?\s*@jsxImportSource\s+\S+\s*\*\//, ""), path)
    .replace(/(["'])(solid-js(?:\/store)?|@solidjs\/web)\1/g, (_: string, _q: string, name: string) => JSON.stringify(twistFile(SOLID, name, server)!.replace(/\\/g, "/")));
  // A directive ("use client", "use server") stays the file's first statement.
  const directive = /^\s*(?:\/\/[^\n]*\n\s*|\/\*[\s\S]*?\*\/\s*)*(["']use (client|server)["'];?)/.exec(source)?.[1];
  const body = directive ? out.replace(directive, "") : out;
  // In the browser, Sluurp's signals followed where Solid's are tracking (and the reverse), from the first Solid file.
  const signals = server ? "" : `import { installSignalsBridge as __installSignalsBridge } from ${JSON.stringify(twist("signals-bridge.ts"))};\n__installSignalsBridge();\n`;
  return (directive ? directive + "\n" : "") + `/** @jsxImportSource ${twist(`jsx/${side}`)} */\n` + signals + body;
}

/** For a production browser bundle: Twist's own files with their private property names made short (Twist's mangle
 * pass), as Solid's build has its own. */
export function twistShortNames() {
  const filter = new RegExp(`^${domSrc.replace(/[.*+?^${}()|[\]\\]/g, "\\$&").replace(/\\\\|\//g, "[\\\\/]")}[\\\\/].*\\.(tsx|ts|js)$`);
  return {
    name: "sluurp-twist-short-names",
    setup(build: any) {
      const mangle: (source: string, path: string) => string = require(addonPath()).twistMangle;
      build.onLoad({ filter }, async (args: { path: string }) => ({ contents: mangle(await Bun.file(args.path).text(), args.path), loader: args.path.split(".").pop() as any }));
    },
  };
}

/** What a browser module of one kind that imports a component of the other runs first: the bridge, with the app's React. */
export const clientBridge = () => `import ${JSON.stringify(twist("react-bridge.ts"))};\n`;

/** The modules a file imports (static, re-exported, dynamic). */
const IMPORTS = /(?:\bfrom\s*|\bimport\s*\(?\s*)["']([^"']+)["']/g;

/** Where an import of the app's own leads (relative, or `@/` from the app's folder); undefined for a package. */
function ownFile(spec: string, from: string, app: string) {
  const base = spec.startsWith("@/") ? join(app, spec.slice(2)) : spec.startsWith(".") ? join(dirname(from), spec) : null;
  if (!base) return undefined;
  for (const end of ["", ".tsx", ".jsx", ".ts", ".js", "/index.tsx", "/index.jsx", "/index.ts", "/index.js"])
    if (existsSync(base + end) && statSync(base + end).isFile()) return base + end;
  return undefined;
}

/** Whether a package is written for React: it names react among what it needs. */
function reactPackage(spec: string, from: string) {
  const name = spec.startsWith("@") ? spec.split("/").slice(0, 2).join("/") : spec.split("/")[0];
  if (name in REACT || name in SOLID || name in SIGNALS || name.startsWith("@sluurp/") || name.startsWith("node:")) return false;
  try {
    const pkg = JSON.parse(readFileSync(Bun.resolveSync(`${name}/package.json`, dirname(from)), "utf8"));
    return ["dependencies", "peerDependencies"].some((k) => pkg[k]?.react);
  } catch {
    return false;
  }
}

/** Whether a file imports a component of the other kind (a file of the app's, or a React package into a Solid file). */
export function importsOther(source: string, file: string, app: string) {
  const solid = isSolidStyle(source);
  for (const [, spec] of source.matchAll(IMPORTS)) {
    const own = ownFile(spec!, file, app);
    if (!own) {
      if (solid && reactPackage(spec!, file)) return true;
      continue;
    }
    if (!/\.[jt]sx$/.test(own)) continue;
    try {
      if (isSolidStyle(readFileSync(own, "utf8")) !== solid) return true;
    } catch {}
  }
  return false;
}

/** The server's side: Solid-style components drawn in React pages, and the signals followed across. */
export async function serverBridges(React: any, reactToString: (element: any) => string) {
  const { installServerBridge } = await import(twist("bridge-server.ts"));
  const { installSignalsBridge } = await import(twist("signals-bridge.ts"));
  installServerBridge(React, reactToString);
  installSignalsBridge();
}
