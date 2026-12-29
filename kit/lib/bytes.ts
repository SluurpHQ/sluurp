/** A size in bytes as people read it: `1.2 MB`, `840 kB`, `0 B` (powers of 1000, as file managers show them). */
export function bytes(size: unknown): string {
  const n = Number(size) || 0
  if (!n) return "0 B"
  const units = ["B", "kB", "MB", "GB", "TB"]
  const step = Math.min(Math.floor(Math.log10(n) / 3), units.length - 1)
  const value = n / 1000 ** step
  return `${value >= 10 || step === 0 ? Math.round(value) : value.toFixed(1)} ${units[step]}`
}
