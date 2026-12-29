/**
 * Local copies of collections, kept current by the server: `sluurp/sync`.
 *
 *     import { Sync } from "sluurp/sync";
 *     const sync = new Sync();
 *     const marks = sync.shape<Grade>("grades", { filter: 'class = "class4a0000000"' });
 *
 *     <ul>{() => marks.rows().map((g) => <li>{g.value}</li>)}</ul>
 *     await marks.update(id, { value: 8 }, { reason: "Re-marked" });   // shown at once
 *
 * A *shape* is a collection narrowed by a filter. The server sends its rows,
 * then every change to them, over one WebSocket for all of a page's shapes
 * (see `src/sync.rs`): no fetching, no refetching, no patching a list by
 * hand, and never an older row over a newer one. Every row arrives through
 * the collection's rules, as the person signed in.
 *
 * The rows live in a *store*: by default a plain one, a map and a signal,
 * nothing to download.
 *
 * Writes go through the ordinary API, and show at once: the change is put
 * over the rows before the server answers, and taken back if it says no.
 */

import { Sluurp } from "sluurp";
import { effect, signal } from "@sluurp/twist/signals";

type Row = { id: string } & Record<string, unknown>;

/* ---------------------------------------------------- rows from a schema */

type Bare<T> = T extends `${infer B}!` ? B : T;
type Scalar<T> = T extends "number" ? number : T extends "bool" ? boolean : T extends "json" ? unknown : string;
/** A field's value: its type; `null` too where it is not required, but a bool is always true or false. */
type ValueOf<F> = F extends `${string}!`
  ? Scalar<Bare<F>>
  : F extends string
    ? F extends "bool" ? boolean : Scalar<F> | null
    : F extends { type: infer T; required: true }
      ? Scalar<T>
      : F extends { type: infer T }
        ? T extends "bool" ? boolean : Scalar<T> | null
        : unknown;

/**
 * A row's type, from a collection in an inline schema, so its fields are
 * written once. The schema needs `as const`, which keeps `"text!"` a type
 * rather than any string; `import type` keeps the route out of the island:
 *
 *     // routes/index.tsx
 *     export const schema = { todos: { fields: { title: "text!", done: "bool" }, rules: "" } } as const;
 *
 *     // islands/todos.tsx
 *     import type { RowOf } from "sluurp/sync";
 *     import type { schema } from "../routes/index.tsx";
 *     type Todo = RowOf<typeof schema.todos>; // { id: string; title: string; done: boolean }
 */
export type RowOf<C extends { readonly fields: object }> = { id: string } & {
  -readonly [K in keyof C["fields"]]: ValueOf<C["fields"][K]>;
};

/** Where a shape's rows are kept. */
export interface Store<T extends Row = Row> {
  /** Everything the server has for the shape, in place of what was there. */
  reset(rows: T[]): void;
  upsert(row: T): void;
  delete(key: string): void;
  /** The rows, read reactively. */
  rows(): T[];
  /** Whether it holds this row (for answering a read of one from what is held). */
  has?(id: string): boolean;
}

/**
 * Where kept rows are: IndexedDB, one database for the page's origin, a
 * record per shape (by its `keep` key, which names the person, collection
 * and filter). Not `localStorage`: a year of a school's marks is megabytes,
 * past what that holds, and writing it there stops the page while it does.
 * Signing out deletes the database (see the client's `logout`).
 */
const KEPT_DB = "sluurp-sync";
/** The most rows a shape keeps on the device; past that, it keeps none. */
export const KEEP_AT_MOST = 2000;
const KEPT = "kept";
let keptDb: Promise<IDBDatabase | null> | null = null;
function openKept(): Promise<IDBDatabase | null> {
  keptDb ??= new Promise((resolve) => {
    try {
      const request = indexedDB.open(KEPT_DB, 1);
      request.onupgradeneeded = () => request.result.createObjectStore(KEPT);
      request.onsuccess = () => resolve(request.result);
      request.onerror = () => resolve(null);
      request.onblocked = () => resolve(null);
    } catch {
      resolve(null);
    }
  });
  return keptDb;
}
async function readKept<T>(key: string): Promise<T[] | null> {
  const db = await openKept();
  if (!db) return null;
  return new Promise((resolve) => {
    try {
      const get = db.transaction(KEPT, "readonly").objectStore(KEPT).get(key);
      get.onsuccess = () => resolve(Array.isArray(get.result) ? (get.result as T[]) : null);
      get.onerror = () => resolve(null);
    } catch {
      resolve(null);
    }
  });
}
async function writeKept(key: string, rows: unknown[]): Promise<void> {
  const db = await openKept();
  try {
    db?.transaction(KEPT, "readwrite").objectStore(KEPT).put(rows, key);
  } catch {
    /* full, or not allowed: kept for this visit only */
  }
}
// Kept rows used to be in localStorage: what is left of them there goes.
try {
  for (const key of Object.keys(localStorage)) if (key.startsWith("sluurp.sync:")) localStorage.removeItem(key);
} catch {
  /* no storage */
}

/**
 * The default store: a map, and a signal that says when it changed.
 *
 * Given a `keep` key, its rows are also kept in the browser (IndexedDB) and
 * shown from there on the next visit, as soon as they are read — unless the
 * server's have come first — so a refresh shows the list, not an empty one,
 * while the socket connects.
 */
export function memoryStore<T extends Row>(keep?: string, cellOf: (id: string) => Cell<T> = ownCell<T>()): Store<T> {
  // Which rows it holds, and when that changes: a row entering or leaving.
  // What each row holds is in its own cell, shared with every other shape
  // that holds it (see `Sync.row`): a changed row notifies what read that row,
  // and nothing that did not.
  const byId = new Map<string, Cell<T>>();
  const version = signal(0);
  // Whether the server has said what the rows are: kept ones never go over those.
  let told = false;
  if (keep && typeof indexedDB !== "undefined") {
    readKept<T>(keep).then((rows) => {
      if (told || !rows?.length) return;
      for (const row of rows) put(row);
      version.set(version.peek() + 1);
    });
  }
  // Written a moment after the last change, not on every one: a burst of
  // changes is one write of the whole list.
  // Only while small: a copy on the device is worth it for a short list,
  // not for a year of a school's marks, which the server sends again anyway.
  let timer: ReturnType<typeof setTimeout> | undefined;
  const save = () => {
    if (!keep) return;
    clearTimeout(timer);
    timer = setTimeout(() => void writeKept(keep, byId.size <= KEEP_AT_MOST ? [...byId.values()].map((c) => c.peek()).filter(Boolean) : []), 250);
  };
  const bump = () => {
    version.set(version.peek() + 1);
    save();
  };
  /** The row into its cell, if it says anything new; whether it is new to this shape. */
  function put(row: T): boolean {
    let cell = byId.get(row.id);
    const entering = !cell;
    if (!cell) {
      cell = cellOf(row.id);
      byId.set(row.id, cell);
    }
    const was = cell.peek();
    if (!was || JSON.stringify(was) !== JSON.stringify(row)) cell.set(row);
    return entering;
  }
  return {
    reset(rows) {
      told = true;
      const next = new Set(rows.map((r) => r.id));
      let moved = [...byId.keys()].some((id) => !next.has(id));
      for (const id of [...byId.keys()]) if (!next.has(id)) byId.delete(id);
      for (const row of rows) moved = put(row) || moved;
      if (moved) version.set(version.peek() + 1);
      save();
    },
    upsert(row) {
      if (put(row)) version.set(version.peek() + 1);
      save();
    },
    delete(key) {
      if (byId.delete(key)) bump();
    },
    has: (id) => byId.has(id),
    // Read afresh, not cached: a change shows to whoever reads next, at once.
    // Reading the rows is reading each: a list rendered from them is re-rendered
    // when one changes, what reads one row (`Sync.row`) only when that does.
    rows: () => {
      version();
      const out: T[] = [];
      for (const cell of byId.values()) {
        const row = cell();
        if (row) out.push(row);
      }
      return out;
    },
  };
}

/** A row's own signal: what it holds now, `undefined` until it is known. */
type Cell<T> = ReturnType<typeof signal<T | undefined>>;
/** Cells of its own, for a store not in a `Sync`'s graph. */
function ownCell<T>(): (id: string) => Cell<T> {
  const cells = new Map<string, Cell<T>>();
  return (id) => {
    let cell = cells.get(id);
    if (!cell) cells.set(id, (cell = signal<T | undefined>(undefined)));
    return cell;
  };
}

/**
 * Rows in a shape's `sort` order (`-created_at,title`), every time they are
 * read: as the server sends them, as they were kept, and as they change here
 * alike, so a list is in the same order before and after a reload. A row made
 * here and not yet on the server has no `created_at`, and is the newest.
 */
function sorted<T extends Row>(rows: T[], sort?: string): T[] {
  const keys = (sort ?? "").split(",").map((k) => k.trim()).filter(Boolean).map((k) => (k.startsWith("-") ? [k.slice(1), -1] as const : [k.replace(/^\+/, ""), 1] as const));
  if (!keys.length) return rows;
  const valueOf = (row: T, field: string) => {
    const v = row[field];
    if ((v === undefined || v === null || v === "") && (field === "created_at" || field === "updated_at")) return "\uffff";
    return v;
  };
  return [...rows].sort((a, b) => {
    for (const [field, direction] of keys) {
      const x = valueOf(a, field);
      const y = valueOf(b, field);
      if (x === y) continue;
      if (x === undefined || x === null) return 1;
      if (y === undefined || y === null) return -1;
      return (x < y ? -1 : 1) * direction;
    }
    return 0;
  });
}

/* ---------------------------------------------- filters answered here */

/**
 * A filter (`status = "open" && votes > 2`) asked of a row here, as SQLite
 * would answer it on the server (`src/storage/filter.rs`): what lets a list
 * be answered from rows already held, and a write show in every list it
 * belongs to before the server has said so.
 *
 * Only where the answer is sure to be the server's: anything it cannot be
 * sure of — a relation path, a `@request` value other than who is signed in,
 * a number compared with words, a `%` in a pattern — is left to the server
 * (`matcher` answers `null`, or a test that throws `Unsure`).
 */
export class Unsure extends Error {}

type Val = string | number | null;
type Side = { col: string } | { val: Val };
type Node =
  | { k: "and" | "or"; a: Node; b: Node }
  | { k: "not"; e: Node }
  | { k: "cmp"; l: Side; op: string; r: Side }
  | { k: "in"; l: Side; values: Val[]; neg: boolean };
type Tok = { t: "id" | "str" | "num" | "op" | "ctx" | "&&" | "||" | "(" | ")" | "," | "!" | "lit"; v?: unknown };

function lexFilter(s: string): Tok[] | null {
  const out: Tok[] = [];
  let i = 0;
  while (i < s.length) {
    const c = s[i];
    if (/\s/.test(c)) i++;
    else if (c === "(" || c === ")" || c === ",") { out.push({ t: c }); i++; }
    else if (c === "!" && s.slice(i + 1).trimStart().startsWith("(")) { out.push({ t: "!" }); i++; }
    else if (s.startsWith("&&", i) || s.startsWith("||", i)) { out.push({ t: s.slice(i, i + 2) as "&&" }); i += 2; }
    else if (c === '"' || c === "'") {
      let v = "";
      i++;
      for (;;) {
        if (i >= s.length) return null;
        if (s[i] === c) { i++; break; }
        if (s[i] === "\\") { v += s[i + 1] ?? "\\"; i += 2; } else v += s[i++];
      }
      out.push({ t: "str", v });
    } else if (/[0-9]/.test(c) || (c === "-" && /[0-9]/.test(s[i + 1] ?? ""))) {
      const m = /^-?[0-9][0-9.]*/.exec(s.slice(i))!;
      const n = Number(m[0]);
      if (Number.isNaN(n)) return null;
      out.push({ t: "num", v: n });
      i += m[0].length;
    } else if (c === "@") {
      const m = /^@[A-Za-z0-9_.]*/.exec(s.slice(i))!;
      out.push({ t: "ctx", v: m[0] });
      i += m[0].length;
    } else if (/[A-Za-z_]/.test(c)) {
      const m = /^[A-Za-z_][A-Za-z0-9_]*(?:\.[A-Za-z_][A-Za-z0-9_]*)*/.exec(s.slice(i))!;
      const w = m[0];
      out.push(w === "true" || w === "false" ? { t: "lit", v: w === "true" ? 1 : 0 } : w === "null" ? { t: "lit", v: null } : { t: "id", v: w });
      i += w.length;
    } else {
      const op = ["?!=", "!=", ">=", "<=", "!~", "^=", "$=", "?=", "?~", "=", ">", "<", "~"].find((o) => s.startsWith(o, i));
      if (!op) return null;
      out.push({ t: "op", v: op });
      i += op.length;
    }
  }
  return out;
}

/** The filter as a tree, or `null` where the server's answer cannot be had here (see `Unsure`). */
function parseFilter(filter: string, me: string | null): Node | null {
  const toks = lexFilter(filter);
  if (!toks) return null;
  let at = 0;
  const peek = () => toks[at];
  const fail = () => { throw new Unsure(); };
  const operand = (): Side => {
    const tok = toks[at++] ?? fail();
    if (tok.t === "id") return String(tok.v).includes(".") ? fail() : { col: String(tok.v) };
    if (tok.t === "ctx") return tok.v === "@request.auth.id" ? { val: me } : fail();
    if (tok.t === "str" || tok.t === "num" || tok.t === "lit") return { val: tok.v as Val };
    return fail();
  };
  const comparison = (): Node => {
    const l = operand();
    const neg = peek()?.t === "id" && peek()?.v === "not" && toks[at + 1]?.t === "id" && toks[at + 1]?.v === "in";
    if (neg || (peek()?.t === "id" && peek()?.v === "in")) {
      at += neg ? 2 : 1;
      if (toks[at++]?.t !== "(") fail();
      const values: Val[] = [];
      for (;;) {
        const v = operand();
        if (!("val" in v)) fail();
        values.push((v as { val: Val }).val);
        const sep = toks[at++];
        if (sep?.t === ")") break;
        if (sep?.t !== ",") fail();
      }
      return { k: "in", l, values, neg };
    }
    const op = toks[at++];
    if (op?.t !== "op") fail();
    const r = operand();
    // A comparison with null other than = and != is refused by the server.
    if ((("val" in l && l.val === null) || ("val" in r && r.val === null)) && op.v !== "=" && op.v !== "!=") fail();
    return { k: "cmp", l, op: String(op.v), r };
  };
  const term = (): Node => {
    if (peek()?.t === "!") {
      at++;
      if (peek()?.t !== "(") fail();
      return { k: "not", e: term() };
    }
    if (peek()?.t === "(") {
      at++;
      const inner = expr();
      if (toks[at++]?.t !== ")") fail();
      return inner;
    }
    return comparison();
  };
  // `&&` and `||` alike, left to right, as the server reads them.
  const expr = (): Node => {
    let left = term();
    while (peek()?.t === "&&" || peek()?.t === "||") {
      const k = toks[at++].t === "&&" ? "and" : "or";
      left = { k, a: left, b: term() };
    }
    return left;
  };
  try {
    if (!toks.length) return null;
    const node = expr();
    return at === toks.length ? node : null;
  } catch {
    return null;
  }
}

const lowerAscii = (s: string) => s.replace(/[A-Z]/g, (c) => c.toLowerCase());
const typeOf = (v: unknown) => (typeof v === "number" ? "n" : typeof v === "string" ? "s" : "x");
/** A row's field, as SQLite holds it: a bool as 1 or 0. */
function fieldOf(row: Record<string, unknown>, col: string): unknown {
  if (!(col in row)) throw new Unsure();
  const v = row[col];
  return typeof v === "boolean" ? (v ? 1 : 0) : v === undefined ? null : v;
}
function ordered(a: unknown, op: string, b: unknown): boolean {
  if (typeOf(a) === "x" || typeOf(a) !== typeOf(b)) throw new Unsure();
  const x = a as string | number, y = b as string | number;
  switch (op) {
    case "=": return x === y;
    case "!=": return x !== y;
    case ">": return x > y;
    case ">=": return x >= y;
    case "<": return x < y;
    case "<=": return x <= y;
  }
  throw new Unsure();
}
/** `a LIKE %b%`, ASCII letters in any case, as SQLite's LIKE. */
function like(a: unknown, b: unknown, where: "in" | "start" | "end", literal: boolean): boolean {
  if (typeof a !== "string" || (typeof b !== "string" && typeof b !== "number")) throw new Unsure();
  const needle = lowerAscii(String(b));
  if (!literal && /[%_]/.test(needle)) throw new Unsure();
  const hay = lowerAscii(a);
  return where === "start" ? hay.startsWith(needle) : where === "end" ? hay.endsWith(needle) : hay.includes(needle);
}
/** A field's values as a list: a JSON array, else the one value. */
function listOf(v: unknown): unknown[] {
  if (Array.isArray(v)) return v.map((x) => (typeof x === "boolean" ? (x ? 1 : 0) : x));
  if (typeof v === "string" && v.startsWith("[")) {
    try {
      const parsed = JSON.parse(v);
      if (Array.isArray(parsed)) return listOf(parsed);
    } catch { /* words, not a list */ }
  }
  return [v];
}
/** Two known values, folded as the server folds them. */
function folded(a: Val, op: string, b: Val): boolean {
  if (a === null || b === null) return op === "=" ? a === b : op === "!=" ? a !== b : false;
  if (typeOf(a) !== typeOf(b)) return op === "!=" || op === "!~";
  if (op === "~" || op === "!~") return typeof a === "string" ? (op === "~") === a.includes(String(b)) : op === "!~";
  return ordered(a, op, b);
}

/** `true`, `false` or, for a NULL in the way, `null`: SQL's three answers. */
function evalNode(n: Node, row: Record<string, unknown>): boolean | null {
  switch (n.k) {
    case "and": {
      const a = evalNode(n.a, row), b = evalNode(n.b, row);
      return a === false || b === false ? false : a === null || b === null ? null : true;
    }
    case "or": {
      const a = evalNode(n.a, row), b = evalNode(n.b, row);
      return a === true || b === true ? true : a === null || b === null ? null : false;
    }
    case "not": {
      const e = evalNode(n.e, row);
      return e === null ? null : !e;
    }
    case "in": {
      if (!n.values.length) return n.neg;
      if ("val" in n.l) return n.values.includes(n.l.val) !== n.neg;
      const v = fieldOf(row, n.l.col);
      if (v === null) return null;
      if (n.values.some((x) => x !== null && typeOf(x) !== typeOf(v))) throw new Unsure();
      return n.values.includes(v as Val) !== n.neg;
    }
    case "cmp": {
      let { l, op, r } = n;
      if ("val" in l && "val" in r) return folded(l.val, op, r.val);
      if ("val" in l) [l, r, op] = [r, l, ({ ">": "<", ">=": "<=", "<": ">", "<=": ">=" } as Record<string, string>)[op] ?? op];
      const v = fieldOf(row, (l as { col: string }).col);
      if ("col" in r) {
        const w = fieldOf(row, r.col);
        if (v === null || w === null) return null;
        if (op === "~" || op === "!~") return like(v, w, "in", false) === (op === "~");
        return ordered(v, op, w);
      }
      const lit = r.val;
      if (lit === null) return op === "=" ? v === null : v !== null;
      if (op === "?=" || op === "?!=" || op === "?~") {
        const items = listOf(v);
        if (op === "?~") return items.some((x) => x !== null && like(x, lit, "in", true));
        const hit = items.some((x) => x !== null && ordered(x, "=", lit));
        return op === "?=" ? hit : !hit;
      }
      if (v === null) return null;
      if (typeof v === "object") throw new Unsure();
      if (op === "~" || op === "!~") return like(v, lit, "in", false) === (op === "~");
      if (op === "^=" || op === "$=") return like(v, lit, op === "^=" ? "start" : "end", true);
      return ordered(v, op, lit);
    }
  }
}

/**
 * The filter as a test of a row, or `null` if it cannot be answered here.
 * The test throws `Unsure` for a row it cannot be sure of.
 */
export function matcher(filter: string | undefined, me: string | null = null): ((row: Record<string, unknown>) => boolean) | null {
  if (!filter?.trim()) return () => true;
  const node = parseFilter(filter, me);
  return node ? (row) => evalNode(node, row) === true : null;
}

/** The parts a filter ANDs together, each as a key: a list whose parts are all in another's narrows it. */
function conjuncts(filter: string | undefined, me: string | null): string[] | null {
  if (!filter?.trim()) return [];
  const node = parseFilter(filter, me);
  if (!node) return null;
  const out: string[] = [];
  const walk = (n: Node): void => {
    if (n.k === "and") {
      walk(n.a);
      walk(n.b);
    } else out.push(JSON.stringify(n));
  };
  walk(node);
  return out;
}

/** A change made here, over the rows until the server has it. */
type Pending<T> = { kind: "create"; row: T } | { kind: "update"; id: string; patch: Partial<T> } | { kind: "delete"; id: string };

/** An id the server takes as given, as it does an import's. */
function newId(): string {
  const alphabet = "abcdefghijklmnopqrstuvwxyz0123456789";
  const bytes = crypto.getRandomValues(new Uint8Array(15));
  return Array.from(bytes, (b) => alphabet[b % alphabet.length]).join("");
}

export interface ShapeOptions<T extends Row> {
  filter?: string;
  sort?: string;
  /**
   * The collection as it stood then (`2026-06-30`), for one that keeps its
   * history: its rows once, and nothing after, since the past does not change.
   */
  asOf?: string;
  /**
   * Related records embedded under `expand` (`"pupil,pupil.class"`), and
   * kept current: a change to one of them sends the rows showing it again.
   * The other way too: `"comments_via_post"` is each row's comments, and
   * the object form says which, in what order, how many:
   * `{ comments_via_post: { sort: "-created_at", limit: 3 } }`.
   */
  expand?: string | Record<string, unknown>;
  /**
   * Only the first this many rows in `sort` order: a window, kept full as
   * rows come and go (the newest 50 posts). `loadMore` makes it longer.
   */
  limit?: number;
  store?: Store<T>;
  /**
   * Keep the rows in this browser, so the next visit shows them at once
   * rather than an empty list until the server's arrive. Off by default:
   * they stay on the device after the tab is closed.
   */
  keep?: boolean;
}

/** One collection, narrowed, kept current. */
export class Shape<T extends Row = Row> {
  /** Whether the first rows have arrived. */
  readonly ready = signal(false);
  /** What the server said, when it refused the shape. */
  readonly error = signal<string | null>(null);
  readonly #pending = signal<Pending<T>[]>([]);
  /** Its filter as a test of a row here, where it can be one (see `matcher`). */
  readonly test: ((row: Record<string, unknown>) => boolean) | null;
  /** Whether its first rows were answered here, from a list holding them all, before the server's. */
  answeredHere = false;
  /** A window: whether there are rows past it (see `limit`). */
  readonly hasMore = signal(false);
  /** A window's length now: `limit`, and longer after `loadMore`. */
  limit: number;

  constructor(
    readonly sync: Sync,
    readonly key: string,
    readonly collection: string,
    readonly options: ShapeOptions<T>,
    readonly store: Store<T>,
  ) {
    this.test = options.asOf ? null : matcher(options.filter, sync.me());
    this.limit = Math.max(0, Math.floor(options.limit ?? 0));
  }

  /** A window made longer, by `count` rows (its first length, by default): they arrive and stay current. */
  loadMore(count = this.options.limit ?? 0) {
    if (!this.limit || !this.hasMore.peek()) return;
    this.limit += Math.max(1, count);
    this.sync.grow(this);
  }

  /**
   * The rows, read reactively: what the server has, with what is on its way
   * to it put over it. Read afresh each time, so a write shows at once, in
   * every list it now belongs to and gone from those it left.
   */
  rows(): T[] {
    let rows = this.store.rows();
    if (this.test && !this.options.expand) rows = this.sync.guessed(this.collection, rows, this.test);
    for (const change of this.#pending()) {
      if (change.kind === "create") rows = [...rows.filter((r) => r.id !== change.row.id), change.row];
      else if (change.kind === "update") rows = rows.map((r) => (r.id === change.id ? { ...r, ...change.patch } : r));
      else rows = rows.filter((r) => r.id !== change.id);
    }
    return sorted(rows, this.options.sort);
  }

  /** One row, by its id. */
  get(id: string): T | undefined {
    return this.rows().find((r) => r.id === id);
  }

  async #write<R>(change: Pending<T>, send: () => Promise<R>, settle: (answer: R) => void): Promise<R> {
    this.#pending.set([...this.#pending(), change]);
    try {
      const answer = await send();
      settle(answer);
      return answer;
    } finally {
      this.#pending.set(this.#pending().filter((c) => c !== change));
    }
  }

  /** A new row, shown at once, made under an id chosen here. */
  create(data: Partial<T>, options: { reason?: string } = {}): Promise<T> {
    const row = { ...data, id: (data.id as string) || newId() } as T;
    const api = this.sync.client.collection(this.collection);
    return this.#write({ kind: "create", row }, () => api.create(row, options) as Promise<T>, (made) => this.store.upsert(made));
  }

  update(id: string, patch: Partial<T>, options: { reason?: string } = {}): Promise<T> {
    const api = this.sync.client.collection(this.collection);
    return this.#write({ kind: "update", id, patch }, () => api.update(id, patch, options) as Promise<T>, (changed) => this.store.upsert(changed));
  }

  delete(id: string, options: { reason?: string } = {}): Promise<unknown> {
    const api = this.sync.client.collection(this.collection);
    return this.#write({ kind: "delete", id }, () => api.delete(id, options), () => this.store.delete(id));
  }

  /** Stop keeping it. */
  close() {
    this.sync.drop(this);
  }

  /** @internal What the server says about this shape. */
  receive(message: { t: string; rows?: T[]; row?: T; key?: string; message?: string; more?: boolean }) {
    if (message.t === "snapshot") {
      this.store.reset(message.rows ?? []);
      this.hasMore.set(!!message.more);
      this.error.set(null);
      this.ready.set(true);
    } else if (message.t === "more") this.hasMore.set(!!message.more);
    else if (message.t === "upsert" && message.row) this.store.upsert(message.row);
    else if (message.t === "delete" && message.key) {
      this.store.delete(message.key);
      this.sync.released(this.collection, message.key);
    } else if (message.t === "error") this.error.set(message.message ?? "refused");
  }
}

/**
 * Rows of a collection read reactively, and kept current: the same rows
 * `listAll` answers from (see `synced` in the client), one set however
 * many screens read them.
 *
 *     const marks = live(sluurp.collection("grades"), { filter: `class = "4a"` });
 *     const pupils = live(sluurp.collection("users"), { filter: `class = "4a"` });
 *     const average = computed(() => mean(marks().filter((m) => pupils().some((p) => p.id === m.pupil))));
 *
 * `[]` until they arrive. What is computed from them is recomputed
 * when they change, and only then: a change to another collection, or to
 * a row outside the filter, notifies none of it.
 */
/**
 * One row, read reactively (see `Sync.row`), through the client's sync.
 * `ready()` says whether it is known yet: `undefined` then means there is no
 * such row for you, so "not found" is shown only when it is so, never while
 * the row is on its way. A row no list on the page holds is asked for (a
 * list holding it whole answers at once, see `#answerHere`).
 */
export function liveRow<T extends Row = Row>(collection: { client: Sluurp; name: string }, id: string): (() => T | undefined) & { ready: () => boolean } {
  const read = signal<(() => T | undefined) | null>(null);
  const known = signal(false);
  const client = collection.client as any;
  client.sync().then((sync: Sync) => {
    read.set(sync.row<T>(collection.name, id));
    if (sync.held(collection.name, id)) return known.set(true);
    client.shaped(collection.name, { filter: `id = ${JSON.stringify(id)}` }).then((shape: Shape<T>) => {
      const stop = effect(() => {
        if (!shape.ready() && !shape.error()) return;
        known.set(true);
        queueMicrotask(() => stop());
      });
    }, () => known.set(true));
  }, () => known.set(true));
  return Object.assign(() => read()?.(), { ready: () => known() });
}

export function live<T extends Row = Row>(
  collection: { client: Sluurp; name: string },
  options: { filter?: string; sort?: string; keep?: boolean; expand?: string | Record<string, unknown>; limit?: number } = {},
): (() => T[]) & { ready: () => boolean; error: () => string | null; hasMore: () => boolean; loadMore: (count?: number) => void } {
  const shape = signal<Shape<T> | null>(null);
  (collection.client as any).shaped(collection.name, options).then((s: Shape<T>) => shape.set(s), () => {});
  // Listed for Hawkeye, which shows a part's data beside it: the rows as they are when asked, and whether they are known.
  if (typeof window !== "undefined") {
    const all = ((window as any).__sluurpLive ??= []) as unknown[];
    all.push({ collection: collection.name, options, rows: () => shape.peek()?.rows() ?? [], ready: () => !!shape.peek()?.ready.peek(), from: (globalThis as any).__sluurpAskedBy?.() ?? [] });
    if (all.length > 40) all.shift();
  }
  // `keep`: what this browser had last time, at once, until the server's
  // rows are in (see `ShapeOptions.keep`). `ready()`: whether they are, so
  // an empty list is shown as empty only once it is. `error()`: why the
  // server refused it. With `limit`, `hasMore()` and `loadMore()`: the rows
  // past the window, and the next of them.
  return Object.assign(() => shape()?.rows() ?? [], {
    ready: () => !!shape()?.ready(),
    error: () => shape()?.error() ?? null,
    hasMore: () => !!shape()?.hasMore(),
    loadMore: (count?: number) => shape.peek()?.loadMore(count),
  });
}

/**
 * One connection to the server, for all of a page's shapes: it reconnects
 * by itself, and asks for every shape again when it does.
 */
export class Sync {
  readonly client: Sluurp;
  /** Whether the connection is up. */
  readonly connected = signal(false);
  #shapes = new Map<string, Shape<any>>();
  /** Every row any shape holds, one signal each, by collection and id. */
  #cells = new Map<string, Map<string, Cell<any>>>();
  #socket: WebSocket | null = null;
  #closed = false;
  #wait = 500;
  #next = 0;
  /** Whether a refused connection has had its sign-in asked about. */
  #checked = false;

  constructor(client?: Sluurp) {
    this.client = client ?? new Sluurp();
    this.#open();
  }

  /** A collection, narrowed by `filter`, kept current in `store`. */
  shape<T extends Row = Row>(collection: string, options: ShapeOptions<T> = {}): Shape<T> {
    const key = `s${++this.#next}`;
    if (options.expand && typeof options.expand === "object") options = { ...options, expand: JSON.stringify(options.expand) };
    // Kept per person: rows are as the one signed in may read them, and the
    // next person at this browser must not see the last one's, even for the
    // moment before the server's arrive. Signing out removes them all. Nobody
    // signed in is a person of their own: what they keep is only what anybody
    // may read, so the next visitor may see it too.
    const who = (this.client?.authStore?.record as { id?: string } | null | undefined)?.id || "anyone";
    const kept = options.keep && typeof localStorage !== "undefined" ? `sluurp.sync:${who}:${collection}:${options.filter ?? ""}:${options.sort ?? ""}${options.expand ? `:${options.expand}` : ""}` : undefined;
    // Rows with related records embedded are kept apart from the same rows
    // without: one cell for both, a plain list's update would strip the other's.
    const cells = options.expand ? `${collection}|expand:${options.expand}` : collection;
    const shape = new Shape<T>(this, key, collection, options, options.store ?? memoryStore<T>(kept, (id) => this.#cell<T>(cells, id)));
    this.#answerHere(shape);
    this.#shapes.set(key, shape);
    this.#subscribe(shape);
    return shape;
  }

  /** Who is signed in, for `@request.auth.id` in a filter answered here. */
  me(): string | null {
    return (this.client?.authStore?.record as { id?: string } | null | undefined)?.id ?? null;
  }

  /**
   * A list answered at once from one this page holds whole: one of the same
   * collection whose filter it only narrows (`class = "4A"` of every pupil;
   * `class = "4A" && late = true` of those in 4A), its rows in. Complete, so
   * ready: the server's rows still come, and change nothing that was right.
   */
  #answerHere(shape: Shape<any>) {
    if (!shape.test || shape.options.asOf) return;
    const me = this.me();
    const mine = conjuncts(shape.options.filter, me);
    if (!mine) return;
    for (const held of this.#shapes.values()) {
      if (held.collection !== shape.collection || !held.ready.peek() || held.options.asOf || (held.options.expand ?? "") !== (shape.options.expand ?? "")) continue;
      const theirs = conjuncts(held.options.filter, me);
      if (!theirs?.every((c) => mine.includes(c))) continue;
      // A window holds only its first rows: it answers the same list, as long or shorter, and nothing else.
      if (held.limit && !(theirs.length === mine.length && (held.options.sort ?? "") === (shape.options.sort ?? "") && shape.limit && shape.limit <= held.limit)) continue;
      let rows: any[];
      try {
        rows = sorted(held.store.rows().filter((row) => shape.test!(row)), shape.options.sort);
      } catch {
        continue;
      }
      if (shape.limit) {
        shape.hasMore.set(rows.length > shape.limit || (rows.length === held.limit && held.hasMore.peek()));
        rows = rows.slice(0, shape.limit);
      }
      shape.store.reset(rows);
      shape.answeredHere = true;
      shape.ready.set(true);
      return;
    }
  }

  /** @internal A window made longer (see `Shape.loadMore`). */
  grow(shape: Shape<any>) {
    this.#send({ t: "more", id: shape.key, limit: shape.limit });
  }

  /** Rows written here and not yet heard back from the server, by collection: id → when to forget it. */
  #guesses = new Map<string, Map<string, ReturnType<typeof setTimeout> | 0>>();
  #guessing = signal(0);

  #guess(collection: string, id: string) {
    let ids = this.#guesses.get(collection);
    if (!ids) this.#guesses.set(collection, (ids = new Map()));
    const timer = ids.get(id);
    if (timer) clearTimeout(timer);
    ids.set(id, 0);
    this.#guessing.set(this.#guessing.peek() + 1);
  }

  /** Forgotten, now or `after` a while: time for the server's word on which lists it is in to arrive. */
  #unguess(collection: string, id: string, after = 0) {
    const ids = this.#guesses.get(collection);
    if (!ids?.has(id)) return;
    const timer = ids.get(id);
    if (timer) clearTimeout(timer);
    const forget = () => {
      ids.delete(id);
      this.#guessing.set(this.#guessing.peek() + 1);
    };
    if (after) ids.set(id, setTimeout(forget, after));
    else forget();
  }

  /**
   * @internal A list's rows with this page's writes in it: a row written here
   * leaves the list its filter no longer takes, and joins one it now does.
   */
  guessed<T extends Row>(collection: string, rows: T[], test: (row: Record<string, unknown>) => boolean): T[] {
    this.#guessing();
    const ids = this.#guesses.get(collection);
    if (!ids?.size) return rows;
    const sure = (row: Record<string, unknown>) => {
      try {
        return test(row);
      } catch {
        return null;
      }
    };
    const have = new Set(rows.map((r) => r.id));
    const out = rows.filter((r) => !ids.has(r.id) || sure(r) !== false);
    for (const id of ids.keys()) {
      if (have.has(id)) continue;
      const row = this.#cells.get(collection)?.get(id)?.();
      if (row && sure(row) === true) out.push(row as T);
    }
    return out;
  }

  /**
   * @internal A row about to be made here: in every list it belongs to at
   * once, under an id chosen here (`null` when no list this page holds would
   * show it, and the server chooses). `undo` takes it out again.
   */
  creating(collection: string, data: Record<string, unknown>): { id: string; undo: () => void } | null {
    const row = { ...data, id: (data.id as string) || newId() } as Row;
    const shows = [...this.#shapes.values()].some((s) => {
      if (s.collection !== collection || !s.test || s.options.expand) return false;
      try {
        return s.test(row);
      } catch {
        return false;
      }
    });
    if (!shows) return null;
    const cell = this.#cell<Row>(collection, row.id);
    cell.set(row);
    this.#guess(collection, row.id);
    return {
      id: row.id,
      undo: () => {
        cell.set(undefined);
        this.#unguess(collection, row.id);
      },
    };
  }

  /**
   * One row, read reactively: as the server last said it is, in any shape
   * that holds it — `undefined` while none does. What is computed from
   * it is recomputed when that row changes, and not when any other
   * does: the server says which row changed, and only that row's readers
   * wake.
   *
   *     const a1 = sync.row("cells", "sheet1a1");
   *     const doubled = computed(() => Number(a1()?.value ?? 0) * 2);
   *
   * The row must be in a shape this page holds (`shape`, `live`, a list
   * read with `listAll`) for its changes to be sent here.
   */
  row<T extends Row = Row>(collection: string, id: string): () => T | undefined {
    const cell = this.#cell<T>(collection, id);
    return () => cell();
  }

  /**
   * @internal A write from this page, in the graph at once: every list and
   * every reader of the row sees it before the server has answered. `null`
   * for a delete: the row is gone from every list holding it. Answers what
   * puts the row back as it was, for a write the server refuses.
   */
  optimistic(collection: string, id: string, patch: Record<string, unknown> | null): () => void {
    const cell = this.#cells.get(collection)?.get(id);
    const was = cell?.peek();
    if (!cell || was === undefined) return () => {};
    cell.set(patch === null ? undefined : { ...was, ...patch });
    if (patch !== null) this.#guess(collection, id);
    return () => {
      cell.set(was);
      this.#unguess(collection, id);
    };
  }

  /** @internal The row as the server answered a write: in place of what was guessed. */
  settle(collection: string, row: Row) {
    const cell = this.#cells.get(collection)?.get(row.id);
    if (cell && cell.peek() !== undefined) cell.set(row);
    this.#unguess(collection, row.id, 2000);
  }

  /** @internal The row, if a list this page holds has it: kept current, so as good as asking. */
  held(collection: string, id: string): Row | undefined {
    for (const shape of this.#shapes.values()) {
      if (shape.collection === collection && shape.store.has?.(id)) return this.#cells.get(collection)?.get(id)?.peek();
    }
    return undefined;
  }

  #cell<T>(collection: string, id: string): Cell<T> {
    let cells = this.#cells.get(collection);
    if (!cells) this.#cells.set(collection, (cells = new Map()));
    let cell = cells.get(id);
    if (!cell) cells.set(id, (cell = signal<any>(undefined)));
    return cell as Cell<T>;
  }

  /**
   * @internal A row that left a shape: when no shape of its collection holds
   * it any more, what reads it by itself (`row`, `liveRow`) is told it is gone,
   * not left showing it as it was.
   */
  released(collection: string, id: string) {
    for (const shape of this.#shapes.values()) if (shape.collection === collection && shape.store.has?.(id)) return;
    this.#cells.get(collection)?.get(id)?.set(undefined);
  }

  /** @internal */
  drop(shape: Shape<any>) {
    this.#shapes.delete(shape.key);
    this.#send({ t: "unsub", id: shape.key });
  }

  /** Every shape given up, and the connection closed. */
  close() {
    this.#closed = true;
    // Still connecting: closed once it opens (Firefox reports one closed now as an error the page cannot silence).
    if (typeof WebSocket === "undefined" || this.#socket?.readyState !== WebSocket.CONNECTING) this.#socket?.close();
  }

  #subscribe(shape: Shape<any>) {
    this.#send({ t: "sub", id: shape.key, collection: shape.collection, filter: shape.options.filter ?? "", sort: shape.options.sort ?? "", asOf: shape.options.asOf ?? "", expand: shape.options.expand ?? "", limit: shape.limit });
  }

  #send(message: unknown) {
    if (typeof WebSocket !== "undefined" && this.#socket?.readyState === WebSocket.OPEN) this.#socket.send(JSON.stringify(message));
  }

  #url(): string {
    const url = new URL(`${this.client.baseUrl}/api/sync`, location.href);
    url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
    if (this.client.project) url.searchParams.set("project", this.client.project);
    if (this.client.app) url.searchParams.set("app", this.client.app);
    // A browser cannot set a header on a WebSocket's handshake.
    if (this.client.authStore.token) url.searchParams.set("token", this.client.authStore.token);
    return url.toString();
  }

  #open() {
    // Drawn on the server (its stand-in DOM says so, as sluurp-ui reads it; or no document at all): the page
    // shows no rows yet, and the browser's copy fills it in.
    if (this.#closed || (globalThis as { __sluurp_server?: boolean }).__sluurp_server || typeof document === "undefined") return;
    // Nor on a page from `sluurp static`: no server, and each refused
    // attempt a console error the page cannot silence.
    if (document.querySelector('meta[name="sluurp-static"]')) return;
    const socket = new WebSocket(this.#url());
    this.#socket = socket;
    socket.addEventListener("open", () => {
      if (this.#closed) return void socket.close();
      this.#wait = 500;
      this.connected.set(true);
      for (const shape of this.#shapes.values()) this.#subscribe(shape);
    });
    socket.addEventListener("message", (event) => {
      let message: { t: string; id?: string };
      try {
        message = JSON.parse(String(event.data));
      } catch {
        return;
      }
      if (message.id) this.#shapes.get(message.id)?.receive(message as any);
    });
    let opened = false;
    socket.addEventListener("open", () => (opened = true));
    socket.addEventListener("close", () => {
      this.connected.set(false);
      if (this.#closed) return;
      // Refused before it opened, with a sign-in kept: perhaps one this
      // server does not know (another app's, on this address). Asked about
      // once over the API, whose 401 makes the client forget it, and the
      // next attempt goes as nobody signed in, as a request would.
      if (!opened && this.client.authStore.token && !this.#checked) {
        this.#checked = true;
        this.client.permissions({ refresh: true }).catch(() => {});
      }
      // Again, a little later each time, up to half a minute.
      setTimeout(() => this.#open(), this.#wait);
      this.#wait = Math.min(this.#wait * 2, 30_000);
    });
  }
}
