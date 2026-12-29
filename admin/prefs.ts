/**
 * The admin's layout, kept for each superuser on the server (`/_/prefs`), as the first admin kept it: the sidebar's
 * folded groups and what it leaves out. Another browser opens the same way.
 */
import { signal, type Signal } from "@sluurp/twist/signals"
import { api } from "./session"

let stored: Record<string, unknown> | null = null
const whenLoaded: (() => void)[] = []
let asked = false

/** Read once, after signing in; the prefs made before it are filled then. */
export function loadPrefs() {
  if (asked) return
  asked = true
  api()
    .send("/_/prefs", { method: "GET" })
    .then((p: Record<string, unknown>) => (stored = p ?? {}))
    .catch(() => (stored = {}))
    .finally(() => whenLoaded.splice(0).forEach((f) => f()))
}

/** Whether the layout has been read: before, each pref is its default. */
export const prefsRead = () => stored !== null
/** Run once the layout has been read (at once if it has). */
export const whenPrefs = (fn: () => void) => (stored ? fn() : void whenLoaded.push(fn))

const pending: Record<string, unknown> = {}
let timer: ReturnType<typeof setTimeout> | undefined
/** Written a moment after the last change: several clicks are one write. */
const save = (key: string, value: unknown) => {
  pending[key] = value
  clearTimeout(timer)
  timer = setTimeout(() => {
    const body = { ...pending }
    for (const k of Object.keys(pending)) delete pending[k]
    api().send("/_/prefs", { method: "PATCH", body }).catch(() => {})
  }, 600)
}

/** A signal kept in this superuser's layout under `key`: `initial` until it has been read, then what was kept. */
export function pref<T>(key: string, initial: T): Signal<T> & { change: (value: T) => void } {
  const value = signal<T>(initial)
  const take = () => {
    if (stored && key in stored) value.set(stored[key] as T)
  }
  if (stored) take()
  else whenLoaded.push(take)
  return Object.assign(value, {
    change: (next: T) => {
      value.set(next)
      save(key, next)
    },
  })
}

/** The sidebar's groups this person has folded (platform, extensions, collections, managed). */
export const sidebarFolded = pref<string[]>("admin.sidebar-folded", [])
/** The screens (by id) and groups (`group:<id>`) this person keeps out of the sidebar; Search still finds them. */
export const sidebarHidden = pref<string[]>("admin.sidebar-hidden", [])

export const toggle = (list: string[], id: string) => (list.includes(id) ? list.filter((x) => x !== id) : [...list, id])
