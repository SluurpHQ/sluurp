/**
 * Admin extensions: an app's own screens, cards and actions in this admin, from its `admin/` folder and each plugin's.
 * Each file is a React module, bundled into the admin, and what it exports is where it goes:
 *
 *     // admin/report-cards.tsx
 *     export const title = "Report cards"
 *     export const icon = FileTextIcon                      // a lucide icon, for the sidebar
 *     export const collections = ["students"]               // where its cards and actions show; all when left out
 *     export default function Screen() { … }               // a screen of its own, at #/report-cards
 *     export function Block({ collection, record }) { … }  // a card on a record
 *     export function Action({ collection, record, close }) { … } // More actions → a dialog
 *     export function Bulk({ collection, ids, close }) { … }       // on the ticked records → a dialog
 *     export function HeaderTool() { … }                    // at the end of every screen's header
 *     export function Tool({ collection, refresh }) { … }   // in a collection's toolbar
 *     export function Strip({ collection, open }) { … }     // over a collection's records
 *     export function Editor({ collection, record, prefill, onClose, onChanged }) { … } // its own record sheet
 *     export const badges = async () => ({ posts: 2 })      // a number beside a collection in the sidebar
 *     export const count = async () => 3                     // a number beside its own screen in the sidebar
 *     export const labels = async () => ({ _page_x: "Trips" }) // what collections are called in the sidebar
 *     export const tools = [{ name, description, input, run }] // for agents, as report-cards_<name>
 *     export function Preferences() { … }                   // a section of its own on the Preferences screen
 *     export function Frame() { … }                         // drawn alone at frameUrl(name), for an iframe
 *     export const islands = { "note-demo": NoteDemo }      // a plugin's: drawn where its docs say <sluurp-island src="note-demo">
 *
 * Only the files at the top of `admin/` are extensions: code they share goes in a folder beside them (`admin/lib/`).
 * `@/…` in it is the admin's: `@/components/ui/button` the kit's, `@/session` the admin's client and toasts.
 */
import type * as React from "react"
import { signal, type Signal } from "@sluurp/twist/signals"
import { useSignal } from "@sluurp/react"
import found from "sluurp:extensions"

import type { Collection } from "./session"
import type { Row } from "./data"
import type { Tool } from "./agent/bridge"

type Places = {
  title?: string
  icon?: React.ComponentType<{ className?: string }>
  /** Where its cards, actions and sheet show: these collections, or those the server names once signed in. */
  collections?: string[] | (() => Promise<string[]>)
  default?: React.ComponentType
  Block?: React.ComponentType<{ collection: Collection; record: Row }>
  Action?: React.ComponentType<{ collection: Collection; record: Row; close: () => void }>
  Bulk?: React.ComponentType<{ collection: Collection; ids: string[]; close: () => void }>
  /** At the end of every screen's header (the agent's button). */
  HeaderTool?: React.ComponentType
  /** What an agent may do with it, offered as `<name>_<tool>` (Claude Code through MCP, the admin's own agent). */
  tools?: Tool[]
  /** In a collection's toolbar, before its settings (an Import button). */
  Tool?: React.ComponentType<{ collection: Collection; refresh: () => void }>
  /** Over a collection's records (its drafts); `open` opens one. */
  Strip?: React.ComponentType<{ collection: Collection; open: (record: Row) => void }>
  /** Its own sheet for a record, in place of the admin's: a content entry's working copy. The first one there is wins. */
  Editor?: React.ComponentType<{ collection: Collection; record: Row | null; prefill?: Record<string, unknown>; onClose: () => void; onChanged: () => void }>
  /**
   * The sidebar's collections while its screen shows: one pressed is `pick`ed rather than opened, dragged is `drag`ged
   * in (with its name as `application/x-sluurp-collection`), and `active` is the one marked. Only those it `takes`.
   */
  sidebar?: { takes: (name: string) => boolean; pick: (name: string) => void; drag: (name: string) => void; active: Signal<string> }
  /** What collections are called in the sidebar, by collection name (a page's table by its page's name). */
  labels?: () => Promise<Record<string, string>>
  /** A number beside its screen in the sidebar (updates waiting); none when 0. */
  count?: () => Promise<number>
  /** A number beside a collection in the sidebar (entries waiting for review), by collection name. */
  badges?: () => Promise<Record<string, number>>
  /** Its own section on the Preferences screen, after the admin's. */
  Preferences?: React.ComponentType
  /** Drawn alone, without the admin around it, at `frameUrl(name)`: what it shows in an iframe (a story at a phone's width). */
  Frame?: React.ComponentType
  /** A plugin's parts of its docs to try, by name: Help draws each where a page of them says `<sluurp-island src="name">`. */
  islands?: Record<string, React.ComponentType>
}
export type Extension = { name: string; plugin: string | null; module: Places }

/** Every extension, kept current: a file added, removed or changed is a hot update of the list, not a reload. */
export const extensions = signal<Extension[]>(found)
if (import.meta.hot) import.meta.hot.accept("sluurp:extensions", (m: { default: Extension[] } | undefined) => m && extensions.set(m.default))
/** The extensions, in a component: it draws again when they change. */
export const useExtensions = () => useSignal(extensions)[0]

export const titleOf = (e: Extension) => e.module.title ?? e.name
/** Those with a screen of their own: shown at `#/<name>`. */
export const screensOf = (all: Extension[]) => all.filter((e) => e.module.default)
/** A plugin's island by name, from whichever of its extensions has it. */
export const islandOf = (all: Extension[], plugin: string, name: string) =>
  all.find((e) => e.plugin === plugin && e.module.islands?.[name])?.module.islands?.[name]
/** The address of an extension's `Frame`, its own words after `#`. */
export const frameUrl = (name: string, hash = "") => `${location.pathname}?frame=${encodeURIComponent(name)}${hash ? `#${hash}` : ""}`
/** The extension a frame's address names, when the page is one. */
export const framed = () => {
  const name = new URLSearchParams(location.search).get("frame")
  return name ? extensions.peek().find((e) => e.name === name && e.module.Frame) : undefined
}
/** The collections each extension that asks the server for them was given. */
const scopes = signal<Record<string, string[]>>({})
/** Asked once signed in, and again when the extensions change. */
export async function loadScopes(all: Extension[]) {
  const asking = all.filter((e) => typeof e.module.collections === "function")
  if (!asking.length) return
  const got = await Promise.all(asking.map((e) => (e.module.collections as () => Promise<string[]>)().catch(() => [] as string[])))
  scopes.set(Object.fromEntries(asking.map((e, i) => [e.name, got[i]!])))
}
/** Those whose cards, actions and sheet show on a collection's records, in a component: drawn again as they change. */
export function useForCollection(name: string) {
  const all = useExtensions()
  const [given] = useSignal(scopes)
  return all.filter((e) => {
    const c = e.module.collections
    return !c || (typeof c === "function" ? (given[e.name] ?? []) : c).includes(name)
  })
}
