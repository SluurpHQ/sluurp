/**
 * The Translations screen's state: the app's strings, a key a row and a locale a column, each cell a signal of its
 * own so a save (ours or somebody else's) redraws one cell, not the grid. Work happens in a session: every change a
 * draft, shown to whoever else has it open, published at once by applying it. The published table is read-only.
 *
 * Presence is the socket topic `i18n:<session>`, shared with the in-page editor: `editing` {key, locale, who, name}
 * on focus, `idle` {who} on leaving, `typing` {key, locale, text, who} before the save (shown to the others, never
 * stored), `saved` once a save lands, and `reverted` when a draft is taken out.
 */
import { computed, signal, type Signal } from "@sluurp/twist/signals"
import { Sluurp } from "@sluurp/client"

import { adminKey, api, complain, notify, project, who } from "../../session"
import { tr } from "../../i18n"

export type Session = { id: string; name: string; status: "open" | "applied" | "discarded"; created_by?: string; created_at?: string; link?: string }
export type Peer = { who: string; name: string }
export type Cell = { text: string | null; draft: boolean; by?: string; editors: Peer[]; typing: (Peer & { text: string }) | null }

export const sessions = signal<Session[]>([])
/** The session open here; "" is the published table. */
export const selected = signal("")
export const locales = signal<string[]>([])
export const keys = signal<string[]>([])
let keySet = new Set<string>()
export const loaded = signal(false)
/** Bumped when the table is read again, so counts and rows start over. */
export const generation = signal(0)
export const info = signal({ file: false, writable: false, translator: false })
export const apps = signal<{ value: string; label: string }[]>([])

/**
 * Which app's words: the one at `/` (`""`), one mounted at `/<name>/`, or this dashboard (`_admin`). Each has its own
 * table; the server tells them apart by the app a call says it comes from.
 */
const TARGET_KEY = "sluurp.admin.i18n.app"
export const target = signal(
  (() => {
    try {
      return localStorage.getItem(TARGET_KEY) ?? ""
    } catch {
      return ""
    }
  })(),
)

/** The client the screen translates through: the project's, speaking as the chosen app. */
let tclient: { key: string; client: Sluurp } | null = null
const tapi = (): Sluurp => {
  const key = `${project()}\n${target()}`
  if (tclient?.key !== key) tclient = { key, client: new Sluurp("", { project: project(), storageKey: adminKey(project()), app: target() }) }
  return tclient.client
}

const cells = new Map<string, Signal<Cell>>()
export const cid = (key: string, locale: string) => `${key}\n${locale}`
const blank = (): Cell => ({ text: null, draft: false, editors: [], typing: null })
export const cellOf = (id: string) => {
  let cell = cells.get(id)
  if (!cell) {
    cell = signal(blank())
    cells.set(id, cell)
  }
  return cell
}
const patch = (id: string, change: (c: Cell) => Cell) => cellOf(id).update(change)

/** Published is read-only for everyone: changes go through a session. */
export const editable = computed(() => selected() !== "")
/** The row with the focus, which a filter must not take away mid-sentence. */
export const focusedKey = signal<string | null>(null)

/** This tab, as the others see it. Per tab: one person may have two open. */
const me = `t${Math.random().toString(36).slice(2, 10)}`
export const myName = () => who() || "superuser"
const topicOf = (session: string) => `i18n:${session}`
/** A key as it goes over the session's topic: with its app, as `sluurp/i18n` sends it. */
const scopeOf = () => (target() && target() !== "_admin" ? `${target()}::` : "")

/* Loading. */

export async function loadApps() {
  const { items } = await tapi().send("/i18n/apps")
  apps.set(items.map((a: { app: string }) => ({ value: a.app, label: a.app === "_admin" ? tr("This dashboard") : a.app ? `/${a.app}/` : tr("The app at /") })))
  if (!items.some((a: { app: string }) => a.app === target())) pickApp("")
}

export function pickApp(app: string) {
  if (app === target.peek()) return
  target.set(app)
  try {
    localStorage.setItem(TARGET_KEY, app)
  } catch {
    // Remembered for this visit only.
  }
  selected.set("")
  live?.socket.close()
  live = null
  void loadTranslations()
}

/** The latest read of the sessions wins: an earlier one answered late is old. */
let sessionsAsked = 0
async function loadSessions() {
  const asked = ++sessionsAsked
  const { items } = await tapi().send("/i18n/sessions")
  if (asked === sessionsAsked && JSON.stringify(items) !== JSON.stringify(sessions.peek())) sessions.set(items)
}

async function loadTable() {
  const session = selected.peek()
  const out = await tapi().send("/i18n", { query: { session } })
  if (session !== selected.peek()) return
  const table = out.table ?? {}
  const list: string[] = table.locales ?? []
  cells.clear()
  peerCell.clear()
  const found: string[] = []
  for (const [key, entry] of Object.entries(table)) {
    if (key === "locales" || !entry || typeof entry !== "object") continue
    found.push(key)
    for (const [locale, text] of Object.entries(entry as Record<string, string>)) {
      if (!list.includes(locale)) list.push(locale)
      cells.set(cid(key, locale), signal({ ...blank(), text: text === "" ? null : text }))
    }
  }
  for (const d of out.drafts ?? []) {
    if (!found.includes(d.key)) found.push(d.key)
    cells.set(cid(d.key, d.locale), signal({ ...blank(), text: d.text || null, draft: true, by: d.by }))
  }
  keySet = new Set(found)
  info.set({ file: out.file, writable: out.writable, translator: out.translator })
  // English first, the language the words are written in; the rest as they are.
  locales.set([...list.filter((l) => l === "en"), ...list.filter((l) => l !== "en")])
  keys.set(found)
  loaded.set(true)
  generation.update((n) => n + 1)
}

export async function loadTranslations() {
  try {
    if (!apps.peek().length) void loadApps()
    connect()
    void findAppOrigin()
    await loadSessions()
    if (selected.peek() && !sessions.peek().some((s) => s.id === selected.peek() && s.status === "open")) return choose("")
    await loadTable()
  } catch (e) {
    complain(e)
  }
}

export function choose(session: string) {
  const socket = live?.socket
  const before = selected.peek()
  if (socket && before) {
    socket.emit(topicOf(before), "idle", { who: me })
    socket.leave(topicOf(before))
  }
  selected.set(session)
  loaded.set(false)
  if (socket && session) socket.join(topicOf(session))
  loadTable().catch(complain)
}

/* The socket. */

type Socket = ReturnType<Sluurp["socket"]>
let live: { socket: Socket; client: Sluurp } | null = null
/** who -> the cell they are in */
const peerCell = new Map<string, string>()
/** who -> the account the socket says sent it, to notice them leaving */
const peerFrom = new Map<string, string>()

function movePeer(peer: string, name: string | null, to: string | null) {
  const from = peerCell.get(peer)
  if (from && from !== to) patch(from, (c) => ({ ...c, editors: c.editors.filter((e) => e.who !== peer), typing: c.typing?.who === peer ? null : c.typing }))
  if (to && name !== null) {
    peerCell.set(peer, to)
    if (from !== to) patch(to, (c) => ({ ...c, editors: [...c.editors.filter((e) => e.who !== peer), { who: peer, name }] }))
  } else {
    peerCell.delete(peer)
    peerFrom.delete(peer)
  }
}
const peerName = (peer: string) => {
  const at = peerCell.get(peer)
  return (at && cellOf(at).peek().editors.find((e) => e.who === peer)?.name) || "someone"
}
const addKeyLocally = (key: string) => {
  keySet.add(key)
  keys.update((list) => [...list, key])
}

function onEmit(message: any) {
  if (!selected.peek() || message.topic !== topicOf(selected.peek())) return
  const data = { ...(message.data ?? {}) }
  // Another app's entry, in the same session: not one of these rows.
  if (typeof data.key === "string") {
    const mine = scopeOf()
    if (mine ? !data.key.startsWith(mine) : data.key.includes("::")) return
    data.key = data.key.slice(mine.length)
  }
  const peer = data.who
  if (!peer || peer === me) return
  if (message.from) peerFrom.set(peer, message.from)
  const name = String(data.name ?? peerName(peer))
  const text = typeof data.text === "string" && data.text !== "" ? data.text : null
  if (message.event === "editing" && data.key && data.locale) movePeer(peer, name, cid(data.key, data.locale))
  else if (message.event === "idle") movePeer(peer, null, null)
  else if (message.event === "reverted" && data.key && data.locale) patch(cid(data.key, data.locale), (c) => ({ ...c, text, draft: false, by: undefined, typing: null }))
  else if (message.event === "saved" && data.key && data.locale) {
    if (!keySet.has(data.key)) addKeyLocally(data.key)
    patch(cid(data.key, data.locale), (c) => ({ ...c, text, draft: true, by: name, typing: c.typing?.who === peer ? null : c.typing }))
  } else if (message.event === "typing" && data.key && data.locale) {
    const id = cid(data.key, data.locale)
    if (peerCell.get(peer) !== id) movePeer(peer, name, id)
    if (!keySet.has(data.key)) addKeyLocally(data.key)
    patch(id, (c) => ({ ...c, typing: { who: peer, name, text: String(data.text ?? "") } }))
  }
}

/** Somebody's last socket left the topic: whatever they were on, they are not. */
function onPresence(message: any) {
  if (!selected.peek() || message.topic !== topicOf(selected.peek())) return
  const here = new Set((message.members ?? []).map((m: { id: string }) => m.id))
  for (const [peer, from] of [...peerFrom]) if (!here.has(from)) movePeer(peer, null, null)
}

function onRecord(event: any) {
  const record = event.record ?? {}
  if (event.collection === "_translation_sessions") {
    void loadSessions()
    if (record.id && record.id === selected.peek() && record.status && record.status !== "open") {
      notify(tr("Session “{0}” is {1}: showing what is published", record.name, record.status))
      choose("")
    }
    return
  }
  if (event.collection !== "_translations") return
  const { session = "", key, locale } = record
  // No key: many rows changed at once (a file read in whole): the table read again.
  if (!key) return void loadTable()
  if (!locale) return
  if (session !== "" && session !== selected.peek()) return
  if (!keySet.has(key)) addKeyLocally(key)
  if (!locales.peek().includes(locale)) locales.update((l) => [...l, locale])
  const id = cid(key, locale)
  const text: string | null = event.action === "delete" || !record.text ? null : record.text
  if (session !== "") {
    if (event.action === "delete") return
    patch(id, (c) => ({ ...c, text, draft: true, by: record.updated_by, typing: c.typing && c.typing.text === (text ?? "") ? null : c.typing }))
  } else {
    // A published change shows through unless this session has drafted over it.
    patch(id, (c) => (c.draft ? c : { ...c, text }))
  }
}

/** One socket for the screen, made again when the project (the client) changes. */
function connect() {
  const now = tapi()
  if (live && live.client === now) return
  live?.socket.close()
  const socket = now.socket({ subscribe: ["_translations", "_translation_sessions"] })
  socket.on("record", onRecord)
  socket.on("emit", onEmit)
  socket.on("presence", onPresence)
  // A session opened while this socket was still connecting was told to nobody: read again once in.
  socket.on("joined", () => {
    if (live?.socket !== socket) return
    void loadSessions()
    if (selected.peek()) void loadTable()
  })
  live = { socket, client: now }
  if (selected.peek()) socket.join(topicOf(selected.peek()))
}

export function say(event: string, data: Record<string, unknown>) {
  const session = selected.peek()
  const wired = typeof data.key === "string" ? { ...data, key: scopeOf() + data.key } : data
  if (session && live) live.socket.emit(topicOf(session), event, { ...wired, who: me })
}
addEventListener("pagehide", () => say("idle", {}))

/* Writing. */

export async function put(key: string, locale: string, text: string | null) {
  const session = selected.peek()
  await tapi().send("/i18n/entries", { method: "PUT", body: { session, key, locale, text } })
  if (session !== selected.peek()) return
  say("saved", { key, locale, text: text ?? "", name: myName() })
  patch(cid(key, locale), (c) => ({ ...c, text, draft: session !== "", by: session ? myName() : c.by }))
}

/** A cell's draft taken out of the session: back to what is published. The others are told; a delete sends no event. */
export async function revert(key: string, locale: string) {
  const session = selected.peek()
  if (!session) return null
  const { text } = await tapi().send("/i18n/entries", { method: "DELETE", body: { session, key, locale } })
  if (session !== selected.peek()) return null
  const value = typeof text === "string" && text !== "" ? text : null
  patch(cid(key, locale), (c) => ({ ...c, text: value, draft: false, by: undefined }))
  say("reverted", { key, locale, text: value ?? "" })
  return value
}

export async function createSession(name: string) {
  const made: Session = await tapi().send("/i18n/sessions", { method: "POST", body: { name } })
  await loadSessions()
  choose(made.id)
}

export async function applySession() {
  const id = selected.peek()
  if (!id) return
  const { applied } = await tapi().send(`/i18n/sessions/${encodeURIComponent(id)}/apply`, { method: "POST", body: {} })
  notify(applied === 1 ? tr("1 entry published") : tr("{0} entries published", applied))
  await loadSessions()
  choose("")
}

export async function discardSession() {
  const id = selected.peek()
  if (!id) return
  const { discarded } = await tapi().send(`/i18n/sessions/${encodeURIComponent(id)}/discard`, { method: "POST", body: {} })
  notify(discarded === 1 ? tr("1 draft thrown away") : tr("{0} drafts thrown away", discarded))
  await loadSessions()
  choose("")
}

export async function addKey(key: string, locale: string, text: string) {
  await tapi().send("/i18n/entries", { method: "PUT", body: { session: selected.peek(), key, locale, text: text || null } })
  say("saved", { key, locale, text, name: myName() })
  if (!keySet.has(key)) addKeyLocally(key)
  if (!locales.peek().includes(locale)) locales.update((l) => [...l, locale])
  patch(cid(key, locale), (c) => ({ ...c, text: text || null, draft: selected.peek() !== "", by: myName() }))
}

export async function exportFile() {
  const url = new URL("/api/i18n/export", location.href)
  if (selected.peek()) url.searchParams.set("session", selected.peek())
  if (target.peek()) url.searchParams.set("app", target.peek())
  url.searchParams.set("project", project.peek())
  const token = api().authStore.token
  const res = await fetch(url, { headers: token ? { Authorization: `Bearer ${token}` } : {} })
  if (!res.ok) throw new Error(tr("Export failed: {0}", res.status))
  const link = document.createElement("a")
  link.href = URL.createObjectURL(await res.blob())
  link.download = "i18n.json"
  link.click()
  setTimeout(() => URL.revokeObjectURL(link.href), 1000)
}

/* What is shown. */

export const search = signal("")
export const missingOnly = signal(false)
export const draftsOnly = signal(false)
/** The languages shown; none chosen is all of them. */
export const shownLocales = signal<string[]>([])

export const visible = computed(() => {
  const all = keys()
  const q = search().trim().toLowerCase()
  const missing = missingOnly()
  const drafts = draftsOnly() && selected() !== ""
  if (!q && !missing && !drafts) return all
  const list = locales()
  const keep = focusedKey()
  return all.filter((key) => {
    if (key === keep) return true
    const row = list.map((l) => cellOf(cid(key, l))())
    if (missing && !row.some((c) => !c.text)) return false
    if (drafts && !row.some((c) => c.draft)) return false
    if (q && !key.toLowerCase().includes(q) && !row.some((c) => (c.text ?? "").toLowerCase().includes(q))) return false
    return true
  })
})

export const counts = computed(() => {
  generation()
  const list = locales()
  let missing = 0
  let drafts = 0
  for (const key of keys()) {
    for (const locale of list) {
      const c = cellOf(cid(key, locale))()
      if (c.draft) drafts++
      else if (!c.text) missing++
    }
  }
  return { keys: keys().length, missing, drafts }
})

/**
 * Where the app is: this origin, unless an app bound to this project answers on a host of its own, since `/` here
 * would be some other app.
 */
export const appOrigin = signal(location.origin)
async function findAppOrigin() {
  try {
    const { registered } = await api().send("/apps")
    const mine = (registered ?? []).find((a: { project: string; host?: string }) => a.project === project.peek() && a.host)
    if (!mine) return
    const port = mine.host.includes(":") || !location.port ? "" : `:${location.port}`
    appOrigin.set(`${location.protocol}//${mine.host}${port}`)
  } catch {
    // Not a superuser, or no apps: this origin it is.
  }
}

/** The app, joined to a session by its signed link (`?translation=<link>`), read by `sluurp/i18n` in the page. */
export function previewLink(session: string) {
  const link = sessions().find((s) => s.id === session)?.link
  if (!link) return ""
  const url = new URL(target() === "_admin" ? "/_/" : target() ? `/${target()}/` : "/", appOrigin())
  url.searchParams.set("translation", link)
  return url.toString()
}
