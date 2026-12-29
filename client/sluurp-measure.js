// expert.js
var r1 = (v) => Math.round(v * 10) / 10;
var shownEl = (el) => {
  const s = getComputedStyle(el);
  if (s.display === "none" || s.visibility === "hidden" || parseFloat(s.opacity) === 0) return false;
  const b = el.getBoundingClientRect();
  if (!(b.width > 1 && b.height > 1 && b.bottom > 0 && b.top < innerHeight && b.right > 0 && b.left < innerWidth)) return false;
  if (parseFloat(s.textIndent) < -99) return false;
  for (let at = el; at && at !== document.body; at = at.parentElement) {
    const c = getComputedStyle(at);
    if (c.clip === "rect(0px, 0px, 0px, 0px)" || c.clipPath === "inset(50%)" || /^rect\(0px,? 0px/.test(c.clip)) return false;
    const r = at.getBoundingClientRect();
    if (r.width <= 1 || r.height <= 1) return false;
  }
  return true;
};
var decorative = (el) => !!el.closest('[aria-hidden="true"], [inert], [role=presentation], [role=none]');
var ownText = (el) => [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim());
var label = (el) => {
  const t = (el.getAttribute("aria-label") || el.textContent || "").trim().replace(/\s+/g, " ").slice(0, 32);
  return `${el.tagName.toLowerCase()}${t ? ` \u201C${t}\u201D` : ""}`;
};
function rgba(css) {
  const m = css.match(/rgba?\(([^)]+)\)/);
  if (m) {
    const p = m[1].split(/[\s,/]+/).filter(Boolean).map(parseFloat);
    return [p[0], p[1], p[2], p.length > 3 ? p[3] : 1];
  }
  const c = rgba.ctx ??= (() => {
    const cv = document.createElement("canvas");
    cv.width = cv.height = 1;
    return cv.getContext("2d", { willReadFrequently: true });
  })();
  c.clearRect(0, 0, 1, 1);
  c.fillStyle = "#000";
  c.fillStyle = css;
  c.fillRect(0, 0, 1, 1);
  const d = c.getImageData(0, 0, 1, 1).data;
  return [d[0], d[1], d[2], d[3] / 255];
}
var over = (top, under) => {
  const a = top[3];
  return [top[0] * a + under[0] * (1 - a), top[1] * a + under[1] * (1 - a), top[2] * a + under[2] * (1 - a), 1];
};
var lum = ([r, g, b]) => {
  const f = (v) => {
    v /= 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
};
var contrast = (a, b) => {
  const [x, y] = [lum(a), lum(b)].sort((p, q) => q - p);
  return (x + 0.05) / (y + 0.05);
};
function backdrop(el) {
  const b = el.getBoundingClientRect();
  const x = Math.min(innerWidth - 1, Math.max(0, b.left + Math.min(b.width / 2, 12)));
  const y = Math.min(innerHeight - 1, Math.max(0, b.top + b.height / 2));
  for (const m of document.querySelectorAll("img, video, canvas, picture, svg")) {
    if (m.contains(el) || el.contains(m)) continue;
    const r = m.getBoundingClientRect();
    if (r.width > 40 && r.height > 20 && x >= r.left && x <= r.right && y >= r.top && y <= r.bottom && getComputedStyle(m).visibility !== "hidden") return null;
  }
  const stack = [el, ...document.elementsFromPoint(x, y).filter((e) => e !== el && !el.contains(e))];
  const layers = [];
  for (const at of stack) {
    const s = getComputedStyle(at);
    if (s.backgroundImage !== "none" || /^(IMG|VIDEO|CANVAS|PICTURE|svg)$/i.test(at.tagName)) return null;
    const c = rgba(s.backgroundColor);
    if (c[3] > 0) {
      layers.push(c);
      if (c[3] >= 1) break;
    }
  }
  if (!layers.length || layers[layers.length - 1][3] < 1) {
    const root = rgba(getComputedStyle(document.documentElement).backgroundColor);
    const body = rgba(getComputedStyle(document.body).backgroundColor);
    layers.push(body[3] > 0 ? over(body, root[3] > 0 ? root : [255, 255, 255, 1]) : root[3] > 0 ? root : [255, 255, 255, 1]);
  }
  let out = [255, 255, 255, 1];
  for (const c of layers.reverse()) out = over(c, out);
  return out;
}
var toHex = (c) => `#${c.slice(0, 3).map((v) => Math.round(v).toString(16).padStart(2, "0")).join("")}`;
function readable(fg, bg, need) {
  const to = lum(bg) > 0.18 ? [0, 0, 0] : [255, 255, 255];
  for (let t = 0; t <= 1.0001; t += 0.02) {
    const c = [0, 1, 2].map((i) => fg[i] + (to[i] - fg[i]) * t);
    if (contrast(c, bg) >= need + 0.05) return c;
  }
  return to;
}
var hueChroma = ([r, g, b]) => {
  const [R, G, B] = [r / 255, g / 255, b / 255];
  const max = Math.max(R, G, B), min = Math.min(R, G, B), c = max - min;
  if (!c) return [0, 0];
  const h = max === R ? (G - B) / c % 6 : max === G ? (B - R) / c + 2 : (R - G) / c + 4;
  return [(h * 60 + 360) % 360, c];
};
function contrastCheck(root = document.body) {
  const out = [];
  for (const el of root.querySelectorAll("*")) {
    if (!ownText(el) || !shownEl(el) || decorative(el)) continue;
    const s = getComputedStyle(el);
    const bg = backdrop(el);
    if (!bg) continue;
    const fg = over(rgba(s.color), bg);
    const ratio = contrast(fg, bg);
    const size = parseFloat(s.fontSize);
    const large = size >= 24 || size >= 18.66 && parseInt(s.fontWeight) >= 700;
    const need = large ? 3 : 4.5;
    if (el.closest("[disabled], [aria-disabled=true]")) continue;
    if (ratio < need) {
      const fix = toHex(readable(fg, bg, need));
      out.push({
        check: "contrast",
        severity: ratio < need - 1.5 ? 3 : 2,
        el,
        text: `${label(el)} is ${r1(ratio)}:1 against its background \u2014 ${need}:1 is the least to read ${large ? "large " : ""}text; ${fix} is the nearest colour that reads`,
        fix: { el, prop: "color", value: fix }
      });
    }
  }
  return out;
}
var isMono = (s) => /mono|courier|consolas|menlo|monaco|ui-monospace|code/i.test(s.fontFamily);
function typeCheck(root = document.body) {
  const out = [];
  const sizes = /* @__PURE__ */ new Map();
  const bySize = /* @__PURE__ */ new Map();
  for (const el of root.querySelectorAll("*")) {
    if (!ownText(el) || !shownEl(el) || decorative(el)) continue;
    const s = getComputedStyle(el);
    const size = Math.round(parseFloat(s.fontSize) * 2) / 2;
    const mono = isMono(s);
    if (!mono) {
      sizes.set(size, (sizes.get(size) || 0) + 1);
      bySize.set(size, [...bySize.get(size) || [], el]);
    }
    if (/^(P|LI|DD|BLOCKQUOTE)$/.test(el.tagName) && size <= 20) {
      const lh = parseFloat(s.lineHeight) || size * 1.2;
      const lines = Math.round(el.getBoundingClientRect().height / lh);
      if (lines >= 3) {
        const chars = el.textContent.trim().length;
        const perLine = chars / lines;
        if (perLine > 90) out.push({ check: "type", severity: 2, el, text: `${label(el)} runs ${Math.round(perLine)} characters a line \u2014 45 to 75 read best; narrow its column` });
        if (perLine < 25 && innerWidth > 600) out.push({ check: "type", severity: 1, el, text: `${label(el)} breaks every ${Math.round(perLine)} characters \u2014 the eye jumps too often; widen it` });
        const ratio = lh / size;
        if (ratio < 1.3) out.push({ check: "type", severity: 2, el, text: `${label(el)} has leading ${r1(ratio)}\xD7 its size \u2014 body text wants 1.4\u20131.7` });
      }
    }
    if (size < (mono ? 11 : 12) && ownText(el) && el.textContent.trim().length > 12) out.push({ check: "type", severity: innerWidth < 600 ? 2 : 1, el, text: `${label(el)} is ${size}px \u2014 under 12 is hard to read${innerWidth < 600 ? " on a phone" : ""}; 12px`, fix: { el, prop: "font-size", value: "12px" } });
  }
  const list = [...sizes.keys()].sort((a, b) => a - b);
  if (list.length > 7) out.push({ check: "type", severity: 2, text: `${list.length} font sizes on one screen (${list.join(", ")}) \u2014 a type scale has five or six; merge the near ones` });
  const close = list.filter((v, i) => i && v / list[i - 1] < 1.08 && v - list[i - 1] >= 0.5);
  const runs = [];
  for (const v of list) {
    const last = runs[runs.length - 1];
    if (last && v / last[last.length - 1] < 1.08 && v / last[0] < 1.12 && v - last[last.length - 1] >= 0.5) last.push(v);
    else runs.push([v]);
  }
  for (const run of runs.filter((r) => r.length > 1)) {
    const readable2 = run.filter((v) => v >= 12);
    const pool = readable2.length ? readable2 : run;
    const to = pool.reduce((a, b) => (sizes.get(b) || 0) > (sizes.get(a) || 0) ? b : a);
    for (const from of run) {
      if (from === to) continue;
      for (const el of bySize.get(from) || []) out.push({ check: "type", severity: 1, el, text: `font sizes too close to tell apart: ${run.join("/")} \u2014 ${from}px becomes ${to}px, the one used most`, fix: { el, prop: "font-size", value: `${to}px` } });
    }
  }
  return out;
}
function hierarchyCheck(root = document.body) {
  const out = [];
  const primary = [...root.querySelectorAll("button, a, [role=button], input[type=submit]")].filter((el) => {
    if (!shownEl(el) || decorative(el)) return false;
    const c = rgba(getComputedStyle(el).backgroundColor);
    return c[3] > 0.8 && hueChroma(c)[1] > 0.35;
  });
  const bySection = /* @__PURE__ */ new Map();
  for (const el of primary) {
    const sec = el.closest("section, form, [role=dialog], main, header, footer, article") || document.body;
    bySection.set(sec, [...bySection.get(sec) || [], el]);
  }
  for (const [sec, list] of bySection) {
    if (list.length > 2) out.push({ check: "hierarchy", severity: 2, el: list[0], text: `${list.length} buttons shout at once in ${label(sec).split(" ")[0]} (${list.slice(0, 3).map(label).join(", ")}) \u2014 one primary action; make the rest secondary` });
  }
  const headings = [...root.querySelectorAll("h1, h2, h3, h4, h5, h6")].filter((h) => shownEl(h) && !decorative(h));
  const h1 = headings.filter((h) => h.tagName === "H1");
  if (h1.length > 1) out.push({ check: "hierarchy", severity: 1, el: h1[1], text: `${h1.length} h1s on screen \u2014 one says what the page is` });
  for (let i = 1; i < headings.length; i++) {
    const [a, b] = [+headings[i - 1].tagName[1], +headings[i].tagName[1]];
    if (b > a + 1) out.push({ check: "hierarchy", severity: 1, el: headings[i], text: `${label(headings[i])} jumps from h${a} to h${b} \u2014 a level skipped` });
    const [sa, sb] = [parseFloat(getComputedStyle(headings[i - 1]).fontSize), parseFloat(getComputedStyle(headings[i]).fontSize)];
    if (b > a && sb > sa + 1) out.push({ check: "hierarchy", severity: 2, el: headings[i], text: `${label(headings[i])} (h${b}, ${sb}px) is bigger than the h${a} above it (${sa}px) \u2014 the order reads upside down` });
  }
  return out;
}
function colourCheck(root = document.body) {
  const out = [];
  const hues = [];
  for (const el of root.querySelectorAll("*")) {
    if (!shownEl(el) || decorative(el) || el.closest("svg, img, video, canvas, picture")) continue;
    const s = getComputedStyle(el);
    for (const css of [s.backgroundColor, ownText(el) ? s.color : "transparent", parseFloat(s.borderTopWidth) ? s.borderTopColor : "transparent"]) {
      const c = rgba(css);
      if (c[3] < 0.5) continue;
      const [h, chroma] = hueChroma(c);
      if (chroma > 0.25) hues.push(h);
    }
  }
  const families = [];
  for (const h of hues.sort((a, b) => a - b)) {
    const f = families.find((x) => Math.min(Math.abs(x.h - h), 360 - Math.abs(x.h - h)) < 25);
    if (f) f.n++;
    else families.push({ h, n: 1 });
  }
  const used = families.filter((f) => f.n >= 2);
  if (used.length > 4) out.push({ check: "colour", severity: 2, text: `${used.length} different hues carry meaning here (${used.map((f) => `${Math.round(f.h)}\xB0`).join(", ")}) \u2014 one accent, and status colours for status; the rest neutral` });
  return out;
}
function critique(root = document.querySelector("#page, main, [role=main]") || document.body, { json = false, measured = [], keepElements = false } = {}) {
  const found = [
    ...contrastCheck(root),
    ...typeCheck(root),
    ...hierarchyCheck(root),
    ...colourCheck(root),
    ...measured
  ];
  const groups = /* @__PURE__ */ new Map();
  for (const f of found) {
    const k = `${f.check}|${f.severity}|${f.text.replace(/^\S+ “[^”]*” |^\S+ /, "")}`;
    groups.set(k, [...groups.get(k) || [], f]);
  }
  const ranked = [...groups.values()].map((list) => list.length < 3 ? list : [{
    ...list[0],
    text: `${list.length} of these ${list[0].text.replace(/^\S+ “[^”]*” |^\S+ /, "").replace(/^is /, "are ").replace("its background", "their background")} \u2014 ${list.slice(0, 3).map((f) => f.el ? label(f.el) : "").filter(Boolean).join(", ")}\u2026`
  }]).flat().sort((a, b) => b.severity - a.severity);
  if (json) return keepElements ? ranked : ranked.map(({ el, ...rest }) => rest);
  if (!ranked.length) return "Nothing a designer would change.";
  const mark = { 3: "must", 2: "should", 1: "could" };
  return ranked.map((f) => `${mark[f.severity]} \xB7 ${f.check}: ${f.text}`).join("\n");
}

// look.js
var INK = 30;
var RHYTHM = 64;
var right = (r) => r.x + r.w;
var bottom = (r) => r.y + r.h;
var dist = (a, b) => Math.abs(a[0] - b[0]) + Math.abs(a[1] - b[1]) + Math.abs(a[2] - b[2]);
var hex = (c) => `#${c.map((v) => v.toString(16).padStart(2, "0")).join("")}`;
var key = (c) => c[0] << 16 | c[1] << 8 | c[2];
var unkey = (k) => [k >> 16 & 255, k >> 8 & 255, k & 255];
var r12 = (v) => Math.round(v * 10) / 10;
async function pixels(source) {
  if (source?.data && source.width && source.height) return source;
  if (source instanceof Blob) source = await createImageBitmap(source);
  if (typeof source === "string") {
    const img = new Image();
    img.crossOrigin = "anonymous";
    img.src = source;
    await img.decode();
    source = img;
  }
  if (source instanceof HTMLImageElement && !source.complete) await source.decode();
  const w = source.naturalWidth || source.videoWidth || source.width;
  const h = source.naturalHeight || source.videoHeight || source.height;
  const canvas = typeof OffscreenCanvas === "function" ? new OffscreenCanvas(w, h) : Object.assign(document.createElement("canvas"), { width: w, height: h });
  const ctx = canvas.getContext("2d", { willReadFrequently: true });
  ctx.drawImage(source, 0, 0);
  return ctx.getImageData(0, 0, w, h);
}
var Look = class {
  constructor(data, scale) {
    this.d = data.data;
    this.w = data.width;
    this.h = data.height;
    this.scale = scale;
    this.holes = [];
    this.nodes = [];
    this.gaps = [];
  }
  /** A pixel's colour; transparent taken as white, as a screenshot's page would be. */
  px(x, y) {
    const i = (y * this.w + x) * 4;
    const d = this.d;
    const a = d[i + 3];
    if (a === 255) return [d[i], d[i + 1], d[i + 2]];
    const mix = (c) => Math.floor((c * a + 255 * (255 - a)) / 255);
    return [mix(d[i]), mix(d[i + 1]), mix(d[i + 2])];
  }
  css(v) {
    return Math.round(v / this.scale * 10) / 10;
  }
  /** A region's background: its commonest colour. */
  background(r) {
    const step = r.w * r.h > 2e5 ? 3 : 1;
    const counts = /* @__PURE__ */ new Map();
    for (let y = r.y; y < bottom(r); y += step) {
      for (let x = r.x; x < right(r); x += step) {
        const k = key(this.px(x, y));
        counts.set(k, (counts.get(k) || 0) + 1);
      }
    }
    let best = -1, n = -1;
    for (const [k, c] of counts) if (c > n) [best, n] = [k, c];
    return best < 0 ? [255, 255, 255] : unkey(best);
  }
  ink(x, y, bg) {
    if (dist(this.px(x, y), bg) <= INK) return false;
    for (const h of this.holes) if (x >= h.x && x < right(h) && y >= h.y && y < bottom(h)) return false;
    return true;
  }
  /** A rounded surface's corner radius: how far along the diagonal the outside colour goes on. */
  radius(r) {
    const outside = this.px(r.x, r.y);
    let k = 0;
    while (k < Math.floor(Math.min(r.w, r.h) / 2) && dist(this.px(r.x + k, r.y + k), outside) <= INK) k++;
    return k === 0 ? 0 : Math.ceil(k / 0.29);
  }
  /** Ink per row and per column of a region. */
  profiles(r, bg) {
    const rows = new Uint32Array(r.h), cols = new Uint32Array(r.w);
    for (let y = 0; y < r.h; y++) {
      for (let x = 0; x < r.w; x++) {
        if (this.ink(r.x + x, r.y + y, bg)) {
          rows[y]++;
          cols[x]++;
        }
      }
    }
    return [rows, cols];
  }
  /** The box round a region's ink. */
  trim(r, bg) {
    const [rows, cols] = this.profiles(r, bg);
    const top = rows.findIndex((n) => n > 0);
    if (top < 0) return null;
    const bot = rows.findLastIndex((n) => n > 0);
    const left = cols.findIndex((n) => n > 0);
    const rt = cols.findLastIndex((n) => n > 0);
    return { x: r.x + left, y: r.y + top, w: rt - left + 1, h: bot - top + 1 };
  }
  /** A frame round a box: how thick, if its four edges are (nearly) all ink. */
  border(r, bg) {
    if (r.w < 12 || r.h < 12) return null;
    const fullRow = (y) => {
      const a = r.x + Math.floor(r.w / 8), b = right(r) - Math.floor(r.w / 8);
      let n = 0;
      for (let x = a; x < b; x++) if (this.ink(x, y, bg)) n++;
      return n >= (b - a) * 0.9;
    };
    const fullCol = (x) => {
      const a = r.y + Math.floor(r.h / 8), b = bottom(r) - Math.floor(r.h / 8);
      let n = 0;
      for (let y = a; y < b; y++) if (this.ink(x, y, bg)) n++;
      return n >= (b - a) * 0.9;
    };
    if (!(fullRow(r.y) && fullRow(bottom(r) - 1) && fullCol(r.x) && fullCol(right(r) - 1))) return null;
    const deepest = Math.floor(32 * this.scale);
    let t = 1;
    while (t < deepest && t * 2 < r.h && fullRow(r.y + t) && fullCol(r.x + t)) t++;
    return t * 2 >= Math.min(r.h, r.w) ? null : t;
  }
  /** Where a region breaks along empty rows (else columns): its parts, trimmed along the cut. */
  cut(r, bg) {
    const [rows, cols] = this.profiles(r, bg);
    const rowGap = Math.round(2 * this.scale);
    const colGap = Math.round(10 * this.scale);
    const runs = (profile, least) => {
      const parts = [];
      let start = -1, empty = 0;
      for (let i = 0; i < profile.length; i++) {
        if (profile[i] > 0) {
          if (start < 0) start = i;
          else if (empty >= least) {
            parts.push([start, i - empty]);
            start = i;
          }
          empty = 0;
        } else if (start >= 0) empty++;
      }
      if (start >= 0) parts.push([start, profile.length - empty]);
      return parts;
    };
    const bands2 = runs(rows, rowGap);
    if (bands2.length > 1) return ["column", bands2.map(([a, b]) => ({ x: r.x, y: r.y + a, w: r.w, h: b - a }))];
    const columns = runs(cols, colGap);
    if (columns.length > 1) return ["row", columns.map(([a, b]) => ({ x: r.x + a, y: r.y, w: b - a, h: r.h }))];
    return null;
  }
  /**
   * The interface inside a presentation — a Dribbble shot's app on its
   * backdrop, curves drawn behind it and a shadow round it. The backdrop is
   * the commonest colour round the border; the stage is the rows, then the
   * columns, where three tenths of the pixels or more are something else.
   * A thin curve never fills that much of a row; a panel does.
   */
  stage() {
    const { w, h } = this;
    if (w < 64 || h < 64) return null;
    const counts = /* @__PURE__ */ new Map();
    const count = (x, y) => {
      const k = key(this.px(x, y));
      counts.set(k, (counts.get(k) || 0) + 1);
    };
    for (let x = 0; x < w; x += 2) {
      count(x, 0);
      count(x, h - 1);
    }
    for (let y = 0; y < h; y += 2) {
      count(0, y);
      count(w - 1, y);
    }
    let bk = 0, bn = -1;
    for (const [k, n] of counts) if (n > bn) [bk, bn] = [k, n];
    const backdrop2 = unkey(bk);
    const other = (x, y) => dist(this.px(x, y), backdrop2) > INK;
    const rows = [];
    for (let y = 0; y < h; y++) {
      let n = 0;
      for (let x = 0; x < w; x += 2) if (other(x, y)) n++;
      if (n >= 0.3 * Math.floor(w / 2)) rows.push(y);
    }
    if (!rows.length) return null;
    const top = rows[0], bot = rows[rows.length - 1], tall = bot - top + 1;
    const cols = [];
    for (let x = 0; x < w; x++) {
      let n = 0;
      for (let y = top; y <= bot; y += 2) if (other(x, y)) n++;
      if (n >= 0.3 * Math.floor(tall / 2)) cols.push(x);
    }
    if (!cols.length) return null;
    const stage = { x: cols[0], y: top, w: cols[cols.length - 1] - cols[0] + 1, h: tall };
    const share = stage.w * stage.h / (w * h);
    return share > 0.2 && share < 0.92 ? stage : null;
  }
  push(kind, rect, bg, parent) {
    const id = this.nodes.length;
    this.nodes.push({ id, kind, rect, background: hex(bg), rgb: bg, padding: null, flow: null, children: [], parent, frame: 0, content: null, radius: 0, stroke: null });
    if (parent != null) this.nodes[parent].children.push(id);
    return id;
  }
  /** What a region holds: a surface, a group of parts, or one element. */
  node(r, parentBg, parent, depth) {
    if (!r.w || !r.h) return null;
    const bg = this.background(r);
    const big = r.w >= 16 * this.scale && r.h >= 16 * this.scale;
    if (parentBg && big && dist(bg, parentBg) > INK) {
      const s = this.push("surface", r, bg, parent);
      this.fill(s, r, r, bg, depth);
      return s;
    }
    const outer = this.trim(r, bg);
    if (!outer) return null;
    const t = this.border(outer, bg);
    if (t) {
      const s = this.push("surface", outer, bg, parent);
      this.nodes[s].frame = t;
      this.fill(s, outer, { x: outer.x + t, y: outer.y + t, w: outer.w - 2 * t, h: outer.h - 2 * t }, bg, depth);
      return s;
    }
    if (depth > 24) return this.push("element", outer, bg, parent);
    const parts = this.cut(outer, bg);
    if (!parts) return this.push("element", outer, bg, parent);
    const g = this.push("group", outer, bg, parent);
    this.nodes[g].flow = parts[0];
    this.parts(g, parts[0], parts[1], bg, depth);
    return g;
  }
  /** A surface's inside: its padding, and its parts. */
  fill(surface, edge, inside, bg, depth) {
    const n = this.nodes[surface];
    const rad = this.radius(edge);
    n.radius = rad * 2 < Math.min(edge.w, edge.h) ? rad : Math.floor(Math.min(edge.w, edge.h) / 2);
    if (n.frame >= 1 && n.frame <= 3) n.stroke = hex(this.px(edge.x + Math.floor(edge.w / 2), edge.y + Math.floor(n.frame / 2)));
    if (rad > 1 && rad * 2 < Math.min(edge.w, edge.h)) {
      for (const [x, y] of [[edge.x, edge.y], [right(edge) - rad, edge.y], [edge.x, bottom(edge) - rad], [right(edge) - rad, bottom(edge) - rad]]) {
        this.holes.push({ x, y, w: rad, h: rad });
      }
    }
    const content = this.trim(inside, bg);
    if (!content) return;
    n.content = content;
    n.padding = [this.css(content.y - edge.y), this.css(right(edge) - right(content)), this.css(bottom(edge) - bottom(content)), this.css(content.x - edge.x)];
    const parts = this.cut(content, bg);
    if (parts) {
      n.flow = parts[0];
      this.parts(surface, parts[0], parts[1], bg, depth);
    } else this.node(content, null, surface, depth + 1);
  }
  parts(parent, flow, parts, bg, depth) {
    let prev = null;
    for (const part of parts) {
      const id = this.node(part, bg, parent, depth + 1);
      if (id == null) continue;
      if (prev) {
        const size = flow === "column" ? Math.max(0, part.y - bottom(prev[1])) : Math.max(0, part.x - right(prev[1]));
        this.gaps.push({ parent, between: [prev[0], id], flow, size: this.css(size) });
      }
      prev = [id, part];
    }
  }
};
function clusters(values, tolerance) {
  const sorted = [...values].sort((a, b) => a[0] - b[0]);
  const out = [];
  let group2 = [];
  const close = () => group2.length && out.push([group2.reduce((s, g) => s + g[0], 0) / group2.length, group2.map((g) => g[1])]);
  for (const v of sorted) {
    if (group2.length && v[0] - group2[group2.length - 1][0] > tolerance) {
      close();
      group2 = [];
    }
    group2.push(v);
  }
  close();
  return out;
}
async function look(source, { scale = 1 } = {}) {
  const data = await pixels(source);
  const started = performance.now();
  scale = scale > 0 ? scale : 1;
  const l = new Look(data, scale);
  const whole2 = { x: 0, y: 0, w: data.width, h: data.height };
  const bg = l.background(whole2);
  const t = l.trim(whole2, bg);
  const readable2 = !t || l.border(t, bg) != null || l.cut(t, bg) != null;
  l.node(readable2 ? whole2 : l.stage() || whole2, null, null, 0);
  const { nodes, gaps } = l;
  const findings = [];
  const lines = [];
  const placed = nodes.filter((n) => n.kind !== "group" && n.parent != null);
  for (const [edge, of] of [["left", (r) => r.x], ["right", (r) => right(r)], ["centre-x", (r) => r.x + r.w / 2]]) {
    const values = placed.map((n) => [of(n.rect) / scale, n.id]);
    const strong = clusters(values, 0.6).filter((g) => g[1].length >= 3);
    for (const g of strong) lines.push({ edge, at: r12(g[0]), nodes: g[1] });
    if (edge === "centre-x") continue;
    for (const [v, id] of values) {
      if (nodes[id].kind !== "surface") continue;
      const g = strong.find((g2) => Math.abs(g2[0] - v) >= 1 && Math.abs(g2[0] - v) <= 3 && !g2[1].includes(id));
      if (g) findings.push({ kind: "near-miss", nodes: [id], message: `#${id}'s ${edge} edge is at ${r12(v)}, ${r12(Math.abs(g[0] - v))}px off the line at ${r12(g[0])} that ${g[1].length} others share`, shift: edge === "left" ? (g[0] - v) * scale : 0 });
    }
  }
  {
    const cw = (n) => n.rect.w / scale;
    const left = (n) => n.rect.x / scale;
    const columns = clusters(placed.map((n) => [left(n), n.id]), 0.6);
    const wide = columns.filter((c) => c[1].length >= 3 && c[1].filter((id) => cw(nodes[id]) > 48).length * 2 > c[1].length).map((c) => c[0]);
    const missed = /* @__PURE__ */ new Map();
    for (const to of wide) {
      const small2 = placed.filter((n) => cw(n) <= 24 && n.rect.h / scale <= 24 && right(n.rect) / scale <= to && to - left(n) <= 64);
      if (small2.length < 3) continue;
      const g0 = Math.min(...small2.map(left)), g1 = Math.max(...small2.map((n) => right(n.rect) / scale));
      const t0 = Math.min(...small2.map((n) => n.rect.y / scale)), t1 = Math.max(...small2.map((n) => bottom(n.rect) / scale));
      for (const n of placed) {
        const x = left(n), y = n.rect.y / scale;
        if (cw(n) <= 48 || x < g0 - 6 || x > g1 || to - x < 8 || y < t0 - 8 || y > t1 + 64) continue;
        if (!missed.has(n.id) || to < missed.get(n.id)[1]) missed.set(n.id, [x, to]);
      }
    }
    for (const [id, [x, to]] of [...missed].sort((a, b) => a[0] - b[0])) {
      findings.push({ kind: "column-miss", nodes: [id], message: `#${id} starts at ${Math.round(x)}, in the icons' gutter; the things like it start at ${Math.round(to)}`, shift: (to - x) * scale });
    }
  }
  const counts = /* @__PURE__ */ new Map();
  for (const g of gaps) counts.set(Math.round(g.size), (counts.get(Math.round(g.size)) || 0) + 1);
  const spacing = [...counts].sort((a, b) => b[1] - a[1] || a[0] - b[0]);
  for (const g of gaps) {
    const size = Math.round(g.size);
    if (counts.get(size) > 2) continue;
    const common = [...counts].filter(([k, n]) => n >= 3 && Math.abs(k - size) >= 1 && Math.abs(k - size) <= 2).sort((a, b) => b[1] - a[1])[0];
    if (common) findings.push({ kind: "odd-gap", nodes: [...g.between], message: `the gap between #${g.between[0]} and #${g.between[1]} is ${g.size}px, where ${common[0]}px is used ${common[1]} times`, shift: 0 });
  }
  const byParent = /* @__PURE__ */ new Map();
  for (const g of gaps) byParent.set(g.parent, [...byParent.get(g.parent) || [], g]);
  for (const [parent, list] of byParent) {
    if (list.length < 2) continue;
    const sizes = list.map((g) => g.size);
    const spread3 = Math.max(...sizes) - Math.min(...sizes);
    if (spread3 >= 1.5 && spread3 <= 6) findings.push({ kind: "uneven-gaps", nodes: [parent], message: `#${parent}'s ${list.length + 1} ${list[0].flow === "column" ? "row" : "column"}s are spaced ${sizes.join(", ")}px apart: nearly, not quite, even`, shift: 0 });
  }
  for (const n of nodes) {
    if (!n.padding) continue;
    const [t2, , b] = n.padding;
    if (Math.abs(t2 - b) >= 1.5 && Math.abs(t2 - b) <= 8 && n.rect.h / scale <= 120) findings.push({ kind: "uneven-padding", nodes: [n.id], message: `#${n.id} has ${t2}px above its content and ${b}px below`, shift: 0 });
  }
  const small = spacing.filter(([s]) => s >= 4 && s <= 64);
  const off = small.filter(([s]) => s % 4 !== 0);
  if (small.length && off.length * 2 > small.length) findings.push({ kind: "off-grid", nodes: [], message: `most gaps are off a 4px grid: ${off.map(([s, n]) => `${s}\xD7${n}`).join(" ")}`, shift: 0 });
  const root = nodes[0];
  let weight = [0, 0];
  if (root) {
    const r = root.kind === "surface" ? root.content || root.rect : root.rect;
    const step = r.w * r.h > 4e5 ? 2 : 1;
    let m = 0, mx = 0, my = 0;
    for (let y = r.y; y < bottom(r); y += step) {
      for (let x = r.x; x < right(r); x += step) {
        const d = dist(l.px(x, y), root.rgb);
        if (d > INK) {
          m += d;
          mx += d * x;
          my += d * y;
        }
      }
    }
    if (m) weight = [(mx / m - (r.x + r.w / 2)) / Math.max(1, r.w), (my / m - (r.y + r.h / 2)) / Math.max(1, r.h)];
  }
  return { width: l.css(data.width), height: l.css(data.height), scale, nodes, gaps, lines, spacing, findings, weight, ms: Math.round(performance.now() - started) };
}
function lookQuality(report) {
  const { nodes, scale: s } = report;
  let clutter = 0, balance = 0, spacing = 0, harmony = 0;
  const why = [];
  const gap = /* @__PURE__ */ new Map();
  for (const n of nodes) {
    if (n.flow !== "column") continue;
    for (let i = 1; i < n.children.length; i++) {
      const a = nodes[n.children[i - 1]].rect, b = nodes[n.children[i]].rect;
      gap.set(`${n.id}:${i}`, Math.max(0, b.y - bottom(a)) / s);
    }
  }
  const smallGaps = [...gap.values()].filter((g) => g <= RHYTHM);
  const distinct = [...new Set(smallGaps.map(Math.round))].sort((a, b) => a - b);
  if (distinct.length > 5) {
    spacing += 1.5 * (distinct.length - 5);
    why.push(["spaced", `${distinct.length} gap sizes`]);
  }
  spacing += 0.3 * smallGaps.filter((g) => Math.round(g) % 4).length;
  const byParent = /* @__PURE__ */ new Map();
  for (const [k, g] of gap) if (g <= RHYTHM) byParent.set(k.split(":")[0], [...byParent.get(k.split(":")[0]) || [], g]);
  const uneven = [...byParent.values()].filter((l) => l.length >= 2 && Math.max(...l) - Math.min(...l) > 0.5 && Math.max(...l) - Math.min(...l) <= 8).length;
  spacing += 3 * uneven;
  if (uneven) why.push(["spaced", `${uneven} unevenly spaced sets`]);
  const inner = (id) => {
    let own = 0;
    for (let i = 1; i < nodes[id].children.length; i++) own = Math.max(own, gap.get(`${id}:${i}`) || 0);
    return nodes[id].children.reduce((m, c) => Math.max(m, inner(c)), own);
  };
  let blurred = 0;
  for (const [k, g] of gap) {
    if (g > RHYTHM) continue;
    const [p, i] = k.split(":").map(Number);
    const within = Math.max(inner(nodes[p].children[i - 1]), inner(nodes[p].children[i]));
    if (within > 0 && g <= within * 1.2) blurred++;
  }
  spacing += 4 * blurred;
  if (blurred) why.push(["spaced", `${blurred} groups not set apart`]);
  const lopsided = nodes.filter((n) => n.padding && n.content && Math.abs(n.padding[0] - n.padding[2]) > 0.5 && n.rect.h / s <= 120).length;
  balance += 2 * lopsided;
  if (lopsided) why.push(["balanced", `${lopsided} surfaces uneven above and below`]);
  const lean = Math.abs(report.weight[0]);
  if (lean > 0.08) {
    balance += 60 * (lean - 0.08);
    why.push(["balanced", `its weight leans ${report.weight[0] < 0 ? "left" : "right"} by ${Math.round(lean * 100)}% of its width`]);
  }
  const astray = report.findings.filter((f) => f.kind === "column-miss").length;
  clutter += 6 * astray;
  if (astray) why.push(["uncluttered", `${astray} set in the wrong column`]);
  const misses = report.findings.filter((f) => f.kind === "near-miss").length;
  clutter += 2 * misses;
  if (misses) why.push(["uncluttered", `${misses} edges just off their line`]);
  const lefts = new Set(nodes.filter((n) => n.kind === "surface" && n.parent != null).map((n) => Math.round(n.rect.x / s / 2)));
  if (lefts.size > 4) {
    clutter += 1.5 * (lefts.size - 4);
    why.push(["uncluttered", `${lefts.size} different left edges`]);
  }
  const area = report.width * report.height / 3600;
  const elements = nodes.filter((n) => n.kind === "element").length;
  if (elements > area) {
    clutter += 2 * (elements - area);
    why.push(["uncluttered", `${elements} things in room for ${Math.round(area)}`]);
  }
  const steps = distinct.filter((v) => v >= 4);
  for (let i = 1; i < steps.length; i++) harmony += Math.abs(Math.log(steps[i] / steps[i - 1] / 1.5));
  const heights = clusters(nodes.filter((n) => n.kind === "surface" && n.parent != null && n.rect.h / s <= 64).map((n) => [n.rect.h / s, n.id]), 0.6);
  const near2 = heights.filter((h, i) => i && h[0] - heights[i - 1][0] <= 4).length;
  if (near2) {
    harmony += 3 * near2;
    why.push(["harmonious", `${near2} control heights a few pixels apart`]);
  }
  const radii = [...new Set(nodes.filter((n) => n.kind === "surface" && n.parent != null && n.radius > 0).map((n) => Math.round(n.radius / s)))];
  if (radii.length > 3) {
    harmony += 2 * (radii.length - 3);
    why.push(["harmonious", `${radii.length} corner radii`]);
  }
  const of = (u) => r12(100 * Math.exp(-u / 20));
  const q = { uncluttered: of(clutter), balanced: of(balance), spaced: of(spacing), harmonious: of(harmony) };
  q.overall = r12(Math.pow(Math.max(q.uncluttered, 1) * Math.max(q.balanced, 1) * Math.max(q.spaced, 1) * Math.max(q.harmonious, 1), 0.25));
  q.why = why;
  return q;
}
function lookSummary(report) {
  const count = (k) => report.nodes.filter((n) => n.kind === k).length;
  const out = [`${report.width}\xD7${report.height} at ${report.scale}\xD7: ${count("surface")} surfaces, ${count("element")} elements, ${report.gaps.length} gaps, ${report.lines.length} shared edges (${report.ms} ms)`];
  out.push(`spacing: ${report.spacing.slice(0, 8).map(([s, n]) => `${s}px\xD7${n}`).join("  ")}`);
  for (const n of report.nodes) {
    if (n.padding && n.parent != null) out.push(`surface #${n.id} ${r12(n.rect.w / report.scale)}\xD7${r12(n.rect.h / report.scale)} at ${r12(n.rect.x / report.scale)},${r12(n.rect.y / report.scale)}: padding ${n.padding.join(" ")}`);
  }
  if (!report.findings.length) out.push("nothing out of line");
  for (const f of report.findings) out.push(`${f.kind}: ${f.message}`);
  const q = lookQuality(report);
  out.push(`score: ${q.overall}  uncluttered ${q.uncluttered} \xB7 balanced ${q.balanced} \xB7 equally spaced ${q.spaced} \xB7 harmonious ${q.harmonious}`);
  for (const [k, w] of q.why) out.push(`  ${k}: ${w}`);
  return out.join("\n");
}
async function lookOverlay(source, report) {
  const data = await pixels(source);
  const canvas = document.createElement("canvas");
  canvas.width = data.width;
  canvas.height = data.height;
  const ctx = canvas.getContext("2d");
  ctx.putImageData(data, 0, 0);
  const s = report.scale;
  ctx.fillStyle = "rgba(0, 180, 220, 0.25)";
  for (const line of report.lines) if (line.nodes.length >= 4 && line.edge !== "centre-x") ctx.fillRect(Math.round(line.at * s), 0, 1, canvas.height);
  for (const g of report.gaps) {
    const a = report.nodes[g.between[0]].rect, b = report.nodes[g.between[1]].rect;
    ctx.fillStyle = g.flow === "column" ? "rgba(230, 0, 160, 0.12)" : "rgba(230, 0, 160, 0.18)";
    if (g.flow === "column") ctx.fillRect(Math.max(a.x, b.x), bottom(a), Math.max(1, Math.min(right(a), right(b)) - Math.max(a.x, b.x)), b.y - bottom(a));
    else ctx.fillRect(right(a), Math.max(a.y, b.y), b.x - right(a), Math.max(1, Math.min(bottom(a), bottom(b)) - Math.max(a.y, b.y)));
  }
  for (const n of report.nodes) {
    if (n.kind === "surface" && n.parent != null) {
      ctx.strokeStyle = "rgba(0, 170, 60, 0.8)";
      ctx.lineWidth = Math.max(1, s);
    } else if (n.kind === "element") {
      ctx.strokeStyle = "rgba(30, 90, 255, 0.55)";
      ctx.lineWidth = 1;
    } else continue;
    ctx.strokeRect(n.rect.x + 0.5, n.rect.y + 0.5, n.rect.w - 1, n.rect.h - 1);
  }
  ctx.strokeStyle = "rgba(235, 20, 20, 0.9)";
  ctx.lineWidth = 2 * s;
  for (const f of report.findings) {
    if (f.kind !== "near-miss" && f.kind !== "uneven-padding") continue;
    for (const id of f.nodes) {
      const r = report.nodes[id].rect;
      ctx.strokeRect(r.x, r.y, r.w, r.h);
    }
  }
  return canvas;
}
async function lookAtScreen(options) {
  const stream = await navigator.mediaDevices.getDisplayMedia({ video: { displaySurface: "browser" }, preferCurrentTab: true });
  try {
    const video = Object.assign(document.createElement("video"), { srcObject: stream, muted: true });
    await video.play();
    const canvas = Object.assign(document.createElement("canvas"), { width: video.videoWidth, height: video.videoHeight });
    canvas.getContext("2d").drawImage(video, 0, 0);
    return look(canvas, { scale: devicePixelRatio, ...options });
  } finally {
    stream.getTracks().forEach((t) => t.stop());
  }
}
async function jitter(source, report, { seed = 1, amount = 0.3 } = {}) {
  const data = await pixels(source);
  const out = new Uint8ClampedArray(data.data);
  const w = data.width, h = data.height;
  let s = seed >>> 0;
  const rnd = () => (s = s * 1664525 + 1013904223 >>> 0) / 4294967296;
  const px2 = report.scale;
  const moved = [], shifts = [];
  for (const n of report.nodes) {
    if (n.kind !== "element" || n.parent == null || rnd() > amount) continue;
    const r = n.rect;
    if (r.w < 3 || r.h < 3 || r.w * r.h > w * h / 8) continue;
    const step = () => Math.round((2 + rnd() * 6) * px2) * (rnd() < 0.5 ? -1 : 1);
    const [dx, dy] = rnd() < 0.5 ? [step(), 0] : [0, step()];
    const block = new Uint8ClampedArray(r.w * r.h * 4);
    for (let y = 0; y < r.h; y++) block.set(out.subarray(((r.y + y) * w + r.x) * 4, ((r.y + y) * w + r.x + r.w) * 4), y * r.w * 4);
    for (let y = r.y; y < r.y + r.h; y++) {
      const L = (y * w + Math.max(0, r.x - 1)) * 4, R = (y * w + Math.min(w - 1, r.x + r.w)) * 4;
      const a = [out[L], out[L + 1], out[L + 2]], b = [out[R], out[R + 1], out[R + 2]];
      for (let x = r.x; x < r.x + r.w; x++) {
        const t = (x - r.x + 0.5) / r.w, i = (y * w + x) * 4;
        out[i] = a[0] + (b[0] - a[0]) * t;
        out[i + 1] = a[1] + (b[1] - a[1]) * t;
        out[i + 2] = a[2] + (b[2] - a[2]) * t;
        out[i + 3] = 255;
      }
    }
    for (let y = 0; y < r.h; y++) for (let x = 0; x < r.w; x++) {
      const tx = r.x + x + dx, ty = r.y + y + dy;
      if (tx < 0 || ty < 0 || tx >= w || ty >= h) continue;
      out.set(block.subarray((y * r.w + x) * 4, (y * r.w + x) * 4 + 4), (ty * w + tx) * 4);
    }
    moved.push(n.id);
    shifts.push({ id: n.id, rect: { x: r.x + dx, y: r.y + dy, w: r.w, h: r.h }, dx, dy });
  }
  return { data: out, width: w, height: h, moved, shifts };
}

// eye.js
var EPS = 0.5;
var pageRoot = () => document.querySelector("#page, main, [role=main]") || document.body;
var r13 = (n) => Math.round(n * 10) / 10;
var same = (a, b) => Math.abs(a - b) < EPS;
function nameOf(el) {
  const tag = el.tagName.toLowerCase();
  const role = el.getAttribute("role");
  const id = el.id ? `#${el.id}` : "";
  const cls = [...el.classList].filter((c) => !c.includes("[") && !c.includes(":")).slice(0, 3).map((c) => `.${c}`).join("");
  const text2 = (el.getAttribute("aria-label") || (el.children.length ? "" : el.textContent) || "").trim().replace(/\s+/g, " ").slice(0, 24);
  return `${tag}${role ? `[${role}]` : ""}${id}${cls}${text2 ? ` "${text2}"` : ""}`;
}
var decorative2 = (el) => !!el.closest?.('[aria-hidden="true"], [inert], [role=presentation], [role=none]');
var onScreen = (el) => {
  const b = el.getBoundingClientRect();
  return b.bottom > 0 && b.top < innerHeight && b.right > 0 && b.left < innerWidth;
};
var clipped = (el, stop) => {
  for (let at = el.parentElement; at && at !== stop; at = at.parentElement) {
    const o = getComputedStyle(at);
    if (/(hidden|clip)/.test(o.overflowX) || /(hidden|clip)/.test(o.overflow)) return true;
    if (o.clipPath !== "none" || /paint|strict|content/.test(o.contain)) return true;
  }
  return false;
};
var shown = (el) => {
  const s = getComputedStyle(el);
  if (s.display === "none" || s.visibility === "hidden") return false;
  const b = el.getBoundingClientRect();
  if (!(b.width > 0 && b.height > 0)) return false;
  if (b.width <= 1 && b.height <= 1) return false;
  for (let at = el; at && at !== document.body; at = at.parentElement) {
    const c = getComputedStyle(at);
    if (c.clip === "rect(0px, 0px, 0px, 0px)" || c.clipPath === "inset(50%)") return false;
  }
  return true;
};
function boxOf(el) {
  const s = getComputedStyle(el);
  const b = el.getBoundingClientRect();
  const n = (v) => parseFloat(v) || 0;
  const pad = { t: n(s.paddingTop), r: n(s.paddingRight), b: n(s.paddingBottom), l: n(s.paddingLeft) };
  const border = { t: n(s.borderTopWidth), r: n(s.borderRightWidth), b: n(s.borderBottomWidth), l: n(s.borderLeftWidth) };
  return {
    x: b.left,
    y: b.top,
    w: b.width,
    h: b.height,
    pad,
    border,
    content: {
      x: b.left + border.l + pad.l,
      y: b.top + border.t + pad.t,
      w: b.width - border.l - border.r - pad.l - pad.r,
      h: b.height - border.t - border.b - pad.t - pad.b
    },
    font: `${s.fontSize}/${s.lineHeight}`,
    display: s.display
  };
}
function childrenOf(el) {
  return [...el.children].filter((c) => shown(c) && !/^(absolute|fixed)$/.test(getComputedStyle(c).position));
}
var seen = (el, stop) => {
  for (let at = el; at && at !== stop?.parentElement; at = at.parentElement) {
    if (parseFloat(getComputedStyle(at).opacity) === 0) return false;
  }
  return true;
};
function group(items, key2) {
  const out = [];
  for (const it of [...items].sort((a, b) => key2(a) - key2(b))) {
    const last = out[out.length - 1];
    if (last && Math.abs(key2(last[0]) - key2(it)) < 1) last.push(it);
    else out.push([it]);
  }
  return out;
}
function inspectBox(el, depth, issues, path) {
  const box = boxOf(el);
  const kids = childrenOf(el).map((c) => ({ el: c, box: boxOf(c), name: nameOf(c) }));
  const where = path || nameOf(el);
  const p = box.pad;
  const page = box.h > innerHeight || el.scrollHeight > el.clientHeight + 1;
  if (!same(p.l, p.r)) issues.push(`${where}: padding left ${r13(p.l)} \u2260 right ${r13(p.r)}`);
  if (!page && !same(p.t, p.b)) issues.push(`${where}: padding top ${r13(p.t)} \u2260 bottom ${r13(p.b)}`);
  const report = {
    name: nameOf(el),
    size: [r13(box.w), r13(box.h)],
    padding: [r13(p.t), r13(p.r), r13(p.b), r13(p.l)],
    border: [r13(box.border.t), r13(box.border.r), r13(box.border.b), r13(box.border.l)],
    display: box.display,
    font: box.font,
    children: [],
    rows: [],
    columns: []
  };
  for (const k of kids) {
    report.children.push({
      name: k.name,
      size: [r13(k.box.w), r13(k.box.h)],
      at: [r13(k.box.x - box.content.x), r13(k.box.y - box.content.y)],
      // Space left to the content box's right and bottom edges.
      to: [r13(box.content.x + box.content.w - (k.box.x + k.box.w)), r13(box.content.y + box.content.h - (k.box.y + k.box.h))]
    });
  }
  const rows = group(kids, (k) => k.box.y).filter((r) => r.length > 1);
  for (const row of group(kids, (k) => Math.round(k.box.y + k.box.h / 2)).filter((r) => r.length > 1).concat(rows)) {
    row.sort((a, b) => a.box.x - b.box.x);
    const gaps = row.slice(1).map((k, i) => r13(k.box.x - (row[i].box.x + row[i].box.w)));
    const heights = row.map((k) => r13(k.box.h));
    const centres = row.map((k) => r13(k.box.y + k.box.h / 2));
    const line = { of: row.map((k) => k.name), gaps, heights, centres };
    if (report.rows.some((r) => r.of.join() === line.of.join())) continue;
    report.rows.push(line);
    const small = Math.min(...gaps);
    const meant = gaps.filter((g) => g <= Math.max(48, small * 3));
    if (meant.length > 1 && Math.max(...meant) - Math.min(...meant) >= EPS) issues.push(`${where}: gaps across differ ${gaps.join(" / ")} between ${line.of.join(" \xB7 ")}`);
    const controls = row.filter((k) => /^(input|button|select|textarea)/.test(k.name) || /\[(combobox|switch|textbox)\]/.test(k.name));
    if (controls.length > 1 && Math.max(...controls.map((k) => k.box.h)) - Math.min(...controls.map((k) => k.box.h)) >= EPS) {
      issues.push(`${where}: fields in a row of different heights ${controls.map((k) => r13(k.box.h)).join(" / ")}`);
    }
    const alignItems = getComputedStyle(el).alignItems;
    if (/center/.test(alignItems)) {
      if (Math.max(...centres) - Math.min(...centres) >= 1) issues.push(`${where}: not centred on one line (centres ${centres.join(" / ")}) in ${line.of.join(" \xB7 ")}`);
    } else if (/start|baseline/.test(alignItems)) {
      const tops = row.map((k) => r13(k.box.y));
      if (Math.max(...tops) - Math.min(...tops) >= 1) issues.push(`${where}: tops not level (${tops.join(" / ")}) in ${line.of.join(" \xB7 ")}`);
    }
  }
  const stacked = [...kids].sort((a, b) => a.box.y - b.box.y);
  if (stacked.length > 1 && stacked.every((k, i) => i === 0 || k.box.y >= stacked[i - 1].box.y + stacked[i - 1].box.h - 1)) {
    const gaps = stacked.slice(1).map((k, i) => r13(k.box.y - (stacked[i].box.y + stacked[i].box.h)));
    const lefts = stacked.map((k) => r13(k.box.x - box.content.x));
    report.columns.push({ of: stacked.map((k) => k.name), gaps, lefts, widths: stacked.map((k) => r13(k.box.w)) });
    if (!page && gaps.length > 1 && Math.max(...gaps) - Math.min(...gaps) >= EPS) issues.push(`${where}: gaps down differ ${gaps.join(" / ")}`);
    if (!page && Math.max(...lefts) - Math.min(...lefts) >= EPS) issues.push(`${where}: left edges differ ${lefts.join(" / ")}`);
  }
  if (kids.length === 1) {
    const k = kids[0].box;
    const dx = r13(k.x + k.w / 2 - (box.content.x + box.content.w / 2));
    const dy = r13(k.y + k.h / 2 - (box.content.y + box.content.h / 2));
    report.centreOffset = [dx, dy];
    const atStart = Math.abs(k.y - box.content.y) < 1 || box.h > innerHeight / 2;
    if (!atStart && Math.abs(dy) >= EPS && Math.abs(dy) < box.content.h / 4) issues.push(`${where}: its one child sits ${dy > 0 ? "low" : "high"} by ${Math.abs(dy)}`);
  }
  if (depth > 0) {
    report.children = report.children.map((c, i) => childrenOf(kids[i].el).length ? { ...c, inside: inspectBox(kids[i].el, depth - 1, issues, `${where} > ${kids[i].name}`) } : c);
  }
  return report;
}
function text(report, indent = "") {
  const lines = [];
  lines.push(`${indent}${report.name}  ${report.size.join("\xD7")}  pad ${report.padding.join(" ")}${report.border.some(Boolean) ? `  border ${report.border.join(" ")}` : ""}  ${report.display}`);
  for (const c of report.children) {
    lines.push(`${indent}  \xB7 ${c.name}  ${c.size.join("\xD7")}  at ${c.at.join(",")}  to ${c.to.join(",")}`);
    if (c.inside) lines.push(text(c.inside, `${indent}    `));
  }
  for (const r of report.rows) lines.push(`${indent}  row: gaps ${r.gaps.join(" / ")}  heights ${r.heights.join(" / ")}`);
  for (const c of report.columns) lines.push(`${indent}  column: gaps ${c.gaps.join(" / ")}  lefts ${c.lefts.join(" / ")}`);
  if (report.centreOffset) lines.push(`${indent}  child off centre by ${report.centreOffset.join(",")}`);
  return lines.join("\n");
}
function measure(target, { depth = 1, json = false } = {}) {
  const el = typeof target === "string" ? document.querySelector(target) : target;
  if (!el) return `nothing matches ${target}`;
  const issues = [];
  const report = inspectBox(el, depth, issues, "");
  if (json) return { issues, report };
  return `${issues.length ? `OFF:
- ${issues.join("\n- ")}

` : "Nothing off.\n\n"}${text(report)}`;
}
function compare(selector) {
  const els = [...document.querySelectorAll(selector)].filter(shown);
  return els.map((el) => {
    const s = getComputedStyle(el);
    const b = el.getBoundingClientRect();
    return `${nameOf(el)}  ${r13(b.width)}\xD7${r13(b.height)}  pad ${[s.paddingTop, s.paddingRight, s.paddingBottom, s.paddingLeft].map((v) => r13(parseFloat(v))).join(" ")}  font ${s.fontSize}/${s.fontWeight}  radius ${s.borderRadius}`;
  }).join("\n");
}
var CONTROL = "button, input, select, textarea, a[href], [role=combobox], [role=switch], [role=tab], [role=menuitem], [data-slot=badge], li, tr";
function whereOf(el) {
  const page = location.hash.replace(/^#\/?/, "") || "/";
  let host2 = el.parentElement;
  while (host2 && !(host2.dataset?.slot || host2.getAttribute?.("role") || host2.id || host2.tagName === "DIALOG")) host2 = host2.parentElement;
  return `${page} \u203A ${host2 ? nameOf(host2).split(" ")[0] : "page"} \u203A ${nameOf(el)}`;
}
var px = (v) => Math.round((parseFloat(v) || 0) * 10) / 10;
function census(root = pageRoot(), into = {}) {
  const add = (kind, value, el) => {
    if (!(value > 0)) return;
    const v = Math.round(value * 2) / 2;
    const at = (into[kind] ??= {})[v] ??= [];
    if (at.length < 400) at.push(whereOf(el));
  };
  for (const el of root.querySelectorAll("*")) {
    if (!shown(el)) continue;
    const s = getComputedStyle(el);
    const b = el.getBoundingClientRect();
    if (el.matches(CONTROL)) {
      add("height", b.height, el);
      if (!el.matches("li, tr, a[href]")) add("width", b.width, el);
      add("radius", px(s.borderTopLeftRadius), el);
    }
    if (el.tagName === "svg" || el.tagName === "SVG") add("icon", b.width, el);
    const own = [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim());
    if (own) add("font", px(s.fontSize), el);
    for (const side of ["Top", "Right", "Bottom", "Left"]) add("padding", px(s[`padding${side}`]), el);
    if (/flex|grid/.test(s.display)) {
      add("gap", px(s.columnGap), el);
      if (s.rowGap !== s.columnGap) add("gap", px(s.rowGap), el);
    }
    const next = el.nextElementSibling;
    if (next && shown(next) && !/flex|grid/.test(getComputedStyle(el.parentElement).display)) {
      const n = next.getBoundingClientRect();
      const d = n.top >= b.bottom - 1 ? n.top - b.bottom : n.left >= b.right - 1 ? n.left - b.right : 0;
      if (d > 0.5) add("distance", d, el);
    }
  }
  return into;
}
async function censusPages(routes, { wait = 1600 } = {}) {
  const into = {};
  for (const r of routes) {
    location.hash = `#/${r}`;
    await new Promise((done) => setTimeout(done, wait));
    census(void 0, into);
  }
  return into;
}
var SCALES = {
  font: [11, 12, 13, 14, 16, 18, 20, 24, 30, 36],
  icon: [12, 14, 16, 18, 20, 24, 32, 40, 48],
  radius: [2, 4, 6, 8, 12, 16, 9999]
};
var onGrid = (kind, v) => {
  const scale = SCALES[kind];
  if (scale) return scale.reduce((a, b) => Math.abs(b - v) < Math.abs(a - v) || Math.abs(b - v) === Math.abs(a - v) && b > a ? b : a);
  if (v <= 2) return Math.round(v * 2) / 2;
  return Math.round(v / 4) * 4 || 4;
};
var near = (kind, a, b) => {
  const d = Math.abs(a - b);
  if (kind === "font") return d <= 1;
  if (kind === "radius") return d <= 2 || a > 999 && b > 999;
  return d <= Math.max(2, Math.min(a, b) * 0.12);
};
function harmonize(data, { json = false, examples = 3 } = {}) {
  const plan = {};
  for (const [kind, table] of Object.entries(data)) {
    const values = Object.entries(table).map(([v, at]) => ({ v: +v, n: at.length, at }));
    values.sort((a, b) => b.n - a.n || a.v - b.v);
    const kept = [];
    const moves2 = [];
    for (const it of values) {
      const target = kept.filter((k) => near(kind, k.v, it.v)).sort((a, b) => Math.abs(a.v - it.v) - Math.abs(b.v - it.v) || b.v - a.v)[0];
      if (target) moves2.push({ from: it.v, to: target.v, n: it.n, at: it.at });
      else kept.push(it);
    }
    const snapped = new Map(kept.map((k) => [k.v, onGrid(kind, k.v)]));
    for (const k of kept) if (snapped.get(k.v) !== k.v) moves2.push({ from: k.v, to: snapped.get(k.v), n: k.n, at: k.at });
    for (const m of moves2) if (snapped.has(m.to)) m.to = snapped.get(m.to);
    const final = [...new Set(kept.map((k) => snapped.get(k.v)))].sort((a, b) => a - b);
    plan[kind] = {
      before: values.length,
      after: final.length,
      sizes: final,
      moves: moves2.filter((m) => m.from !== m.to).sort((a, b) => b.n - a.n).map((m) => ({ from: m.from, to: m.to, n: m.n, at: [...new Set(m.at)].slice(0, examples) }))
    };
  }
  if (json) return plan;
  return Object.entries(plan).map(([kind, p]) => [
    `${kind}: ${p.before} sizes \u2192 ${p.after}  [${p.sizes.join(", ")}]`,
    ...p.moves.map((m) => `  ${m.from} \u2192 ${m.to}  \xD7${m.n}  ${m.at.join(" | ")}`)
  ].join("\n")).join("\n\n");
}
function preview(plan, root = pageRoot()) {
  const touched = [];
  const moveOf = (kind, v) => plan[kind]?.moves.find((m) => Math.abs(m.from - Math.round(v * 2) / 2) < 0.25)?.to;
  for (const el of root.querySelectorAll("*")) {
    if (!shown(el)) continue;
    const s = getComputedStyle(el);
    const b = el.getBoundingClientRect();
    const was = el.getAttribute("style");
    const set = (prop, value) => el.style.setProperty(prop, `${value}px`, "important");
    let changed = false;
    if (el.matches(CONTROL)) {
      const h = moveOf("height", b.height);
      if (h) {
        set("height", h);
        set("min-height", h);
        changed = true;
      }
    }
    if ([...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim())) {
      const f = moveOf("font", parseFloat(s.fontSize));
      if (f) {
        set("font-size", f);
        changed = true;
      }
    }
    for (const side of ["top", "right", "bottom", "left"]) {
      const p = moveOf("padding", parseFloat(s[`padding-${side}`] ?? s.getPropertyValue(`padding-${side}`)));
      if (p) {
        set(`padding-${side}`, p);
        changed = true;
      }
    }
    if (/flex|grid/.test(s.display)) {
      const g = moveOf("gap", parseFloat(s.columnGap));
      if (g) {
        set("gap", g);
        changed = true;
      }
    }
    if (changed) touched.push([el, was]);
  }
  return {
    changed: touched.length,
    undo: () => touched.forEach(([el, was]) => was === null ? el.removeAttribute("style") : el.setAttribute("style", was))
  };
}
function reachable(el) {
  const b = el.getBoundingClientRect();
  const cx = b.left + b.width / 2, cy = b.top + b.height / 2;
  const own = (x, y) => {
    if (x < 0 || y < 0 || x >= innerWidth || y >= innerHeight) return false;
    const hit = document.elementFromPoint(x, y);
    return !!hit && (hit === el || el.contains(hit) || hit.contains(el) && hit.closest("a, button, [role=button], label") === el.closest("a, button, [role=button], label"));
  };
  return [[20, 0], [-20, 0], [0, 20], [0, -20]].every(([dx, dy]) => own(cx + dx, cy + dy));
}
var inkCanvas = typeof document !== "undefined" ? document.createElement("canvas").getContext("2d") : null;
var bands = /* @__PURE__ */ new Map();
function inkBox(node, rect) {
  const el = node.parentElement;
  if (!inkCanvas || !el) return rect;
  const st = getComputedStyle(el);
  const font = `${st.fontStyle} ${st.fontWeight} ${st.fontSize} ${st.fontFamily}`;
  let band = bands.get(font);
  if (!band) {
    inkCanvas.font = font;
    const m = inkCanvas.measureText("H");
    band = { ascent: m.fontBoundingBoxAscent, descent: m.fontBoundingBoxDescent, cap: m.actualBoundingBoxAscent };
    bands.set(font, band);
  }
  const em = band.ascent + band.descent;
  if (!em || !band.cap || rect.height > em * 1.6) return rect;
  const baseline = rect.top + (rect.height - em) / 2 + band.ascent;
  return { left: rect.left, right: rect.right, width: rect.width, top: baseline - band.cap, bottom: baseline, height: band.cap };
}
function contentBox(cell) {
  const drawn = (e) => {
    const st = getComputedStyle(e);
    const fill = st.backgroundColor !== "rgba(0, 0, 0, 0)" && st.backgroundColor !== "transparent";
    return fill || parseFloat(st.borderLeftWidth) > 0 || st.boxShadow !== "none";
  };
  const leaves = [...cell.querySelectorAll("*")].filter((e) => shown(e) && seen(e, cell) && !e.closest("svg *") && (!e.children.length || e.tagName === "svg" || e.tagName === "SVG" || drawn(e)));
  const texts = [];
  const walker = document.createTreeWalker(cell, NodeFilter.SHOW_TEXT);
  for (let n = walker.nextNode(); n; n = walker.nextNode()) {
    if (!n.textContent.trim() || !shown(n.parentElement) || !seen(n.parentElement, cell)) continue;
    const r2 = document.createRange();
    r2.selectNodeContents(n);
    const b = r2.getBoundingClientRect();
    if (b.width && b.height) texts.push(inkBox(n, b));
  }
  const inside = (e) => {
    const b = e.getBoundingClientRect();
    if (!/^(INPUT|TEXTAREA)$/.test(e.tagName)) return b;
    const st = getComputedStyle(e);
    const l2 = b.left + (parseFloat(st.borderLeftWidth) || 0) + (parseFloat(st.paddingLeft) || 0);
    const r2 = b.right - (parseFloat(st.borderRightWidth) || 0) - (parseFloat(st.paddingRight) || 0);
    const t2 = b.top + (parseFloat(st.borderTopWidth) || 0) + (parseFloat(st.paddingTop) || 0);
    const lh = parseFloat(st.lineHeight) || (parseFloat(st.fontSize) || 16) * 1.25;
    const line = e.tagName === "TEXTAREA" ? t2 + lh / 2 : (b.top + b.bottom) / 2;
    return { left: l2, right: r2, top: b.top, bottom: b.bottom, width: r2 - l2, height: b.height, line };
  };
  const boxes = [...leaves.map(inside), ...texts].filter((b) => b.width > 0 && b.height > 0);
  if (!boxes.length) return null;
  const first = boxes.reduce((a, b) => b.top < a.top ? b : a);
  const l = Math.min(...boxes.map((b) => b.left));
  const r = Math.max(...boxes.map((b) => b.right));
  const t = Math.min(...boxes.map((b) => b.top));
  const bt = Math.max(...boxes.map((b) => b.bottom));
  return { l, r, c: (l + r) / 2, t, b: bt, m: (t + bt) / 2, f: first.line ?? (first.top + first.bottom) / 2 };
}
var spread = (xs) => xs.length ? Math.max(...xs) - Math.min(...xs) : 0;
var median = (xs) => {
  const s = [...xs].sort((a, b) => a - b);
  return s.length ? s[Math.floor(s.length / 2)] : 0;
};
var moves = [];
function checkColumn(cells, label2, issues) {
  const got = cells.map((c) => ({ c, box: contentBox(c) })).filter((x) => x.box);
  if (got.length < 3) return;
  const trim = (xs) => {
    const s = [...xs].sort((a, b) => a - b);
    const cut = Math.floor(s.length / 10);
    return s.slice(cut, s.length - cut || void 0);
  };
  const anchors = { left: "l", centre: "c", right: "r" };
  const said = median(got.map((x) => ({ left: 0, start: 0, center: 1, right: 2, end: 2 })[getComputedStyle(x.c).textAlign] ?? 0));
  const order = [["left", "l"], ["centre", "c"], ["right", "r"]];
  const preferred = order[said];
  let best = null;
  for (const [name, k] of [preferred, ...order.filter((o) => o !== preferred)]) {
    const xs = got.map((x) => x.box[k]);
    const sp = spread(trim(xs));
    if (!best || sp < best.sp - 0.25) best = { name, k, sp, line: median(xs) };
  }
  for (const x of got) {
    const off = x.box[best.k] - best.line;
    if (Math.abs(off) >= 1) {
      issues.push(`${label2}: ${nameOf(x.c)} is ${r13(Math.abs(off))}px ${off > 0 ? "right" : "left"} of its column's ${best.name} line`);
      moves.push({ el: x.c, dx: -off, dy: 0 });
    }
  }
}
function checkRow(cells, label2, issues, row) {
  const got = cells.map((c) => ({ c, box: contentBox(c) })).filter((x) => x.box);
  if (got.length < 2) return;
  const across = got.every((x, i) => i === 0 || x.box.l >= got[i - 1].box.l - 1);
  const overlapping = got.every((x) => got.every((y) => x.box.t < y.box.b && y.box.t < x.box.b));
  if (!across || !overlapping) return;
  const align = row ? getComputedStyle(row).alignItems : "center";
  const top = row?.tagName === "TR" ? got.every((x) => /top|baseline/.test(getComputedStyle(x.c).verticalAlign)) : row && !/center/.test(align);
  if (top) {
    const line2 = median(got.map((x) => x.box.f));
    for (const x of got) {
      const off = x.box.f - line2;
      if (Math.abs(off) >= 1.5) {
        issues.push(`${label2}: ${nameOf(x.c)} is ${r13(Math.abs(off))}px ${off > 0 ? "below" : "above"} its row's first line`);
        moves.push({ el: x.c, dx: 0, dy: -off });
      }
    }
    return;
  }
  const line = median(got.map((x) => x.box.m));
  for (const x of got) {
    const off = x.box.m - line;
    if (Math.abs(off) >= 1.5) {
      issues.push(`${label2}: ${nameOf(x.c)} is ${r13(Math.abs(off))}px ${off > 0 ? "below" : "above"} its row's centre line`);
      moves.push({ el: x.c, dx: 0, dy: -off });
    }
  }
}
function alignment(root = pageRoot(), { json = false } = {}) {
  const issues = [];
  moves.length = 0;
  const page = location.hash.replace(/^#\/?/, "") || "/";
  for (const table of root.querySelectorAll("table")) {
    if (!shown(table)) continue;
    const rows = [...table.rows].filter(shown);
    const width = Math.max(0, ...rows.map((r) => r.cells.length));
    for (let i = 0; i < width; i++) {
      checkColumn(rows.map((r) => r.cells[i]).filter((c) => c && shown(c) && c.colSpan === 1), `${page} \u203A table column ${i + 1}`, issues);
    }
    rows.forEach((r, n) => checkRow([...r.cells].filter(shown), `${page} \u203A table row ${n + 1}`, issues, r));
  }
  for (const parent of root.querySelectorAll("ul, ol, tbody, [role=list], div")) {
    const kids = [...parent.children].filter(shown);
    if (kids.length < 3 || parent.tagName === "TBODY") continue;
    const n = childrenOf(kids[0]).length;
    if (n < 2 || !kids.every((k) => childrenOf(k).length === n)) continue;
    const kind = (k) => `${k.tagName}.${k.classList[0] || ""}`;
    if (!kids.every((k) => kind(k) === kind(kids[0]))) continue;
    if (spread(kids.map((k) => k.getBoundingClientRect().left)) > 1) continue;
    const visible2 = kids.filter(onScreen);
    for (let i = 0; i < n; i++) {
      const cells = visible2.map((k) => childrenOf(k)[i]);
      if (cells.every((c) => kind(c) === kind(cells[0]))) checkColumn(cells, `${page} \u203A ${nameOf(parent).split(" ")[0]} column ${i + 1}`, issues);
    }
    visible2.forEach((k, j) => checkRow(childrenOf(k), `${page} \u203A ${nameOf(parent).split(" ")[0]} row ${kids.indexOf(k) + 1}`, issues, k));
  }
  const unique = [...new Set(issues)];
  if (json) return unique;
  return unique.length ? `OUT OF LINE:
- ${unique.join("\n- ")}` : "Everything in line.";
}
function quality(target = pageRoot(), { json = false } = {}) {
  const root = typeof target === "string" ? document.querySelector(target) : target;
  if (!root) return json ? null : `Nothing matches ${target}.`;
  const whole2 = root.getBoundingClientRect();
  const R = {
    left: Math.max(whole2.left, 0),
    top: Math.max(whole2.top, 0),
    right: Math.min(whole2.right, innerWidth),
    bottom: Math.min(whole2.bottom, innerHeight)
  };
  R.width = Math.max(1, R.right - R.left);
  R.height = Math.max(1, R.bottom - R.top);
  const all = [root, ...root.querySelectorAll("*")].filter((el) => el instanceof HTMLElement && shown(el) && (el === root || onScreen(el) && !decorative2(el)));
  const style = new Map(all.map((el) => [el, getComputedStyle(el)]));
  const rect = new Map(all.map((el) => [el, el.getBoundingClientRect()]));
  const CONTROL2 = "button,input,select,textarea,[role=button],[role=switch],[role=combobox],[role=checkbox],a[href]";
  const kids = (el) => [...el.children].filter((c) => rect.has(c));
  const surface = (el) => {
    const c = style.get(el);
    const bg = c.backgroundColor !== "rgba(0, 0, 0, 0)" && c.backgroundColor !== "transparent";
    return el !== root && (bg || parseFloat(c.borderTopWidth) > 0 || parseFloat(c.borderLeftWidth) > 0 || c.boxShadow !== "none");
  };
  const element = (el) => el.matches(CONTROL2) || !kids(el).length && (el.textContent || "").trim() || el.tagName === "svg" || el.tagName === "IMG";
  const surfaces = all.filter(surface);
  const elements = all.filter((el) => element(el) && !el.parentElement?.closest(CONTROL2));
  const why = [];
  let clutter = 0, balance = 0, spacing = 0, harmony = 0;
  const ink = /* @__PURE__ */ new Map();
  const inkOf = (el) => {
    if (ink.has(el)) return ink.get(el);
    const r = rect.get(el);
    let box = null;
    if (surface(el) || element(el)) box = { left: r.left, right: r.right, top: r.top, bottom: r.bottom };
    else for (const c of kids(el)) {
      const k = inkOf(c);
      if (k) box = box ? { left: Math.min(box.left, k.left), right: Math.max(box.right, k.right), top: Math.min(box.top, k.top), bottom: Math.max(box.bottom, k.bottom) } : { ...k };
    }
    ink.set(el, box);
    return box;
  };
  const boxed = (el) => surface(el) || kids(el).length === 1 && boxed(kids(el)[0]);
  const ruled = (a, b) => boxed(a) || boxed(b) || parseFloat(style.get(a).borderBottomWidth) > 0 || parseFloat(style.get(b).borderTopWidth) > 0;
  const gaps = [];
  const byParent = /* @__PURE__ */ new Map();
  for (const el of all) {
    const list = kids(el).filter(inkOf).sort((a, b) => inkOf(a).top - inkOf(b).top);
    for (let i = 1; i < list.length; i++) {
      if (ruled(list[i - 1], list[i])) continue;
      const [a, b] = [inkOf(list[i - 1]), inkOf(list[i])];
      const across = Math.min(a.right, b.right) - Math.max(a.left, b.left);
      const g = b.top - a.bottom;
      if (across > 0 && g >= 0 && g <= 64) {
        gaps.push({ parent: el, a: list[i - 1], b: list[i], g: Math.round(g) });
        byParent.set(el, [...byParent.get(el) || [], Math.round(g)]);
      }
    }
  }
  const sizes = [...new Set(gaps.map((x) => x.g).filter((g) => g > 0))].sort((a, b) => a - b);
  if (sizes.length > 5) {
    spacing += 1.5 * (sizes.length - 5);
    why.push(["spaced", `${sizes.length} gap sizes: ${sizes.join(" ")}`]);
  }
  spacing += 0.3 * gaps.filter((x) => x.g % 4).length;
  const nearMiss = (l) => l.length >= 2 && Math.max(...l) - Math.min(...l) > 0.5 && Math.max(...l) - Math.min(...l) <= 8 && Math.max(...l) < 1.5 * Math.max(1, Math.min(...l));
  const uneven = [...byParent.values()].filter(nearMiss).length;
  spacing += 3 * uneven;
  if (uneven) why.push(["spaced", `${uneven} unevenly spaced sets`]);
  const innerMax = (el) => Math.max(0, ...gaps.filter((x) => el.contains(x.parent) && x.parent !== el.parentElement).map((x) => x.g));
  const heads = (a, b) => a.matches("h1,h2,h3,h4,h5,h6,header,[class*=header],thead,legend,label") || !!a.querySelector?.(":scope > h1, :scope > h2, :scope > h3, :scope > h4") || b.matches("tbody,tr");
  const blurred = gaps.filter((x) => {
    if (heads(x.a, x.b)) return false;
    const within = Math.max(innerMax(x.a), innerMax(x.b));
    return within > 0 && x.g <= within * 1.2;
  }).length;
  spacing += 4 * blurred;
  if (blurred) why.push(["spaced", `${blurred} groups not set apart`]);
  const free = surfaces.filter((el) => el.tagName === "TABLE" || !el.closest("table"));
  let lopsided = 0;
  for (const el of free) {
    const inside = kids(el).map((c) => rect.get(c));
    const b = rect.get(el);
    if (!inside.length || b.height > 120) continue;
    const top = Math.min(...inside.map((r) => r.top)) - b.top;
    const bottom2 = b.bottom - Math.max(...inside.map((r) => r.bottom));
    if (Math.abs(top - bottom2) > 1.5 && Math.abs(top - bottom2) <= 8) lopsided++;
  }
  balance += 2 * lopsided;
  if (lopsided) why.push(["balanced", `${lopsided} surfaces uneven above and below`]);
  let m = 0, mx = 0;
  for (const el of elements) {
    const b = rect.get(el);
    const w = b.width * b.height;
    m += w;
    mx += w * (b.left + b.width / 2);
  }
  const lean = m ? (mx / m - (R.left + R.width / 2)) / R.width : 0;
  if (Math.abs(lean) > 0.08) {
    balance += 60 * (Math.abs(lean) - 0.08);
    why.push(["balanced", `its weight leans ${lean < 0 ? "left" : "right"} by ${Math.round(Math.abs(lean) * 100)}% of its width`]);
  }
  const lefts = group(free.map((el) => ({ el, x: rect.get(el).left })), (v) => v.x);
  if (lefts.length > 4) {
    clutter += 1.5 * (lefts.length - 4);
    why.push(["uncluttered", `${lefts.length} different left edges for boxes`]);
  }
  const lines = lefts.filter((l) => l.length >= 3).map((l) => l[0].x);
  const misses = surfaces.filter((el) => {
    const x = rect.get(el).left;
    return lines.some((l) => Math.abs(l - x) >= 1 && Math.abs(l - x) <= 3);
  });
  clutter += 2 * misses.length;
  if (misses.length) why.push(["uncluttered", `${misses.length} just off a shared edge: ${misses.slice(0, 3).map(nameOf).join(", ")}`]);
  const wide = lefts.filter((l) => l.length >= 3 && l.filter((v) => rect.get(v.el).width > 48).length * 2 > l.length).map((l) => l[0].x);
  const astray = /* @__PURE__ */ new Set();
  for (const to of wide) {
    const icons = elements.filter((el) => {
      const b = rect.get(el);
      return b.width <= 24 && b.height <= 24 && b.right <= to && to - b.left <= 64;
    });
    if (icons.length < 3) continue;
    const g0 = Math.min(...icons.map((el) => rect.get(el).left)), g1 = Math.max(...icons.map((el) => rect.get(el).right));
    const t0 = Math.min(...icons.map((el) => rect.get(el).top)), t1 = Math.max(...icons.map((el) => rect.get(el).bottom));
    for (const el of [...elements, ...surfaces]) {
      const b = rect.get(el);
      if (b.width > 48 && b.left >= g0 - 6 && b.left <= g1 && to - b.left >= 8 && b.top >= t0 - 8 && b.top <= t1 + 64) astray.add(el);
    }
  }
  clutter += 6 * astray.size;
  if (astray.size) why.push(["uncluttered", `${astray.size} set in the icons' gutter: ${[...astray].slice(0, 3).map(nameOf).join(", ")}`]);
  const room = R.width * R.height / 3600;
  const rows = new Set(elements.map((el) => el.closest("tr")).filter(Boolean));
  const things = elements.filter((el) => !el.closest("tr")).length + rows.size;
  if (things > room) {
    clutter += 2 * (things - room);
    why.push(["uncluttered", `${things} things in room for ${Math.round(room)}`]);
  }
  for (let i = 1; i < sizes.length; i++) if (sizes[i - 1] >= 4) harmony += Math.abs(Math.log(sizes[i] / sizes[i - 1] / 1.5));
  const heights = group(surfaces.filter((el) => el.matches(CONTROL2) && rect.get(el).height >= 20 && rect.get(el).height <= 64).map((el) => ({ h: Math.round(rect.get(el).height) })), (v) => v.h);
  const near2 = heights.filter((h, i) => i && h[0].h - heights[i - 1][0].h <= 4).length;
  harmony += 3 * near2;
  if (near2) why.push(["harmonious", `${near2} control heights a few pixels apart: ${heights.map((h) => h[0].h).join(" ")}`]);
  const radii = [...new Set(surfaces.map((el) => Math.round(parseFloat(style.get(el).borderTopLeftRadius) || 0)).filter((r) => r > 0))];
  if (radii.filter((r) => r < 999).length > 4) {
    harmony += 2 * (radii.filter((r) => r < 999).length - 4);
    why.push(["harmonious", `${radii.length} corner radii: ${radii.join(" ")}`]);
  }
  const of = (u) => r13(100 * Math.exp(-u / 20));
  const q = { uncluttered: of(clutter), balanced: of(balance), spaced: of(spacing), harmonious: of(harmony) };
  q.overall = r13(Math.pow(Math.max(q.uncluttered, 1) * Math.max(q.balanced, 1) * Math.max(q.spaced, 1) * Math.max(q.harmonious, 1), 0.25));
  q.why = why;
  q.where = {
    blurred: gaps.filter((x) => {
      if (heads(x.a, x.b)) return false;
      const w = Math.max(innerMax(x.a), innerMax(x.b));
      return w > 0 && x.g <= w * 1.2;
    }).map((x) => `${nameOf(x.a)} \u2195${x.g} ${nameOf(x.b)} (inside ${Math.max(innerMax(x.a), innerMax(x.b))})`),
    uneven: [...byParent].filter(([, l]) => nearMiss(l)).map(([p, l]) => `${nameOf(p)}: ${l.join(" ")}`)
  };
  if (json) return q;
  return [
    `${nameOf(root)} \xB7 ${q.overall}: uncluttered ${q.uncluttered} \xB7 balanced ${q.balanced} \xB7 equally spaced ${q.spaced} \xB7 harmonious ${q.harmonious}`,
    ...why.map(([k, w]) => `- ${k}: ${w}`)
  ].join("\n");
}
globalThis.__designer_eye = { measure, compare, census, censusPages, harmonize, preview, alignment, quality };
function inspect(target, { json = false } = {}) {
  const root = (typeof target === "string" ? document.querySelector(target) : target) ?? [...document.querySelectorAll("[role=dialog]")].filter(shown).pop() ?? pageRoot();
  const touch = matchMedia("(pointer: coarse)").matches;
  const vw = document.documentElement.clientWidth;
  const vh = innerHeight;
  const box = root.getBoundingClientRect();
  const s = getComputedStyle(root);
  const pad = ["Top", "Right", "Bottom", "Left"].map((k) => r13(px(s[`padding${k}`])));
  const inSvg = (el) => !!el.closest("svg") && el.tagName.toLowerCase() !== "svg";
  const scrolls = (el) => {
    for (let at = el.parentElement; at && at !== root.parentElement; at = at.parentElement) {
      const o = getComputedStyle(at);
      if (/(auto|scroll)/.test(o.overflowX) && at !== root) return true;
    }
    return false;
  };
  const out = { viewport: `${vw}\xD7${vh}${touch ? " touch" : ""}`, box: `${r13(box.width)}\xD7${r13(box.height)}`, issues: [] };
  const issue = (kind, text2) => out.issues.push(`${kind}: ${text2}`);
  if (!same(pad[1], pad[3])) issue("symmetry", `${nameOf(root)} padding left ${pad[3]} \u2260 right ${pad[1]}`);
  const off = String(measure(root)).split("\n\n")[0];
  if (off.startsWith("OFF:")) off.split("\n").slice(1).forEach((l) => issue("measure", l.replace(/^- /, "")));
  const lined = alignment(root);
  if (!/^Everything in line/.test(lined)) lined.split("\n").slice(1).forEach((l) => issue("alignment", l.replace(/^- /, "")));
  if (document.documentElement.scrollWidth > vw + 1) issue("overflow", `the page scrolls sideways: ${document.documentElement.scrollWidth} > ${vw}`);
  if (root.scrollWidth > root.clientWidth + 1 && !/(auto|scroll|hidden|clip)/.test(s.overflowX) && !clipped(root, null) && document.documentElement.scrollWidth > vw + 1) issue("overflow", `${nameOf(root)} content ${root.scrollWidth} wider than its ${root.clientWidth}`);
  let past = 0;
  for (const el of root.querySelectorAll("*")) {
    if (!shown(el) || inSvg(el) || scrolls(el) || decorative2(el)) continue;
    const b = el.getBoundingClientRect();
    if (!clipped(el, null) && (b.right > vw + 1 || b.left < -1 || b.right > box.right + 1 || b.left < box.left - 1) && past++ < 6) {
      issue("overflow", `${whereOf(el)} runs past ${b.right > vw + 1 || b.left < -1 ? "the screen" : "its box"} (${r13(b.left)}\u2013${r13(b.right)})`);
    }
    const o = getComputedStyle(el);
    const text2 = [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim());
    if (text2 && /(hidden|clip)/.test(o.overflowX) && o.textOverflow !== "ellipsis") {
      const edge = el.getBoundingClientRect().right - (parseFloat(o.paddingRight) || 0) - (parseFloat(o.borderRightWidth) || 0);
      let past2 = 0;
      for (const n of el.childNodes) {
        if (n.nodeType !== 3 || !n.textContent.trim()) continue;
        const r = document.createRange();
        r.selectNodeContents(n);
        for (const line of r.getClientRects()) if (line.left < edge) past2 = Math.max(past2, line.right - edge);
      }
      if (past2 > 1) issue("overflow", `${whereOf(el)} text cut short (${r13(past2)}px past its edge)`);
    }
    if (o.position === "fixed" && (b.bottom > vh + 1 || b.top < -1) && b.height < vh) {
      issue("overflow", `${whereOf(el)} (${o.position}) is off the screen at ${r13(b.top)}\u2013${r13(b.bottom)}`);
    }
  }
  for (const el of root.querySelectorAll("h1, h2, h3, h4, [role=heading], p, label, strong")) {
    if (!shown(el) || inSvg(el) || scrolls(el) || decorative2(el)) continue;
    const o = getComputedStyle(el);
    const line = parseFloat(o.lineHeight) || parseFloat(o.fontSize) * 1.2;
    const lines = Math.round(el.getBoundingClientRect().height / line);
    const words = (el.textContent || "").trim().split(/\s+/).filter(Boolean).length;
    const room = el.parentElement?.closest("*:not(span)")?.getBoundingClientRect().width ?? vw;
    const meant = el.querySelector("br") || /balance|pretty/.test(o.textWrap || o.textWrapStyle || "");
    if (lines >= 2 && words >= 2 && words / lines < 2.5 && !meant && el.getBoundingClientRect().width < room * 0.6) {
      issue("squeezed", `${whereOf(el)}: ${words} words on ${lines} lines in ${r13(el.getBoundingClientRect().width)}px (of ${r13(room)}) \u2014 give it the row`);
    }
  }
  for (const el of document.querySelectorAll("[role=menu], [role=listbox], [role=dialog]:not([aria-modal=true]), [data-slot$=content][data-state=open], [popover]")) {
    if (!shown(el)) continue;
    const b = el.getBoundingClientRect();
    const o = getComputedStyle(el);
    const scrollable = /(auto|scroll)/.test(o.overflowY) && el.scrollHeight > el.clientHeight;
    if ((b.bottom > vh + 1 || b.top < -1) && !scrollable) issue("overflow", `${whereOf(el)} runs off the screen (${r13(b.top)}\u2013${r13(b.bottom)} of ${vh}) and cannot scroll`);
    if (b.right > vw + 1 || b.left < -1) issue("overflow", `${whereOf(el)} runs off the side of the screen (${r13(b.left)}\u2013${r13(b.right)} of ${vw})`);
  }
  const boxes = [...root.querySelectorAll("*")].filter((el) => {
    if (!shown(el) || inSvg(el) || el === root) return false;
    const b = el.getBoundingClientRect();
    if (b.height < 40 || b.width < 120) return false;
    const o = getComputedStyle(el);
    const boxed = px(o.borderTopLeftRadius) > 0 && (px(o.borderTopWidth) > 0 || o.backgroundColor !== "rgba(0, 0, 0, 0)" && o.backgroundColor !== "transparent" || o.backgroundImage !== "none");
    return boxed && o.position !== "fixed" && o.position !== "sticky";
  });
  const outer = boxes.filter((el) => !boxes.some((other) => other !== el && other.contains(el)));
  const columns = /* @__PURE__ */ new Map();
  for (const el of outer) {
    const b = el.getBoundingClientRect();
    const key2 = `${Math.round(b.left)}:${Math.round(b.right)}:${el.tagName}.${el.classList[0] || ""}`;
    (columns.get(key2) ?? columns.set(key2, []).get(key2)).push(el);
  }
  for (const list of columns.values()) {
    if (list.length < 3) continue;
    list.sort((a, b) => a.getBoundingClientRect().top - b.getBoundingClientRect().top);
    const gaps = list.slice(1).map((el, i) => r13(el.getBoundingClientRect().top - list[i].getBoundingClientRect().bottom)).filter((g) => g >= 0 && g <= innerHeight / 2);
    if (gaps.length < 2) continue;
    const usual = [...gaps].sort((a, b) => a - b)[Math.floor(gaps.length / 2)];
    const first = list[0].getBoundingClientRect();
    const bar = [...document.querySelectorAll("header, [role=banner]")].filter(shown).map((h) => h.getBoundingClientRect()).filter((h) => h.bottom <= first.top + 1).sort((a, b) => b.bottom - a.bottom)[0];
    const above = r13(first.top - (bar ? bar.bottom : root.getBoundingClientRect().top));
    const between = (a, b) => outer.some((o) => {
      if (o === a || o === b) return false;
      const r = o.getBoundingClientRect();
      return r.top >= a.getBoundingClientRect().bottom - 1 && r.bottom <= b.getBoundingClientRect().top + 1;
    });
    list.slice(1).forEach((el, i) => {
      if (between(list[i], el)) return;
      const g = r13(el.getBoundingClientRect().top - list[i].getBoundingClientRect().bottom);
      if (i === 0 && Math.abs(g - above) <= 2) return;
      if (g >= 0 && g <= innerHeight / 2 && Math.abs(g - usual) > 2) issue("rhythm", `${whereOf(list[i])} \u2192 ${whereOf(el)}: ${g}px apart where the column's boxes are ${usual}px apart${i === 0 ? ` and ${above}px are above the first` : ""}`);
    });
  }
  const controls = [...root.querySelectorAll(`${CONTROL}, [role=tablist]`)].filter((el) => shown(el) && !inSvg(el) && !el.matches("li, tr, a[href], textarea, [role=checkbox], [role=switch], [role=radio], [role=tab]") && el.getBoundingClientRect().height >= 20);
  const heights = {};
  for (const el of controls) {
    const h = r13(el.getBoundingClientRect().height);
    (heights[h] ??= []).push(el);
    if (touch && h < 43.5 && !el.matches(".rounded-full") && !reachable(el)) issue("touch", `${whereOf(el)} is ${h}px \u2014 under 44 where a finger points`);
  }
  for (const a of controls) {
    const ab = a.getBoundingClientRect();
    const row = controls.filter((b) => {
      if (b === a || Math.abs(b.getBoundingClientRect().top - ab.top) >= 2) return false;
      const bb = b.getBoundingClientRect();
      return Math.max(bb.left - ab.right, ab.left - bb.right) <= 48;
    });
    for (const b of row) {
      const bb = b.getBoundingClientRect();
      if (!same(ab.height, bb.height) && a.compareDocumentPosition(b) & Node.DOCUMENT_POSITION_FOLLOWING) {
        issue("controls", `side by side at different heights: ${whereOf(a)} ${r13(ab.height)} / ${whereOf(b)} ${r13(bb.height)}`);
      }
    }
  }
  out.controls = Object.fromEntries(Object.entries(heights).map(([h, list]) => [h, list.length]));
  const all = census(root);
  out.census = Object.fromEntries(Object.entries(all).map(([kind, values]) => [
    kind,
    Object.entries(values).map(([v, where]) => [v, where.filter((w) => !/› (g|text|rect|circle|line|path)\b/.test(w)).length]).filter(([, n]) => n > 0).map(([v, n]) => `${v}\xD7${n}`).join(" ")
  ]).filter(([, v]) => v));
  if (json) return out;
  return [
    `${out.viewport} \xB7 ${nameOf(root)} ${out.box} \xB7 padding ${pad.join(" ")}`,
    out.issues.length ? `OFF:
- ${[...new Set(out.issues)].join("\n- ")}` : "Nothing off.",
    `controls (height\xD7count): ${Object.entries(out.controls).map(([h, n]) => `${h}\xD7${n}`).join(" ") || "none"}`,
    `census: ${Object.entries(out.census).map(([k, v]) => `${k} ${v}`).join(" | ")}`
  ].join("\n");
}
async function sweep(screens, { wait = 1500, header = "header, [role=banner]", title = "h1", json = false } = {}) {
  const results = [];
  for (const screen2 of screens) {
    const { name, open } = typeof screen2 === "string" ? { name: screen2, open: screen2 } : screen2;
    if (typeof open === "function") await open();
    else if (open.startsWith("#")) location.hash = open;
    else {
      history.pushState(null, "", open);
      dispatchEvent(new PopStateEvent("popstate"));
    }
    await new Promise((done) => setTimeout(done, wait));
    const root = pageRoot();
    const bar = [...root.querySelectorAll(header)].filter(shown)[0];
    const heights = bar ? [...new Set([...bar.querySelectorAll("button, input, select, [role=combobox], [role=tablist]")].filter((c) => shown(c) && !c.matches("[role=switch], [role=checkbox], [role=tab]") && !c.closest("[role=tablist] *")).map((c) => r13(c.getBoundingClientRect().height)))].sort((a, b) => a - b) : [];
    const h1 = [...root.querySelectorAll(title)].find(shown);
    results.push({
      name,
      header: bar ? r13(bar.getBoundingClientRect().height) : null,
      controls: heights,
      title: h1 ? r13(parseFloat(getComputedStyle(h1).fontSize)) : null,
      issues: inspect(root, { json: true }).issues
    });
  }
  const differ = [];
  const usual = (xs) => {
    const count = /* @__PURE__ */ new Map();
    for (const x of xs) if (x != null) count.set(x, (count.get(x) || 0) + 1);
    return [...count.entries()].sort((a, b) => b[1] - a[1])[0]?.[0];
  };
  const controlUsual = usual(results.flatMap((r) => r.controls));
  for (const r of results) {
    const odd = r.controls.filter((h) => controlUsual != null && Math.abs(h - controlUsual) >= 1);
    if (odd.length) differ.push(`${r.name}: header controls ${odd.join(", ")}px where most screens' are ${controlUsual}px`);
  }
  for (const [key2, label2] of [["header", "header"], ["title", "title size"]]) {
    const u = usual(results.map((r) => r[key2]));
    for (const r of results) if (r[key2] != null && u != null && Math.abs(r[key2] - u) >= 1) differ.push(`${r.name}: ${label2} ${r[key2]}px where most screens' is ${u}px`);
  }
  if (json) return { screens: results, differ };
  return [
    differ.length ? `DIFFERS BETWEEN SCREENS:
- ${differ.join("\n- ")}` : "Screens alike.",
    ...results.map((r) => `${r.name} \xB7 header ${r.header ?? "\u2014"} \xB7 controls ${r.controls.join("/") || "\u2014"} \xB7 title ${r.title ?? "\u2014"}${r.issues.length ? `
  - ${[...new Set(r.issues)].slice(0, 8).join("\n  - ")}${r.issues.length > 8 ? `
  - \u2026 ${r.issues.length - 8} more` : ""}` : " \xB7 nothing off"}`)
  ].join("\n");
}
globalThis.__designer_eye = { ...globalThis.__designer_eye, inspect, sweep, pageRoot };
function review(target, { json = false, keepElements = false } = {}) {
  const root = (typeof target === "string" ? document.querySelector(target) : target) ?? pageRoot();
  const weight = { overflow: 3, touch: 2, squeezed: 2, controls: 2, symmetry: 1, alignment: 1, measure: 1, rhythm: 1 };
  const measured = inspect(root, { json: true }).issues.map((line) => {
    const kind = line.split(":")[0];
    return { check: kind, severity: weight[kind] ?? 1, text: line.slice(kind.length + 2) };
  });
  return critique(root, { json, measured, keepElements });
}
globalThis.__designer_eye = { ...globalThis.__designer_eye, review, fixes, tryFixes };
function fixes(root = pageRoot()) {
  const out = [];
  for (const f of [...contrastCheck(root), ...typeCheck(root)]) if (f.fix) out.push({ why: f.text, ...f.fix });
  alignment(root, { json: true });
  for (const m of [...moves]) {
    const t = getComputedStyle(m.el).translate;
    const [x, y] = t === "none" ? [0, 0] : t.split(" ").map(parseFloat);
    out.push({ why: `onto its line: ${r13(m.dx)}px across, ${r13(m.dy)}px down`, el: m.el, prop: "translate", value: `${r13((x || 0) + m.dx)}px ${r13((y || 0) + m.dy)}px` });
  }
  const counts = census(root);
  const plan = harmonize(counts, { json: true });
  const uses = (kind, v) => (counts[kind]?.[v] || []).length;
  const moveOf = (kind, v) => {
    const m = plan[kind]?.moves.find((m2) => Math.abs(m2.from - Math.round(v * 2) / 2) < 0.25);
    if (!m) return null;
    return uses(kind, m.from) <= 3 && uses(kind, m.to) >= 4 * uses(kind, m.from) ? m.to : null;
  };
  for (const el of root.querySelectorAll("*")) {
    if (!shown(el)) continue;
    const st = getComputedStyle(el);
    for (const side of ["top", "right", "bottom", "left"]) {
      const v = parseFloat(st.getPropertyValue(`padding-${side}`));
      const to = moveOf("padding", v);
      if (to != null && to !== v) out.push({ why: `padding ${v}px is one of few; ${to}px is the size near it used more`, el, prop: `padding-${side}`, value: `${to}px` });
    }
    if (/flex|grid/.test(st.display)) {
      const v = parseFloat(st.columnGap);
      const to = moveOf("gap", v);
      if (to != null && to !== v) out.push({ why: `a ${v}px gap is one of few; ${to}px is the size near it used more`, el, prop: "gap", value: `${to}px` });
    }
  }
  const controls = [...root.querySelectorAll("button, input, select, [role=combobox]")].filter((el) => shown(el) && el.getBoundingClientRect().height >= 20);
  const heights = /* @__PURE__ */ new Map();
  for (const el of controls) {
    const h = r13(el.getBoundingClientRect().height);
    heights.set(h, (heights.get(h) || 0) + 1);
  }
  const usual = [...heights].sort((a, b) => b[1] - a[1])[0]?.[0];
  for (const a of controls) {
    const ab = a.getBoundingClientRect();
    if (!usual || Math.abs(ab.height - usual) < 0.5 || Math.abs(ab.height - usual) > 8) continue;
    const beside = controls.some((b) => b !== a && Math.abs(b.getBoundingClientRect().top - ab.top) < 2 && Math.abs(b.getBoundingClientRect().height - usual) < 0.5);
    if (beside) out.push({ why: `a control ${r13(ab.height)}px beside ones ${usual}px`, el: a, prop: "height", value: `${usual}px` });
  }
  return out;
}
function tryFixes(root = pageRoot()) {
  const before = review(root, { json: true }).length;
  const list = fixes(root);
  const undo = [];
  for (const f of list) {
    undo.push([f.el, f.el.getAttribute("style")]);
    f.el.style.setProperty(f.prop, f.value, "important");
  }
  const after = review(root, { json: true }).length;
  return {
    before,
    after,
    applied: list.length,
    list: list.map(({ why, prop, value, el }) => `${nameOf(el)}: ${prop}: ${value} \u2014 ${why}`),
    undo: () => undo.reverse().forEach(([el, st]) => st === null ? el.removeAttribute("style") : el.setAttribute("style", st))
  };
}

// slip-weights.js
var slip_weights_default = { "mean": [8.722605824076854, 8.773341338937255, 8.258180726508556, 8.217823905305142, 9.147681948792727, 1.3850838444053695, 0.5272547926405626, 0.9422309902646138, 0.8652056439507655, 3.179525667967577, 1.052556021208406, 5.208388729253334, 17.722691598404598, 0.15675001072179864, 0.1371435004503206, 14.654200797701249, 10.221340652742635, 10.47720547240211, 0.5047819187717116, 20.361753227259083, 21.204185787193893, 1.4548183728610027, 3.0894197366728138], "std": [9.248119732930117, 8.834055300005048, 8.709750188108465, 8.662436864304222, 8.895518939516352, 2.296103310622259, 1.0744856589480485, 1.6964019344661188, 1.5319409692575559, 6.702228403486986, 0.57866752727922, 4.524006098299602, 9.458293623075917, 0.25299186755624475, 0.25608634660350055, 10.98078892015982, 10.69829806769576, 10.457738251992966, 0.49997713273002575, 7.702151525340693, 6.582674079631596, 5.611493189876351, 4.297182636329887], "threshold": 0.76467365026474, "trainedOn": { "shots": 258, "backend": "webgl", "heldOutAUC": 0.75, "plainRuleAUC": 0.493, "precision": 0.441, "recall": 0.268 }, "layers": [{ "inputs": 23, "units": 32, "kernel": [-0.568912, -0.191149, 0.223908, -0.351431, 0.199048, 0.066309, -0.222292, 0.249725, -0.066683, -0.103156, 0.461998, -0.186847, 0.025034, 0.232822, 2176e-6, 0.187102, 0.027984, -0.061006, 0.093987, -72e-5, 0.271271, -0.289213, 0.065682, 0.230917, -0.06888, -0.012747, 0.047624, -0.104968, 0.112573, 0.094758, 0.365595, -0.332937, 0.247969, -0.246304, -0.111875, -0.413412, 0.292732, 0.294799, 0.209354, -0.244662, 0.542059, -0.299044, 0.285869, 0.241234, -0.143481, -0.08602, -0.170022, 0.145827, 0.088923, -0.039377, -0.078924, 0.38513, 0.232173, 0.246817, 0.105613, 0.489047, -0.023747, 0.152527, 0.450667, 0.127307, 0.606933, 0.059653, -0.196407, -0.431035, -0.052168, 0.162357, 0.236007, -0.135978, 0.142772, -0.4255, -0.18619, -0.371501, -0.320245, -0.238887, -0.1851, 0.21613, 0.06634, 0.288331, 0.522386, 0.11236, -0.241431, -0.058809, 0.132531, 0.154779, -0.271351, -0.191531, -0.185825, 0.167982, -0.102436, -0.698505, -0.010607, -0.272054, -0.074029, 0.223815, -0.287671, -0.149921, 0.099584, -0.241168, 0.148525, 0.093379, -0.177476, -6754e-6, 0.197257, -0.088984, -0.028329, 0.323928, -0.292028, 0.40403, -0.08014, 0.068012, 0.183506, -0.614928, -0.579981, 0.023348, -0.018043, 0.148368, 0.300597, -0.041614, -0.442906, 0.070052, 0.25261, 0.270443, 0.409928, 0.285378, -0.042411, 0.378867, 0.22295, 0.064237, -0.051445, 0.078062, -0.525627, 0.337232, -0.347129, -0.087833, 0.106906, -0.20534, 0.350146, 0.358858, 0.564881, 7036e-6, 0.069243, 0.016759, 0.022557, 0.229731, -0.027082, -0.013732, 0.017742, -0.193951, -0.391638, -0.286078, 0.06636, 0.247699, 0.146648, -0.031781, 0.43339, 0.190028, -0.400688, 0.027907, 0.188126, -0.063489, -0.019989, -0.270581, 0.577039, -0.202707, -0.575875, 0.20743, -1.494972, -1.045453, 0.201949, 0.398344, 0.271067, -0.387299, 0.011704, -0.175005, 0.271068, -0.066855, 0.261452, 8733e-6, -0.031356, -0.879299, 0.357863, -1.449933, -0.201884, 0.225411, 0.288735, 0.628274, 0.226681, 0.115734, -1.637821, -0.65116, 0.267727, -0.301639, -0.025023, -0.027505, -0.089621, -0.29527, 0.208849, 0.268913, -0.319083, -0.72789, 0.311218, -0.178427, 0.052105, -0.130411, 0.113477, 0.127871, 0.125474, -0.795869, -0.022566, -2752e-6, 1038e-6, -0.472508, 0.296435, -0.379913, -0.415234, 0.219959, 0.021741, 0.150806, -0.103411, 0.086123, 0.172868, -0.312512, 0.335411, 0.239463, 0.112376, -0.955577, -0.318675, 0.26367, 0.528181, 0.549027, 0.370663, 0.482742, 0.51954, 0.050176, 0.367634, -0.819902, -0.033046, 0.349092, -1.031661, -0.196202, 0.532888, 0.167107, 0.01764, 0.21277, 0.580411, -0.301321, 0.102255, 0.547615, 0.075445, 0.490158, -0.230085, 0.174145, -0.397559, -7928e-6, -1.000372, 0.281773, 0.307085, 0.226675, -0.362763, 0.107219, 0.431205, -0.218367, -0.175921, -0.086568, -0.232504, 0.258295, 0.032979, -0.233696, 0.294117, 0.092308, -0.143007, 0.134567, 0.573824, -0.184119, 0.097414, 0.044639, 0.88856, 0.609041, 0.5384, 0.257109, -0.112059, 0.486145, -0.22762, 0.62302, 0.558927, 0.513505, -0.745471, 0.080802, -1.387235, -0.257055, 0.526841, -0.117242, 0.429595, -1.133091, 0.045046, -0.104448, 0.136208, -0.185855, -0.377246, 0.070193, -0.568922, -1.206444, -0.08119, 0.216389, 0.301535, 0.092495, -7814e-6, 0.138648, -0.854315, -0.036459, -0.119757, -0.642213, -0.048085, -0.365669, 7429e-6, -0.34913, -0.677942, -0.225145, 7202e-6, -8672e-6, -0.202564, -0.109006, -0.087108, -0.969648, 0.339854, 0.267138, -0.116326, -0.025432, -0.055626, -0.797721, 0.356385, 0.055287, -0.305436, -0.36662, -0.154822, -0.192768, -0.122012, -0.049524, -0.031343, -0.028819, -0.915394, 0.279314, -0.079908, 0.193123, 0.118081, 0.370707, 0.462887, 0.288801, 0.382387, 0.040807, -0.068919, -0.140461, -0.194012, -0.222379, -0.178986, 0.513481, -0.163352, 0.623122, 0.185171, -0.607169, 0.262097, -0.015422, -0.094149, 0.284095, 0.110399, 0.056488, 0.148534, 0.403249, 0.169622, 0.032304, -0.011187, 0.228945, 0.109367, 0.441301, 0.301706, 0.236913, 0.131751, -0.025114, -0.720173, -0.038891, 0.452315, -0.641213, -0.517751, -0.233432, -0.909194, -0.103002, 0.166968, 0.346538, 0.309718, -0.145408, 0.207942, 0.14083, -0.366429, -0.764383, -0.471426, 0.396066, -0.158062, 0.136276, -0.178362, 0.558081, -0.020297, -0.68248, -0.069037, 0.261635, -0.033537, -0.088034, 0.625249, -0.541819, -0.393254, 0.350711, -0.600013, 0.159663, -0.190532, 0.306294, -0.334369, 0.861584, 0.251624, 0.470377, -0.446403, 0.617662, -0.159533, 0.026991, -0.08719, 0.155639, 0.608422, 0.235419, 0.041612, -0.249078, -0.202954, -0.701522, -0.656614, -0.323624, 0.679838, 0.155586, -1.201925, 0.365635, -0.305584, 0.245013, -0.368631, -0.041446, -1.229761, -0.143922, 2564e-6, -0.887881, 0.039683, 0.372024, -0.128319, 0.591621, -0.2097, 0.391917, 0.628744, 0.380064, -0.079449, 0.146526, -0.268194, -0.341262, 0.520782, -0.723074, 0.169523, -0.661739, 6846e-6, -1.325392, -0.087686, 0.079014, 0.231601, 0.126513, -2.071939, 0.223106, 0.382254, -0.069438, 0.60284, -0.512672, -0.947023, -0.805346, -0.724042, -1.435468, -0.297024, 0.401657, 0.665151, 0.632249, -0.085062, -0.310421, 0.15699, -0.424803, -0.112723, 0.032855, -0.127825, 0.26125, -0.045379, -0.145959, -0.154052, -0.279571, -0.591789, 0.254513, 0.065746, 0.283794, -0.191885, 0.049074, 0.109437, -0.166331, -0.764021, -0.222761, 0.546811, 0.795689, -0.19437, 441e-6, -0.172522, 0.035741, -0.052062, 0.327897, 0.28071, -0.014582, 0.109777, 0.118911, 0.246485, 0.026491, 0.541273, -0.056998, 0.045304, 0.32309, 0.034933, -0.618519, 0.136439, 0.091293, -1.637782, -0.392614, -0.191057, 0.454823, -0.718811, -1.932615, -0.14407, 0.486054, -0.194255, 0.267789, -0.117459, -0.020354, -1.15898, 0.294603, 0.056176, 0.537139, -0.132085, -1.010798, 0.489745, 0.101721, 0.080249, 0.451753, 2785e-6, -0.083334, 0.073802, -0.285535, -0.163254, 0.182526, 276e-6, 0.229255, 0.164447, -0.550376, -0.106452, 0.372595, -0.326266, 0.20207, 0.043945, 0.101955, 0.045022, -0.279418, 0.118177, -0.317629, 0.220594, 0.605611, 0.338367, 0.277689, -0.47902, -0.077155, -0.169132, 5992e-6, -0.413075, -0.021889, 0.959454, 0.620081, 0.380208, -0.496746, -0.068036, 0.73099, -0.395543, 8374e-6, -0.307284, 0.475779, 0.626975, 0.313156, -0.294316, -0.13815, 0.870064, -0.50429, -0.666261, 0.25538, -0.125364, 0.244705, 0.162933, 0.465153, -0.839875, 0.157974, 0.01932, -1005e-6, -0.074859, 0.125791, 0.433552, 0.08088, 0.131758, 0.033545, -0.267354, -0.23955, 2241e-6, 0.121666, 0.667987, 0.579709, -0.141377, -0.271498, -0.780148, -0.013451, -0.207436, 7519e-6, -0.042244, -0.137412, -0.041625, -2227e-6, 0.140323, -0.010601, 0.010438, -0.330304, -0.023987, 0.052016, 0.212462, 0.33266, 0.09153, 0.292417, -0.03355, 0.053026, -0.063082, -0.334122, -0.11725, -0.229905, 0.132023, -0.320722, -0.029653, 0.157243, 0.185299, -0.229756, 0.022485, -0.20554, -0.307371, 0.1521, 0.509712, -0.043763, 0.098342, 0.222373, 0.094175, 0.292934, 0.088162, 1738e-6, -0.028228, -0.061186, 0.370984, 0.498264, -4438e-6, 0.062269, 0.068187, 0.57344, 0.066934, 0.220556, 0.371485, -0.145898, -0.209904, 0.22899, 0.198374, 2084e-6, 0.02292, -0.283768, 0.318339, 0.025461, -0.050833, -0.177457, 0.178581, -0.114951, -0.544346, -0.018006, 0.126708, 0.039188, 0.102815, 0.186942, 0.087294, 0.019424, 0.066329, -0.087557, 0.192438, -0.292353, -0.269937, 339e-5, 0.048724, -0.326162, -0.117837, -0.125093, -0.535904, 0.021437, 0.090665, 0.514406, 0.148742, 0.467357, 0.284981, -0.106345, -1579e-6, -0.360701, 0.209992, 0.193449, 0.042735, -0.14355, 0.489498, 0.091979, 0.075935, 0.11511, 0.45115, 0.56426, 0.463253, 0.029696, -4693e-6, 0.384684, -0.278856, -0.13994, -0.514944, 0.366909, -0.047934, 0.110956, 0.541837, 0.068395, 0.279519, -0.018812, 0.284818, 0.04718], "bias": [-0.312479, -0.327275, -1.032837, -0.565353, -0.367069, -0.837029, -0.45042, -0.345822, -1.222227, -0.567635, -0.307893, -0.763229, -0.206112, -0.772458, -0.413315, -0.19724, -0.504324, -1.058782, -1.376042, -0.480633, -0.26388, -0.358968, -0.46643, -0.519078, -0.891537, -0.277743, -0.683178, -1.016121, -0.188451, -1.050603, -0.594157, -0.727538], "activation": "relu" }, { "inputs": 32, "units": 16, "kernel": [0.432156, -155e-6, -0.121914, -0.44081, -1.502092, -0.697969, 9757e-6, 0.133522, 0.770752, 0.031785, 0.293112, -0.444481, 0.520405, 0.347029, -0.617879, -0.580321, 0.263661, 0.10113, 0.304669, -0.546458, 0.054125, 0.024682, 0.137257, -0.883138, 0.470665, 0.146107, 0.268686, -0.83136, -0.047785, -0.189941, 0.050434, 0.401852, -0.018017, 0.481838, -0.426046, -0.948567, -0.275736, -0.41961, 0.117572, 0.144045, -0.80549, 0.370055, 0.206423, 0.186478, 0.141974, -0.30305, 0.158209, 0.699932, 0.056904, 0.630446, -0.512365, 0.294027, -0.032676, -0.582162, -1.382747, -0.207489, -0.071922, 0.086378, 0.576281, -0.237654, 0.151828, 0.147107, 0.148558, 0.069601, 0.210855, -0.65699, -0.172863, 0.215594, -1041e-6, 0.162493, 0.09452, 0.240539, -0.325383, -1.39816, -0.110174, 0.090092, -0.085043, 0.152943, -1391e-6, -0.199796, -0.184439, 0.159381, 0.236247, 0.243104, -1.061711, 0.263291, 0.445138, -0.744249, 0.394627, -0.091452, -0.679861, -1.075556, -0.024944, -0.898208, 0.511079, -0.720724, 0.449701, 0.127049, -0.329839, -0.090792, 8511e-6, -0.646553, 0.367054, -0.340757, -0.287582, -0.089452, -0.108502, -0.352999, 1497e-6, -0.497929, 0.35492, 0.352175, 0.064913, -0.337729, 0.154189, 0.231601, -0.108534, -0.600205, 0.030487, -0.843764, -0.216592, 0.148889, -0.341068, -1.02413, -0.527934, -1.001335, 0.073459, 0.406959, 0.096741, -0.20441, -0.454947, -0.211278, 0.705396, -0.37029, -0.681064, 0.14855, 0.120184, 0.252254, 0.373644, -0.016213, -0.369423, 0.410655, -0.298609, -0.211518, -0.492339, -0.454331, -0.521877, 0.091632, 0.259246, -0.43474, -0.969676, -0.375364, 0.562621, 0.608437, 0.169819, 0.328082, 0.320185, -0.191038, 0.124555, 0.023665, -0.670972, 0.119305, 0.738337, -5126e-6, 0.33491, -0.449406, -0.324672, -0.543484, -8438e-6, -0.632565, 0.139904, -0.047457, 1767e-6, 0.326578, -0.137245, -0.068869, 0.223668, 0.291728, 0.134266, 0.101081, 0.11372, -0.373836, 0.177944, -0.32688, 0.418527, -0.82325, -0.29165, -0.074129, 0.440026, 0.375964, -0.39366, 0.125231, -0.168318, -1.228092, -0.608181, -0.259422, -0.166151, -0.31659, -1.315406, 0.783437, 0.421747, -0.244816, -0.069683, -0.077408, -0.224977, 0.103477, -0.190991, -0.185183, 0.131027, -0.415627, 0.518052, 0.286544, -0.077004, -0.500728, 0.024439, -0.237117, 0.149705, -1.043662, -0.377412, 0.478457, 1977e-6, 0.079687, 0.235745, 0.399993, 0.024034, 0.233778, 0.044487, 0.228984, -0.39568, -0.200729, 0.224965, -0.557684, 0.239386, 0.1563, -0.165335, 0.199852, 0.234227, -0.140834, -1.341819, 0.386412, -0.1815, 0.125497, 0.10562, -1.067743, 0.07693, -0.079842, 0.078095, -0.646491, -0.934054, -0.255522, -5124e-6, 0.114247, -0.215661, -0.496298, 0.248521, 2902e-6, -0.250805, -0.46057, -0.209638, -0.347083, -0.078252, -0.463587, -0.372506, -0.480178, 0.018913, -0.726802, 0.199995, 0.281549, -0.338152, 0.276629, -0.255085, -0.304513, 0.176146, -1.830574, 0.356171, 0.833015, -0.117835, -0.169567, -0.303269, -0.801609, 0.640838, -0.646206, 0.537427, 0.337617, 1.323932, 0.532535, -0.545486, 0.419716, -1.558621, -1.03509, -0.323274, 1.007294, 1.52676, -0.500667, -0.360318, -0.988796, 0.742523, 0.277043, -0.127642, 0.67055, 0.965324, 0.731474, 1.101344, 1.772026, 0.065465, 0.041402, -0.031256, -0.373818, 0.298318, -0.461105, 0.163071, 0.08369, -0.055602, -0.522211, 0.117157, -0.503964, -0.489426, -0.329644, -0.348014, 0.293137, -0.411225, -0.473265, -0.923749, 0.334839, -0.36098, -0.882536, -1.199593, 0.322997, 0.293243, -0.075726, 0.115535, -0.552456, -0.378432, 0.047064, -0.275685, -0.780347, 0.087423, 0.014345, 0.28666, -0.534281, -0.178808, -0.335879, -0.292007, -0.208683, -0.199346, -1.599922, -0.377837, -0.75805, 0.190954, -0.490457, -0.479304, 0.084666, -1.13969, -0.17113, -0.38883, -0.156708, -0.339013, -0.396951, -0.028294, -0.600935, -0.304398, 0.0409, 0.108305, -0.535564, -0.647352, -0.262266, 0.119928, -0.325719, -0.759671, -0.161815, -0.04748, -0.032654, -0.152563, -0.574237, 0.083406, -0.825623, 0.174938, -0.755216, -0.29922, 0.659491, 0.247137, -0.215057, 0.14938, -0.403695, -0.809355, -0.050929, -0.486527, -0.254153, -0.29383, -0.550524, -1.42238, -0.201738, 0.070784, 0.554125, -0.409081, -0.078008, 0.690923, 0.458326, -0.091477, 0.729242, -1.209164, -0.273129, -0.647773, -0.094033, 0.204607, -0.220257, -0.246991, -0.055626, 0.055061, 0.015445, -7169e-6, -0.778208, 4548e-6, -0.201032, 0.03202, 0.162146, 0.082258, 0.047812, -0.666059, -0.735305, -9995e-6, -0.083468, -0.189775, 0.366968, 9961e-6, 0.530851, -0.348652, 0.349251, 0.292609, 0.102859, 0.729026, 0.096955, -0.993158, -1.193615, -1.441166, 0.2027, 0.540481, -0.656804, -0.77698, -0.546631, -0.025786, -0.135897, -0.210761, -0.062509, 0.202952, 0.611583, 0.132485, 0.311753, 0.10456, 0.328175, -0.153184, -0.806371, -0.533626, -0.203931, -0.251779, 0.240298, 0.098279, -0.983964, -1.491021, -0.232734, 0.161621, -0.680475, 0.086727, 0.062068, 0.188129, -1.370226, 0.174334, -0.379019, 0.277445, -0.334581, -1.084629, -0.024715, 0.076533, -0.828504, -0.119577, 0.485326, -0.43848, 2931e-6, -0.305461, 5674e-6, -0.186899, -0.205174, -0.060772, -0.148601, -0.029039, 0.537718, 0.058714, 0.401632, 0.38616, 0.442468, 0.091064, -0.501772, -0.420886, -0.027335, -0.878907, -0.350684, 0.251359, -0.070978, 0.37518, 0.030146, 0.385889, -0.053972, 0.354198, -0.715654, 0.497255, 0.420673, 0.440021, 0.243951, -0.478331, 0.274573, -0.210143, 0.029654], "bias": [0.673733, 0.45876, 0.41538, 0.133475, 0.270354, -0.141236, 0.540899, -0.056428, -0.253001, -0.188937, 0.404319, -0.10309, -0.119939, 0.329668, 0.218647, -0.616784], "activation": "relu" }, { "inputs": 16, "units": 1, "kernel": [0.560126, 0.728395, 0.33464, -0.455944, -0.508008, 0.457178, 0.828536, 0.535785, -0.415724, 1.005536, -0.557911, -0.724937, -0.57041, -0.526616, -0.49484, -0.474556], "bias": [0.211907], "activation": "sigmoid" }] };

// slip-weights-dom.js
var slip_weights_dom_default = { "mean": [12.619699254585553, 11.024985501839193, 10.12604237579474, 10.114708943959627, 10.257521424909235, 3.379685998077539, 1.626285281523987, 2.2916605982930878, 2.3887448661559523, 2.5308409309371553, 1.0348048198151316, 4.5794180187003, 21.785181587496805, 0.20313582792047913, 0.15517616732100697, 19.484051113079214, 6.824453095624897, 7.78084807132163, 0.8235996621129591, 18.122046154102552, 21.792399758140615, 3.2212150124047096, 9.424776441117357], "std": [9.203537385853231, 9.216974160121941, 9.541634220133545, 9.41446670533634, 9.153527683145343, 3.905587426867347, 2.9308003605845703, 2.4017958241840582, 2.3807176607581275, 6.50417670668271, 0.4829737488168018, 3.3679356865661583, 5.469563500251976, 0.24315533141110415, 0.17622079111897992, 8.751028903329104, 10.376014680583388, 10.179803621134045, 0.3811604106938434, 8.82389881132446, 5.510550436632845, 7.818321525704511, 7.794038476555958], "threshold": 0.7902117967605591, "trainedOn": { "sites": 59, "elements": 34331, "heldOutAUC": 0.728, "precision": 0.305, "recall": 0.378 }, "clean": [0.0838, 0.1433, 0.162, 0.165, 0.1945, 0.2098, 0.2155, 0.2249, 0.225, 0.2462, 0.2698, 0.2722, 0.2735, 0.2823, 0.284, 0.2843, 0.2846, 0.286, 0.2892, 0.3019, 0.3026, 0.3048, 0.3099, 0.3123, 0.3126, 0.3136, 0.3196, 0.3197, 0.3278, 0.3303, 0.3344, 0.3346, 0.3352, 0.3377, 0.3379, 0.3389, 0.3389, 0.3398, 0.34, 0.3434, 0.347, 0.3483, 0.3498, 0.3516, 0.3549, 0.3549, 0.3551, 0.3553, 0.3607, 0.3616, 0.3617, 0.3643, 0.3655, 0.3679, 0.3713, 0.3739, 0.3764, 0.3785, 0.3813, 0.3829, 0.3859, 0.3875, 0.3889, 0.3892, 0.39, 0.3909, 0.391, 0.3922, 0.3944, 0.3974, 0.4016, 0.4063, 0.4078, 0.4078, 0.4095, 0.4111, 0.4133, 0.4153, 0.4155, 0.4155, 0.4155, 0.4204, 0.4208, 0.4219, 0.4262, 0.4313, 0.4323, 0.4327, 0.4354, 0.4366, 0.4392, 0.4438, 0.4454, 0.4478, 0.4521, 0.4583, 0.4593, 0.4626, 0.4656, 0.4699, 0.4705, 0.473, 0.4742, 0.4743, 0.4768, 0.477, 0.4776, 0.4793, 0.4795, 0.4816, 0.4821, 0.4837, 0.4852, 0.4885, 0.4932, 0.4941, 0.4978, 0.4995, 0.5001, 0.5008, 0.501, 0.5027, 0.5027, 0.504, 0.5088, 0.5094, 0.5103, 0.5103, 0.5103, 0.5103, 0.5103, 0.5137, 0.5188, 0.519, 0.521, 0.5258, 0.526, 0.5405, 0.541, 0.5424, 0.5448, 0.5486, 0.5531, 0.5537, 0.554, 0.5613, 0.5639, 0.5639, 0.568, 0.5715, 0.5828, 0.5895, 0.596, 0.5993, 0.5996, 0.6134, 0.6139, 0.6221, 0.6258, 0.6265, 0.6333, 0.6514, 0.6514, 0.6514, 0.6611, 0.6632, 0.6644, 0.6693, 0.6774, 0.6893, 0.7006, 0.7203, 0.7321, 0.744, 0.744, 0.7501, 0.7594, 0.7943, 0.8104, 0.8233, 0.8375, 0.8468, 0.93, 0.9852, 0.9852, 0.9884, 0.9884, 0.9894], "layers": [{ "inputs": 23, "units": 32, "kernel": [-0.09442, -0.368338, -0.345881, -0.237044, -0.14056, 0.028562, -0.539581, 0.318017, 0.120487, -0.049489, 0.223396, 0.150654, 7214e-6, 0.284045, 0.158996, -0.267906, -0.214606, -0.251246, -0.271095, -0.177018, 0.268994, -0.071092, 0.148366, -0.215982, -0.230096, -0.13299, -0.041686, 0.042777, 0.247263, 0.148998, -0.499257, 0.40058, -0.152915, 0.675725, -0.452216, 0.074089, 0.309774, -0.064835, 0.069386, 0.288146, 0.061876, -0.106815, 0.154111, -0.016387, -0.161542, 0.134333, -0.185501, -0.1381, -0.227523, 0.233373, 0.577808, -0.194502, 0.019799, 0.137205, -0.048646, 0.185921, 0.367373, 0.070614, 0.106072, -0.11881, -0.105822, 0.032758, 0.166038, -0.466359, -0.026444, 0.023496, -0.157126, 0.209845, -0.950814, 0.284247, -0.133147, -0.266787, -0.388104, 0.21855, -0.536429, -0.205063, -0.185317, 0.335793, -0.200324, -0.19781, -0.048465, 0.202921, 0.123307, 0.348952, -0.287605, 0.112467, -0.716116, -0.268221, -0.472118, -0.356301, -0.155519, 0.227144, -0.224908, 0.061638, -0.173303, 0.042186, 0.213536, -0.070343, 0.238672, 0.403795, -0.133883, 0.342808, -0.393787, 0.193082, 0.02379, 0.011265, 0.017194, 0.223829, -0.099908, 0.304055, 0.180123, 0.108849, 0.215336, 0.057939, 1202e-6, -0.288305, 0.080056, -0.124874, -0.615812, 0.147076, -0.025964, 0.376444, 0.082932, -0.017292, -0.439781, -0.068842, -0.156596, -0.087962, 0.133881, 0.346776, 1.069202, -0.083627, 0.306342, 0.02874, -0.229291, -0.101676, -0.041103, 0.085227, -0.09975, -0.097108, -0.261344, 0.156312, -0.274085, 0.091067, 0.24038, -0.022298, -0.167525, 0.230612, -83e-4, -0.017951, 0.351839, -0.12395, -0.274236, -0.123934, -0.04105, 0.164837, 0.419187, 0.135319, -0.032801, 0.663886, -0.108542, 0.567955, 0.4417, -0.234256, 0.540466, 0.215579, -0.073301, 0.322074, -0.012916, 0.2574, 0.050501, -0.110404, -0.599027, 0.362306, -0.107498, -0.097277, 0.474356, -0.659195, -0.142296, 0.090837, -0.425117, 0.040534, -0.511006, -0.812789, -0.918164, -0.933437, 0.154925, 0.098879, 0.312433, 0.048707, 0.491085, 0.303679, 0.250683, 0.142692, 0.411509, 0.51896, -0.018097, 9895e-6, -6964e-6, -0.388461, 0.16793, -0.221923, -0.187953, -0.209031, -0.74988, -0.278011, 0.078537, -0.730953, 0.338635, 0.125185, 53e-6, 0.076496, -0.607129, -0.016087, -0.241833, -0.833044, -0.727836, -0.521138, -624e-6, -0.04284, -0.010311, -0.157061, 0.467509, -0.019022, 0.231094, -0.686728, -0.07758, 0.358978, -0.760923, -0.049827, -0.53041, -0.507532, 0.095487, 0.494867, 0.399074, -0.254394, -0.421884, 0.170547, 0.411698, -0.011253, -1.257632, 0.208995, -0.050932, 0.786117, -0.630881, -0.605688, -0.17376, -0.220391, -0.1331, -0.205903, 0.238901, -0.61271, 0.33849, 0.794677, -0.176663, 0.167322, 0.130079, -0.283063, -0.169232, -0.20257, 0.187007, 0.71984, -0.827468, 0.0487, 0.49356, 0.268682, -0.136626, -0.433186, -0.359956, -8444e-6, -0.15318, -0.238462, -0.132592, 0.261478, -0.184026, 0.510874, -0.539077, -0.933457, 0.121478, -0.345159, -0.173135, -828e-6, 0.116171, -0.672176, 0.580946, 1.066918, -0.813711, 0.300315, 0.043445, -0.394656, -0.103983, 0.196189, -0.078381, 0.022854, -0.074172, 0.152922, 3739e-6, -0.457963, -0.239084, 0.037356, 0.172733, 0.141501, -368e-6, -0.038528, 0.168804, 0.117424, -1.108053, -0.302319, 0.083108, 0.409867, -0.056441, 0.142618, 0.118212, 0.070561, -0.042656, 0.184055, 4897e-6, -0.383576, -0.124484, 0.354201, -0.030414, -0.305895, -0.146593, -0.117078, 0.205216, 0.238938, -0.07708, 0.045094, -0.104158, 0.01067, 0.07282, 0.048394, -0.084374, -0.136075, 0.083041, 0.152896, 0.131701, 0.115766, -0.037996, -0.82704, 0.085538, 8712e-6, 0.103493, -0.076992, -0.014134, 0.028813, 0.010433, 0.125959, -0.012475, 0.379117, 0.178086, -0.144421, 0.144048, 0.109405, 0.332913, 0.06824, 0.445418, 0.401854, 0.067068, 0.257815, 0.126207, -0.229261, -0.201063, 0.12095, 0.262454, 0.188124, -0.484402, -0.378632, -0.302918, 0.028095, 0.17718, 0.019517, 0.397202, -0.0955, 0.106574, -0.08365, -0.016197, 0.102492, 0.109305, -0.021739, 0.082295, -0.107127, -0.332116, 0.081663, 0.188825, 0.078277, 0.494149, 0.110537, 0.242147, 0.191683, -0.180446, 0.60646, 0.208838, 0.255836, 0.648714, 0.314165, 0.566303, -0.093359, -0.478773, 0.711308, 0.206512, 0.0234, 0.167603, 0.309928, 0.624363, 0.236945, 0.353785, -0.0519, 0.100556, 0.097524, 0.074954, 0.134724, 0.076018, 0.260651, 0.503468, -0.021426, 0.046699, -0.264663, -0.094325, 0.164445, 0.077029, 0.029834, 0.232964, -0.426551, -0.137166, 0.024885, 2311e-6, -0.205145, -0.025358, -0.314797, -0.186546, 0.366705, -0.172378, -0.413317, -0.289442, 0.146169, -0.041137, -0.056141, -0.300068, 0.069025, -0.089038, 0.052687, 0.049936, -0.405992, -4867e-6, 0.045106, 0.115489, -0.047922, -8985e-6, 0.254471, 0.761839, -0.248797, -0.172256, 0.180716, -0.209422, 0.201798, -0.011059, -0.085876, 0.094999, 0.223345, 0.160257, 0.585889, 0.379988, -0.025071, 0.369453, 0.352777, 0.487781, -0.161483, -0.017767, 0.034029, -0.145604, -0.047121, 0.224192, -0.250507, 0.017798, -0.387129, 0.035964, 0.158119, -0.259772, 0.41842, -0.055199, 0.161513, 0.070375, -0.569084, -0.039631, -0.302224, -0.261981, -0.829124, -0.626376, 0.065386, -0.303353, -0.2082, -0.03401, 0.373944, 0.362723, 0.481695, -0.280989, 0.116206, -0.435345, 0.222521, -0.234182, 0.164155, 0.328715, -0.031981, 0.041275, 0.185809, -0.353484, -0.040533, -0.227319, 0.061744, 0.257204, -0.191366, -1.658858, 0.023087, 0.42799, -0.49675, 0.121148, 0.06943, -0.070634, -0.08867, -1.355693, 0.233333, -0.220094, -0.035002, -0.055043, 0.463072, 0.461423, 0.391371, -0.063652, 0.882476, -0.309344, 0.829173, 0.065299, 0.438785, 0.632526, -0.28763, 0.018115, -0.154568, -1.816934, 0.319815, -1.316752, 0.03007, 0.336629, 0.315752, -0.632618, 0.215419, 0.417218, -0.188712, 0.225571, -0.424763, -0.351643, -0.135295, -0.03959, -0.129799, 0.038487, 0.023605, -0.111362, 0.03872, 0.240689, -0.402584, -0.031029, -0.115489, -0.334458, 0.242372, -0.358642, -0.084799, 0.145718, 0.031216, 0.212716, 0.176624, -0.077246, 0.127389, -0.18428, 0.248854, 0.246706, 0.103665, -0.157625, 0.142981, -0.102534, 0.080979, 0.211512, -0.388127, 0.147716, -0.226053, -0.370907, 0.027284, -0.225883, -0.342565, -0.046172, -0.171075, -0.049652, 0.330771, 0.165133, -0.154954, -0.069257, -5697e-6, -0.065395, 0.279558, -0.159498, -0.124669, -0.189425, -0.341385, -5175e-6, 0.230637, -0.176245, -0.30547, 0.119806, -0.368604, -0.058016, -0.064008, -0.751159, 726e-5, -0.120599, 0.095251, 0.998966, 0.312378, -0.127806, 0.261401, 0.019719, 0.777604, -0.331007, -0.011548, -0.042964, -0.130373, -0.157724, -0.308021, 0.49377, 0.212985, -0.573344, -0.306183, -0.344757, -0.372641, -0.087589, -0.198718, 0.021027, -0.038329, -0.32312, -0.070807, 0.097111, -0.216396, 0.193873, -0.373496, -0.143878, 6904e-6, 0.113117, 0.316893, -0.201377, -2005e-6, 514e-5, 0.220816, 0.129641, 0.651873, -0.104144, 0.525737, 0.895263, 0.380701, -0.424561, 0.362793, 0.479149, 0.083019, 3611e-6, -0.16586, 0.342335, -0.064723, -0.022359, 0.494382, -0.05823, -0.099998, 0.063691, -0.102085, 0.12968, 0.736038, -3655e-6, 0.173261, -2463e-6, -0.739847, 0.011506, 0.408394, 0.22735, -0.208538, 0.086255, -1.565947, -1.410313, 0.21745, 0.045369, 0.286853, -1.016681, -0.181243, -0.625034, 0.491299, 0.257989, -0.557092, -0.012071, 0.231591, 6515e-6, -0.180196, -0.066111, -0.019347, 8069e-6, 0.028062, -0.027828, 0.143058, 0.276325, 0.077549, -0.478838, 0.412667, 0.319538, -0.369054, 0.530738, 0.316513, 0.213206, 0.424175, -0.470668, 0.133425, 0.520675, 0.811432, -0.03832, -0.041707, 0.135543, 0.939699, 0.31142, -0.043039, -0.1147, 0.156204, 0.205746, -0.383512, 0.473355, 0.015062, 0.193511, 0.136516, -0.171229, 0.074358, -0.400915, 0.493509, -0.589943, 0.335242], "bias": [-0.501979, -0.289289, -0.688536, -0.301241, -0.594709, -0.137747, -0.482152, -0.245919, -0.060062, -0.045093, -0.423236, -0.341289, -0.878457, -0.642442, -0.542126, -0.735325, -0.535269, -0.154087, -0.298472, -0.043065, -0.691819, -0.842807, -1.071759, -1.016898, -1.050185, -1.132959, -0.260886, -1.150889, -0.334087, 0.515571, -0.326432, -1.053946], "activation": "relu" }, { "inputs": 32, "units": 16, "kernel": [-0.344369, 0.107247, -0.221642, 0.289784, 0.107164, -0.153165, 0.020585, 0.248249, 0.077016, 0.067089, 0.137758, 0.053034, 0.384785, 0.166618, -0.956783, -1.57088, 0.337035, -1.324024, -0.089291, -0.800837, -1.4206, -0.682056, 0.193572, 0.239017, 0.053466, 0.08017, -0.167467, 0.255374, 0.214147, -0.402619, 0.143779, 0.303106, -0.100477, -0.085065, 0.317914, -1.536321, -1.870557, -0.212125, -0.718069, 0.248084, 0.317607, -0.832606, -0.0299, 0.32089, 0.696137, -0.234932, 0.028361, 0.196334, 0.017045, -0.558142, 0.19705, 0.209233, 0.294599, 0.076067, 0.211804, -3189e-6, 0.190358, 0.454827, 0.35057, 0.042272, 0.058786, -0.715819, -0.683702, -0.389464, -739e-6, 0.072105, -0.152682, -0.736776, -0.787724, -0.215594, 0.313856, 0.461853, 0.664387, 0.0501, 0.327866, 0.782941, 0.183664, -0.161356, 0.297077, 0.25583, -0.177855, 0.109047, -0.422356, 0.03031, 0.170356, 0.362358, 0.212854, 0.208637, 0.165898, -0.624844, -0.075608, 0.16813, -0.012023, -0.440447, -0.758184, 0.240407, 0.154988, 0.101509, 0.290091, -1.502629, -1.161268, -0.883326, -1743e-6, -0.156959, -0.034538, -0.401861, 0.212789, -0.070211, 0.046524, -0.105756, -0.03099, -0.069549, 0.13091, -0.111028, -0.298009, -0.243489, -0.085631, -1.271517, 0.055234, 0.287753, 0.349645, -0.151348, 0.032695, 0.116687, 0.539167, -0.023774, 0.051974, 0.503626, -0.124218, -0.072672, -0.856532, 0.258773, 0.398276, -0.175134, 0.429101, -0.088025, -0.010877, 0.038007, -0.714263, 0.191042, 0.306359, 0.44236, -0.553302, -0.673095, -0.574496, 0.489788, -0.050364, -248e-6, 0.076006, 0.050998, 0.123191, -0.035329, -0.071811, -0.476907, 0.300419, 0.247832, 0.222623, -0.119085, -0.926354, -0.274249, 0.095872, 0.185941, -0.123642, 0.283555, 0.480938, 0.328749, 0.538694, 0.40992, 0.287545, 0.168951, 0.217994, 0.37699, 0.548098, -0.415398, -0.238781, 0.441337, 0.161011, -0.510912, 0.062124, -0.605016, -1.160633, -0.599942, 0.540927, 0.201763, 0.037438, 0.202319, 0.221635, -0.236488, 0.129368, 0.185854, -0.152155, 0.315719, 0.312833, 0.03961, 0.05264, 0.136476, -0.43983, 0.109865, -0.078051, -0.096044, -0.180149, 0.429648, -0.320912, -0.634741, 0.273283, 0.043325, 0.374183, -0.389811, -0.11144, -0.042204, -0.101816, 0.075481, -0.174869, -0.513226, -0.391836, -0.155456, 8704e-6, -0.641517, 0.065452, -0.064342, 0.028751, 0.288597, -1.21198, -0.211384, 0.410069, -0.588312, 0.062106, -0.105698, -0.616486, 0.47802, 0.212737, 0.017981, 0.014985, 0.140309, 0.010948, 0.149194, 0.013265, -0.037324, -0.773744, -0.596859, -0.112871, -6641e-6, -1.186411, 0.295424, 0.284651, 0.298463, 0.341486, 0.47355, 0.210674, 0.660352, -0.442166, 0.442609, 0.46088, -0.265535, 0.570653, -0.516231, 0.169837, 0.208309, -0.187002, -1.125098, -1.335351, -0.878052, 0.390303, 0.3199, 0.17246, -0.575229, -0.413581, 0.353903, 0.153184, -0.121048, 0.227339, 0.311716, 0.155891, -0.224998, 0.354603, -0.046661, 0.071788, 0.278298, 0.147385, 0.394366, 0.247061, -0.023996, 0.031828, -0.122257, 0.062365, -0.475737, -0.400401, -0.516523, -0.153572, 0.013354, 0.365526, 0.180267, 0.021655, -1.241232, 0.299563, -0.219635, -0.028349, -0.808473, -0.176476, 0.261981, 0.307691, -0.170405, -0.13021, 0.081105, -0.788087, 0.067272, -0.204331, -0.291064, -0.151288, -0.041256, -0.188343, -4253e-6, 0.206816, -0.632466, -0.113101, -0.099171, -0.575522, -0.312813, -0.907465, -0.555451, -0.490772, 0.592496, -0.612427, -0.338026, 0.28684, 0.828286, -0.100004, -0.272303, -0.028368, 0.045178, -0.238198, -0.290027, -0.074282, -0.665925, 0.291577, 0.24103, 0.101819, 0.029808, 0.203642, -0.352462, -1.233584, -0.309428, -0.015571, 0.266137, 0.564318, -0.207049, -1.09854, -0.371774, 0.356228, -0.283593, 0.280148, 0.120719, 0.031975, 0.332073, -0.298656, 0.587355, 0.544161, 0.293011, 0.25553, 0.265046, 0.366827, 0.840532, 1.023419, 0.387591, 0.170635, -0.097081, 0.426227, -1.242992, 0.360673, -0.056877, 0.446599, 0.413643, -0.095138, -0.406493, 0.106905, -0.524018, -0.055897, 0.23857, -0.428608, -0.494422, -0.396559, -0.250332, 0.094271, -0.34201, 0.1444, 0.092009, -0.028314, 0.33023, 0.266895, 0.647487, 0.040515, -0.256755, -0.224973, -0.023521, -0.374267, -1.317832, -0.565695, -0.176162, 0.129665, -0.404459, 0.298163, 0.651602, -0.430234, 0.531136, 0.539702, 0.2091, -0.496806, -0.062228, -0.306149, 0.535573, -0.367135, -0.727134, -1.250202, -0.04368, 0.440693, -1.464035, 0.120122, -0.298945, -0.86305, -0.06448, 0.346507, 0.150991, -0.029004, 0.129329, 0.366025, -0.184876, -0.310431, 0.068795, 274e-5, 0.127721, -0.826588, -0.811984, -0.06041, 0.043221, -0.124849, -0.708591, -1.070196, -0.29696, -0.278331, 0.50046, 0.2512, -0.380195, -0.980755, -0.690677, 0.106625, 0.116995, 0.474088, 0.382236, -0.265575, -0.053234, -1.012282, 0.452193, 0.307025, -0.131691, 0.377273, -0.172181, 0.247706, 0.126734, -0.349784, 0.08999, 0.298878, 0.055302, -0.398343, -1.104569, 0.091784, 0.178463, -0.921465, 0.360475, 0.175706, 0.415657, 0.402723, 0.476603, 0.388814, -0.079433, -0.140038, 0.389723, 0.527165, -0.035957, -0.837159, -0.888392, -0.761159, 0.361733, 0.201936, -0.868443, -1.230209, -1.388324, 0.067762, 0.342744, 0.17382, 0.086172, -0.117437, 0.088703, 0.147416, 0.114987, 0.16861, 0.208152, 0.023828, -0.393634, -0.034174, 0.053293, 0.212196, -0.865135, -0.329759, 0.523176, 0.338775, -0.885884, 0.395641, 0.192285, 0.080269, 0.286881, -0.777032, 0.299252], "bias": [0.274176, 0.165682, 0.220744, 0.042194, 0.093746, 0.320908, 0.164944, 0.124022, 0.178358, -0.324018, 0.107159, 0.174208, 0.123997, -0.339369, 0.517802, 0.18012], "activation": "relu" }, { "inputs": 16, "units": 1, "kernel": [0.385819, 0.259418, 0.494548, 0.536415, 0.387936, 0.608471, -0.309167, -0.180893, -0.16782, 0.337893, -0.353147, -0.285547, -0.25285, -0.045514, 1.146896, 0.786939], "bias": [-0.277707], "activation": "sigmoid" }] };

// slip-features.js
var nearestOther = (v, values, cap = 24) => {
  let best = cap;
  for (const u of values) {
    const d = Math.abs(u - v);
    if (d > 0.5 && d < best) best = d;
  }
  return best;
};
var shareCount = (v, values) => values.filter((u) => Math.abs(u - v) <= 0.5).length - 1;
var median2 = (xs) => {
  const s = [...xs].sort((a, b) => a - b);
  return s.length ? s[Math.floor(s.length / 2)] : 0;
};
function elementFeatures(report) {
  const s = report.scale;
  const els = report.nodes.filter((n) => n.kind === "element" && n.parent != null);
  const R = (n) => ({ l: n.rect.x / s, r: (n.rect.x + n.rect.w) / s, t: n.rect.y / s, b: (n.rect.y + n.rect.h) / s, c: (n.rect.x + n.rect.w / 2) / s });
  const boxes = els.map(R);
  const all = { l: boxes.map((b) => b.l), r: boxes.map((b) => b.r), t: boxes.map((b) => b.t), b: boxes.map((b) => b.b), c: boxes.map((b) => b.c) };
  const gapOf = new Map(report.gaps.map((g) => [g.between[1], g]));
  return els.map((n, i) => {
    const b = boxes[i];
    const parent = report.nodes[n.parent];
    const sibGaps = report.gaps.filter((g) => g.parent === n.parent).map((g) => g.size);
    const own = gapOf.get(n.id);
    const usual = median2(sibGaps);
    const inner = parent.content || parent.rect;
    const insets = parent.children.map((c) => (report.nodes[c].rect.x - inner.x) / s);
    const inset = (n.rect.x - inner.x) / s;
    const sibs = parent.children.map((c) => report.nodes[c]).filter((c) => c.id !== n.id);
    if (!sibs.length) sibs.push(n);
    const f = [
      nearestOther(b.l, all.l),
      nearestOther(b.r, all.r),
      nearestOther(b.t, all.t),
      nearestOther(b.b, all.b),
      nearestOther(b.c, all.c),
      Math.min(shareCount(b.l, all.l), 10),
      Math.min(shareCount(b.r, all.r), 10),
      Math.min(shareCount(b.t, all.t), 10),
      Math.min(shareCount(b.b, all.b), 10),
      own ? Math.min(Math.abs(own.size - usual), 24) : 0,
      own && usual ? Math.min(own.size / usual, 4) : 1,
      Math.min(parent.children.length, 20),
      Math.min(nearestOther(inset, insets), 24),
      Math.min(n.rect.w / s, 600) / 600,
      Math.min(n.rect.h / s, 200) / 200,
      // Against its own siblings: in a column, their usual left; in a row,
      // their usual middle and top — the line it is one of.
      Math.min(Math.abs(n.rect.x - median2(sibs.map((c) => c.rect.x))) / s, 24),
      Math.min(Math.abs(n.rect.y + n.rect.h / 2 - median2(sibs.map((c) => c.rect.y + c.rect.h / 2))) / s, 24),
      Math.min(Math.abs(n.rect.y - median2(sibs.map((c) => c.rect.y))) / s, 24),
      parent.flow === "row" ? 1 : 0
    ];
    return { id: n.id, rect: n.rect, f };
  });
}
function withFamilies(report, els, keyOf) {
  const node = new Map(report.nodes.map((n) => [n.id, n]));
  const families = /* @__PURE__ */ new Map();
  for (const e of els) {
    const k = keyOf(node.get(e.id), report);
    if (k == null) continue;
    e.key = k;
    families.set(k, [...families.get(k) || [], e]);
  }
  const near2 = (v, values, cap = 24) => values.reduce((best, u) => Math.abs(u - v) > 0.5 && Math.abs(u - v) < best ? Math.abs(u - v) : best, cap);
  const s = report.scale;
  return els.map((e) => {
    const fam = e.key != null ? (families.get(e.key) || []).filter((o) => o !== e) : [];
    if (!fam.length) return { ...e, f: [...e.f, 24, 24, 0, 0] };
    const r = e.rect;
    const left = near2(r.x / s, fam.map((o) => o.rect.x / s));
    const middle = near2((r.y + r.h / 2) / s, fam.map((o) => (o.rect.y + o.rect.h / 2) / s));
    const above = (o) => fam.filter((q) => q !== o && Math.abs(q.rect.x - o.rect.x) <= s && q.rect.y < o.rect.y).sort((a2, b) => b.rect.y - a2.rect.y)[0];
    const gaps = fam.map((o) => {
      const a2 = above(o);
      return a2 ? (o.rect.y - (a2.rect.y + a2.rect.h)) / s : null;
    }).filter((g) => g != null).sort((a2, b) => a2 - b);
    const usual = gaps.length ? gaps[Math.floor(gaps.length / 2)] : null;
    const a = above(e);
    const own = a ? (r.y - (a.rect.y + a.rect.h)) / s : null;
    const gapOff = own != null && usual != null ? Math.min(Math.abs(own - usual), 24) : 0;
    return { ...e, f: [...e.f, left, middle, gapOff, Math.min(fam.length, 20)] };
  });
}
var pixelKin = (n, report) => `${Math.round(n.rect.h / report.scale)}|${report.nodes[n.parent]?.background ?? ""}`;
var domKin = (n) => n.el ? `${n.el.tagName}.${n.el.classList[0] || ""}<${n.el.parentElement?.tagName || ""}` : null;
var allFeatures = (report) => withFamilies(report, elementFeatures(report), report.dom ? domKin : pixelKin);

// slip-run.js
function slipProbability(f, w = slip_weights_default) {
  let x = f.map((v, j) => (v - w.mean[j]) / (w.std[j] || 1));
  for (const layer of w.layers) {
    const y = new Array(layer.units).fill(0);
    for (let u = 0; u < layer.units; u++) {
      let z = layer.bias[u];
      for (let i = 0; i < layer.inputs; i++) z += x[i] * layer.kernel[i * layer.units + u];
      y[u] = layer.activation === "relu" ? Math.max(0, z) : layer.activation === "sigmoid" ? 1 / (1 + Math.exp(-z)) : z;
    }
    x = y;
  }
  return x[0];
}
var domFeatures = (report) => allFeatures(report);
function runSlips(report, { top = 10 } = {}) {
  const w = report.dom && slip_weights_dom_default.layers?.length ? slip_weights_dom_default : slip_weights_default;
  const els = allFeatures(report);
  const scored = els.map((e) => ({ id: e.id, rect: e.rect, p: +slipProbability(e.f, w).toFixed(3) }));
  const suspects = scored.filter((e) => e.p > w.threshold).sort((a, b) => b.p - a.p);
  return { elements: scored.length, suspects: suspects.slice(0, top), flagged: suspects.length, threshold: w.threshold, scored };
}
var visible = (el) => {
  const s = getComputedStyle(el);
  if (s.display === "none" || s.visibility === "hidden" || parseFloat(s.opacity) === 0) return false;
  const b = el.getBoundingClientRect();
  return b.width > 1 && b.height > 1 && b.bottom > 0 && b.top < innerHeight && b.right > 0 && b.left < innerWidth;
};
var whole = (el, b = el.getBoundingClientRect()) => {
  if (b.left < -0.5 || b.right > innerWidth + 0.5) return false;
  for (let a = el.parentElement; a && a !== document.documentElement; a = a.parentElement) {
    const o = getComputedStyle(a);
    if (o.overflowX === "visible" && o.overflowY === "visible") continue;
    const c = a.getBoundingClientRect();
    if (b.left < c.left - 0.5 || b.right > c.right + 0.5 || b.top < c.top - 0.5 || b.bottom > c.bottom + 0.5) return false;
  }
  return true;
};
var ATOMS = "img, svg, canvas, video, picture, input, select, textarea, button, [role=button], [role=checkbox], [role=switch], [role=slider]";
function textBox(el) {
  let l = Infinity, t = Infinity, r = -Infinity, b = -Infinity;
  for (const n of el.childNodes) {
    if (n.nodeType !== 3 || !n.textContent.trim()) continue;
    const range = document.createRange();
    range.selectNodeContents(n);
    const x = range.getBoundingClientRect();
    if (!x.width || !x.height) continue;
    l = Math.min(l, x.left);
    t = Math.min(t, x.top);
    r = Math.max(r, x.right);
    b = Math.max(b, x.bottom);
  }
  if (!(r > l)) return null;
  const s = getComputedStyle(el);
  if (s.overflowX !== "visible" || s.textOverflow === "ellipsis") {
    const box = el.getBoundingClientRect();
    l = Math.max(l, box.left);
    r = Math.min(r, box.right);
    t = Math.max(t, box.top);
    b = Math.min(b, box.bottom);
    if (!(r > l && b > t)) return null;
  }
  return { x: l, y: t, w: r - l, h: b - t };
}
function domReport(root = document.querySelector("#page, main, [role=main]") || document.body) {
  const nodes = [];
  const leaves = [];
  const walk = (el) => {
    if (!(el instanceof Element) || !visible(el) || el.closest('[aria-hidden="true"], [inert], [data-designer-eye]')) return;
    if (el.matches(ATOMS)) {
      const b = el.getBoundingClientRect();
      if (whole(el, b)) leaves.push({ el, rect: { x: b.left, y: b.top, w: b.width, h: b.height } });
      return;
    }
    const words = textBox(el);
    if (words && whole(el, { left: words.x, right: words.x + words.w, top: words.y, bottom: words.y + words.h })) leaves.push({ el, rect: words });
    for (const c of el.children) walk(c);
  };
  walk(root);
  const holds = /* @__PURE__ */ new Map();
  for (const leaf of leaves) for (let a = leaf.el.parentElement; a && a !== root.parentElement; a = a.parentElement) holds.set(a, (holds.get(a) || 0) + 1);
  const groupOf = (el) => {
    for (let a = el.parentElement; a && a !== root.parentElement; a = a.parentElement) if ((holds.get(a) || 0) >= 2) return a;
    return root;
  };
  const ids = /* @__PURE__ */ new Map();
  const nodeFor = (el) => {
    if (ids.has(el)) return ids.get(el);
    const b = el.getBoundingClientRect();
    const s = getComputedStyle(el);
    const pad = (k) => parseFloat(s[`padding${k}`]) || 0;
    const id = nodes.length;
    nodes.push({
      id,
      kind: "group",
      rect: { x: b.left, y: b.top, w: b.width, h: b.height },
      content: { x: b.left + pad("Left"), y: b.top + pad("Top"), w: b.width - pad("Left") - pad("Right"), h: b.height - pad("Top") - pad("Bottom") },
      children: [],
      parent: null,
      flow: null,
      rgb: [255, 255, 255]
    });
    ids.set(el, id);
    if (el !== root) {
      const up = nodeFor(groupOf(el));
      nodes[id].parent = up;
      nodes[up].children.push(id);
    }
    return id;
  };
  nodeFor(root);
  for (const leaf of leaves) {
    const up = nodeFor(groupOf(leaf.el));
    const id = nodes.length;
    nodes.push({ id, kind: "element", rect: leaf.rect, children: [], parent: up, el: leaf.el, rgb: [255, 255, 255] });
    nodes[up].children.push(id);
  }
  const gaps = [];
  for (const n of nodes) {
    if (n.children.length < 2) continue;
    const kids = n.children.map((c) => nodes[c]);
    const stacked = [...kids].sort((a, b) => a.rect.y - b.rect.y).every((k, i, arr) => i === 0 || k.rect.y >= arr[i - 1].rect.y + arr[i - 1].rect.h - 1);
    n.flow = stacked ? "column" : "row";
    n.children.sort((a, b) => stacked ? nodes[a].rect.y - nodes[b].rect.y : nodes[a].rect.x - nodes[b].rect.x);
    for (let i = 1; i < n.children.length; i++) {
      const a = nodes[n.children[i - 1]].rect, b = nodes[n.children[i]].rect;
      const size = stacked ? b.y - (a.y + a.h) : b.x - (a.x + a.w);
      if (size >= 0) gaps.push({ parent: n.id, between: [n.children[i - 1], n.children[i]], flow: n.flow, size: Math.round(size * 10) / 10 });
    }
  }
  return { dom: true, scale: 1, width: innerWidth, height: innerHeight, nodes, gaps, lines: [], findings: [], weight: [0, 0] };
}
function domSlips(root, { top = 10 } = {}) {
  const report = domReport(root);
  const r = runSlips(report, { top });
  const top5 = [...r.scored].sort((a, b) => b.p - a.p).slice(0, 5);
  const badness = top5.length ? top5.reduce((t, e) => t + e.p, 0) / top5.length : 0;
  const clean = slip_weights_dom_default.clean || [];
  const worse = clean.length ? clean.filter((v) => v >= badness).length / clean.length : 1 - badness;
  const score = Math.round(100 * worse);
  return { score, elements: r.elements, flagged: r.flagged, suspects: r.suspects.map((s) => ({ ...s, el: report.nodes[s.id].el })) };
}
function slipDamage({ seed = 1, amount = 0.15, root } = {}) {
  const report = domReport(root);
  let s = seed >>> 0;
  const rnd = () => (s = s * 1664525 + 1013904223 >>> 0) / 4294967296;
  const moved = [], saved = [];
  for (const n of report.nodes) {
    if (n.kind !== "element" || !n.el || rnd() > amount) continue;
    const step = (2 + rnd() * 6) * (rnd() < 0.5 ? -1 : 1);
    saved.push([n.el, n.el.getAttribute("style")]);
    n.el.style.setProperty("translate", rnd() < 0.5 ? `${step}px 0` : `0 ${step}px`, "important");
    moved.push(n.el);
  }
  return { moved, undo: () => saved.reverse().forEach(([el, st]) => st === null ? el.removeAttribute("style") : el.setAttribute("style", st)) };
}

// learn.js
var onScreen2 = (el) => {
  const b = el.getBoundingClientRect();
  return b.width > 1 && b.height > 1 && b.bottom > 0 && b.top < innerHeight && b.right > 0 && b.left < innerWidth;
};
var spread2 = (values, step) => {
  const entries = Object.entries(values || {}).map(([v, at]) => [+v, at.length]);
  const total = entries.reduce((s, [, n]) => s + n, 0) || 1;
  const distinct = entries.length;
  const off = entries.filter(([v]) => v > 2 && v % step).reduce((s, [, n]) => s + n, 0) / total;
  const sorted = entries.sort((a, b) => b[1] - a[1]);
  let near2 = 0;
  sorted.forEach(([v, n], i) => {
    if (sorted.slice(0, i).some(([u]) => Math.abs(u - v) > 0 && Math.abs(u - v) <= 2)) near2 += n;
  });
  return { distinct, off, near: near2 / total };
};
function features(root = pageRoot()) {
  const c = census(root);
  for (const kind of Object.keys(c)) for (const v of Object.keys(c[kind])) if (!c[kind][v].length) delete c[kind][v];
  const q = quality(root, { json: true });
  const lines = alignment(root, { json: true });
  const pad = spread2(c.padding, 4), gap = spread2(c.gap, 4), font = spread2(c.font, 1), height = spread2(c.height, 4), radius = spread2(c.radius, 2);
  const contrast2 = contrastCheck(root), type = typeCheck(root), hier = hierarchyCheck(root), colour = colourCheck(root);
  const texts = [...root.querySelectorAll("*")].filter((el) => onScreen2(el) && [...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim())).length || 1;
  const why = (k, word) => q.why.filter(([kk, w]) => kk === k && w.includes(word)).map(([, w]) => parseFloat(w) || 1)[0] || 0;
  return {
    uncluttered: q.uncluttered / 100,
    balanced: q.balanced / 100,
    spaced: q.spaced / 100,
    harmonious: q.harmonious / 100,
    padding_sizes: Math.min(pad.distinct, 30) / 30,
    padding_off_grid: pad.off,
    padding_near: pad.near,
    gap_sizes: Math.min(gap.distinct, 30) / 30,
    gap_off_grid: gap.off,
    gap_near: gap.near,
    font_sizes: Math.min(font.distinct, 20) / 20,
    font_near: font.near,
    height_near: height.near,
    radius_sizes: Math.min(radius.distinct, 12) / 12,
    left_edges: Math.min(why("uncluttered", "left edges"), 60) / 60,
    just_off: Math.min(why("uncluttered", "just off"), 30) / 30,
    out_of_line: Math.min(lines.length, 40) / 40,
    low_contrast: Math.min(contrast2.length / texts, 1),
    type_issues: Math.min(type.length, 10) / 10,
    hierarchy_issues: Math.min(hier.length, 10) / 10,
    colour_issues: colour.length
  };
}
var random = (seed) => () => (seed = seed * 1664525 + 1013904223 >>> 0) / 4294967296;
function damage({ seed = 1, amount = 0.3, root = pageRoot() } = {}) {
  const rnd = random(seed);
  const pick = (n) => Math.floor(rnd() * n);
  const changed = [];
  const set = (el, prop, value) => {
    changed.push([el, el.getAttribute("style")]);
    el.style.setProperty(prop, value, "important");
  };
  const all = [...root.querySelectorAll("*")].filter((el) => el instanceof HTMLElement && onScreen2(el) && !el.closest("svg"));
  for (const el of all) {
    if (rnd() > amount) continue;
    const s = getComputedStyle(el);
    const nudge = () => (1 + pick(6)) * (rnd() < 0.5 ? -1 : 1);
    switch (pick(6)) {
      case 0: {
        const side = ["top", "right", "bottom", "left"][pick(4)];
        set(el, `padding-${side}`, `${Math.max(0, parseFloat(s[`padding-${side}`] ?? s.getPropertyValue(`padding-${side}`)) + nudge())}px`);
        break;
      }
      case 1:
        set(el, `margin-${rnd() < 0.5 ? "top" : "bottom"}`, `${nudge()}px`);
        break;
      case 2:
        if ([...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim())) set(el, "font-size", `${Math.max(9, parseFloat(s.fontSize) + (1 + pick(3)) * (rnd() < 0.5 ? -1 : 1))}px`);
        break;
      case 3:
        set(el, "translate", `${nudge()}px 0`);
        if (s.position === "static") set(el, "position", "relative");
        break;
      case 4:
        if ([...el.childNodes].some((n) => n.nodeType === 3 && n.textContent.trim())) set(el, "opacity", String(0.45 + rnd() * 0.3));
        break;
      case 5:
        if (parseFloat(s.borderTopWidth) || s.backgroundColor !== "rgba(0, 0, 0, 0)") set(el, "border-radius", `${pick(20)}px`);
        else if (rnd() < 0.3) set(el, "color", `hsl(${pick(360)} 70% 45%)`);
        break;
    }
  }
  return { changed: changed.length, undo: () => changed.reverse().forEach(([el, st]) => st === null ? el.removeAttribute("style") : el.setAttribute("style", st)) };
}
function designScore(root = pageRoot(), { json = false } = {}) {
  const r = domSlips(root, { top: 5 });
  if (json) return { score: r.score, elements: r.elements, flagged: r.flagged, drivers: r.suspects.map((s) => [s.el, s.p]) };
  const name = (el) => `${el.tagName.toLowerCase()} \u201C${(el.textContent || "").trim().slice(0, 28)}\u201D`;
  const head = r.flagged ? `set with care: ${r.score}/100 \u2014 ${r.flagged} of ${r.elements} elements look off their line` : `set with care: ${r.score}/100 \u2014 nothing looks off its line; its closest calls are closer than on ${100 - r.score}% of well-set screens`;
  return [
    head,
    ...r.suspects.map((s) => `  ${name(s.el)} at ${Math.round(s.rect.x)},${Math.round(s.rect.y)} \u2014 ${Math.round(s.p * 100)}%`)
  ].join("\n");
}

// panel.js
var host = null;
function panel(target) {
  if (host) {
    host.remove();
    host = null;
    return "closed";
  }
  const root = (typeof target === "string" ? document.querySelector(target) : target) ?? pageRoot();
  host = document.createElement("div");
  host.setAttribute("data-designer-eye", "");
  host.style.cssText = "position:fixed;z-index:2147483647;right:16px;bottom:16px;width:min(380px,calc(100vw - 32px))";
  const shadow = host.attachShadow({ mode: "open" });
  shadow.innerHTML = `
    <style>
      :host { all: initial; }
      .box { font: 13px/1.45 system-ui, sans-serif; color: #1b1b1b; background: #fff; border: 1px solid #d9d9d9;
        border-radius: 12px; box-shadow: 0 8px 28px rgba(0,0,0,.16); max-height: min(70vh, 560px); display: flex; flex-direction: column; overflow: hidden; }
      @media (prefers-color-scheme: dark) { .box { color: #eee; background: #1c1c1c; border-color: #333; } .item:hover { background: #2a2a2a; } }
      header { display: flex; align-items: center; gap: 8px; padding: 10px 12px; border-bottom: 1px solid rgba(128,128,128,.25); }
      header b { flex: 1; font-size: 13px; }
      button { font: inherit; border: 1px solid rgba(128,128,128,.4); background: transparent; color: inherit; border-radius: 6px; height: 28px; padding: 0 10px; cursor: default; }
      button[aria-pressed=true] { background: #1b1b1b; color: #fff; }
      ol { list-style: none; margin: 0; padding: 4px; overflow: auto; }
      .item { display: grid; grid-template-columns: 52px 1fr; gap: 8px; padding: 6px 8px; border-radius: 6px; }
      .item:hover { background: #f3f3f3; }
      .sev { font-size: 11px; font-weight: 600; text-transform: uppercase; letter-spacing: .03em; padding-top: 1px; }
      .s3 { color: #c62828; } .s2 { color: #b26a00; } .s1 { color: #6b6b6b; }
      .check { color: #6b6b6b; font-size: 11px; }
      .none { padding: 16px; color: #6b6b6b; }
    </style>
    <div class="box" role="dialog" aria-label="Design review">
      <header><b>Design review</b><span class="count"></span><button class="try" aria-pressed="false">Try fixes</button><button class="close" aria-label="Close">\xD7</button></header>
      <ol></ol>
    </div>`;
  document.documentElement.append(host);
  const list = shadow.querySelector("ol");
  const outline = document.createElement("div");
  outline.style.cssText = "position:fixed;z-index:2147483646;pointer-events:none;border:2px solid #ff3d00;border-radius:4px;display:none";
  document.documentElement.append(outline);
  let undo = null;
  const draw = () => {
    host.style.display = "none";
    const found = review(root, { json: true, keepElements: true });
    host.style.display = "";
    shadow.querySelector(".count").textContent = found.length ? `${found.length}` : "";
    list.replaceChildren(...found.length ? found.map((f) => {
      const li = document.createElement("li");
      li.className = "item";
      li.innerHTML = `<span class="sev s${f.severity}">${{ 3: "must", 2: "should", 1: "could" }[f.severity]}</span><span><span class="check">${f.check}</span><br></span>`;
      li.lastChild.append(f.text);
      if (f.el) {
        li.addEventListener("mouseenter", () => {
          const b = f.el.getBoundingClientRect();
          Object.assign(outline.style, { display: "block", left: `${b.left - 3}px`, top: `${b.top - 3}px`, width: `${b.width + 6}px`, height: `${b.height + 6}px` });
        });
        li.addEventListener("mouseleave", () => outline.style.display = "none");
        li.addEventListener("click", () => f.el.scrollIntoView({ block: "center", behavior: "smooth" }));
      }
      return li;
    }) : [Object.assign(document.createElement("li"), { className: "none", textContent: "Nothing a designer would change." })]);
  };
  shadow.querySelector(".try").addEventListener("click", (e) => {
    const on = e.currentTarget.getAttribute("aria-pressed") !== "true";
    e.currentTarget.setAttribute("aria-pressed", String(on));
    if (on) {
      host.style.display = "none";
      const list2 = fixes(root);
      const saved = list2.map((f) => [f.el, f.el.getAttribute("style")]);
      for (const f of list2) f.el.style.setProperty(f.prop, f.value, "important");
      host.style.display = "";
      undo = () => saved.reverse().forEach(([el, st]) => st === null ? el.removeAttribute("style") : el.setAttribute("style", st));
    } else {
      undo?.();
      undo = null;
    }
    draw();
  });
  shadow.querySelector(".close").addEventListener("click", () => {
    undo?.();
    outline.remove();
    panel();
  });
  draw();
  return "open";
}

// taste-weights.js
var taste_weights_default = { "names": ["macro.balance_x", "macro.balance_y", "macro.left_right", "macro.asymmetry", "macro.negative_space", "macro.margin_empty", "macro.largest_empty", "macro.thirds_lines", "macro.thirds_points", "macro.focus_from_thirds", "macro.focus_from_top_left", "macro.focus_height", "macro.focal_rivals", "macro.dominance", "macro.grid_columns", "macro.grid_concentration", "macro.rhythm_irregular", "macro.sections", "macro.density_swing", "macro.type_contrast", "macro.text_lines", "macro.quadtree", "macro.edge_density", "macro.colours", "macro.colourfulness", "macro.dark", "palette.ground_light", "palette.ground_share", "palette.ground_saturated", "palette.chromatic_share", "palette.hue_families", "palette.scheme_mono", "palette.scheme_analogous", "palette.scheme_complementary", "palette.scheme_many", "palette.accent_saturation", "palette.accent_share", "palette.contrast", "palette.palette_size", "palette.gradient", "palette.flat_fill", "geometry.blocks", "geometry.shared_left", "geometry.shared_any", "geometry.centred", "geometry.near_miss", "geometry.gap_regular", "geometry.gap_sizes", "geometry.height_levels", "geometry.text_scale", "geometry.columns", "styling.disharmony", "styling.muddy", "styling.coloured", "styling.tones", "styling.faint_text", "styling.type_weight", "styling.weight_mix", "category.web"], "mean": [0.064103, 0.053402, 0.106349, 0.343552, 0.35285, 0.508235, 0.082874, 0.533422, 0.477415, 0.368692, 0.498639, 0.46749, 0.974883, 0.369318, 0.18722, 0.508067, 0.326206, 0.08889, 0.354122, 0.717564, 0.314678, 0.866052, 0.254976, 0.460132, 0.356442, 0.236108, 0.750131, 0.397589, 0.260351, 0.218954, 0.210671, 0.5153, 0.044675, 0.093761, 0.016063, 0.606572, 0.118786, 0.582403, 0.732493, 0.233719, 0.613582, 0.460053, 0.333308, 0.504221, 0.223507, 0.042877, 0.475419, 0.407373, 0.682818, 0.017522, 0.540967, 0.01153, 0.117329, 0.361022, 0.556163, 0.442747, 0.45838, 0.374807, 0.559105], "std": [0.070878, 0.042636, 0.117886, 0.134661, 0.184753, 0.280504, 0.074541, 0.051973, 0.104977, 0.153019, 0.164365, 0.225663, 0.099107, 0.219347, 0.137354, 0.1207, 0.244867, 0.121317, 0.163755, 0.242845, 0.118687, 0.176124, 0.106617, 0.285038, 0.225357, 0.33389, 0.328174, 0.108982, 0.292237, 0.229189, 0.146902, 0.457981, 0.190958, 0.274085, 0.117509, 0.259173, 0.073307, 0.218275, 0.122089, 0.095702, 0.141246, 0.251249, 0.182762, 0.197855, 0.14889, 0.034209, 0.24228, 0.291117, 0.171308, 4916e-6, 0.331016, 0.023113, 0.156067, 0.25365, 0.232108, 0.209442, 0.083026, 0.119847, 0.496494], "w": [0.01584, 0.23996, 358e-5, 0.13189, 0.01219, -0.11339, -0.22347, 0.12611, -0.09456, 0.04694, 0.15863, -0.12243, -0.09762, 0.17999, 0.12001, 0.11343, 0.22686, -0.07776, -0.33032, 15e-4, -0.218, -0.25956, -0.05245, 0.05528, 677e-5, 0.12049, 0.15463, 0.06507, -0.03003, -77e-4, 0.25949, -0.13365, -0.10497, -0.26047, -0.19921, -0.04477, 0.09668, -0.15817, 0.14307, -0.48536, 0.02323, -314e-5, 0.41171, 0.10705, 0.06781, -0.07826, 0.04235, -0.20102, -0.41884, 0.24509, -0.04943, 0.17585, 0.22011, -0.27253, -0.20142, 0.50873, 0.09239, -0.15063, 0.30659], "b": 0.26304, "yours": [0.0172, 0.018, 0.0234, 0.0261, 0.0261, 0.0321, 0.0328, 0.0335, 0.0352, 0.0361, 0.0373, 0.0392, 0.0404, 0.0443, 0.0465, 0.0477, 0.051, 0.0519, 0.0519, 0.0526, 0.0571, 0.058, 0.0608, 0.0609, 0.0616, 0.0634, 0.0677, 0.0679, 0.0696, 0.0703, 0.071, 0.0718, 0.0719, 0.0721, 0.0734, 0.0737, 0.0749, 0.075, 0.0752, 0.076, 0.0763, 0.0779, 0.0793, 0.08, 0.0816, 0.0826, 0.0827, 0.0854, 0.0866, 0.0886, 0.0901, 0.0908, 0.0913, 0.0923, 0.0934, 0.0937, 0.0938, 0.0946, 0.0955, 0.0955, 0.0998, 0.101, 0.1023, 0.1026, 0.1052, 0.1064, 0.1079, 0.11, 0.1115, 0.1121, 0.1157, 0.1164, 0.1175, 0.1181, 0.1192, 0.1198, 0.1218, 0.1222, 0.1232, 0.1237, 0.1244, 0.1268, 0.1278, 0.1284, 0.1323, 0.1332, 0.1334, 0.1346, 0.1348, 0.135, 0.1353, 0.1359, 0.1366, 0.1387, 0.1404, 0.142, 0.1421, 0.1422, 0.1439, 0.147, 0.1486, 0.1504, 0.1516, 0.1518, 0.1521, 0.1525, 0.1532, 0.1561, 0.1586, 0.1586, 0.1601, 0.1604, 0.1635, 0.1639, 0.1645, 0.166, 0.1678, 0.1678, 0.169, 0.1736, 0.1737, 0.1742, 0.1758, 0.1766, 0.1779, 0.1779, 0.1781, 0.1782, 0.1782, 0.18, 0.1801, 0.1805, 0.1806, 0.1807, 0.1807, 0.1823, 0.1823, 0.1861, 0.1881, 0.1885, 0.1912, 0.1935, 0.1943, 0.1944, 0.1944, 0.1951, 0.1981, 0.1989, 0.1992, 0.2018, 0.2019, 0.2031, 0.2033, 0.2036, 0.2063, 0.2065, 0.2067, 0.2082, 0.2086, 0.2093, 0.2101, 0.2101, 0.2106, 0.2121, 0.2129, 0.213, 0.213, 0.2132, 0.2135, 0.2141, 0.2144, 0.2166, 0.2181, 0.2205, 0.2206, 0.2209, 0.2236, 0.2238, 0.224, 0.2243, 0.2248, 0.2267, 0.2283, 0.2285, 0.2286, 0.2294, 0.2295, 0.2307, 0.2321, 0.2323, 0.2323, 0.2327, 0.2339, 0.2359, 0.2361, 0.2362, 0.2379, 0.2383, 0.2396, 0.2403, 0.2404, 0.2406, 0.2418, 0.2441, 0.2444, 0.2449, 0.2461, 0.2463, 0.2465, 0.2467, 0.2476, 0.2486, 0.2491, 0.2494, 0.2504, 0.2509, 0.2513, 0.2527, 0.253, 0.253, 0.2543, 0.2545, 0.2552, 0.2558, 0.2565, 0.2568, 0.2572, 0.258, 0.2585, 0.2587, 0.2589, 0.2592, 0.2598, 0.2598, 0.2617, 0.2618, 0.2628, 0.2636, 0.2641, 0.2652, 0.2657, 0.2658, 0.2671, 0.2677, 0.2678, 0.2682, 0.2705, 0.2705, 0.2707, 0.2707, 0.2708, 0.2727, 0.2729, 0.2748, 0.2752, 0.2757, 0.2762, 0.2767, 0.2775, 0.2783, 0.2793, 0.2794, 0.28, 0.2805, 0.2814, 0.2816, 0.2827, 0.283, 0.2831, 0.2835, 0.2836, 0.2854, 0.2873, 0.2888, 0.2906, 0.2925, 0.2939, 0.2941, 0.2958, 0.2971, 0.298, 0.298, 0.2981, 0.2989, 0.2998, 0.3003, 0.3007, 0.3012, 0.3036, 0.304, 0.3057, 0.3069, 0.3072, 0.3073, 0.3073, 0.3083, 0.3083, 0.3086, 0.309, 0.309, 0.3101, 0.3106, 0.3107, 0.3129, 0.3129, 0.3132, 0.3138, 0.3145, 0.3146, 0.3151, 0.3151, 0.3165, 0.3166, 0.3176, 0.3177, 0.3182, 0.319, 0.3196, 0.3202, 0.3203, 0.3205, 0.3211, 0.3221, 0.3224, 0.3226, 0.3229, 0.3236, 0.324, 0.324, 0.3243, 0.3254, 0.326, 0.3303, 0.332, 0.3321, 0.3324, 0.3328, 0.3336, 0.3348, 0.3352, 0.3373, 0.339, 0.3414, 0.3431, 0.3439, 0.3441, 0.3443, 0.3444, 0.3448, 0.3455, 0.3459, 0.3461, 0.3465, 0.3465, 0.3485, 0.3489, 0.3491, 0.3498, 0.3506, 0.3522, 0.3528, 0.3533, 0.3541, 0.3562, 0.3566, 0.3571, 0.3575, 0.3578, 0.3587, 0.3587, 0.3587, 0.3599, 0.3609, 0.362, 0.3623, 0.366, 0.3666, 0.3668, 0.3677, 0.3698, 0.3709, 0.3719, 0.3725, 0.3729, 0.373, 0.3733, 0.3741, 0.3756, 0.3763, 0.3765, 0.3776, 0.3778, 0.3784, 0.3793, 0.3796, 0.3803, 0.3806, 0.3822, 0.3826, 0.3831, 0.3839, 0.3842, 0.3844, 0.3845, 0.3846, 0.3868, 0.3881, 0.389, 0.3896, 0.3899, 0.39, 0.3906, 0.3913, 0.3914, 0.3914, 0.3919, 0.3928, 0.3932, 0.3935, 0.3935, 0.3954, 0.3956, 0.3956, 0.3963, 0.3975, 0.3979, 0.3989, 0.3992, 0.4009, 0.4017, 0.4024, 0.4025, 0.4026, 0.4033, 0.404, 0.4043, 0.405, 0.4053, 0.4061, 0.4065, 0.4067, 0.4071, 0.4074, 0.4081, 0.4085, 0.4089, 0.4089, 0.4089, 0.4091, 0.4095, 0.4097, 0.4105, 0.4107, 0.4108, 0.411, 0.4127, 0.4128, 0.4147, 0.4152, 0.4167, 0.4169, 0.4172, 0.4183, 0.4193, 0.4199, 0.4201, 0.4202, 0.4212, 0.4218, 0.4223, 0.4234, 0.4237, 0.4239, 0.4239, 0.4242, 0.4248, 0.4248, 0.4252, 0.4252, 0.4255, 0.4255, 0.4264, 0.4271, 0.4271, 0.4272, 0.4273, 0.4279, 0.4287, 0.429, 0.4292, 0.4295, 0.4296, 0.4298, 0.4299, 0.4305, 0.4306, 0.4315, 0.4322, 0.4325, 0.4334, 0.4374, 0.4376, 0.4388, 0.4395, 0.4402, 0.4415, 0.4422, 0.4423, 0.4424, 0.4426, 0.4432, 0.4443, 0.4452, 0.446, 0.4469, 0.4472, 0.4472, 0.4472, 0.4476, 0.4476, 0.4484, 0.4491, 0.4494, 0.4495, 0.4499, 0.4507, 0.451, 0.4511, 0.4516, 0.452, 0.4527, 0.4536, 0.4549, 0.4574, 0.4588, 0.4589, 0.4597, 0.4601, 0.4606, 0.4607, 0.4609, 0.4611, 0.4612, 0.4615, 0.4619, 0.4621, 0.4622, 0.4623, 0.4631, 0.4637, 0.4639, 0.4639, 0.4643, 0.4645, 0.4647, 0.4649, 0.4649, 0.465, 0.4652, 0.4656, 0.4665, 0.467, 0.4672, 0.4682, 0.4686, 0.4687, 0.4693, 0.4709, 0.471, 0.4727, 0.473, 0.4735, 0.4747, 0.4748, 0.4759, 0.478, 0.4783, 0.4783, 0.4785, 0.4791, 0.4795, 0.4795, 0.4807, 0.4808, 0.4819, 0.482, 0.4823, 0.4832, 0.4833, 0.4839, 0.4839, 0.4841, 0.4846, 0.4846, 0.4849, 0.485, 0.485, 0.4868, 0.4875, 0.4888, 0.4893, 0.4893, 0.4906, 0.4907, 0.491, 0.4914, 0.4923, 0.4947, 0.4956, 0.4963, 0.4964, 0.4966, 0.4979, 0.4983, 0.4991, 0.5002, 0.5011, 0.5018, 0.5031, 0.5032, 0.5032, 0.5038, 0.5043, 0.5044, 0.5047, 0.5048, 0.505, 0.5051, 0.5052, 0.5057, 0.5057, 0.5064, 0.5065, 0.5067, 0.507, 0.5072, 0.5077, 0.508, 0.5085, 0.5087, 0.5091, 0.5091, 0.5093, 0.5096, 0.5125, 0.5129, 0.5138, 0.5144, 0.5144, 0.5147, 0.515, 0.5151, 0.5152, 0.5171, 0.5171, 0.5177, 0.5178, 0.5181, 0.5182, 0.5183, 0.5193, 0.5194, 0.5195, 0.5205, 0.5206, 0.5231, 0.5233, 0.5234, 0.5241, 0.5245, 0.5253, 0.5268, 0.5275, 0.5278, 0.5279, 0.5287, 0.5288, 0.5288, 0.5293, 0.5317, 0.5321, 0.5327, 0.5334, 0.534, 0.5342, 0.5346, 0.5354, 0.5354, 0.5358, 0.5362, 0.5365, 0.5366, 0.5369, 0.5369, 0.5385, 0.5399, 0.5414, 0.5422, 0.5424, 0.5424, 0.543, 0.5432, 0.5433, 0.5442, 0.5443, 0.5444, 0.5446, 0.5448, 0.5452, 0.5462, 0.5466, 0.5469, 0.5469, 0.5474, 0.5494, 0.55, 0.5514, 0.5517, 0.5522, 0.5524, 0.5532, 0.5537, 0.5548, 0.5549, 0.5558, 0.5559, 0.556, 0.5569, 0.558, 0.5584, 0.5584, 0.5592, 0.56, 0.562, 0.5625, 0.5625, 0.5628, 0.5632, 0.5632, 0.5645, 0.5648, 0.5651, 0.5653, 0.5656, 0.5669, 0.567, 0.5687, 0.5703, 0.5705, 0.5711, 0.5737, 0.5737, 0.5744, 0.5749, 0.5751, 0.5751, 0.5763, 0.5764, 0.5765, 0.5767, 0.5773, 0.5777, 0.5777, 0.578, 0.578, 0.5787, 0.5792, 0.5799, 0.5802, 0.5811, 0.5822, 0.5822, 0.5829, 0.5831, 0.5838, 0.584, 0.5852, 0.5852, 0.5857, 0.5859, 0.5869, 0.5873, 0.5874, 0.5876, 0.5877, 0.5879, 0.5883, 0.59, 0.5902, 0.5904, 0.5904, 0.5909, 0.5912, 0.5928, 0.593, 0.5936, 0.5937, 0.5938, 0.5938, 0.5951, 0.5958, 0.5963, 0.5965, 0.5977, 0.5981, 0.5985, 0.599, 0.5991, 0.5995, 0.6, 0.6002, 0.6004, 0.601, 0.6011, 0.6031, 0.6043, 0.6044, 0.6048, 0.606, 0.6062, 0.6075, 0.6075, 0.6082, 0.6093, 0.6095, 0.6102, 0.6107, 0.6108, 0.6119, 0.6123, 0.6128, 0.6139, 0.614, 0.6147, 0.6149, 0.6156, 0.6158, 0.6159, 0.6159, 0.616, 0.6162, 0.6163, 0.6167, 0.617, 0.6177, 0.6184, 0.6188, 0.6191, 0.6203, 0.6218, 0.6219, 0.6221, 0.6221, 0.6222, 0.6231, 0.6238, 0.624, 0.6245, 0.6251, 0.6251, 0.6252, 0.6255, 0.627, 0.6271, 0.6275, 0.6278, 0.6287, 0.6288, 0.6296, 0.63, 0.6307, 0.6308, 0.631, 0.6311, 0.6311, 0.6313, 0.6316, 0.6334, 0.6336, 0.6338, 0.6345, 0.635, 0.6352, 0.636, 0.6365, 0.6365, 0.6371, 0.6376, 0.6381, 0.6385, 0.6389, 0.6393, 0.6394, 0.6394, 0.64, 0.6403, 0.6405, 0.6406, 0.6411, 0.6414, 0.6415, 0.6418, 0.6423, 0.6447, 0.6458, 0.646, 0.6464, 0.6467, 0.6475, 0.6484, 0.6497, 0.6498, 0.65, 0.6503, 0.6506, 0.6508, 0.6518, 0.6518, 0.652, 0.6521, 0.6532, 0.6533, 0.6539, 0.6544, 0.6546, 0.6558, 0.6558, 0.6559, 0.6561, 0.6564, 0.6565, 0.657, 0.6577, 0.6587, 0.6596, 0.66, 0.6604, 0.6606, 0.6606, 0.661, 0.6616, 0.6647, 0.6655, 0.6656, 0.6656, 0.6668, 0.6668, 0.6668, 0.667, 0.667, 0.6703, 0.6704, 0.673, 0.6731, 0.6732, 0.6736, 0.6739, 0.674, 0.6741, 0.6744, 0.675, 0.6756, 0.6768, 0.6769, 0.677, 0.6774, 0.6781, 0.6787, 0.6797, 0.6806, 0.6806, 0.6818, 0.6818, 0.6819, 0.6822, 0.6825, 0.683, 0.6831, 0.6833, 0.6833, 0.6834, 0.6837, 0.6839, 0.6843, 0.6843, 0.6846, 0.6849, 0.685, 0.6851, 0.6852, 0.686, 0.6862, 0.6865, 0.6866, 0.6871, 0.6873, 0.6878, 0.6879, 0.688, 0.688, 0.6884, 0.6885, 0.6889, 0.69, 0.6902, 0.6907, 0.6908, 0.6914, 0.6939, 0.694, 0.694, 0.6943, 0.698, 0.6984, 0.6993, 0.6994, 0.7, 0.7005, 0.7009, 0.7009, 0.7011, 0.7016, 0.7023, 0.7045, 0.7051, 0.7053, 0.706, 0.7061, 0.707, 0.7072, 0.7082, 0.7083, 0.7085, 0.7094, 0.7099, 0.71, 0.7105, 0.7109, 0.711, 0.7112, 0.7114, 0.7122, 0.7134, 0.7136, 0.7139, 0.7143, 0.7147, 0.7149, 0.7155, 0.7159, 0.7159, 0.7169, 0.7183, 0.7187, 0.7192, 0.7197, 0.7199, 0.7202, 0.7224, 0.7225, 0.7234, 0.7234, 0.7246, 0.7246, 0.7254, 0.7257, 0.7259, 0.7262, 0.7263, 0.7267, 0.7271, 0.7286, 0.7287, 0.7299, 0.7301, 0.7301, 0.7314, 0.7322, 0.7329, 0.7332, 0.7333, 0.7348, 0.7354, 0.7354, 0.7366, 0.7368, 0.737, 0.7372, 0.7385, 0.7387, 0.7389, 0.739, 0.74, 0.7401, 0.7406, 0.7408, 0.7413, 0.7415, 0.7418, 0.7419, 0.7422, 0.7422, 0.7422, 0.7427, 0.7434, 0.7434, 0.7436, 0.7442, 0.7443, 0.7464, 0.7464, 0.7467, 0.747, 0.7474, 0.7492, 0.7495, 0.75, 0.7503, 0.7503, 0.7509, 0.7514, 0.7516, 0.7517, 0.7521, 0.7525, 0.7527, 0.754, 0.7541, 0.7545, 0.7545, 0.7546, 0.7547, 0.7547, 0.7561, 0.757, 0.7574, 0.7576, 0.7576, 0.7578, 0.7589, 0.7595, 0.7598, 0.7601, 0.7608, 0.7611, 0.7613, 0.7636, 0.7638, 0.7645, 0.7647, 0.7649, 0.765, 0.7654, 0.7667, 0.7672, 0.7673, 0.7676, 0.7678, 0.7681, 0.7683, 0.7689, 0.7689, 0.769, 0.7692, 0.7706, 0.7707, 0.7708, 0.7708, 0.771, 0.7719, 0.7723, 0.7726, 0.7729, 0.774, 0.7744, 0.7744, 0.7749, 0.7753, 0.776, 0.7764, 0.7768, 0.7778, 0.778, 0.7784, 0.7784, 0.7785, 0.7785, 0.7788, 0.7811, 0.7813, 0.7822, 0.7824, 0.7824, 0.7825, 0.7827, 0.7835, 0.7835, 0.7844, 0.7844, 0.7847, 0.7851, 0.7858, 0.7859, 0.7861, 0.7866, 0.7867, 0.7873, 0.7873, 0.7879, 0.79, 0.7903, 0.791, 0.791, 0.791, 0.7911, 0.7924, 0.7926, 0.7932, 0.7934, 0.7936, 0.7938, 0.794, 0.7941, 0.7944, 0.7945, 0.7945, 0.7957, 0.7963, 0.7968, 0.7973, 0.7976, 0.7977, 0.7978, 0.7981, 0.7982, 0.7987, 0.7987, 0.8, 0.8001, 0.8016, 0.8016, 0.8018, 0.8028, 0.803, 0.8035, 0.8036, 0.804, 0.8044, 0.8049, 0.8056, 0.8058, 0.806, 0.8064, 0.8072, 0.8076, 0.8079, 0.8082, 0.8085, 0.8092, 0.8096, 0.8101, 0.8111, 0.8115, 0.8121, 0.8126, 0.8126, 0.8129, 0.8135, 0.8138, 0.8139, 0.8139, 0.8143, 0.8143, 0.8146, 0.8149, 0.8159, 0.8159, 0.8172, 0.8173, 0.8174, 0.8179, 0.8182, 0.8194, 0.8207, 0.8217, 0.8223, 0.8229, 0.8236, 0.824, 0.8247, 0.8256, 0.8261, 0.8261, 0.8262, 0.8265, 0.8265, 0.8268, 0.8273, 0.8276, 0.8276, 0.8281, 0.8283, 0.8289, 0.8289, 0.829, 0.8293, 0.8299, 0.8309, 0.8316, 0.832, 0.8325, 0.8325, 0.8328, 0.8328, 0.833, 0.8336, 0.8337, 0.8337, 0.8339, 0.8339, 0.8343, 0.8356, 0.836, 0.8362, 0.8372, 0.8373, 0.8375, 0.8378, 0.8382, 0.8383, 0.8396, 0.84, 0.8403, 0.8415, 0.8425, 0.8426, 0.8432, 0.8454, 0.8466, 0.8471, 0.8471, 0.8477, 0.848, 0.8483, 0.8488, 0.8498, 0.8499, 0.8499, 0.8503, 0.851, 0.851, 0.8511, 0.8527, 0.8527, 0.8531, 0.8538, 0.8542, 0.8552, 0.8554, 0.856, 0.8562, 0.8568, 0.8572, 0.8575, 0.859, 0.8591, 0.8598, 0.8599, 0.8618, 0.862, 0.8623, 0.8628, 0.8642, 0.8647, 0.8649, 0.865, 0.8651, 0.8654, 0.8661, 0.8661, 0.8661, 0.8662, 0.8664, 0.8667, 0.867, 0.8679, 0.8687, 0.8687, 0.8691, 0.8691, 0.8696, 0.871, 0.8712, 0.8718, 0.8719, 0.8719, 0.8721, 0.8735, 0.8738, 0.8767, 0.8774, 0.878, 0.8786, 0.8797, 0.8799, 0.8805, 0.8822, 0.8824, 0.8824, 0.8825, 0.8832, 0.8838, 0.8841, 0.8844, 0.885, 0.8853, 0.8854, 0.8863, 0.887, 0.8872, 0.8872, 0.8877, 0.8882, 0.8882, 0.8889, 0.89, 0.8903, 0.8917, 0.8917, 0.893, 0.8933, 0.8953, 0.8957, 0.8962, 0.8963, 0.8983, 0.8989, 0.899, 0.8991, 0.8991, 0.9004, 0.9005, 0.901, 0.9016, 0.9019, 0.9029, 0.9052, 0.9063, 0.9078, 0.908, 0.9093, 0.9095, 0.91, 0.9103, 0.9111, 0.9113, 0.9122, 0.9125, 0.9126, 0.9127, 0.9135, 0.9143, 0.9144, 0.9145, 0.9155, 0.9157, 0.9158, 0.9189, 0.9199, 0.9204, 0.9209, 0.9212, 0.9214, 0.9219, 0.9235, 0.9238, 0.9242, 0.9252, 0.9255, 0.9265, 0.927, 0.9275, 0.928, 0.9282, 0.9283, 0.9287, 0.9288, 0.9295, 0.9297, 0.93, 0.93, 0.93, 0.9304, 0.9308, 0.9309, 0.9313, 0.9318, 0.932, 0.9328, 0.933, 0.9333, 0.9339, 0.9346, 0.9348, 0.9349, 0.9359, 0.9359, 0.9362, 0.9372, 0.9374, 0.9381, 0.9396, 0.9396, 0.9396, 0.9399, 0.9402, 0.9406, 0.9409, 0.9415, 0.9422, 0.9424, 0.9425, 0.9434, 0.9438, 0.9453, 0.9456, 0.9464, 0.9465, 0.9478, 0.9481, 0.9484, 0.9487, 0.9494, 0.9495, 0.9504, 0.9512, 0.9519, 0.9523, 0.9531, 0.9535, 0.9537, 0.954, 0.9543, 0.9545, 0.9548, 0.9549, 0.9551, 0.9554, 0.9556, 0.9558, 0.9569, 0.9578, 0.9583, 0.9585, 0.9586, 0.959, 0.959, 0.9598, 0.9602, 0.9604, 0.9605, 0.961, 0.9611, 0.9612, 0.962, 0.9631, 0.9632, 0.9632, 0.9633, 0.9642, 0.9643, 0.9646, 0.9652, 0.9654, 0.9655, 0.9685, 0.9685, 0.9694, 0.9706, 0.9713, 0.9713, 0.9715, 0.9715, 0.9716, 0.9727, 0.9727, 0.9728, 0.9734, 0.9736, 0.9741, 0.9743, 0.9752, 0.976, 0.9762, 0.9763, 0.9768, 0.9781, 0.9791, 0.9794, 0.9795, 0.9813, 0.9815, 0.9823, 0.9826, 0.9827, 0.984, 0.985, 0.9855, 0.986, 0.9861, 0.9863, 0.9864, 0.9866, 0.9876, 0.9876, 0.9883, 0.9887, 0.9887, 0.99, 0.9908, 0.9913, 0.9915, 0.9918, 0.9924, 0.9929, 0.9942, 0.9948, 0.9955, 0.9967, 0.9987], "trainedOn": { "designers": ["jibonuix07", "ofspaceuxui", "droitlab", "beconfidency", "sayeed_ahmad", "ionuss", "fffabs", "dannpetty", "brandclay", "ormanclark", "kerem", "JulienRenvoye", "juliakhusainova", "virgilpana", "mitacore", "heartbeatua", "greater-studio", "six2eight_agency", "JMackow"], "shots": 1878, "leaveOneDesignerOutAUC": 0.824 } };

// macro.js
var clamp = (v, a = 0, b = 1) => Math.max(a, Math.min(b, v));
function grid(img, cols = 144) {
  const { width: W, height: H, data } = img;
  const cell = W / cols;
  const rows = Math.max(1, Math.round(H / cell));
  const rgb = new Float32Array(cols * rows * 3);
  const count = new Float32Array(cols * rows);
  const step = Math.max(1, Math.floor(cell / 3));
  for (let y = 0; y < H; y += step) {
    const gy = Math.min(rows - 1, Math.floor(y / cell));
    for (let x = 0; x < W; x += step) {
      const gx = Math.min(cols - 1, Math.floor(x / cell));
      const i = (y * W + x) * 4, g = gy * cols + gx;
      rgb[g * 3] += data[i];
      rgb[g * 3 + 1] += data[i + 1];
      rgb[g * 3 + 2] += data[i + 2];
      count[g]++;
    }
  }
  for (let g = 0; g < cols * rows; g++) for (let k = 0; k < 3; k++) rgb[g * 3 + k] /= count[g] || 1;
  const bins = /* @__PURE__ */ new Map();
  for (let g = 0; g < cols * rows; g++) {
    const k = rgb[g * 3] >> 4 << 8 | rgb[g * 3 + 1] >> 4 << 4 | rgb[g * 3 + 2] >> 4;
    bins.set(k, (bins.get(k) || 0) + 1);
  }
  const bk = [...bins].sort((a, b) => b[1] - a[1])[0][0];
  const bg = [(bk >> 8 & 15) * 16 + 8, (bk >> 4 & 15) * 16 + 8, (bk & 15) * 16 + 8];
  const grey = new Float32Array(cols * rows), sat = new Float32Array(cols * rows);
  for (let g = 0; g < cols * rows; g++) {
    const [r, gg, b] = [rgb[g * 3], rgb[g * 3 + 1], rgb[g * 3 + 2]];
    grey[g] = (0.299 * r + 0.587 * gg + 0.114 * b) / 255;
    sat[g] = (Math.max(r, gg, b) - Math.min(r, gg, b)) / 255;
  }
  const E = new Float32Array(cols * rows);
  for (let y = 1; y < rows - 1; y++) for (let x = 1; x < cols - 1; x++) {
    const i = y * cols + x;
    E[i] = Math.min(1, Math.hypot(grey[i + 1] - grey[i - 1], grey[i + cols] - grey[i - cols]) * 2);
  }
  const weight = new Float32Array(cols * rows);
  for (let y = 0; y < rows; y++) for (let x = 0; x < cols; x++) {
    let m = 0;
    for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) {
      const yy = y + dy, xx = x + dx;
      if (yy >= 0 && xx >= 0 && yy < rows && xx < cols) m = Math.max(m, E[yy * cols + xx]);
    }
    weight[y * cols + x] = clamp(m * 2.5 + sat[y * cols + x] * 0.15);
  }
  return { cols, rows, rgb, grey, weight, bg };
}
function edges(G) {
  const { cols, rows, grey } = G;
  const e = new Float32Array(cols * rows);
  for (let y = 1; y < rows - 1; y++) for (let x = 1; x < cols - 1; x++) {
    const i = y * cols + x;
    const gx = grey[i + 1] - grey[i - 1], gy = grey[i + cols] - grey[i - cols];
    e[i] = Math.min(1, Math.hypot(gx, gy) * 2);
  }
  return e;
}
function blur(a, cols, rows, r) {
  const out = new Float32Array(a.length);
  for (let y = 0; y < rows; y++) for (let x = 0; x < cols; x++) {
    let s = 0, n = 0;
    for (let dy = -r; dy <= r; dy++) for (let dx = -r; dx <= r; dx++) {
      const yy = y + dy, xx = x + dx;
      if (yy < 0 || xx < 0 || yy >= rows || xx >= cols) continue;
      s += a[yy * cols + xx];
      n++;
    }
    out[y * cols + x] = s / n;
  }
  return out;
}
function quadtree(grey, cols, rows, x = 0, y = 0, w = cols, h = rows, depth = 0) {
  let s = 0, s2 = 0, n = 0;
  for (let yy = y; yy < y + h; yy++) for (let xx = x; xx < x + w; xx++) {
    const v = grey[yy * cols + xx];
    s += v;
    s2 += v * v;
    n++;
  }
  const variance = n ? s2 / n - (s / n) ** 2 : 0;
  if (variance < 2e-3 || w < 4 || h < 4 || depth > 8) return 1;
  const hw = Math.floor(w / 2), hh = Math.floor(h / 2);
  return quadtree(grey, cols, rows, x, y, hw, hh, depth + 1) + quadtree(grey, cols, rows, x + hw, y, w - hw, hh, depth + 1) + quadtree(grey, cols, rows, x, y + hh, hw, h - hh, depth + 1) + quadtree(grey, cols, rows, x + hw, y + hh, w - hw, h - hh, depth + 1);
}
function colourfulness(G) {
  const n = G.cols * G.rows;
  let mrg = 0, myb = 0, srg = 0, syb = 0;
  const rg = new Float32Array(n), yb = new Float32Array(n);
  for (let g = 0; g < n; g++) {
    const [r, gg, b] = [G.rgb[g * 3], G.rgb[g * 3 + 1], G.rgb[g * 3 + 2]];
    rg[g] = r - gg;
    yb[g] = 0.5 * (r + gg) - b;
    mrg += rg[g];
    myb += yb[g];
  }
  mrg /= n;
  myb /= n;
  for (let g = 0; g < n; g++) {
    srg += (rg[g] - mrg) ** 2;
    syb += (yb[g] - myb) ** 2;
  }
  return clamp((Math.sqrt(srg / n + syb / n) + 0.3 * Math.hypot(mrg, myb)) / 110);
}
function largestEmpty(empty, cols, rows) {
  const h = new Array(cols).fill(0);
  let best = 0;
  for (let y = 0; y < rows; y++) {
    for (let x = 0; x < cols; x++) h[x] = empty[y * cols + x] ? h[x] + 1 : 0;
    const stack = [];
    for (let x = 0; x <= cols; x++) {
      const v = x < cols ? h[x] : 0;
      let start = x;
      while (stack.length && stack[stack.length - 1][1] >= v) {
        const [s, hh] = stack.pop();
        best = Math.max(best, hh * (x - s));
        start = s;
      }
      stack.push([start, v]);
    }
  }
  return best / (cols * rows);
}
function macro(img, { screenHeight } = {}) {
  const G = grid(img);
  const { cols, rows, weight, grey } = G;
  const E = edges(G);
  const n = cols * rows;
  const f = {};
  const why = [];
  let m = 0, mx = 0, my = 0, left = 0, right2 = 0;
  for (let y = 0; y < rows; y++) for (let x = 0; x < cols; x++) {
    const w = weight[y * cols + x];
    m += w;
    mx += w * (x + 0.5);
    my += w * (y + 0.5);
    if (x < cols / 2) left += w;
    else right2 += w;
  }
  const cx = m ? mx / m / cols : 0.5, cy = m ? my / m / rows : 0.5;
  f.balance_x = Math.abs(cx - 0.5) * 2;
  f.balance_y = Math.abs(cy - 0.5) * 2;
  f.left_right = m ? Math.abs(left - right2) / m : 0;
  let sym = 0;
  for (let y = 0; y < rows; y++) for (let x = 0; x < cols / 2; x++) sym += Math.abs(weight[y * cols + x] - weight[y * cols + cols - 1 - x]);
  f.asymmetry = m ? clamp(sym / m) : 0;
  const empty = weight.map((w) => w < 0.06 ? 1 : 0);
  f.negative_space = empty.reduce((a, b) => a + b, 0) / n;
  let marginCells = 0, marginEmpty = 0;
  for (let y = 0; y < rows; y++) for (let x = 0; x < cols; x++) {
    if (x < cols * 0.08 || x >= cols * 0.92) {
      marginCells++;
      marginEmpty += empty[y * cols + x];
    }
  }
  f.margin_empty = marginCells ? marginEmpty / marginCells : 0;
  f.largest_empty = largestEmpty(empty, cols, rows);
  const B = blur(weight.map((w, i) => w * 0.6 + E[i] * 0.4), cols, rows, 3);
  const near2 = (v, t, band) => Math.abs(v - t) < band;
  let onLines = 0, onPoints = 0, total = 0;
  for (let y = 0; y < rows; y++) for (let x = 0; x < cols; x++) {
    const w = B[y * cols + x], u = (x + 0.5) / cols, v = (y + 0.5) / rows;
    total += w;
    if (near2(u, 1 / 3, 0.06) || near2(u, 2 / 3, 0.06) || near2(v, 1 / 3, 0.06) || near2(v, 2 / 3, 0.06)) onLines += w;
    if ((near2(u, 1 / 3, 0.08) || near2(u, 2 / 3, 0.08)) && (near2(v, 1 / 3, 0.08) || near2(v, 2 / 3, 0.08))) onPoints += w;
  }
  f.thirds_lines = total ? clamp(onLines / total / 0.44, 0, 2) / 2 : 0;
  f.thirds_points = total ? clamp(onPoints / total / 0.1, 0, 3) / 3 : 0;
  let peak = 0, px2 = 0, py = 0;
  for (let i = 0; i < n; i++) if (B[i] > peak) {
    peak = B[i];
    px2 = (i % cols + 0.5) / cols;
    py = (Math.floor(i / cols) + 0.5) / rows;
  }
  const crossings = [[1 / 3, 1 / 3], [2 / 3, 1 / 3], [1 / 3, 2 / 3], [2 / 3, 2 / 3]];
  f.focus_from_thirds = Math.min(...crossings.map(([a, b]) => Math.hypot(px2 - a, py - b))) / 0.47;
  f.focus_from_top_left = Math.hypot(px2, py) / Math.SQRT2;
  f.focus_height = py;
  const SC = 18, SR = Math.max(3, Math.round(rows / cols * SC));
  const coarse = new Float32Array(SC * SR);
  for (let y = 0; y < rows; y++) for (let x = 0; x < cols; x++) {
    coarse[Math.min(SR - 1, Math.floor(y / rows * SR)) * SC + Math.min(SC - 1, Math.floor(x / cols * SC))] += B[y * cols + x];
  }
  const cpeak = Math.max(...coarse);
  let rivals = 0;
  for (let y = 0; y < SR; y++) for (let x = 0; x < SC; x++) {
    const v = coarse[y * SC + x];
    if (v < cpeak * 0.7) continue;
    let top = true;
    for (let dy = -1; dy <= 1; dy++) for (let dx = -1; dx <= 1; dx++) {
      const yy = y + dy, xx = x + dx;
      if ((dx || dy) && yy >= 0 && xx >= 0 && yy < SR && xx < SC && coarse[yy * SC + xx] > v) top = false;
    }
    if (top) rivals++;
  }
  f.focal_rivals = clamp((rivals - 1) / 6);
  const sorted = [...B].sort((a, b) => a - b);
  const median3 = sorted[Math.floor(n / 2)] || 1e-4;
  f.dominance = clamp(Math.log2(peak / Math.max(median3, 0.01)) / 6);
  const colEdge = new Float32Array(cols);
  for (let y = 0; y < rows; y++) for (let x = 1; x < cols; x++) {
    const a = weight[y * cols + x - 1] > 0.1, b = weight[y * cols + x] > 0.1;
    if (a !== b) colEdge[x]++;
  }
  const edgeMax = Math.max(...colEdge) || 1;
  const strongCols = [...colEdge].filter((v) => v > edgeMax * 0.35).length;
  f.grid_columns = clamp(strongCols / 30);
  const edgeTotal = colEdge.reduce((a, b) => a + b, 0) || 1;
  const topTen = [...colEdge].sort((a, b) => b - a).slice(0, 10).reduce((a, b) => a + b, 0);
  f.grid_concentration = topTen / edgeTotal;
  const rowWeight = new Float32Array(rows);
  for (let y = 0; y < rows; y++) {
    let s = 0;
    for (let x = 0; x < cols; x++) s += weight[y * cols + x];
    rowWeight[y] = s / cols;
  }
  const gutters = [];
  let run = 0;
  for (let y = 0; y < rows; y++) {
    if (rowWeight[y] < 0.03) run++;
    else {
      if (run >= 2) gutters.push(run);
      run = 0;
    }
  }
  const gm = gutters.length ? gutters.reduce((a, b) => a + b, 0) / gutters.length : 0;
  const gsd = gutters.length ? Math.sqrt(gutters.reduce((a, b) => a + (b - gm) ** 2, 0) / gutters.length) : 0;
  f.rhythm_irregular = gm ? clamp(gsd / gm) : 0.5;
  f.sections = clamp(gutters.length / 12);
  const bandSize = Math.max(1, Math.round(rows / 8));
  const bands2 = [];
  for (let y = 0; y < rows; y += bandSize) {
    let s = 0, c = 0;
    for (let yy = y; yy < Math.min(rows, y + bandSize); yy++) {
      s += rowWeight[yy];
      c++;
    }
    bands2.push(s / c);
  }
  const bm = bands2.reduce((a, b) => a + b, 0) / bands2.length;
  f.density_swing = bm ? clamp(Math.sqrt(bands2.reduce((a, b) => a + (b - bm) ** 2, 0) / bands2.length) / bm) : 0;
  {
    const { width: W, height: H, data } = img;
    const x0 = Math.floor(W * 0.1), x1 = Math.floor(W * 0.9), step = Math.max(1, Math.floor(W / 480));
    const busy = new Uint8Array(H);
    for (let y = 1; y < H; y++) {
      let edges2 = 0;
      for (let x = x0; x < x1; x += step) {
        const i = (y * W + x) * 4, j = ((y - 1) * W + x) * 4;
        if (Math.abs(data[i] - data[j]) + Math.abs(data[i + 1] - data[j + 1]) + Math.abs(data[i + 2] - data[j + 2]) > 90) edges2++;
      }
      busy[y] = edges2 > 2 ? 1 : 0;
    }
    const bands3 = [];
    let start = -1;
    for (let y = 0; y < H; y++) {
      if (busy[y] && start < 0) start = y;
      if (!busy[y] && start >= 0) {
        if (y - start >= 4) bands3.push(y - start);
        start = -1;
      }
    }
    const typical = bands3.length ? [...bands3].sort((a, b) => a - b)[Math.floor(bands3.length / 2)] : 0;
    const tallest = bands3.length ? Math.max(...bands3.filter((b) => b < H * 0.25)) : 0;
    f.type_contrast = typical ? clamp(Math.log2(Math.max(1, tallest / typical)) / 3) : 0;
    f.text_lines = clamp(bands3.length / 60);
  }
  f.quadtree = clamp(quadtree(grey, cols, rows) / 1200);
  f.edge_density = E.reduce((a, v) => a + (v > 0.15 ? 1 : 0), 0) / n;
  const colours = /* @__PURE__ */ new Map();
  for (let g = 0; g < n; g++) {
    const k = G.rgb[g * 3] >> 5 << 6 | G.rgb[g * 3 + 1] >> 5 << 3 | G.rgb[g * 3 + 2] >> 5;
    colours.set(k, (colours.get(k) || 0) + 1);
  }
  const byUse = [...colours.values()].sort((a, b) => b - a);
  let covered = 0, used = 0;
  for (const c of byUse) {
    if (covered >= n * 0.95) break;
    covered += c;
    used++;
  }
  f.colours = clamp(used / 40);
  f.colourfulness = colourfulness(G);
  f.dark = clamp(1 - (0.299 * G.bg[0] + 0.587 * G.bg[1] + 0.114 * G.bg[2]) / 255);
  if (f.negative_space < 0.25) why.push(["negative space", `only ${Math.round(f.negative_space * 100)}% of it is empty \u2014 it has no room to breathe`]);
  if (f.margin_empty < 0.6) why.push(["negative space", `its margins are ${Math.round(f.margin_empty * 100)}% empty \u2014 content runs to the edges`]);
  if (f.balance_x > 0.3) why.push(["balance", `its weight leans ${cx < 0.5 ? "left" : "right"} (${Math.round(f.balance_x * 100)}% off centre)`]);
  if (f.focal_rivals > 0.4) why.push(["flow", `${rivals} regions compete for the eye \u2014 no one thing leads`]);
  if (f.dominance < 0.2) why.push(["hierarchy", "nothing stands out: the eye has nowhere to start"]);
  if (f.quadtree > 0.6 || f.edge_density > 0.35) why.push(["busyness", `busy: ${Math.round(f.edge_density * 100)}% of it is edges and detail`]);
  if (f.rhythm_irregular > 0.8 && f.sections > 0.2) why.push(["rhythm", "the space between its sections varies a lot"]);
  return { features: f, why, focus: { x: px2, y: py } };
}
var MACRO_NAMES = Object.keys(macro({ width: 16, height: 16, data: new Uint8ClampedArray(16 * 16 * 4).fill(255) }).features);

// palette.js
var clamp2 = (v, a = 0, b = 1) => Math.max(a, Math.min(b, v));
function hsl([r, g, b]) {
  r /= 255;
  g /= 255;
  b /= 255;
  const max = Math.max(r, g, b), min = Math.min(r, g, b), l = (max + min) / 2, d = max - min;
  if (!d) return [0, 0, l];
  const s = d / (1 - Math.abs(2 * l - 1));
  const h = max === r ? (g - b) / d % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return [(h * 60 + 360) % 360, s, l];
}
var lum2 = ([r, g, b]) => {
  const f = (v) => {
    v /= 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
};
function sample(img) {
  const { width: W, height: H, data } = img;
  const step = Math.max(1, Math.floor(Math.sqrt(W * H / 6e3)));
  const out = [];
  for (let y = 0; y < H; y += step) for (let x = 0; x < W; x += step) {
    const i = (y * W + x) * 4;
    out.push([data[i], data[i + 1], data[i + 2]]);
  }
  return { px: out, step };
}
function kmeans(px2, k = 6, iters = 12) {
  const sorted = [...px2].sort((a, b) => lum2(a) - lum2(b));
  let centres = Array.from({ length: k }, (_, i) => [...sorted[Math.floor((i + 0.5) / k * sorted.length)]]);
  let assign = new Array(px2.length).fill(0);
  for (let it = 0; it < iters; it++) {
    for (let i = 0; i < px2.length; i++) {
      let best = 0, bd = Infinity;
      for (let c = 0; c < k; c++) {
        const d = (px2[i][0] - centres[c][0]) ** 2 + (px2[i][1] - centres[c][1]) ** 2 + (px2[i][2] - centres[c][2]) ** 2;
        if (d < bd) {
          bd = d;
          best = c;
        }
      }
      assign[i] = best;
    }
    const sums = Array.from({ length: k }, () => [0, 0, 0, 0]);
    for (let i = 0; i < px2.length; i++) {
      const s = sums[assign[i]];
      s[0] += px2[i][0];
      s[1] += px2[i][1];
      s[2] += px2[i][2];
      s[3]++;
    }
    centres = sums.map((s, c) => s[3] ? [s[0] / s[3], s[1] / s[3], s[2] / s[3]] : centres[c]);
  }
  const share = new Array(k).fill(0);
  for (const a of assign) share[a]++;
  return centres.map((rgb, c) => ({ rgb: rgb.map(Math.round), share: share[c] / px2.length })).filter((c) => c.share > 0.01).sort((a, b) => b.share - a.share);
}
function palette(img) {
  const { px: px2 } = sample(img);
  const colours = kmeans(px2);
  const f = {};
  const ground = colours[0];
  const [, gs, gl] = hsl(ground.rgb);
  f.ground_light = gl;
  f.ground_share = ground.share;
  f.ground_saturated = gs;
  const chromatic = colours.filter((c) => {
    const [, s, l] = hsl(c.rgb);
    return s > 0.25 && l > 0.12 && l < 0.92;
  });
  f.chromatic_share = chromatic.reduce((a, c) => a + c.share, 0);
  const hues = chromatic.map((c) => hsl(c.rgb)[0]);
  const families = [];
  for (const h of hues) if (!families.some((x) => Math.min(Math.abs(x - h), 360 - Math.abs(x - h)) < 30)) families.push(h);
  f.hue_families = clamp2(families.length / 5);
  let spread3 = 0;
  for (let i = 0; i < families.length; i++) for (let j = i + 1; j < families.length; j++) {
    spread3 = Math.max(spread3, Math.min(Math.abs(families[i] - families[j]), 360 - Math.abs(families[i] - families[j])));
  }
  f.scheme_mono = families.length === 1 ? 1 : 0;
  f.scheme_analogous = families.length >= 2 && spread3 <= 60 ? 1 : 0;
  f.scheme_complementary = families.length >= 2 && spread3 >= 150 ? 1 : 0;
  f.scheme_many = families.length >= 3 && spread3 > 60 && spread3 < 150 ? 1 : 0;
  const accents = colours.slice(1).map((c) => ({ ...c, s: hsl(c.rgb)[1] })).sort((a, b) => b.s - a.s);
  f.accent_saturation = accents[0]?.s ?? 0;
  f.accent_share = accents[0]?.share ?? 0;
  const ls = colours.map((c) => lum2(c.rgb));
  f.contrast = clamp2((Math.max(...ls) + 0.05) / (Math.min(...ls) + 0.05) / 21);
  let cov = 0, n = 0;
  for (const c of colours) {
    if (cov >= 0.9) break;
    cov += c.share;
    n++;
  }
  f.palette_size = clamp2(n / 6);
  const { width: W, height: H, data } = img;
  let smooth = 0, flat = 0, hard = 0;
  const st = Math.max(2, Math.floor(W / 300));
  for (let y = 0; y < H; y += st) for (let x = st; x < W; x += st) {
    const i = (y * W + x) * 4, j = (y * W + x - st) * 4;
    const d = Math.abs(data[i] - data[j]) + Math.abs(data[i + 1] - data[j + 1]) + Math.abs(data[i + 2] - data[j + 2]);
    if (d === 0) flat++;
    else if (d < 12) smooth++;
    else hard++;
  }
  const tot = smooth + flat + hard || 1;
  f.gradient = smooth / tot;
  f.flat_fill = flat / tot;
  return { features: f, colours };
}

// geometry.js
var clamp3 = (v, a = 0, b = 1) => Math.max(a, Math.min(b, v));
function greyAt(img, W, H) {
  const W0 = img.width, H0 = img.height, d = img.data;
  const sum = new Float64Array(W * H), n = new Float64Array(W * H);
  for (let y = 0; y < H0; y++) {
    const row = Math.min(H - 1, Math.floor(y * H / H0)) * W;
    for (let x = 0; x < W0; x++) {
      const i = (y * W0 + x) * 4, j = row + Math.min(W - 1, Math.floor(x * W / W0));
      sum[j] += 0.299 * d[i] + 0.587 * d[i + 1] + 0.114 * d[i + 2];
      n[j]++;
    }
  }
  const grey = new Float32Array(W * H);
  for (let j = 0; j < W * H; j++) grey[j] = n[j] ? sum[j] / n[j] : 255;
  return grey;
}
function geometry(img) {
  const W0 = img.width, H0 = img.height, s = Math.min(1, 800 / W0);
  const W = Math.round(W0 * s), H = Math.round(H0 * s);
  const grey = greyAt(img, W, H);
  const edge = new Uint8Array(W * H);
  for (let y = 1; y < H - 1; y++) for (let x = 1; x < W - 1; x++) {
    const i = y * W + x;
    const gx = grey[i + 1] - grey[i - 1], gy = grey[i + W] - grey[i - W];
    edge[i] = gx * gx + gy * gy > 60 * 60 ? 1 : 0;
  }
  const mask = new Uint8Array(W * H);
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) {
    if (!edge[y * W + x]) continue;
    for (let dy = -1; dy <= 1; dy++) for (let dx = -5; dx <= 5; dx++) {
      const yy = y + dy, xx = x + dx;
      if (yy >= 0 && xx >= 0 && yy < H && xx < W) mask[yy * W + xx] = 1;
    }
  }
  const seen2 = new Uint8Array(W * H);
  const blocks = [];
  const stack = [];
  for (let start = 0; start < W * H; start++) {
    if (!mask[start] || seen2[start]) continue;
    let x0 = W, y0 = H, x1 = 0, y1 = 0, n = 0;
    stack.push(start);
    seen2[start] = 1;
    while (stack.length) {
      const i = stack.pop(), x = i % W, y = i / W | 0;
      n++;
      if (x < x0) x0 = x;
      if (x > x1) x1 = x;
      if (y < y0) y0 = y;
      if (y > y1) y1 = y;
      for (const j of [i - 1, i + 1, i - W, i + W]) {
        if (j < 0 || j >= W * H || seen2[j] || !mask[j]) continue;
        if (j === i - 1 && x === 0 || j === i + 1 && x === W - 1) continue;
        seen2[j] = 1;
        stack.push(j);
      }
    }
    const w = x1 - x0 + 1, h = y1 - y0 + 1;
    if (h >= 5 && w >= 8 && w * h < W * H * 0.25 && n > 30) blocks.push({ x: x0, y: y0, w, h });
  }
  const f = {};
  const N = blocks.length;
  f.blocks = clamp3(N / 120);
  if (N < 3) {
    Object.assign(f, { shared_left: 0, shared_any: 0, near_miss: 0, gap_regular: 0, gap_sizes: 0, height_levels: 0, columns: 0, centred: 0, text_scale: 0 });
    return { features: f, blocks, scale: s };
  }
  const shares = (v, list) => list.filter((u) => Math.abs(u - v) <= 1).length - 1;
  const L = blocks.map((b) => b.x), R = blocks.map((b) => b.x + b.w), C = blocks.map((b) => b.x + b.w / 2);
  const onLeft = blocks.filter((b, i) => shares(L[i], L) >= 2).length;
  const onAny = blocks.filter((b, i) => shares(L[i], L) >= 2 || shares(R[i], R) >= 2 || shares(C[i], C) >= 2).length;
  f.shared_left = onLeft / N;
  f.shared_any = onAny / N;
  f.centred = blocks.filter((b, i) => shares(C[i], C) >= 2).length / N;
  const lines = [...new Set(L.filter((v) => shares(v, L) >= 2))];
  f.near_miss = blocks.filter((b, i) => shares(L[i], L) < 2 && lines.some((l) => Math.abs(l - L[i]) >= 2 && Math.abs(l - L[i]) <= 4)).length / N;
  const gaps = [];
  const byLeft = /* @__PURE__ */ new Map();
  blocks.forEach((b, i) => {
    const k = Math.round(L[i] / 2);
    byLeft.set(k, [...byLeft.get(k) || [], b]);
  });
  for (const col of byLeft.values()) {
    col.sort((a, b) => a.y - b.y);
    for (let i = 1; i < col.length; i++) {
      const g = col[i].y - (col[i - 1].y + col[i - 1].h);
      if (g > 0 && g < 80) gaps.push(g);
    }
  }
  if (gaps.length >= 3) {
    const counts = /* @__PURE__ */ new Map();
    for (const g of gaps) counts.set(g, (counts.get(g) || 0) + 1);
    const top = [...counts.values()].sort((a, b) => b - a).slice(0, 3).reduce((a, b) => a + b, 0);
    f.gap_regular = top / gaps.length;
    f.gap_sizes = clamp3(counts.size / 20);
  } else {
    f.gap_regular = 0;
    f.gap_sizes = 0;
  }
  const heights = blocks.filter((b) => b.w > b.h * 2 && b.h < 60).map((b) => b.h).sort((a, b) => a - b);
  const levels = [];
  for (const h of heights) if (!levels.length || h - levels[levels.length - 1] > Math.max(2, levels[levels.length - 1] * 0.12)) levels.push(h);
  f.height_levels = clamp3(levels.length / 10);
  const lineHeights = blocks.filter((b) => b.w > b.h * 2 && b.h < H * 0.2).map((b) => b.h).sort((a, b) => a - b);
  f.text_scale = lineHeights.length ? lineHeights[Math.floor(lineHeights.length / 2)] / H : 0;
  f.columns = clamp3(lines.length / 12);
  return { features: f, blocks, scale: s };
}

// styling.js
var clamp4 = (v, a = 0, b = 1) => Math.max(a, Math.min(b, v));
function hsl2(r, g, b) {
  r /= 255;
  g /= 255;
  b /= 255;
  const max = Math.max(r, g, b), min = Math.min(r, g, b), l = (max + min) / 2, d = max - min;
  if (!d) return [0, 0, l];
  const s = d / (1 - Math.abs(2 * l - 1));
  const h = max === r ? (g - b) / d % 6 : max === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return [(h * 60 + 360) % 360, s, l];
}
var lum3 = (r, g, b) => {
  const f = (v) => {
    v /= 255;
    return v <= 0.04045 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4;
  };
  return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b);
};
var TEMPLATES = {
  i: [[0, 18]],
  V: [[0, 94]],
  L: [[0, 18], [90, 79]],
  I: [[0, 18], [180, 18]],
  T: [[0, 180]],
  Y: [[0, 94], [180, 18]],
  X: [[0, 94], [180, 94]]
};
var arc = (a, b) => {
  const d = Math.abs(a - b) % 360;
  return d > 180 ? 360 - d : d;
};
function styling(img, blocks = [], scale = 1) {
  const { width: W, height: H, data } = img;
  const step = Math.max(1, Math.floor(Math.sqrt(W * H / 2e4)));
  const hues = new Float32Array(36);
  let chroma = 0, muddy = 0, coloured = 0, n = 0;
  const light = new Float32Array(20);
  for (let y = 0; y < H; y += step) for (let x = 0; x < W; x += step) {
    const i = (y * W + x) * 4;
    const [h, s, l] = hsl2(data[i], data[i + 1], data[i + 2]);
    n++;
    light[Math.min(19, Math.floor(l * 20))]++;
    if (s > 0.15 && l > 0.08 && l < 0.95) {
      const w = s * (1 - Math.abs(2 * l - 1));
      hues[Math.floor(h / 10) % 36] += w;
      chroma += w;
      coloured++;
      if (s < 0.4 && l > 0.2 && l < 0.65) muddy++;
    }
  }
  const f = {};
  if (chroma > 0) {
    let best = Infinity, bestName = "";
    for (const [name, sectors] of Object.entries(TEMPLATES)) {
      for (let rot = 0; rot < 360; rot += 5) {
        let cost = 0;
        for (let k = 0; k < 36; k++) {
          if (!hues[k]) continue;
          const h = k * 10 + 5;
          let d = Infinity;
          for (const [off, width] of sectors) d = Math.min(d, Math.max(0, arc(h, rot + off) - width / 2));
          cost += hues[k] / chroma * d;
        }
        if (cost < best) {
          best = cost;
          bestName = name;
        }
      }
    }
    f.disharmony = clamp4(best / 30);
    f.harmony_template = "iVLITYX".indexOf(bestName) / 6;
  } else {
    f.disharmony = 0;
    f.harmony_template = 0;
  }
  f.muddy = coloured ? muddy / coloured : 0;
  f.coloured = coloured / (n || 1);
  f.tones = clamp4([...light].filter((v) => v / n > 0.02).length / 12);
  const lines = blocks.filter((b) => b.w > b.h * 2 && b.h >= 6 && b.h < 60);
  let faint = 0, weights = [];
  for (const b of lines.slice(0, 200)) {
    const vals = [], runs = [];
    const x0 = Math.floor(b.x / scale), y0 = Math.floor(b.y / scale), x1 = Math.min(W, Math.ceil((b.x + b.w) / scale)), y1 = Math.min(H, Math.ceil((b.y + b.h) / scale));
    for (let y = y0; y < y1; y += Math.max(1, Math.floor((y1 - y0) / 8))) {
      let run = 0;
      for (let x = x0; x < x1; x++) {
        const i = (y * W + x) * 4;
        const L = lum3(data[i], data[i + 1], data[i + 2]);
        vals.push(L);
        runs.push(L);
      }
    }
    if (vals.length < 20) continue;
    vals.sort((a, b2) => a - b2);
    const dark = vals[Math.floor(vals.length * 0.1)], lightv = vals[Math.floor(vals.length * 0.9)];
    const ratio = (lightv + 0.05) / (dark + 0.05);
    if (ratio < 3) faint++;
    const mid = (dark + lightv) / 2, inkIsDark = vals.filter((v) => v < mid).length < vals.length / 2;
    const ink = vals.filter((v) => inkIsDark ? v < mid : v > mid).length / vals.length;
    weights.push(ink);
  }
  f.faint_text = lines.length ? faint / Math.min(lines.length, 200) : 0;
  const wm = weights.length ? weights.reduce((a, b) => a + b, 0) / weights.length : 0;
  f.type_weight = clamp4(wm * 2);
  f.weight_mix = weights.length > 3 ? clamp4(Math.sqrt(weights.reduce((a, b) => a + (b - wm) ** 2, 0) / weights.length) * 5) : 0;
  return { features: f };
}

// screen.js
function screen(img) {
  const W0 = img.width, H0 = img.height, s = Math.min(1, 400 / Math.max(W0, H0));
  const W = Math.max(1, Math.round(W0 * s)), H = Math.max(1, Math.round(H0 * s));
  const grey = new Float32Array(W * H);
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) {
    const i = (Math.min(H0 - 1, Math.floor(y / s)) * W0 + Math.min(W0 - 1, Math.floor(x / s))) * 4;
    grey[y * W + x] = 0.299 * img.data[i] + 0.587 * img.data[i + 1] + 0.114 * img.data[i + 2];
  }
  const detail = new Uint8Array(W * H);
  for (let y = 1; y < H - 1; y++) for (let x = 1; x < W - 1; x++) {
    const i = y * W + x;
    const g = Math.abs(grey[i + 1] - grey[i - 1]) + Math.abs(grey[i + W] - grey[i - W]);
    detail[i] = g > 40 ? 1 : 0;
  }
  const S = new Float64Array((W + 1) * (H + 1));
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) S[(y + 1) * (W + 1) + x + 1] = detail[y * W + x] + S[y * (W + 1) + x + 1] + S[(y + 1) * (W + 1) + x] - S[y * (W + 1) + x];
  const sum = (x0, y0, x1, y1) => S[y1 * (W + 1) + x1] - S[y0 * (W + 1) + x1] - S[y1 * (W + 1) + x0] + S[y0 * (W + 1) + x0];
  const total = sum(0, 0, W, H) || 1;
  let best = null;
  const step = Math.max(4, Math.round(Math.min(W, H) / 40));
  for (let y0 = 0; y0 < H * 0.6; y0 += step) for (let y1 = Math.floor(y0 + H * 0.25); y1 <= H; y1 += step) {
    for (let x0 = 0; x0 < W * 0.6; x0 += step) for (let x1 = Math.floor(x0 + W * 0.15); x1 <= W; x1 += step) {
      const area = (x1 - x0) * (y1 - y0) / (W * H);
      if (area > 0.85) continue;
      const inside = sum(x0, y0, x1, y1) / total;
      const score = inside - area * 0.9;
      if (!best || score > best.score) best = { score, x0, y0, x1, y1, inside, area };
    }
  }
  if (!best || best.inside < 0.6 || best.area > 0.8 || best.score < 0.15) return { rect: null, props: 0 };
  const b = Math.max(2, Math.round(Math.min(W, H) * 0.03));
  const X0 = Math.max(0, best.x0 - b), Y0 = Math.max(0, best.y0 - b), X1 = Math.min(W, best.x1 + b), Y1 = Math.min(H, best.y1 + b);
  const ringArea = (X1 - X0) * (Y1 - Y0) - (best.x1 - best.x0) * (best.y1 - best.y0);
  const ring = ringArea > 0 ? (sum(X0, Y0, X1, Y1) - sum(best.x0, best.y0, best.x1, best.y1)) / ringArea : 0;
  const within = sum(best.x0, best.y0, best.x1, best.y1) / ((best.x1 - best.x0) * (best.y1 - best.y0));
  if (ring > within * 0.35) return { rect: null, props: 0, ring: ring / within };
  const rect = { x: Math.round(best.x0 / s), y: Math.round(best.y0 / s), w: Math.round((best.x1 - best.x0) / s), h: Math.round((best.y1 - best.y0) / s) };
  return { rect, props: +(1 - best.area).toFixed(3), ring: ring / within };
}
function crop(img, r) {
  const out = new Uint8ClampedArray(r.w * r.h * 4);
  for (let y = 0; y < r.h; y++) out.set(img.data.subarray(((r.y + y) * img.width + r.x) * 4, ((r.y + y) * img.width + r.x + r.w) * 4), y * r.w * 4);
  return { data: out, width: r.w, height: r.h };
}
function straightness(img) {
  const W0 = img.width, H0 = img.height, s = Math.min(1, 500 / Math.max(W0, H0));
  const W = Math.round(W0 * s), H = Math.round(H0 * s);
  const g = new Float32Array(W * H);
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) {
    const i = (Math.min(H0 - 1, Math.floor(y / s)) * W0 + Math.min(W0 - 1, Math.floor(x / s))) * 4;
    g[y * W + x] = 0.299 * img.data[i] + 0.587 * img.data[i + 1] + 0.114 * img.data[i + 2];
  }
  let straight = 0, total = 0;
  for (let y = 1; y < H - 1; y++) for (let x = 1; x < W - 1; x++) {
    const i = y * W + x;
    const gx = g[i - W + 1] + 2 * g[i + 1] + g[i + W + 1] - (g[i - W - 1] + 2 * g[i - 1] + g[i + W - 1]);
    const gy = g[i + W - 1] + 2 * g[i + W] + g[i + W + 1] - (g[i - W - 1] + 2 * g[i - W] + g[i - W + 1]);
    const m = Math.hypot(gx, gy);
    if (m < 120) continue;
    const a = Math.atan2(gy, gx) * 180 / Math.PI;
    const off = Math.min(...[0, 90, 180, -90, -180].map((t2) => Math.abs(a - t2)));
    total += m;
    if (off <= 3) straight += m;
  }
  const ratio = total ? straight / total : 1;
  const t = Math.min(1, 1600 / Math.max(W0, H0));
  const LW = Math.round(W0 * t), LH = Math.round(H0 * t);
  const L = new Float32Array(LW * LH);
  for (let y = 0; y < LH; y++) for (let x = 0; x < LW; x++) {
    const i = (Math.min(H0 - 1, Math.floor(y / t)) * W0 + Math.min(W0 - 1, Math.floor(x / t))) * 4;
    L[y * LW + x] = 0.299 * img.data[i] + 0.587 * img.data[i + 1] + 0.114 * img.data[i + 2];
  }
  const across = Math.round(LW * 0.4), down = Math.round(LH * 0.4);
  let lines = 0;
  for (let y = 1; y < LH - 1; y++) {
    let n = 0;
    for (let x = 0; x < LW; x++) {
      const i = y * LW + x;
      n = Math.abs(L[i + LW] - L[i - LW]) > 16 ? n + 1 : 0;
      if (n === across) lines++;
    }
  }
  for (let x = 1; x < LW - 1; x++) {
    let n = 0;
    for (let y = 0; y < LH; y++) {
      const i = y * LW + x;
      n = Math.abs(L[i + 1] - L[i - 1]) > 16 ? n + 1 : 0;
      if (n === down) lines++;
    }
  }
  return lines >= 3 ? Math.max(ratio, 0.5) : ratio;
}
function splitScreens(img) {
  const W0 = img.width, H0 = img.height, s = Math.min(1, 480 / Math.max(W0, H0));
  const W = Math.round(W0 * s), H = Math.round(H0 * s);
  const g = new Float32Array(W * H);
  for (let y = 0; y < H; y++) for (let x = 0; x < W; x++) {
    const i = (Math.min(H0 - 1, Math.floor(y / s)) * W0 + Math.min(W0 - 1, Math.floor(x / s))) * 4;
    g[y * W + x] = 0.299 * img.data[i] + 0.587 * img.data[i + 1] + 0.114 * img.data[i + 2];
  }
  const col = new Float32Array(W), row = new Float32Array(H);
  for (let y = 1; y < H - 1; y++) for (let x = 1; x < W - 1; x++) {
    const i = y * W + x;
    if (Math.abs(g[i + 1] - g[i - 1]) + Math.abs(g[i + W] - g[i - W]) > 45) {
      col[x]++;
      row[y]++;
    }
  }
  const pieces = (profile, len) => {
    const max = Math.max(...profile) || 1;
    const quiet = [...profile].map((v) => v < max * 0.04);
    const gaps = [];
    for (let k = 0; k < len; ) {
      if (!quiet[k]) {
        k++;
        continue;
      }
      let e = k;
      while (e < len && quiet[e]) e++;
      if (k > 0 && e < len && e - k >= len * 0.03) gaps.push((k + e) / 2);
      k = e;
    }
    const cuts = [0, ...gaps, len];
    const cells = [];
    for (let i = 1; i < cuts.length; i++) cells.push([cuts[i - 1], cuts[i]]);
    const kept = cells.filter(([a, b]) => b - a >= len / 8);
    const sizes = kept.map(([a, b]) => b - a);
    return kept.length >= 2 && Math.max(...sizes) / Math.min(...sizes) <= 1.8 ? kept : [[0, len]];
  };
  const across = pieces(col, W);
  if (across.length >= 2) return across.map(([a, b]) => ({ x: Math.round(a / s), y: 0, w: Math.round((b - a) / s), h: H0 }));
  return [{ x: 0, y: 0, w: W0, h: H0 }];
}

// measure-shot.js
var VERSIONS = { screens: 1, macro: 1, palette: 1, geometry: 2, styling: 1, straight: 2 };
var PARTS = Object.keys(VERSIONS);
function measureShot(whole2, only = PARTS) {
  const want = new Set(only);
  if (want.has("screens")) ["macro", "palette", "geometry", "styling"].forEach((p) => want.add(p));
  const out = { w: whole2.width, h: whole2.height, presentation: {}, versions: {} };
  const perScreen = ["macro", "palette", "geometry", "styling"].filter((p) => want.has(p));
  if (perScreen.length || want.has("screens")) {
    const cells = splitScreens(whole2);
    const each = cells.map((r) => {
      const cellImg = cells.length > 1 ? crop(whole2, r) : whole2;
      const e = {};
      if (want.has("screens")) {
        const sc = screen(cellImg);
        e.mockup = sc.rect ? 1 : 0;
        e.props = sc.props;
      }
      if (want.has("macro")) e.macro = macro(cellImg).features;
      if (want.has("palette")) e.palette = palette(cellImg).features;
      if (want.has("geometry") || want.has("styling")) {
        const geo = geometry(cellImg);
        if (want.has("geometry")) e.geometry = geo.features;
        if (want.has("styling")) e.styling = styling(cellImg, geo.blocks, geo.scale).features;
      }
      return e;
    });
    const avg = (part) => Object.fromEntries(Object.keys(each[0][part]).map((k) => [k, each.reduce((t, e) => t + (e[part][k] ?? 0), 0) / each.length]));
    for (const p of perScreen) out[p] = avg(p);
    if (want.has("screens")) {
      out.presentation.mockup = each.some((e) => e.mockup) ? 1 : 0;
      out.presentation.props = each.reduce((t, e) => t + e.props, 0) / each.length;
      out.presentation.screens = each.length;
    }
  }
  if (want.has("geometry")) out.presentation.zoom = geometry(whole2).features.text_scale;
  if (want.has("straight")) out.presentation.straight = straightness(whole2);
  for (const p of want) out.versions[p] = VERSIONS[p];
  return out;
}
var judgeable = (m) => m.presentation.straight >= 0.29 && m.geometry.blocks * 120 >= 10 && m.presentation.zoom <= 0.04;

// taste.js
var ADVICE = {
  "palette.contrast": ["soft contrast", "raise the contrast", "soften the contrast \u2014 fewer pure blacks against pure whites"],
  "styling.faint_text": ["quiet secondary text", "let secondary text step back (lighter greys)", "make faint text easier to read"],
  "geometry.blocks": ["enough content", "give it more substance \u2014 the screen feels empty", "cut content"],
  "palette.scheme_complementary": ["no clashing opposite hues", "", "avoid opposite hues fighting (e.g. neon against olive)"],
  "geometry.shared_left": ["shared left edges", "align more blocks to shared left edges", ""],
  "styling.weight_mix": ["one consistent type weight", "vary type weight more", "use fewer type weights"],
  "palette.flat_fill": ["flat fills", "use flat fills rather than gradients", ""],
  "macro.quadtree": ["enough detail", "", "simplify: less small detail"],
  "macro.colourfulness": ["restrained colour", "add some colour", "tone the colour down"],
  "palette.scheme_many": ["a varied palette", "", ""],
  "macro.sections": ["clear sections", "break it into clear sections", ""],
  "macro.largest_empty": ["no dead empty areas", "give it one generous empty area", "fill or shrink the large empty area"],
  "palette.scheme_mono": ["more than one hue", "", "add a second, harmonious hue"],
  "geometry.shared_any": ["alignment", "line more things up with each other", ""],
  "geometry.centred": ["shared centre lines", "centre related items on one axis", ""],
  "geometry.columns": ["a clear grid", "set things on a clearer grid of columns", ""],
  "macro.negative_space": ["room to breathe", "give it more room", "use the space better"],
  "macro.dominance": ["one clear hero", "let one element lead", ""],
  "palette.gradient": ["few gradients", "", "use fewer gradients"],
  "palette.ground_light": ["a light ground", "try a lighter background", "try a darker background"],
  "macro.colours": ["few colours", "", "use fewer colours"],
  "styling.tones": ["few tones", "", "use fewer tones"],
  "styling.disharmony": ["harmonious colour", "", "the colours clash \u2014 pull them into one family"],
  "styling.muddy": ["clean colour", "", "clean up muddy, greyed colours"],
  "macro.edge_density": ["calm detail", "", "calm it down: less fine detail and fewer edges"]
};
function tasteScore(img) {
  const m = measureShot(img);
  const x = taste_weights_default.names.map((n) => {
    if (n === "category.web") return m.w > m.h * 1.1 ? 1 : 0;
    const [part, k] = n.split(".");
    return m[part]?.[k] ?? 0;
  });
  const parts = x.map((v, j) => [taste_weights_default.names[j], (v - taste_weights_default.mean[j]) / (taste_weights_default.std[j] || 1) * taste_weights_default.w[j]]);
  const p = 1 / (1 + Math.exp(-(taste_weights_default.b + parts.reduce((s, [, v]) => s + v, 0))));
  const score = Math.round(100 * taste_weights_default.yours.filter((v) => v <= p).length / taste_weights_default.yours.length);
  const sorted = [...parts].sort((a, b) => Math.abs(b[1]) - Math.abs(a[1]));
  const toward = [], already = [];
  for (const [n, v] of sorted) {
    const a = ADVICE[n];
    if (!a || Math.abs(v) < 0.08) continue;
    const w = taste_weights_default.w[taste_weights_default.names.indexOf(n)];
    if (v < 0) {
      const says = w > 0 ? a[1] : a[2];
      if (says && toward.length < 5) toward.push(says);
    } else if (already.length < 4) already.push(a[0]);
  }
  return { score, judgeable: judgeable(m), toward, already, parts, measures: m };
}
export {
  alignment,
  allFeatures,
  census,
  censusPages,
  colourCheck,
  compare,
  contrast,
  contrastCheck,
  critique,
  damage,
  designScore,
  domFeatures,
  domReport,
  domSlips,
  elementFeatures,
  features,
  fixes,
  harmonize,
  hierarchyCheck,
  inspect,
  jitter,
  judgeable,
  look,
  lookAtScreen,
  lookOverlay,
  lookQuality,
  lookSummary,
  measure,
  measureShot,
  taste_weights_default as model,
  pageRoot,
  panel,
  pixels,
  preview,
  quality,
  readable,
  review,
  runSlips,
  slipDamage,
  slipProbability,
  sweep,
  tasteScore,
  tryFixes,
  typeCheck
};
