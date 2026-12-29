/**
 * Every request the server answered, newest first: which failed, for whom, how slowly. One search
 * (`status:5xx and path:/api/*`, the server's `log_query`), a time window, and following along.
 * Paths are kept without their query strings, and `who` is what the request claimed: both said on the page.
 */
import * as React from "react"
import { AlertCircleIcon, RotateCwIcon } from "lucide-react"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty"
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Switch } from "@/components/ui/switch"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { Autocomplete } from "@/components/sluurp/autocomplete"
import { Tip } from "@/components/sluurp/tip"
import { useIsMobile } from "@/hooks/use-mobile"
import { cn } from "cn"
import { api, explain } from "../session"
import { HeaderSlot } from "../header-slot"
import { LOGS_PAGE as PAGE } from "./tools"
import { tr } from "../i18n"
import { pageLanguage } from "@/lib/locale"

type Entry = { id: number; time: string; method: string; path: string; status: number; ms: number; ip?: string; who?: string }

const WINDOWS: Record<string, number> = { "1h": 3600, "24h": 86_400, "7d": 7 * 86_400, "30d": 30 * 86_400, "90d": 90 * 86_400 }
const WINDOW_LABELS: Record<string, () => string> = {
  "1h": () => tr("Last hour"),
  "24h": () => tr("Last 24 hours"),
  "7d": () => tr("Last 7 days"),
  "30d": () => tr("Last 30 days"),
  "90d": () => tr("Last 90 days"),
}

const KEYS = ["status:", "method:", "path:", "who:", "ip:", "ms>", "time>"]
const VALUES: Record<string, string[]> = {
  status: ["2xx", "3xx", "4xx", "5xx", "200", "201", "400", "401", "403", "404", "500"],
  method: ["GET", "POST", "PATCH", "PUT", "DELETE"],
  path: ["/api/*", "/api/collections/*", "/_/*"],
  ms: ["100", "500", "1000"],
  time: ["now-1h", "now-2h", "now-24h", "now-7d"],
}

/** The whole search with its last word completed: a key, a value for it, or a word joining terms. */
function suggest(text: string): string[] {
  const word = /\S*$/.exec(text)![0]
  const head = text.slice(0, text.length - word.length)
  const pair = /^(\w+)([:><]=?)(.*)$/.exec(word)
  if (pair) return (VALUES[pair[1]!] ?? []).filter((v) => v.startsWith(pair[3]!) && v !== pair[3]).map((v) => head + pair[1] + pair[2] + v)
  const joins = /\S\s+$/.test(text) && !/\b(and|or|not)\s+$/.test(text) ? ["and ", "or "] : []
  return [...joins, ...KEYS].filter((k) => k.startsWith(word.toLowerCase())).map((k) => head + k)
}

const time = (value: string) => {
  const at = new Date(value)
  return `${at.toLocaleDateString(pageLanguage(), { month: "short", day: "numeric" })} ${at.toLocaleTimeString(pageLanguage(), { hour12: false })}`
}

function Status({ code }: { code: number }) {
  const warn = code >= 400 && code < 500
  return (
    <Badge variant={code >= 500 ? "destructive" : warn ? "outline" : "secondary"} className={cn("shrink-0 tabular-nums", warn && "border-amber-500/50 text-amber-700 dark:text-amber-400")}>
      {code}
    </Badge>
  )
}


export function LogsScreen() {
  const [search, setSearch] = React.useState("")
  const [window_, setWindow] = React.useState("7d")
  const [live, setLive] = React.useState(false)
  const [entries, setEntries] = React.useState<Entry[]>([])
  const [more, setMore] = React.useState(false)
  const [loading, setLoading] = React.useState(true)
  const [problem, setProblem] = React.useState("")
  const mobile = useIsMobile()

  const query = React.useCallback(
    (before?: number) => ({ where: search.trim() || undefined, from: new Date(Date.now() - WINDOWS[window_]! * 1000).toISOString(), before, limit: PAGE }),
    [search, window_],
  )
  const load = React.useCallback(async () => {
    setLoading(true)
    try {
      const out: { items: Entry[] } = await api().send("/logs", { query: query(), tentative: true })
      setProblem("")
      setEntries(out.items)
      setMore(out.items.length === PAGE)
    } catch (e) {
      // A search half typed is said under the box; the last answer stays.
      setProblem(explain(e))
    } finally {
      setLoading(false)
    }
  }, [query])

  // A term still being written (`status:`, `ms>`) is not sent; typing waits for a pause.
  React.useEffect(() => {
    if (/[:><]=?$/.test(search.trim())) return setProblem("")
    const soon = setTimeout(load, search ? 250 : 0)
    return () => clearTimeout(soon)
  }, [load])

  React.useEffect(() => {
    if (!live) return
    const every = setInterval(() => !document.hidden && load(), 5000)
    return () => clearInterval(every)
  }, [live, load])

  const loadMore = async () => {
    const last = entries.at(-1)
    if (!last) return
    try {
      const out: { items: Entry[] } = await api().send("/logs", { query: query(last.id) })
      setEntries((now) => [...now, ...out.items])
      setMore(out.items.length === PAGE)
    } catch (e) {
      setProblem(explain(e))
    }
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-2 p-2 md:gap-3 md:p-3">
      {/* In the header bar, as the first admin had it: the search across, the window, following, again. */}
      <HeaderSlot fill>
      <div className="flex min-w-0 flex-1 items-center gap-2">
        <Autocomplete
          value={search}
          onValueChange={setSearch}
          suggestions={() => suggest(search)}
          placeholder="status:5xx and path:/api/* and time>now-2h"
          aria-label={tr("Search logs")}
          className={cn("h-8 min-w-0 flex-1 font-mono text-xs", problem && "border-destructive ring-destructive/20")}
        />
        <Select items={Object.keys(WINDOWS).map((w) => ({ value: w, label: WINDOW_LABELS[w]!() }))} value={window_} onValueChange={(v) => setWindow((v as string) || "7d")}>
          <SelectTrigger className="w-28 sm:w-36" aria-label={tr("Time window")}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent><SelectGroup>
            {Object.keys(WINDOWS).map((w) => (
              <SelectItem key={w} value={w}>
                {WINDOW_LABELS[w]!()}
              </SelectItem>
            ))}
          </SelectGroup></SelectContent>
        </Select>
        <label className="flex shrink-0 items-center gap-2 px-1 text-sm text-muted-foreground">
          <Switch checked={live} onCheckedChange={setLive} aria-label={tr("Follow")} />
          <span className="hidden sm:inline">{tr("Follow")}</span>
        </label>
        <Tip label={tr("Refresh")}>
          <Button variant="ghost" size="icon" onClick={load} aria-label={tr("Refresh")}>
            <RotateCwIcon />
          </Button>
        </Tip>
      </div>
      </HeaderSlot>
      {problem && (
        <div role="status" className="flex items-center gap-2 rounded-md border border-destructive/20 bg-destructive/5 px-3 py-2 font-mono text-xs text-destructive">
          <AlertCircleIcon className="size-3.5 shrink-0" />
          {problem}
        </div>
      )}
      {!entries.length ? (
        <Empty className="flex-1">
          <EmptyHeader>
            <EmptyTitle>{loading ? tr("Loading…") : search.trim() ? tr("No requests match") : tr("No requests yet")}</EmptyTitle>
            <EmptyDescription>{search.trim() ? tr("Nothing in this window matches {0}.", search.trim()) : tr("Requests show here as they come in.")}</EmptyDescription>
          </EmptyHeader>
          {search.trim() && !loading && (
            <Button variant="outline" size="sm" onClick={() => setSearch("")}>
              {tr("Clear search")}
            </Button>
          )}
        </Empty>
      ) : (
        <div className="min-h-0 flex-1 overflow-auto rounded-lg border">
          {mobile ? (
            <ul>
              {entries.map((e) => (
                <li key={e.id} className="border-b px-3 py-2.5 last:border-b-0">
                  <div className="flex items-start gap-2">
                    <Status code={e.status} />
                    <span className="shrink-0 pt-0.5 font-mono text-xs font-medium">{e.method}</span>
                    <span className="min-w-0 pt-0.5 font-mono text-xs break-all">{e.path}</span>
                  </div>
                  <div className="mt-1 flex flex-wrap gap-x-3 font-mono text-[11px] text-muted-foreground tabular-nums">
                    <span>{time(e.time)}</span>
                    <span>{`${e.ms} ms`}</span>
                    {e.who && <span className="truncate">{e.who}</span>}
                    {e.ip && <span>{e.ip}</span>}
                  </div>
                </li>
              ))}
            </ul>
          ) : (
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>{tr("Time")}</TableHead>
                  <TableHead>{tr("Method")}</TableHead>
                  <TableHead>{tr("Status")}</TableHead>
                  <TableHead>
                    <Tip label={tr("Kept without its query string")}>
                      <span className="underline decoration-dotted underline-offset-2">{tr("Path")}</span>
                    </Tip>
                  </TableHead>
                  <TableHead className="text-right">{tr("Took")}</TableHead>
                  <TableHead>
                    <Tip label={tr("What the request claimed, unverified")}>
                      <span className="underline decoration-dotted underline-offset-2">{tr("Who")}</span>
                    </Tip>
                  </TableHead>
                  <TableHead>{tr("From")}</TableHead>
                </TableRow>
              </TableHeader>
              <TableBody className="font-mono text-xs">
                {entries.map((e) => (
                  <TableRow key={e.id}>
                    <TableCell className="text-muted-foreground tabular-nums">{time(e.time)}</TableCell>
                    <TableCell className="font-medium">{e.method}</TableCell>
                    <TableCell>
                      <Status code={e.status} />
                    </TableCell>
                    <TableCell className="max-w-[28rem] truncate">
                      <Tip label={e.path}>
                        <span>{e.path}</span>
                      </Tip>
                    </TableCell>
                    <TableCell className="text-right tabular-nums">{`${e.ms} ms`}</TableCell>
                    <TableCell className="max-w-48 truncate text-muted-foreground">{e.who ?? ""}</TableCell>
                    <TableCell className="text-muted-foreground">{e.ip ?? ""}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          )}
          {more && (
            <div className="flex justify-center p-3">
              <Button variant="outline" size="sm" onClick={loadMore}>
                {tr("Load older")}
              </Button>
            </div>
          )}
        </div>
      )}
    </div>
  )
}
