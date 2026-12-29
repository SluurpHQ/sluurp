/**
 * Sluurp live views.
 *
 * Served at `/sluurp-live.js`, so a page uses it with no build step:
 *
 *     import { mount } from "sluurp/live";
 *     await mount("#register", "register");
 *
 * The server holds the state and the template; this file sends events and
 * applies patches. It deliberately has no dependencies — the whole of it is
 * an event delegate, a string reassembly, and a DOM morph.
 *
 * Authentication is not reimplemented here: requests go through the ordinary
 * Sluurp client, so a view sees exactly the identity the REST API would, and
 * signing in anywhere signs in for views too.
 *
 * # Events
 *
 * Elements opt in with attributes:
 *
 *     <button sluurp-click="bump">+1</button>
 *     <input sluurp-input="search" name="q">
 *     <form sluurp-submit="save">…</form>
 *
 * The value is the event name the server's `handle` receives. Payloads carry
 * the element's value, the form's fields, and any `sluurp-value-*` attributes.
 *
 * # Filtering
 *
 * A field with `sluurp-filter` hides, as it is typed in, the elements whose
 * `data-filter` does not contain its words: in the browser, with no request.
 *
 *     <input sluurp-filter>  <li data-filter="janey borton">…</li>
 *
 * A clicked element with `aria-pressed` flips it at once, before the server
 * answers; its patch then says what is so.
 */

import { Sluurp } from "./sluurp.js";

const EVENTS = ["click", "input", "change", "submit", "keyup"];

/**
 * Elements carrying this keep their children across patches.
 *
 *     <div sluurp-ignore>…a reactive component lives here…</div>
 */
export const IGNORE_ATTRIBUTE = "sluurp-ignore";

/** The views on the page, for mounting again when their code changes (while developing). */
const views = new Set();
// Its file saved: each view of that name mounted again in place, what it shows morphed to the new render.
globalThis.__sluurp_live_remount = async (name) => {
  const mine = [...views].filter((v) => v.name === name);
  await Promise.all(mine.map((v) => v.remount().catch(() => {})));
  return mine.length;
};

export class LiveView {
  #target;
  #name;
  #client;
  #session = null;
  #statics = [];
  #dynamics = [];
  #source = null;
  #closed = false;

  #params = null;

  /**
   * `params` is what the view's `mount(ctx, params)` is handed: which record
   * or which day to open on. Untrusted, as an event's payload is.
   */
  constructor(target, name, { client, params } = {}) {
    this.#target =
      typeof target === "string" ? document.querySelector(target) : target;
    if (!this.#target) throw new Error(`no element for ${target}`);
    this.#name = name;
    // Reusing the client is what carries the caller's token, so a view's
    // rule sees the same identity the REST API would.
    this.#client = client ?? new Sluurp();
    this.#params = params ?? null;
  }

  get name() {
    return this.#name;
  }

  /** Mounted again (its code changed): the same place, the new render morphed in, no flash. */
  async remount() {
    this.#source?.close();
    return this.start(true);
  }

  async start(again = false) {
    views.add(this);
    const mounted = await this.#client.send(
      `/live/${encodeURIComponent(this.#name)}`,
      { method: "POST", body: this.#params === null ? {} : { params: this.#params } },
    );
    this.#session = mounted.session;
    this.#statics = mounted.statics;
    this.#dynamics = mounted.dynamics;

    // First render replaces wholesale; only later ones are morphed.
    if (again) morph(this.#target, mounted.html);
    else this.#target.innerHTML = mounted.html;
    // Stopped while it was being mounted: nothing to show, nothing to say.
    if (this.#closed) return this;
    this.#listen();
    this.#attach();
    report(this, "live");
    return this;
  }

  /**
   * Send an event to the view, from outside it.
   *
   * A live view normally drives itself: the markup it renders carries
   * `sluurp-click` and `sluurp-change`, and this file wires them up. That
   * covers everything *inside* the view and nothing around it — which used
   * to mean a page could not put its own controls above a view and have them
   * mean anything, so views grew plain server-rendered pickers instead of
   * using the components the rest of the page uses.
   *
   * The payload is whatever the view's `handle` expects; nothing here
   * inspects it.
   */
  async send(event, payload = {}) {
    return this.#send(event, payload);
  }

  stop() {
    views.delete(this);
    this.#closed = true;
    this.#source?.close();
    report(this, null);
  }

  #attach() {
    if (this.#closed) return;
    // EventSource cannot carry headers, so the session id is the credential
    // here. It is unguessable and single-use: attaching takes the stream, so
    // a second attach with the same id gets nothing.
    const url = new URL(
      `/api/live/${encodeURIComponent(this.#name)}/events`,
      location.href,
    );
    url.searchParams.set("session", this.#session);
    if (this.#client.project) url.searchParams.set("project", this.#client.project);
    this.#source = new EventSource(url);
    this.#source.addEventListener("patch", (e) => this.#apply(JSON.parse(e.data)));
    this.#source.onerror = () => {
      this.#source.close();
      report(this, "reconnecting");
      // The server may be restarting. Re-mounting rather than reattaching is
      // deliberate: the session may be gone, and a fresh mount is always
      // valid whereas a stale session id is not.
      if (!this.#closed) setTimeout(() => this.start().catch(() => {}), 1000);
    };
  }

  #apply(patch) {
    if (patch.kind === "replace") morph(this.#target, patch.html);
    else {
      for (const [index, value] of Object.entries(patch.d)) {
        this.#dynamics[Number(index)] = value;
      }
      morph(this.#target, this.#assemble());
    }
    this.#filter();
  }

  /** The rows shown as the `sluurp-filter` field says, again after each patch. */
  #filter() {
    const field = this.#target.querySelector("[sluurp-filter]");
    const words = (field?.value ?? "").trim().toLowerCase();
    for (const row of this.#target.querySelectorAll("[data-filter]")) {
      row.hidden = !!words && !row.dataset.filter.toLowerCase().includes(words);
    }
  }

  /** Statics and dynamics interleaved — the same join the server does. */
  #assemble() {
    let out = "";
    this.#statics.forEach((part, i) => {
      out += part + (i < this.#dynamics.length ? this.#dynamics[i] : "");
    });
    return out;
  }

  #listening = false;

  // Once: mounted again (a reconnect, new code), the same listeners serve the new session.
  #listen() {
    if (this.#listening) return;
    this.#listening = true;
    this.#target.addEventListener("input", (e) => {
      if (e.target.closest?.("[sluurp-filter]")) this.#filter();
    });
    for (const kind of EVENTS) {
      this.#target.addEventListener(kind, (e) => {
        const element = e.target.closest?.(`[sluurp-${kind}]`);
        if (!element || !this.#target.contains(element)) return;
        if (kind === "submit") e.preventDefault();
        if (kind === "click" && element.hasAttribute("aria-pressed")) {
          element.setAttribute("aria-pressed", String(element.getAttribute("aria-pressed") !== "true"));
        }
        this.#send(element.getAttribute(`sluurp-${kind}`), payloadFor(element, e));
      });
    }
  }

  async #send(event, payload, again = true) {
    if (!this.#session) return;
    try {
      await this.#client.send(`/live/${encodeURIComponent(this.#name)}/event`, {
        method: "POST",
        body: { session: this.#session, event, payload },
      });
    } catch (e) {
      // An expired session is recoverable: mount again, then send the event
      // that found it gone, so the click is not lost.
      if (e.status !== 404 || !again) throw e;
      await this.start();
      return this.#send(event, payload, false);
    }
  }
}

/** What the server's `handle` receives alongside the event name. */
function payloadFor(element, domEvent) {
  const payload = {};

  for (const attr of element.attributes) {
    if (attr.name.startsWith("sluurp-value-")) {
      payload[attr.name.slice("sluurp-value-".length)] = attr.value;
    }
  }

  if (element.tagName === "FORM") {
    for (const [key, value] of new FormData(element)) payload[key] = value;
  } else if ("value" in element) {
    payload.value = element.type === "checkbox" ? element.checked : element.value;
    if (element.name) payload.name = element.name;
  }

  if (domEvent?.type === "keyup") payload.key = domEvent.key;
  return payload;
}

/**
 * Patch `target` to look like `html`, reusing nodes instead of replacing them.
 *
 * Replacing innerHTML would be simpler and is wrong: it destroys focus,
 * selection, scroll position and anything typed but not yet submitted. Those
 * are exactly the things a live-updating page must not lose, so the walk
 * below exists to preserve them.
 */
/**
 * Each mounted view's state; the page's is what they come to together.
 *
 * Said as the last view to speak, a view stopped just after another started
 * — a screen rendered twice, a view stopped mid-mount — said "nothing is live"
 * over one that was, and the page's mark went out while it was live.
 */
const states = new Map();
function report(view, state) {
  if (state) states.set(view, state);
  else states.delete(view);
  const all = [...states.values()];
  indicator(all.includes("reconnecting") ? "reconnecting" : all.length ? "live" : null);
}

/**
 * Say, on the page, that this page is live.
 *
 * A page that changes under the reader without them touching it should say
 * why. It also shows when the connection has dropped, which is the moment the
 * page stops being live and starts being a photograph of when it was.
 *
 * One badge per page however many views are mounted: it is a property of the
 * page, not of a view.
 */
function indicator(state) {
  // Said to the page as well, so a page can show it its own way: an icon on
  // its logo rather than a pill in a corner. `<html data-live-badge="off">`
  // then turns the pill off. The state is "live", "reconnecting", or null
  // once nothing live is mounted.
  document.dispatchEvent(new CustomEvent("sluurp:live", { detail: { state } }));
  const id = "sluurp-live-badge";
  let badge = document.getElementById(id);
  if (document.documentElement.dataset.liveBadge === "off") {
    badge?.remove();
    return;
  }

  if (!state) {
    badge?.remove();
    return;
  }
  if (!badge) {
    badge = document.createElement("div");
    badge.id = id;
    badge.setAttribute("role", "status");
    document.body.append(badge);
    installBadgeStyle();
  }
  badge.dataset.state = state;
  badge.textContent = state === "live" ? "LIVE" : "RECONNECTING";
  badge.setAttribute(
    "aria-label",
    state === "live"
      ? "This page updates by itself"
      : "The live connection dropped; reconnecting",
  );
}

function installBadgeStyle() {
  const id = "sluurp-live-badge-style";
  if (document.getElementById(id)) return;
  const style = document.createElement("style");
  style.id = id;
  // Its own colours rather than the theme's: a page need not have loaded one,
  // and this has to be legible on whatever it lands on.
  style.textContent = `
    #sluurp-live-badge {
      position: fixed; bottom: 12px; left: 12px; z-index: 2147483000;
      display: flex; align-items: center; gap: 6px;
      padding: 4px 10px 4px 8px; border-radius: 999px;
      font: 600 11px/1.4 ui-sans-serif, system-ui, sans-serif;
      letter-spacing: 0.06em;
      color: #fff; background: #d92d20;
      box-shadow: 0 1px 4px rgb(0 0 0 / 0.25);
      pointer-events: none;
    }
    #sluurp-live-badge::before {
      content: ""; width: 7px; height: 7px; border-radius: 50%;
      background: currentColor; opacity: 0.9;
      animation: sluurp-live-pulse 2s ease-in-out infinite;
    }
    #sluurp-live-badge[data-state="reconnecting"] {
      background: #6b7280;
    }
    @media (prefers-reduced-motion: reduce) {
      #sluurp-live-badge::before { animation: none; }
    }
    @keyframes sluurp-live-pulse {
      0%, 100% { opacity: 0.35; }
      50% { opacity: 1; }
    }`;
  document.head.append(style);
}

export function morph(target, html) {
  const next = document.createElement("template");
  next.innerHTML = html;
  morphChildren(target, next.content);
}

function morphChildren(current, next) {
  const currentNodes = Array.from(current.childNodes);
  const nextNodes = Array.from(next.childNodes);

  for (let i = 0; i < nextNodes.length; i++) {
    const wanted = nextNodes[i];
    const existing = currentNodes[i];

    if (!existing) {
      current.appendChild(wanted.cloneNode(true));
      continue;
    }
    if (existing.nodeType !== wanted.nodeType || existing.nodeName !== wanted.nodeName) {
      current.replaceChild(wanted.cloneNode(true), existing);
      continue;
    }
    if (existing.nodeType === Node.TEXT_NODE) {
      // Assigning an identical value still dirties the node in some engines.
      if (existing.nodeValue !== wanted.nodeValue) existing.nodeValue = wanted.nodeValue;
      continue;
    }
    if (existing.nodeType === Node.ELEMENT_NODE) {
      morphElement(existing, wanted);
    }
  }

  // Anything left over belonged to the previous render.
  for (let i = currentNodes.length - 1; i >= nextNodes.length; i--) {
    current.removeChild(currentNodes[i]);
  }
}

function morphElement(existing, wanted) {
  // A region owned by something else — a reactive component, a third-party
  // widget, a canvas — keeps its own DOM. Without this the morph would
  // rebuild it on every patch and destroy whatever state it holds.
  if (existing.hasAttribute("sluurp-ignore")) return;

  // An island owns what it added to the server's markup. The same island, drawn the same, is
  // kept with its state; drawn otherwise (another page's sidebar, other props), it starts again
  // from the new markup, rather than having what it added taken away under it.
  if (existing.tagName === "SLUURP-ISLAND" && existing.__server !== undefined) {
    const sameAttributes = existing.getAttribute("src") === wanted.getAttribute("src") && existing.getAttribute("props") === wanted.getAttribute("props");
    if (sameAttributes && existing.__server === wanted.innerHTML) return;
    existing.replaceWith(document.importNode(wanted, true));
    return;
  }

  for (const attr of wanted.attributes) {
    if (existing.getAttribute(attr.name) !== attr.value) {
      existing.setAttribute(attr.name, attr.value);
    }
  }
  for (const attr of Array.from(existing.attributes)) {
    if (!wanted.hasAttribute(attr.name)) existing.removeAttribute(attr.name);
  }

  // A field the user is currently typing in keeps what they typed. The server
  // is authoritative about everything except the thing under the cursor;
  // overwriting that would delete characters mid-word.
  const isFocusedField =
    existing === document.activeElement &&
    (existing.tagName === "INPUT" || existing.tagName === "TEXTAREA");

  if (!isFocusedField && "value" in existing && wanted.hasAttribute("value")) {
    const value = wanted.getAttribute("value");
    if (existing.value !== value) existing.value = value;
  }

  morphChildren(existing, wanted);
}

/** Mount a view into an element and start it. */
export async function mount(target, name, options) {
  return new LiveView(target, name, options).start();
}

export default mount;
