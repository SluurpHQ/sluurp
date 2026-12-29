/**
 * Translations: the app's strings, a key a row and its languages beside it. Nobody changes what users see without
 * saying so: work happens in a session, published all at once. Built for a thousand keys and several people at
 * once: a cell redraws alone, and what is typed stays until it is saved.
 */
import * as React from "react"
import { useSignal } from "@sluurp/react"
import { CheckIcon, ChevronDownIcon, DownloadIcon, ExternalLinkIcon, LanguagesIcon, PlusIcon, SearchIcon, SquarePlusIcon, Trash2Icon, XIcon } from "lucide-react"
import { cn } from "cn"

import { Avatar, AvatarFallback } from "@/components/ui/avatar"
import { Button } from "@/components/ui/button"
import { DropdownMenu, DropdownMenuCheckboxItem, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from "@/components/ui/dropdown-menu"
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty"
import { Field, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Textarea } from "@/components/ui/textarea"
import { Toggle } from "@/components/ui/toggle"
import { Autocomplete } from "@/components/sluurp/autocomplete"
import { FormDialog } from "@/components/sluurp/form-dialog"
import { Tip } from "@/components/sluurp/tip"
import { useIsMobile } from "@/hooks/use-mobile"
import { complain } from "../../session"
import { ask } from "../../shell/ask"
import { tr } from "../../i18n"
import * as T from "./store"

/** Languages one may add, named in the admin's own language. */
const LANGUAGES = ["ar", "bg", "cs", "da", "de", "el", "en", "es", "et", "fi", "fr", "he", "hi", "hr", "hu", "id", "it", "ja", "ko", "lt", "lv", "nl", "no", "pl", "pt", "ro", "ru", "sk", "sl", "sr", "sv", "th", "tr", "uk", "vi", "zh"]
const languageName = (code: string) => {
  try {
    return new Intl.DisplayNames([document.documentElement.lang || "en"], { type: "language" }).of(code) ?? code
  } catch {
    return code
  }
}
/** The pickers' value for "no session" and for the app at `/`, since an empty value reads as nothing chosen. */
const PUBLISHED = "#published"
const ROOT_APP = "#root"
/** The keys drawn: a hundred, then a hundred more as the end comes into view. */
const PAGE = 100
const KEY_WIDTH = "sluurp:translations:key-width"

const initials = (name: string) => {
  const base = name.split("@")[0]!.split(/[.\s_-]+/).filter(Boolean)
  return ((base[0]?.[0] ?? "?") + (base[1]?.[0] ?? "")).toUpperCase()
}

export function TranslationsScreen() {
  React.useEffect(() => void T.loadTranslations(), [])
  const [creating, setCreating] = React.useState(false)
  const [adding, setAdding] = React.useState(false)
  const [loaded] = useSignal(T.loaded)
  const [selected] = useSignal(T.selected)
  return (
    <div className="flex min-h-0 min-w-0 flex-1 flex-col">
      <Toolbar onCreate={() => setCreating(true)} onAdd={() => setAdding(true)} />
      {!selected && (
        <div className="flex flex-wrap items-center gap-3 border-b px-3 py-2 text-sm text-muted-foreground">
          <span>{tr("What users see, read-only. Open a session to propose changes.")}</span>
          <Button size="sm" onClick={() => setCreating(true)}>
            <PlusIcon data-icon="inline-start" />
            {tr("New session")}
          </Button>
        </div>
      )}
      <div className="min-h-0 min-w-0 flex-1 overflow-auto">{loaded ? <Grid onStartTyping={() => setCreating(true)} /> : <p className="p-3 text-sm text-muted-foreground">{tr("Loading…")}</p>}</div>
      {creating && <NewSession onClose={() => setCreating(false)} />}
      {adding && <AddKey onClose={() => setAdding(false)} />}
    </div>
  )
}

function Toolbar({ onCreate, onAdd }: { onCreate: () => void; onAdd: () => void }) {
  const [apps] = useSignal(T.apps)
  const [target] = useSignal(T.target)
  const [sessions] = useSignal(T.sessions)
  const [selected] = useSignal(T.selected)
  const [search, setSearch] = useSignal(T.search)
  const [missing, setMissing] = useSignal(T.missingOnly)
  const [drafts, setDrafts] = useSignal(T.draftsOnly)
  const [locales] = useSignal(T.locales)
  const [shown, setShown] = useSignal(T.shownLocales)
  const [counts] = useSignal(T.counts)
  const [info] = useSignal(T.info)
  const [editable] = useSignal(T.editable)
  const [origin] = useSignal(T.appOrigin)

  const appItems = apps.map((a) => ({ value: a.value || ROOT_APP, label: a.label }))
  const sessionItems = [{ value: PUBLISHED, label: tr("Published") }, ...sessions.filter((s) => s.status === "open").map((s) => ({ value: s.id, label: s.name }))]
  const preview = selected && origin ? T.previewLink(selected) : ""
  const status = !info.file
    ? tr("No i18n.json in this app: the translations live in the database only. Export to make one.")
    : info.writable
      ? tr("i18n.json is kept in step: applying rewrites it, and edits to it come back here.")
      : tr("i18n.json is served from a bundle and cannot be written: export it to update the app's copy.")
  const apply = async () => {
    const n = counts.drafts
    if (await ask(tr("Apply this session?"), { body: n === 1 ? tr("1 draft will be published at once, and the session closed. Everyone sees it from then on.") : tr("{0} drafts will be published at once, and the session closed. Everyone sees them from then on.", n), yes: tr("Apply") })) T.applySession().catch(complain)
  }
  const discard = async () => {
    const n = counts.drafts
    if (await ask(tr("Discard this session?"), { body: n === 1 ? tr("1 draft will be thrown away, and the session closed. This cannot be undone.") : tr("{0} drafts will be thrown away, and the session closed. This cannot be undone.", n), yes: tr("Discard"), danger: true })) T.discardSession().catch(complain)
  }

  return (
    <div className="grid gap-1 border-b p-2 md:p-3">
      <div className="flex flex-wrap items-center gap-2">
        {apps.length > 1 && (
          <Select items={appItems} value={target || ROOT_APP} onValueChange={(v) => T.pickApp(v === ROOT_APP ? "" : String(v))}>
            <SelectTrigger className="w-40" aria-label={tr("App to translate")}>
              <SelectValue />
            </SelectTrigger>
            <SelectContent><SelectGroup>
              {appItems.map((a) => (
                <SelectItem key={a.value} value={a.value}>
                  {a.label}
                </SelectItem>
              ))}
            </SelectGroup></SelectContent>
          </Select>
        )}
        <Select items={sessionItems} value={selected || PUBLISHED} onValueChange={(v) => T.choose(v === PUBLISHED ? "" : String(v))}>
          <SelectTrigger className="w-44" aria-label={tr("Session")}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent><SelectGroup>
            {sessionItems.map((s) => (
              <SelectItem key={s.value} value={s.value}>
                {s.label}
              </SelectItem>
            ))}
          </SelectGroup></SelectContent>
        </Select>
        <Tip label={tr("New session: changes are drafts until it is applied")}>
          <Button size="icon" variant={selected ? "outline" : "default"} aria-label={tr("New session")} onClick={onCreate}>
            <PlusIcon />
          </Button>
        </Tip>
        {selected && (
          <>
            <Tip label={tr("Open the app in a new tab, showing this session live")}>
              <Button variant="outline" size="icon" aria-label={tr("Preview")} disabled={!preview} nativeButton={false} render={<a href={preview} target="_blank" rel="noopener noreferrer" />}>
                <ExternalLinkIcon />
              </Button>
            </Tip>
            <Tip label={tr("Apply: publish every draft to everyone")}>
              <Button size="icon" aria-label={tr("Apply")} onClick={apply}>
                <CheckIcon />
              </Button>
            </Tip>
            <Tip label={tr("Discard: throw this session's drafts away")}>
              <Button variant="outline" size="icon" aria-label={tr("Discard")} onClick={discard}>
                <Trash2Icon />
              </Button>
            </Tip>
          </>
        )}
        <span className="mx-1 hidden h-5 w-px bg-border sm:block" aria-hidden="true" />
        <div className="relative min-w-32 flex-1 basis-full sm:max-w-64 sm:basis-48">
          <SearchIcon className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground" />
          <Input type="search" className="pl-8" value={search} onChange={(e) => setSearch(e.target.value)} placeholder={tr("Search keys and text")} aria-label={tr("Search keys and text")} />
        </div>
        <Tip label={tr("Only rows with a translation missing")}>
          <Toggle variant="outline" pressed={missing} onPressedChange={setMissing}>
            {tr("Missing")}
          </Toggle>
        </Tip>
        {selected && (
          <Tip label={tr("Only rows this session changed")}>
            <Toggle variant="outline" pressed={drafts} onPressedChange={setDrafts}>
              {tr("Drafts")}
            </Toggle>
          </Tip>
        )}
        <DropdownMenu>
          <DropdownMenuTrigger render={<Button variant="outline" className="font-normal" aria-label={tr("Languages shown")} />}>
            <LanguagesIcon data-icon="inline-start" />
            <span className="max-w-32 truncate">{shown.length ? shown.join(", ") : tr("All languages")}</span>
            <ChevronDownIcon className="opacity-50" />
          </DropdownMenuTrigger>
          <DropdownMenuContent>
            <DropdownMenuCheckboxItem checked={!shown.length} closeOnClick={false} onCheckedChange={() => setShown([])}>
              {tr("All languages")}
            </DropdownMenuCheckboxItem>
            <DropdownMenuSeparator />
            {locales.map((l) => (
              <DropdownMenuCheckboxItem key={l} checked={shown.includes(l)} closeOnClick={false} onCheckedChange={() => setShown(shown.includes(l) ? shown.filter((x) => x !== l) : locales.filter((x) => x === l || shown.includes(x)))}>
                {l}
              </DropdownMenuCheckboxItem>
            ))}
          </DropdownMenuContent>
        </DropdownMenu>
        {/* A language added is a column to fill in, kept once a translation in it is saved. */}
        <DropdownMenu>
          <Tip label={tr("Add a language")}>
            <DropdownMenuTrigger render={<Button variant="outline" size="icon" aria-label={tr("Add a language")} />}>
              <PlusIcon />
            </DropdownMenuTrigger>
          </Tip>
          <DropdownMenuContent className="max-h-72">
            {LANGUAGES.filter((l) => !locales.includes(l)).map((l) => (
              <DropdownMenuItem key={l} onClick={() => T.locales.update((now) => [...now, l])}>
                {`${languageName(l)} (${l})`}
              </DropdownMenuItem>
            ))}
          </DropdownMenuContent>
        </DropdownMenu>
        <span className="grow" />
        <span className="hidden text-xs whitespace-nowrap text-muted-foreground tabular-nums md:inline">
          {tr("{0} keys · {1} missing", counts.keys, counts.missing)}
          {selected && ` · ${counts.drafts === 1 ? tr("1 draft") : tr("{0} drafts", counts.drafts)}`}
        </span>
        <Tip label={tr("Add a key, in this session")}>
          <Button variant="outline" size="icon" aria-label={tr("Add key")} disabled={!editable} onClick={onAdd}>
            <SquarePlusIcon />
          </Button>
        </Tip>
        <Tip label={tr("Download i18n.json, as the app would get it")}>
          <Button variant="outline" size="icon" aria-label={tr("Export")} onClick={() => T.exportFile().catch(complain)}>
            <DownloadIcon />
          </Button>
        </Tip>
      </div>
      <p className="text-xs text-muted-foreground">{status}</p>
    </div>
  )
}

function Grid({ onStartTyping }: { onStartTyping: () => void }) {
  const [visible] = useSignal(T.visible)
  const [locales] = useSignal(T.locales)
  const [shownLocales] = useSignal(T.shownLocales)
  const [drawn, setDrawn] = React.useState(PAGE)
  const mobile = useIsMobile()
  const end = React.useRef<HTMLDivElement>(null)
  React.useEffect(() => setDrawn(PAGE), [visible])
  React.useEffect(() => {
    const el = end.current
    if (!el) return
    const seen = new IntersectionObserver((entries) => entries.some((e) => e.isIntersecting) && setDrawn((n) => (n < visible.length ? n + PAGE : n)), { rootMargin: "800px" })
    seen.observe(el)
    return () => seen.disconnect()
  }, [visible])
  const list = shownLocales.length ? locales.filter((l) => shownLocales.includes(l)) : locales
  if (!list.length && !visible.length)
    return (
      <Empty className="h-full">
        <EmptyHeader>
          <EmptyTitle>{tr("No translations yet")}</EmptyTitle>
          <EmptyDescription>{tr("Add an i18n.json to the app, or add a key here.")}</EmptyDescription>
        </EmptyHeader>
      </Empty>
    )
  const shown = visible.slice(0, drawn)
  if (mobile)
    return (
      <div className="grid gap-2 p-2">
        {shown.map((key) => (
          <div key={key} className="rounded-lg border bg-card [contain-intrinsic-size:auto_200px] [content-visibility:auto]">
            <div className="border-b px-3 py-2 text-sm font-semibold break-all select-none">{key}</div>
            <Languages word={key} list={list} onStartTyping={onStartTyping} />
          </div>
        ))}
        <div ref={end} aria-hidden="true" className="h-px" />
      </div>
    )
  return (
    <div>
      <KeyGrid keys={shown} list={list} onStartTyping={onStartTyping} />
      <div ref={end} aria-hidden="true" className="h-px" />
    </div>
  )
}

/** Keys down the side (their column as wide as dragged, remembered), each with its languages beside it. */
function KeyGrid({ keys, list, onStartTyping }: { keys: string[]; list: string[]; onStartTyping: () => void }) {
  const [width, setWidth] = React.useState(() => {
    try {
      return Number(localStorage.getItem(KEY_WIDTH)) || 220
    } catch {
      return 220
    }
  })
  const [picked, setPicked] = React.useState<string | null>(null)
  const [focused] = useSignal(T.focusedKey)
  const keep = (w: number) => {
    const next = Math.max(96, Math.round(w))
    setWidth(next)
    try {
      localStorage.setItem(KEY_WIDTH, String(next))
    } catch {
      // Not kept: the width still holds for this page.
    }
  }
  const drag = (e: React.PointerEvent) => {
    e.preventDefault()
    const from = width
    const start = e.clientX
    const move = (m: PointerEvent) => keep(from + m.clientX - start)
    const up = () => {
      removeEventListener("pointermove", move)
      removeEventListener("pointerup", up)
      document.body.style.cursor = ""
    }
    document.body.style.cursor = "col-resize"
    addEventListener("pointermove", move)
    addEventListener("pointerup", up)
  }
  return (
    <table aria-label={tr("Translations")} className="w-full table-fixed border-separate border-spacing-0 text-sm">
      <colgroup>
        <col style={{ width }} />
        <col />
      </colgroup>
      <thead>
        <tr>
          <th className="sticky top-0 left-0 z-30 border-r border-b bg-muted px-3 py-2 text-left font-medium">
            {tr("Key")}
            <span
              role="separator"
              aria-orientation="vertical"
              aria-label={tr("Resize the key column")}
              aria-valuenow={width}
              aria-valuemin={0}
              aria-valuemax={Math.max(width, 800)}
              aria-valuetext={`${width} px`}
              tabIndex={0}
              className="absolute top-0 -right-1 z-10 h-full w-2 cursor-col-resize touch-none outline-none select-none focus-visible:bg-primary/40"
              onPointerDown={drag}
              onDoubleClick={() => keep(220)}
              onKeyDown={(e) => {
                const step = e.shiftKey ? 64 : 16
                if (e.key === "ArrowLeft") keep(width - step)
                else if (e.key === "ArrowRight") keep(width + step)
              }}
            />
          </th>
          <th className="sticky top-0 z-20 border-b bg-muted px-2 py-2 text-left font-medium">{tr("Translations")}</th>
        </tr>
      </thead>
      <tbody>
        {keys.map((key) => {
          const on = picked === key || focused === key
          return (
            <tr key={key}>
              <th scope="row" className={cn("sticky left-0 z-10 cursor-default border-r border-b bg-background px-3 py-2.5 text-left align-top leading-5 font-semibold break-all select-none", on && "bg-accent")} onClick={() => setPicked(picked === key ? null : key)}>
                {key}
              </th>
              <td className={cn("border-b p-0 align-top", on && "bg-accent/60")}>
                <Languages word={key} list={list} onStartTyping={onStartTyping} />
              </td>
            </tr>
          )
        })}
      </tbody>
    </table>
  )
}

/** A key's languages, one under another, as i18n.json keeps them: off screen, not laid out or drawn. */
function Languages({ word, list, onStartTyping }: { word: string; list: string[]; onStartTyping: () => void }) {
  return (
    <table className="w-full table-fixed border-separate border-spacing-0 [contain-intrinsic-size:auto_160px] [content-visibility:auto] [&_tr:last-child>td]:border-b-0">
      <colgroup>
        <col style={{ width: "3rem" }} />
        <col />
      </colgroup>
      <tbody>
        {list.map((locale) => (
          <tr key={locale}>
            <th scope="row" className="px-2 pt-[9px] pb-2.5 text-left align-top text-sm leading-5 font-normal text-muted-foreground select-none">
              {locale}
            </th>
            <CellView word={word} locale={locale} onStartTyping={onStartTyping} />
          </tr>
        ))}
      </tbody>
    </table>
  )
}

/**
 * One translation: saved a moment after typing stops; what others type shown in it, unless it is being typed in
 * here; who else is in it as faces; a draft marked, with × to take it back out.
 */
function CellView({ word: key, locale, onStartTyping }: { word: string; locale: string; onStartTyping: () => void }) {
  const [cell] = useSignal(T.cellOf(T.cid(key, locale)))
  const [editable] = useSignal(T.editable)
  const [selected] = useSignal(T.selected)
  const area = React.useRef<HTMLTextAreaElement>(null)
  const dirty = React.useRef(false)
  const timer = React.useRef<ReturnType<typeof setTimeout> | undefined>(undefined)

  // Somebody else's save or keystroke, shown, unless this cell is being typed in here, which it would clobber.
  React.useEffect(() => {
    const el = area.current
    if (!el) return
    const focused = document.activeElement === el
    if (focused && (dirty.current || cell.typing)) return
    const text = cell.typing ? cell.typing.text : (cell.text ?? "")
    if (el.value !== text) el.value = text
  }, [cell])

  const flush = async () => {
    clearTimeout(timer.current)
    timer.current = undefined
    if (!dirty.current || !area.current) return
    const text = area.current.value === "" ? null : area.current.value
    try {
      await T.put(key, locale, text)
      // Typed again while that was on its way: that is still to be saved.
      if (timer.current === undefined) dirty.current = false
    } catch (e) {
      complain(e)
    }
  }
  const missing = !cell.draft && !cell.text && !cell.typing
  return (
    <td
      className={cn(
        "relative border-r border-b p-0 align-top",
        cell.draft && "bg-primary/10",
        missing && "bg-destructive/5",
        cell.editors.length > 0 && "outline-2 -outline-offset-2 outline-amber-500/70",
      )}
      data-key={key}
      data-locale={locale}
    >
      <Textarea
        ref={area}
        rows={1}
        defaultValue={cell.typing ? cell.typing.text : (cell.text ?? "")}
        aria-label={tr("{0} in {1}", key, locale)}
        spellCheck
        lang={locale}
        readOnly={!editable}
        placeholder={cell.typing ? "" : tr("missing")}
        className={cn(
          "block min-h-10 resize-none rounded-none border-0 bg-transparent px-2 py-2.5 leading-5 shadow-none placeholder:text-destructive/60 placeholder:italic focus-visible:bg-background focus-visible:ring-2 focus-visible:ring-inset md:text-sm dark:bg-transparent",
          cell.typing && "text-muted-foreground italic",
        )}
        onFocus={() => {
          T.focusedKey.set(key)
          T.say("editing", { key, locale, name: T.myName() })
        }}
        onBlur={() => {
          void flush()
          T.say("idle", {})
          if (T.focusedKey.peek() === key) T.focusedKey.set(null)
          // What arrived while this had the focus, now that it may be shown.
          const now = T.cellOf(T.cid(key, locale)).peek()
          if (!dirty.current && area.current) area.current.value = now.text ?? ""
        }}
        onChange={() => {
          if (!editable || !area.current) return
          dirty.current = true
          T.say("typing", { key, locale, text: area.current.value, name: T.myName() })
          clearTimeout(timer.current)
          timer.current = setTimeout(flush, 400)
        }}
        onKeyDown={(e) => {
          if (e.key === "Escape") area.current?.blur()
          // Typing in what is published starts a session: that is where edits are made.
          else if (!editable && e.key.length === 1 && !e.ctrlKey && !e.metaKey) onStartTyping()
        }}
      />
      {cell.editors.length > 0 && (
        <span className="absolute top-1 right-1 flex -space-x-1">
          {cell.editors.slice(0, 3).map((p) => (
            <Tip key={p.who} label={cell.typing?.who === p.who ? tr("{0} is typing…", p.name) : tr("{0} is editing", p.name)}>
              <Avatar role="img" aria-label={cell.typing?.who === p.who ? tr("{0} is typing…", p.name) : tr("{0} is editing", p.name)} className="size-5 border border-background">
                <AvatarFallback className="bg-amber-500 text-[0.5625rem] font-semibold text-white">{initials(p.name)}</AvatarFallback>
              </Avatar>
            </Tip>
          ))}
        </span>
      )}
      {cell.draft && (
        <Tip label={cell.text === null ? tr("Removed in this session by {0}", cell.by ?? tr("someone")) : tr("Draft by {0}; not published yet", cell.by ?? tr("someone"))}>
          <span className="absolute top-0.5 left-0.5 block p-0.5" aria-label={tr("Draft")}>
            <span className="block size-1.5 rounded-full bg-primary" />
          </span>
        </Tip>
      )}
      {selected && cell.draft && (
        <span className="absolute right-1 bottom-1 hidden [td:focus-within>&]:inline-flex [td:hover>&]:inline-flex">
          <Tip label={tr("Undo this session's edit")}>
            <Button
              size="icon-xs"
              variant="ghost"
              className="text-muted-foreground"
              aria-label={tr("Undo the edit to {0} in {1}", key, locale)}
              onMouseDown={(e) => e.preventDefault()}
              onClick={async () => {
                clearTimeout(timer.current)
                dirty.current = false
                try {
                  const back = await T.revert(key, locale)
                  if (area.current) area.current.value = back ?? ""
                } catch (e) {
                  complain(e)
                }
              }}
            >
              <XIcon />
            </Button>
          </Tip>
        </span>
      )}
    </td>
  )
}

function NewSession({ onClose }: { onClose: () => void }) {
  const [name, setName] = React.useState("")
  return (
    <FormDialog
      title={tr("New session")}
      description={tr("Drafts made in a session are seen only by translators, until it is applied.")}
      saveLabel={tr("Open session")}
      cancelLabel={tr("Cancel")}
      onOpenChange={(open) => !open && onClose()}
      onError={complain}
      onSave={async () => {
        if (!name.trim()) throw new Error(tr("Say what this session is for."))
        await T.createSession(name.trim())
        onClose()
      }}
    >
      <Input autoFocus value={name} onChange={(e) => setName(e.target.value)} placeholder={tr("Spring copy review")} aria-label={tr("Session name")} />
    </FormDialog>
  )
}

function AddKey({ onClose }: { onClose: () => void }) {
  const [locales] = useSignal(T.locales)
  const [key, setKey] = React.useState("")
  const [locale, setLocale] = React.useState(locales[0] ?? "en")
  const [text, setText] = React.useState("")
  return (
    <FormDialog
      title={tr("Add a key")}
      description={tr("A new string, with its first translation.")}
      saveLabel={tr("Add")}
      cancelLabel={tr("Cancel")}
      onOpenChange={(open) => !open && onClose()}
      onError={complain}
      onSave={async () => {
        if (!key.trim() || !locale.trim()) throw new Error(tr("A key and a locale are needed, such as home.title and en."))
        await T.addKey(key.trim(), locale.trim().toLowerCase(), text)
        T.search.set("")
        onClose()
        requestAnimationFrame(() => document.querySelector<HTMLElement>(`td[data-key="${CSS.escape(key.trim())}"] textarea`)?.focus())
      }}
    >
      <Field>
        <FieldLabel htmlFor="new-key">{tr("Key")}</FieldLabel>
        <Input id="new-key" className="font-mono" value={key} placeholder="home.title" onChange={(e) => setKey(e.target.value)} />
      </Field>
      <Field>
        <FieldLabel htmlFor="new-locale">{tr("Locale")}</FieldLabel>
        <Autocomplete id="new-locale" value={locale} onValueChange={setLocale} suggestions={locales} placeholder={tr("A locale, or a new one: pt-br")} />
      </Field>
      <Field>
        <FieldLabel htmlFor="new-text">{tr("Text")}</FieldLabel>
        <Textarea id="new-text" rows={2} value={text} onChange={(e) => setText(e.target.value)} />
      </Field>
    </FormDialog>
  )
}
