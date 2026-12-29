import { signal } from "@sluurp/twist/signals"

/**
 * A signal this browser remembers: read from `localStorage` once, written back on each change. For a reader's own
 * conveniences (a folded group, a list's width, a view), never for anything that must reach the server; a browser that
 * keeps nothing (a private window) starts from `start` each time.
 */
export function remembered<T>(key: string, start: T) {
  let first = start
  try {
    const kept = localStorage.getItem(key)
    const was = kept === null ? undefined : JSON.parse(kept)
    // Kept by another version in another shape: started afresh.
    if (was !== undefined && typeof was === typeof start && Array.isArray(was) === Array.isArray(start)) first = was as T
  } catch {}
  const s = signal<T>(first)
  const set = s.set.bind(s)
  s.set = (value: T) => {
    set(value)
    try {
      localStorage.setItem(key, JSON.stringify(value))
    } catch {}
  }
  return s
}
