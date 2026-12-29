import { isVersioned } from "./asset-versions.ts";

// Asking again, answered cheaply, for what Bun in front answers itself (pages, apps' bundles, the admin, the theme,
// Sluurp's own scripts), as the core's layer does for its own (src/etag.rs): a fingerprint of the bytes, and "not
// modified" when the browser already holds them. A page is revalidated on each visit, never kept unasked.

/** Answers that come as they are written (a page streamed as its data arrives, events): passed on as they are. */
const flowing = new WeakSet<Response>();
export function streamed(response: Response): Response {
  flowing.add(response);
  return response;
}

/** The most a response may weigh to be fingerprinted here; larger goes as it is. */
const LARGEST = 8 * 1024 * 1024;

/** A strong validator for these bytes. */
export const fingerprint = (bytes: Uint8Array) => `"${Bun.hash(bytes).toString(36)}-${bytes.length.toString(36)}"`;

/** Whether `If-None-Match` names `tag` (or anything). */
const holds = (asked: string | null, tag: string) => !!asked && asked.split(",").some((t) => ((t = t.trim().replace(/^W\//, "")), t === tag || t === "*"));

export async function revalidate(request: Request, response: Response | undefined): Promise<Response | undefined> {
  if (!response || (request.method !== "GET" && request.method !== "HEAD") || response.status !== 200 || flowing.has(response)) return response;
  // The API says for itself what may be kept (the core's own layer leaves it too).
  if (new URL(request.url).pathname.startsWith("/api/")) return response;
  const type = response.headers.get("content-type") ?? "";
  if (/text\/event-stream|application\/x-ndjson/.test(type) || response.headers.has("content-range")) return response;
  const headers = new Headers(response.headers);
  // A file asked for by its version (asset-versions.ts): that address never holds anything else.
  if (isVersioned(new URL(request.url)) && !type.startsWith("text/html")) headers.set("cache-control", "public, max-age=31536000, immutable");
  // A page: asked again each visit, and kept for back and forward (no-store would forbid both).
  if (type.startsWith("text/html") && !headers.has("cache-control")) headers.set("cache-control", "no-cache");
  let tag = headers.get("etag");
  let body: Uint8Array<ArrayBuffer> | null = null;
  if (!tag) {
    const size = Number(headers.get("content-length") ?? NaN);
    if (size > LARGEST || !response.body) return new Response(response.body, { status: 200, headers });
    body = new Uint8Array(await response.arrayBuffer());
    if (body.length > LARGEST) return new Response(body, { status: 200, headers });
    // The bytes as they leave: an encoded body is fingerprinted encoded, and differs from the plain one's tag.
    tag = fingerprint(body);
    headers.set("etag", tag);
  }
  if (holds(request.headers.get("if-none-match"), tag)) {
    headers.delete("content-length");
    headers.delete("content-encoding");
    return new Response(null, { status: 304, headers });
  }
  return new Response(body ?? response.body, { status: 200, headers });
}
