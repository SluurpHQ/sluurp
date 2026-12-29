/**
 * Translations: `t()`, the language, live updates; translating in place is sluurp/i18n's editor, handed in.
 * This module has no user interface of its own, so a React app uses it as it is (`@sluurp/client/i18n`).
 *
 *     import { createI18n } from "sluurp/i18n";
 *     import table from "./i18n.json" with { type: "json" };
 *
 *     export const i18n = createI18n({ table, appName: "My app" });
 *     export const t = i18n.t;
 *     i18n.connect(sluurp);          // once there is a client, for live updates
 *
 *     <h1>{() => t("users|title")}</h1>
 *
 * # The table
 *
 * `i18n.json` is `{"key": {"en": "…", "fr": "…"}, "locales": [...]}`. The
 * server hands every page the file with the published database rows laid
 * over it (see `src/i18n.rs`), so importing it is already importing the
 * current translations. Keys are lower case; `{{name}}` is a placeholder
 * filled from `vars`, `{{app}}` is always the app's name; a `|title`,
 * `|upper` or `|lower` suffix asks for a transform instead of a second entry.
 * A missing entry falls back to English, and then to `?[key.locale]` — a
 * visible marker naming what is missing beats a silent gap.
 *
 * # Reactive
 *
 * `t()` reads two signals: the language, and a version that moves whenever
 * any entry changes. So anything that renders a string re-renders when the
 * language is switched *or* when a translator changes the words, with no
 * reload and no second copy of the page. The arrow is what makes it live:
 * `t("x")` alone is read once, `() => t("x")` is read again on change.
 *
 * # Live
 *
 * `connect(client)` opens a socket subscribed to `_translations` and
 * `_translation_sessions`. A published row changing — a session applied by
 * somebody in another country — lands in every open page at once. A
 * translator who has picked a session also gets that session's drafts laid
 * over the published text, and nobody else does: drafts are the translators'
 * by rule, so the server never sends them anywhere else.
 *
 * # Translating in place
 *
 * A translator switches `translating` on and the page becomes the editor.
 * Every string `t()` hands out is remembered with the key that produced it,
 * so a click on any text can be traced back to the key(s) behind it — no
 * markup in the page, no attributes on every label. The click is taken in
 * the capture phase and never reaches the page, so a link does not navigate
 * and a menu does not open; with translate mode off none of this runs.
 *
 * The editor has a field per language. Typing previews in the page at once
 * (a local overlay), is broadcast to the others in the session as `typing`,
 * and is saved as a draft 400ms after the last keystroke. Who else is on
 * which entry is said on the socket topic `i18n:<session>` — `editing`
 * `{key, locale, who, name}` on focus, `idle` `{who}` on leaving — the same
 * protocol the dashboard's translation screen speaks, so the two see each
 * other. After a save, `saved` `{key, locale, text, who, name}`; now and
 * then `here` `{who, name}`, and `bye` on leaving — which is how the bar
 * knows who is in the session and the page can outline, in each person's
 * colour, what they have open. In translate mode every element showing a
 * `t()` string is outlined too: a scan of text and attributes against what
 * `t()` handed out, redone at most once a frame when the page changes.
 *
 * # A session's link
 *
 * `?translation=<id>.<signature>` on the app opens that session for
 * whoever holds it. A translator is simply in it. Anybody else is a guest:
 * they give a name once (kept in the browser), see the drafts live, and may
 * edit in translate mode — writes carry the link — but cannot apply or
 * discard. Drafts are hidden from a guest's record events by rule, so they
 * hear of saves through `saved` on the topic, and poll every 5s besides.
 */

import { signal, computed, effect, untrack } from "@sluurp/twist/signals";
import type { Signal } from "@sluurp/twist/signals";
import type { Sluurp, SluurpSocket } from "sluurp";

/** The collection every entry lives in, published and drafted. */
export const TRANSLATIONS = "_translations";
/** The collection translation sessions live in. */
export const SESSIONS = "_translation_sessions";

/** `{key: {locale: text}}`, with `locales` naming the languages. */
export type Table = Record<string, unknown> & { locales?: readonly string[] };

export type Transform = "title" | "upper" | "lower";
export type Vars = Record<string, string | number>;

export interface Session {
  id: string;
  name: string;
  status: "open" | "applied" | "discarded";
  created_by?: string;
  closed_by?: string;
  created_at?: string;
  /** The signed link that opens this session in the app, for anybody. */
  link?: string;
}

/** Somebody else, on one entry. */
export interface Editing {
  who: string;
  name: string;
  key: string;
  locale: string;
}

/** Somebody in the session, as the bar shows them. */
export interface Peer {
  who: string;
  name: string;
  /** Theirs on every page: the outline on what they edit, their initials. */
  color: string;
}

/** A colour per person, the same wherever they are seen. */
export function colorOf(who: string): string {
  let hash = 0;
  for (const c of who) hash = (hash * 31 + c.charCodeAt(0)) | 0;
  return `hsl(${Math.abs(hash) % 360} 70% 45%)`;
}

export interface I18nOptions {
  /** The in-page translation editor, given what it works with; what it hands back puts it on the page. */
  editor?: (core: EditorCore) => () => void;
  /** The imported `i18n.json`. */
  table: Table;
  /** The client, when there already is one; otherwise call `connect` later. */
  client?: Sluurp | null;
  /** Prefix for what is remembered in the browser: `<key>.language`, `<key>.session`. */
  storageKey?: string;
  /** What `{{app}}` becomes. */
  appName?: string;
  /**
   * The SHA-256 of the `i18n.json` the page was bundled with (`sluurp:i18n-version`): the server then sends its table
   * only when what it publishes is different.
   */
  version?: string;
  /** The language an entry falls back to. English, as the tables are written. */
  fallback?: string;
  /**
   * Languages fetched when they are chosen rather than shipped in `table`: each one's texts by key. The table then
   * holds only what the page shows first (its fallback language); a reader of another one waits for `ready`.
   */
  languages?: Record<string, () => Promise<Record<string, string>>>;
}

export interface I18n {
  /** One string, reactive. */
  t(key: string | null | undefined, vars?: Vars): string;
  /** The current language. Setting it re-renders every string. */
  locale: Signal<string>;
  setLocale(locale: string): void;
  /** Settled once the current language's texts are here (at once, unless they come from `languages`). */
  ready: Promise<void>;
  /** The languages the table has, in its order. */
  readonly locales: readonly string[];
  /** Moves whenever any entry changes; `t()` reads it. */
  version: Signal<number>;
  /** An entry's raw text in one language, placeholders unfilled. */
  text(key: string, locale: string): string | undefined;

  /**
   * Words that come with code loaded later (a plugin's, a screen's): added under the app's own table, which still
   * wins where it says a word differently. What is drawn with them is drawn again.
   */
  add(table: Record<string, unknown>): void;

  /** Open a socket for live updates and find out whether this person translates. */
  connect(client: Sluurp | null): Promise<void>;
  /** Superuser or `translator` role; known after `connect`. */
  canTranslate: Signal<boolean>;
  /** Translate mode: clicks on text open the editor. */
  translating: Signal<boolean>;
  setTranslating(on: boolean): void;
  /** The session drafts go into, or null. */
  session: Signal<string | null>;
  sessions: Signal<Session[]>;
  useSession(id: string | null): Promise<void>;
  createSession(name: string): Promise<Session>;
  /** Publish every draft of the current session. */
  apply(): Promise<void>;
  discard(): Promise<void>;
  /** `{key: {locale: text}}` of the current session's drafts. */
  drafts: Signal<Record<string, Record<string, string>>>;
  /** Who else is on which entry, in the current session. */
  editing: Signal<Editing[]>;
  /** Change one entry: previewed now, broadcast, saved as a draft shortly. */
  edit(key: string, locale: string, text: string): void;
  /** Wait for every pending save. */
  flush(): Promise<void>;
  /** The keys whose rendered text is exactly this. */
  keysFor(rendered: string): string[];
  /** Open the editor on these keys, as a click in translate mode does. */
  open(keys: string[]): void;
  /** The session `?translation=<link>` opened, while it is open. */
  linked: Signal<{ id: string; name: string; link: string } | null>;
  /** In a session by its link, without the translator role. */
  guest: Signal<boolean>;
  /** What a guest is called, remembered in the browser. */
  guestName: Signal<string>;
  setGuestName(name: string): void;
  /** Who else is in the session. */
  present: Signal<Peer[]>;

  /**
   * The languages, each named in itself: `Français`, `Română`. From the
   * table's `endonym` entry when it has one, otherwise from the browser.
   * No flags — a flag is a country, and a language is not.
   */
  languages(): Language[];
  /** A date in the current language: `Intl`, not a table entry. */
  formatDate(value: DateLike, options?: Intl.DateTimeFormatOptions): string;
  formatDateTime(value: DateLike): string;
  formatTime(value: DateLike): string;
  /**
   * The language list and, for somebody who may, translate mode — as items
   * for a kit `DropdownMenu`, so every app's account menu offers the same:
   * `items: [...mine, { separator: true }, ...i18n.menuItems({ heading, translate })]`.
   */
  menuItems(labels: { heading: string; translate: string }): MenuItem[];
  /** The editor translate mode draws, given after the i18n is made: by the app's UI, which the i18n's module may not know. */
  setEditor(editor: (core: EditorCore) => () => void): void;
}

export interface Language {
  value: string;
  /** In itself: `Deutsch`. */
  label: string;
  /** Two letters, where a word will not fit. */
  short: string;
}

/** A date as records carry one: RFC 3339 text, a timestamp, a `Date`. */
export type DateLike = string | number | Date | null | undefined;

/** What `menuItems` gives: the shape of a kit `DropdownItem`. */
export interface MenuItem {
  label?: string;
  heading?: boolean;
  separator?: boolean;
  checked?: boolean;
  onSelect?: () => void;
}

const TRANSFORMS: Record<string, (s: string) => string> = {
  title: (s) => (s ? s[0].toUpperCase() + s.slice(1) : s),
  upper: (s) => s.toUpperCase(),
  lower: (s) => s.toLowerCase(),
};

const browser = typeof document !== "undefined";
const squash = (s: string) => s.replace(/\s+/g, " ").trim();

function stored(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function store(key: string, value: string | null) {
  try {
    if (value === null) localStorage.removeItem(key);
    else localStorage.setItem(key, value);
  } catch {
    /* private window: the choice is simply not remembered */
  }
}

/** What the in-page translation editor works with: the core's state, read as it is when the editor needs it. */
export interface EditorCore {
  options: I18nOptions;
  i18n: I18n;
  locales: string[];
  slot(key: string, locale: string): string;
  drafts: Signal<Record<string, Record<string, string>>>;
  changed(): void;
  text(key: string, locale: string): string | undefined;
  locale: Signal<string>;
  rendered: Map<string, Set<string>>;
  t(key: string | null | undefined, vars?: Vars): string;
  keysFor(shown: string): string[];
  /** Text as it is compared: runs of white space made one space. */
  squash(text: string): string;
  readonly socket: SluurpSocket | null;
  readonly room: string | null;
  translating: Signal<boolean>;
  session: Signal<string | null>;
  sessions: Signal<Session[]>;
  editing: Signal<Editing[]>;
  linked: Signal<{ id: string; name: string; link: string } | null>;
  guest: Signal<boolean>;
  guestName: Signal<string>;
  present: Signal<Peer[]>;
  me(): { who: string; name: string };
  wire(key: string): string;
  useSession(id: string | null): Promise<void>;
  createSession(name: string): Promise<Session>;
  apply(): Promise<void>;
  discard(): Promise<void>;
  saving: Signal<number>;
  edit(key: string, locale: string, value: string): void;
  revert(key: string, locale: string): Promise<void>;
  target: Signal<string[] | null>;
  fields: Map<string, { value: Signal<string>; element?: HTMLElement }>;
  open(keys: string[]): void;
  askName: Signal<boolean>;
  setGuestName(name: string): void;
  setTranslating(on: boolean): void;
  languages(): Language[];
}

export function createI18n(options: I18nOptions): I18n {
  const { table, appName, fallback = "en" } = options;
  const storageKey = options.storageKey ?? "sluurp.i18n";
  const locales = ((table.locales as string[] | undefined) ?? [fallback]).slice();
  for (const l of Object.keys(options.languages ?? {})) if (!locales.includes(l)) locales.push(l);

  // ------------------------------------------------------------ entries
  //
  // Four layers, looked up top down: what is being typed (here or by
  // somebody else in the session), the session's drafts, the published
  // table, and the table the code shipped with. Drafts are kept apart
  // rather than written into the table so that leaving a session is
  // dropping a layer, not undoing edits. The shipped table is kept under
  // the published one because the published one is the app's file: words
  // that come with code — `sluurp/pages`' — are not in it, and reading the
  // server's table must not take them away.

  const base = new Map<string, Record<string, string>>();
  const loadBase = (source: Record<string, unknown>) => {
    base.clear();
    for (const [key, entry] of Object.entries(source)) {
      if (key === "locales" || !entry || typeof entry !== "object" || Array.isArray(entry)) continue;
      base.set(key, { ...(entry as Record<string, string>) });
    }
    for (const l of (source.locales as string[] | undefined) ?? []) {
      if (!locales.includes(l)) locales.push(l);
    }
  };
  loadBase(table);
  const shipped = new Map(base);

  const draftMap = new Map<string, Record<string, string>>();
  const overlay = new Map<string, string>();
  const slot = (key: string, locale: string) => `${key}\n${locale}`;

  const version = signal(0);
  const drafts = signal<Record<string, Record<string, string>>>({});
  const changed = () => {
    drafts.set(Object.fromEntries(draftMap));
    version.set(version.peek() + 1);
    syncFields();
  };

  // A language from `languages`, fetched once: its texts join the shipped table, and every string is said again.
  const fetched = new Map<string, Promise<void>>();
  function fetchLanguage(l: string): Promise<void> {
    const load = options.languages?.[l];
    if (!load) return Promise.resolve();
    let p = fetched.get(l);
    if (!p) {
      p = load().then(
        (texts) => {
          for (const [key, value] of Object.entries(texts)) {
            const entry = shipped.get(key) ?? {};
            entry[l] = value;
            shipped.set(key, entry);
          }
          changed();
        },
        (e) => {
          fetched.delete(l);
          console.warn(`[sluurp] i18n: the ${l} texts could not be loaded`, e);
        },
      );
      fetched.set(l, p);
    }
    return p;
  }

  function text(key: string, locale: string): string | undefined {
    if (options.languages?.[locale] && !fetched.has(locale)) void fetchLanguage(locale);
    const typed = overlay.get(slot(key, locale));
    if (typed !== undefined) return typed || undefined;
    const draft = draftMap.get(key)?.[locale];
    // An emptied draft is a request to take the text out.
    if (draft !== undefined) return draft || undefined;
    return base.get(key)?.[locale] ?? shipped.get(key)?.[locale];
  }

  // ------------------------------------------------------------ language

  function preferred(): string {
    if (!browser) return fallback;
    for (const tag of navigator.languages || [navigator.language || fallback]) {
      const b = String(tag).toLowerCase().split("-")[0];
      if (locales.includes(b)) return b;
    }
    return fallback;
  }

  const languageKey = `${storageKey}.language`;
  const saved = browser ? stored(languageKey) : null;
  const locale = signal(saved && locales.includes(saved) ? saved : preferred());
  // A fetched language is switched to once its texts are here: never a page half in the old one.
  const setLocale = (l: string) => void fetchLanguage(l).then(() => locale.set(l));
  const ready = fetchLanguage(locale.peek());

  if (browser) {
    effect(() => {
      const chosen = locale();
      // `lang` is what a screen reader pronounces by, and what hyphenation uses.
      document.documentElement.lang = chosen;
      store(languageKey, chosen);
    });
  }

  // ------------------------------------------------------------ t()

  /**
   * Rendered text → the keys that produced it. Always kept, cheaply, so that
   * turning translate mode on finds what is already on the screen without
   * re-rendering it. Bounded: a page formatting a thousand dates should not
   * grow this forever.
   */
  const rendered = new Map<string, Set<string>>();
  const remember = (out: string, key: string) => {
    const shown = squash(out);
    if (!shown) return;
    if (rendered.size > 20000) rendered.clear();
    let keys = rendered.get(shown);
    if (!keys) rendered.set(shown, (keys = new Set()));
    keys.add(key);
  };

  function t(key: string | null | undefined, vars: Vars = {}): string {
    if (!key) return "";
    version();
    const current = locale();
    // A transform only when the last `|` names one: text may hold `|` of its own ("id | name | price").
    const whole = String(key);
    const cut = whole.lastIndexOf("|");
    const transform = cut >= 0 && Object.hasOwn(TRANSFORMS, whole.slice(cut + 1)) ? whole.slice(cut + 1) : "";
    const name = transform ? whole.slice(0, cut) : whole;
    let out = text(name, current) ?? text(name, fallback) ?? `?[${name}.${current}]`;
    out = out.replace(/\{\{(\w+)\}\}/g, (whole: string, name_: string) => {
      if (name_ === "app" && appName) return appName;
      return name_ in vars ? String(vars[name_]) : whole;
    });
    out = TRANSFORMS[transform]?.(out) ?? out;
    remember(out, name);
    return out;
  }

  const keysFor = (shown: string) => [...(rendered.get(squash(shown)) ?? [])];

  // ------------------------------------------------------------ live

  let client: Sluurp | null = null;
  let socket: SluurpSocket | null = null;
  let room: string | null = null;

  const canTranslate = signal(false);
  const translating = signal(false);
  const sessionKey = `${storageKey}.session`;
  const session = signal<string | null>(browser ? stored(sessionKey) : null);
  const sessions = signal<Session[]>([]);
  const editing = signal<Editing[]>([]);

  // A session's link: `?translation=<id>.<signature>`. Whoever opens it is
  // in that session — a translator as themselves, anybody else as a guest,
  // who may edit drafts but not apply or discard them.
  const linkToken = browser ? new URLSearchParams(location.search).get("translation") : null;
  const linked = signal<{ id: string; name: string; link: string } | null>(null);
  const guest = signal(false);
  const nameKey = `${storageKey}.name`;
  const guestName = signal(browser ? stored(nameKey) ?? "" : "");
  /** A guest has no account to be known by; this tab's own id stands in. */
  const guestWho = `guest:${Math.random().toString(36).slice(2, 10)}`;
  /** Who else is in the session, as they have said so on the topic. */
  const present = signal<Peer[]>([]);
  const heard = new Map<string, number>();
  let pollTimer: ReturnType<typeof setInterval> | undefined;
  let beatTimer: ReturnType<typeof setInterval> | undefined;
  /** The topic joined: the link's for a guest, the session's for a translator. */
  let joined: string | null = null;
  const mayEdit = () => canTranslate.peek() || guest.peek();

  const me = () => {
    if (guest.peek()) return { who: guestWho, name: guestName.peek() || "Guest" };
    const record = client?.authStore.record ?? {};
    const who: string = record.email ?? record.id ?? "superuser";
    const name: string =
      record.name ||
      [record.first_name, record.family_name].filter(Boolean).join(" ") ||
      who;
    return { who, name };
  };

  /** The latest read of the table: only its answer is taken (an earlier one can answer after it, and then waits for it). */
  let baseAsked = 0;
  let baseRead: Promise<void> = Promise.resolve();

  function reloadBase(): Promise<void> {
    return (baseRead = readBase(++baseAsked));
  }

  async function readBase(asked: number): Promise<void> {
    if (!client) return;
    const out = await client.send("/i18n", options.version ? { query: { have: options.version } } : undefined);
    if (asked !== baseAsked) return baseRead;
    canTranslate.set(!!out.translator);
    // The same as the page was bundled with: what it has stays (its words for the screens it has not shown yet come
    // with their code).
    if (!out.same) loadBase(out.table ?? {});
    changed();
  }

  /**
   * Moves whenever the list is changed here. A read asked for before a
   * change can be answered after it — a session just created, missing from
   * a list fetched a moment earlier — and must not put the old list back.
   */
  let sessionsChanged = 0;

  async function loadSessions() {
    if (!client || !canTranslate.peek()) return sessions.set([]);
    const asked = sessionsChanged;
    const out = await client.send("/i18n/sessions");
    if (asked !== sessionsChanged) return;
    // Only when they differ: read again on every (re)joining, the same list
    // set anew rendered the session picker again under whoever had it open.
    const items = out.items ?? [];
    if (JSON.stringify(items) !== JSON.stringify(sessions.peek())) sessions.set(items);
  }

  /**
   * Drafts heard of while a read was on its way: the read may have been
   * answered before they landed, and must not take them back out.
   */
  const recent = new Map<string, { text: string; at: number }>();
  const heardDraft = (key: string, l: string, value: string) => {
    const entry = draftMap.get(key) ?? {};
    entry[l] = value;
    draftMap.set(key, entry);
    recent.set(slot(key, l), { text: value, at: Date.now() });
  };

  async function loadDrafts() {
    const id = session.peek();
    if (!(client && id && mayEdit())) {
      draftMap.clear();
      changed();
      return;
    }
    {
      const asked = Date.now();
      try {
        const query = guest.peek() ? { link: linkToken } : { session: id };
        const out = await client.send("/i18n", { query });
        if (session.peek() !== id) return;
        draftMap.clear();
        for (const d of out.drafts ?? []) {
          const entry = draftMap.get(d.key) ?? {};
          entry[d.locale] = d.text ?? "";
          draftMap.set(d.key, entry);
        }
        for (const [at, r] of recent) {
          if (r.at < asked - 2000) {
            recent.delete(at);
            continue;
          }
          const [key, l] = at.split("\n");
          const entry = draftMap.get(key) ?? {};
          entry[l] = r.text;
          draftMap.set(key, entry);
        }
      } catch (error: any) {
        // Gone, or not ours to read any more: a link stops working when its
        // session is applied or discarded. Only for the session this read was
        // about, and only when the server said so: a slow read of a session
        // just applied answered after the next one was opened, and closed
        // that one instead — its share link went with it, under a loaded run.
        const gone = [403, 404].includes(error?.status);
        if (gone && session.peek() === id) {
          if (guest.peek()) leaveLink();
          else session.set(null);
        }
      }
    }
    changed();
  }

  /**
   * The socket room for the current session, joined while there is one. A
   * guest joins with the link, which the server turns into the session's
   * room, so the room is `i18n:<id>` for everybody once inside.
   */
  function enterRoom() {
    const id = session.peek();
    const wanted = id && mayEdit() ? `i18n:${id}` : null;
    if (wanted === room) return;
    if (room && joined) {
      socket?.emit(room, "idle", { who: me().who });
      socket?.emit(room, "bye", { who: me().who });
      socket?.leave(joined);
    }
    editing.set([]);
    present.set([]);
    heard.clear();
    clearInterval(beatTimer);
    room = wanted;
    joined = room && guest.peek() && linkToken ? `i18n:${linkToken}` : room;
    if (room && joined) {
      socket?.join(joined);
      const beat = () => room && socket?.emit(room, "here", me());
      // The first, asking: whoever is already here answers, so they are
      // shown now rather than at their next beat, ten seconds on — somebody
      // who had heard this person before (a re-entry, a new socket) would
      // otherwise stay silent, and the list stay empty until then.
      socket?.emit(room, "here", { ...me(), ask: true });
      // Said again now and then, so somebody who arrives later learns who
      // is here, and somebody whose tab died is forgotten.
      beatTimer = setInterval(() => {
        beat();
        const now = Date.now();
        const alive = present.peek().filter((p) => now - (heard.get(p.who) ?? 0) < 30000);
        if (alive.length !== present.peek().length) present.set(alive);
      }, 10000);
    }
  }

  /** Somebody said something on the topic: they are here, by this name. */
  function saw(who: string, name: string | undefined, ask = false) {
    const known = heard.has(who);
    heard.set(who, Date.now());
    const list = present.peek();
    const at = list.find((p) => p.who === who);
    if (!at) present.set([...list, { who, name: name || who, color: colorOf(who) }]);
    else if (name && at.name !== name) present.set(list.map((p) => (p.who === who ? { ...p, name } : p)));
    // A newcomer does not know who was here first; nor does somebody back.
    if ((!known || ask) && room) socket?.emit(room, "here", me());
  }
  let installEditor: () => void = () => {};

  function leaveLink() {
    clearInterval(pollTimer);
    pollTimer = undefined;
    linked.set(null);
    guest.set(false);
    translating.set(false);
    session.set(null);
    draftMap.clear();
    overlay.clear();
    enterRoom();
    changed();
  }

  /** Open the session a link names. False when the link is no good. */
  async function joinLink(): Promise<boolean> {
    if (!client || !linkToken) return false;
    let out: any;
    try {
      out = await client.send("/i18n", { query: { link: linkToken } });
    } catch {
      return false;
    }
    const about = out.session ?? {};
    linked.set({ id: about.id, name: about.name ?? "", link: linkToken });
    if (out.translator) {
      canTranslate.set(true);
      await loadSessions().catch(() => {});
      await useSession(about.id);
    } else {
      guest.set(true);
      session.set(about.id);
      enterRoom();
      await loadDrafts();
      // Drafts are the translators' by rule, so a guest hears no record
      // events for them: the topic's `saved` is the fast path, this the
      // one that cannot be missed.
      clearInterval(pollTimer);
      pollTimer = setInterval(() => loadDrafts().catch(() => {}), 5000);
    }
    installEditor();
    return true;
  }

  function onRecord(event: any) {
    const record = event.record ?? {};
    if (event.collection === SESSIONS) {
      loadSessions().catch(() => {});
      if (record.id === session.peek() && record.status && record.status !== "open") {
        if (linked.peek()) leaveLink();
        else useSession(null);
      }
      return;
    }
    if (event.collection !== TRANSLATIONS) return;
    // A deletion carries only the id, so which entry it was is not known
    // here: read the layers again rather than guess.
    if (event.action === "delete" || record.key === undefined) {
      reloadBase().then(loadDrafts).catch(() => {});
      return;
    }
    // Rows of every app in the project arrive here; a mounted app's keys
    // carry its name (`reports::title`), and the rest are the root app's.
    // The dashboard's are a project of their own, so it has no prefix.
    const app = client?.app && client.app !== "_admin" ? `${client.app}::` : "";
    const stored = String(record.key);
    if (app ? !stored.startsWith(app) : stored.includes("::")) return;
    const key = stored.slice(app.length);
    const { locale: l, text: value = "" } = record;
    if (!record.session) {
      const entry = base.get(key) ?? {};
      if (value) entry[l] = value;
      else delete entry[l];
      base.set(key, entry);
      if (!locales.includes(l)) locales.push(l);
    } else if (record.session === session.peek()) {
      heardDraft(key, l, value);
    } else {
      return;
    }
    // What was being typed has landed; the overlay can go unless the
    // person has typed on since.
    if (overlay.get(slot(key, l)) === value) overlay.delete(slot(key, l));
    changed();
  }

  /**
   * A key as it goes over the session's topic: with its app, since one
   * session may be translating the app at `/` and `/reports/` at once, and
   * `title` in one is not `title` in the other. The same `<app>::` the
   * server stores a mounted app's keys under.
   */
  const scope = () => (client?.app && client.app !== "_admin" ? `${client.app}::` : "");
  const wire = (key: string) => scope() + key;
  const unwire = (key: unknown): string | null => {
    if (typeof key !== "string") return null;
    const mine = scope();
    if (mine) return key.startsWith(mine) ? key.slice(mine.length) : null;
    return key.includes("::") ? null : key;
  };

  function onEmit(event: any) {
    if (!room || event.topic !== room) return;
    const data = { ...(event.data ?? {}) };
    // Another app's entry is not one of ours, whatever it is called.
    if (data.key !== undefined) {
      const key = unwire(data.key);
      if (key === null) return;
      data.key = key;
    }
    if (!data.who || data.who === me().who) return;
    const others = editing.peek().filter((e) => e.who !== data.who);
    const known = present.peek().find((p) => p.who === data.who);
    const name: string = data.name || known?.name || data.who;
    if (event.event === "bye") {
      heard.delete(data.who);
      present.set(present.peek().filter((p) => p.who !== data.who));
      editing.set(others);
      return;
    }
    saw(data.who, data.name, data.ask === true);
    const onEntry = typeof data.key === "string" && typeof data.locale === "string";
    if (event.event === "editing" && onEntry) {
      editing.set([...others, { who: data.who, name, key: data.key, locale: data.locale }]);
    } else if (event.event === "idle") {
      editing.set(others);
    } else if (event.event === "typing" && onEntry) {
      // Typing is being on the entry, whether or not the focus was announced.
      if (!editing.peek().some((e) => e.who === data.who && e.key === data.key)) {
        editing.set([...others, { who: data.who, name, key: data.key, locale: data.locale }]);
      }
      overlay.set(slot(data.key, data.locale), String(data.text ?? ""));
      changed();
    } else if (event.event === "saved" && onEntry) {
      const value = String(data.text ?? "");
      heardDraft(data.key, data.locale, value);
      if (overlay.get(slot(data.key, data.locale)) === value) overlay.delete(slot(data.key, data.locale));
      changed();
    } else if (event.event === "reverted" && onEntry) {
      dropDraft(data.key, data.locale);
    }
  }

  async function connect(next: Sluurp | null) {
    socket?.close();
    socket = null;
    room = null;
    client = next;
    if (!client) {
      canTranslate.set(false);
      return;
    }
    socket = client.socket({ subscribe: [TRANSLATIONS, SESSIONS] });
    socket.on("record", onRecord);
    socket.on("emit", onEmit);
    // After a reconnection, what was said while away was told to nobody:
    // read again. Not on the first join: a page asks for nothing it does
    // not need, and a translation published while it loaded shows on the
    // next one.
    const mine = socket;
    let back = false;
    socket.on("joined", async () => {
      if (socket !== mine) return;
      if (!back) {
        back = true;
        return;
      }
      // Back in the room: said again, and asking, because whoever spoke
      // while this socket was away was heard by nobody here.
      if (room) socket.emit(room, "here", { ...me(), ask: true });
      await flush().catch(() => {});
      await reloadBase().catch(() => {});
      await loadSessions().catch(() => {});
      await loadDrafts().catch(() => {});
    });
    try {
      await reloadBase();
    } catch {
      canTranslate.set(false);
    }
    if (linkToken && (await joinLink())) return;
    if (!canTranslate.peek()) {
      translating.set(false);
      draftMap.clear();
      changed();
      return;
    }
    await loadSessions().catch(() => {});
    if (!sessions.peek().some((s) => s.id === session.peek() && s.status === "open")) {
      session.set(null);
    }
    await loadDrafts();
    enterRoom();
  }

  /** Which call to `useSession` is the latest: an earlier one still waiting gives way. */
  let switching = 0;

  async function useSession(id: string | null) {
    const mine = ++switching;
    await flush();
    // Overtaken while the drafts went out: a session applied, then a new one
    // opened before the apply had finished — the apply's closing came after,
    // and closed the new session, its room and its share link with it.
    if (mine !== switching) return;
    overlay.clear();
    recent.clear();
    draftMap.clear();
    session.set(id || null);
    store(sessionKey, id || null);
    enterRoom();
    await loadDrafts();
  }

  async function createSession(name: string): Promise<Session> {
    if (!client) throw new Error("not connected");
    const created: Session = await client.send("/i18n/sessions", { method: "POST", body: { name } });
    sessionsChanged++;
    sessions.set([created, ...sessions.peek().filter((s) => s.id !== created.id)]);
    await useSession(created.id);
    return created;
  }

  async function apply() {
    const id = session.peek();
    if (!client || !id) return;
    await flush();
    await client.send(`/i18n/sessions/${encodeURIComponent(id)}/apply`, { method: "POST" });
    // Closed by its record already, as it was applied — and maybe another
    // opened since, before this answer came: that one stays.
    if (session.peek() === id) await useSession(null);
    await reloadBase().catch(() => {});
    await loadSessions().catch(() => {});
  }

  async function discard() {
    const id = session.peek();
    if (!client || !id) return;
    pending.forEach((p) => clearTimeout(p.timer));
    pending.clear();
    await client.send(`/i18n/sessions/${encodeURIComponent(id)}/discard`, { method: "POST" });
    if (session.peek() === id) await useSession(null);
    await loadSessions().catch(() => {});
  }

  // ------------------------------------------------------------ editing

  interface Pending { timer: ReturnType<typeof setTimeout>; save: () => Promise<void> }
  const pending = new Map<string, Pending>();
  const inflight = new Set<Promise<void>>();
  const saving = signal(0);

  /** What a guest's write carries: the link, and the name they gave. */
  const credentials = () => (guest.peek() ? { link: linkToken, name: me().name } : {});

  function edit(key: string, l: string, value: string) {
    overlay.set(slot(key, l), value);
    changed();
    const id = session.peek();
    if (!id || !client || !mayEdit()) return;
    if (room) socket?.emit(room, "typing", { key: wire(key), locale: l, text: value, ...me() });
    const at = slot(key, l);
    const was = pending.get(at);
    if (was) clearTimeout(was.timer);
    const save = () => {
      pending.delete(at);
      const done = client!
        .send("/i18n/entries", { method: "PUT", body: { session: id, key, locale: l, text: value, ...credentials() } })
        .then(() => {
          // Said on the topic: a guest hears of nobody's save any other way.
          if (room) socket?.emit(room, "saved", { key: wire(key), locale: l, text: value, ...me() });
          // Kept in step without waiting for the socket, which may be slower
          // than the answer or not open at all.
          heardDraft(key, l, value);
          if (overlay.get(at) === value) overlay.delete(at);
          changed();
        })
        .catch((error: unknown) => console.warn("translation not saved", error))
        .finally(() => {
          inflight.delete(done);
          saving.set(inflight.size);
        });
      inflight.add(done);
      saving.set(inflight.size);
      return done;
    };
    pending.set(at, { timer: setTimeout(save, 400), save });
  }

  async function flush() {
    for (const p of [...pending.values()]) {
      clearTimeout(p.timer);
      p.save();
    }
    await Promise.all([...inflight]);
  }

  /** Forget one draft here: the entry reads as published again. */
  function dropDraft(key: string, l: string) {
    const entry = draftMap.get(key);
    if (entry) {
      delete entry[l];
      if (!Object.keys(entry).length) draftMap.delete(key);
    }
    overlay.delete(slot(key, l));
    recent.delete(slot(key, l));
    changed();
  }

  /**
   * Undo this session's edit to one entry: the draft goes, the published
   * text is back, and everybody in the session is told — a deleted row sends
   * no event of its own.
   */
  async function revert(key: string, l: string) {
    const id = session.peek();
    if (!id || !client) return;
    const at = slot(key, l);
    const was = pending.get(at);
    if (was) {
      clearTimeout(was.timer);
      pending.delete(at);
    }
    await Promise.all([...inflight]);
    await client.send("/i18n/entries", { method: "DELETE", body: { session: id, key, locale: l, ...credentials() } });
    dropDraft(key, l);
    if (room) socket?.emit(room, "reverted", { key: wire(key), locale: l, who: me().who });
    const field = fields.get(at);
    if (field) field.value.set(text(key, l) ?? "");
  }

  // ------------------------------------------------------------ the editor

  const target = signal<string[] | null>(null);
  const fields = new Map<string, { value: Signal<string>; element?: HTMLElement }>();
  function syncFields() {
    for (const [at, field] of fields) {
      if (field.element && field.element === document.activeElement) continue;
      const [key, l] = at.split("\n");
      const now = text(key, l) ?? "";
      if (field.value.peek() !== now) field.value.set(now);
    }
  }

  function open(keys: string[]) {
    fields.clear();
    target.set(keys.length ? keys : null);
  }

  const askName = signal(false);

  function setGuestName(name: string) {
    const clean = name.trim().slice(0, 60);
    guestName.set(clean);
    store(nameKey, clean || null);
    if (room) socket?.emit(room, "here", me());
  }

  function setTranslating(on: boolean) {
    if (on && !mayEdit()) return;
    // A guest is asked for a name first: it is what the others see.
    if (on && guest.peek() && !guestName.peek()) {
      installEditor();
      askName.set(true);
      return;
    }
    translating.set(on);
    if (on) installEditor();
    else {
      target.set(null);
      if (room) socket?.emit(room, "idle", { who: me().who });
    }
  }

  const languages = (): Language[] => {
    const own = (base.get("endonym") ?? {}) as Record<string, string>;
    return locales.map((id) => {
      let label = own[id];
      if (!label) {
        try {
          label = new Intl.DisplayNames([id], { type: "language" }).of(id) ?? id;
          label = label[0].toUpperCase() + label.slice(1);
        } catch {
          label = id;
        }
      }
      return { value: id, label, short: id.toUpperCase() };
    });
  };
  const formatDate = (value: DateLike, options: Intl.DateTimeFormatOptions = { dateStyle: "medium" }) => {
    if (value === null || value === undefined || value === "") return "";
    const date = new Date(value);
    if (Number.isNaN(date.getTime())) return String(value);
    return new Intl.DateTimeFormat(locale(), options).format(date);
  };
  const menuItems = (labels: { heading: string; translate: string }): MenuItem[] => [
    ...(canTranslate() ? [{ label: labels.translate, onSelect: () => setTranslating(true) }, { separator: true }] : []),
    { heading: true, label: labels.heading },
    ...languages().map((l) => ({ label: l.label, checked: locale() === l.value, onSelect: () => setLocale(l.value) })),
  ];

  const i18n: I18n = {
    setEditor,
    languages,
    formatDate,
    formatDateTime: (value) => formatDate(value, { dateStyle: "medium", timeStyle: "short" }),
    formatTime: (value) => formatDate(value, { timeStyle: "short" }),
    menuItems,
    t,
    locale,
    setLocale,
    ready,
    locales,
    version,
    text,
    add(more) {
      for (const [key, entry] of Object.entries(more)) {
        if (key === "locales" || !entry || typeof entry !== "object" || Array.isArray(entry)) continue;
        shipped.set(key, { ...(entry as Record<string, string>), ...shipped.get(key) });
      }
      version.set(version.peek() + 1);
    },
    connect,
    canTranslate,
    translating,
    setTranslating,
    session,
    sessions,
    useSession,
    createSession,
    apply,
    discard,
    drafts,
    editing,
    edit,
    flush,
    keysFor,
    open,
    linked,
    guest,
    guestName,
    setGuestName,
    present,
  };

  // The editor, when there is one: put on the page the first time translate mode or a link needs it.
  function setEditor(editor: (core: EditorCore) => () => void) {
    if (!browser) return;
    installEditor = editor({
      options, i18n, locales, slot, drafts, changed, text, locale, rendered, t, keysFor, squash,
      get socket() { return socket; },
      get room() { return room; },
      translating, session, sessions, editing, linked, guest, guestName, present, me, wire,
      useSession, createSession, apply, discard, saving, edit, revert, target, fields, open,
      askName, setGuestName, setTranslating, languages,
    });
    // Already wanted (a link opened, translate mode on) before the editor came.
    if (translating.peek() || linked.peek()) installEditor();
  }
  if (options.editor) setEditor(options.editor);

  if (options.client) connect(options.client);
  return i18n;
}
