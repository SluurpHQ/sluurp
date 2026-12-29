/**
 * What a person does with the Playground's frames, for an agent: zoom the canvas, point at things, press,
 * type, drag, scroll, look at an element closely, and take a picture of a frame. Each acts on the frame as a
 * person's hand would (pointer events, then mouse events, then the click), on the page the story renders.
 */
type Frame = { id: number | null; iframe: HTMLIFrameElement; doc: Document; win: Window & typeof globalThis };

/** Where the frames are: the Playground's by default; Hawkeye gives its own while it is open. */
let source: (() => { id: number | null; iframe: HTMLIFrameElement }[]) | null = null;
export const useFrames = (fn: typeof source) => { source = fn; };
/** The frames: the screen's own when it gave them, else the Playground's (Multi's by their id, else the single preview). */
export const framesNow = (): Frame[] => {
  if (source) return source().flatMap(({ id, iframe }) => {
    const doc = iframe.contentDocument, win = iframe.contentWindow as (Window & typeof globalThis) | null;
    return doc && win ? [{ id, iframe, doc, win }] : [];
  });
  const multi = [...document.querySelectorAll<HTMLIFrameElement>("[data-frame] iframe")];
  const all = multi.length ? multi : [...document.querySelectorAll<HTMLIFrameElement>("iframe")].filter((f) => f.srcdoc.includes('id="root"'));
  return all.flatMap((iframe) => {
    const doc = iframe.contentDocument, win = iframe.contentWindow as (Window & typeof globalThis) | null;
    if (!doc || !win) return [];
    const id = Number((iframe.closest("[data-frame]") as HTMLElement | null)?.dataset.frame);
    return [{ id: Number.isFinite(id) ? id : null, iframe, doc, win }];
  });
};
const frameOf = (id?: number | string) => {
  // The admin's own page: its screens are worked as a frame's.
  if (id === "admin") return { id: null, iframe: null as unknown as HTMLIFrameElement, doc: document, win: window as Window & typeof globalThis };
  const all = framesNow();
  const f = id === undefined || id === null ? all[0] : all.find((x) => x.id === id);
  if (!f) throw new Error(all.length ? `no frame ${id}; there are ${all.map((x) => x.id).join(", ")}` : "no frame is showing: open a component in the Playground");
  return f;
};

type Target = { frame?: number | string; selector?: string; text?: string; x?: number; y?: number; nth?: number };
/** The element meant: by a CSS selector, by the words it shows (the smallest element with them), or at a point. */
const find = (f: Frame, t: Target): Element => {
  if (t.selector) {
    const all = [...f.doc.querySelectorAll(t.selector)];
    const el = all[t.nth ?? 0];
    if (!el) throw new Error(`nothing matches ${t.selector}${all.length ? ` (only ${all.length})` : ""}`);
    return el;
  }
  if (t.text) {
    const want = t.text.trim().toLowerCase();
    const hits = [...f.doc.body.querySelectorAll("*")].filter((el) => {
      const said = ((el as HTMLElement).innerText ?? el.textContent ?? "").trim().toLowerCase() || (el.getAttribute("aria-label") ?? "").toLowerCase();
      return said.includes(want) && el.getBoundingClientRect().width > 0;
    });
    // The innermost: a button, not the page around it.
    const inner = hits.filter((el) => !hits.some((o) => o !== el && el.contains(o)));
    const el = inner[t.nth ?? 0];
    if (!el) throw new Error(`no element shows "${t.text}"`);
    return el;
  }
  if (t.x !== undefined && t.y !== undefined) {
    const el = f.doc.elementFromPoint(t.x, t.y);
    if (!el) throw new Error(`nothing at ${t.x}, ${t.y}`);
    return el;
  }
  throw new Error("say which element: selector, text, or x and y");
};
/** As a person waits for a page to render: looked for again for up to 4 s before it is said not to be there. */
const findSoon = async (f: Frame, t: Target): Promise<Element> => {
  const until = Date.now() + 4000;
  for (;;) {
    try { return find(f, t); } catch (e) {
      if (Date.now() > until) throw e;
      await new Promise((r) => setTimeout(r, 150));
    }
  }
};
/** What the agent acts on, shown: an amber outline over it for a moment, so a person watching sees it. */
const flash = (f: Frame, el: Element) => {
  const b = el.getBoundingClientRect(), box = f.doc.createElement("div");
  box.setAttribute("data-agent-flash", "");
  box.style.cssText = `position:fixed;left:${b.left - 3}px;top:${b.top - 3}px;width:${b.width + 6}px;height:${b.height + 6}px;border:2px solid #f59e0b;border-radius:6px;pointer-events:none;z-index:2147483647;transition:opacity .4s`;
  f.doc.body.append(box);
  setTimeout(() => { box.style.opacity = "0"; setTimeout(() => box.remove(), 400); }, 700);
};
const centre = (el: Element) => { const b = el.getBoundingClientRect(); return { x: b.left + b.width / 2, y: b.top + b.height / 2 }; };
const named = (el: Element) => {
  const h = el as HTMLElement;
  const words = (h.innerText ?? "").trim().replace(/\s+/g, " ").slice(0, 60);
  return `${el.tagName.toLowerCase()}${h.id ? `#${h.id}` : ""}${words ? ` "${words}"` : ""}`;
};
const at = (f: Frame, x: number, y: number, extra: Record<string, unknown> = {}) => ({ bubbles: true, cancelable: true, composed: true, view: f.win, clientX: x, clientY: y, screenX: x, screenY: y, button: 0, pointerId: 1, pointerType: "mouse", isPrimary: true, ...extra });
const fire = (f: Frame, el: Element, type: string, x: number, y: number, extra: Record<string, unknown> = {}) => {
  const init = at(f, x, y, extra);
  const E = type.startsWith("pointer") ? f.win.PointerEvent : type.startsWith("mouse") || type === "click" || type === "dblclick" || type === "contextmenu" ? f.win.MouseEvent : f.win.Event;
  return el.dispatchEvent(new E(type, init));
};
const settle = () => new Promise((r) => setTimeout(r, 120));

export const press = async (t: Target & { double?: boolean; right?: boolean }) => {
  const f = frameOf(t.frame), el = await findSoon(f, t), { x, y } = centre(el);
  flash(f, el);
  for (const type of ["pointerover", "pointerenter", "mouseover", "pointermove", "mousemove"]) fire(f, el, type, x, y);
  if (t.right) {
    fire(f, el, "contextmenu", x, y, { button: 2 });
  } else {
    fire(f, el, "pointerdown", x, y, { buttons: 1 });
    fire(f, el, "mousedown", x, y, { buttons: 1 });
    (el as HTMLElement).focus?.({ preventScroll: true });
    fire(f, el, "pointerup", x, y);
    fire(f, el, "mouseup", x, y);
    fire(f, el, "click", x, y);
    if (t.double) { fire(f, el, "click", x, y, { detail: 2 }); fire(f, el, "dblclick", x, y, { detail: 2 }); }
  }
  await settle();
  return `pressed ${named(el)}`;
};

export const hover = async (t: Target) => {
  const f = frameOf(t.frame), el = await findSoon(f, t), { x, y } = centre(el);
  flash(f, el);
  for (const type of ["pointerover", "pointerenter", "mouseover", "mouseenter", "pointermove", "mousemove"]) fire(f, el, type, x, y);
  await settle();
  return `pointing at ${named(el)}`;
};

export const type = async (t: Target & { text_to_type: string; clear?: boolean }) => {
  const f = frameOf(t.frame), el = (await findSoon(f, t)) as HTMLInputElement;
  flash(f, el);
  el.focus?.({ preventScroll: true });
  const proto = el instanceof f.win.HTMLTextAreaElement ? f.win.HTMLTextAreaElement.prototype : f.win.HTMLInputElement.prototype;
  const set = Object.getOwnPropertyDescriptor(proto, "value")?.set;
  if (el.isContentEditable) {
    if (t.clear) el.textContent = "";
    el.textContent += t.text_to_type;
    el.dispatchEvent(new f.win.InputEvent("input", { bubbles: true, data: t.text_to_type }));
  } else {
    let value = t.clear ? "" : el.value ?? "";
    for (const ch of t.text_to_type) {
      el.dispatchEvent(new f.win.KeyboardEvent("keydown", { key: ch, bubbles: true }));
      value += ch;
      set?.call(el, value);
      el.dispatchEvent(new f.win.InputEvent("input", { bubbles: true, data: ch, inputType: "insertText" }));
      el.dispatchEvent(new f.win.KeyboardEvent("keyup", { key: ch, bubbles: true }));
    }
    el.dispatchEvent(new f.win.Event("change", { bubbles: true }));
  }
  await settle();
  return `typed into ${named(el)}`;
};

export const key = async (t: { frame?: number | string; key: string; shift?: boolean; ctrl?: boolean; alt?: boolean; meta?: boolean }) => {
  const f = frameOf(t.frame), el = (f.doc.activeElement as Element) ?? f.doc.body;
  const init = { key: t.key, bubbles: true, cancelable: true, shiftKey: !!t.shift, ctrlKey: !!t.ctrl, altKey: !!t.alt, metaKey: !!t.meta };
  el.dispatchEvent(new f.win.KeyboardEvent("keydown", init));
  el.dispatchEvent(new f.win.KeyboardEvent("keyup", init));
  await settle();
  return `pressed ${t.key} on ${named(el)}`;
};

export const drag = async (t: { frame?: number | string; from: Target; to?: Target; dx?: number; dy?: number; steps?: number }) => {
  const f = frameOf(t.frame), el = await findSoon(f, t.from), a = centre(el);
  flash(f, el);
  const b = t.to ? centre(find(f, t.to)) : { x: a.x + (t.dx ?? 0), y: a.y + (t.dy ?? 0) };
  fire(f, el, "pointerdown", a.x, a.y, { buttons: 1 });
  fire(f, el, "mousedown", a.x, a.y, { buttons: 1 });
  const n = Math.max(2, t.steps ?? 12);
  for (let i = 1; i <= n; i++) {
    const x = a.x + ((b.x - a.x) * i) / n, y = a.y + ((b.y - a.y) * i) / n;
    const over = f.doc.elementFromPoint(x, y) ?? el;
    for (const type of ["pointermove", "mousemove"]) { fire(f, over, type, x, y, { buttons: 1 }); f.doc.dispatchEvent(new (type.startsWith("pointer") ? f.win.PointerEvent : f.win.MouseEvent)(type, at(f, x, y, { buttons: 1 }))); }
    await new Promise((r) => setTimeout(r, 16));
  }
  const end = f.doc.elementFromPoint(b.x, b.y) ?? el;
  fire(f, end, "pointerup", b.x, b.y);
  fire(f, end, "mouseup", b.x, b.y);
  await settle();
  return `dragged ${named(el)} from ${Math.round(a.x)},${Math.round(a.y)} to ${Math.round(b.x)},${Math.round(b.y)}`;
};

export const scroll = async (t: Target & { dx?: number; dy?: number }) => {
  const f = frameOf(t.frame);
  const el = t.selector || t.text ? find(f, t) : f.doc.scrollingElement ?? f.doc.documentElement;
  el.scrollBy({ left: t.dx ?? 0, top: t.dy ?? 0 });
  await settle();
  return `scrolled ${named(el)} to ${Math.round(el.scrollLeft)},${Math.round(el.scrollTop)}`;
};

/** An element looked at closely, as a person in the browser's inspector does. */
export const inspect = async (t: Target) => {
  const f = frameOf(t.frame), el = await findSoon(f, t), st = f.win.getComputedStyle(el), b = el.getBoundingClientRect();
  flash(f, el);
  const pick = ["display", "position", "color", "background-color", "font-family", "font-size", "font-weight", "line-height", "padding", "margin", "border", "border-radius", "gap", "opacity", "overflow", "cursor", "z-index"];
  const mark = el.closest("[data-src]")?.getAttribute("data-src") ?? "";
  return JSON.stringify({
    element: named(el),
    component: mark,
    classes: (el.getAttribute("class") ?? "").split(/\s+/).filter(Boolean),
    attributes: Object.fromEntries([...el.attributes].filter((a) => a.name !== "class" && a.name !== "style").map((a) => [a.name, a.value])),
    box: { x: Math.round(b.x), y: Math.round(b.y), w: Math.round(b.width), h: Math.round(b.height) },
    style: Object.fromEntries(pick.map((p) => [p, st.getPropertyValue(p)])),
    children: el.children.length,
    text: ((el as HTMLElement).innerText ?? "").trim().slice(0, 300),
  }, null, 1);
};

/**
 * A frame as it is drawn now, as a PNG: its page copied with its styles into an SVG picture and painted on a
 * canvas. What is drawn inside a canvas or comes from another site may be missing from it.
 */
export const screenshot = async (t: { frame?: number | string; scale?: number }) => {
  const f = frameOf(t.frame);
  const w = f.win.innerWidth, h = f.win.innerHeight, k = Math.max(0.25, Math.min(2, t.scale ?? 1));
  const css = [...f.doc.styleSheets].map((s) => { try { return [...s.cssRules].map((r) => r.cssText).join("\n"); } catch { return ""; } }).join("\n");
  const copy = f.doc.documentElement.cloneNode(true) as HTMLElement;
  copy.querySelectorAll("script, link[rel=stylesheet], [data-agent-flash]").forEach((n) => n.remove());
  // What fields hold now, not what they were written with.
  const live = [...f.doc.querySelectorAll("input, textarea, select")], copies = [...copy.querySelectorAll("input, textarea, select")];
  live.forEach((el, i) => { const c = copies[i] as HTMLInputElement | undefined; if (c) { c.setAttribute("value", (el as HTMLInputElement).value); if ((el as HTMLInputElement).checked) c.setAttribute("checked", ""); } });
  const style = f.doc.createElement("style");
  style.textContent = css;
  copy.querySelector("head")?.append(style);
  copy.setAttribute("xmlns", "http://www.w3.org/1999/xhtml");
  const page = new XMLSerializer().serializeToString(copy);
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}"><foreignObject width="100%" height="100%">${page}</foreignObject></svg>`;
  const img = new Image();
  img.src = `data:image/svg+xml;charset=utf-8,${encodeURIComponent(svg)}`;
  await img.decode();
  const canvas = document.createElement("canvas");
  canvas.width = Math.round(w * k);
  canvas.height = Math.round(h * k);
  const g = canvas.getContext("2d")!;
  g.fillStyle = f.win.getComputedStyle(f.doc.body).backgroundColor || "#fff";
  g.fillRect(0, 0, canvas.width, canvas.height);
  g.scale(k, k);
  g.drawImage(img, 0, 0);
  return { image: canvas.toDataURL("image/png"), note: `frame ${f.id ?? "preview"}, ${w}×${h}` };
};
