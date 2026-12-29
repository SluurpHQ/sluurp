/**
 * The browser's half of `"use server"`: what a server function's body is
 * replaced with when its page is served (see `src/rpc.rs`).
 *
 *     export async function addTodo(title) {
 *       "use server";
 *       …   // runs on the server; the browser gets a call to it instead
 *     }
 *
 * Written by the server into the page, not by hand. It sends the page's
 * path, the function's name and its arguments, as the person signed in, and
 * hands back what the function returned — or throws what the server said.
 *
 * Both ways as sluurp/serial, not plain JSON: a Date comes back a Date, a Map a
 * Map, a Set, a BigInt, undefined and a row met twice as themselves.
 *
 * A call is known by what it calls — the file, the function, the arguments:
 *
 * - one the page's server already made while rendering it is not recreated:
 *   its result came with the page (`#sluurp-calls`), taken once;
 * - the same call made twice at once is one request.
 *
 * A function may return rows that stay current:
 *
 *     export async function marks(pupil) {
 *       "use server";
 *       return server.live("grades", { filter: `pupil = "${pupil}"`, sort: "-created_at" });
 *     }
 *     const rows = await marks(id);   // rows(): the marks, kept current
 *
 * They are kept over the page's sync connection, as the caller, under the
 * collection's rules (`sluurp/sync`): the server function ran once, the rows
 * are the database's as they change.
 */
import { Sluurp } from "sluurp";
import { parse, stringify } from "sluurp/serial";

let client = null;
/** Results the page's server made while rendering it, by call; each taken once. */
let handed = null;
/** Calls on their way, by call: asked again meanwhile, the same answer. */
const going = new Map();

const handedOn = () => {
  if (handed) return handed;
  handed = new Map();
  // For the page as it was rendered, not after: once somebody acts on it, or it has settled, calls ask again.
  if (globalThis.document) {
    const drop = () => handed.clear();
    for (const type of ["pointerdown", "keydown"]) addEventListener(type, drop, { capture: true, once: true });
    const settled = () => setTimeout(drop, 3000);
    if (document.readyState === "complete") settled();
    else addEventListener("load", settled, { once: true });
  }
  try {
    const said = globalThis.document?.getElementById("sluurp-calls")?.textContent;
    if (said) for (const [k, v] of Object.entries(JSON.parse(said))) handed.set(k, v);
  } catch { /* none, or not ours */ }
  return handed;
};

/** Live marks in a result, as rows kept current: a function to read them. */
async function alive(value) {
  if (value && typeof value === "object" && value.__sluurpLive) {
    const { collection, ...options } = value.__sluurpLive;
    const { live } = await import("sluurp/sync");
    client ??= new Sluurp();
    return live({ client, name: collection }, options);
  }
  if (Array.isArray(value)) return Promise.all(value.map(alive));
  if (value && Object.getPrototypeOf(value) === Object.prototype) {
    const out = {};
    for (const [k, v] of Object.entries(value)) out[k] = await alive(v);
    return out;
  }
  return value;
}

/**
 * A call and what it answered, noted for Hawkeye (its Data and Graph): which function of which file,
 * whether handed on with the page or asked for. Rows kept current are noted as they were then.
 */
function noted(path, name, result, handed, from = []) {
  if (typeof window === "undefined") return result;
  try {
    const all = (window.__sluurpCalls ??= []);
    const plain = (v) => (typeof v === "function" ? (v.peek?.() ?? (() => { try { return v(); } catch { return null; } })()) : v);
    all.push({ path, name, handed, from, at: Date.now(), result: Array.isArray(result) ? result : result && typeof result === "object" ? Object.fromEntries(Object.entries(result).map(([k, v]) => [k, plain(v)])) : plain(result) });
    if (all.length > 40) all.shift();
  } catch { /* not one to note */ }
  return result;
}

export async function call(path, name, args) {
  const key = `${path}|${name}|${stringify(args)}`;
  // Which of the app's files called it, for Hawkeye (the dev script's, where there is one).
  const from = globalThis.__sluurpAskedBy?.() ?? [];
  const kept = handedOn();
  if (kept.has(key)) {
    const said = kept.get(key);
    kept.delete(key);
    return noted(path, name, await alive(parse(said)), true, from);
  }
  if (going.has(key)) return going.get(key);
  const asked = (async () => {
    client ??= new Sluurp();
    const reply = await client.send("/rpc", { method: "POST", body: { path, name, args: stringify(args), serial: true } });
    return noted(path, name, await alive(typeof reply?.serial === "string" ? parse(reply.serial) : reply), false, from);
  })();
  going.set(key, asked);
  try {
    return await asked;
  } finally {
    going.delete(key);
  }
}
