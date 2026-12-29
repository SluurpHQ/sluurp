"use client"

/**
 * Translating in place, for a React app: what `t()` put on the page outlined, a small "Translate" at the corner of
 * the words under the pointer, and an editor with a field per language. Alone or together in a session: who else is
 * on which entry is outlined in their colour. Given to the app's i18n as its editor:
 *
 *     createI18n({ table, appName, editor: translateMode })
 *
 * The page stays the page in translate mode: links go and menus open; only the "Translate" button opens the editor.
 */
import * as React from "react"
import { createRoot } from "react-dom/client"
import { CheckIcon, LanguagesIcon, LinkIcon, PlusIcon, Trash2Icon, XIcon } from "lucide-react"
import { signal, type Signal } from "@sluurp/twist/signals"
import { useSignal } from "@sluurp/react"
import { colorOf, type EditorCore } from "@sluurp/client/i18n"

import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Textarea } from "@/components/ui/textarea"
import { Tip } from "@/components/sluurp/tip"

/** The attributes a translated string can live in besides the text. */
const ATTRIBUTES = ["placeholder", "aria-label", "title", "alt"]

/** The editor for an i18n made with `createI18n({ editor: translateMode })`: installed once, when first needed. */
export function translateMode(at: EditorCore) {
  const { keysFor, squash, rendered, translating, editing, present, target, open, me } = at
  let installed = false

  /** Our own interface, which the page's outlines and hovers leave alone. */
  const ours = (node: EventTarget | null) => node instanceof Element && !!node.closest("[data-sluurp-i18n], [role=alertdialog]")

  /** Which keys rendered the text at this element, and the element that shows it. */
  function keysAt(start: Element): { element: Element; keys: string[] } | null {
    let node: Element | null = start
    for (let depth = 0; node && depth < 4 && node !== document.body; depth++, node = node.parentElement) {
      const candidates: string[] = []
      for (const child of node.childNodes) if (child.nodeType === Node.TEXT_NODE && child.textContent) candidates.push(child.textContent)
      for (const name of ATTRIBUTES) {
        const value = node.getAttribute(name)
        if (value) candidates.push(value)
      }
      if (node instanceof HTMLInputElement && (node.type === "button" || node.type === "submit")) candidates.push(node.value)
      const whole = node.textContent ?? ""
      if (whole.length < 300) candidates.push(whole)
      const keys = new Set<string>()
      for (const c of candidates) for (const k of keysFor(c)) keys.add(k)
      if (keys.size) return { element: node, keys: [...keys] }
    }
    // Not a whole string: a sentence built around one, "3 unread". Any remembered string it contains, longest first.
    const shown = squash(start.textContent ?? "")
    if (!shown || shown.length > 300) return null
    const found: [string, Set<string>][] = []
    for (const [s, keys] of rendered) if (s.length > 2 && shown.includes(s)) found.push([s, keys])
    found.sort((a, b) => b[0].length - a[0].length)
    const keys = [...new Set(found.slice(0, 4).flatMap(([, k]) => [...k]))]
    return keys.length ? { element: start, keys } : null
  }

  /** Element → the keys whose text it shows: a scan of text and attributes, at most once a frame. */
  let marked = new Map<Element, Set<string>>()
  let scanQueued = false
  function queueScan() {
    if (scanQueued || !translating.peek()) return
    scanQueued = true
    requestAnimationFrame(() => {
      scanQueued = false
      if (translating.peek()) scan()
    })
  }
  function scan() {
    const next = new Map<Element, Set<string>>()
    const add = (element: Element, keys: string[]) => {
      if (!keys.length || ours(element)) return
      let set = next.get(element)
      if (!set) next.set(element, (set = new Set()))
      for (const k of keys) set.add(k)
    }
    const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT)
    for (let node = walker.nextNode(); node; node = walker.nextNode()) {
      const value = node.textContent
      if (value && value.trim() && node.parentElement) add(node.parentElement, keysFor(value))
    }
    for (const element of document.body.querySelectorAll(ATTRIBUTES.map((a) => `[${a}]`).join(","))) {
      for (const name of ATTRIBUTES) {
        const value = element.getAttribute(name)
        if (value) add(element, keysFor(value))
      }
    }
    for (const element of marked.keys()) if (!next.has(element)) element.classList.remove("sluurp-i18n-text")
    for (const element of next.keys()) element.classList.add("sluurp-i18n-text")
    marked = next
    drawPeers()
  }
  function markedAt(start: Element): { element: Element; keys: string[] } | null {
    for (let node: Element | null = start; node && node !== document.body; node = node.parentElement) {
      const keys = marked.get(node)
      if (keys) return { element: node, keys: [...keys] }
    }
    return null
  }

  /** Who is on what, where it is: an outline in their colour around what shows the entry they have open. */
  let peersLayer: HTMLElement | null = null
  let drawQueued = false
  const queueDraw = () => {
    if (drawQueued) return
    drawQueued = true
    requestAnimationFrame(() => {
      drawQueued = false
      drawPeers()
    })
  }
  function drawPeers() {
    if (!peersLayer) return
    peersLayer.replaceChildren()
    if (!translating.peek()) return
    for (const e of editing.peek()) {
      const color = colorOf(e.who)
      let shown = 0
      for (const [element, keys] of marked) {
        if (!keys.has(e.key) || shown >= 3) continue
        const r = element.getBoundingClientRect()
        if (!r.width && !r.height) continue
        shown++
        const box = document.createElement("div")
        box.setAttribute("data-peer", e.who)
        box.style.cssText = `position:fixed;left:${r.left - 3}px;top:${r.top - 3}px;width:${r.width + 6}px;height:${r.height + 6}px;border:2px solid ${color};border-radius:4px`
        const label = document.createElement("span")
        label.setAttribute("data-peer-label", "")
        label.textContent = e.name
        label.style.cssText = `position:absolute;left:-2px;bottom:100%;margin-bottom:1px;padding:0 4px;font:500 11px/16px system-ui,sans-serif;color:#fff;background:${color};border-radius:3px;white-space:nowrap`
        box.append(label)
        peersLayer.append(box)
      }
    }
  }

  /** The words under the pointer, and where their "Translate" goes. */
  const hovered = signal<{ element: Element; keys: string[] } | null>(null)

  return function install() {
    if (installed || typeof document === "undefined") return
    installed = true
    const style = document.createElement("style")
    style.textContent = `
      [data-sluurp-translating] .sluurp-i18n-text { outline: 1px dashed rgb(245 158 11 / 0.7); outline-offset: 1px; }
      [data-sluurp-translating] .sluurp-i18n-hover { outline: 2px dashed #f59e0b !important; outline-offset: 2px; }`
    document.head.append(style)

    const observer = new MutationObserver(queueScan)
    const follow = () => {
      if (translating.peek()) {
        document.body.setAttribute("data-sluurp-translating", "")
        observer.observe(document.body, { childList: true, subtree: true, characterData: true, attributes: true, attributeFilter: ATTRIBUTES })
        queueScan()
      } else {
        document.body.removeAttribute("data-sluurp-translating")
        observer.disconnect()
        hover(null)
        for (const element of marked.keys()) element.classList.remove("sluurp-i18n-text")
        marked = new Map()
        drawPeers()
      }
    }
    const hover = (hit: { element: Element; keys: string[] } | null) => {
      const was = hovered.peek()
      if (was?.element === hit?.element) return
      was?.element.classList.remove("sluurp-i18n-hover")
      hit?.element.classList.add("sluurp-i18n-hover")
      hovered.set(hit)
    }
    let leaving: ReturnType<typeof setTimeout> | undefined
    addEventListener(
      "mouseover",
      (event) => {
        if (!translating.peek() || !(event.target instanceof Element)) return
        // On its own button: the words stay chosen.
        if (ours(event.target)) return void clearTimeout(leaving)
        const hit = markedAt(event.target) ?? keysAt(event.target)
        clearTimeout(leaving)
        // A moment's grace: on the way from the words to their button the pointer crosses what is not words.
        if (!hit) leaving = setTimeout(() => hover(null), 350)
        else hover(hit)
      },
      true,
    )
    addEventListener("scroll", () => marked.size && queueDraw(), { capture: true, passive: true })
    addEventListener("resize", () => marked.size && queueDraw())
    addEventListener("pagehide", () => at.room && at.socket?.emit(at.room, "bye", { who: me().who }))
    addEventListener("keydown", (event: KeyboardEvent) => {
      if (event.key === "Escape" && translating.peek() && target.peek()) target.set(null)
    })

    const host = document.createElement("div")
    host.setAttribute("data-sluurp-i18n", "")
    document.body.append(host)
    peersLayer = document.createElement("div")
    peersLayer.style.cssText = "position:fixed;inset:0;pointer-events:none;z-index:65"
    host.append(peersLayer)
    const ui = document.createElement("div")
    host.append(ui)
    createRoot(ui).render(<TranslateUi at={at} hovered={hovered} onTranslating={follow} onPeers={drawPeers} onOpen={(keys) => open(keys)} />)
  }
}

function TranslateUi({
  at,
  hovered,
  onTranslating,
  onPeers,
  onOpen,
}: {
  at: EditorCore
  hovered: Signal<{ element: Element; keys: string[] } | null>
  onTranslating: () => void
  onPeers: () => void
  onOpen: (keys: string[]) => void
}) {
  const [translating] = useSignal(at.translating)
  const [linked] = useSignal(at.linked)
  const [hit] = useSignal(hovered)
  const [editing] = useSignal(at.editing)
  const [present] = useSignal(at.present)
  const [, rescroll] = React.useState(0)
  React.useEffect(onTranslating, [translating])
  React.useEffect(onPeers, [editing, present])
  React.useEffect(() => {
    const moved = () => rescroll((n) => n + 1)
    addEventListener("scroll", moved, { capture: true, passive: true })
    return () => removeEventListener("scroll", moved, { capture: true })
  }, [])
  const r = translating && hit ? hit.element.getBoundingClientRect() : null
  return (
    <>
      {r && (
        <button
          type="button"
          data-sluurp-i18n=""
          id="sluurp-i18n-float"
          className="fixed z-[71] flex h-6 items-center gap-1 rounded-full bg-amber-500 px-2 text-[11px] font-medium text-white shadow-md outline-none hover:bg-amber-600 focus-visible:ring-2 focus-visible:ring-amber-300 [&_svg]:size-3"
          style={{ left: Math.max(4, Math.min(innerWidth - 84, r.right - 80 + 6)), top: Math.max(4, r.top - 14) }}
          onClick={(e) => {
            e.preventDefault()
            e.stopPropagation()
            onOpen(hit!.keys)
          }}
        >
          <LanguagesIcon />
          <span>Translate</span>
        </button>
      )}
      {(translating || linked) && <Bar at={at} />}
      <Editor at={at} />
    </>
  )
}

const initials = (name: string) => {
  const parts = name.split("@")[0]!.split(/[.\s_-]+/).filter(Boolean)
  return ((parts[0]?.[0] ?? "?") + (parts[1]?.[0] ?? "")).toUpperCase()
}

function IconButton({ label, onClick, variant = "default", disabled, id, pressed, link, children }: { label: string; onClick: () => void; variant?: "default" | "outline" | "ghost"; disabled?: boolean; id?: string; pressed?: boolean; link?: string; children: React.ReactNode }) {
  return (
    <Tip label={label}>
      <Button size="icon-sm" variant={variant} aria-label={label} aria-pressed={pressed} disabled={disabled} id={id} data-link={link} onClick={onClick}>
        {children}
      </Button>
    </Tip>
  )
}

/** The bar at the foot of the page: the session, who is in it, the drafts, and translate mode on and off. */
function Bar({ at }: { at: EditorCore }) {
  const [translating] = useSignal(at.translating)
  const [guest] = useSignal(at.guest)
  const [askName] = useSignal(at.askName)
  const [saving] = useSignal(at.saving)
  const [present] = useSignal(at.present)
  const [linked] = useSignal(at.linked)
  const [sessions] = useSignal(at.sessions)
  const [session] = useSignal(at.session)
  const [drafts] = useSignal(at.drafts)
  const [naming, setNaming] = useSignal(false)
  const [newName, setNewName] = useSignal("")
  const [guestName, setGuestName] = useSignal(at.guestName.peek())
  const [confirm, setConfirm] = useSignal<"apply" | "discard" | null>(null)
  const fail = (error: { body?: { message?: string } }) => console.warn(error?.body?.message ?? error)
  const count = Object.values(drafts).reduce((n, e) => n + Object.keys(e).length, 0)
  const current = sessions.find((s) => s.id === session) ?? null
  const link = current?.link ?? linked?.link
  const shareLink = (() => {
    if (!link) return ""
    const url = new URL(location.href)
    url.search = ""
    url.hash = ""
    url.searchParams.set("translation", link)
    return url.toString()
  })()

  const people = present.length > 0 && (
    <span className="flex items-center -space-x-1" aria-label="In this session" data-testid="i18n-people">
      {present.map((p) => (
        <Tip key={p.who} label={p.name}>
          <span data-who={p.who} aria-label={p.name} className="inline-flex size-6 items-center justify-center rounded-full border-2 border-background text-[10px] font-semibold text-white" style={{ background: p.color }}>
            {initials(p.name)}
          </span>
        </Tip>
      ))}
    </span>
  )
  const toggle = (
    <IconButton label={translating ? "Done" : "Translate"} variant={translating ? "ghost" : "default"} pressed={translating} id="sluurp-i18n-toggle" onClick={() => at.setTranslating(!translating)}>
      {translating ? <XIcon /> : <LanguagesIcon />}
    </IconButton>
  )
  const busy = saving > 0 && <span className="text-xs text-muted-foreground">Saving…</span>

  return (
    <div
      id="sluurp-i18n-bar"
      data-sluurp-i18n=""
      role="toolbar"
      aria-label="Translation"
      className="fixed bottom-4 left-1/2 z-[70] flex max-w-[calc(100vw-2rem)] -translate-x-1/2 items-center gap-1.5 overflow-x-auto rounded-lg border bg-background p-1.5 text-sm whitespace-nowrap text-foreground shadow-lg"
    >
      {guest ? (
        <>
          <span className="px-1">
            Translating <strong>{linked?.name ?? ""}</strong>
          </span>
          {people}
          {askName && (
            // The one question a guest is asked: what to call them.
            <form
              className="flex items-center gap-1"
              onSubmit={(e) => {
                e.preventDefault()
                if (!guestName.trim()) return
                at.setGuestName(guestName)
                at.askName.set(false)
                at.setTranslating(true)
              }}
            >
              <Input aria-label="Your name" placeholder="Your name, for the others" className="h-8 w-48" value={guestName} onChange={(e) => setGuestName(e.target.value)} />
              <Button type="submit" size="sm">
                Start
              </Button>
            </form>
          )}
          {busy}
          {!askName && toggle}
        </>
      ) : (
        <>
          <Select items={sessions.filter((s) => s.status === "open").map((s) => ({ value: s.id, label: s.name }))} value={session ?? null} onValueChange={(id) => void at.useSession(id ? String(id) : null).catch(fail)}>
            <SelectTrigger id="sluurp-i18n-session" className="w-44" aria-label="Session">
              <SelectValue placeholder="No session" />
            </SelectTrigger>
            <SelectContent><SelectGroup>
              {sessions
                .filter((s) => s.status === "open")
                .map((s) => (
                  <SelectItem key={s.id} value={s.id}>
                    {s.name}
                  </SelectItem>
                ))}
            </SelectGroup></SelectContent>
          </Select>
          {naming ? (
            <form
              className="flex items-center gap-1"
              onSubmit={(e) => {
                e.preventDefault()
                const name = newName.trim()
                if (!name) return
                at.createSession(name)
                  .then(() => {
                    setNaming(false)
                    setNewName("")
                  })
                  .catch(fail)
              }}
            >
              <Input autoFocus aria-label="Session name" placeholder="Session name" className="h-8 w-40" value={newName} onChange={(e) => setNewName(e.target.value)} />
              <Button type="submit" size="sm">
                Create
              </Button>
            </form>
          ) : (
            <IconButton label="New session" variant="outline" onClick={() => setNaming(true)}>
              <PlusIcon />
            </IconButton>
          )}
          {people}
          <Badge variant="secondary" data-testid="i18n-drafts">{`${count} ${count === 1 ? "draft" : "drafts"}`}</Badge>
          {busy}
          {shareLink && (
            <IconButton label="Copy the session's link: whoever opens it can translate it in the app" variant="outline" id="sluurp-i18n-share" link={shareLink} onClick={() => void navigator.clipboard?.writeText(shareLink).catch(() => {})}>
              <LinkIcon />
            </IconButton>
          )}
          <IconButton label="Apply: publish every draft, at once" disabled={!session} onClick={() => setConfirm("apply")}>
            <CheckIcon />
          </IconButton>
          <IconButton label="Discard every draft" variant="outline" disabled={!session} onClick={() => setConfirm("discard")}>
            <Trash2Icon />
          </IconButton>
          {toggle}
          <AlertDialog open={!!confirm} onOpenChange={(o) => !o && setConfirm(null)}>
            <AlertDialogContent>
              <AlertDialogHeader>
                <AlertDialogTitle>{`${confirm === "apply" ? "Apply" : "Discard"} “${current?.name ?? ""}”?`}</AlertDialogTitle>
                <AlertDialogDescription>
                  {confirm === "apply" ? `${count} changed ${count === 1 ? "entry is" : "entries are"} published to everyone, at once.` : "Every draft in it is thrown away. This cannot be undone."}
                </AlertDialogDescription>
              </AlertDialogHeader>
              <AlertDialogFooter>
                <AlertDialogCancel>Cancel</AlertDialogCancel>
                <AlertDialogAction variant={confirm === "discard" ? "destructive" : "default"} onClick={() => {
                    // Base UI's action is a button only: the dialog is closed here, before the session it names goes.
                    const doing = confirm
                    setConfirm(null)
                    void (doing === "apply" ? at.apply() : at.discard()).catch(fail)
                  }}>
                  {confirm === "apply" ? "Apply" : "Discard"}
                </AlertDialogAction>
              </AlertDialogFooter>
            </AlertDialogContent>
          </AlertDialog>
        </>
      )}
    </div>
  )
}

/** A language by its own name ("Français", "Română"), for the editor's rows. */
const endonym = (l: string) => {
  try {
    const name = new Intl.DisplayNames([l], { type: "language" }).of(l) ?? l
    return name.charAt(0).toLocaleUpperCase(l) + name.slice(1)
  } catch {
    return l.toUpperCase()
  }
}

/** The editor: the entries under the words chosen, a field per language, the one shown now first. */
function Editor({ at }: { at: EditorCore }) {
  const [keys] = useSignal(at.target)
  const [translating] = useSignal(at.translating)
  const [session] = useSignal(at.session)
  const [guest] = useSignal(at.guest)
  const [editing] = useSignal(at.editing)
  // The language shown now, first: it is the one just clicked. Read once per opening, so nothing reorders under the cursor.
  const order = React.useMemo(() => {
    const now = at.locale.peek()
    return [now, ...at.locales.filter((l) => l !== now)].filter((l) => at.locales.includes(l))
  }, [keys])
  if (!keys || !translating) return null
  return (
    <div
      id="sluurp-i18n-editor"
      data-sluurp-i18n=""
      role="dialog"
      aria-label="Translate"
      className="fixed right-4 bottom-20 z-[70] flex max-h-[70vh] w-[26rem] max-w-[calc(100vw-2rem)] flex-col overflow-hidden rounded-xl border bg-popover text-sm text-popover-foreground shadow-xl"
    >
      <div className="flex items-start justify-between gap-2 border-b px-4 py-3">
        <div className="grid min-w-0 gap-0.5">
          <span className="font-semibold">Translate</span>
          {keys.length === 1 && <span className="truncate font-mono text-xs text-muted-foreground">{keys[0]}</span>}
        </div>
        <Button size="icon-sm" variant="ghost" className="-mt-0.5 -mr-1.5 text-muted-foreground" aria-label="Close editor" onClick={() => at.target.set(null)}>
          <XIcon />
        </Button>
      </div>
      <div className="grid gap-3 overflow-auto p-3">
        {!keys.length && <p className="px-1 text-muted-foreground">No translated text there. Click on a word the page shows.</p>}
        {!session && <p className="rounded-md bg-muted px-3 py-2 text-xs text-muted-foreground">Pick or start a session below to make changes.</p>}
        {guest && <p className="px-1 text-xs text-muted-foreground">Your changes are drafts; a translator publishes them.</p>}
        {keys.map((key) => {
          const who = editing.filter((e) => e.key === key)
          return (
            <section key={key} className="grid gap-1.5" data-key={key}>
              {(keys.length > 1 || who.length > 0) && (
                <div className="flex items-center gap-2 px-1">
                  {keys.length > 1 && <span className="truncate font-mono text-xs text-muted-foreground">{key}</span>}
                  {who.length > 0 && <Badge variant="secondary">{who.map((e) => e.name).join(", ")}</Badge>}
                </div>
              )}
              <div className="divide-y rounded-lg border bg-muted/30">
                {order.map((l) => (
                  <Field key={l} at={at} entry={key} locale={l} />
                ))}
              </div>
            </section>
          )
        })}
      </div>
    </div>
  )
}

/** One row per language: its name on the left, what it says on the right, in a field one line until words need more. */
function Field({ at, entry, locale }: { at: EditorCore; entry: string; locale: string }) {
  const slot = at.slot(entry, locale)
  // The field's own signal, registered so a translator typing elsewhere in the session shows here as they type.
  const [value] = React.useState(() => {
    const made = { value: signal(at.text(entry, locale) ?? ""), element: undefined as HTMLElement | undefined }
    at.fields.set(slot, made)
    return made
  })
  React.useEffect(() => () => void at.fields.delete(slot), [slot])
  const [text, setText] = useSignal(value.value)
  const [shownNow] = useSignal(at.locale)
  const [drafts] = useSignal(at.drafts)
  const [session] = useSignal(at.session)
  const [editing] = useSignal(at.editing)
  const others = editing.filter((e) => e.key === entry && e.locale === locale)
  const fail = (error: { body?: { message?: string } }) => console.warn(error?.body?.message ?? error)
  return (
    <label className="grid grid-cols-[6.5rem_minmax(0,1fr)] items-start gap-x-3 gap-y-1 px-3 py-2">
      <span className="grid gap-0.5 pt-1.5">
        <span className={`flex items-center gap-1.5 text-[0.8125rem] ${shownNow === locale ? "font-medium text-foreground" : "text-muted-foreground"}`}>
          {endonym(locale)}
          {shownNow === locale && <span className="size-1.5 rounded-full bg-primary" aria-label="shown now" />}
        </span>
        {drafts[entry]?.[locale] !== undefined && (
          <span className="flex items-center gap-1">
            <Badge variant="outline" className="h-4 px-1 text-[0.625rem]">
              draft
            </Badge>
            <button
              type="button"
              className="text-[0.6875rem] text-muted-foreground underline-offset-2 hover:text-foreground hover:underline"
              aria-label={`Undo this session's edit to ${entry} (${locale})`}
              onClick={(e) => {
                e.preventDefault()
                void at.revert(entry, locale).catch(fail)
              }}
            >
              Undo
            </button>
          </span>
        )}
        {others.map((e) => (
          <span key={e.who} className="truncate text-[0.6875rem] text-primary">
            {e.name} is here
          </span>
        ))}
      </span>
      <Textarea
        aria-label={`${entry} (${locale})`}
        data-locale={locale}
        value={text}
        disabled={!session}
        rows={1}
        className="min-h-9 resize-none bg-background px-2.5 py-1.5 leading-5 shadow-none"
        ref={(element) => {
          value.element = element ?? undefined
        }}
        onChange={(e) => {
          setText(e.target.value)
          at.edit(entry, locale, e.target.value)
        }}
        onFocus={() => at.room && at.socket?.emit(at.room, "editing", { key: at.wire(entry), locale, ...at.me() })}
        onBlur={() => at.room && at.socket?.emit(at.room, "idle", { who: at.me().who })}
      />
    </label>
  )
}
