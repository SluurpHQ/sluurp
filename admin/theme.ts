/**
 * How the admin looks, for this person in this browser: light, dark or as the computer is, and a theme (Sluurp's
 * palettes, shadcn's, or one made from a palette). Kept where the first admin kept them, so a choice made there holds.
 */
import { signal } from "@sluurp/twist/signals"
import { createTheme, switchTheme } from "@/lib/theme"

export type Appearance = "system" | "light" | "dark"
const APPEARANCE = "sluurp.admin.theme"

const kept = (): Appearance => {
  try {
    const v = localStorage.getItem(APPEARANCE)
    return v === "light" || v === "dark" ? v : "system"
  } catch {
    return "system"
  }
}

export const appearance = signal<Appearance>(kept())

/** The `dark` class the kit's styles answer to, following the computer unless this person chose. */
const paint = () => {
  const a = appearance.peek()
  document.documentElement.classList.toggle("dark", a === "dark" || (a === "system" && matchMedia("(prefers-color-scheme: dark)").matches))
}
matchMedia("(prefers-color-scheme: dark)").addEventListener("change", paint)

export function setAppearance(a: Appearance) {
  appearance.set(a)
  switchTheme(a === "system" ? null : a)
  paint()
  try {
    if (a === "system") localStorage.removeItem(APPEARANCE)
    else localStorage.setItem(APPEARANCE, a)
  } catch {}
}

export const theme = createTheme({ storageKey: "sluurp.admin.palette" })
