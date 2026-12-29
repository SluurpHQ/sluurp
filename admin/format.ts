import { pageLanguage } from "@/lib/locale"
/** Numbers as the admin shows them. */
export const fmt = {
  int: (n?: number) => (n ?? 0).toLocaleString(pageLanguage()),
  bytes: (n?: number) => {
    if (!n) return "0 B"
    const units = ["B", "KiB", "MiB", "GiB", "TiB"]
    const i = Math.min(units.length - 1, Math.floor(Math.log(n) / Math.log(1024)))
    return `${(n / 1024 ** i).toFixed(i ? 1 : 0)} ${units[i]}`
  },
  duration: (s: number) => {
    const d = Math.floor(s / 86400)
    const h = Math.floor((s % 86400) / 3600)
    const m = Math.floor((s % 3600) / 60)
    return d ? `${d}d ${h}h` : h ? `${h}h ${m}m` : `${m}m`
  },
  /** A time of day, from milliseconds since the epoch. */
  clock: (ms: number) => new Date(ms).toLocaleTimeString(pageLanguage(), { hour: "2-digit", minute: "2-digit" }),
}
