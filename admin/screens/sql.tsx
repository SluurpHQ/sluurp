/**
 * A read-only SQL console, for what the screens do not ask: one statement at a time, against the project chosen,
 * answered as a table. Read-only is SQLite's own `query_only`, so a DELETE is refused by the database. The tables
 * are listed beside it: the app's collections by name, managed ones from `_`, Sluurp's own from `__`.
 */
import * as React from "react"
import { useSignal } from "@sluurp/react"
import { ChevronRightIcon, SearchIcon } from "lucide-react"
import { cn } from "cn"

import { Button } from "@/components/ui/button"
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty"
import { Input } from "@/components/ui/input"
import { Kbd, KbdGroup } from "@/components/ui/kbd"
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { Checkbox } from "@/components/ui/checkbox"
import { CodeView } from "@/components/sluurp/code-view"
import { api, project, projects } from "../session"
import { HeaderSlot } from "../header-slot"
import { tr } from "../i18n"

type Result = { columns: string[]; rows: unknown[][]; more: boolean; ms: number }

const KEYWORDS = new Set(
  "select distinct from where and or not in is null like glob between as on join left right inner outer cross natural using group by order having limit offset union all except intersect case when then else end asc desc exists with values count sum avg min max cast collate escape".split(" "),
)
const CLAUSE = /\s+(FROM|WHERE|GROUP BY|ORDER BY|HAVING|LIMIT|(?:LEFT |RIGHT |INNER |CROSS |NATURAL )?(?:OUTER )?JOIN|UNION(?: ALL)?|EXCEPT|INTERSECT)\b/g

/** A statement written tidily: keywords in capitals, one clause a line, strings and quoted names kept as they are. */
export const formatSql = (text: string) =>
  text
    .trim()
    .split(/('(?:[^']|'')*'|"(?:[^"]|"")*")/)
    .map((part, i) => (i % 2 ? part : part.replace(/\s+/g, " ").replace(/\s*,\s*/g, ", ").replace(/[A-Za-z_]+/g, (w) => (KEYWORDS.has(w.toLowerCase()) ? w.toUpperCase() : w))))
    .join("")
    .replace(CLAUSE, "\n$1")

/** The statement's `SELECT <list> FROM <table>`: where the list is, and the table. */
const shapeOf = (text: string) => {
  const m = /^(\s*select\s+)([\s\S]*?)(\s+from\s+)"?(\w+)"?/i.exec(text)
  if (!m) return null
  const start = m[1]!.length
  return { start, end: start + m[2]!.length, table: m[4]!, list: m[2]!.split(",").map((c) => c.trim()).filter(Boolean) }
}

/** A full-text index's own tables, which SQLite keeps beside it: nothing to read in them. */
const shadow = (n: string) => /^__fts_.+_(config|data|docsize|idx|content)$/.test(n)
const FOLDED = "sluurp.sql.folded"

export function SqlScreen() {
  const [current] = useSignal(project)
  const [all] = useSignal(projects)
  const [on, setOn] = React.useState(current)
  const [sql, setSql] = React.useState("SELECT name, type\nFROM sqlite_master\nWHERE type = 'table'\nORDER BY name")
  const [result, setResult] = React.useState<Result | null>(null)
  const [problem, setProblem] = React.useState("")
  const [running, setRunning] = React.useState(false)
  const [tables, setTables] = React.useState<string[]>([])
  const [reading, setReading] = React.useState("")
  const [columns, setColumns] = React.useState<Record<string, string[]>>({})

  const send = React.useCallback((statement: string): Promise<Result> => api().send("/sql", { method: "POST", body: { sql: statement, project: on } }), [on])
  React.useEffect(() => {
    send("SELECT name FROM sqlite_master WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY name").then(
      (out) => setTables(out.rows.map((r) => String(r[0]))),
      (e) => setProblem(String(e?.message ?? e)),
    )
  }, [send])

  // The columns of the table the statement reads, asked once each.
  const shape = shapeOf(sql)
  React.useEffect(() => {
    const table = shape?.table
    if (!table || columns[table]) return
    send(`SELECT name FROM pragma_table_info('${table.replace(/'/g, "''")}')`).then(
      (out) => setColumns((c) => ({ ...c, [table]: out.rows.map((r) => String(r[0])) })),
      () => setColumns((c) => ({ ...c, [table]: [] })),
    )
  }, [shape?.table, columns, send])

  const run = async (statement = sql) => {
    const tidy = formatSql(statement)
    setSql(tidy)
    setRunning(true)
    setProblem("")
    try {
      setResult(await send(tidy))
    } catch (e) {
      setResult(null)
      setProblem(String((e as Error)?.message ?? e))
    } finally {
      setRunning(false)
    }
  }
  /** Where the caret is in the editor, and the column list over it: open by Ctrl+Space, by typing in the SELECT list, or by clicking its `*`. */
  const [caret, setCaret] = React.useState(0)
  const [picking, setPicking] = React.useState(false)
  const [active, setActive] = React.useState("")
  const known = shape ? (columns[shape.table] ?? []) : []
  // A word being typed in the SELECT list, not yet a column: the columns starting with it.
  const typed = shape && caret >= shape.start && caret <= shape.end ? /\w*$/.exec(sql.slice(shape.start, caret))![0] : ""
  const partial = typed && !known.includes(typed) ? typed : ""
  const listed = partial ? known.filter((c) => c.toLowerCase().startsWith(partial.toLowerCase())) : known
  const editor = () => document.querySelector<HTMLTextAreaElement>("[data-sql-editor] textarea")

  /** A column ticked or unticked: the SELECT list written again (all of them is `*`), what was half typed gone. */
  const toggle = (name: string) => {
    if (!shape) return
    const now = shape.list.filter((c) => c !== "*" && c !== partial)
    const list = now.includes(name) ? now.filter((c) => c !== name) : [...now, name]
    const written = list.length ? list.join(", ") : "*"
    setSql(formatSql(sql.slice(0, shape.start) + written + sql.slice(shape.end)))
    // The caret after the list: nothing half typed is left to narrow it.
    const at = shape.start + written.length
    setCaret(at)
    requestAnimationFrame(() => editor()?.setSelectionRange(at, at))
  }
  const read = (name: string) => {
    setReading(name)
    void run(`SELECT * FROM ${name} LIMIT 100`)
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col md:flex-row">
      <Tables tables={tables} reading={reading} onRead={read} />
      <div className="flex min-h-0 min-w-0 flex-1 flex-col">
        <div className="grid gap-2 border-b p-2 md:p-3">
          {/* The project read, in the header bar as the first admin had it. */}
          <HeaderSlot>
            <Select items={all.map((p) => ({ value: p, label: p }))} value={on} onValueChange={(v) => setOn(v as string)}>
              <SelectTrigger className="w-36 sm:w-40" aria-label={tr("Project")}>
                <SelectValue />
              </SelectTrigger>
              <SelectContent><SelectGroup>
                {all.map((p) => (
                  <SelectItem key={p} value={p}>
                    {p}
                  </SelectItem>
                ))}
              </SelectGroup></SelectContent>
            </Select>
          </HeaderSlot>
          <span className="text-sm text-muted-foreground">{tr("Read-only, one statement at a time")}</span>
          <div className="relative" data-sql-editor="">
            <CodeView
              editable
              numbers={false}
              code={sql}
              onChange={(text: string) => {
                setSql(text)
                requestAnimationFrame(() => {
                  const at = editor()?.selectionStart ?? 0
                  setCaret(at)
                  // Typing a word in the SELECT list opens the columns that start with it.
                  const sh = shapeOf(text)
                  if (sh && at >= sh.start && at <= sh.end && /\w$/.test(text.slice(sh.start, at))) setPicking(true)
                })
              }}
              aria-label="SQL"
              className="max-h-48 min-h-24 rounded-md border bg-background"
              onClick={(e: React.MouseEvent) => {
                const area = e.target as HTMLTextAreaElement
                const at = area.selectionStart ?? 0
                setCaret(at)
                // On the `*`: the columns to pick from.
                setPicking(!!shape && sql[at] === "*" || sql[at - 1] === "*")
              }}
              onKeyDown={(e: React.KeyboardEvent) => {
                if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
                  e.preventDefault()
                  setPicking(false)
                  void run()
                } else if (e.key === " " && e.ctrlKey) {
                  e.preventDefault()
                  setCaret((e.target as HTMLTextAreaElement).selectionStart ?? 0)
                  setPicking(true)
                } else if (picking && listed.length && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
                  e.preventDefault()
                  const i = listed.indexOf(active)
                  setActive(listed[(i + (e.key === "ArrowDown" ? 1 : listed.length - 1) + (i < 0 && e.key === "ArrowUp" ? 1 : 0)) % listed.length]!)
                } else if (picking && active && (e.key === "Enter" || e.key === "Tab")) {
                  e.preventDefault()
                  toggle(active)
                } else if (picking && e.key === "Escape") {
                  e.preventDefault()
                  setPicking(false)
                }
              }}
              onBlur={() => setPicking(false)}
            />
            {/* The columns of the table the statement reads, ticked as the SELECT list has them. */}
            {picking && shape && listed.length > 0 && (
              <div role="listbox" aria-multiselectable="true" aria-label={tr("Columns of {0}", shape.table)}
                className="absolute inset-x-0 top-full z-30 mt-1 max-h-64 overflow-y-auto rounded-md border bg-popover p-1 text-sm text-popover-foreground shadow-md"
                onMouseDown={(e) => e.preventDefault()}>
                <p className="px-2 py-1 text-xs text-muted-foreground">{tr("Columns of {0}", shape.table)}</p>
                {listed.map((c) => {
                  const on = shape.list.includes("*") || shape.list.includes(c)
                  return (
                    <div key={c} role="option" aria-selected={on}
                      className={cn("flex items-center gap-2 rounded-sm px-2 py-1.5 font-mono text-xs hover:bg-accent", active === c && "bg-accent")}
                      ref={(el) => { if (el && active === c) el.scrollIntoView({ block: "nearest" }) }}
                      onMouseMove={() => setActive(c)}
                      onClick={() => toggle(c)}>
                      <Checkbox checked={on} tabIndex={-1} aria-label={c} />
                      {c}
                    </div>
                  )
                })}
              </div>
            )}
          </div>
          <div className="flex items-center gap-3">
            <Button size="sm" disabled={running} onClick={() => run()}>
              {running ? tr("Running…") : tr("Run")}
            </Button>
            <KbdGroup>
              <Kbd>Ctrl</Kbd>
              <Kbd>Enter</Kbd>
            </KbdGroup>
            <span className="flex-1" />
            {result && (
              <span className="text-xs text-muted-foreground tabular-nums">
                {tr("{0}{1} rows · {2} ms", result.rows.length, result.more ? "+" : "", result.ms)}
                {result.more && ` · ${tr("first thousand shown")}`}
              </span>
            )}
          </div>
          {problem && (
            <p role="alert" className="rounded-md bg-destructive/10 px-3 py-2 font-mono text-xs text-destructive">
              {problem}
            </p>
          )}
        </div>
        <div className="min-h-0 flex-1 overflow-auto">
          {!result ? (
            !problem && (
              <Empty className="h-full">
                <EmptyHeader>
                  <EmptyTitle>{tr("Nothing run yet")}</EmptyTitle>
                  <EmptyDescription>{tr("Write a statement and run it, or pick a table.")}</EmptyDescription>
                </EmptyHeader>
              </Empty>
            )
          ) : !result.columns.length ? (
            <p className="p-3 text-sm text-muted-foreground">{tr("No columns")}</p>
          ) : (
            <Table>
              <TableHeader className="sticky top-0 bg-background">
                <TableRow>
                  {result.columns.map((c) => (
                    <TableHead key={c} className="font-mono">
                      {c}
                    </TableHead>
                  ))}
                </TableRow>
              </TableHeader>
              <TableBody className="font-mono text-xs">
                {result.rows.map((row, i) => (
                  <TableRow key={i}>
                    {row.map((v, k) => (
                      <TableCell key={k} className="max-w-[24rem] truncate">
                        {v === null ? <span className="text-muted-foreground italic">null</span> : String(v)}
                      </TableCell>
                    ))}
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
        </div>
      </div>
    </div>
  )
}

/** `?devmode=true` in the address, before the `#` or after it. */
const devMode = () => [location.search, location.hash.split("?")[1] ?? ""].some((q) => new URLSearchParams(q).get("devmode") === "true")

/** The tables, the app's own first, managed and Sluurp's after, found by typing; one pressed is read. */
function Tables({ tables, reading, onRead }: { tables: string[]; reading: string; onRead: (name: string) => void }) {
  const [find, setFind] = React.useState("")
  const [folded, setFolded] = React.useState<string[]>(() => {
    try {
      return JSON.parse(localStorage.getItem(FOLDED) ?? "[]")
    } catch {
      return []
    }
  })
  const fold = (label: string) => {
    const next = folded.includes(label) ? folded.filter((l) => l !== label) : [...folded, label]
    setFolded(next)
    try {
      localStorage.setItem(FOLDED, JSON.stringify(next))
    } catch {
      // Not kept in a private window.
    }
  }
  const words = find.trim().toLowerCase()
  const shown = tables.filter((n) => !shadow(n) && (!words || n.toLowerCase().includes(words)))
  const groups: [string, string[]][] = [
    [tr("Collections"), shown.filter((n) => !n.startsWith("_"))],
    [tr("Managed"), shown.filter((n) => n.startsWith("_") && !n.startsWith("__"))],
    // Sluurp's own tables (migrations, the swarm's log…): for a developer, with ?devmode=true in the address.
    ...(devMode() ? [["Sluurp", shown.filter((n) => n.startsWith("__"))] as [string, string[]]] : []),
  ]
  return (
    <aside className="flex max-h-48 w-full shrink-0 flex-col border-b md:max-h-none md:w-56 md:border-r md:border-b-0">
      <div className="relative border-b p-2">
        <SearchIcon className="pointer-events-none absolute top-1/2 left-4.5 size-4 -translate-y-1/2 text-muted-foreground" />
        <Input type="search" className="pl-8" value={find} onChange={(e) => setFind(e.target.value)} placeholder={tr("Find a table")} aria-label={tr("Find a table")} />
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto p-2">
        {groups
          .filter(([, names]) => names.length)
          .map(([label, names]) => (
            <div key={label}>
              <button
                type="button"
                aria-expanded={!folded.includes(label)}
                className="flex w-full items-center gap-1 rounded px-2 pt-2 pb-1 text-left text-xs font-medium text-muted-foreground hover:text-foreground"
                onClick={() => fold(label)}
              >
                <ChevronRightIcon className={cn("size-3.5 transition-transform", !folded.includes(label) && "rotate-90")} />
                {label}
              </button>
              {!folded.includes(label) &&
                names.map((name) => (
                  <button
                    key={name}
                    type="button"
                    aria-current={reading === name || undefined}
                    className="block w-full truncate rounded py-1 pr-2 pl-[26px] text-left font-mono text-xs hover:bg-accent aria-[current=true]:bg-accent aria-[current=true]:font-medium"
                    onClick={() => onRead(name)}
                  >
                    {name}
                  </button>
                ))}
            </div>
          ))}
      </div>
    </aside>
  )
}
