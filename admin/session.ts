/**
 * Who is signed in, to which project, and what the project holds. The sign-in is kept apart from the apps' (an app
 * on the same origin keeps its own under `sluurp.auth.<project>`), and is the one the old admin kept: signed in
 * there is signed in here.
 */
import { signal } from "@sluurp/twist/signals"
import { Sluurp } from "@sluurp/client"

/** A collection as `/api/collections` lists it. */
export type Field = { name: string; type: string; required?: boolean; options?: Record<string, unknown>; [k: string]: unknown }
export type Collection = { name: string; type?: string; fields: Field[]; rules?: Record<string, string | null>; system?: boolean; [k: string]: unknown }

export const adminKey = (name: string) => `sluurp.admin.auth.${name}`
const remembered = () => {
  try {
    return localStorage.getItem("sluurp.admin.project") ?? "default"
  } catch {
    return "default"
  }
}

export const project = signal(remembered())
export const client = signal(new Sluurp("", { project: project(), storageKey: adminKey(project()) }))
export const api = () => client.peek()

/** The superuser signed in: their address, or "" when nobody is. */
export const who = signal("")
/** Whether the first sign-in check is done: until then nothing is drawn but a blank page. */
export const booted = signal(false)
export const projects = signal<string[]>([])
export const collections = signal<Collection[]>([])
/** Records in each collection, as they are counted. */
export const counts = signal(new Map<string, number>())
/** What the server says of itself: its version, whether it signs its own superuser in, previews. */
export const health = signal<{ version?: string; installed?: boolean; autoLogin?: boolean; preview?: Record<string, boolean> }>({})

/** A message for the toaster: what went wrong, or what was done. */
export type Said = { message: string; kind: "error" | "success" | "info"; action?: { label: string; onClick: () => void } }
export const SAID = "sluurp-admin:said"
export const say = (said: Said) => dispatchEvent(new CustomEvent<Said>(SAID, { detail: said }))
export const notify = (message: string, action?: Said["action"]) => say({ message, kind: "success", action })
export const complain = (e: unknown) => say({ message: explain(e), kind: "error" })
/** What went wrong, as one sentence. */
export const explain = (e: unknown) => {
  const text = e instanceof Error ? e.message : String(e)
  return text ? text.charAt(0).toUpperCase() + text.slice(1) : "Something went wrong."
}

export async function loadProjects() {
  const { items } = await api().send("/projects")
  projects.set(items)
}

export async function loadCollections() {
  const { items } = await api().send("/collections")
  collections.set(items)
  // Counts after the list: one page-of-one each, not something the sidebar should wait for.
  const next = new Map(counts.peek())
  await Promise.all(
    (items as Collection[]).map(async (c) => {
      try {
        const { totalItems } = await api().send(`/collections/${c.name}/records`, { query: { perPage: 1 } })
        next.set(c.name, totalItems)
      } catch {
        // A collection the caller may not list shows no count.
      }
    }),
  )
  counts.set(next)
}

/** Whether the stored token is one the server still takes (`/collections` is a superuser's, so it checks both). */
async function tokenWorks() {
  if (!api().authStore.isValid) return false
  try {
    await api().send("/collections")
    return true
  } catch {
    api().authStore.clear()
    return false
  }
}

/** Signed in as a superuser: who, then what the project holds. */
export async function signedIn() {
  who.set((api().authStore.record as { email?: string } | null)?.email ?? "superuser")
  await loadCollections()
  // Outside agents (through the MCP server) given the admin's tools, once somebody is signed in.
  void import("./agent/tools").then((m) => m.startAgents())
}

/** At start: the stored sign-in if it still works; on this machine in development, the server's own. */
export async function boot() {
  try {
    health.set(await api().health().catch(() => ({})))
    await loadProjects().catch(() => {})
    if (!(await tokenWorks()) && health.peek().autoLogin) {
      try {
        const out = await api().send("/_dev/signin", { method: "POST" })
        if (out?.token) api().authStore.save(out.token, out.record)
      } catch {
        // Nobody to sign in in this project.
      }
    }
    if (await tokenWorks()) await signedIn()
  } finally {
    booted.set(true)
  }
}

export async function switchProject(name: string) {
  project.set(name)
  try {
    localStorage.setItem("sluurp.admin.project", name)
  } catch {
    // A private window: the choice lasts the visit.
  }
  client.set(new Sluurp("", { project: name, storageKey: adminKey(name) }))
  collections.set([])
  counts.set(new Map())
  who.set("")
  // Each project signs its own tokens: switching may mean signing in again.
  if (await tokenWorks()) await signedIn()
}

export function signOut() {
  api().authStore.clear()
  who.set("")
  collections.set([])
}
