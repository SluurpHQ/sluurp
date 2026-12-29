// Sluurp's client is Sluurp's own: every app's `@sluurp/client…` and `@sluurp/react` imports are answered by the copy
// this server carries (host/client-files.ts), as React's are by Twist. Nothing to install, and never a client of
// another version than the server it talks to.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join, relative } from "node:path";
import { ownReactImports, signalsFile, twistDir } from "./react-runtime.ts";
import { files, version } from "../client-files.ts";

/** The imports answered here. */
export const CLIENT_IMPORTS = /^@sluurp\/(client|react)(\/[\w-]+)?$/;

type Side = "browser" | "server";

/** Each package's names, as its package.json exports them: `@sluurp/client/sync` is `client/sync.js`. */
const names: Record<string, string> = {};
const types: Record<string, string> = {};
for (const pkg of ["client", "react"]) {
  const json = JSON.parse(readFileSync(files[`${pkg}/package.json`]!, "utf8"));
  for (const [key, target] of Object.entries<any>(json.exports ?? {})) {
    const spec = `@sluurp/${pkg}${key === "." ? "" : key.slice(1)}`;
    const file = typeof target === "string" ? target : target.default;
    names[spec] = `${pkg}/${file.replace(/^\.\//, "")}`;
    if (typeof target === "object" && target.types) types[spec] = `${pkg}/${target.types.replace(/^\.\//, "")}`;
  }
}

/** This server's client, by its contents. */
export const clientVersion = version;

/** Every name answered, for a bundler that maps them up front. */
export const clientSpecs = () => Object.keys(names);

/** A file's imports of the client made paths: within the package, from `from` (a file of it), else as `to` says. */
const rewrite = (text: string, to: (spec: string) => string | undefined) =>
  text.replace(/(\bfrom\s*|\bimport\s*\(\s*|\bimport\s+)(["'])(@sluurp\/[\w/-]+)\2/g, (all, lead, q, spec) => {
    const path = to(spec);
    return path ? `${lead}${q}${path}${q}` : all;
  });

const slash = (p: string) => p.replace(/\\/g, "/");
let written: Record<Side, string> | undefined;
/** The package written out, once per version: for the browser's bundles, and for the server's own imports. */
function folders(): Record<Side, string> {
  if (written) return written;
  const signals = slash(signalsFile());
  const base = join(tmpdir(), "sluurp-client", Bun.hash(`${version}|${signals}|${twistDir}`).toString(36));
  written = { browser: join(base, "browser"), server: join(base, "server") };
  for (const side of ["browser", "server"] as Side[]) {
    for (const [file, from] of Object.entries(files)) {
      const to = join(written[side], file);
      if (existsSync(to)) continue;
      mkdirSync(dirname(to), { recursive: true });
      let text = readFileSync(from, "utf8");
      if (/\.(js|d\.ts)$/.test(file)) {
        const table = file.endsWith(".d.ts") ? types : names;
        text = rewrite(text, (spec) => {
          if (spec === "@sluurp/twist/signals" || spec === "@sluurp/signals") return file.endsWith(".d.ts") ? undefined : signals;
          const target = table[spec];
          if (!target) return undefined;
          const rel = slash(relative(dirname(file), target).replace(/\.d\.ts$/, ".js"));
          return rel.startsWith(".") ? rel : `./${rel}`;
        });
        // On the server React's names are Twist's server build; in the browser the bundler maps them.
        if (side === "server" && file.endsWith(".js")) text = ownReactImports(text, base);
      }
      writeFileSync(to, text);
    }
  }
  return written;
}

/** The file that answers `spec` (`@sluurp/client/sync`) on a side, or undefined for a name the client has not. */
export function clientFile(spec: string, side: Side): string | undefined {
  const target = names[spec];
  return target ? join(folders()[side], target) : undefined;
}

/** A server module's imports of the client made the server's copy (Bun's runtime plugins cannot redirect a package). */
export function ownClientImports(source: string): string {
  return rewrite(source, (spec) => {
    const file = clientFile(spec, "server");
    return file && slash(file);
  });
}

/**
 * The client for an editor: its files in the app's `.sluurp/packages/` (made, not kept, as the rest of `.sluurp/`),
 * which `.sluurp/tsconfig.json` names `@sluurp/client…` and `@sluurp/react`. Written where they differ only.
 */
export async function writeEditorCopy(app: string) {
  const put = (to: string, text: Buffer) => {
    if (existsSync(to) && readFileSync(to).equals(text)) return;
    mkdirSync(dirname(to), { recursive: true });
    writeFileSync(to, text);
  };
  const into = join(app, ".sluurp", "packages");
  for (const file of Object.keys(files)) put(join(into, file), readFileSync(join(folders().browser, file)));
  // An admin extension's `@/…` is the admin's (its files, then the kit's), as it is when the admin bundles it: their
  // declarations, and a tsconfig the app's admin/tsconfig.json extends.
  // (Read when written, not when this is imported: the admin's build imports this before it makes them.)
  const { files: adminTypes } = await import("../admin-types/files.ts");
  const admin = join(app, ".sluurp", "admin");
  for (const [file, from] of Object.entries(adminTypes)) put(join(admin, file), readFileSync(from));
  const config = {
    "//": "Made by Sluurp for an app's admin/ folder (its tsconfig.json extends it): not to be edited.",
    compilerOptions: {
      target: "ESNext", module: "Preserve", moduleResolution: "bundler", jsx: "react-jsx", jsxImportSource: "react",
      strict: true, noEmit: true, skipLibCheck: true, allowImportingTsExtensions: true, types: ["bun"],
      paths: {
        "@/*": ["./admin/*", "./kit/*"],
        "@sluurp/client": ["../packages/client/index.d.ts"],
        "@sluurp/client/*": ["../packages/client/*"],
        "@sluurp/react": ["../packages/react/index.d.ts"],
      },
    },
    files: ["../types/sluurp-extra.d.ts"],
  };
  put(join(admin, "tsconfig.json"), Buffer.from(JSON.stringify(config, null, 2) + "\n"));
}
