// A page's own files linked with their version, `?v=<hash of their bytes>`: a deploy's new stylesheet, script or
// picture reaches every browser at once, past any cache that keeps the old one by its address (a CDN's browser TTL,
// say). An address with a version never changes what it holds, so it is kept for a year (revalidate.ts).
import { readFileSync, statSync } from "node:fs";
import { resolve, sep } from "node:path";

/** An app served, by where: `""` for the app at `/`, `/todos` for one mounted there. */
export type Root = { prefix: string; dir: string };

const EXT = "css|js|mjs|png|jpe?g|webp|avif|gif|svg|ico|woff2?|ttf|otf|mp4|webm|mp3|pdf";
/** An address of an app's own file: from the root, not Sluurp's (`/_…`) nor the API's, with no query or fragment. */
const OWN = `/(?!/|_|api/)[^"'?#\\s,]+\\.(?:${EXT})`;
const OWN_WHOLE = new RegExp(`^${OWN}$`, "i");
const ATTR = new RegExp(`\\b(href|src|poster)=(["'])(${OWN})\\2`, "gi");
const SRCSET = /\b(srcset)=(["'])([^"']*)\2/gi;
const META = /(<meta\b[^>]*\bcontent=)(["'])(https?:\/\/[^"'/]+)([^"']*)\2/gi;

/** Whether a request names a versioned file (`?v=` on an address of these kinds). */
export const isVersioned = (url: URL) => url.searchParams.has("v") && new RegExp(`\\.(?:${EXT})$`, "i").test(url.pathname);

const known = new Map<string, { at: number; size: number; v: string }>();
/** A file's version: its bytes' hash, read again only when its size or time changes; null for no such file. */
function versionOf(file: string): string | null {
  let stat;
  try {
    stat = statSync(file);
  } catch {
    return null;
  }
  if (!stat.isFile()) return null;
  const was = known.get(file);
  if (was && was.at === stat.mtimeMs && was.size === stat.size) return was.v;
  const v = Bun.hash(readFileSync(file)).toString(36).slice(0, 10);
  known.set(file, { at: stat.mtimeMs, size: stat.size, v });
  return v;
}

/** `html` with its own files' addresses versioned: `href`, `src`, `poster`, `srcset`, and `<meta content>` on `host`. */
export function versionAssets(html: string, roots: Root[], host?: string): string {
  const versioned = (path: string) => {
    // The app the address is in: the one mounted deepest above it.
    const root = roots.filter((r) => !r.prefix || path === r.prefix || path.startsWith(r.prefix + "/")).sort((a, b) => b.prefix.length - a.prefix.length)[0];
    if (!root) return path;
    let rel: string;
    try {
      rel = decodeURIComponent(path.slice(root.prefix.length));
    } catch {
      return path;
    }
    const base = resolve(root.dir);
    const file = resolve(base, "." + rel);
    const v = file.startsWith(base + sep) ? versionOf(file) : null;
    return v ? `${path}?v=${v}` : path;
  };
  let out = html.replace(ATTR, (_, attr: string, q: string, path: string) => `${attr}=${q}${versioned(path)}${q}`);
  out = out.replace(SRCSET, (_, attr: string, q: string, list: string) => {
    const parts = list.split(",").map((part) => {
      const m = /^(\s*)(\S+)([\s\S]*)$/.exec(part);
      return m && OWN_WHOLE.test(m[2]!) ? `${m[1]}${versioned(m[2]!)}${m[3]}` : part;
    });
    return `${attr}=${q}${parts.join(",")}${q}`;
  });
  // A card's picture (`og:image`) is a whole address: this site's own, when it names the host asked.
  if (host) out = out.replace(META, (all, lead: string, q: string, origin: string, path: string) => (new URL(origin).host === host && OWN_WHOLE.test(path) ? `${lead}${q}${origin}${versioned(path)}${q}` : all));
  return out;
}
