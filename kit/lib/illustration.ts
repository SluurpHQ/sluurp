/**
 * Illustrations, drawn as SVG from a few choices and a seed: the same seed draws the same picture.
 *
 *     illustrate("characters", { seed: 7, colours: ["#6512ff", "#1d1d1f", "#e3d214", "#f07b3a"] })
 *  *
 * The kinds are the ones good product pages draw again and again: geometric characters on a ground
 * line, one-line faces over a flat circle, organic blobs (for backdrops and photo masks), and the small
 * marks that finish a page (sparkles, rings, dot grids, squiggles, scalloped badges), plus a fan of
 * shaded capsules. Each answers SVG text, for a page, a file or `illustrate` over MCP.
 */

export type Kind = "characters" | "face" | "blob" | "sparkle" | "rings" | "dots" | "squiggle" | "scallop" | "capsules";

export interface Options {
  seed?: number;
  /** Fill colours, in order of use. */
  colours?: string[];
  /** Lines and faces. */
  ink?: string;
  width?: number;
  height?: number;
  /** For a face: happy, calm, sad or surprised. */
  mood?: "happy" | "calm" | "sad" | "surprised";
  /** How many: characters, dots across, rings, capsules. */
  count?: number;
  /** A soft contact shadow and a top light on solid shapes. */
  shade?: boolean;
}

const DEFAULT = ["#6512ff", "#1d1d1f", "#e3d214", "#f07b3a"];

/** A small seeded random generator (mulberry32). */
function random(seed: number) {
  let a = seed >>> 0 || 1;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

const r1 = (n: number) => Math.round(n * 10) / 10;
const svg = (w: number, h: number, body: string, defs = "") =>
  `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${w} ${h}" width="${w}" height="${h}" fill="none">${defs ? `<defs>${defs}</defs>` : ""}${body}</svg>`;

/** Is a colour dark (so a face on it is drawn in white)? */
function dark(hex: string) {
  const m = hex.replace("#", "").match(/^([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})/i);
  if (!m) return false;
  const [r, g, b] = m.slice(1).map((x) => parseInt(x, 16) / 255) as [number, number, number];
  return 0.2126 * r + 0.7152 * g + 0.0722 * b < 0.35;
}

/** A smooth closed path through points (Catmull-Rom as cubic Béziers). */
function smooth(points: [number, number][]) {
  const n = points.length;
  let d = `M${r1(points[0]![0])} ${r1(points[0]![1])}`;
  for (let i = 0; i < n; i++) {
    const [p0, p1, p2, p3] = [points[(i - 1 + n) % n]!, points[i]!, points[(i + 1) % n]!, points[(i + 2) % n]!];
    const c1 = [p1[0] + (p2[0] - p0[0]) / 6, p1[1] + (p2[1] - p0[1]) / 6] as const;
    const c2 = [p2[0] - (p3[0] - p1[0]) / 6, p2[1] - (p3[1] - p1[1]) / 6] as const;
    d += ` C${r1(c1[0])} ${r1(c1[1])} ${r1(c2[0])} ${r1(c2[1])} ${r1(p2[0])} ${r1(p2[1])}`;
  }
  return d + "Z";
}

/** An organic blob's path, centred in a box: for a backdrop or `clip-path: path(…)` on a photo. */
export function blobPath(seed = 1, w = 400, h = 400, wobble = 0.22, points = 7) {
  const rnd = random(seed);
  const pts: [number, number][] = [];
  for (let i = 0; i < points; i++) {
    const a = (i / points) * Math.PI * 2 + rnd() * 0.3;
    const k = 1 - wobble + rnd() * wobble * 2;
    pts.push([w / 2 + Math.cos(a) * (w / 2) * 0.9 * k, h / 2 + Math.sin(a) * (h / 2) * 0.9 * k]);
  }
  return smooth(pts);
}

/**
 * Geometric characters on a ground line, composed as a good illustrator does: a tall tower at the back, a
 * shorter block beside it, a big dome in front, an arch to the side (a fifth, small, when asked), each
 * overlapping the next by a fifth to a third; the seed varies their proportions, colours and faces.
 */
function characters(o: Required<Pick<Options, "seed" | "colours" | "ink" | "width" | "height">> & Options) {
  const rnd = random(o.seed);
  const { width: w, height: h } = o;
  const ground = h * 0.94;
  const j = (n: number, by = 0.06) => n + (rnd() - 0.5) * by * 2;
  // Back to front: x and width as shares of the width, height as a share of the height.
  const slots = [
    { kind: "tower", x: j(0.26), cw: j(0.25, 0.03), ch: j(0.78, 0.06) },
    { kind: "block", x: j(0.47), cw: j(0.17, 0.02), ch: j(0.56, 0.06) },
    { kind: "arch", x: j(0.6, 0.04), cw: j(0.2, 0.02), ch: j(0.46, 0.05) },
    { kind: "dome", x: j(0.06, 0.03), cw: j(0.44, 0.03), ch: 0 },
    { kind: "pebble", x: j(0.8, 0.03), cw: j(0.13, 0.02), ch: j(0.22, 0.03) },
  ];
  // Fewer keep the strongest (tower, dome, arch, then block and pebble), still drawn back to front.
  const keep = ["tower", "dome", "arch", "block", "pebble"].slice(0, Math.max(2, Math.min(5, o.count ?? 4)));
  slots.splice(0, slots.length, ...slots.filter((m) => keep.includes(m.kind)));
  // Colours: neighbours never alike.
  // Colours: each its own while there are enough, turned by the seed.
  const turn = Math.floor(rnd() * o.colours.length);
  const fills = slots.map((_, i) => o.colours[(i + turn) % o.colours.length]);
  let defs = "";
  let body = o.shade ? `<ellipse cx="${r1(w / 2)}" cy="${r1(ground + 2)}" rx="${r1(w * 0.42)}" ry="${r1(h * 0.02)}" fill="${o.ink}" opacity=".1"/>` : "";
  slots.forEach((m, i) => {
    const x = m.x * w, cw = m.cw * w;
    const ch = m.kind === "dome" ? cw / 2 : m.ch * h;
    const top = ground - ch;
    const shape =
      m.kind === "dome" ? `<path d="M${r1(x)} ${r1(ground)} A${r1(cw / 2)} ${r1(cw / 2)} 0 0 1 ${r1(x + cw)} ${r1(ground)}Z"`
      : m.kind === "arch" || m.kind === "pebble" ? `<path d="M${r1(x)} ${r1(ground)} V${r1(top + cw / 2)} A${r1(cw / 2)} ${r1(cw / 2)} 0 0 1 ${r1(x + cw)} ${r1(top + cw / 2)} V${r1(ground)}Z"`
      : `<rect x="${r1(x)}" y="${r1(top)}" width="${r1(cw)}" height="${r1(ch)}"`;
    if (o.shade) {
      defs += `<linearGradient id="l${i}" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#fff" stop-opacity=".25"/><stop offset=".45" stop-color="#fff" stop-opacity="0"/><stop offset="1" stop-color="#000" stop-opacity=".12"/></linearGradient>`;
      body += `${shape} fill="${fills[i]}"/>${shape} fill="url(#l${i})"/>`;
    } else body += `${shape} fill="${fills[i]}"/>`;
    // A face, off-centre so it looks somewhere, sized to its shape.
    const fg = dark(fills[i]!) ? "#fff" : o.ink;
    const look = m.kind === "dome" ? 0 : rnd() < 0.5 ? -1 : 1;
    const size = Math.max(5, Math.min(cw * 0.05, 9));
    const gap = Math.max(12, cw * 0.17);
    const fx = x + cw / 2 + look * cw * 0.14;
    const fy = m.kind === "dome" ? ground - ch * 0.45 : m.kind === "arch" || m.kind === "pebble" ? top + cw * 0.42 : top + Math.min(ch * 0.12, 34);
    const ringed = rnd() < 0.4 && m.kind !== "dome";
    for (const s2 of [-1, 1]) {
      const ex = fx + s2 * gap;
      body += ringed
        ? `<circle cx="${r1(ex)}" cy="${r1(fy)}" r="${r1(size * 1.4)}" fill="#fff"/><circle cx="${r1(ex + look * size * 0.35)}" cy="${r1(fy)}" r="${r1(size * 0.7)}" fill="${o.ink}"/>`
        : `<circle cx="${r1(ex)}" cy="${r1(fy)}" r="${r1(size)}" fill="${fg}"/>`;
    }
    const sw = r1(Math.max(3, size * 0.75));
    if (m.kind === "dome") body += `<path d="M${r1(fx - gap * 0.45)} ${r1(fy + size * 2.4)} Q${r1(fx)} ${r1(fy + size * 4.6)} ${r1(fx + gap * 0.45)} ${r1(fy + size * 2.4)}" fill="${fg}" stroke="${fg}" stroke-width="${sw}" stroke-linejoin="round"/>`;
    else if (m.kind === "tower") body += `<path d="M${r1(fx)} ${r1(fy - size)} V${r1(fy + size * 3)}" stroke="${fg}" stroke-width="${r1(size * 1.1)}"/>`;
    else if (m.kind === "arch") body += `<path d="M${r1(fx + look * gap * 0.2)} ${r1(fy + size * 3)} H${r1(look > 0 ? x + cw + cw * 0.28 : x - cw * 0.28)}" stroke="${o.ink}" stroke-width="${sw}"/>`;
    else if (m.kind === "pebble") body += `<path d="M${r1(fx - gap * 0.4)} ${r1(fy + size * 2.6)} Q${r1(fx)} ${r1(fy + size * 3.8)} ${r1(fx + gap * 0.4)} ${r1(fy + size * 2.6)}" stroke="${fg}" stroke-width="${sw}" stroke-linecap="round"/>`;
  });
  return svg(w, h, body, defs);
}

/** A face in one loose line, over a flat circle; the line overshoots it. */
function face(o: Required<Pick<Options, "seed" | "colours" | "ink" | "width" | "height">> & Options) {
  const rnd = random(o.seed);
  const { width: w, height: h } = o;
  const cx = w / 2, cy = h * 0.55, r = Math.min(w, h) * 0.36;
  const k = r / 100;
  const ink = o.ink;
  const line = (d: string) => `<path d="${d}" stroke="${ink}" stroke-width="${r1(4.5 * k + 1)}" stroke-linecap="round" stroke-linejoin="round"/>`;
  const p = (x: number, y: number) => `${r1(cx + x * k)} ${r1(cy + y * k)}`;
  let body = `<circle cx="${cx}" cy="${r1(cy)}" r="${r1(r)}" fill="${o.colours[0]}"/>`;
  // Hair: a loop or a sweep above the head, past the circle.
  body += rnd() < 0.5
    ? line(`M${p(-55, -78)} C${p(-10, -110)} ${p(40, -100)} ${p(60, -86)} C${p(80, -120)} ${p(30, -150)} ${p(26, -118)} C${p(24, -96)} ${p(70, -96)} ${p(84, -112)}`)
    : line(`M${p(-80, -70)} C${p(-40, -112)} ${p(40, -118)} ${p(92, -88)}`) + line(`M${p(-40, -82)} C${p(-10, -96)} ${p(30, -98)} ${p(60, -86)}`);
  const mood = o.mood ?? "happy";
  // Eyes: dots when open, arcs when calm.
  if (mood === "calm") body += line(`M${p(-42, -12)} Q${p(-30, -4)} ${p(-18, -12)}`) + line(`M${p(18, -12)} Q${p(30, -4)} ${p(42, -12)}`);
  else {
    const er = mood === "surprised" ? 6 : 5;
    body += `<circle cx="${r1(cx - 30 * k)}" cy="${r1(cy - 14 * k)}" r="${r1(er * k + 1)}" fill="${ink}"/><circle cx="${r1(cx + 30 * k)}" cy="${r1(cy - 14 * k)}" r="${r1(er * k + 1)}" fill="${ink}"/>`;
  }
  // A nose like a hook.
  body += line(`M${p(4, -10)} C${p(-2, 10)} ${p(-6, 22)} ${p(4, 26)} C${p(10, 28)} ${p(14, 24)} ${p(14, 20)}`);
  // The mouth carries the mood.
  body += mood === "happy" ? line(`M${p(-48, 34)} Q${p(0, 82)} ${p(52, 30)}`)
    : mood === "calm" ? line(`M${p(-26, 52)} Q${p(4, 60)} ${p(30, 50)}`)
    : mood === "sad" ? line(`M${p(-30, 62)} Q${p(0, 40)} ${p(30, 62)}`)
    : `<ellipse cx="${r1(cx)}" cy="${r1(cy + 52 * k)}" rx="${r1(12 * k)}" ry="${r1(16 * k)}" stroke="${ink}" stroke-width="${r1(4.5 * k + 1)}"/>`;
  return svg(w, h, body);
}

/** A four-point sparkle. */
const sparklePath = (cx: number, cy: number, s: number) =>
  `M${r1(cx)} ${r1(cy - s)} C${r1(cx + s * 0.12)} ${r1(cy - s * 0.12)} ${r1(cx + s * 0.12)} ${r1(cy - s * 0.12)} ${r1(cx + s)} ${r1(cy)} C${r1(cx + s * 0.12)} ${r1(cy + s * 0.12)} ${r1(cx + s * 0.12)} ${r1(cy + s * 0.12)} ${r1(cx)} ${r1(cy + s)} C${r1(cx - s * 0.12)} ${r1(cy + s * 0.12)} ${r1(cx - s * 0.12)} ${r1(cy + s * 0.12)} ${r1(cx - s)} ${r1(cy)} C${r1(cx - s * 0.12)} ${r1(cy - s * 0.12)} ${r1(cx - s * 0.12)} ${r1(cy - s * 0.12)} ${r1(cx)} ${r1(cy - s)}Z`;

/** Capsules fanned around a centre, each shaded as if lit from the top left. */
function capsules(o: Required<Pick<Options, "seed" | "colours" | "ink" | "width" | "height">> & Options) {
  const { width: w, height: h } = o;
  const n = o.count ?? 9;
  const cx = w / 2, cy = h * 0.9;
  const len = Math.min(w / 3.4, h / 1.9), thick = len * 0.3;
  const base = o.colours[0] ?? "#ffffff";
  const defs = `<linearGradient id="cap" x1="0" y1="0" x2="1" y2="1"><stop offset="0" stop-color="#fff"/><stop offset=".55" stop-color="${base}"/><stop offset="1" stop-color="#bdbdbd"/></linearGradient><filter id="soft" x="-30%" y="-30%" width="160%" height="160%"><feDropShadow dx="3" dy="6" stdDeviation="6" flood-color="#000" flood-opacity=".14"/></filter>`;
  let body = "";
  for (let i = 0; i < n; i++) {
    const a = -165 + (150 / (n - 1)) * i;
    const rad = (a * Math.PI) / 180;
    const x = cx + Math.cos(rad) * len * 1.05, y = cy + Math.sin(rad) * len * 1.05;
    body += `<rect x="${r1(-len / 2)}" y="${r1(-thick / 2)}" width="${r1(len)}" height="${r1(thick)}" rx="${r1(thick / 2)}" fill="url(#cap)" filter="url(#soft)" transform="translate(${r1(x)} ${r1(y)}) rotate(${r1(a)})"/>`;
  }
  return svg(w, h, body, defs);
}

/** Small marks: sparkles, rings, a dot grid, a squiggle, a scalloped badge. */
function marks(kind: Kind, o: Required<Pick<Options, "seed" | "colours" | "ink" | "width" | "height">> & Options) {
  const rnd = random(o.seed);
  const { width: w, height: h } = o;
  const c = o.colours[0] ?? o.ink;
  switch (kind) {
    case "sparkle": {
      const n = o.count ?? 3;
      let body = "";
      for (let i = 0; i < n; i++) body += `<path d="${sparklePath(w * (0.2 + 0.6 * rnd()), h * (0.2 + 0.6 * rnd()), Math.min(w, h) * (i === 0 ? 0.28 : 0.1 + rnd() * 0.08))}" fill="${o.colours[i % o.colours.length] ?? c}"/>`;
      return svg(w, h, body);
    }
    case "rings": {
      const n = o.count ?? 5;
      const r = Math.min(w, h) / 2 - 2;
      let body = "";
      for (let i = 0; i < n; i++) body += `<circle cx="${w / 2}" cy="${h / 2}" r="${r1(r * (1 - i / n))}" stroke="${c}" stroke-width="${r1(r / n / 2.2)}"/>`;
      return svg(w, h, body);
    }
    case "dots": {
      const n = o.count ?? 6;
      const step = Math.min(w, h) / n;
      let body = "";
      for (let y = 0; y < n; y++) for (let x = 0; x < n; x++) body += `<circle cx="${r1(step * (x + 0.5))}" cy="${r1(step * (y + 0.5))}" r="${r1(step * 0.18)}" fill="${c}"/>`;
      return svg(w, h, body);
    }
    case "squiggle": {
      const n = o.count ?? 5;
      const amp = h * 0.28;
      let d = `M4 ${h / 2}`;
      const seg = (w - 8) / n;
      for (let i = 0; i < n; i++) d += ` q${r1(seg / 2)} ${r1((i % 2 ? 1 : -1) * amp * (0.8 + rnd() * 0.4))} ${r1(seg)} 0`;
      return svg(w, h, `<path d="${d}" stroke="${c}" stroke-width="${r1(Math.max(4, h * 0.12))}" stroke-linecap="round" stroke-linejoin="round"/>`);
    }
    default: {
      // A scalloped badge: a circle with a wavy edge.
      const n = o.count ?? 14;
      const r = Math.min(w, h) / 2 - 4;
      const pts: [number, number][] = [];
      for (let i = 0; i < n * 2; i++) {
        const a = (i / (n * 2)) * Math.PI * 2;
        const k = i % 2 ? 0.88 : 1;
        pts.push([w / 2 + Math.cos(a) * r * k, h / 2 + Math.sin(a) * r * k]);
      }
      return svg(w, h, `<path d="${smooth(pts)}" fill="${c}"/>`);
    }
  }
}

/** The illustration as SVG text. */
export function illustrate(kind: Kind, options: Options = {}): string {
  const o = {
    ...options,
    seed: options.seed ?? 1,
    colours: options.colours?.length ? options.colours : DEFAULT,
    ink: options.ink ?? "#1d1d1f",
    width: options.width ?? (kind === "characters" ? 480 : kind === "squiggle" ? 240 : 320),
    height: options.height ?? (kind === "characters" ? 360 : kind === "squiggle" ? 48 : 320),
  };
  switch (kind) {
    case "characters": return characters(o);
    case "face": return face(o);
    case "capsules": return capsules(o);
    case "blob": return svg(o.width, o.height, `<path d="${blobPath(o.seed, o.width, o.height)}" fill="${o.colours[0]}"/>`);
    default: return marks(kind, o);
  }
}
