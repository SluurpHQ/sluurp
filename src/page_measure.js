// The page as numbers, for `measure_page`: each meaningful element's box, spacing, layout and type, then
// what clashes. Run in the page with the selector (or null) and how deep to go; returns text.
(sel, depth) => {
  const root = sel ? document.querySelector(sel) : document.body;
  if (!root) return `nothing matches ${sel}`;
  const px = (v) => Math.round(parseFloat(v) || 0);
  const box = (el) => { const r = el.getBoundingClientRect(); return { x: r.left, y: r.top + scrollY, w: r.width, h: r.height, r }; };
  const shown = (el) => { const cs = getComputedStyle(el); return cs.display !== "none" && cs.visibility !== "hidden" && +cs.opacity > 0 && !el.closest("[aria-hidden=true]"); };

  // Colours as the screen paints them, whatever their notation (oklch, color-mix…).
  const ink = document.createElement("canvas").getContext("2d", { willReadFrequently: true });
  const rgba = (c) => { ink.clearRect(0, 0, 1, 1); ink.fillStyle = "#000"; ink.fillStyle = c; ink.fillRect(0, 0, 1, 1); const d = ink.getImageData(0, 0, 1, 1).data; return [d[0], d[1], d[2], d[3] / 255]; };
  const lum = ([r, g, b]) => { const f = (v) => { v /= 255; return v <= 0.03928 ? v / 12.92 : ((v + 0.055) / 1.055) ** 2.4; }; return 0.2126 * f(r) + 0.7152 * f(g) + 0.0722 * f(b); };
  // What is painted under an element's middle: the first opaque colour in the stack there, or null over a
  // picture (a photo, a video, a background image), where contrast cannot be read from colours.
  const behind = (el) => {
    let r = el.getBoundingClientRect();
    // Only what is on screen can be asked about: brought there first.
    if (r.top + r.height / 2 < 0 || r.top + r.height / 2 >= innerHeight) { scrollTo(0, r.top + scrollY - innerHeight / 2); r = el.getBoundingClientRect(); }
    const x = Math.min(Math.max(r.left + r.width / 2, 0), innerWidth - 1), y = r.top + r.height / 2;
    const stack = y >= 0 && y < innerHeight ? document.elementsFromPoint(x, y) : [];
    const under = stack.length ? stack.slice(Math.max(0, stack.indexOf(el))) : [];
    for (let e = el; e; e = e.parentElement) if (!under.includes(e)) under.push(e);
    const layers = [];
    let base = null;
    for (const e of under) {
      if (/^(IMG|VIDEO|CANVAS|PICTURE)$/.test(e.tagName)) return null;
      const cs = getComputedStyle(e);
      if (cs.backgroundImage !== "none" && cs.backgroundImage.includes("url(") && !cs.backgroundImage.startsWith('url("data:image/svg')) return null;
      const c = rgba(cs.backgroundColor);
      if (c[3] > 0.9) { base = c; break; }
      if (c[3] > 0) layers.push(c);
    }
    base ??= rgba(getComputedStyle(document.documentElement).backgroundColor || "#fff");
    for (const l of layers.reverse()) base = [0, 1, 2].map((i) => l[i] * l[3] + base[i] * (1 - l[3])).concat(1);
    return base.map((v, i) => (i < 3 ? Math.round(v) : v));
  };
  const hex = (c) => "#" + c.slice(0, 3).map((v) => v.toString(16).padStart(2, "0")).join("");

  // The family actually drawn: the first in the stack the browser has.
  const family = (cs) => {
    for (const f of cs.fontFamily.split(",").map((s) => s.trim().replace(/^["']|["']$/g, ""))) {
      if (/^(serif|sans-serif|monospace|system-ui|ui-\w+|cursive|-apple-system)$/.test(f)) return f;
      try { if (document.fonts.check(`${cs.fontSize} "${f}"`) && [...document.fonts].some((x) => x.family.replace(/["']/g, "") === f && x.status === "loaded")) return f; } catch {}
      if (!document.fonts.check(`12px "${f}"`)) continue;
      if (![...document.fonts].some((x) => x.family.replace(/["']/g, "") === f)) return f; // a local font
    }
    return cs.fontFamily.split(",").pop().trim();
  };
  const ownText = (el) => [...el.childNodes].filter((n) => n.nodeType === 3).map((n) => n.textContent).join(" ").replace(/\s+/g, " ").trim();
  // Children as the layout has them: an element without a box of its own (display: contents) is its children.
  const laid = (el) => [...el.children].flatMap((c) => (getComputedStyle(c).display === "contents" ? laid(c) : [c])).filter(shown);
  // The nearest ancestor with a box.
  const holder = (el) => { let p = el.parentElement; while (p && getComputedStyle(p).display === "contents") p = p.parentElement; return p; };
  const name = (el) => el.tagName.toLowerCase() + (el.id ? `#${el.id}` : "") + (el.getAttribute("role") ? `[${el.getAttribute("role")}]` : "");

  // The tree, wrappers folded: an element with one child of the same box is that child.
  const lines = [];
  const walk = (el, level) => {
    if (lines.length > 260 || !shown(el)) return;
    const kids = laid(el);
    const b = box(el);
    if (b.w < 1 || b.h < 1) return;
    const cs = getComputedStyle(el);
    const only = kids.length === 1 && !ownText(el) ? box(kids[0]) : null;
    const fold = only && Math.abs(only.w - b.w) < 1 && Math.abs(only.h - b.h) < 1 && cs.display !== "flex" && cs.display !== "grid";
    if (fold && el !== root) return walk(kids[0], level);
    const bits = [`${name(el)} ${Math.round(b.x)},${Math.round(b.y)} ${Math.round(b.w)}×${Math.round(b.h)}`];
    if (cs.display.includes("flex")) bits.push(`flex ${cs.flexDirection}${cs.flexWrap === "wrap" ? " wrap" : ""}${px(cs.columnGap) || px(cs.rowGap) ? ` gap ${px(cs.rowGap)}/${px(cs.columnGap)}` : ""}`);
    if (cs.display.includes("grid")) bits.push(`grid ${cs.gridTemplateColumns.split(" ").length} cols${px(cs.rowGap) || px(cs.columnGap) ? ` gap ${px(cs.rowGap)}/${px(cs.columnGap)}` : ""}`);
    const pad = [cs.paddingTop, cs.paddingRight, cs.paddingBottom, cs.paddingLeft].map(px);
    if (pad.some(Boolean)) bits.push(`pad ${pad.join(" ")}`);
    if (cs.position === "absolute" || cs.position === "fixed" || cs.position === "sticky") bits.push(cs.position);
    const text = ownText(el);
    if (text) {
      const c = rgba(cs.color), bg = behind(el);
      bits.push(`"${text.slice(0, 48)}${text.length > 48 ? "…" : ""}" ${family(cs)} ${px(cs.fontSize)}/${px(cs.lineHeight) || "normal"} ${cs.fontWeight}${cs.fontStyle === "italic" ? " italic" : ""} ${hex(c)}${bg ? ` on ${hex(bg)}` : " on an image"}`);
    }
    if (el.tagName === "IMG") bits.push(`img ${el.naturalWidth}×${el.naturalHeight}${el.complete ? "" : " not loaded"}`);
    lines.push("  ".repeat(level) + bits.join(" · "));
    if (level < depth) for (const k of kids) walk(k, level + 1);
  };
  walk(root, 0);

  // What clashes, looked for over the whole part, at any depth.
  const all = [root, ...root.querySelectorAll("*")].filter(shown);
  const issues = [];
  const say = (kind, what) => { if (issues.length < 40) issues.push(`${kind}: ${what}`); };
  const label = (el) => { const t = (el.innerText || el.getAttribute("aria-label") || el.getAttribute("alt") || "").replace(/\s+/g, " ").trim().slice(0, 30); return `${name(el)}${t ? ` "${t}"` : ""}`; };
  const at = (b) => `at ${Math.round(b.x)},${Math.round(b.y)}`;

  // Text over text: the glyphs of two runs, neither inside the other.
  const runs = [];
  const tw = document.createTreeWalker(root, NodeFilter.SHOW_TEXT);
  for (let n; (n = tw.nextNode()) && runs.length < 800;) {
    if (!n.textContent.trim() || !shown(n.parentElement)) continue;
    const closed = n.parentElement.closest("details:not([open])");
    if (closed && !n.parentElement.closest("summary")) continue;
    const range = document.createRange(); range.selectNodeContents(n);
    for (const r of range.getClientRects()) if (r.width > 2 && r.height > 2) runs.push({ el: n.parentElement, t: n.textContent.trim().slice(0, 30), r });
  }
  const glyph = (r) => [r.top + r.height * 0.22, r.bottom - r.height * 0.22];
  const seen = new Set();
  for (let i = 0; i < runs.length; i++) for (let j = i + 1; j < runs.length; j++) {
    const a = runs[i], b = runs[j];
    if (a.el === b.el || a.el.contains(b.el) || b.el.contains(a.el)) continue;
    const w = Math.min(a.r.right, b.r.right) - Math.max(a.r.left, b.r.left);
    const [at1, ab1] = glyph(a.r), [bt1, bb1] = glyph(b.r);
    if (w > 3 && Math.min(ab1, bb1) - Math.max(at1, bt1) > 1 && !seen.has(a.el)) { seen.add(a.el); say("text over text", `"${a.t}" × "${b.t}" at ${Math.round(a.r.left)},${Math.round(a.r.top + scrollY)}`); }
  }

  // Controls on controls: two things to press, overlapping.
  const controls = all.filter((e) => e.matches("a[href],button,input,select,textarea,[role=button],[role=link],[tabindex]:not([tabindex='-1'])"));
  for (let i = 0; i < controls.length; i++) for (let j = i + 1; j < controls.length; j++) {
    const a = controls[i], b = controls[j];
    if (a.contains(b) || b.contains(a)) continue;
    const ra = a.getBoundingClientRect(), rb = b.getBoundingClientRect();
    const w = Math.min(ra.right, rb.right) - Math.max(ra.left, rb.left), h = Math.min(ra.bottom, rb.bottom) - Math.max(ra.top, rb.top);
    if (w > 2 && h > 2) say("control over control", `${label(a)} × ${label(b)} ${at(box(a))}`);
  }

  for (const el of all) {
    const cs = getComputedStyle(el), b = box(el);
    if (b.w < 1 || b.h < 1) continue;
    // Out of its parent, sideways, where the parent does not clip (a decoration placed on purpose is absolute).
    const p = holder(el);
    if (cs.display === "contents") continue;
    if (p && cs.position !== "absolute" && cs.position !== "fixed" && cs.transform === "none" && cs.rotate === "none" && cs.scale === "none" && cs.translate === "none" && getComputedStyle(p).overflowX === "visible") {
      const pr = p.getBoundingClientRect(), r = b.r;
      const out = Math.max(pr.left - r.left, r.right - pr.right);
      if (out > 2 && el.tagName !== "svg") say("spills out of its parent", `${label(el)} by ${Math.round(out)}px ${at(b)}`);
    }
    if (b.r.right > innerWidth + 1 && cs.position !== "fixed" && !el.closest("[style*=overflow],.overflow-hidden,.overflow-x-clip")) say("past the screen's edge", `${label(el)} by ${Math.round(b.r.right - innerWidth)}px ${at(b)}`);
    // Text cut by its box, without an ellipsis to say so.
    if (ownText(el) && (cs.overflow === "hidden" || cs.overflowX === "hidden") && el.scrollWidth > el.clientWidth + 1 && cs.textOverflow !== "ellipsis") say("text cut off", `${label(el)} ${at(b)}`);
    if (ownText(el) && px(cs.fontSize) < 12) say("text under 12px", `${label(el)} ${px(cs.fontSize)}px ${at(b)}`);
    if (controls.includes(el) && (b.w < 24 || b.h < 24) && el.tagName !== "A") say("small tap target", `${label(el)} ${Math.round(b.w)}×${Math.round(b.h)} ${at(b)}`);
    if (ownText(el)) {
      const bg = behind(el);
      if (bg) {
        const c = rgba(cs.color);
        const a = c[3], mix = c.slice(0, 3).map((v, i) => v * a + bg[i] * (1 - a));
        const [l1, l2] = [lum(mix), lum(bg)].sort((x, y) => y - x);
        const ratio = (l1 + 0.05) / (l2 + 0.05);
        const large = px(cs.fontSize) >= 24 || (px(cs.fontSize) >= 19 && +cs.fontWeight >= 700);
        if (ratio < (large ? 3 : 4.5)) say("weak contrast", `${label(el)} ${ratio.toFixed(1)}:1 (${hex(mix.map(Math.round))} on ${hex(bg)}) ${at(b)}`);
      }
    }
  }
  scrollTo(0, 0);
  return `${innerWidth}px wide, ${document.documentElement.scrollHeight}px tall${document.documentElement.scrollWidth > innerWidth ? `, ${document.documentElement.scrollWidth - innerWidth}px wider than the screen` : ""}\n${lines.join("\n")}\n${issues.length ? `\nClashes and problems (${issues.length}):\n${issues.join("\n")}` : "\nNo clashes found."}`;
}
