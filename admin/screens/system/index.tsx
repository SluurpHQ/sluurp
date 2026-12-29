/**
 * What the server is doing: traffic, latency, storage, releases. A sysadmin's screen, so it counts everything the
 * process serves: every project, the system collections too.
 */
import * as React from "react"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card } from "@/components/ui/card"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { Tip } from "@/components/sluurp/tip"
import { api, complain, notify } from "../../session"
import { ask } from "../../shell/ask"
import { fmt } from "../../format"
import { Legend, Page, Section } from "../parts"
import { LiveChart, useLive } from "./live-chart"
import { Watches } from "./watches"
import { tr } from "../../i18n"

// Blue for the one that matters, grey for what it is read against; red only for what went wrong.
// Blue whatever the theme's first chart colour is: an orange one would sit too near the errors' red.
const FIRST = "oklch(0.6 0.17 250)"
const SECOND = "var(--chart-4)"
const ERRORS = "oklch(0.6 0.22 27)"

type Stats = {
  version: string
  uptimeSeconds: number
  requests: { requests: number; errors: number; rejected: number; authFailures: number }
  realtime: { subscribers: number }
  series: { avgMs: number }[]
  projects: { name: string; collections: number; records: number; storeOps: number; databaseBytes: number; uploadBytes: number }[]
  channels: Record<string, string>
  bundles: { id: string; label?: string; commit?: string }[]
}

export function SystemScreen() {
  const [stats, setStats] = React.useState<Stats | null>(null)
  const load = React.useCallback(() => api().send("/admin/stats").then(setStats, complain), [])
  React.useEffect(() => void load(), [load])
  useLive()
  if (!stats) return <Page><p className="p-2 text-sm text-muted-foreground">{tr("Loading…")}</p></Page>

  const errorRate = stats.requests.requests ? (stats.requests.errors / stats.requests.requests) * 100 : 0
  const recent = stats.series.slice(-5)
  const avgMs = recent.length ? recent.reduce((a, b) => a + b.avgMs, 0) / recent.length : 0
  const rollback = async (channel: string) => {
    if (!(await ask(tr("Roll {0} back to the version it served before?", channel), { yes: tr("Roll back") }))) return
    try {
      const out: { bundle: string } = await api().send(`/admin/channels/${channel}/rollback`, { method: "POST" })
      notify(tr("{0} now serves {1}", channel, out.bundle.slice(0, 12)))
      await load()
    } catch (e) {
      complain(e)
    }
  }

  return (
    <Page>
      {/* One card, the figures divided inside it: lines between them, never at a row's ends. */}
      <Card className="grid grid-cols-2 gap-0 overflow-hidden py-0 sm:grid-cols-3 xl:grid-cols-6 [&>*]:-mr-px [&>*]:-mb-px [&>*]:border-r [&>*]:border-b">
        <Tile label={tr("Uptime")} value={fmt.duration(stats.uptimeSeconds)} sub={`v${stats.version}`} />
        <Tile label={tr("Requests")} value={fmt.int(stats.requests.requests)} sub={tr("{0} rejected", fmt.int(stats.requests.rejected))} />
        <Tile label={tr("Server errors")} value={fmt.int(stats.requests.errors)} sub={tr("{0}% of requests", errorRate.toFixed(2))} />
        <Tile label={tr("Latency")} value={`${avgMs.toFixed(1)} ms`} sub={tr("mean, last 5 min")} />
        <Tile label={tr("Realtime")} value={fmt.int(stats.realtime.subscribers)} sub={tr("open subscriptions")} />
        <Tile label={tr("Auth failures")} value={fmt.int(stats.requests.authFailures)} sub="401, 403" />
      </Card>

      <Section title={tr("Requests per minute")} description={tr("The last six hours, live: the minute under way as it goes. Server errors counted separately, on the same scale.")}>
        <Legend items={[[tr("Requests"), FIRST], [tr("Errors"), ERRORS]]} />
        <LiveChart
          lines={[
            { label: tr("Requests"), color: FIRST, value: (x) => x.requests },
            { label: tr("Errors"), color: ERRORS, value: (x) => x.errors },
          ]}
        />
      </Section>

      <Section title={tr("Response time")} description={tr("Milliseconds, a minute at a time over the last six hours, live: its own chart, not a second axis.")}>
        <Legend items={[[tr("Mean"), FIRST], [tr("Slowest"), SECOND]]} />
        <LiveChart
          unit=" ms"
          lines={[
            { label: tr("Mean"), color: FIRST, value: (x) => x.avgMs },
            { label: tr("Slowest"), color: SECOND, value: (x) => x.maxMs },
          ]}
        />
      </Section>

      <Section title={tr("Watches")} description={tr("An alert when a measure is above a line, or unusual against the hour before: looked at once a minute, raised as an alert event (agents can hear it) and mailed.")}>
        <Watches />
      </Section>

      <Section title={tr("Synced lists")} description={tr("The lists browsers keep current in this project: what each holds, what keeping it current has cost the server, and how the database reads it.")}>
        <SyncedLists />
      </Section>

      <Section title={tr("Storage by project")} description={tr("One database file plus its uploads.")}>
        <Legend items={[[tr("Database"), FIRST], [tr("Uploads"), SECOND]]} />
        <Storage projects={stats.projects} />
      </Section>

      <Section title={tr("Releases")} description={tr("Rolling back moves the pointer to the version served before it — code only; data is not rewound.")}>
        {Object.keys(stats.channels).length === 0 ? (
          <p className="text-sm text-muted-foreground">{tr("No channel has been deployed yet.")}</p>
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>{tr("Channel")}</TableHead>
                <TableHead>{tr("Serving")}</TableHead>
                <TableHead>{tr("Label")}</TableHead>
                <TableHead>{tr("Commit")}</TableHead>
                <TableHead />
              </TableRow>
            </TableHeader>
            <TableBody>
              {Object.entries(stats.channels).map(([name, id]) => {
                const bundle = stats.bundles.find((b) => b.id === id)
                return (
                  <TableRow key={name}>
                    <TableCell>{name}</TableCell>
                    <TableCell className="font-mono text-xs">{id.slice(0, 12)}</TableCell>
                    <TableCell>{bundle?.label ?? "—"}</TableCell>
                    <TableCell className="font-mono text-xs">{bundle?.commit?.slice(0, 7) ?? "—"}</TableCell>
                    <TableCell className="text-right">
                      <Button variant="ghost" size="sm" onClick={() => rollback(name)}>
                        {tr("Roll back")}
                      </Button>
                    </TableCell>
                  </TableRow>
                )
              })}
            </TableBody>
          </Table>
        )}
      </Section>

      <Section title={tr("Projects")}>
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>{tr("Project")}</TableHead>
              <TableHead className="text-right">{tr("Collections")}</TableHead>
              <TableHead className="text-right">{tr("Records")}</TableHead>
              <TableHead className="text-right">{tr("Store ops")}</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody className="tabular-nums">
            {stats.projects.map((p) => (
              <TableRow key={p.name}>
                <TableCell>{p.name}</TableCell>
                <TableCell className="text-right">{fmt.int(p.collections)}</TableCell>
                <TableCell className="text-right">{fmt.int(p.records)}</TableCell>
                <TableCell className="text-right">{fmt.int(p.storeOps)}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </Section>
    </Page>
  )
}

function Tile({ label, value, sub }: { label: string; value: React.ReactNode; sub?: React.ReactNode }) {
  return (
    <div className="grid gap-0.5 px-4 py-3">
      <p className="text-xs text-muted-foreground">{label}</p>
      <p className="text-xl font-semibold tracking-tight tabular-nums">{value}</p>
      <p className="truncate text-xs text-muted-foreground">{sub}</p>
    </div>
  )
}

/** Each project's database and uploads, as one bar against the largest. */
function Storage({ projects }: { projects: Stats["projects"] }) {
  const most = Math.max(1, ...projects.map((p) => p.databaseBytes + p.uploadBytes))
  return (
    <div className="grid gap-2">
      {projects.map((p) => (
        <div key={p.name} className="grid grid-cols-[minmax(0,8rem)_1fr_auto] items-center gap-3 text-sm">
          <span className="truncate">{p.name}</span>
          <Tip label={`${tr("Database")} ${fmt.bytes(p.databaseBytes)} · ${tr("Uploads")} ${fmt.bytes(p.uploadBytes)}`}>
            <div className="flex h-3 gap-0.5 overflow-hidden" style={{ width: `${Math.max(1, ((p.databaseBytes + p.uploadBytes) / most) * 100)}%` }}>
              <i className="h-full rounded-sm" style={{ background: FIRST, flex: p.databaseBytes || 0.0001 }} />
              {p.uploadBytes > 0 && <i className="h-full rounded-sm" style={{ background: SECOND, flex: p.uploadBytes }} />}
            </div>
          </Tip>
          <span className="text-xs text-muted-foreground tabular-nums">{fmt.bytes(p.databaseBytes + p.uploadBytes)}</span>
        </div>
      ))}
    </div>
  )
}

/** A list a browser keeps current (see `/api/sync/connections`): what it asks for, holds and costs, and how it is read. */
type SyncedList = {
  id: string
  collection: string
  filter: string
  sort: string
  expand: string
  limit: number
  rows: number
  changes: number
  busyMs: number
  slowestMs: number
  plan: string[]
  scans: boolean
  sortsInMemory: boolean
}
type SyncConnection = { id: number; since: number; who: string | null; shapes: SyncedList[] }

function SyncedLists() {
  const [all, setAll] = React.useState<SyncConnection[] | null>(null)
  React.useEffect(() => {
    const load = () => api().send("/sync/connections").then((r: { connections: SyncConnection[] }) => setAll(r.connections), () => setAll([]))
    void load()
    const every = setInterval(load, 5000)
    return () => clearInterval(every)
  }, [])
  if (!all) return <p className="text-sm text-muted-foreground">{tr("Loading…")}</p>
  const open = all.filter((c) => c.shapes.length)
  if (!open.length) return <p className="text-sm text-muted-foreground">{tr("No browser is keeping a list current right now.")}</p>
  return (
    <div className="grid gap-4">
      {open.map((c) => (
        <div key={c.id} className="min-w-0">
          <p className="truncate text-sm font-medium">
            {c.who ?? tr("Nobody signed in")}
            <span className="font-normal text-muted-foreground">{` · ${tr("since {0}", fmt.clock(c.since))}`}</span>
          </p>
          <Table className="table-fixed">
            <TableHeader>
              <TableRow>
                <TableHead>{tr("List")}</TableHead>
                <TableHead className="w-24 text-right">{tr("Rows")}</TableHead>
                <TableHead className="hidden w-24 text-right md:table-cell">{tr("Changes")}</TableHead>
                <TableHead className="hidden w-44 text-right md:table-cell">{tr("Time")}</TableHead>
                <TableHead className="w-28">{tr("Read by")}</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody className="tabular-nums">
              {c.shapes.map((l) => (
                <TableRow key={l.id}>
                  <TableCell className="truncate font-mono text-xs">{[l.collection, l.filter, l.sort && `sort ${l.sort}`, l.expand && `expand ${l.expand}`].filter(Boolean).join(" · ")}</TableCell>
                  <TableCell className="text-right">{l.limit ? `${fmt.int(l.rows)} / ${fmt.int(l.limit)}` : fmt.int(l.rows)}</TableCell>
                  <TableCell className="hidden text-right md:table-cell">{fmt.int(l.changes)}</TableCell>
                  <TableCell className="hidden text-right md:table-cell">{l.changes ? `${l.busyMs.toFixed(1)} ms, ${tr("slowest {0}", l.slowestMs.toFixed(1))}` : "—"}</TableCell>
                  <TableCell>
                    <ReadBy list={l} />
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        </div>
      ))}
    </div>
  )
}

/** How the database reads a list: from an index, through the whole table, or sorting it itself. */
function ReadBy({ list: l }: { list: SyncedList }) {
  const [label, hint] = l.scans
    ? [tr("Whole table"), tr("Every row of the table is read to find these: fine for a small table. For a large one, an index on the fields it filters by would find them directly.")]
    : l.sortsInMemory
      ? [tr("Sorts itself"), tr("The rows are sorted after they are found. For many rows, an index on the sort fields would give them in order.")]
      : [tr("Index"), tr("Found by index.")]
  // Red only for what costs: a change that took 50 ms or more to keep current.
  const variant = l.slowestMs >= 50 ? "destructive" : l.scans || l.sortsInMemory ? "outline" : "secondary"
  return (
    <Tip
      label={
        <div className="max-w-80 space-y-1">
          <p>{hint}</p>
          {l.plan.length > 0 && <p className="font-mono text-[11px] whitespace-pre-wrap opacity-80">{l.plan.join("\n")}</p>}
        </div>
      }
    >
      <Badge variant={variant}>{label}</Badge>
    </Tip>
  )
}
