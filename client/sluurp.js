/**
 * Sluurp browser client.
 *
 * Served by the Sluurp binary at `/sluurp.js`, so a frontend can use it with
 * no build step:
 *
 *     import { Sluurp } from "/sluurp.js";
 *     const sluurp = new Sluurp();
 *     await sluurp.collection("users").authWithPassword(email, password);
 *     const page = await sluurp.collection("absences").list({ filter: 'morning = true' });
 *
 * It is a thin wrapper: every method maps onto one request, and errors carry
 * the server's status and message rather than being flattened into a string.
 */

/**
 * Pick up a token left by a provider sign-in.
 *
 * The server returns to the page with the token in the fragment, which is
 * never sent to a server. This reads it, keeps it, and removes it from the
 * address bar so a copied link does not carry a session with it.
 *
 * Returns true when a sign-in was completed by this call.
 *
 *     const client = new Sluurp();
 *     if (captureOAuthToken(client)) location.reload();
 */
export function captureOAuthToken(client, { collection = "users" } = {}) {
  const fragment = new URLSearchParams(location.hash.slice(1));
  const token = fragment.get("token");
  const failed = fragment.get("error");

  if (token || failed) {
    fragment.delete("token");
    fragment.delete("error");
    const rest = fragment.toString();
    history.replaceState(null, "", `${location.pathname}${location.search}${rest ? `#${rest}` : ""}`);
  }
  if (!token) return false;

  client.authStore.save(token, null);
  // The record is fetched rather than trusted from the URL, so what the app
  // shows is what the server says this token is.
  client
    .collection(collection)
    .authRefresh()
    // No password here: the encryption keys are made, or opened, with a passkey.
    .then((out) => client.e2eKeys((e2e) => e2e.signedInWithoutPassword(client, out.record.id)))
    .catch(() => client.logout());
  return true;
}

/** Reads on their way, by address and caller: see `send`. */
const READING = new Map();

/**
 * A server being updated (starting up, or a swarm node mid-upgrade) answers 503 with Retry-After: the request
 * did nothing, so it is asked again once the time is up, for up to two minutes. A read is also asked again when
 * the server cannot be reached at all (a restart); a write only on that 503, so nothing is done twice. While
 * anything waits, the page says so (see `notice`).
 */
/** What a page may have in flight kept alive (browsers allow 64 KiB in all), and how much it has. */
const KEEPALIVE_BYTES = 60_000;
let carried = 0;

async function updating(first, again, method, signal, base) {
  const until = Date.now() + 120_000;
  let attempt = first;
  // Counted once while it waits, and no longer once it has its answer (or gives up).
  let counted = false;
  const done = () => counted && notice(-1, null, base);
  for (;;) {
    let res;
    try {
      res = await attempt;
    } catch (e) {
      if (method !== "GET" || signal?.aborted || Date.now() > until || e?.name === "AbortError") {
        done();
        throw e;
      }
    }
    const wait = res?.status === 503 ? Number(res.headers?.get?.("retry-after")) : res ? NaN : 2;
    if (res && (!(wait > 0) || Date.now() > until || signal?.aborted)) {
      done();
      return res;
    }
    // Counted once; told again each time, as a 503 says it is an update rather than a restart.
    notice(counted ? 0 : +1, res ? "update" : "restart", base);
    counted = true;
    await new Promise((r) => setTimeout(r, Math.min(10, Math.max(1, wait || 2)) * 1000));
    attempt = again();
  }
}

/**
 * While any request waits for the server, a card says why: restarting (it cannot be reached), or updating (it
 * answers 503 while its new version gets ready), with the newest version's notes to read meanwhile. Once the
 * server answers again on another version than this browser last saw, the card says it was updated, and stays
 * until Continue; otherwise it goes by itself.
 */
let waiting = 0;
let reason = "restart";
let notes = null;
let shown = "";
function notice(change, why, base) {
  const doc = globalThis.document;
  if (!doc?.body) return;
  waiting = Math.max(0, waiting + change);
  const words = UPDATING[(doc.documentElement.lang || "en").slice(0, 2)] ?? UPDATING.en;
  let card = doc.getElementById("sluurp-updating");
  if (!waiting) {
    if (card) settle(card, words, base);
    return;
  }
  if (why === "update") reason = "update";
  if (!card) {
    card = doc.createElement("div");
    card.id = "sluurp-updating";
    card.setAttribute("role", "status");
    // A toast, bottom centre: the page stays usable under it while the server comes back.
    card.style.cssText =
      "position:fixed;left:0;right:0;bottom:1rem;z-index:2147483647;display:flex;justify-content:center;padding:0 1rem;" +
      "pointer-events:none;font:400 14px/1.45 system-ui,sans-serif;color-scheme:light dark";
    doc.body.append(card);
  }
  // Drawn when what it says changes, not at each retry: the notes, once they come, stay.
  if (shown !== reason) {
    shown = reason;
    draw(card, reason === "update" ? words.updating : words.restarting, words.wait, null);
  }
  if (reason === "update" && !notes) {
    notes = fetch(`${base}/api/app/changelog`).then((r) => (r.ok ? r.json() : null)).catch(() => null);
    notes.then((log) => {
      if (waiting && log?.version) draw(card, `${words.updatingTo} ${log.version}`, words.wait, newest(log));
    });
  }
}

/** The server answers again: said updated (and kept until Continue) when its version is new to this browser. */
async function settle(card, words, base) {
  const log = await (notes ?? fetch(`${base}/api/app/changelog`).then((r) => (r.ok ? r.json() : null)).catch(() => null));
  notes = null;
  reason = "restart";
  shown = "";
  if (waiting) return;
  let before = null;
  try {
    before = localStorage.getItem("sluurp.app.version");
    if (log?.version) localStorage.setItem("sluurp.app.version", log.version);
  } catch {}
  if (!log?.version || !before || before === log.version) {
    card.remove();
    return;
  }
  draw(card, `${words.updatedTo} ${log.version}`, null, newest(log), words.continue);
}

/** The newest version's notes, as lines: what each section lists. */
const newest = (log) => (log.entries ?? []).find((e) => e.version)?.sections?.flatMap((s) => s.items ?? []) ?? [];

function draw(card, title, text, lines, done) {
  const doc = card.ownerDocument;
  const box = doc.createElement("div");
  box.style.cssText =
    "width:min(24rem,100%);max-height:50vh;overflow:auto;border-radius:12px;padding:.75rem 1rem;pointer-events:auto;" +
    "background:Canvas;color:CanvasText;border:1px solid color-mix(in srgb,CanvasText 12%,transparent);" +
    "box-shadow:0 12px 32px -12px rgb(0 0 0/.35)";
  // A turning circle while it waits; a tick once it is back on a new version.
  const head = doc.createElement("p");
  head.style.cssText = "margin:0;font-weight:600;display:flex;align-items:center;gap:.5rem";
  head.innerHTML = done
    ? '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="#16a34a" stroke-width="2.25" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><circle cx="12" cy="12" r="10"/><path d="m9 12 2 2 4-4"/></svg>'
    : '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="#2563eb" stroke-width="2.25" stroke-linecap="round" aria-hidden="true"><path d="M21 12a9 9 0 1 1-6.22-8.56"><animateTransform attributeName="transform" type="rotate" from="0 12 12" to="360 12 12" dur="0.9s" repeatCount="indefinite"/></path></svg>';
  head.append(doc.createTextNode(title));
  box.append(head);
  if (text) {
    const p = doc.createElement("p");
    p.style.cssText = "margin:.25rem 0 0 1.5rem;opacity:.7";
    p.textContent = text;
    box.append(p);
  }
  if (lines?.length) {
    const list = doc.createElement("ul");
    list.style.cssText = "margin:.75rem 0 0;padding-left:1.1rem;display:grid;gap:.3rem";
    for (const line of lines) {
      const li = doc.createElement("li");
      li.textContent = line;
      list.append(li);
    }
    box.append(list);
  }
  if (done) {
    const button = doc.createElement("button");
    button.type = "button";
    button.textContent = done;
    button.style.cssText =
      "margin-top:1rem;float:right;border:0;border-radius:8px;padding:.45rem .9rem;font:inherit;font-weight:500;" +
      "background:CanvasText;color:Canvas;cursor:default";
    button.onclick = () => card.remove();
    box.append(button);
  }
  card.replaceChildren(box);
}

const UPDATING = {
  en: { restarting: "Restarting…", updating: "Updating…", updatingTo: "Updating to version", updatedTo: "Updated to version", wait: "This takes a moment. Nothing you were doing is lost.", continue: "Continue" },
  ro: { restarting: "Se repornește…", updating: "Se actualizează…", updatingTo: "Se actualizează la versiunea", updatedTo: "Actualizat la versiunea", wait: "Durează un moment. Nu se pierde nimic din ce făceai.", continue: "Continuă" },
  fr: { restarting: "Redémarrage…", updating: "Mise à jour…", updatingTo: "Mise à jour vers la version", updatedTo: "Mis à jour vers la version", wait: "Cela prend un instant. Rien de ce que vous faisiez n’est perdu.", continue: "Continuer" },
  de: { restarting: "Neustart…", updating: "Aktualisierung…", updatingTo: "Aktualisierung auf Version", updatedTo: "Aktualisiert auf Version", wait: "Das dauert einen Moment. Nichts, woran Sie gearbeitet haben, geht verloren.", continue: "Weiter" },
  nl: { restarting: "Opnieuw starten…", updating: "Bijwerken…", updatingTo: "Bijwerken naar versie", updatedTo: "Bijgewerkt naar versie", wait: "Dit duurt even. Niets van wat u deed gaat verloren.", continue: "Verder" },
  es: { restarting: "Reiniciando…", updating: "Actualizando…", updatingTo: "Actualizando a la versión", updatedTo: "Actualizado a la versión", wait: "Tarda un momento. No se pierde nada de lo que hacías.", continue: "Continuar" },
};

export class SluurpError extends Error {
  constructor(status, body, url) {
    super(body?.message || `${status} on ${url}`);
    this.name = "SluurpError";
    this.status = status;
    this.body = body;
    this.url = url;
  }

  /** The caller is not signed in, or the token has expired. */
  get isAuthError() {
    return this.status === 401;
  }

  /** Signed in, but an API rule refused this. */
  get isForbidden() {
    return this.status === 403;
  }
}

/**
 * Where the token lives between page loads.
 *
 * Defaults to localStorage, degrading to memory when storage is unavailable
 * (private windows, blocked cookies) so the client still works for the life
 * of the page.
 */
/** A frame named so (Hawkeye's "Signed out") keeps its sign-in to itself: none at first, none stored, the tab's untouched. */
const apart = () => {
  try {
    return typeof window !== "undefined" && window.name === "sluurp-signed-out";
  } catch {
    return false;
  }
};

class AuthStore {
  #key;
  #memory = { token: null, record: null };

  constructor(key) {
    this.#key = key;
    const saved = this.#read();
    if (saved) this.#memory = saved;
  }

  #read() {
    if (apart()) return null;
    try {
      const raw = localStorage.getItem(this.#key);
      return raw ? JSON.parse(raw) : null;
    } catch {
      return null;
    }
  }

  get token() {
    return this.#memory.token;
  }

  get record() {
    return this.#memory.record;
  }

  get isValid() {
    return Boolean(this.#memory.token);
  }

  /** The short-lived token for addresses fetched without headers (`fileUrl`), and until when it holds. */
  get fileToken() {
    return this.#memory.fileToken ?? null;
  }

  get fileTokenUntil() {
    return this.#memory.fileTokenUntil ?? 0;
  }

  saveFileToken(token, seconds = 3600) {
    if (!token) return;
    this.#memory = { ...this.#memory, fileToken: token, fileTokenUntil: Date.now() + seconds * 1000 };
    this.#write();
  }

  #write() {
    if (apart()) return;
    try {
      localStorage.setItem(this.#key, JSON.stringify(this.#memory));
    } catch {
      /* memory-only for this page */
    }
  }

  save(token, record, fileToken) {
    this.#memory = { token, record };
    if (fileToken) this.#memory = { ...this.#memory, fileToken, fileTokenUntil: Date.now() + 3600 * 1000 };
    if (apart()) return;
    try {
      localStorage.setItem(this.#key, JSON.stringify(this.#memory));
    } catch {
      /* memory-only for this page */
    }
  }

  clear() {
    this.#memory = { token: null, record: null };
    if (apart()) return;
    try {
      localStorage.removeItem(this.#key);
    } catch {
      /* nothing to clear */
    }
  }
}

/**
 * One caller's answers, as fetched from `/api/acl`.
 *
 * A collection nobody may touch is not in the table at all, so an unknown
 * name reads as denied — which is also the right answer for a collection
 * that does not exist.
 */
export class Permissions {
  constructor(body) {
    this.auth = body?.auth ?? {};
    this.collections = body?.collections ?? {};
  }

  /** "allow", "conditional" or "deny" — never undefined. */
  verdict(collection, action) {
    return this.collections[collection]?.[action] ?? "deny";
  }

  /** Is this worth offering? Conditional counts; see `permissions()`. */
  can(collection, action) {
    return this.verdict(collection, action) !== "deny";
  }

  /** Only where it is certain — for a control that must not fail. */
  certainly(collection, action) {
    return this.verdict(collection, action) === "allow";
  }

  /** The collections with anything at all possible in them. */
  get names() {
    return Object.keys(this.collections);
  }
}

/** Where `kept` answers are, in `localStorage`. */
const KEPT = "sluurp.kept:";

/** An answer kept; when the browser has no room, the oldest go first. */
function keep(at, text) {
  try {
    localStorage.setItem(at, text);
    const order = JSON.parse(localStorage.getItem(`${KEPT}order`) ?? "[]").filter((k) => k !== at);
    order.push(at);
    localStorage.setItem(`${KEPT}order`, JSON.stringify(order));
  } catch {
    try {
      const order = JSON.parse(localStorage.getItem(`${KEPT}order`) ?? "[]");
      for (const old of order.splice(0, Math.ceil(order.length / 2))) localStorage.removeItem(old);
      localStorage.setItem(`${KEPT}order`, JSON.stringify(order));
      localStorage.setItem(at, text);
    } catch {
      /* no room at all: this one is simply not kept */
    }
  }
}

function forgetKept() {
  try {
    for (const key of Object.keys(localStorage)) if (key.startsWith(KEPT)) localStorage.removeItem(key);
  } catch {
    /* no storage, nothing kept */
  }
}

/**
 * `expand` as it is sent: the paths (`"author,comments_via_post"`) as they
 * are, the object form (`{ comments_via_post: { sort: "-created_at", limit: 3 } }`) as JSON.
 */
const expandText = (expand) => (expand && typeof expand === "object" ? JSON.stringify(expand) : expand ?? "");

/** How much the lists `listAll` keeps current may weigh together (see `synced`), and how many there may be. */
// A whole Safari tab dies at 100–450 MB on iPhones, and objects weigh 2–4× their
// JSON: 16 MB, 32 where the device says it has 8 GB or more (Chromium only).
const MAX_LIST_BYTES = ((globalThis.navigator?.deviceMemory ?? 0) >= 8 ? 32 : 16) * 1024 * 1024;
const MAX_LISTS = 128;

/**
 * Lists read on intent: what each address of the app read in its first
 * seconds, noted as it is read (`#noteRead`), and asked for again when a
 * link to it is about to be followed — the pointer resting on it, a finger
 * on it, the keyboard on it — so its lists are in by the time it opens.
 * Nothing to declare: an app's screens say what they read by reading it.
 */
const READ_WINDOW_MS = 3000;
const READS_PER_ADDRESS = 12;
const ADDRESSES = 200;
/** Every client that notes reads, for the one listener on the document. */
const intending = new Set();
let listening = false;
function listenForIntent() {
  if (listening || typeof document === "undefined") return;
  listening = true;
  let resting = 0;
  const addressOf = (target) => {
    const link = target?.closest?.("a[href]");
    if (!link || link.dataset.preload === "false" || (link.target && link.target !== "_self") || link.hasAttribute("download")) return null;
    if (globalThis.navigator?.connection?.saveData) return null;
    const url = new URL(link.getAttribute("href"), location.href);
    if (url.origin !== location.origin) return null;
    const address = url.pathname + url.search + url.hash;
    return address === location.pathname + location.search + location.hash ? null : address;
  };
  const warm = (address) => {
    if (address) for (const client of intending) client.warmFor(address);
  };
  document.addEventListener("pointerover", (e) => {
    clearTimeout(resting);
    const address = addressOf(e.target);
    if (address) resting = setTimeout(() => warm(address), 80);
  }, { capture: true, passive: true });
  document.addEventListener("pointerout", () => clearTimeout(resting), { capture: true, passive: true });
  document.addEventListener("touchstart", (e) => warm(addressOf(e.target)), { capture: true, passive: true });
  document.addEventListener("focusin", (e) => warm(addressOf(e.target)), { capture: true });
}

export class Sluurp {
  /**
   * A plugin's part of the SDK, `sluurp.<name>`, made for each client from `make`, called as the client's own
   * method (`this` is the client): `Sluurp.extend("billing", function () { return { … }; })` in the plugin's
   * browser code.
   *
   * @param {string} name
   * @param {(this: Sluurp) => unknown} make
   */
  static extend(name, make) {
    Object.defineProperty(Sluurp.prototype, name, {
      get() {
        return make.call(this);
      },
      configurable: true,
    });
  }

  /**
   * @param {string} baseUrl  Server origin. Empty means same-origin, which is
   *                          the case when Sluurp is serving the frontend.
   * @param {object} [options]
   * @param {string} [options.project]  Non-default project to address.
   * @param {string} [options.storageKey]  Where the sign-in is kept in the
   *   browser. Defaults to `sluurp.auth.<project>`, which every page of an
   *   origin shares; a client that must not share it (the dashboard, whose
   *   superuser is not somebody using the app) names its own.
   * @param {string} [options.app]  Which of the server's frontends this is.
   *   Read from the page's `<meta name="sluurp-app">`, which the server
   *   writes into every page of a frontend mounted at `/<name>/`: sent back
   *   with each call, it is how a function or a view is found in that app.
   */
  constructor(baseUrl = "", { project, app, storageKey } = {}) {
    this.baseUrl = baseUrl.replace(/\/$/, "");
    this.project = project || null;
    this.app =
      app ??
      (typeof document !== "undefined"
        ? document.querySelector('meta[name="sluurp-app"]')?.getAttribute("content") || null
        : null);
    this.authStore = new AuthStore(storageKey ?? `sluurp.auth.${this.project || "default"}`);
    this.#keepFileToken();
  }

  /**
   * A file token kept fresh while the page is open: asked for when the one held has under half its hour left,
   * and every ten minutes after. Signed out, nothing is asked.
   */
  #keepFileToken() {
    if (typeof setInterval === "undefined" || typeof document === "undefined") return;
    const renew = () => {
      if (!this.authStore.token || this.authStore.fileTokenUntil - Date.now() > 30 * 60 * 1000) return;
      this.send("/files/token", { method: "POST" }).then((r) => this.authStore.saveFileToken(r.token, r.expires_in)).catch(() => {});
    };
    queueMicrotask(renew);
    setInterval(renew, 10 * 60 * 1000);
  }

  /** Called with the error whenever a request fails with 401. */
  onAuthFailure = null;

  /**
   * The encryption keys' work after a sign-in, under way or done: a sign-in does not wait for it (locking the keys
   * with the password takes PBKDF2's 600,000 rounds), what needs the keys does (`e2e.status`, `e2e.key`).
   */
  keysSettled = Promise.resolve();

  /** Keys' work started after a sign-in, not waited for: kept in `keysSettled`. */
  afterSignIn(work) {
    this.keysSettled = this.e2eKeys(work);
  }

  /**
   * Work on the signed-in person's encryption keys (`sluurp/e2e`), which signing in and changing a password do
   * themselves: nothing for an app to set up. Only in a browser, which keeps the keys; a failure is said, not
   * thrown, so it never stops a sign-in.
   */
  async e2eKeys(work) {
    if (typeof indexedDB === "undefined" || typeof crypto === "undefined" || !crypto.subtle) return;
    try {
      const { e2e } = await import("sluurp/e2e");
      await work(e2e);
    } catch (error) {
      console.warn("encryption keys:", error);
    }
  }

  /**
   * Whether `listAll` is answered from rows kept current over one socket
   * (see `synced`). On in a browser page; `false` goes to the server each time.
   */
  syncedReads = typeof document !== "undefined" && !document.querySelector?.('meta[name="sluurp-static"]');
  /** The socket, and the rows it keeps: by collection, filter and sort, the most recently used last. */
  #sync = null;
  #shapes = new Map();
  /** When a row was last made in each collection from here. */
  #written = new Map();
  /** The newest change a node of a swarm has told of (`X-Sluurp-Seen`), sent back with every request. */
  #seen = "";
  /** When each collection was last written to from here, in any way. */
  #touched = new Map();

  /**
   * Every row of a collection narrowed by `filter`, sorted by `sort`: from
   * the server the first time, as a sync shape (`sluurp/sync`) — its rows,
   * then each that enters, changes or leaves it, over one socket — and
   * from those rows every time after, with no request.
   *
   * What a single-page app reads when a screen opens is what it read the
   * last time that screen was open: asked again on every visit, it was a
   * request, a wait and a re-render for the same rows. Kept current instead,
   * they are there at once, and changes anybody makes arrive as they are
   * made. The server reads every row as the person signed in, as it does
   * for a request.
   *
   * A change or a delete made here is in the kept rows at once; just after
   * a row is made here, the next read is the server's, so it has the row. Kept lists are bounded by the memory their rows take
   * (about 16 MB, 32 on devices with 8 GB or more) and by count (128), the least recently read let go first.
   * A shape the server refuses, or that is slow to come, is answered by the
   * server as a request, as before.
   */
  async synced(collection, { filter = "", sort = "", expand: given = "" } = {}, fallback) {
    const expand = expandText(given);
    // Just written to here: the server's answer, which has the write, rather
    // than rows the write's echo has not reached yet.
    if (Date.now() - (this.#written.get(collection) ?? 0) < 2000) return fallback();
    let shape = null;
    try {
      shape = await this.#entry(collection, filter, sort, false, expand).ready;
    } catch (error) {
      // Refused: not asked for again. Slow: this read from the server, the
      // shape kept for whatever reads it live, and for the next read.
      if (error?.message === "refused") this.#drop(collection, filter, sort, expand);
      return fallback();
    }
    return shape.rows().map((row) => ({ ...row }));
  }

  /**
   * The shape kept for these rows (see `synced`), made if there is none:
   * what `live` in `sluurp/sync` reads, so a list read live and the same
   * list read by `listAll` are one set of rows, kept current once.
   */
  shaped(collection, { filter = "", sort = "", keep = false, expand = "", limit = 0 } = {}) {
    return this.#entry(collection, filter, sort, keep, expandText(expand), limit).made;
  }

  /** The address open now and since when, for noting what it reads (see `listenForIntent`). */
  #opened = { address: "", since: 0 };
  #warming = false;
  #reads = null;
  #readsFor = "";
  #saving = 0;

  #readsKey() {
    return `sluurp.reads:${this.authStore.record?.id || "anyone"}`;
  }

  /** What each address read when it opened, by address, the latest last: kept per person, gone on signing out. */
  #readsNow() {
    // Somebody else signed in since: theirs, not the last person's.
    if (this.#readsFor !== this.#readsKey()) {
      this.#readsFor = this.#readsKey();
      this.#reads = null;
    }
    if (!this.#reads) {
      try {
        this.#reads = JSON.parse(localStorage.getItem(this.#readsKey()) ?? "{}");
      } catch {
        this.#reads = {};
      }
    }
    return this.#reads;
  }

  /** A list read: noted for the address open now, if it opened a moment ago. */
  #noteRead(read) {
    if (this.#warming || typeof location === "undefined" || typeof document === "undefined") return;
    const address = location.pathname + location.search + location.hash;
    const now = Date.now();
    if (address !== this.#opened.address) this.#opened = { address, since: now };
    if (now - this.#opened.since > READ_WINDOW_MS) return;
    intending.add(this);
    listenForIntent();
    const reads = this.#readsNow();
    const list = reads[address] ?? [];
    const key = JSON.stringify(read);
    if (list.some((r) => JSON.stringify(r) === key)) return;
    list.push(read);
    if (list.length > READS_PER_ADDRESS) list.shift();
    delete reads[address];
    reads[address] = list;
    const addresses = Object.keys(reads);
    for (const old of addresses.slice(0, Math.max(0, addresses.length - ADDRESSES))) delete reads[old];
    clearTimeout(this.#saving);
    const at = this.#readsFor;
    this.#saving = setTimeout(() => {
      try {
        localStorage.setItem(at, JSON.stringify(reads));
      } catch {
        /* full, or not allowed: noted for this visit only */
      }
    }, 500);
  }

  /** @internal A link to `address` about to be followed: the lists it read last time, asked for now. */
  warmFor(address) {
    const reads = this.#readsNow()[address];
    if (!reads?.length || !this.syncedReads) return;
    this.#warming = true;
    try {
      for (const r of reads) this.#entry(r.collection, r.filter, r.sort, false, r.expand, r.limit);
    } finally {
      this.#warming = false;
    }
  }

  #entry(collection, filter, sort, keep = false, expand = "", limit = 0) {
    this.#noteRead({ collection, filter, sort, expand, limit });
    const key = `${collection}\n${filter}\n${sort}\n${expand}${limit ? `\n${limit}` : ""}`;
    let entry = this.#shapes.get(key);
    if (entry) {
      this.#shapes.delete(key);
      this.#shapes.set(key, entry);
    } else {
      entry = this.#shape(collection, filter, sort, keep, expand, limit);
      entry.made.then((shape) => (entry.live = shape)).catch(() => {});
      this.#shapes.set(key, entry);
      // Bounded by what the kept rows weigh, not by how many lists: many
      // small lists stay, one large one makes room for itself. And by a
      // count too, since each is a subscription the server keeps.
      // Estimated, not measured: a few rows' size times how many there are,
      // so making room costs next to nothing however much is kept.
      let bytes = 0;
      for (const kept of this.#shapes.values()) {
        kept.bytes = 0;
        try {
          const rows = kept.live?.rows() ?? [];
          if (rows.length) {
            const sample = rows.slice(0, 8);
            kept.bytes = (JSON.stringify(sample).length / sample.length) * rows.length * 2;
          }
        } catch {}
        bytes += kept.bytes;
      }
      for (const [old, gone] of this.#shapes) {
        if (gone === entry || (this.#shapes.size <= MAX_LISTS && bytes <= MAX_LIST_BYTES)) break;
        this.#shapes.delete(old);
        bytes -= gone.bytes ?? 0;
        gone.made.then((shape) => shape.close()).catch(() => {});
      }
    }
    return entry;
  }

  #drop(collection, filter, sort, expand = "") {
    const key = `${collection}\n${filter}\n${sort}\n${expand}`;
    const entry = this.#shapes.get(key);
    if (!entry) return;
    this.#shapes.delete(key);
    entry.made.then((shape) => shape.close()).catch(() => {});
  }

  /**
   * A write, in the rows this page holds at once (see `optimistic` in
   * `sluurp/sync`): answers what undoes it. Nothing to do before any are held.
   */
  optimistic(collection, id, patch) {
    return this.#sync?.optimistic(collection, id, patch) ?? (() => {});
  }

  #turns = new Map();
  /**
   * A write to one record, sent once the ones made to it before are answered:
   * shown at once, a write can be followed by another before it is saved
   * (a time claimed, then answered on), and the server sees them in order.
   */
  inTurn(collection, id, send) {
    const key = `${collection}/${id}`;
    const sent = (this.#turns.get(key) ?? Promise.resolve()).then(() => send());
    const answered = sent.then(() => {}, () => {});
    this.#turns.set(key, answered);
    void answered.then(() => this.#turns.get(key) === answered && this.#turns.delete(key));
    return sent;
  }

  /** A row about to be made, in the lists this page holds that take it: `{ id, undo }`, or null. */
  creating(collection, data) {
    return this.#sync?.creating(collection, data ?? {}) ?? null;
  }

  /** The row a write was answered with, in the rows this page holds. */
  settled(collection, row) {
    if (row?.id) this.#sync?.settle(collection, row);
  }

  /** A row a list this page holds has, current: `undefined` if none does. */
  held(collection, id) {
    if (!this.syncedReads || Date.now() - (this.#touched.get(collection) ?? 0) < 2000) return undefined;
    return this.#sync?.held(collection, id);
  }

  /** This page's sync socket (`sluurp/sync`), opened when first asked for. */
  async sync() {
    const { Sync } = await import("sluurp/sync");
    return (this.#sync ??= new Sync(this));
  }

  /**
   * A shape: `made` as soon as it is asked for (with what this browser
   * kept of it, for `keep`), `ready` once the server's rows are in — or
   * refused, or not in within four seconds, for a read to go to the server.
   */
  #shape(collection, filter, sort, keep, expand = "", limit = 0) {
    const got = Promise.all([this.sync(), import("@sluurp/twist/signals")]);
    const made = got.then(([sync]) => sync.shape(collection, { filter, sort, keep, expand, limit }));
    const ready = got.then(([, { effect }]) => made.then((shape) => new Promise((resolve, reject) => {
      let stop = () => {};
      const settle = (why) => {
        clearTimeout(slow);
        queueMicrotask(() => stop());
        if (!why) resolve(shape);
        else reject(new Error(why));
      };
      const slow = setTimeout(() => settle("slow"), 4000);
      stop = effect(() => {
        if (shape.ready()) settle(null);
        else if (shape.error()) settle("refused");
      });
    })));
    ready.catch(() => {});
    return { made, ready };
  }

  /** Every kept row let go, and the socket closed: signed out. */
  #unsync() {
    for (const entry of this.#shapes.values()) entry.made.then((shape) => shape.close()).catch(() => {});
    this.#shapes.clear();
    this.#sync?.close();
    this.#sync = null;
  }

  async send(path, { method = "GET", body, query, signal, reason, tentative } = {}) {
    // A page from `sluurp static` has no API: refused here, as a server
    // that is not there, rather than a 404 in the console for every call.
    if (globalThis.document?.querySelector('meta[name="sluurp-static"]')) {
      throw new SluurpError(503, { status: 503, message: "no server: this page is a static build" }, `/api${path}`);
    }
    const url = new URL(`${this.baseUrl}/api${path}`, location.href);
    for (const [k, v] of Object.entries(query || {})) {
      if (v !== undefined && v !== null && v !== "") url.searchParams.set(k, v);
    }
    if (this.project) url.searchParams.set("project", this.project);

    // FormData is sent as it is. Setting the content type by hand would drop
    // the multipart boundary the browser generates, and the server would see
    // a body it cannot parse — which is the classic way this goes wrong.
    const raw = typeof FormData !== "undefined" && body instanceof FormData;

    const headers = {};
    if (body !== undefined && !raw) headers["Content-Type"] = "application/json";
    if (this.authStore.token) {
      headers.Authorization = `Bearer ${this.authStore.token}`;
    }
    if (this.app) headers["X-Sluurp-App"] = this.app;
    // Why, for a collection that keeps its history: kept with the change.
    if (reason) headers["X-Sluurp-Reason"] = encodeURIComponent(reason);
    // Tried rather than meant (a search as it is typed): a refusal is an
    // answer, and the dev overlay does not report it as the page failing.
    if (tentative) headers["X-Sluurp-Try"] = "1";
    // The app's language, not the browser's: what the server says back
    // is said in it.
    const lang = globalThis.document?.documentElement?.lang;
    if (lang) headers["Accept-Language"] = lang;
    // In a swarm: the newest change a node has told of, so whichever node answers next waits for it.
    if (this.#seen) headers["X-Sluurp-Seen"] = this.#seen;

    const go = async () => {
      // Asked for already, before any code had loaded (an app's index.html starting what its first
      // screen reads, into `__sluurpEarly`): that answer, once, not a second trip.
      // Only if asked as the same person: one asked signed out is no answer for them signed in.
      const asked = method === "GET" && globalThis.__sluurpEarly?.[url.pathname + url.search];
      if (asked) delete globalThis.__sluurpEarly[url.pathname + url.search];
      const early = asked && (asked.auth ?? "") === (headers.Authorization ?? "") ? asked : null;
      const text = body === undefined || raw ? undefined : JSON.stringify(body);
      // A write sent as the page goes (saved, then reloaded at once) still arrives: kept alive past it, while the
      // ones in flight stay within what the browser lets a page carry so.
      const bytes = text === undefined ? 0 : new TextEncoder().encode(text).length;
      const carry = method !== "GET" && !raw && carried + bytes <= KEEPALIVE_BYTES;
      if (carry) carried += bytes;
      const ask = () => fetch(url, {
        method,
        headers,
        body: raw ? body : text,
        keepalive: carry,
        // To call it off: an AbortController's signal, for a request somebody
        // may stop waiting for — a model thinking, say.
        signal,
      });
      const res = await updating(early ? early.catch(ask) : ask(), ask, method, signal, this.baseUrl).finally(() => {
        if (carry) carried -= bytes;
      });
      const seen = res.headers?.get?.("x-sluurp-seen");
      if (seen && (!this.#seen || seen > this.#seen)) this.#seen = seen;

      // Made: read from the server for a moment, until the kept rows have
      // heard of it too (see `synced`) — which lists a new row belongs in is
      // the server's to say. A change or a delete is in them already (see
      // `optimistic`).
      // Any write — a file uploaded, say, whose name the server gives — and
      // one record read just after is the server's too (see `held`).
      if (method !== "GET") {
        const written = /^\/collections\/([^/]+)\/records/.exec(path) ?? /^\/files\/([^/]+)\//.exec(path);
        if (written) {
          const name = decodeURIComponent(written[1]);
          if (method === "POST" && !/\/records\/[^/]+/.test(path)) this.#written.set(name, Date.now());
          this.#touched.set(name, Date.now());
        }
      }
      if (res.status === 204) return null;
      const parsed = await res.json().catch(() => null);
      if (!res.ok) {
        const error = new SluurpError(res.status, parsed, url.pathname);
        if (error.isAuthError) {
          this.authStore.clear();
          this.onAuthFailure?.(error);
        }
        throw error;
      }
      return parsed;
    };
    // The same read, asked twice while the first is on its way (two
    // components wanting one list), goes out once; each caller gets its own
    // copy of the answer. Writes, and reads that may be called off, go alone.
    // A read asked after a write never shares one asked before it: that
    // answer may not have the write in it.
    if (method !== "GET") {
      READING.clear();
      return go().finally(() => READING.clear());
    }
    if (signal) return go();
    const key = `${url.href}
${headers.Authorization ?? ""}
${headers["Accept-Language"] ?? ""}`;
    const same = READING.get(key);
    if (same) return same.then((v) => (v === null ? null : structuredClone(v)));
    const first = go().finally(() => READING.get(key) === first && READING.delete(key));
    READING.set(key, first);
    return first;
  }

  collection(name) {
    return new CollectionClient(this, name);
  }

  /**
   * A read rendered at once from what this browser had last time, then from
   * the server.
   *
   *     sluurp.kept("feeds", () => sluurp.social.feeds(), (r) => feeds.set(r.items));
   *
   * `apply` is called straight away with the answer kept from last time,
   * if there is one, and again with the server's when it comes — unless it
   * is the same, which it nearly always is, so nothing is rendered twice. A
   * reload then shows the finished screen in its first frame, rather than
   * an empty one that fills in piece by piece as each answer arrives.
   *
   * Kept per person, in this browser, and forgotten at `logout()`. What the
   * server refuses to answer any more is not shown from memory for long:
   * the call's error is the promise's, as it would be without this.
   */
  kept(key, load, apply) {
    const at = `${KEPT}${this.authStore.record?.id ?? ""}:${key}`;
    let had = null;
    try {
      had = localStorage.getItem(at);
      if (had !== null) apply(JSON.parse(had));
    } catch {
      had = null;
    }
    return Promise.resolve()
      .then(load)
      .then((value) => {
        const text = JSON.stringify(value);
        if (text !== had) {
          apply(value);
          keep(at, text);
        }
        return value;
      });
  }

  /**
   * Create the very first administrator. Works only while none exists, and from another computer than the
   * server only with the setup code the server printed in its log when it started.
   */
  async installSuperuser(email, password, setupCode = "") {
    return this.send("/superusers/install", {
      method: "POST",
      body: { email, password, setupCode },
    });
  }

  /**
   * What this project is storing, and what it is allowed.
   *
   *     const { used, quota, fraction, usedText, quotaText } = await sluurp.storage();
   *
   * `quota` is null when there is no limit, and `fraction` is null with it —
   * a meter with no maximum is not a meter, and an application should say
   * "12 MB used" rather than draw an empty bar.
   *
   * The text forms come from the server on purpose. Four clients each writing
   * their own byte formatter is four chances to disagree about whether 1500000
   * bytes is 1.5 MB or 1.43 MiB, in an application where the number is the
   * whole point of the screen.
   *
   * Readable by anybody signed in, not only an administrator: a page that lets
   * somebody upload has to be able to say what is left before they choose a
   * file.
   */
  async storage() {
    return this.send("/storage");
  }

  /**
   * What this caller may do, for rendering screens with.
   *
   *     const acl = await sluurp.permissions();
   *     if (acl.can("absences", "create")) show(newAbsenceButton);
   *
   * Fetched once, not per control: it changes when the caller does, which is
   * when an application would ask again anyway. Cached on the client for the
   * same reason, and cleared by `logout()` — a stale table belonging to the
   * previous person is the one way this goes badly wrong.
   *
   * `can` is true for *conditional* as well as allowed. Somebody who may edit
   * their own messages is somebody who may edit messages, and hiding the
   * control until they happen to be looking at the right row is not caution,
   * it is a worse screen. Ask `verdict()` where the difference matters.
   *
   * None of this is enforcement. The server filters every read and checks
   * every write with the same rules that produced these answers; a client
   * that ignores the lot sees exactly what it saw before. This only spares
   * the person finding out by being refused.
   */
  async permissions({ refresh = false } = {}) {
    if (refresh || !this.#permissions) {
      this.#permissions = this.send("/acl").then(
        (body) => new Permissions(body),
        (error) => {
          // Not cached, so the next screen asks again rather than inheriting
          // one bad moment on the network as a permanent "no".
          this.#permissions = null;
          throw error;
        },
      );
    }
    return this.#permissions;
  }

  #permissions = null;

  logout() {
    this.#reads = null;
    this.authStore.clear();
    this.#permissions = null;
    forgetKept();
    this.#unsync();
    // What sync kept of their rows in this browser goes with them (sluurp/sync).
    try {
      globalThis.indexedDB?.deleteDatabase("sluurp-sync");
      for (const key of Object.keys(localStorage)) if (key.startsWith("sluurp.sync:") || key.startsWith("sluurp.reads:")) localStorage.removeItem(key);
    } catch {
      /* no storage, nothing kept */
    }
  }

  async health() {
    return this.send("/health");
  }

  /**
   * Read an invitation by its link.
   *
   * Deliberately unauthenticated: the person this was sent to has no account
   * yet. What comes back is the address it was sent to, whether it is still
   * good, and the boxes the sign-up page should render.
   */
  async invite(id) {
    return this.send(`/invites/${encodeURIComponent(id)}`);
  }



  /**
   * Put back what a delete took — the record, its files, what cascaded
   * with it and the references it cleared. Only its deleter may.
   *
   *     const { bin } = await sluurp.collection("notes").delete(id);
   *     await sluurp.restore(bin);
   */
  restore(bin) {
    return this.send(`/bin/${encodeURIComponent(bin)}/restore`, { method: "POST", body: {} });
  }




  /**
   * The project's social feed: posts, replies, likes, follows, tags.
   *
   *     const { items: feeds } = await sluurp.social.feeds();
   *     const page = await sluurp.social.feed({ in: feeds[0].id });
   *     await sluurp.social.post({ feed: feeds[0].id, body: "Museum trip on Friday! #trips" });
   *     await sluurp.social.like(page.items[0].id);
   *     const stop = sluurp.social.live((event, data) => …);
   *
   * Posts name people by id; which collection holds their names is the
   * app's, so the app shows them. See `src/social.rs` for the rest.
   */
  /**
   * Open a socket.
   *
   *     const socket = sluurp.socket({ subscribe: ["messages"] });
   *     socket.on("record", (e) => e.action === "create" && append(e.record));
   *     socket.join("chats:staffroom");
   *     socket.send("messages", { channel_id: "staffroom", content: text });
   *     socket.emit("chats:staffroom", "typing");
   *
   * Use this when a page both reads and writes, or needs the things worth
   * saying and not worth keeping — who is here, who is typing. For a page
   * that only reads, an `EventSource` on /api/realtime is less to go wrong.
   */
  socket(options = {}) {
    return new SluurpSocket(this, options);
  }
}

/**
 * A socket, with the reconnection a chat window needs to survive a train
 * tunnel.
 *
 * Rooms are remembered across a reconnect and rejoined on the way back up:
 * a socket that comes back deaf is worse than one that stays down, because
 * the page looks like it is working.
 */
class SluurpSocket {
  #client;
  #options;
  #socket = null;
  #listeners = new Map();
  #rooms = new Set();
  #queue = [];
  #closed = false;
  #attempt = 0;
  #timer = null;

  constructor(client, options) {
    this.#client = client;
    this.#options = options;
    globalThis.addEventListener?.("online", this.#back);
    globalThis.document?.addEventListener("visibilitychange", this.#back);
    this.#open();
  }

  // Back (online again, or the tab shown again): tried at once, not after what is left of the back-off's wait.
  #back = () => {
    if (this.#closed || !this.#socket || globalThis.document?.visibilityState === "hidden") return;
    const state = this.#socket.readyState;
    if (state === WebSocket.OPEN || state === WebSocket.CONNECTING) return;
    clearTimeout(this.#timer);
    this.#attempt = 0;
    this.#open();
  };

  get ready() {
    return this.#socket?.readyState === WebSocket.OPEN;
  }

  #url() {
    const url = new URL(`${this.#client.baseUrl}/api/ws`, location.href);
    url.protocol = url.protocol === "https:" ? "wss:" : "ws:";
    const subscribe = this.#options.subscribe;
    if (subscribe?.length) url.searchParams.set("subscribe", subscribe.join(","));
    if (this.#client.project) url.searchParams.set("project", this.#client.project);
    if (this.#client.app) url.searchParams.set("app", this.#client.app);
    // A browser cannot set a header on a WebSocket handshake, so the token
    // travels in the query. The server verifies it exactly as it verifies a
    // header; the only cost is that it may reach an access log.
    if (this.#client.authStore.token) {
      url.searchParams.set("token", this.#client.authStore.token);
    }
    return url.toString();
  }

  #open() {
    if (this.#closed) return;
    // A page from `sluurp static` has no server behind it: nothing to
    // connect to, and each refused attempt would be a console error the
    // page cannot silence. Closed once, as a socket that never opened is.
    if (globalThis.document?.querySelector('meta[name="sluurp-static"]')) {
      this.#closed = true;
      queueMicrotask(() => this.#emit("close", {}));
      return;
    }
    // Opened once the page has loaded: one opened while it loads is cut off by a reload or a
    // redirect, and Firefox reports each as an error the page cannot silence.
    if (globalThis.document && document.readyState !== "complete") {
      addEventListener("load", () => this.#open(), { once: true });
      return;
    }
    const socket = new WebSocket(this.#url());
    this.#socket = socket;

    // A handshake that never finishes, and never fails either.
    //
    // A socket opened while the page is still loading can be abandoned by
    // the browser when that load is replaced — a redirect, a hash the app
    // rewrites, a reload — and it is abandoned in place: no `open`, no
    // `close`, no `error`, just CONNECTING for ever. Nothing below would
    // ever run, so nothing would retry, and the page would sit there saying
    // it was reconnecting over a server that was answering everybody else.
    // A deadline turns that silence into an ordinary failure.
    // `gone` is this socket's ending, handled once: whichever of the
    // deadline and the close event comes first owns it.
    let gone = false;
    // Given up on by the deadline while still connecting: let go if it opens after all.
    let superseded = false;
    const ended = () => {
      if (gone) return;
      gone = true;
      clearTimeout(deadline);
      this.#emit("close", {});
      this.#retry();
    };
    const deadline = setTimeout(() => {
      // Anything but open is a failure by now — still connecting, or closed
      // without ever having said so. The abandoned case can be either, and
      // the page cannot tell the difference from the outside.
      if (gone || socket.readyState === WebSocket.OPEN) return;
      // Still connecting — a slow handshake as often as an abandoned one — it is left to finish: closed now, Firefox
      // reports a connection it "can't establish", an error the page cannot silence. The next attempt starts anyway.
      if (socket.readyState === WebSocket.CONNECTING) superseded = true;
      else {
        try {
          socket.close();
        } catch {}
      }
      ended();
    }, 5000);

    socket.addEventListener("open", () => {
      // Opened after the deadline gave up on it: another attempt has its place.
      if (superseded) return void socket.close();
      gone = false;
      clearTimeout(deadline);
      // Closed while it was connecting: let go now that it can be, quietly.
      if (this.#closed) return void socket.close();
      this.#attempt = 0;
      // The rooms first, so a message that arrives immediately after is not
      // sent into a topic this socket has not rejoined yet.
      for (const topic of this.#rooms) {
        socket.send(JSON.stringify({ type: "join", topic }));
      }
      for (const message of this.#queue.splice(0)) socket.send(message);
      // The server takes a socket's messages in order, so its answer to this
      // comes once every join above has taken: from then on, nothing said in
      // those topics is missed. See `joined` under `on`.
      socket.send(JSON.stringify({ type: "ping" }));
      this.#emit("open", {});
    });

    socket.addEventListener("message", (event) => {
      let message;
      try {
        message = JSON.parse(event.data);
      } catch {
        return;
      }
      // Signed out everywhere (the password changed): this page too, at once.
      if (message.type === "message" && message.message?.type === "signed-out") {
        this.#client.authStore.clear();
        this.#client.onAuthFailure?.(new SluurpError(401, { message: "Signed out: the password changed." }, "/api/ws"));
        return;
      }
      // Somebody asking for an encryption key this person holds (see e2e's `answerAsk`): answered by the page.
      if (message.type === "emit" && message.event === "e2e-ask") this.#client.onE2eAsk?.(message.topic, message.data?.user);
      this.#emit(message.type === "pong" ? "joined" : message.type, message);
    });

    socket.addEventListener("close", ended);

    // A failed connection also closes, so there is nothing to do here that
    // the close handler does not already do.
    socket.addEventListener("error", () => {});
  }

  #retry() {
    if (this.#closed) return;
    // Backing off to a ceiling rather than forever: a page left open
    // overnight should still come back within half a minute of the server
    // returning, and a thousand of them should not arrive together.
    const wait = Math.min(1000 * 2 ** this.#attempt++, 30000);
    const jitter = wait * (0.5 + Math.random() * 0.5);
    this.#timer = setTimeout(() => this.#open(), jitter);
  }

  #emit(type, message) {
    for (const listener of this.#listeners.get(type) || []) listener(message);
  }

  #push(payload) {
    const message = JSON.stringify(payload);
    if (this.ready) this.#socket.send(message);
    // Queued rather than dropped or thrown: a message typed during a
    // reconnect should arrive, not disappear.
    else this.#queue.push(message);
  }

  /**
   * Listen for one kind of message: `record`, `emit`, `presence`, `ready`,
   * `error`, or the socket's own `open` and `close`.
   *
   * `joined` comes after each `open`, once the server is in every topic
   * joined so far. What a page read before then, or while the socket was
   * away, may be missing whatever was said in between: read it again there.
   *
   * Returns a function that stops listening.
   */
  on(type, listener) {
    const listeners = this.#listeners.get(type) || [];
    listeners.push(listener);
    this.#listeners.set(type, listeners);
    // A socket opens as soon as it is made, and a page attaches its
    // listeners on the line after — so against a server on the same machine
    // the `open` has already happened by the time anybody is listening for
    // it. Told now rather than never: otherwise a chat that is connected
    // spends the rest of the afternoon saying it is reconnecting, which is
    // the one thing worse than being disconnected.
    if (type === "open" && this.ready) listener({});
    return () => {
      const current = this.#listeners.get(type) || [];
      this.#listeners.set(
        type,
        current.filter((l) => l !== listener),
      );
    };
  }

  /** Watch a topic, and be counted among those present. */
  join(topic) {
    this.#rooms.add(topic);
    this.#push({ type: "join", topic });
  }

  leave(topic) {
    this.#rooms.delete(topic);
    this.#push({ type: "leave", topic });
  }

  /** Write a record. Collection rules apply exactly as they do over HTTP. */
  send(collection, data) {
    this.#push({ type: "send", collection, data });
  }

  /** Say something to a topic without keeping it. */
  emit(topic, event, data = {}) {
    this.#push({ type: "emit", topic, event, data });
  }

  close() {
    this.#closed = true;
    clearTimeout(this.#timer);
    globalThis.removeEventListener?.("online", this.#back);
    globalThis.document?.removeEventListener("visibilitychange", this.#back);
    // Still connecting: closed once it opens (see `open`). Closed now, Firefox reports a connection it "can't
    // establish", an error the page cannot silence.
    if (this.#socket?.readyState !== WebSocket.CONNECTING) this.#socket?.close();
  }
}

class CollectionClient {
  constructor(client, name) {
    this.client = client;
    this.name = name;
  }

  #path(suffix = "") {
    return `/collections/${encodeURIComponent(this.name)}${suffix}`;
  }

  /**
   * Where to send the browser to sign in with a provider.
   *
   *     location.href = users.oauthUrl("google", { redirect: "/dashboard" });
   *
   * `redirect` is where the browser comes back to. It must be a path on this
   * site, or an address the provider was configured to allow: the server
   * refuses anything else, because a return address an attacker can choose is
   * a token an attacker can collect.
   */
  oauthUrl(provider, { redirect = location.pathname } = {}) {
    const base =
      `${this.client.baseUrl}/api/collections/${encodeURIComponent(this.name)}` +
      `/oauth/${encodeURIComponent(provider)}`;
    return `${base}?redirect=${encodeURIComponent(redirect)}`;
  }

  /**
   * The URL of a file field, optionally transformed.
   *
   *     img.src = users.fileUrl(record.id, "avatar", { w: 96, h: 96, fit: "cover" });
   *
   * An image is resized on the server, so a 96px avatar costs 96px of
   * bandwidth rather than whatever was uploaded. Transforms: `w`, `h`,
   * `fit` (contain | cover | stretch), `format` (jpeg | png | webp), `q`.
   *
   * The URL carries no token. A file behind a view rule needs the request to
   * be authenticated, which an `<img>` tag cannot do — such a file is fetched
   * and turned into an object URL instead.
   */
  fileUrl(id, field, transform = {}) {
    const path =
      `${this.client.baseUrl}/api/files/${encodeURIComponent(this.name)}` +
      `/${encodeURIComponent(id)}/${encodeURIComponent(field)}`;
    const params = new URLSearchParams();
    for (const [key, value] of Object.entries(transform)) {
      if (value !== undefined && value !== null && value !== "") {
        params.set(key, String(value));
      }
    }
    // Signed in: the file token, as an `<img>` cannot send a header (see `/api/files/token`).
    if (this.client.authStore.fileToken && !params.has("token")) params.set("token", this.client.authStore.fileToken);
    const query = params.toString();
    return query ? `${path}?${query}` : path;
  }

  /**
   * One file's bytes, fetched with the session's token.
   *
   *     const url = await files.fileObjectUrl(id, "blob", { w: 400 });
   *     img.src = url;
   *     // when the preview closes:
   *     URL.revokeObjectURL(url);
   *
   * The answer to the limitation on [`fileUrl`]: an `<img>` tag cannot send
   * an Authorization header, so a file behind a view rule cannot be displayed
   * by pointing at its URL. It has to be fetched and wrapped, which is what
   * this does.
   *
   * The caller owns the result and must revoke it. An object URL pins its
   * blob in memory until it is revoked or the document goes, so a gallery
   * that makes one per thumbnail and never revokes them is a leak that grows
   * with how long somebody stays on the page.
   */
  async fileObjectUrl(id, field, transform = {}) {
    const url = new URL(this.fileUrl(id, field, transform), location.href);
    const headers = {};
    if (this.client.authStore.token) {
      headers.Authorization = `Bearer ${this.client.authStore.token}`;
    }
    const res = await fetch(url, { headers });
    if (!res.ok) {
      const parsed = await res.json().catch(() => null);
      throw new SluurpError(res.status, parsed, url.pathname);
    }
    return URL.createObjectURL(await res.blob());
  }

  /**
   * One file's bytes as text, for previewing something readable.
   *
   * Capped rather than unbounded: a preview pane is four hundred pixels tall
   * and a log file is not, and "show me this file" should not mean "hold a
   * hundred megabytes in a string".
   */
  async fileText(id, field, { limit = 64 * 1024 } = {}) {
    const url = new URL(this.fileUrl(id, field), location.href);
    const headers = {};
    if (this.client.authStore.token) {
      headers.Authorization = `Bearer ${this.client.authStore.token}`;
    }
    const res = await fetch(url, { headers });
    if (!res.ok) {
      const parsed = await res.json().catch(() => null);
      throw new SluurpError(res.status, parsed, url.pathname);
    }
    const text = await res.text();
    return text.length > limit ? `${text.slice(0, limit)}\n…` : text;
  }

  /**
   * A `srcset` for one file, so the browser picks the size it needs.
   *
   * Widths above the original cost nothing: the server never upscales, and
   * returns the original instead.
   */
  srcset(id, field, widths = [400, 800, 1200], transform = {}) {
    return widths
      .map((w) => `${this.fileUrl(id, field, { ...transform, w })} ${w}w`)
      .join(", ");
  }

  /**
   * @param {object} [options]
   * @param {number} [options.page]
   * @param {number} [options.perPage]
   * @param {string} [options.sort]    e.g. "-created_at,name"
   * @param {string} [options.filter]  e.g. 'morning = true && date = "…"'
   */
  /**
   * A page of records. With `near`, the ones closest in meaning to those
   * words first, each with its `_score`, compared on the collection's
   * searchable fields or on `on` ("title,body"):
   *
   *     const { items } = await notes.list({ near: "museum trips" });
   */
  /**
   * The collection's fields as you meet them: each one's `type`, `required`, `values`, `relation`…, and
   * `read` and `write` (`"allow"`, `"conditional"` when only the record can say, or `"deny"`). Fields
   * you may not read are left out. Asked once, then kept.
   */
  fields() {
    const kept = (this.client.fieldsKept ??= new Map());
    if (!kept.has(this.name)) kept.set(this.name, this.client.send(this.#path("/fields")).then((r) => r.items).catch((e) => { kept.delete(this.name); throw e; }));
    return kept.get(this.name);
  }

  async list({ page, perPage, sort, filter, asOf, near, on, expand, fields } = {}) {
    return this.client.send(this.#path("/records"), {
      query: { page, perPage, sort, filter, asOf, near, on, expand: expandText(expand), fields },
    });
  }

  /**
   * A record's past, newest first, for a collection that keeps its history:
   * each version as you may see it, what changed from what to what, who,
   * when and why.
   *
   *     const { items } = await grades.history(id);
   *     items[0].changes; // [{ field: "value", from: 6, to: 8 }]
   */
  async history(id) {
    return this.client.send(this.#path(`/records/${encodeURIComponent(id)}/history`));
  }

  /** One version of a record, by its `seq` in the history. */
  async version(id, seq) {
    return this.client.send(this.#path(`/records/${encodeURIComponent(id)}/history/${seq}`));
  }

  /** Put a record back as a version had it — recreated if it was deleted. */
  async restore(id, seq, { reason } = {}) {
    return this.client.inTurn(this.name, id, () => this.client.send(this.#path(`/records/${encodeURIComponent(id)}/history/${seq}/restore`), { method: "POST", body: {}, reason }));
  }

  /** The changes after `since`, in order: `{ changes, next }`. */
  async changes(since = 0, { limit } = {}) {
    return this.client.send(this.#path("/changes"), { query: { since, limit } });
  }

  /** Every page of a query, for small collections that a UI renders whole. */
  /**
   * Every record, a page of 500 at a time: the first says how many pages
   * there are, and the rest are asked for side by side, a few at once — a
   * year's marks in the time of two requests, not eleven in a row.
   */
  async listAll(options = {}) {
    // Kept current in the browser, when only narrowed and sorted (see `synced`).
    if (this.client.syncedReads && Object.keys(options).every((k) => (k === "filter" || k === "sort" || k === "expand") && (typeof options[k] === "string" || (k === "expand" && typeof options[k] === "object")))) {
      return this.client.synced(this.name, options, () => this.#listAll(options));
    }
    return this.#listAll(options);
  }

  async #listAll(options) {
    const first = await this.list({ ...options, page: 1, perPage: 500 });
    const pages = [first.items];
    const rest = [];
    for (let page = 2; page <= (first.totalPages ?? 1); page++) rest.push(page);
    for (let at = 0; at < rest.length; at += 4) {
      const got = await Promise.all(rest.slice(at, at + 4).map((page) => this.list({ ...options, page, perPage: 500 })));
      for (const result of got) pages.push(result.items);
    }
    return pages.flat();
  }

  /** One record: from a list this page holds, kept current, else from the server. */
  async getOne(id, { expand, fields } = {}) {
    // Kept rows hold no related records: with `expand` or `fields`, the server's answer.
    const held = expand || fields ? null : this.client.held(this.name, id);
    if (held) return { ...held };
    return this.client.send(this.#path(`/records/${encodeURIComponent(id)}`), { query: { expand: expandText(expand), fields } });
  }

  /** The first match, or null — handy when a filter identifies one row. */
  async getFirst(filter) {
    const page = await this.list({ filter, perPage: 1 });
    return page.items[0] ?? null;
  }

  /**
   * `{ reason }` is kept with the change, where the collection keeps history.
   * In every list this page holds that its filter takes, at once (see
   * `creating` in `sluurp/sync`), and out again if the server says no.
   */
  async create(data, { reason } = {}) {
    const guess = typeof FormData !== "undefined" && data instanceof FormData ? null : this.client.creating(this.name, data);
    try {
      const row = await this.client.send(this.#path("/records"), { method: "POST", body: guess ? { ...data, id: guess.id } : data, reason });
      if (guess) this.client.settled(this.name, row);
      return row;
    } catch (error) {
      guess?.undo();
      throw error;
    }
  }

  /**
   * Changed on the server, and at once in every list and row this page
   * holds (see `sluurp/sync`): put back as it was if the server says no.
   */
  async update(id, data, { reason } = {}) {
    // The signed-in person's own password changing: their encryption keys locked with the new one first, while
    // this session still holds (a new password ends every session). Should the change then fail, the next
    // sign-in with the old password locks them with that again.
    if (typeof data?.password === "string" && data.password && id === this.client.authStore.record?.id) {
      await this.client.e2eKeys((e2e) => e2e.passwordChanged(data.password));
    }
    const undo = typeof FormData !== "undefined" && data instanceof FormData ? () => {} : this.client.optimistic(this.name, id, data);
    try {
      const row = await this.client.inTurn(this.name, id, () => this.client.send(this.#path(`/records/${encodeURIComponent(id)}`), {
        method: "PATCH",
        body: data,
        reason,
      }));
      this.client.settled(this.name, row);
      return row;
    } catch (error) {
      undo();
      throw error;
    }
  }

  /**
   * Put a file in one of this collection's `file` fields.
   *
   *     await files.upload(record.id, "blob", input.files[0]);
   *
   * The record must exist first: a file field holds a filename, and there is
   * nowhere to put one until there is a row to put it in. So an upload is
   * two steps — create, then upload — and a failure of the second leaves a
   * record with an empty field rather than bytes belonging to nothing.
   *
   * This goes through the collection's *update* rule, exactly as writing any
   * other field would. There is no separate upload permission to get out of
   * step with the rest.
   *
   * Two ways it can be refused that a JSON write cannot be: the file is over
   * the per-file ceiling, or the project is out of its storage allowance.
   * Both come back as an ordinary error with a sentence worth showing.
   *
   * `name` overrides the filename, for a `File` that has a useless one — a
   * canvas export is called `blob`.
   */
  async upload(id, field, file, { name } = {}) {
    const form = new FormData();
    form.append("file", file, name ?? file.name ?? "upload");
    return this.client.inTurn(this.name, id, () => this.client.send(
      `/files/${encodeURIComponent(this.name)}/${encodeURIComponent(id)}` +
        `/${encodeURIComponent(field)}`,
      { method: "POST", body: form },
    ));
  }

  /**
   * Create a record with a file in it, in one request: the record is made
   * with its file or not at all, so a required file field holds, and a
   * refused upload leaves no row naming a file that was never stored.
   */
  async createWithFile(data, field, file, { name } = {}) {
    const form = new FormData();
    form.append("data", JSON.stringify(data));
    form.append(field, file, name ?? file.name ?? "upload");
    return this.client.send(this.#path("/records"), { method: "POST", body: form });
  }

  /** Delete a record; answers `{ bin }`, which `sluurp.restore(bin)` undoes. */
  /** Deleted on the server, and at once from every list this page holds: back if the server says no. */
  async delete(id, { reason } = {}) {
    const undo = this.client.optimistic(this.name, id, null);
    try {
      return await this.client.inTurn(this.name, id, () => this.client.send(this.#path(`/records/${encodeURIComponent(id)}`), {
        method: "DELETE",
        reason,
      }));
    } catch (error) {
      undo();
      throw error;
    }
  }

  /** Sign in against this collection and remember the token. */
  /**
   * Sign in with a password.
   *
   *     const out = await users.authWithPassword(email, password);
   *     if (out.mfaRequired) {
   *       // Ask for the six digits, then:
   *       await users.verifyTwoFactor(out.ticket, code);
   *     }
   *
   * For somebody with a second factor this does not sign in: it resolves
   * with `{ mfaRequired: true, ticket }`, and nothing is stored until
   * `verifyTwoFactor` has been given the code.
   */
  async authWithPassword(identity, password) {
    const out = await this.client.send(this.#path("/auth-with-password"), {
      method: "POST",
      body: { identity, password },
    });
    // Only a real session is kept. A challenge is not one, and storing its
    // absent token would leave the store holding `undefined` and claiming
    // to be signed in.
    if (out.token) {
      this.client.authStore.save(out.token, out.record, out.fileToken);
      this.client.afterSignIn((e2e) => e2e.signedIn(this.client, out.record.id, password));
    } else if (out.mfaRequired) {
      // Held for the code, in memory only: the keys are opened with it once the sign-in is finished.
      this.#password = password;
    }
    return out;
  }

  /** A password given to a sign-in still waiting for its second factor. */
  #password = null;

  /** Finish a sign-in that asked for a second factor. */
  async verifyTwoFactor(ticket, code) {
    const out = await this.client.send(this.#path("/2fa/verify"), {
      method: "POST",
      body: { ticket, code },
    });
    this.client.authStore.save(out.token, out.record, out.fileToken);
    const password = this.#password;
    this.#password = null;
    if (password) this.client.afterSignIn((e2e) => e2e.signedIn(this.client, out.record.id, password));
    return out;
  }

  /**
   * The signed-in person's own second factor.
   *
   *     const { qr, secret } = await users.twoFactor.setup(); // show the QR
   *     await users.twoFactor.enable(code);                   // proves the app has it
   *     await users.twoFactor.disable(code);
   *     const { enabled } = await users.twoFactor.status();
   *
   * Recovery is an administrator's, not codes in a drawer: somebody who
   * loses the phone asks, and it is turned off from their record.
   */
  get twoFactor() {
    const send = (suffix, body) =>
      this.client.send(this.#path(`/2fa${suffix}`), body ? { method: "POST", body } : {});
    return {
      status: () => send(""),
      setup: () => send("/setup", {}),
      enable: (code) => send("/enable", { code }),
      disable: (code) => send("/disable", { code }),
    };
  }

  /** Exchange a valid token for a fresh one. */
  /**
   * Send a password reset link to an address.
   *
   *     await sluurp.collection("users").requestPasswordReset(email);
   *     show("If there is an account for that address, a link is on its way.");
   *
   * Resolves the same way whether or not the address has an account — so
   * say so in those words, rather than "sent", which would be a promise the
   * server is deliberately not making. The link opens Sluurp's own page at
   * `/_/reset-password`, so an application does not have to write one.
   */
  async requestPasswordReset(email) {
    return this.client.send(`/collections/${this.name}/request-password-reset`, {
      method: "POST",
      body: { email },
    });
  }

  /**
   * Email a sign-in link to an address, instead of asking for a password.
   *
   *     await sluurp.collection("users").requestSigninLink(email);
   *     show("If there is an account for that address, a link is on its way.");
   *
   * A choice for this one sign-in: the account keeps its password. The link
   * opens Sluurp's page at `/_/signin`, which returns to `redirect` (a path
   * on this site) with the session in the fragment — the same hand-off a
   * provider sign-in uses, so `captureOAuthToken()` completes it.
   */
  async requestSigninLink(email, { redirect } = {}) {
    return this.client.send(`/collections/${this.name}/request-signin-link`, {
      method: "POST",
      body: { email, redirect: redirect ?? location.pathname + location.hash },
    });
  }

  /**
   * Spend a reset link, for an application that would rather host the page
   * itself: read `token` from the address and call this with the new password.
   */
  async confirmPasswordReset(token, password) {
    return this.client.send(`/collections/${this.name}/confirm-password-reset`, {
      method: "POST",
      body: { token, password },
    });
  }

  async authRefresh() {
    const out = await this.client.send(this.#path("/auth-refresh"), { method: "POST" });
    this.client.authStore.save(out.token, out.record, out.fileToken);
    return out;
  }

  /**
   * Open an account, and be signed in on the way out.
   *
   *     await users.signUp({ invite, password, first_name: "Homer" });
   *
   * Whether this is allowed at all is the app's `signups` setting, not
   * something the page decides: `open` takes anybody, `invite` needs a live
   * invitation, `closed` takes nobody. What the invitation grants — an
   * organisation, a set of roles — comes from the invitation and not from
   * here, so adding a field to this call cannot make the account something
   * it was not offered.
   */
  async signUp({ invite, email, password, ...rest } = {}) {
    const out = await this.client.send(this.#path("/signup"), {
      method: "POST",
      body: { invite, email, password, ...rest },
    });
    this.client.authStore.save(out.token, out.record, out.fileToken);
    return out;
  }

  /**
   * Invite somebody into this collection.
   *
   *     await users.invite("homer@springfield.k12.us", {
   *       fields: { org, roles: ["parent"] },
   *       collect: [{ field: "first_name", label: "Given name", required: true }],
   *       links: [{ collection: "custodies",
   *                 fields: { role: "parent", custodian: "@invited", child: bart.id } }],
   *     });
   *
   * `fields` is the half the inviter decides and `collect` is what the person
   * accepting will be asked for. `links` are rows created alongside the
   * account, with `@invited` standing in for the id it does not have yet.
   */
  async invite(email, { fields, collect, links, expires } = {}) {
    return this.client.send(this.#path("/invites"), {
      method: "POST",
      body: { email, fields, collect, links, expires },
    });
  }

  /**
   * The signed-in person's account security log, newest first: each sign-in and how, failed passwords, password
   * changes, two-step sign-in and passkeys, with the IP address, location and device. An administrator reads
   * anyone's by passing their id.
   */
  async securityLog({ id, limit } = {}) {
    const path = id ? this.#path(`/records/${encodeURIComponent(id)}/security-log`) : this.#path("/security-log");
    return (await this.client.send(path, { query: { limit } })).items;
  }

  /** Every invitation sent for this collection, newest first. */
  async invites() {
    const page = await this.client.send(this.#path("/invites"));
    return page.items;
  }

  async revokeInvite(id) {
    return this.client.send(this.#path(`/invites/${encodeURIComponent(id)}`), {
      method: "DELETE",
    });
  }
}

export default Sluurp;
