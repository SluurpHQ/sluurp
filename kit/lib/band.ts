import type { CSSProperties } from "react"

type Rgb = [number, number, number]

const hsl = ([r, g, b]: Rgb, lighten = 0) => {
  const [R, G, B] = [r / 255, g / 255, b / 255]
  const max = Math.max(R, G, B)
  const min = Math.min(R, G, B)
  const l = (max + min) / 2
  const d = max - min
  const s = d === 0 ? 0 : d / (1 - Math.abs(2 * l - 1))
  const h = d === 0 ? 0 : max === R ? ((G - B) / d) % 6 : max === G ? (B - R) / d + 2 : (R - G) / d + 4
  const L = Math.min(100, Math.max(0, l * 100 + lighten))
  return `hsl(${Math.round((h * 60 + 360) % 360)} ${Math.round(s * 100)}% ${Math.round(L)}%)`
}

const luminance = (rgb: Rgb) => {
  const [r, g, b] = rgb.map((v) => {
    const c = v / 255
    return c <= 0.04045 ? c / 12.92 : ((c + 0.055) / 1.055) ** 2.4
  }) as Rgb
  return 0.2126 * r + 0.7152 * g + 0.0722 * b
}

const contrast = (a: number, b: number) => (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05)

// The muted words on each side, whose contrast the band must keep.
const MUTED_ON_DARK = 0.62
const MUTED_ON_LIGHT = 0.08

/** The colour moved the least towards black or white for muted words on it to read (4.8:1), and which way. */
function readable(rgb: Rgb): { rgb: Rgb; light: boolean } {
  const towards = (to: number, t: number) => rgb.map((v) => v + (to - v) * t) as Rgb
  const needed = (to: number, words: number) => {
    for (let t = 0; t <= 1; t += 0.02) if (contrast(luminance(towards(to, t)), words) >= 4.8) return t
    return 1
  }
  const darken = needed(0, MUTED_ON_DARK)
  const lighten = needed(255, MUTED_ON_LIGHT)
  return darken <= lighten ? { rgb: towards(0, darken), light: false } : { rgb: towards(255, lighten), light: true }
}

const rgbOf = (colour: Rgb | string | null | undefined): Rgb | null => {
  if (Array.isArray(colour)) return colour
  const hex = String(colour ?? "").trim().replace(/^#/, "")
  const full = hex.length === 3 ? [...hex].map((c) => c + c).join("") : hex
  return /^[\da-f]{6}$/i.test(full) ? ([0, 2, 4].map((i) => parseInt(full.slice(i, i + 2), 16)) as Rgb) : null
}

/** A band of `colour` (a header, a hero), with the theme's words, accents and borders made to read on it. */
export function bandStyle(colour: Rgb | string | null | undefined): CSSProperties {
  const given = rgbOf(colour)
  if (!given) return {}
  const { rgb, light } = readable(given)
  return {
    background: hsl(rgb),
    color: "var(--foreground)",
    "--band": hsl(rgb),
    "--foreground": light ? "hsl(0 0% 10%)" : "hsl(0 0% 98%)",
    "--muted-foreground": light ? "hsl(0 0% 28%)" : "hsl(0 0% 84%)",
    "--accent": hsl(rgb, light ? -8 : 8),
    "--accent-foreground": light ? "hsl(0 0% 10%)" : "hsl(0 0% 98%)",
    "--border": hsl(rgb, light ? -12 : 12),
    "--primary": light ? "hsl(0 0% 12%)" : "hsl(0 0% 97%)",
    "--primary-foreground": light ? "hsl(0 0% 97%)" : hsl(rgb, -10),
  } as CSSProperties
}
