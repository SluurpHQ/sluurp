import * as React from "react"
import { cn } from "cn"
import { ChevronLeftIcon, MenuIcon, PlusIcon } from "lucide-react"
import { Sluurp, type FieldInfo } from "@sluurp/client"
import { useLive } from "@sluurp/react"

import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Textarea } from "@/components/ui/textarea"
import { Switch } from "@/components/ui/switch"
import { Skeleton } from "@/components/ui/skeleton"
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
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
import { DatePicker } from "@/components/sluurp/date-picker"
import { pageLanguage } from "@/lib/locale"

/*
 * An app composed as SwiftUI composes one: say what each part is, and it arranges itself for the room it has.
 * Every part works from a collection's schema with nothing else said; anything said (columns, a row, a form's
 * sections) replaces only that part.
 *
 *     <App>
 *       <SplitView>
 *         <Sidebar><Link to="pupils" /><Link to="classes" /></Sidebar>
 *         <List search sort="name" />
 *         <Detail />
 *       </SplitView>
 *     </App>
 */

type Row = Record<string, any>

/** What the parts of one split view share: which collection, which record, what fits. */
type Scope = {
  client: Sluurp
  collection: string | null
  setCollection: (name: string) => void
  selected: Row | null
  setSelected: (row: Row | null) => void
  /** How many panes fit side by side. */
  panes: 1 | 2 | 3
  /** With one pane: which. */
  showing: "sidebar" | "list" | "detail"
  setShowing: (pane: "sidebar" | "list" | "detail") => void
  /** With two: the sidebar over them. */
  sidebarOpen: boolean
  setSidebarOpen: (open: boolean) => void
  widths: { sidebar: number; list: number }
  side: "left" | "right"
}

const ScopeContext = React.createContext<Scope | null>(null)
const shared = new Sluurp()

/** The split view's state, or one of its own for a part used alone. */
function useScope(client?: Sluurp): Scope {
  const outer = React.useContext(ScopeContext)
  const own = useOwnScope(client ?? shared, 3, { sidebar: 15, list: 22 }, "left")
  return outer ?? own
}

function useOwnScope(client: Sluurp, panes: 1 | 2 | 3, widths: Scope["widths"], side: Scope["side"]): Scope {
  const [collection, setCollection] = React.useState<string | null>(null)
  const [selected, setSelected] = React.useState<Row | null>(null)
  const [showing, setShowing] = React.useState<Scope["showing"]>("list")
  const [sidebarOpen, setSidebarOpen] = React.useState(false)
  return { client, collection, setCollection, selected, setSelected, panes, showing, setShowing, sidebarOpen, setSidebarOpen, widths, side }
}

/** A pane's place: side by side while three fit, the sidebar over the others with two, one at a time with one. */
function paneStyle(s: Scope, kind: "sidebar" | "list" | "detail"): { style: React.CSSProperties; hidden: boolean } {
  const visible = s.panes === 3 || (s.panes === 2 && (kind !== "sidebar" || s.sidebarOpen)) || (s.panes === 1 && kind === s.showing)
  const width = kind === "detail" ? undefined : `${s.widths[kind]}rem`
  const style: React.CSSProperties =
    s.panes === 2 && kind === "sidebar"
      ? { position: "absolute", insetBlock: 0, [s.side]: 0, zIndex: 20, width, boxShadow: "0 10px 30px -10px rgb(0 0 0/0.3)" }
      : s.panes === 1
        ? { flex: "1 1 auto", width: "auto" }
        : kind === "detail"
          ? { flex: "1 1 0", minWidth: 0 }
          : { flex: "none", width }
  return { style: visible ? style : { ...style, display: "none" }, hidden: !visible }
}

/** "birth_date" → "Birth date". */
const labelOf = (name: string) => {
  const words = name
    .replace(/([a-z])([A-Z])/g, "$1 $2")
    .replace(/[_-]+/g, " ")
    .trim()
    .toLowerCase()
  return words.charAt(0).toUpperCase() + words.slice(1)
}
const SYSTEM = new Set(["id", "created_at", "updated_at", "created_by", "updated_by", "collectionId", "collectionName"])

/** "pupils" → "pupil". */
const one = (name: string | null) => (name && /s$/.test(name) && name.length > 3 ? name.slice(0, -1) : "record")

/** The fields of a collection, once the server has said. */
function useFields(client: Sluurp, name: string | null) {
  const [fields, setFields] = React.useState<{ of: string | null; list: FieldInfo[] }>({ of: null, list: [] })
  React.useEffect(() => {
    if (!name) return
    let live = true
    client
      .collection(name)
      .fields()
      .then((list) => live && setFields({ of: name, list }), () => {})
    return () => {
      live = false
    }
  }, [client, name])
  return fields.of === name ? fields.list : []
}

/** A record's title: its first text field with a value. */
const titleOf = (row: Row, fields: FieldInfo[]) => {
  const f = fields.find((x) => (x.type === "text" || x.type === "email") && row[x.name])
  return f ? String(row[f.name]) : String(row.id ?? "")
}

/** The titles of a collection's records, by id: a relation shown as what it points at. Asked once. */
const titled = new Map<string, Promise<Map<string, string>>>()
function useTitles(client: Sluurp, collection: string | undefined) {
  const [titles, setTitles] = React.useState<Map<string, string> | null>(null)
  React.useEffect(() => {
    if (!collection) return
    let got = titled.get(collection)
    if (!got) {
      const target = client.collection(collection)
      got = Promise.all([target.list({ perPage: 500 }), target.fields()]).then(([page, fields]) => new Map(page.items.map((r: Row) => [String(r.id), titleOf(r, fields)])))
      titled.set(collection, got)
    }
    let live = true
    got.then((t) => live && setTitles(t), () => {})
    return () => {
      live = false
    }
  }, [client, collection])
  return titles
}

/** A date as people read it ("30 Jan 1972"); empty for none. */
const date = (value: unknown) => {
  if (value === null || value === undefined || value === "") return ""
  const d = new Date(String(value))
  return Number.isNaN(+d) ? String(value) : d.toLocaleDateString(pageLanguage(), { day: "numeric", month: "short", year: "numeric" })
}

const show = (value: unknown, f?: FieldInfo) => {
  if (value === null || value === undefined || value === "") return ""
  if (f?.type === "bool") return value ? "Yes" : "No"
  if (f?.type === "date") return date(value)
  if (typeof value === "object") return JSON.stringify(value)
  return String(value)
}

/** The whole app: the window's height, what is inside arranged in it. */
function App({ className, children }: { className?: string; children?: React.ReactNode }) {
  return (
    <div data-slot="app" className={cn("flex h-svh min-h-0 flex-col bg-background text-foreground", className)}>
      {children}
    </div>
  )
}

/** Sidebar, list and detail: side by side while they fit, then the sidebar behind a button, then one at a time. The room decides, not the screen. */
function SplitView({
  prefer = {},
  client = shared,
  className,
  children,
}: {
  /** Nudges: where the sidebar sits, and how wide each pane would like to be (rem). */
  prefer?: { sidebar?: "left" | "right"; sidebarWidth?: number; listWidth?: number; detailWidth?: number }
  client?: Sluurp
  className?: string
  children?: React.ReactNode
}) {
  const ref = React.useRef<HTMLDivElement>(null)
  const widths = { sidebar: prefer.sidebarWidth ?? 15, list: prefer.listWidth ?? 22 }
  const detail = prefer.detailWidth ?? 26
  const [panes, setPanes] = React.useState<1 | 2 | 3>(3)
  React.useLayoutEffect(() => {
    const el = ref.current!
    const fit = () => {
      const rem = parseFloat(getComputedStyle(document.documentElement).fontSize) || 16
      const w = el.clientWidth / rem
      if (w) setPanes(w >= widths.sidebar + widths.list + detail ? 3 : w >= widths.list + detail ? 2 : 1)
    }
    fit()
    const ro = new ResizeObserver(() => requestAnimationFrame(fit))
    ro.observe(el)
    return () => ro.disconnect()
  }, [widths.sidebar, widths.list, detail])
  const s = useOwnScope(client, panes, widths, prefer.sidebar ?? "left")
  return (
    <ScopeContext.Provider value={s}>
      <div ref={ref} data-slot="split-view" className={cn("relative flex min-h-0 flex-1 @container", prefer.sidebar === "right" && "flex-row-reverse", className)}>
        {children}
      </div>
    </ScopeContext.Provider>
  )
}

/** The app's sections: links to its collections, and whatever else belongs there. */
function Sidebar({ className, children }: { className?: string; children?: React.ReactNode }) {
  const s = useScope()
  const { style, hidden } = paneStyle(s, "sidebar")
  return (
    <nav data-slot="views-sidebar" aria-label="Sections" inert={hidden} style={style} className={cn("flex min-h-0 flex-col gap-0.5 overflow-y-auto border-e bg-sidebar p-2 text-sidebar-foreground", className)}>
      {children}
    </nav>
  )
}

/** A section in the sidebar: chosen, its collection fills the list. The first one is chosen to begin with. */
function Link({ to, icon, className, children }: { /** The collection it opens. */ to: string; icon?: React.ReactNode; className?: string; children?: React.ReactNode }) {
  const s = useScope()
  const on = s.collection === to
  React.useEffect(() => {
    if (!s.collection) s.setCollection(to)
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])
  return (
    <button
      type="button"
      aria-current={on ? "page" : undefined}
      className={cn("flex h-9 items-center gap-2 rounded-md px-2.5 text-left text-sm [&_svg]:size-4", on ? "bg-sidebar-accent font-medium text-sidebar-accent-foreground" : "text-sidebar-foreground/80 hover:bg-sidebar-accent/60", className)}
      onClick={() => {
        s.setCollection(to)
        s.setSelected(null)
        s.setSidebarOpen(false)
        s.setShowing("list")
      }}
    >
      {icon}
      <span className="truncate">{children ?? labelOf(to)}</span>
    </button>
  )
}

/** One row of a list: a title, a line under it, and something at the end. */
function Row({ leading, title, subtitle, trailing, className }: { leading?: React.ReactNode; title?: React.ReactNode; subtitle?: React.ReactNode; trailing?: React.ReactNode; className?: string }) {
  return (
    <div data-slot="views-row" className={cn("flex min-w-0 items-center gap-3", className)}>
      {leading}
      <div className="grid min-w-0 flex-1">
        <span className="truncate text-sm font-medium">{title}</span>
        {subtitle ? <span className="truncate text-xs text-muted-foreground">{subtitle}</span> : null}
      </div>
      {trailing}
    </div>
  )
}

type ListProps<T extends Row = Row> = {
  /** The collection; by default the one the sidebar has chosen. */
  of?: string
  /** A search field over the rows. */
  search?: boolean
  /** A field to sort by, `-` first for largest or newest first. */
  sort?: string
  /** Which fields, in order, as columns or under the title. By default the first that fit. */
  columns?: string[]
  /** A nudge: a table, or rows, while the room allows it. */
  prefer?: "table" | "rows"
  /** One row, drawn your way: `{(pupil) => <Row title={pupil.name} subtitle={pupil.class} />}`. */
  children?: (row: T) => React.ReactNode
  /** Its heading; by default the collection's name made readable. */
  title?: React.ReactNode
  /** Which rows to show. */
  filter?: (row: T) => boolean
  /** What the search looks in, for a row: by default every value it has. */
  searchIn?: (row: T) => string
  searchLabel?: string
  /** Beside the search: a filter menu, a sort, a button. */
  tools?: React.ReactNode
  /** Shown when no row is left to show. */
  empty?: React.ReactNode
  /** Where a row leads, instead of opening it in the detail. */
  href?: (row: T) => string
  className?: string
}

/** A collection's records: a table where its columns fit, rows where they don't; chosen, one opens in the detail. */
function List(props: ListProps) {
  const s = useScope()
  const name = props.of ?? s.collection
  const { style, hidden } = paneStyle(s, "list")
  const ref = React.useRef<HTMLElement>(null)
  const [width, setWidth] = React.useState(0)
  React.useLayoutEffect(() => {
    const el = ref.current!
    setWidth(el.clientWidth)
    const ro = new ResizeObserver(() => requestAnimationFrame(() => setWidth(el.clientWidth)))
    ro.observe(el)
    return () => ro.disconnect()
  }, [])
  return (
    <section ref={ref} data-slot="views-list" aria-label={labelOf(name ?? "")} inert={hidden} style={style} className={cn("flex min-h-0 flex-col border-e", props.className)}>
      {name ? <ListBody key={name} {...props} name={name} scope={s} width={width} /> : null}
    </section>
  )
}

function ListBody({ name, scope: s, width, search, sort, columns, prefer, title, filter, searchIn, searchLabel = "Search", tools, empty, href, children: draw }: ListProps & { name: string; scope: Scope; width: number }) {
  const fields = useFields(s.client, name)
  const { rows, ready } = useLive(name, sort ? { sort } : {}, s.client)
  const [term, setTerm] = React.useState("")
  const t = term.trim().toLowerCase()
  const kept = filter ? rows.filter(filter) : rows
  const shown = t ? kept.filter((r) => (searchIn ? searchIn(r) : Object.values(r).join(" ")).toLowerCase().includes(t)) : kept
  const usable = fields.filter((f) => f.type !== "json" && f.type !== "file" && !SYSTEM.has(f.name))
  const named = columns ? columns.flatMap((c) => usable.filter((f) => f.name === c)) : usable
  const cols = named.slice(0, Math.max(1, Math.floor(width / 144)))
  const table = prefer !== "rows" && width >= 520 && cols.length > 1
  const choose = (r: Row) => {
    if (href) return void (location.href = href(r))
    s.setSelected(r)
    s.setShowing("detail")
  }
  const on = (r: Row) => s.selected?.id === r.id
  return (
    <>
      <header className="flex h-14 shrink-0 items-center gap-2 border-b px-3">
        {s.panes === 2 && (
          <Button variant="ghost" size="icon-sm" aria-label="Sections" onClick={() => s.setSidebarOpen(!s.sidebarOpen)}>
            <MenuIcon />
          </Button>
        )}
        {s.panes === 1 && (
          <Button variant="ghost" size="icon-sm" aria-label="Sections" onClick={() => s.setShowing("sidebar")}>
            <ChevronLeftIcon />
          </Button>
        )}
        <h2 className="min-w-0 flex-1 truncate font-semibold">{title ?? labelOf(name)}</h2>
        <span className="text-xs text-muted-foreground tabular-nums">{shown.length < rows.length ? `${shown.length} / ${rows.length}` : shown.length}</span>
        <Button
          variant="ghost"
          size="icon-sm"
          aria-label="New"
          onClick={() => {
            s.setSelected({ __new: true })
            s.setShowing("detail")
          }}
        >
          <PlusIcon />
        </Button>
      </header>
      {(search || tools) && (
        <div className="flex items-center gap-2 border-b p-2">
          {search ? <Input type="search" value={term} onChange={(e) => setTerm(e.target.value)} placeholder={searchLabel} aria-label={searchLabel} className="h-8 min-w-0 flex-1" /> : <span className="flex-1" />}
          {tools}
        </div>
      )}
      <div className="min-h-0 flex-1 overflow-auto">
        {!ready && !rows.length ? (
          <div className="grid" aria-busy="true">
            {[0, 1, 2, 3].map((i) => (
              <div key={i} className="flex items-center gap-3 border-b px-3 py-3">
                <Skeleton className="size-8 rounded-full" />
                <div className="grid flex-1 gap-2">
                  <Skeleton className="h-3 w-40" />
                  <Skeleton className="h-3 w-56" />
                </div>
              </div>
            ))}
          </div>
        ) : !shown.length ? (
          <div className="p-6 text-center text-sm text-muted-foreground">{empty ?? (rows.length ? "Nothing matches." : "Nothing here yet.")}</div>
        ) : table ? (
          <table className="w-full text-sm">
            <thead className="sticky top-0 bg-background">
              <tr>
                {cols.map((c) => (
                  <th key={c.name} className="border-b px-3 py-2 text-left font-medium text-muted-foreground">
                    {labelOf(c.name)}
                  </th>
                ))}
              </tr>
            </thead>
            <tbody>
              {shown.map((r) => (
                <tr key={r.id} tabIndex={0} aria-selected={on(r)} className={cn("cursor-default outline-none focus-visible:bg-muted", on(r) ? "bg-muted" : "hover:bg-muted/50")} onClick={() => choose(r)} onKeyDown={(e) => e.key === "Enter" && choose(r)}>
                  {cols.map((c) => (
                    <td key={c.name} className="max-w-0 truncate border-b px-3 py-2">
                      <Cell row={r} field={c} client={s.client} />
                    </td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        ) : (
          <ul role="listbox" className="grid">
            {shown.map((r) => (
              <li key={r.id} role="option" aria-selected={on(r)} tabIndex={0} className={cn("cursor-default border-b px-3 py-2.5 outline-none focus-visible:bg-muted", on(r) ? "bg-muted" : "hover:bg-muted/50")} onClick={() => choose(r)} onKeyDown={(e) => e.key === "Enter" && choose(r)}>
                {draw ? (
                  draw(r)
                ) : (
                  <Row
                    title={titleOf(r, fields)}
                    subtitle={cols
                      .filter((c) => show(r[c.name], c) !== titleOf(r, fields))
                      .slice(0, 2)
                      .map((c) => show(r[c.name], c))
                      .filter(Boolean)
                      .join(" · ")}
                  />
                )}
              </li>
            ))}
          </ul>
        )}
      </div>
    </>
  )
}

/** A value as the list shows it: a relation by the title of what it points at. */
function Cell({ row, field, client }: { row: Row; field: FieldInfo; client: Sluurp }) {
  const titles = useTitles(client, field.type === "relation" ? field.relation : undefined)
  return <>{titles?.get(String(row[field.name])) ?? show(row[field.name], field)}</>
}

/** The chosen record. With one pane, a way back to the list. */
function Detail({ className, children: draw }: { /** The chosen record, drawn your way: `{(pupil) => <Form of={pupil}>…</Form>}`. By default its form. */ children?: (row: Row) => React.ReactNode; className?: string }) {
  const s = useScope()
  const { style, hidden } = paneStyle(s, "detail")
  const [asking, setAsking] = React.useState(false)
  const r = s.selected
  const remove = async () => {
    if (!r?.id || !s.collection) return
    await s.client.collection(s.collection).delete(r.id)
    s.setSelected(null)
    s.setShowing("list")
  }
  return (
    <section data-slot="views-detail" aria-label="Detail" inert={hidden} style={style} className={cn("flex min-h-0 flex-col", className)}>
      {!r ? (
        <div className="grid flex-1 place-items-center p-6 text-sm text-muted-foreground">Choose one from the list.</div>
      ) : (
        <div className="flex min-h-0 flex-1 flex-col">
          <div className="flex h-14 shrink-0 items-center gap-1 border-b px-2">
            {s.panes === 1 && (
              <Button variant="ghost" size="sm" onClick={() => s.setShowing("list")}>
                <ChevronLeftIcon />
                {labelOf(s.collection ?? "")}
              </Button>
            )}
            <span className="flex-1" />
            {!r.__new && (
              <Button variant="ghost" size="sm" className="text-destructive" onClick={() => setAsking(true)}>
                Delete
              </Button>
            )}
          </div>
          <AlertDialog open={asking} onOpenChange={setAsking}>
            <AlertDialogContent>
              <AlertDialogHeader>
                <AlertDialogTitle>Delete this record?</AlertDialogTitle>
                <AlertDialogDescription>It goes to the bin, where it can be restored.</AlertDialogDescription>
              </AlertDialogHeader>
              <AlertDialogFooter>
                <AlertDialogCancel>Cancel</AlertDialogCancel>
                <AlertDialogAction variant="destructive" onClick={remove}>
                  Delete
                </AlertDialogAction>
              </AlertDialogFooter>
            </AlertDialogContent>
          </AlertDialog>
          <div className="min-h-0 flex-1 overflow-auto p-[clamp(1rem,0.5rem+2cqi,1.5rem)]">{draw ? draw(r) : <Form key={String(r.id ?? "new")} of={r} />}</div>
        </div>
      )}
    </section>
  )
}

/** What the fields of one form share. */
type FormScope = {
  /** Not yet created: its values gathered, then created at once. */
  draft: boolean
  record: Row
  collection: string
  fields: FieldInfo[]
  client: Sluurp
}
const FormContext = React.createContext<FormScope | null>(null)

/** A record's fields, each saved as it changes; read-only where the person may not set it. */
function Form({ of, collection, className, children }: { of: Row; /** Its collection, when the record does not say. */ collection?: string; className?: string; /** Sections and fields, your way; by default every field the person may see. */ children?: React.ReactNode }) {
  const s = useScope()
  const name = collection ?? of.collectionName ?? s.collection ?? ""
  const draft = !!of.__new
  // A draft's values are gathered here as they are typed, then sent at once.
  const record = React.useRef<Row>(draft ? {} : of).current
  const fields = useFields(s.client, name)
  const [failed, setFailed] = React.useState("")
  const create = async () => {
    setFailed("")
    try {
      const filled = Object.fromEntries(Object.entries(record).filter(([, v]) => v !== "" && v !== null && v !== undefined))
      s.setSelected(await s.client.collection(name).create(filled))
    } catch (e) {
      setFailed((e as Error)?.message ?? "Not created")
    }
  }
  const f = React.useMemo(() => ({ draft, record, collection: name, fields, client: s.client }), [draft, record, name, fields, s.client])
  return (
    <FormContext.Provider value={f}>
      <div data-slot="views-form" className={cn("grid max-w-2xl gap-6", className)}>
        <h2 className="text-xl font-semibold tracking-tight">{draft ? `New ${one(name).replace(/_/g, " ")}` : titleOf(of, fields)}</h2>
        {children ?? (
          <Section>
            {fields
              .filter((x) => !SYSTEM.has(x.name))
              .map((x) => (
                <Field key={x.name} name={x.name} />
              ))}
          </Section>
        )}
        {draft && (
          <div className="flex items-center gap-3">
            <Button onClick={create}>Create</Button>
            <span className="text-sm text-destructive" role="status">
              {failed}
            </span>
          </div>
        )}
      </div>
    </FormContext.Provider>
  )
}

/** A group of fields, under a title. */
function Section({ title, footer, className, children }: { title?: React.ReactNode; /** A line under the fields. */ footer?: React.ReactNode; className?: string; children?: React.ReactNode }) {
  return (
    <fieldset data-slot="views-section" className={cn("grid gap-3 rounded-xl border bg-card p-4", className)}>
      {title ? <legend className="px-1 text-sm font-medium text-muted-foreground">{title}</legend> : null}
      {children}
      {footer ? <p className="text-xs text-muted-foreground">{footer}</p> : null}
    </fieldset>
  )
}

/** The choices for a relation: the titles of what it may point at. */
function useChoices(client: Sluurp, relation: string | undefined) {
  const titles = useTitles(client, relation)
  return titles ? [...titles].map(([value, label]) => ({ value, label })) : []
}

/** One field with the control its type wants: text, number, switch, choice, date, a related record. Saved as it changes. */
function Field({ name, label, className }: { /** The field's name in the collection. */ name: string; /** Its label, if not the name made readable. */ label?: React.ReactNode; className?: string }) {
  const f = React.useContext(FormContext)
  const info = f?.fields.find((x) => x.name === name)
  const [value, setValue] = React.useState<unknown>(f?.record[name] ?? "")
  const [saving, setSaving] = React.useState<"" | "saving" | "saved" | "error">("")
  const choices = useChoices(f?.client ?? shared, info?.type === "relation" ? info.relation : undefined)
  const id = React.useId()
  const timer = React.useRef<ReturnType<typeof setTimeout>>(undefined)
  React.useEffect(() => () => clearTimeout(timer.current), [])
  const typed = (v: unknown) => (info?.type === "number" ? (v === "" ? null : Number(v)) : v)
  const set = (v: unknown) => {
    setValue(v)
    if (!f) return
    if (f.draft) return void (f.record[name] = typed(v))
    clearTimeout(timer.current)
    timer.current = setTimeout(() => {
      setSaving("saving")
      const t = typed(v)
      f.client
        .collection(f.collection)
        .update(f.record.id, { [name]: t })
        .then(
          () => {
            f.record[name] = t
            setSaving("saved")
          },
          () => setSaving("error")
        )
    }, 400)
  }
  const locked = info?.write === "deny"
  const text = String(value ?? "")
  const control = (() => {
    if (!info) return <Input id={id} value={text} onChange={(e) => set(e.target.value)} />
    if (info.type === "bool") return <Switch id={id} checked={!!value} onCheckedChange={set} disabled={locked} />
    if (info.type === "select" || (info.type === "relation" && info.relation)) {
      const items = info.type === "select" ? (info.values ?? []).map((v) => ({ value: v, label: v })) : choices
      return (
        <Select items={items} value={text} onValueChange={(v) => set(String(v ?? ""))} disabled={locked}>
          <SelectTrigger id={id} className="w-full">
            <SelectValue placeholder="Choose" />
          </SelectTrigger>
          <SelectContent><SelectGroup>
            {items.map((o) => (
              <SelectItem key={o.value} value={o.value}>
                {o.label}
              </SelectItem>
            ))}
          </SelectGroup></SelectContent>
        </Select>
      )
    }
    if (info.type === "json") return <Textarea id={id} value={typeof value === "string" ? value : JSON.stringify(value ?? "")} onChange={(e) => set(e.target.value)} disabled={locked} />
    if (info.type === "date") {
      const day = text.slice(0, 10)
      return <DatePicker id={id} value={day ? new Date(`${day}T00:00:00`) : null} onValueChange={(d) => set(d ? `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}` : "")} className="w-full" />
    }
    const type = info.type === "number" ? "number" : info.type === "email" ? "email" : info.type === "url" ? "url" : "text"
    return <Input id={id} type={type} value={text} onChange={(e) => set(e.target.value)} disabled={locked} readOnly={locked} />
  })()
  return (
    <div data-slot="views-field" className={cn("grid gap-1.5", className)}>
      <label htmlFor={id} className="flex items-center gap-2 text-sm font-medium">
        {label ?? labelOf(name)}
        {info?.required ? (
          <span className="text-destructive" aria-hidden="true">
            *
          </span>
        ) : null}
        <span className="ms-auto text-xs font-normal text-muted-foreground" role="status">
          {saving === "saving" ? "Saving…" : saving === "saved" ? "Saved" : saving === "error" ? "Not saved" : ""}
        </span>
      </label>
      {control}
    </div>
  )
}

/** The app's actions, in a bar; the primary one stands out. */
function Toolbar({ className, children }: { className?: string; children?: React.ReactNode }) {
  return (
    <div role="toolbar" data-slot="views-toolbar" className={cn("flex shrink-0 flex-wrap items-center justify-end gap-2 border-t px-3 py-2", className)}>
      {children}
    </div>
  )
}

/** One action: a button whose look says what it is for. */
function Action({ role, onClick, className, children }: { /** `primary` (the one thing to do here), `destructive`, or ordinary. */ role?: "primary" | "destructive"; onClick?: () => void; className?: string; children?: React.ReactNode }) {
  return (
    <Button variant={role === "primary" ? "default" : role === "destructive" ? "destructive" : "ghost"} size="sm" className={className} onClick={onClick}>
      {children}
    </Button>
  )
}

export { App, SplitView, Sidebar, Link, List, Row, Detail, Form, Section, Field, Toolbar, Action, labelOf, date }
