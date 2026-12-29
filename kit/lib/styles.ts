/**
 * A site's style as a handful of choices, not a page of prose: typefaces, how big headings run, corner
 * radius, colours, how much room things get, borders and shadows, and whether sections move in. The kit
 * reads them, so any page of kit components takes a style at once, and moving a slider restyles it.
 *
 *     <Styled value={PRESETS.editorial}>…a page…</Styled>       (recipes.tsx)
 *     <Styled value={seeded(42)}>…</Styled>                     a style of its own, the same for the same seed
 *
 * Underneath, a style is a point on eight axes (`Axes`: room, voice, character, geometry, depth,
 * contrast, warmth, energy), turned into tokens by `styleOf` with rules that keep any point readable.
 * The presets are points (`POINTS`), an industry is a region (`INDUSTRIES`), and `seeded` picks a
 * point at random, inside a region when given one.
 */
import { paletteTokens } from "@/lib/theme";
import { shadcnTheme, THEMES } from "@/lib/themes";

export interface Style {
  /** Headings' typeface, as a CSS font stack. */
  heading: string;
  /** Body text's typeface. */
  body: string;
  /** Big numbers' typeface (stats, prices, anything marked `data-figure`); the headings' when not said. */
  figures?: string;
  /** How heavy headings are: 400 to 900. */
  weight: number;
  /** Letter spacing of headings, in em: below 0 tighter, above looser. */
  tracking: number;
  /** Headings in capitals. */
  caps: boolean;
  /** How large headings run against body text: 0.8 to 1.3. */
  scale: number;
  /** Corner radius, in rem. */
  radius: number;
  /** The colours: one of the kit's themes by name, or a palette of hex colours. */
  colours: string | string[];
  /** How much room sections and blocks get: 0.6 (dense) to 1.4 (airy). */
  density: number;
  /** Border width, in px. */
  border: number;
  /** Cards and buttons: a soft shadow, a hard offset one, or none. */
  shadow: "soft" | "hard" | "none";
  /** Sections fade and rise in as they come into view. */
  motion: boolean;
  /** Always light, or always dark, whatever the reader's device prefers; left out, it follows the device. */
  scheme?: "light" | "dark";
}

const SANS = "ui-sans-serif, system-ui, -apple-system, 'Segoe UI', sans-serif";
const GROTESK = "'Helvetica Neue', Helvetica, Arial, sans-serif";
const SERIF = "'Iowan Old Style', 'Palatino Linotype', Palatino, Georgia, serif";
const DIDONE = "Didot, 'Bodoni 72', 'Bodoni MT', 'Times New Roman', serif";
const MONO = "ui-monospace, 'SF Mono', 'Cascadia Code', Consolas, monospace";
const ROUNDED = "ui-rounded, 'SF Pro Rounded', 'Nunito', 'Varela Round', system-ui, sans-serif";

/** The typefaces a style may use: system ones, so nothing is fetched. */
export const TYPEFACES: Record<string, string> = { sans: SANS, grotesk: GROTESK, serif: SERIF, didone: DIDONE, mono: MONO, rounded: ROUNDED };

/**
 * A style as a point on eight axes, each from 0 to 1, one slider each. Every named style is one such
 * point, every industry a region of them, and any point in between is a style too.
 */
export interface Axes {
  /** Dense (0) to airy (1): the room sections and blocks get. */
  room: number;
  /** Quiet (0) to loud (1): how big and heavy headings are. */
  voice: number;
  /** Technical (0) to classic (1): monospace and grotesque, through sans, to serif and didone. */
  character: number;
  /** Square (0) to round (1): corners and pills. */
  geometry: number;
  /** Flat (0) to layered (1): shadows and borders. */
  depth: number;
  /** Soft (0) to stark (1): how hard the lines and colours are. */
  contrast: number;
  /** Cool (0) to warm (1): the neutrals' and accent's temperature. */
  warmth: number;
  /** Still (0) to lively (1): motion and playfulness. */
  energy: number;
}

export const AXES: (keyof Axes)[] = ["room", "voice", "character", "geometry", "depth", "contrast", "warmth", "energy"];

/** What each end of an axis is called, for its slider. */
export const AXIS_ENDS: Record<keyof Axes, [string, string]> = {
  room: ["Dense", "Airy"], voice: ["Quiet", "Loud"], character: ["Technical", "Classic"], geometry: ["Square", "Round"],
  depth: ["Flat", "Layered"], contrast: ["Soft", "Stark"], warmth: ["Cool", "Warm"], energy: ["Still", "Lively"],
};

const clamp = (n: number) => Math.min(1, Math.max(0, n));
const step = (n: number, by: number) => Math.round(n / by) * by;

/** The kit's themes by temperature and hardness: picked when no brand colour is given. */
const THEME_BY = { cool: { soft: "mist", stark: "neutral" }, mid: { soft: "zinc", stark: "neutral" }, warm: { soft: "taupe", stark: "stone" } };

/**
 * The style at a point: tokens from axes, with the rules that keep any point readable. A serif or
 * didone heads a plain body unless the page is airy enough to read in serif; heavy headings track
 * tighter; stark and layered makes hard shadows and thick borders, with square corners; capitals only
 * for a quiet, classic voice. `brand`: a colour theme by name, or a palette of hex colours.
 */
export function styleOf(x: Axes, { brand }: { brand?: string | string[] } = {}): Style {
  const v = Object.fromEntries(AXES.map((k) => [k, clamp(x[k] ?? 0.5)])) as unknown as Axes;
  const c = v.character;
  const heading = c < 0.1 ? MONO : c < 0.35 ? GROTESK : c < 0.62 ? (v.geometry > 0.85 && v.energy > 0.6 ? ROUNDED : SANS) : c < 0.85 ? SERIF : DIDONE;
  const body = heading === MONO ? MONO : heading === ROUNDED ? ROUNDED : heading === GROTESK ? GROTESK : c > 0.7 && v.room > 0.6 && heading === SERIF ? SERIF : SANS;
  const classic = heading === SERIF || heading === DIDONE;
  const weight = step(classic ? 400 + v.voice * 200 : 450 + v.voice * 450, 50);
  const hard = v.contrast > 0.8 && v.depth > 0.6;
  const temp = v.warmth < 0.35 ? "cool" : v.warmth > 0.65 ? "warm" : "mid";
  return {
    heading,
    body,
    weight,
    tracking: step(heading === MONO ? 0 : classic && v.voice < 0.4 ? 0.01 : -0.01 - v.voice * 0.03, 0.005),
    caps: heading === DIDONE && v.voice < 0.4 && v.energy < 0.4,
    scale: step(0.85 + v.voice * 0.4, 0.05),
    radius: hard ? 0 : step(Math.pow(v.geometry, 1.3) * 1.5, 0.125),
    colours: brand ?? THEME_BY[temp][v.contrast > 0.6 ? "stark" : "soft"],
    density: step(0.65 + v.room * 0.7, 0.05),
    border: hard ? 2 : 1,
    shadow: hard ? "hard" : v.depth < 0.3 ? "none" : "soft",
    motion: v.energy > 0.3,
  };
}

const at = (room: number, voice: number, character: number, geometry: number, depth: number, contrast: number, warmth: number, energy: number): Axes =>
  ({ room, voice, character, geometry, depth, contrast, warmth, energy });

/** The named styles, as points, each with its own colours when the kit's themes don't fit it. */
export const POINTS = {
  minimal: { title: "Minimal", axes: at(0.75, 0.45, 0.45, 0.5, 0.35, 0.55, 0.45, 0.4) },
  scandinavian: { title: "Scandinavian", axes: at(0.95, 0.3, 0.5, 0.35, 0.1, 0.3, 0.4, 0.25), brand: "mist" },
  swiss: { title: "Swiss grid", axes: at(0.55, 0.8, 0.25, 0, 0, 0.75, 0.3, 0.2), brand: ["#111111", "#e30613", "#f2f2f2"] },
  editorial: { title: "Editorial", axes: at(0.8, 0.55, 0.75, 0.15, 0.1, 0.5, 0.7, 0.3), brand: "stone" },
  luxury: { title: "Luxury", axes: at(0.95, 0.2, 0.95, 0, 0.05, 0.35, 0.75, 0.15), brand: ["#1c1917", "#a8875b", "#f5f0e8"] },
  lifestyle: { title: "Lifestyle", axes: at(0.85, 0.35, 0.7, 0.65, 0.15, 0.35, 0.8, 0.45), brand: "taupe" },
  corporate: { title: "Corporate", axes: at(0.5, 0.55, 0.45, 0.35, 0.5, 0.6, 0.35, 0.35), brand: "blue" },
  clinical: { title: "Clinical", axes: at(0.65, 0.4, 0.5, 0.5, 0.4, 0.65, 0.2, 0.15), brand: "teal" },
  tech: { title: "Tech", axes: at(0.5, 0.6, 0.3, 0.35, 0.15, 0.7, 0.15, 0.4), brand: "zinc" },
  playful: { title: "Playful", axes: at(0.55, 0.8, 0.55, 0.95, 0.6, 0.55, 0.7, 0.95), brand: "violet" },
  brutal: { title: "Neobrutalism", axes: at(0.45, 0.95, 0.25, 0, 0.85, 0.95, 0.6, 0.2), brand: ["#111111", "#ffde59", "#fffaf0"] },
  terminal: { title: "Terminal", axes: at(0.35, 0.45, 0, 0.15, 0.1, 0.8, 0.1, 0.3), brand: ["#0b0f0c", "#22c55e", "#0f1a12"] },
} satisfies Record<string, { title: string; axes: Axes; brand?: string | string[] }>;

type Preset = Style & { title: string };

/** The named styles, made from their points: each by its name, and any name asked for (which may be none). */
export const PRESETS = Object.fromEntries(
  Object.entries(POINTS).map(([k, p]) => [k, { ...styleOf(p.axes, { brand: (p as { brand?: string | string[] }).brand }), title: p.title }]),
) as { [K in keyof typeof POINTS]: Preset } & Partial<Record<string, Preset>>;

/**
 * A kind of business as a region of the axes (a low and a high for each), the colours it suits, the
 * layout it usually needs, and what its pages must say. `seeded` picks a point inside it.
 */
export interface Industry {
  title: string;
  low: Partial<Axes>;
  high: Partial<Axes>;
  brands: string[];
  /** The recipe (see recipes.tsx) its site starts from. */
  recipe: string;
  /** What its pages must say, in plain words: a checklist for a person and an agent alike. */
  must: string[];
}

export const INDUSTRIES: Record<string, Industry> = {
  medical: { title: "Medical and care", low: { room: 0.55, contrast: 0.55 }, high: { voice: 0.5, energy: 0.3, depth: 0.5 }, brands: ["teal", "sky", "blue", "emerald"], recipe: "launch", must: ["Named doctors and their credentials", "Booking and contact in view on every page", "Plain words, no jargon", "Opening hours and how to get there"] },
  finance: { title: "Finance", low: { contrast: 0.55 }, high: { energy: 0.4, geometry: 0.6, warmth: 0.5 }, brands: ["blue", "indigo", "emerald", "zinc"], recipe: "saas", must: ["Licence and regulator", "Fees in full", "How money is kept safe", "Risk warning where it applies"] },
  lifestyle: { title: "Lifestyle, beauty and wellness", low: { room: 0.7, warmth: 0.55 }, high: { voice: 0.6, depth: 0.4 }, brands: ["taupe", "rose", "stone", "amber"], recipe: "launch", must: ["Pictures first", "Prices", "Booking"] },
  food: { title: "Food and drink", low: { warmth: 0.6, energy: 0.4 }, high: { contrast: 0.8 }, brands: ["orange", "amber", "red", "lime"], recipe: "launch", must: ["Opening hours", "Menu with prices", "Where to find you", "How to order or book"] },
  education: { title: "Education", low: { room: 0.6 }, high: { energy: 0.6, depth: 0.5 }, brands: ["blue", "emerald", "violet", "amber"], recipe: "school", must: ["How to visit", "Admissions and dates", "What pupils learn", "Words from parents"] },
  architecture: { title: "Architecture and design", low: { room: 0.6, contrast: 0.5 }, high: { energy: 0.35, depth: 0.25 }, brands: ["neutral", "stone", "zinc"], recipe: "agency", must: ["Projects first", "Who works there", "How to get in touch"] },
  tech: { title: "Tech and software", high: { warmth: 0.45, character: 0.55 }, low: { contrast: 0.5 }, brands: ["zinc", "violet", "indigo", "sky"], recipe: "saas", must: ["What it does, in one line", "A picture of the product", "Pricing", "Where the docs are"] },
  shop: { title: "Shop", low: { room: 0.45 }, high: { depth: 0.6 }, brands: ["neutral", "rose", "orange", "emerald"], recipe: "launch", must: ["Products with prices", "Delivery and returns", "Reviews"] },
};

/**
 * A palette from a Coolors link (`https://coolors.co/264653-2a9d8f-e9c46a`, or its palette page): the
 * colours are in the address, so pasting the link is enough. Null when it holds none.
 */
export function paletteFromLink(link: string): string[] | null {
  const hexes = (link.split(/[/?#]/).find((part) => /^([0-9a-f]{6}-){1,9}[0-9a-f]{6}$/i.test(part)) ?? "").split("-").filter(Boolean);
  return hexes.length >= 2 ? hexes.map((h) => `#${h.toLowerCase()}`) : null;
}

/** A number from a seed, the same each time: mulberry32. */
function random(seed: number) {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = a;
    t = Math.imul(t ^ (t >>> 15), t | 1);
    t ^= t + Math.imul(t ^ (t >>> 7), t | 61);
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

/** A point for a seed: anywhere, or inside an industry's region. The same seed, the same point. */
export function seededAxes(seed: number, industry?: Industry): Axes {
  const r = random(seed);
  return Object.fromEntries(AXES.map((k) => {
    const lo = industry?.low[k] ?? 0, hi = industry?.high[k] ?? 1;
    return [k, Math.round((lo + r() * Math.max(0, hi - lo)) * 100) / 100];
  })) as unknown as Axes;
}

/** A style of its own for a seed (inside an industry's region, with one of its colours, when given). */
export function seeded(seed: number, industry?: Industry): Style {
  const brands = industry?.brands ?? THEMES.map((t) => t.name);
  return styleOf(seededAxes(seed, industry), { brand: brands[Math.floor(random(seed + 1)() * brands.length)] });
}

/** The style as custom properties, for an element's `style`. */
export function styleVars(s: Style): string {
  return [
    `--sans:${s.body}`,
    `--heading:${s.heading}`,
    `--figures:${s.figures ?? "var(--heading)"}`,
    `--heading-weight:${s.weight}`,
    `--heading-tracking:${s.tracking}em`,
    `--heading-case:${s.caps ? "uppercase" : "none"}`,
    `--type-scale:${s.scale}`,
    `--radius:${s.radius}rem`,
    `--density:${s.density}`,
    `--border-width:${s.border}px`,
    `--motion:${s.motion ? 1 : 0}`,
    `font-family:var(--sans)`,
  ].join(";");
}

/** The colours' tokens for one mode, as custom properties. */
export function colourTokens(colours: Style["colours"], mode: "light" | "dark"): string {
  if (typeof colours === "string") {
    const named = shadcnTheme(colours);
    return named ? Object.entries(named[mode]).map(([k, v]) => `--${k}: ${v};`).join(" ") : "";
  }
  return paletteTokens(colours, mode);
}

/**
 * The rules a styled element needs, for its `data-style`: its colours (light and dark), and how the
 * kit's headings, sections, borders and shadows read the style. Put in a `<style>` beside it.
 */
export function styleCss(s: Style, id: string): string {
  const at = `[data-style="${id}"]`;
  const dark = colourTokens(s.colours, "dark");
  const hard = s.shadow === "hard";
  const light = colourTokens(s.colours, "light");
  const modes = s.scheme
    ? `${at} { color-scheme: ${s.scheme}; }\n`
    : `@media (prefers-color-scheme: dark) { :root:not([data-theme="light"]) ${at} { ${dark} } }\n:root[data-theme="dark"] ${at} { ${dark} }\n`;
  return `${at} { ${s.scheme === "dark" ? dark : light} background: var(--background); color: var(--foreground); }
${modes}${at} :is(h1, h2, h3) { font-family: var(--heading); font-weight: var(--heading-weight); letter-spacing: var(--heading-tracking); text-transform: var(--heading-case); }
${at} blockquote[data-display] { font-family: var(--heading); }
${at} [data-figure] { font-family: var(--figures); font-weight: var(--heading-weight); font-variant-numeric: lining-nums tabular-nums; }
${at} h1[data-display]:not([data-pane] *) { font-size: clamp(calc(2.25rem * var(--type-scale)), calc((1.2rem + 4.5cqi) * var(--type-scale)), calc(3.75rem * var(--type-scale))); line-height: 1.05; text-wrap: balance; }
${at} h2[data-display]:not([data-pane] *) { font-size: clamp(calc(1.875rem * var(--type-scale)), calc((1.4rem + 2cqi) * var(--type-scale)), calc(2.25rem * var(--type-scale))); line-height: 1.1; text-wrap: balance; }
${at} section[data-section] { padding-block: calc(clamp(3rem, 2.25rem + 3cqi, 4.5rem) * var(--density)); }
${at} section[data-section] > div { gap: calc(3rem * var(--density)); }
${at} :is(.border, .border-t, .border-b, .border-l, .border-r) { border-width: 0; border-style: solid; }
${at} .border { border-width: var(--border-width); }
${at} .border-t { border-top-width: var(--border-width); }
${at} .border-b { border-bottom-width: var(--border-width); }
${s.radius === 0 ? `${at} [class*="rounded"]:not(.rounded-full), ${at} :is(button, [data-size]).rounded-full { border-radius: 0; }` : ""}
${s.shadow === "none" ? `${at} :is(.shadow-xs, .shadow-sm, .shadow, .shadow-md, .shadow-lg, .shadow-xl) { box-shadow: none; }` : ""}
${hard ? `${at} :is(.shadow-xs, .shadow-sm, .shadow, .shadow-md, .shadow-lg, .shadow-xl, .rounded-2xl.border, .rounded-3xl.border) { box-shadow: 4px 4px 0 var(--foreground); }
${at} :is(.border, .border-t, .border-b) { border-color: var(--foreground); }` : ""}`;
}
