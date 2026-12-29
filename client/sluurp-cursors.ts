/**
 * Everybody's pointer, live, over a page: `sluurp/cursors`.
 *
 *     import { liveCursors } from "sluurp/cursors";
 *     const stop = liveCursors("todos:*", { over: document.querySelector("main") });
 *
 * Each person is a coloured arrow with their name beside it, the colour
 * theirs on every screen (chosen from their id, from a set picked to tell
 * apart) — and with it what they are doing:
 *
 * - **what they have selected**, painted over the same text here in their
 *   colour, and its words beside their cursor;
 * - **what they are typing**, the field ringed in their colour and their
 *   words shown beside their cursor as they write them (never a password
 *   field's, nor one marked `data-private`).
 *
 * A pointer is said as the element under it — a path of child indexes from
 * `over` — and where in that element it is, as fractions of its width and
 * height; a place in the text, as such a path and an offset. So each is
 * found again on the same thing in every window of the same page, however
 * wide, however the layout flowed. All of it goes over the ephemeral socket (`/api/ws`, `emit`):
 * said, never stored, to whoever is in the topic — a record (`lists:abc`) or
 * a whole collection (`todos:*`), which the server lets in whoever may read
 * it.
 *
 * As smooth as the screen: what changed is sent at most once a frame, and
 * each cursor seen is eased toward where it was last said to be, every
 * frame, so an uneven network still renders an even glide.
 */
import { Sluurp } from "sluurp";

/** A still pointer shown in full this long, then faded out over the next {@link FADE_FOR}. */
export const STILL_FOR = 3_000;
export const FADE_FOR = 12_000;
/** How much of a pointer still this long is shown: all of it, then less, then none. */
export const fading = (still: number) => (still <= STILL_FOR ? 1 : Math.max(0, 1 - (still - STILL_FOR) / FADE_FOR));

/** Twelve hues that stay apart from each other, on light and dark alike. */
const COLORS = ["#e11d48", "#ea580c", "#ca8a04", "#16a34a", "#0d9488", "#0284c7", "#4f46e5", "#9333ea", "#db2777", "#65a30d", "#0891b2", "#c026d3"];
const ANIMALS = ["Otter", "Heron", "Lynx", "Panda", "Koala", "Falcon", "Badger", "Gecko", "Moose", "Puffin", "Tapir", "Wombat"];

/** A pencil, for what somebody is typing (Lucide's pencil-line). */
const ICON_TYPING = `<path d="M12 20h9"/><path d="M16.376 3.622a1 1 0 0 1 3.002 3.002L7.368 18.635a2 2 0 0 1-.855.506l-2.872.838a.5.5 0 0 1-.62-.62l.838-2.872a2 2 0 0 1 .506-.854z"/>`;
/** A text cursor, for text somebody has selected (Lucide's text-cursor). */
const ICON_SELECTED = `<path d="M17 22h-1a4 4 0 0 1-4-4V6a4 4 0 0 1 4-4h1"/><path d="M7 22h1a4 4 0 0 0 4-4v-1"/><path d="M7 2h1a4 4 0 0 1 4 4v1"/>`;

const hash = (s: string) => [...s].reduce((h, c) => (h * 31 + c.charCodeAt(0)) >>> 0, 7);

/** A place in the text: child indexes from `over` down to a node, and an offset in it. */
type Point = { p: number[]; o: number };
type Span = { a: Point; b: Point };
type Said = {
  id: string;
  name: string;
  color: string;
  /** Where, relative to `over`, when nothing better is known: a fraction of its width, pixels from its top. */
  x: number;
  y: number;
  /** The element under the pointer, and where in it. */
  at?: { p: number[]; fx: number; fy: number } | null;
  gone?: boolean;
  /** Outside what the cursors are about (see `over`): not shown. */
  out?: boolean;
  /** What they have selected, and its words. */
  sel?: Span | null;
  quote?: string | null;
  /** The field they are typing in, and what is in it. */
  typing?: { p: number[]; text: string } | null;
  /** What the app shares beside the pointer (see `CursorOptions.state`). */
  state?: unknown;
  /** Which of several things on the topic it is over (see `CursorOptions.channel`). */
  ch?: string;
};
/** A cursor shown: where it is drawn now, in the page's pixels, eased toward where it is said to be. */
type Seen = { el: HTMLElement; bubble: HTMLElement; said: Said; x: number; y: number; placed?: boolean; last: number; marks: HTMLElement[]; moved: number; motion: string };

/** Somebody else on the page, as `onState` hears of them. */
export interface Other {
  id: string;
  name: string;
  color: string;
  state: unknown;
}

export interface CursorOptions {
  /**
   * What the cursors are about: positions are relative to it, and a cursor
   * is shared and shown only while it is inside. The page's `<body>` by
   * default — the whole page.
   */
  over?: HTMLElement;
  /** The name shown beside this person's cursor. By default who is signed in, or an animal. */
  name?: string;
  client?: Sluurp;
  /**
   * Draw this person's own pointer as the others see it — the arrow in their colour, their name — in place of the
   * system's. Off unless `true`: a drawn pointer trails the real one by a frame or more, which a fast display shows.
   */
  own?: boolean;
  /**
   * What the app shares beside the pointer — the cells chosen, a tool picked
   * — read each frame and sent when it changes. Kept by the others for as
   * long as this page is open, still or not: said again now and then, so a
   * person who stops moving is not forgotten, though their pointer fades.
   */
  state?: () => unknown;
  /** Told whenever what somebody else shares changes, or they come or go: everybody else, with their name and colour. */
  onState?: (others: Other[]) => void;
  /**
   * A space of the page's own, for something panned and zoomed (a board, a map): a pointer is said in its units
   * and drawn where that place is on each screen, however each has it panned or zoomed. `from` turns a point in
   * the window into the space's; `to`, back.
   *
   *     space: { from: (x, y) => toBoard(x, y), to: (x, y) => toWindow(x, y) }
   */
  space?: { from: (clientX: number, clientY: number) => { x: number; y: number }; to: (x: number, y: number) => { x: number; y: number } };
  /**
   * Which of several things on one topic the cursors are over (two boards on one page): each shows only the
   * pointers of its own, as if each had a topic to itself.
   */
  channel?: string;
}

/** The path from `root` to `node`, as child indexes; `null` when it is not inside. */
function pathOf(root: Node, node: Node): number[] | null {
  const path: number[] = [];
  let at: Node | null = node;
  while (at && at !== root) {
    const parent: Node | null = at.parentNode;
    if (!parent) return null;
    path.unshift(Array.prototype.indexOf.call(parent.childNodes, at));
    at = parent;
  }
  return at === root ? path : null;
}

function nodeAt(root: Node, path: number[]): Node | null {
  let at: Node | null = root;
  for (const i of path) at = at?.childNodes[i] ?? null;
  return at;
}

const lengthOf = (n: Node) => (n.nodeType === 3 ? (n as Text).length : n.childNodes.length);

function rangeOf(root: Node, span: Span): Range | null {
  const a = nodeAt(root, span.a.p);
  const b = nodeAt(root, span.b.p);
  if (!a || !b) return null;
  try {
    const r = document.createRange();
    r.setStart(a, Math.min(span.a.o, lengthOf(a)));
    r.setEnd(b, Math.min(span.b.o, lengthOf(b)));
    return r;
  } catch {
    return null;
  }
}

const secret = (el: Element) =>
  (el instanceof HTMLInputElement && ["password", "hidden"].includes(el.type)) || !!el.closest("[data-private]");

/** Show everybody's cursor over the page, and send ours. Returns a function that stops. */
export function liveCursors(topic: string, options: CursorOptions = {}): () => void {
  // Called while the page is drawn on the server (its stand-in DOM says so; or no document at all),
  // with nobody to show: nothing to do.
  if ((globalThis as { __sluurp_server?: boolean }).__sluurp_server || typeof document === "undefined") return () => {};
  const client = options.client ?? new Sluurp();
  const over = options.over ?? document.body;
  // This tab's id, kept for as long as the tab is: a reload is the same
  // cursor — replacing the one the others already show, not a second one
  // beside it — the same animal in the same colour; another tab is another.
  const id = (() => {
    try {
      const kept = sessionStorage.getItem("sluurp.cursor");
      if (kept) return kept;
      const made = crypto.randomUUID();
      sessionStorage.setItem("sluurp.cursor", made);
      return made;
    } catch {
      return crypto.randomUUID();
    }
  })();
  const who = (client as unknown as { authStore?: { record?: { name?: string; email?: string } | null } }).authStore?.record;
  const name = options.name ?? who?.name ?? who?.email?.split("@")[0] ?? `${ANIMALS[hash(id) % ANIMALS.length]}`;
  const color = COLORS[hash(id) % COLORS.length];

  const layer = document.createElement("div");
  layer.setAttribute("aria-hidden", "true");
  layer.style.cssText = "position:absolute;left:0;top:0;width:0;height:0;pointer-events:none;z-index:2147483000";
  document.body.append(layer);

  const socket = client.socket();
  socket.join(topic);

  // Ours: noted as it happens, sent at most once a frame, and only when it changed.
  const mine: Said = { id, name, color, x: 0, y: 0, ch: options.channel };
  let sent = "";
  let sentAt = 0;
  // Where the pointer is in the window, kept: scrolling moves the page under
  // a pointer that does not move, and what it is over changes with it.
  let pointer: { x: number; y: number } | null = null;
  const within = (x: number, y: number) => {
    if (over === document.body) return true;
    const r = over.getBoundingClientRect();
    return x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
  };
  const move = (e: { clientX: number; clientY: number }) => {
    pointer = { x: e.clientX, y: e.clientY };
    mine.out = !within(e.clientX, e.clientY) || undefined;
    if (options.space) {
      const at = options.space.from(e.clientX, e.clientY);
      mine.x = Math.round(at.x * 10) / 10;
      mine.y = Math.round(at.y * 10) / 10;
      mine.at = null;
      return;
    }
    const r = over.getBoundingClientRect();
    mine.x = (e.clientX - r.left) / Math.max(1, r.width);
    mine.y = e.clientY - r.top;
    // The element under it, as every window has it: the same button, the
    // same row, wherever the layout put them.
    const under = document.elementFromPoint(e.clientX, e.clientY);
    const p = under && under !== over && over.contains(under) ? pathOf(over, under) : null;
    if (p && under) {
      const b = under.getBoundingClientRect();
      const round = (n: number) => Math.round(n * 1000) / 1000;
      mine.at = { p, fx: round((e.clientX - b.left) / Math.max(1, b.width)), fy: round((e.clientY - b.top) / Math.max(1, b.height)) };
    } else {
      mine.at = null;
    }
  };
  const selection = () => {
    // Words chosen inside a field the page does not report as a selection:
    // read from the field, if it is inside and not a secret one.
    const field = document.activeElement;
    if ((field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement) && over.contains(field) && !secret(field)) {
      const from = field.selectionStart ?? 0;
      const to = field.selectionEnd ?? 0;
      if (from !== to) {
        const words = field.value.slice(from, to).replace(/\s+/g, " ").trim();
        mine.quote = words ? (words.length > 140 ? `${words.slice(0, 139)}…` : words) : null;
        mine.sel = null;
        return;
      }
    }
    const s = getSelection();
    if (!s || s.isCollapsed || !s.rangeCount) {
      mine.sel = null;
      mine.quote = null;
      return;
    }
    const r = s.getRangeAt(0);
    const a = pathOf(over, r.startContainer);
    const b = pathOf(over, r.endContainer);
    // Only what is chosen inside what the cursors are about: words chosen
    // elsewhere on the page are nobody else's business, nor where they are.
    if (!a || !b) {
      mine.sel = null;
      mine.quote = null;
      return;
    }
    const words = s.toString().replace(/\s+/g, " ").trim();
    mine.quote = words ? (words.length > 140 ? `${words.slice(0, 139)}…` : words) : null;
    mine.sel = { a: { p: a, o: r.startOffset }, b: { p: b, o: r.endOffset } };
  };
  const typed = (e: Event) => {
    const el = e.target as Element;
    if (!(el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) || secret(el)) return;
    const p = pathOf(over, el);
    mine.typing = p && el.value ? { p, text: el.value.slice(-80) } : null;
  };
  const blurred = () => {
    mine.typing = null;
  };
  const leave = () => socket.emit(topic, "cursor", { id, name, color, x: 0, y: 0, gone: true, ch: options.channel } satisfies Said);
  const scrolled = () => pointer && move({ clientX: pointer.x, clientY: pointer.y });
  addEventListener("pointermove", move, { passive: true });
  addEventListener("scroll", scrolled, { passive: true, capture: true });
  document.addEventListener("selectionchange", selection);
  over.addEventListener("input", typed);
  // A field's words chosen: not always a `selectionchange` of the page's.
  over.addEventListener("select", selection);
  over.addEventListener("keyup", selection);
  over.addEventListener("pointerup", selection);
  over.addEventListener("focusout", blurred);
  addEventListener("pagehide", leave);

  // Theirs.
  const seen = new Map<string, Seen>();
  // Said by another browser: a colour only if it is one, never markup.
  const tintOf = (said: Said) => (/^#[0-9a-f]{6}$/i.test(said.color) ? said.color : COLORS[hash(said.id) % COLORS.length]);
  const draw = (said: Said): Seen => {
    const tint = tintOf(said);
    const el = document.createElement("div");
    el.className = "sluurp-cursor";
    el.style.cssText = "position:absolute;left:0;top:0;will-change:transform;transition:opacity .2s";
    el.innerHTML = `<svg width="18" height="18" viewBox="0 0 18 18" style="display:block;filter:drop-shadow(0 1px 1.5px rgb(0 0 0/.35))"><path d="M2 1.5 L2 15 L6 11.2 L8.8 17 L11.2 15.9 L8.5 10.3 L14 10.3 Z" fill="${tint}" stroke="white" stroke-width="1.2" stroke-linejoin="round"/></svg><span style="position:absolute;left:14px;top:16px;padding:1px 7px;border-radius:999px;font:600 11px/18px system-ui,sans-serif;color:white;white-space:nowrap;background:${tint};box-shadow:0 1px 2px rgb(0 0 0/.25)"></span><span style="position:absolute;left:22px;top:36px;width:max-content;max-width:220px;padding:0 4px;border-radius:5px;font:10.5px/14px system-ui,sans-serif;color:#111;background:white;border:1.5px solid ${tint};box-shadow:0 2px 6px rgb(0 0 0/.15);white-space:pre-wrap;overflow-wrap:anywhere;display:none"></span>`;
    const [label, bubble] = el.querySelectorAll("span") as NodeListOf<HTMLElement>;
    label.textContent = said.name;
    bubble.innerHTML = `<svg class="icon" width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="${tint}" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round" style="display:inline-block;vertical-align:-1px;margin-right:3px"></svg><span class="words"></span>`;
    layer.append(el);
    const now = performance.now();
    return { el, bubble, said, x: said.x, y: said.y, last: now, marks: [], moved: now, motion: "" };
  };
  // Ours, rendered as the others see it, where the pointer is — at once, not
  // eased: it is the pointer. The system's arrow is hidden while it shows.
  const own = options.own ? draw(mine) : null;
  const hide = document.createElement("style");
  hide.textContent = "html.sluurp-own-cursor, html.sluurp-own-cursor * { cursor: none !important }";
  const place = (e: PointerEvent) => {
    if (!own || e.pointerType === "touch") return;
    if (!within(e.clientX, e.clientY)) return away();
    own.el.style.transform = `translate3d(${e.clientX}px,${e.clientY}px,0)`;
    own.el.style.display = "block";
    showing.add(id + topic + (options.channel ?? ""));
    document.documentElement.classList.add("sluurp-own-cursor");
    if (shadow && !hideInside.isConnected) shadow.append(hideInside);
  };
  const away = () => {
    if (!own) return;
    own.el.style.display = "none";
    hideInside.remove();
    // Another page's cursors (another island's) may be the ones showing: theirs is left alone.
    showing.delete(id + topic + (options.channel ?? ""));
    if (!showing.size) document.documentElement.classList.remove("sluurp-own-cursor");
  };
  // Shared by every copy of this module on the page: two apps' islands each bring their own.
  const showing: Set<string> = ((globalThis as { __sluurpOwnCursors?: Set<string> }).__sluurpOwnCursors ??= new Set());
  // Over an isolated island, the page's rule does not reach inside its shadow root: one there too.
  const root = over.getRootNode();
  const shadow = over.shadowRoot ?? (root instanceof ShadowRoot ? root : null);
  const hideInside = document.createElement("style");
  hideInside.textContent = "* { cursor: none !important }";
  if (own) {
    own.el.style.display = "none";
    own.el.style.willChange = "transform";
    // Fixed to the window, as the pointer is: a scroll does not carry it off.
    own.el.style.position = "fixed";
    document.head.append(hide);
    addEventListener("pointermove", place, { passive: true });
    document.documentElement.addEventListener("pointerleave", away);
  }

  const forget = (key: string) => {
    const c = seen.get(key);
    c?.el.remove();
    c?.marks.forEach((m) => m.remove());
    seen.delete(key);
    if (c?.said.state !== undefined) told();
  };
  /** The others' shared state, told to the app. */
  // Somebody came or went: everybody says they are still here, and whoever
  // does not, soon, is gone (a dropped connection, a tab closed unheard).
  socket.on("presence", (message: { topic?: string }) => {
    if (message.topic !== topic) return;
    if (options.state) mine.state = options.state();
    socket.emit(topic, "cursor", mine);
    const asked = performance.now();
    setTimeout(() => {
      for (const [key, c] of seen) if (c.last < asked) forget(key);
    }, 3_000);
  });
  const told = () =>
    options.onState?.([...seen.values()].filter((c) => c.said.state !== undefined).map((c) => ({ id: c.said.id, name: c.said.name, color: c.said.color, state: c.said.state })));
  socket.on("emit", (message: { topic?: string; event?: string; data?: Said }) => {
    const said = message.data;
    if (message.topic !== topic || message.event !== "cursor" || !said || said.id === id || said.ch !== options.channel) return;
    if (said.gone) return forget(said.id);
    const c = seen.get(said.id) ?? draw(said);
    const stateChanged = JSON.stringify(c.said.state) !== JSON.stringify(said.state) || !seen.has(said.id);
    c.said = said;
    c.last = performance.now();
    // Moved, or chose, or typed: what keeps a pointer shown. Only said
    // again, as a still page does now and then, it goes on fading.
    const motion = JSON.stringify([said.x, said.y, said.at, said.sel, said.typing, said.out]);
    if (motion !== c.motion) {
      c.motion = motion;
      c.moved = c.last;
    }
    seen.set(said.id, c);
    if (stateChanged && said.state !== undefined) told();
  });

  /** Boxes over what a person points at, selects and types in, in their colour. */
  const paint = (c: Seen) => {
    const tint = tintOf(c.said);
    const boxes: { r: DOMRect; kind: "sel" | "field" }[] = [];
    const add = (span: Span | null | undefined, kind: "sel") => {
      const range = span ? rangeOf(over, span) : null;
      for (const r of range ? [...range.getClientRects()] : []) if (r.width && r.height) boxes.push({ r, kind });
    };
    add(c.said.sel, "sel");
    const field = c.said.typing ? nodeAt(over, c.said.typing.p) : null;
    if (field instanceof Element) boxes.push({ r: field.getBoundingClientRect(), kind: "field" });
    while (c.marks.length < boxes.length) {
      const m = document.createElement("div");
      m.style.cssText = "position:absolute;left:0;top:0;pointer-events:none";
      layer.prepend(m);
      c.marks.push(m);
    }
    c.marks.forEach((m, i) => {
      const box = boxes[i];
      if (!box) {
        m.style.display = "none";
        return;
      }
      const { r, kind } = box;
      const pad = kind === "field" ? 3 : 0;
      m.style.display = "block";
      m.style.transform = `translate3d(${r.left + scrollX - pad}px,${r.top + scrollY - pad}px,0)`;
      m.style.width = `${r.width + pad * 2}px`;
      m.style.height = `${r.height + pad * 2}px`;
      m.style.background = kind === "sel" ? `${tint}40` : "transparent";
      m.style.outline = kind === "field" ? `2px solid ${tint}` : "0";
      m.style.borderRadius = kind === "field" ? "8px" : "3px";
    });
    // What they are typing, or else what they have selected, beside their
    // cursor, after an icon saying which.
    const typing = c.said.typing?.text;
    const shown = typing ?? c.said.quote ?? "";
    c.bubble.style.display = shown ? "block" : "none";
    if (!shown) return;
    const kind = typing ? "typing" : "selected";
    const icon = c.bubble.querySelector(".icon") as SVGElement;
    if (icon.dataset.kind !== kind) {
      icon.dataset.kind = kind;
      icon.innerHTML = kind === "typing" ? ICON_TYPING : ICON_SELECTED;
    }
    const words = c.bubble.querySelector(".words") as HTMLElement;
    if (words.textContent !== shown) words.textContent = shown;
  };

  let frame = 0;
  const tick = (now: number) => {
    // Typing, in a field still focused and still on the page: a field taken
    // away while focused (a cell saved) is left without saying so.
    if (mine.typing) {
      const field = document.activeElement;
      if (!(field instanceof HTMLInputElement || field instanceof HTMLTextAreaElement) || !field.isConnected || !over.contains(field)) mine.typing = null;
    }
    if (options.state) mine.state = options.state();
    const text = JSON.stringify(mine);
    // When it changed; and now and then while it does not, when there is
    // state to keep, so the others do not take a still page for a gone one.
    if (text !== sent || (options.state && now - sentAt > 10_000)) {
      sent = text;
      sentAt = now;
      socket.emit(topic, "cursor", mine);
    }
    const r = over.getBoundingClientRect();
    for (const [key, c] of seen) {
      // Quiet for a long while: they left without saying.
      if (now - c.last > 30_000) {
        forget(key);
        continue;
      }
      // Where they point, on this page: on the element they are over, found
      // here; else where it would be relative to `over`.
      const target = c.said.at ? nodeAt(over, c.said.at.p) : null;
      let tx: number;
      let ty: number;
      if (options.space) {
        const at = options.space.to(c.said.x, c.said.y);
        tx = at.x + scrollX;
        ty = at.y + scrollY;
      } else if (target instanceof Element && c.said.at) {
        const b = target.getBoundingClientRect();
        tx = b.left + scrollX + c.said.at.fx * b.width;
        ty = b.top + scrollY + c.said.at.fy * b.height;
      } else {
        tx = r.left + scrollX + c.said.x * r.width;
        ty = r.top + scrollY + c.said.y;
      }
      if (!c.placed) {
        c.x = tx;
        c.y = ty;
        c.placed = true;
      }
      c.x += (tx - c.x) * 0.45;
      c.y += (ty - c.y) * 0.45;
      c.el.style.transform = `translate3d(${c.x}px,${c.y}px,0)`;
      // Still for a while: fading, steadily, until gone — and gone from the
      // page, with what they had chosen — until they move again. Somebody
      // who has walked away is not a pointer left on everybody's screen.
      const shown = c.said.out ? 0 : fading(now - c.moved);
      c.el.style.opacity = String(shown);
      c.el.style.display = shown ? "" : "none";
      for (const m of c.marks) m.style.opacity = String(shown);
      paint(c);
    }
    frame = requestAnimationFrame(tick);
  };
  frame = requestAnimationFrame(tick);

  return () => {
    cancelAnimationFrame(frame);
    leave();
    removeEventListener("pointermove", move);
    removeEventListener("scroll", scrolled, { capture: true });
    document.removeEventListener("selectionchange", selection);
    over.removeEventListener("input", typed);
    over.removeEventListener("select", selection);
    over.removeEventListener("keyup", selection);
    over.removeEventListener("pointerup", selection);
    over.removeEventListener("focusout", blurred);
    removeEventListener("pagehide", leave);
    socket.close();
    layer.remove();
    hide.remove();
    away();
    removeEventListener("pointermove", place);
    document.documentElement.removeEventListener("pointerleave", away);
  };
}
