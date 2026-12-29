/**
 * TypeScript types as data, as typia gives them, read from the file at build time (see `src/ts_schema.rs`):
 *
 *     import { schemaOf, mock } from "sluurp/schema";
 *     interface Order { item: string; size: "s" | "m" | "l"; count: number; note?: string }
 *     schemaOf<Order>();   // its JSON Schema
 *     mock<Order>();       // an Order with plausible values: { item: "Notebook", size: "m", count: 3 }
 *     mock<Order>(20);     // twenty of them, for a story, a test, a page with nothing in it yet
 *
 * The type is read where the call is written, so it has to be one the file can see: its own `type`s and
 * `interface`s, and the language's (`Date`, `Record`, `Partial`…). The same seed each time: a story or a test
 * sees the same values on every run.
 */

export type Schema = { [key: string]: unknown };

type Issue = { message: string; path?: (string | number)[] };

/** What a Standard Schema says (standardschema.dev): its checker and its JSON Schema. */
export type Standard<T> = {
  "~standard": {
    version: 1;
    vendor: "sluurp";
    validate: (value: unknown) => { value: T } | { issues: Issue[] };
    jsonSchema: { input: () => Schema; output: () => Schema };
    types?: { input: T; output: T };
  };
};

/**
 * The JSON Schema of `T` (filled in when the file is served), and a Standard Schema too: a route's or a hook's
 * `input`, React Hook Form's resolver or `ctx.ai` take it as they take zod's.
 */
export function schemaOf<T = unknown>(schema?: Schema): Schema & Standard<T> {
  const s = schema ?? {};
  Object.defineProperty(s, "~standard", {
    configurable: true,
    value: {
      version: 1,
      vendor: "sluurp",
      validate: (value: unknown) => {
        const issues = check(s, value, []);
        return issues.length ? { issues } : { value: value as T };
      },
      jsonSchema: { input: () => s, output: () => s },
    },
  });
  return s as Schema & Standard<T>;
}

const kind = (v: unknown) => (v === null ? "null" : Array.isArray(v) ? "array" : Number.isInteger(v) ? "integer" : typeof v);

/** Where `value` does not fit `s`: the keywords schemaOf writes. */
function check(s: Schema, value: unknown, path: (string | number)[]): Issue[] {
  const at = (message: string) => [{ message, path }];
  if ("const" in s && value !== s.const) return at(`Expected ${JSON.stringify(s.const)}.`);
  if (Array.isArray(s.enum) && !s.enum.includes(value)) return at(`Expected one of ${s.enum.map((e) => JSON.stringify(e)).join(", ")}.`);
  if (Array.isArray(s.anyOf)) {
    const tries = (s.anyOf as Schema[]).map((o) => check(o, value, path));
    return tries.some((t) => !t.length) ? [] : tries.sort((a, b) => a.length - b.length)[0]!;
  }
  if (Array.isArray(s.allOf)) return (s.allOf as Schema[]).flatMap((o) => check(o, value, path));
  const k = kind(value);
  const types = (Array.isArray(s.type) ? s.type : s.type ? [s.type] : []) as string[];
  if (types.length && !types.some((t) => t === k || (t === "number" && k === "integer"))) return at(`Expected ${types.join(" or ")}, got ${k}.`);
  if (typeof value === "string") {
    if (typeof s.minLength === "number" && value.length < s.minLength) return at(`At least ${s.minLength} characters.`);
    if (typeof s.maxLength === "number" && value.length > s.maxLength) return at(`At most ${s.maxLength} characters.`);
    if (typeof s.pattern === "string" && !new RegExp(s.pattern, "u").test(value)) return at(`Does not match ${s.pattern}.`);
    if (s.format === "email" && !/^[^@\s]+@[^@\s]+\.[^@\s]+$/.test(value)) return at("Expected an email address.");
    if (s.format === "date-time" && Number.isNaN(Date.parse(value))) return at("Expected a date and time.");
  }
  if (typeof value === "number") {
    if (typeof s.minimum === "number" && value < s.minimum) return at(`At least ${s.minimum}.`);
    if (typeof s.maximum === "number" && value > s.maximum) return at(`At most ${s.maximum}.`);
  }
  if (Array.isArray(value)) {
    if (typeof s.minItems === "number" && value.length < s.minItems) return at(`At least ${s.minItems} items.`);
    if (typeof s.maxItems === "number" && value.length > s.maxItems) return at(`At most ${s.maxItems} items.`);
    const pre = (s.prefixItems as Schema[] | undefined) ?? [];
    return value.flatMap((v, i) => {
      const item = pre[i] ?? (s.items as Schema | undefined);
      return item ? check(item, v, [...path, i]) : [];
    });
  }
  if (k === "object") {
    const o = value as Record<string, unknown>;
    const props = (s.properties as Record<string, Schema> | undefined) ?? {};
    const missing = ((s.required as string[] | undefined) ?? []).filter((r) => o[r] === undefined).map((r) => ({ message: "Required.", path: [...path, r] }));
    const inner = Object.entries(o).flatMap(([key, v]) => {
      if (key in props) return check(props[key]!, v, [...path, key]);
      if (s.additionalProperties === false) return [{ message: "Not expected here.", path: [...path, key] }];
      if (s.additionalProperties && typeof s.additionalProperties === "object") return check(s.additionalProperties as Schema, v, [...path, key]);
      return [];
    });
    return [...missing, ...inner];
  }
  return [];
}

const FIRST = ["Ann", "Bart", "Carla", "Dmitri", "Edna", "Farid", "Greta", "Hugo", "Ines", "Jonas", "Kira", "Lars"];
const LAST = ["Moreau", "Novak", "Okafor", "Petrov", "Quinn", "Rossi", "Sato", "Tanaka", "Ulrich", "Varga"];
const WORDS = ["notebook", "garden", "river", "lamp", "window", "harbour", "meadow", "copper", "lantern", "orchard", "compass", "ribbon"];
const CITIES = ["Lisbon", "Oslo", "Kyoto", "Porto", "Ghent", "Cluj", "Tartu", "Bergen"];

const cap = (w: string) => w[0].toUpperCase() + w.slice(1);

/** Values for a schema, from a seeded sequence. */
function maker(seed: number) {
  let s = seed >>> 0 || 1;
  const rand = () => {
    s = (s + 0x6d2b79f5) >>> 0;
    let t = s;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
  const int = (lo: number, hi: number) => lo + Math.floor(rand() * (hi - lo + 1));
  const pick = <V>(list: V[]) => list[int(0, list.length - 1)];

  const text = (name: string, format?: string): string => {
    const n = name.toLowerCase();
    if (format === "date-time" || /(^|_)(date|at|on|when)$|created|updated|birth/.test(n)) return new Date(Date.UTC(2026, int(0, 11), int(1, 28), int(8, 18), int(0, 59))).toISOString();
    if (format === "email" || n.includes("email")) return `${pick(FIRST).toLowerCase()}.${pick(LAST).toLowerCase()}@example.com`;
    if (format === "uri" || /url|link|href|website/.test(n)) return `https://example.com/${pick(WORDS)}`;
    if (n === "id" || n.endsWith("id")) return Math.floor(rand() * 36 ** 8).toString(36).padStart(8, "0");
    if (/first/.test(n)) return pick(FIRST);
    if (/last|surname/.test(n)) return pick(LAST);
    if (/name|author|owner|user|person/.test(n)) return `${pick(FIRST)} ${pick(LAST)}`;
    if (/city|town|place/.test(n)) return pick(CITIES);
    if (/phone/.test(n)) return `+32 4${int(10, 99)} ${int(10, 99)} ${int(10, 99)} ${int(10, 99)}`;
    if (/colou?r/.test(n)) return pick(["red", "green", "blue", "amber", "teal"]);
    if (/desc|note|body|text|comment|summary|bio|message/.test(n)) return `${cap(pick(WORDS))} by the ${pick(WORDS)}, near the ${pick(WORDS)}.`;
    return cap(pick(WORDS));
  };
  const number = (name: string, integer: boolean): number => {
    const n = name.toLowerCase();
    if (/price|cost|amount|total/.test(n)) return integer ? int(1, 500) : int(100, 50000) / 100;
    if (/age/.test(n)) return int(6, 90);
    if (/year/.test(n)) return int(2000, 2030);
    if (/percent|rate|score/.test(n)) return int(0, 100);
    return integer || rand() < 0.7 ? int(1, 20) : int(10, 1000) / 10;
  };

  const value = (s: Schema, name = ""): unknown => {
    if ("const" in s) return s.const;
    if (Array.isArray(s.enum)) return pick(s.enum);
    if (Array.isArray(s.anyOf)) {
      const real = (s.anyOf as Schema[]).filter((o) => o.type !== "null");
      return value(real.length && rand() < 0.85 ? pick(real) : pick(s.anyOf as Schema[]), name);
    }
    if (Array.isArray(s.allOf)) return Object.assign({}, ...(s.allOf as Schema[]).map((o) => value(o, name)));
    switch (s.type) {
      case "string": return text(name, s.format as string | undefined);
      case "number": return number(name, false);
      case "integer": return number(name, true);
      case "boolean": return rand() < 0.5;
      case "null": return null;
      case "array": {
        const pre = (s.prefixItems as Schema[] | undefined) ?? [];
        if (pre.length) return pre.map((p, i) => value(p, `${name}${i}`));
        const n = Math.max(Number(s.minItems ?? 1), int(1, 4));
        return Array.from({ length: n }, () => value((s.items as Schema) ?? {}, name.replace(/s$/, "")));
      }
      case "object": {
        const out: Record<string, unknown> = {};
        const required = new Set((s.required as string[] | undefined) ?? []);
        for (const [k, p] of Object.entries((s.properties as Record<string, Schema>) ?? {})) {
          if (required.has(k) || rand() < 0.7) out[k] = value(p, k);
        }
        if (s.additionalProperties && typeof s.additionalProperties === "object") {
          for (let i = 0; i < 2; i++) out[pick(WORDS)] = value(s.additionalProperties as Schema, name);
        }
        return out;
      }
    }
    return text(name);
  };
  return value;
}

/** A value of `T`, or `count` of them, with plausible values (filled in when the file is served). */
export function mock<T>(): T;
export function mock<T>(count: number): T[];
export function mock<T>(schema: Schema, count?: number): T;
export function mock<T>(schema?: Schema | number, count?: number): T | T[] {
  const s = typeof schema === "object" && schema ? schema : {};
  const n = typeof schema === "number" ? schema : count;
  const value = maker(7);
  return (n === undefined ? value(s) : Array.from({ length: n }, () => value(s))) as T | T[];
}
