/**
 * An app's colours: one of shadcn/ui's themes, or a palette, painted over the
 * whole app as the kit's tokens.
 *
 *     import { createTheme, PalettePicker } from "sluurp/theme";
 *     const theme = createTheme({
 *       storageKey: "myapp.palette",
 *       bands: [".app-header"],
 *       onChoose: (p) => users.update(me.id, { palette: JSON.stringify(p ?? "") }),
 *     });
 *     theme.shared.set(schoolPalette);   // what everybody gets who has not chosen
 *     PalettePicker({ value: theme.mine, onChange: theme.choose, plain: () => "The school's", offered });
 *
 * Two layers: the person's own choice over a shared one (a school's, a
 * company's), over the stylesheet's. A choice is kept in this browser as
 * well as wherever the app keeps it, so the app is painted in it before
 * the account has loaded — no flash of somebody else's colours.
 *
 * A palette becomes every token the kit reads — background, card, muted,
 * border, primary, ring, the sidebar's — for light and dark separately, so
 * a choice holds in both. The status colours (red, green, amber) are left
 * alone: a palette is a look, not a meaning.
 *
 * `bands` are the selectors of a band of solid colour — a header — painted
 * in the palette's lead at its deepest, with everything standing in it
 * coloured as steps of lightness from that same colour.
 */

import { computed, effect, signal } from "@sluurp/twist/signals";
import { hexOfOklch, hslTriplet, paletteTheme } from "@/lib/palettes";
import type * as Themes from "@/lib/themes";

/** A palette as an app keeps it — a JSON list of hex — or nothing. */
/**
 * Light, dark, or as the system says (`null`), switched at once: every transition held while the colours
 * change, so the whole page does not fade between themes.
 */
export function switchTheme(value: "light" | "dark" | null) {
  const hold = document.createElement("style");
  hold.textContent = "*,*::before,*::after{transition:none!important}";
  document.head.append(hold);
  if (value) document.documentElement.dataset.theme = value;
  else delete document.documentElement.dataset.theme;
  // Rendered with the new colours while transitions are held, then let go.
  void getComputedStyle(document.documentElement).color;
  requestAnimationFrame(() => requestAnimationFrame(() => hold.remove()));
}

/** A shadcn/ui theme: every token, light and dark, as shadcn defines it. */
export interface ShadcnTheme {
  name: string;
  title: string;
  light: Record<string, string>;
  dark: Record<string, string>;
}

/** What a person can choose: a shadcn theme's name, or a palette. */
export type ThemeChoice = string | string[] | null;

/** What a theme's name looks like (whether there is one by it, the tables say once loaded). */
const NAME = /^[a-z0-9-]+$/;

/** The tables of themes, loaded once something needs them. */
let tables: Promise<typeof Themes> | null = null;
export const loadThemes = (): Promise<typeof Themes> => (tables ??= import("@/lib/themes"));

/** A choice as an app keeps it: JSON of a theme's name or a palette. */
export function readChoice(kept: string | null | undefined): ThemeChoice {
  try {
    const value = JSON.parse(kept || "null");
    if (typeof value === "string") return NAME.test(value) ? value : null;
  } catch {
    // A theme's bare name, as an earlier admin kept it.
    return kept && NAME.test(kept) ? kept : null;
  }
  return readPalette(kept);
}

export function readPalette(kept: string | null | undefined): string[] | null {
  try {
    const list = JSON.parse(kept || "null");
    return Array.isArray(list) && list.length >= 3 ? (list as string[]) : null;
  } catch {
    return null;
  }
}

/** The tokens a palette decides. */
const TOKENS = [
  "background", "foreground", "card", "card-foreground", "popover", "popover-foreground",
  "primary", "primary-foreground", "secondary", "secondary-foreground", "muted", "muted-foreground",
  "accent", "accent-foreground", "border", "input", "ring",
  "sidebar", "sidebar-foreground", "sidebar-accent", "sidebar-accent-foreground", "sidebar-border", "sidebar-ring",
];

/** The palette's tokens for one mode, as CSS custom properties. */
export function paletteTokens(palette: string[], mode: "light" | "dark"): string {
  const theme = paletteTheme(palette, mode);
  return TOKENS.filter((token) => theme[token]).map((token) => `--${token}: ${theme[token]};`).join(" ");
}

/**
 * A band of the palette's lead colour — dark in light mode, darker in dark
 * — and the tokens of what stands in it, as steps of lightness from it, so
 * a button's hover and a border read as the same colour lit differently.
 * `--band` is the band's own colour.
 */
export function bandTokens(palette: string[], mode: "light" | "dark"): string {
  return bandFrom(paletteTheme(palette, mode).primary!, mode);
}

/** A band from its colour (`#rrggbb`): see `bandTokens`. */
export function bandFrom(primary: string, mode: "light" | "dark"): string {
  const [hue, saturation = ""] = hslTriplet(primary).split(" ");
  const sat = Number.parseFloat(saturation) || 0;
  const deep = mode === "dark" ? 15 : 24;
  const step = (up: number, at = sat) => `hsl(${hue} ${Math.round(at)}% ${deep + up}%)`;
  return [
    `--band: ${step(0)};`,
    `--accent: ${step(9)};`,
    `--secondary: ${step(7)};`,
    `--border: ${step(13, sat * 0.7)};`,
    `--input: ${step(17, sat * 0.7)};`,
    `--ring: hsl(${hue} ${Math.round(Math.min(45, sat))}% 70%);`,
    `--foreground: hsl(${hue} ${Math.round(Math.min(30, sat))}% 97%);`,
    `--primary: hsl(${hue} ${Math.round(Math.min(30, sat))}% 96%);`,
    `--primary-foreground: ${step(-4)};`,
    // 86, not 78: a yellow-green band is lighter at the same lightness, and
    // its breadcrumb read at 4.2 to 1 there.
    `--muted-foreground: hsl(${hue} ${Math.round(Math.min(22, sat))}% 86%);`,
  ].join(" ");
}

/**
 * The whole rule for a palette: its tokens on `:root`, its bands on their
 * selectors, light and dark, following the system unless the page says
 * `data-theme`.
 */
export function themeCss(choice: string[] | ShadcnTheme, bands: string[] = []): string {
  const named = Array.isArray(choice) ? null : choice;
  const tokens = (mode: "light" | "dark") =>
    named ? Object.entries(named[mode]).map(([k, v]) => `--${k}: ${v};`).join(" ") : paletteTokens(choice as string[], mode);
  const bandOf = (mode: "light" | "dark") => (named ? bandFrom(hexOfOklch(named[mode].primary!), mode) : bandTokens(choice as string[], mode));
  const band = (mode: "light" | "dark", root: string) =>
    bands.map((selector) => `${root} ${selector} { ${bandOf(mode)} }`).join("\n");
  const dark = tokens("dark");
  return `:root { ${tokens("light")} }
${band("light", ":root")}
@media (prefers-color-scheme: dark) {
  :root:not([data-theme="light"]) { ${dark} }
  ${band("dark", ':root:not([data-theme="light"])')}
}
:root[data-theme="dark"] { ${dark} }
${band("dark", ':root[data-theme="dark"]')}`;
}

export interface ThemeOptions {
  /** Where this browser keeps the person's choice, for painting before sign-in. */
  storageKey: string;
  /** Selectors of bands of solid colour to paint from the palette's lead. */
  bands?: string[];
  /** Keep a choice wherever the app keeps it — on the account, say. */
  onChoose?: (choice: ThemeChoice) => void;
}

export function createTheme({ storageKey, bands = [], onChoose }: ThemeOptions) {
  const remembered = (key = storageKey): ThemeChoice => {
    try {
      return readChoice(localStorage.getItem(key));
    } catch {
      return null;
    }
  };
  /** This person's own choice, or nothing for the shared one. */
  const mine = signal<ThemeChoice>(remembered());
  /** Everybody's who has not chosen: a school's, a company's. Kept in this browser too, so the next visit is painted
   * in it at once rather than once it has been asked for again. */
  const sharedKey = `${storageKey}.shared`;
  const shared = signal<ThemeChoice>(remembered(sharedKey));
  /** What the app is painted with. */
  const painted = computed(() => mine() ?? shared());

  const choose = (choice: ThemeChoice) => {
    mine.set(choice);
    try {
      if (choice) localStorage.setItem(storageKey, JSON.stringify(choice));
      else localStorage.removeItem(storageKey);
    } catch {}
    onChoose?.(choice);
  };

  /** What was chosen elsewhere — the account, once it has loaded — without saving it again. */
  const adopt = (choice: ThemeChoice) => {
    mine.set(choice ?? remembered());
  };

  if (typeof document !== "undefined") {
    const rule = document.createElement("style");
    rule.dataset.sluurpTheme = storageKey;
    document.head.append(rule);
    // The first frame in what was painted last time, kept with the choice it was for: a named theme's tables come later.
    const lastKey = `${storageKey}.painted`;
    const said = (choice: ThemeChoice) => JSON.stringify(choice ?? null);
    try {
      const last = JSON.parse(localStorage.getItem(lastKey) || "null") as { choice: string; css: string } | null;
      if (last && last.choice === said(painted.peek())) rule.textContent = last.css;
    } catch {}
    const paint = (choice: ThemeChoice, css: string) => {
      rule.textContent = css;
      try {
        if (css) localStorage.setItem(lastKey, JSON.stringify({ choice: said(choice), css }));
        else localStorage.removeItem(lastKey);
      } catch {}
    };
    const themes = signal<typeof Themes | null>(null);
    effect(() => {
      const choice = painted();
      if (!choice) return paint(null, "");
      if (Array.isArray(choice)) return paint(choice, themeCss(choice, bands));
      const loaded = themes();
      // Until the tables are here, what was painted stays.
      if (!loaded) return void loadThemes().then((m) => themes.set(m));
      const named = loaded.shadcnTheme(choice);
      paint(choice, named ? themeCss(named, bands) : "");
    });
    effect(() => {
      const choice = shared();
      try {
        if (choice) localStorage.setItem(sharedKey, JSON.stringify(choice));
        else localStorage.removeItem(sharedKey);
      } catch {}
    });
  }

  return { mine, shared, painted, choose, adopt };
}
