/**
 * The browser client: `import { Sluurp } from "sluurp"`.
 *
 * Hand-written, like the rest of these. The runtime is plain JavaScript and
 * stays that way — this is the other half of that split, the place a type
 * error is allowed to be loud.
 */

declare module "sluurp" {
  export interface SendOptions {
    method?: string;
    body?: unknown;
    query?: Record<string, unknown>;
    /** Calls the request off when aborted; `send` then rejects with an AbortError. */
    signal?: AbortSignal;
    /** Why the change is made, kept in the record's history beside it. */
    reason?: string;
    /** Tried rather than meant (a search as it is typed): a refusal is an answer, not the page failing. */
    tentative?: boolean;
  }

  export interface AuthStore {
    readonly token: string | null;
    readonly record: any;
    readonly isValid: boolean;
    save(token: string, record: unknown): void;
    clear(): void;
  }

  export class SluurpError extends Error {
    status: number;
    body: any;
    url: string;
    /** True when the server said the token is missing, expired or wrong. */
    readonly isAuthError: boolean;
    /** Signed in, but a rule refused this. */
    readonly isForbidden: boolean;
  }

  /** A field as the server tells it to the person asking. */
  export interface FieldInfo {
    name: string;
    type: "text" | "number" | "bool" | "email" | "url" | "date" | "json" | "select" | "relation" | "file";
    required?: boolean;
    values?: string[];
    relation?: string;
    read: "allow" | "conditional";
    write: "allow" | "conditional" | "deny";
  }

  export interface ListOptions {
    page?: number;
    perPage?: number;
    /** `-created,name`: a leading minus sorts descending. */
    sort?: string;
    filter?: string;
    /** Related records to embed, by field: `author`, or several, `author,tags`. */
    expand?: string;
    /**
     * As the collection stood then — `2026-06-30`, `2026-06-30T17:00:00Z` —
     * for one that keeps its history (`"history": true`).
     */
    asOf?: string;
    /** Leave the total uncounted: `totalItems` and `totalPages` are -1. A page of a large list costs much less. */
    skipTotal?: boolean;
    /**
     * Words to search by meaning: the rows closest to them first, each with
     * its `_score` (1 is the same). By an embeddings model where the AI
     * settings name one, else by the words and their pieces.
     */
    near?: string;
    /** The fields `near` compares, comma separated; the searchable ones when left out. */
    on?: string;
    /** Only the rows these words find, in the collection's searchable fields (its text, unless it says otherwise). */
    search?: string;
  }

  /** Why a write was made, kept with it where the collection keeps history. */
  export interface WriteOptions {
    reason?: string;
  }

  /** One version in a record's history. */
  export interface HistoryEntry<T> {
    seq: number;
    action: "create" | "update" | "delete" | "restore" | "baseline";
    at: string;
    /** Whose change: a user's id, `superuser`, or empty for the system. */
    who: string;
    reason: string | null;
    /** The record as it was then, as you may see it; null for a delete. */
    record: T | null;
    /** What changed from the version before. */
    changes: { field: string; from: unknown; to: unknown }[];
  }

  /** One change in a collection's feed (see `changes`). */
  export interface Change<T> {
    seq: number;
    id: string;
    action: "create" | "update" | "delete" | "restore";
    at: string;
    who: string;
    reason: string | null;
    record: T | null;
  }

  export interface Page<T> {
    page: number;
    perPage: number;
    totalItems: number;
    totalPages: number;
    items: T[];
  }

  /** A file field's server-side transform. */
  export interface FileTransform {
    w?: number;
    h?: number;
    fit?: "contain" | "cover" | "stretch";
    format?: "jpeg" | "png" | "webp";
    q?: number;
  }

  /** What a sign-in answers: a session, or a second factor to ask for. */
  export interface AuthResult<T> {
    token?: string;
    record?: T;
    mfaRequired?: boolean;
    ticket?: string;
  }

  export interface InviteAsk {
    field: string;
    label?: string;
    required?: boolean;
  }

  export interface InviteLink {
    collection: string;
    fields: Record<string, unknown>;
  }

  export interface Invite {
    id: string;
    collection: string;
    email: string;
    fields: Record<string, unknown>;
    invited_by?: string;
    expires?: string;
    collect: InviteAsk[];
    links: InviteLink[];
    accepted?: string;
    created_at: string;
  }

  /** An invitation as its holder sees it, before they have an account. */
  export interface PublicInvite {
    id: string;
    collection: string;
    email: string;
    expires: string | null;
    usable: boolean;
    collect: InviteAsk[];
  }

  /**
   * One collection. `T` is its record type; left out, records are `any`,
   * which is what a screen that does not know the schema has to live with.
   */
  export class CollectionClient<T = any> {
    /** The client it asks through: what `live` and `liveRow` in `sluurp/sync` read. */
    readonly client: Sluurp;
    readonly name: string;
    oauthUrl(provider: string, options?: { redirect?: string }): string;
    fileUrl(id: string, field: string, transform?: FileTransform): string;
    fileObjectUrl(id: string, field: string, transform?: FileTransform): Promise<string>;
    fileText(id: string, field: string, options?: { limit?: number }): Promise<string>;
    srcset(id: string, field: string, widths?: number[], transform?: FileTransform): string;
    list(query?: ListOptions): Promise<Page<T>>;
    listAll(query?: Omit<ListOptions, "page" | "perPage">): Promise<T[]>;
    getOne(id: string): Promise<T>;
    getFirst(filter: string): Promise<T | null>;
    /**
     * The collection's fields as you meet them: each one's type, whether required, its values or relation, and
     * whether you may read and write it. Fields you may not read are left out. Asked once, then kept.
     */
    fields(): Promise<FieldInfo[]>;
    create(data: Partial<T>, options?: WriteOptions): Promise<T>;
    update(id: string, data: Partial<T>, options?: WriteOptions): Promise<T>;
    /** A record's past, newest first. For a collection that keeps its history. */
    history(id: string): Promise<{ items: HistoryEntry<T>[] }>;
    /** One version of a record, by its `seq`. */
    version(id: string, seq: number): Promise<T>;
    /** The record as a version had it — made again if it was deleted. */
    restore(id: string, seq: number, options?: WriteOptions): Promise<T>;
    /** The changes after `since`, in order; `next` to ask from next time. */
    changes(since?: number, options?: { limit?: number }): Promise<{ changes: Change<T>[]; next: number }>;
    upload(id: string, field: string, file: Blob, options?: { name?: string }): Promise<T>;
    createWithFile(
      data: Partial<T>,
      field: string,
      file: Blob,
      options?: { name?: string },
    ): Promise<T>;
    /** Answers the bin entry `sluurp.restore(bin)` undoes it with. */
    delete(id: string, options?: WriteOptions): Promise<{ bin: string }>;
    authWithPassword(identity: string, password: string): Promise<AuthResult<T>>;
    verifyTwoFactor(ticket: string, code: string): Promise<AuthResult<T>>;
    authRefresh(): Promise<AuthResult<T>>;
    readonly twoFactor: {
      status(): Promise<{ enabled: boolean }>;
      setup(): Promise<{ secret: string; uri: string; qr: string }>;
      enable(code: string): Promise<null>;
      disable(code: string): Promise<null>;
    };
    requestPasswordReset(email: string): Promise<null>;
    requestSigninLink(email: string, options?: { redirect?: string }): Promise<null>;
    confirmPasswordReset(token: string, password: string): Promise<null>;
    signUp(
      data: { invite?: string; email?: string; password?: string } & Record<string, unknown>,
    ): Promise<AuthResult<T>>;
    invite(
      email: string,
      options?: {
        fields?: Record<string, unknown>;
        collect?: InviteAsk[];
        links?: InviteLink[];
        expires?: string;
      },
    ): Promise<Invite>;
    invites(): Promise<Invite[]>;
    revokeInvite(id: string): Promise<null>;
  }

  export type Verdict = "allow" | "conditional" | "deny";

  export class Permissions {
    constructor(body?: unknown);
    readonly auth: { id?: string | null; collection?: string | null; superuser?: boolean };
    readonly collections: Record<string, Record<string, Verdict>>;
    verdict(collection: string, action: string): Verdict;
    can(collection: string, action: string): boolean;
    certainly(collection: string, action: string): boolean;
    readonly names: string[];
  }

  export class SluurpSocket {
    /** True while the socket is open. */
    readonly ready: boolean;
    /** Returns a function that stops listening. */
    on(type: string, listener: (message: any) => void): () => void;
    join(topic: string): void;
    leave(topic: string): void;
    send(collection: string, data: unknown): void;
    emit(topic: string, event: string, data?: unknown): void;
    close(): void;
  }

  export class Sluurp {
    /**
     * A plugin's part of the SDK, `sluurp.<name>`, made for each client by `make`, called with the client as
     * `this`. Its types come with the plugin, which adds the member to `Sluurp` (`declare module "sluurp"`).
     */
    static extend(name: string, make: (this: Sluurp) => unknown): void;
    constructor(baseUrl?: string, options?: { project?: string; app?: string; storageKey?: string });
    /** Which of the server's frontends this is: from the page's `<meta name="sluurp-app">`. */
    app: string | null;
    readonly baseUrl: string;
    readonly project: string | null;
    readonly authStore: AuthStore;
    /** Called with the error whenever a request fails with 401. */
    onAuthFailure: ((error: SluurpError) => void) | null;
    send(path: string, options?: SendOptions): Promise<any>;
    collection<T = any>(name: string): CollectionClient<T>;
    /**
     * A read drawn at once from what this browser had last time, then from
     * the server: `apply` gets the kept answer straight away, and the
     * server's when it comes, unless it is the same. Per person; forgotten
     * at `logout()`.
     */
    kept<T>(key: string, load: () => Promise<T>, apply: (value: T) => void): Promise<T>;
    /** Whether `listAll` is answered from rows kept current over the sync socket. On in a browser page. */
    syncedReads: boolean;
    /** The sync shape kept for these rows, made if there is none (what `live` in `sluurp/sync` reads). */
    shaped(collection: string, options?: { filter?: string; sort?: string }): Promise<any>;
    installSuperuser(email: string, password: string, setupCode?: string): Promise<any>;
    storage(): Promise<any>;
    permissions(options?: { refresh?: boolean }): Promise<Permissions>;
    logout(): void;
    health(): Promise<any>;
    invite(id: string): Promise<PublicInvite>;
    /** The feeds and pages somebody keeps in their list; a pinned feed is a subscribed one. */
    socket(options?: Record<string, unknown>): SluurpSocket;
    /** Put back what a delete took: the record, its files, what cascaded, the references it cleared. */
    restore(bin: string): Promise<{ collection: string; id: string }>;
  }


  /**
   * Finish an OAuth round trip: take the token out of the URL and store it.
   */
  export function captureOAuthToken(
    client: Sluurp,
    options?: { collection?: string },
  ): boolean;

  export default Sluurp;
}
