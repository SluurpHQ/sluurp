/**
 * Server code: functions, jobs, views and hooks.
 *
 * Types only. Nothing is imported at run time — the server erases these
 * imports along with every other annotation — so a file says
 *
 *     import type { Ctx, Reply } from "sluurp/server";
 *
 * and the editor checks what it does with `ctx` while QuickJS never sees it.
 *
 * Every call into the database is synchronous: the host blocks and hands back
 * a value. `await` in front of one is harmless and reads naturally beside code
 * that does await, which is why the examples use it, but the result is never a
 * promise.
 */

declare module "sluurp/server" {
  /** Every record has these, whatever its collection adds. */
  export interface BaseRecord {
    id: string;
    created_at: string;
    updated_at: string;
    /** Who made it and who changed it last: an id, empty for the system. */
    created_by: string;
    updated_by: string;
  }

  /** A record whose fields are not described: anything beyond the base. */
  export type AnyRecord = BaseRecord & Record<string, unknown>;

  /** Who is asking. Every field is empty for an anonymous caller. */
  export interface Auth {
    id: string | null;
    collection: string | null;
    email: string | null;
    superuser: boolean;
  }

  export interface ListQuery {
    page?: number;
    perPage?: number;
    /** `-created,name`: a leading minus sorts descending. */
    sort?: string;
    /** The same filter language as the REST API and the rules. */
    filter?: string;
  }

  export interface Page<T> {
    page: number;
    perPage: number;
    totalItems: number;
    totalPages: number;
    items: T[];
  }

  /** What a record may be written with: its own fields, never the base ones. */
  export type Draft<T> = Partial<Omit<T, keyof BaseRecord>>;

  /**
   * One collection, as the caller. Its rules apply: a function runs as
   * whoever called it, a job as the system.
   */
  export interface Collection<T extends BaseRecord = AnyRecord> {
    list(query?: ListQuery): Page<T>;
    getOne(id: string): T;
    create(data: Draft<T>): T;
    update(id: string, data: Draft<T>): T;
    /**
     * The record matching `match` given `set`, or one made of both: `upsert({ person, feed }, { at: ctx.now() })`.
     * With a unique index on `match`'s fields, two at once make one record: the second updates it.
     */
    upsert(match: Draft<T>, set?: Draft<T>): T;
    delete(id: string): null;
    /**
     * Delete every record matching `filter` that the delete rule allows, in
     * one transaction, and say how many went. An empty filter is refused
     * rather than read as "everything".
     */
    deleteMany(filter: string): number;
    count(filter?: string): number;
  }

  /** What a transaction's block is handed. */
  export interface Scope {
    /** A collection, as whoever acts; run as the system, reads may be made as somebody else: `{ as: "anyone" }` or `{ as: "caller" }`. */
    collection<T extends BaseRecord = AnyRecord>(name: string, options?: { as?: "anyone" | "caller" }): Collection<T>;
    auth: Auth;
    project: string;
  }

  /** The `ctx` a function, a job or a view receives. */
  export interface Ctx extends Scope {
    /** The HTTP method; `CRON` for a job run by its schedule or by hand. */
    method: string;
    query: Record<string, string>;
    body: unknown;
    /** A page's own URL; empty anywhere else. */
    url: string;
    /** Segments matched out of a route's path. */
    params: Record<string, string>;
    /**
     * All of the block or none of it. Reads inside see the writes made
     * inside; throwing anywhere rolls every one of them back. Does not nest.
     */
    transaction<R>(work: (tx: Scope) => R): R;
    /**
     * Send a letter through the project's mail settings, in a function or a
     * job: `true` if it went, `false` where mail is not set up.
     */
    mail(letter: { to: string; subject: string; text: string }): boolean;
    /** A place in the app (`#/grades`) as a whole link, for a letter. */
    link(path: string): string;
    /** Who is asking, for an HTTP call. */
    /** Who is asking, for an HTTP call: the address, and the request's headers by lower-case name (never its credentials). An answer may set its own: `{ status, body, headers }`. */
    request: { ip: string | null; headers: Record<string, string> };
    /** A project setting of this plugin's own (`content.locales`), kept as text: run as the system. */
    setSetting(key: string, value: string): boolean;
    /** Whether the caller passes a rule, written as a collection's are ("" is anyone); run as the system, as somebody else. */
    rule(rule: string, as?: { id: string; collection: string }): boolean;
    /** Payments started as the caller of an HTTP call; once paid, the plugin's `queues/paid` is given `{ payment, ref }`. */
    payments: { start(p: { payee: string; cents: number; what: string; back: string; ref: string }): { id: string; url: string } };
    /** Who has pinned a thing (`pinnedBy("page", id)`), run as the system. */
    pinnedBy(kind: string, id: string): string[];
    /** Whether one more for `key` stays within `count` in `seconds` (counted if so). */
    limit(key: string, count?: number, seconds?: number): boolean;
    /** Collections themselves: `create` only in code run as the system (`runAs = "system"`). */
    collections: {
      get(name: string): unknown | null;
      create(definition: unknown): unknown;
      /** Run as the system: the fields or rules it should end up with. */
      update(name: string, patch: { schema?: unknown[]; rules?: Record<string, string | null> }): unknown;
      delete(name: string): boolean;
    };
    /** What is wrong with a rule as written, or null when it compiles. */
    ruleError(rule: string): string | null;
    /** Now, as Sluurp stores times (RFC 3339). */
    now(): string;
    /** A new id, as records have. */
    newId(): string;
    /** A document change log, kinds named for the plugin (`_pages`), run as the system. */
    documents: {
      log(kind: string, id: string, entry: { row: unknown; who?: string; reason?: string | null; action?: string; at?: string }, keep?: number): number;
      list(kind: string, id: string): { seq: number; at: string; who: string; reason?: string | null; action: string; row: any }[];
      clear(kind: string, id: string): boolean;
    };
  }

  export type Handler = (ctx: Ctx) => unknown;

  /** Paths and methods to handlers, as Express has them: `router().get("/:name", show)`. */
  export interface Router {
    get(path: string, ...handlers: Handler[]): Router;
    post(path: string, ...handlers: Handler[]): Router;
    put(path: string, ...handlers: Handler[]): Router;
    patch(path: string, ...handlers: Handler[]): Router;
    delete(path: string, ...handlers: Handler[]): Router;
    all(path: string, ...handlers: Handler[]): Router;
  }

  /**
   * A function or a job answering with a status. Anything else it returns is
   * the body itself, with a 200.
   */
  export interface Reply {
    status: number;
    body: unknown;
  }

  /**
   * A module in `functions/`: a handler per method (`export function GET`, `POST`…), or a default
   * export, a function or a `router()`.
   */
  export interface FunctionModule {
    /** A filter over `@request.auth`, checked before the function runs. */
    rule?: string;
    method?: string;
    /** `"system"`: its collection calls stop being subject to the caller's rules. */
    runAs?: "system";
    default?: Handler | Router;
    GET?: Handler;
    POST?: Handler;
    PUT?: Handler;
    PATCH?: Handler;
    DELETE?: Handler;
  }

  /** A module in `jobs/`. */
  export interface JobModule {
    /** Five cron fields in UTC, or `@hourly`, `@daily`, `@weekly`, `@monthly`. */
    schedule: string;
    default: (ctx: Ctx) => unknown;
  }

  // ------------------------------------------------------------ views

  /** Markup that is already safe, from `raw(...)`. */
  export interface Raw {
    __raw: string;
  }

  /** What `html` makes: the literal parts and the escaped values, apart. */
  export interface Template {
    s: string[];
    d: string[];
  }

  export type Html = (statics: TemplateStringsArray, ...values: unknown[]) => Template;

  /** A module in `views/`, holding state `S`. */
  export interface ViewModule<S> {
    rule?: string;
    /** Collections whose changes re-run `refresh` for every open session. */
    watch?: string[];
    mount(ctx: Ctx, params: Record<string, unknown>): S;
    refresh?(state: S, ctx: Ctx): S;
    handle?(event: string, payload: unknown, state: S, ctx: Ctx): S;
    render(state: S, html: Html): Template;
  }

  // ------------------------------------------------------------ hooks

  /** Reads inside a hook. They bypass collection rules, on purpose. */
  export interface HookDb {
    count(collection: string, filter?: string): number;
    list<T extends BaseRecord = AnyRecord>(collection: string, query?: ListQuery): Page<T>;
    first<T extends BaseRecord = AnyRecord>(collection: string, query?: ListQuery): T | null;
    get<T extends BaseRecord = AnyRecord>(collection: string, id: string): T;
  }

  /** The one argument every hook export receives. */
  export interface HookContext<T extends BaseRecord = AnyRecord> {
    collection: string;
    event: "beforeCreate" | "beforeUpdate" | "beforeDelete" | "candidates";
    record: T;
    previous: T | null;
    auth: Auth;
    /** For `candidates`: the relation field being picked for. */
    field?: string;
    /** For `candidates`: what has been typed so far. */
    term?: string;
    db: HookDb;
    /** Refuse the write with a 403 and this message. Never returns. */
    reject(message?: string): never;
    transaction<R>(work: (scope: { db: HookDb }) => R): R;
  }

  /**
   * A before-write hook. Returning a record replaces the one being written;
   * returning nothing lets it through as it was.
   */
  export type Hook<T extends BaseRecord = AnyRecord> = (
    context: HookContext<T>,
  ) => Draft<T> | void | Promise<Draft<T> | void>;
}

/** Opt out of escaping, in a view, for a value that really is markup. */
declare function raw(markup: unknown): import("sluurp/server").Raw;

/** A WebAssembly module imported by server code (`import engine from "./engine.wasm"`), run on Wasmtime. */
declare module "*.wasm" {
  const module: {
    /** An export called with numbers, in a new instance. */
    call(name: string, ...args: number[]): number | Promise<number>;
    /** A WASI program run to its end: what it was given on stdin, what it wrote. */
    run(options?: { args?: string[]; stdin?: string; env?: Record<string, string> }): Promise<{ stdout: string; stderr: string; code?: number }>;
  };
  export default module;
}

/** An answer with a status, thrown from anywhere in a handler: `throw new HttpError(400, "a page needs a name")`. */
declare class HttpError extends Error {
  constructor(status: number, message: string);
  status: number;
}

/** Server code's `fetch`, with Sluurp's own option. */
interface RequestInit {
  /**
   * Reach public addresses only, whatever the server lets its own code reach. Use it for an address somebody else
   * gave, such as a link a user posted, so it can never point the server at itself or your private network.
   */
  publicOnly?: boolean;
}

/** Paths and methods to handlers, in server code: `export default router().get("/", list).post("/:name", save)`. */
declare function router(): import("sluurp/server").Router;

/**
 * Inside a `"use server"` function in a page: the request's context, as a
 * function in `functions/` gets it as `ctx`. Only there — the body never
 * runs in the browser.
 */
declare const server: import("sluurp/server").Ctx;

declare module "sluurp/rpc" {
  /** What a `"use server"` function's body becomes in the browser. Not called by hand. */
  export function call(path: string, name: string, args: unknown[]): Promise<unknown>;
}
