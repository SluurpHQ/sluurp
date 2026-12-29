/**
 * Queues: how the work done later is doing (tasks, workflow runs and streams), live. The overview is read every two
 * seconds: a point a minute over the last hour, what is running and waiting now, and what each node is busy with.
 * The other tabs list each queue's tasks (retry the dead, cancel the pending), the workflows' runs, and each
 * stream's consumers and how far behind they are.
 */
import * as React from "react"
import { CartesianGrid, Line, LineChart, XAxis, YAxis } from "recharts"
import { cn } from "cn"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Card } from "@/components/ui/card"
import { ChartContainer, ChartTooltip, ChartTooltipContent, type ChartConfig } from "@/components/ui/chart"
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs"
import { Tip } from "@/components/sluurp/tip"
import { api, complain, notify } from "../session"
import { Legend, Page, Section } from "./parts"
import { tr } from "../i18n"
import { pageLanguage } from "@/lib/locale"

type Row = Record<string, any>
type Overview = {
  now: number
  series: { m: number; added: number; done: number; dead: number; wait_ms: number | null; run_ms: number | null }[]
  totals: { waiting: number; scheduled: number; running: number; dead: number; oldest_wait_ms?: number }
  runners: { node: string; runner: string; running: number; done_5m: number; done: number; last_beat: number | null; busy_with: string | null }[]
  queues: Record<string, Record<string, number>>
  streams: Record<string, { head: number; kept: number; last_at?: number; consumers: Row[] }>
  workflows: Record<string, Record<string, number>>
  nodes: { id: string; name: string; addr?: string; role: string; me?: boolean }[]
}

const BLUE = "var(--chart-1)"
const GREY = "var(--chart-4)"
const RED = "oklch(0.6 0.22 27)"

const n = (v: unknown) => (typeof v === "number" ? v : Number(v ?? 0)) || 0
const ms = (v?: number | null) => {
  if (v === null || v === undefined || !Number.isFinite(v)) return "—"
  if (v < 1000) return `${Math.round(v)} ms`
  if (v < 60_000) return `${(v / 1000).toFixed(1)} s`
  if (v < 3_600_000) return `${Math.round(v / 60_000)} min`
  return `${(v / 3_600_000).toFixed(1)} h`
}
const ago = (t?: number | null) => (t ? tr("{0} ago", ms(Date.now() - t)) : "—")
const clock = (m: number) => new Date(m * 60_000).toLocaleTimeString(pageLanguage(), { hour: "2-digit", minute: "2-digit" })

const TONE: Record<string, "secondary" | "outline" | "destructive" | "default"> = {
  pending: "outline",
  running: "default",
  succeeded: "secondary",
  dead: "destructive",
  cancelled: "outline",
  sleeping: "outline",
  waiting: "outline",
  failed: "destructive",
}
const Status = ({ s }: { s: string }) => <Badge variant={TONE[s] ?? "outline"}>{tr(s)}</Badge>

export function QueuesScreen() {
  const [tab, setTab] = React.useState("overview")
  const [o, setO] = React.useState<Overview | null>(null)
  React.useEffect(() => {
    const load = () => api().send("/admin/queues/overview?minutes=60").then(setO, () => {})
    void load()
    const every = setInterval(load, 2000)
    return () => clearInterval(every)
  }, [])
  return (
    <Page>
      <Tabs value={tab} onValueChange={(v) => setTab(v as string)}>
        <TabsList>
          <TabsTrigger value="overview">{tr("Overview")}</TabsTrigger>
          <TabsTrigger value="queues">{tr("Queues")}</TabsTrigger>
          <TabsTrigger value="workflows">{tr("Workflows")}</TabsTrigger>
          <TabsTrigger value="streams">{tr("Streams")}</TabsTrigger>
        </TabsList>
      </Tabs>
      {!o ? (
        <p className="text-sm text-muted-foreground">{tr("Loading…")}</p>
      ) : tab === "overview" ? (
        <OverviewTab o={o} />
      ) : tab === "queues" ? (
        <QueuesTab o={o} />
      ) : tab === "workflows" ? (
        <WorkflowsTab o={o} />
      ) : (
        <StreamsTab o={o} />
      )}
    </Page>
  )
}

function Nothing({ title, hint }: { title: string; hint: string }) {
  return (
    <Empty className="flex-1">
      <EmptyHeader>
        <EmptyTitle>{title}</EmptyTitle>
        <EmptyDescription>{hint}</EmptyDescription>
      </EmptyHeader>
    </Empty>
  )
}

function Tile({ label, value, sub, bad }: { label: string; value: React.ReactNode; sub?: React.ReactNode; bad?: boolean }) {
  return (
    <div className="grid content-start gap-0.5 px-4 py-3">
      <p className="text-xs text-muted-foreground">{label}</p>
      <p className={cn("text-xl font-semibold tracking-tight tabular-nums", bad && "text-destructive")}>{value}</p>
      <p className="truncate text-xs text-muted-foreground">{sub}</p>
    </div>
  )
}

/** Lines over the last hour, a point a minute. */
function Lines({ data, config, height, format }: { data: Row[]; config: ChartConfig; height: number; format: (v: number) => string }) {
  return (
    <ChartContainer config={config} className="aspect-auto w-full" style={{ height }}>
      <LineChart data={data} margin={{ left: 0, right: 8, top: 4 }}>
        <CartesianGrid vertical={false} />
        <XAxis dataKey="time" tickLine={false} axisLine={false} minTickGap={32} />
        <YAxis tickLine={false} axisLine={false} width={48} tickFormatter={(v) => format(Number(v))} />
        <ChartTooltip content={<ChartTooltipContent />} />
        {Object.keys(config).map((key) => (
          <Line key={key} dataKey={key} type="linear" stroke={`var(--color-${key})`} strokeWidth={2} dot={false} isAnimationActive={false} />
        ))}
      </LineChart>
    </ChartContainer>
  )
}

function OverviewTab({ o }: { o: Overview }) {
  // The last hour a point a minute, gaps filled with zero so a line does not jump over a quiet minute.
  const by = new Map(o.series.map((p) => [p.m, p]))
  const last = Math.floor(o.now / 60_000)
  const points: Row[] = []
  for (let m = last - 59; m <= last; m++) {
    const p = by.get(m)
    points.push({ time: clock(m), added: n(p?.added), done: n(p?.done), dead: n(p?.dead), wait: p?.wait_ms ?? 0, run: p?.run_ms ?? 0 })
  }
  const recent = points.slice(-5)
  const perMinute = recent.reduce((s, p) => s + p.done, 0) / recent.length
  const withRun = o.series.filter((p) => p.run_ms !== null)
  const avg = (k: "wait_ms" | "run_ms") => (withRun.length ? withRun.reduce((s, p) => s + n(p[k]), 0) / withRun.length : null)
  // Each node with its runners: a node with none is idle (or, in a swarm, a follower with nothing it may run).
  const nodes = o.nodes.map((node) => {
    const mine = o.runners.filter((r) => r.node === node.id || (o.nodes.length === 1 && r.node))
    return {
      ...node,
      running: mine.reduce((s, r) => s + n(r.running), 0),
      done5: mine.reduce((s, r) => s + n(r.done_5m), 0),
      done: mine.reduce((s, r) => s + n(r.done), 0),
      busy: [...new Set(mine.flatMap((r) => (r.busy_with ?? "").split(",").filter(Boolean)))],
      beat: Math.max(0, ...mine.map((r) => n(r.last_beat))),
    }
  })
  const most = Math.max(1, ...nodes.map((x) => x.done))
  return (
    <>
      <Card className="grid grid-cols-2 gap-0 overflow-hidden py-0 sm:grid-cols-3 xl:grid-cols-6 [&>*]:-mr-px [&>*]:-mb-px [&>*]:border-r [&>*]:border-b">
        <Tile label={tr("Running now")} value={n(o.totals.running)} sub={o.nodes.length === 1 ? tr("on 1 node") : tr("on {0} nodes", o.nodes.length)} />
        <Tile label={tr("Waiting")} value={n(o.totals.waiting)} sub={o.totals.oldest_wait_ms ? tr("oldest {0}", ms(o.totals.oldest_wait_ms)) : tr("none due")} />
        <Tile label={tr("Scheduled")} value={n(o.totals.scheduled)} sub={tr("due later")} />
        <Tile label={tr("Done a minute")} value={perMinute.toFixed(perMinute < 10 ? 1 : 0)} sub={tr("last 5 minutes")} />
        <Tile label={tr("Dead")} value={n(o.totals.dead)} sub={tr("out of attempts")} bad={n(o.totals.dead) > 0} />
        <Tile label={tr("Run time")} value={ms(avg("run_ms"))} sub={tr("after waiting {0}, on average", ms(avg("wait_ms")))} />
      </Card>

      <Section title={tr("Throughput")} description={tr("Tasks a minute over the last hour: added, done, and given up.")}>
        <Legend items={[[tr("Added"), GREY], [tr("Done"), BLUE], [tr("Dead"), RED]]} />
        <Lines data={points} height={200} format={(v) => String(Math.round(v))} config={{ added: { label: tr("Added"), color: GREY }, done: { label: tr("Done"), color: BLUE }, dead: { label: tr("Dead"), color: RED } }} />
      </Section>

      <Section title={tr("Time")} description={tr("On average, a minute at a time: how long a task waited after it was due, and how long it ran.")}>
        <Legend items={[[tr("Ran"), BLUE], [tr("Waited"), GREY]]} />
        <Lines data={points} height={180} format={ms} config={{ run: { label: tr("Ran"), color: BLUE }, wait: { label: tr("Waited"), color: GREY } }} />
      </Section>

      <Section title={tr("Nodes")} description={tr("What each node is running now and has finished. In a swarm every node runs the queues that may run anywhere; the leader runs the rest.")}>
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>{tr("Node")}</TableHead>
              <TableHead>{tr("Role")}</TableHead>
              <TableHead className="text-right">{tr("Running")}</TableHead>
              <TableHead className="text-right">{tr("Done, 5 min")}</TableHead>
              <TableHead>{tr("Done, last hour")}</TableHead>
              <TableHead>{tr("Busy with")}</TableHead>
              <TableHead>{tr("Heartbeat")}</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody className="tabular-nums">
            {nodes.map((x) => (
              <TableRow key={x.id}>
                <TableCell className="font-medium">
                  {x.name}
                  {x.addr && <span className="ml-1.5 font-mono text-xs font-normal text-muted-foreground">{x.addr}</span>}
                </TableCell>
                <TableCell>
                  <Badge variant={x.role === "leader" ? "default" : "outline"}>{tr(x.role)}</Badge>
                </TableCell>
                <TableCell className="text-right">{x.running}</TableCell>
                <TableCell className="text-right">{x.done5}</TableCell>
                <TableCell>
                  <span className="flex items-center gap-2">
                    <span className="h-2 rounded-full" style={{ width: Math.max(2, (x.done / most) * 120), background: BLUE }} />
                    <span className="text-muted-foreground">{x.done}</span>
                  </span>
                </TableCell>
                <TableCell className="text-muted-foreground">{x.busy.length ? x.busy.join(", ") : tr("idle")}</TableCell>
                <TableCell className="text-muted-foreground">{x.beat ? ago(x.beat) : "—"}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      </Section>
    </>
  )
}

const STATUSES = ["", "pending", "running", "succeeded", "dead", "cancelled"]

function QueuesTab({ o }: { o: Overview }) {
  const [open, setOpen] = React.useState<string | null>(null)
  const [status, setStatus] = React.useState("")
  const [tasks, setTasks] = React.useState<Row[] | null>(null)
  const load = React.useCallback(() => {
    if (!open) return
    const filter = [`queue = ${JSON.stringify(open)}`, status ? `status = ${JSON.stringify(status)}` : ""].filter(Boolean).join(" && ")
    api()
      .send(`/collections/_tasks/records?perPage=50&sort=-updated_at&filter=${encodeURIComponent(filter)}`)
      .then((r: { items: Row[] }) => setTasks(r.items), () => setTasks([]))
  }, [open, status])
  React.useEffect(() => {
    setTasks(null)
    load()
    const every = setInterval(load, 2000)
    return () => clearInterval(every)
  }, [load])
  const act = async (path: string, said: string) => {
    try {
      await api().send(path, { method: "POST" })
      notify(said)
      load()
    } catch (e) {
      complain(e)
    }
  }

  const names = Object.keys(o.queues).sort()
  if (!names.length) return <Nothing title={tr("No tasks yet")} hint={tr('Add one from server code with ctx.queue("name").add(payload); its handler is queues/<name>.js.')} />
  return (
    <>
      <Card className="py-0">
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>{tr("Queue")}</TableHead>
              <TableHead className="text-right">{tr("Pending")}</TableHead>
              <TableHead className="text-right">{tr("Running")}</TableHead>
              <TableHead className="text-right">{tr("Done")}</TableHead>
              <TableHead className="text-right">{tr("Dead")}</TableHead>
              <TableHead>{tr("Oldest waiting")}</TableHead>
              <TableHead>{tr("Heartbeat")}</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody className="tabular-nums">
            {names.map((q) => {
              const s = o.queues[q]!
              return (
                <TableRow key={q} data-state={open === q ? "selected" : undefined} className="cursor-default" onClick={() => setOpen(q)}>
                  <TableCell className="font-medium">{q}</TableCell>
                  <TableCell className="text-right">{n(s.pending)}</TableCell>
                  <TableCell className="text-right">{n(s.running)}</TableCell>
                  <TableCell className="text-right">{n(s.succeeded)}</TableCell>
                  <TableCell className={cn("text-right", n(s.dead) > 0 && "text-destructive")}>{n(s.dead)}</TableCell>
                  <TableCell className="text-muted-foreground">{s.waiting_ms !== undefined ? ms(s.waiting_ms) : "—"}</TableCell>
                  <TableCell className="text-muted-foreground">{s.heartbeat_age_ms !== undefined ? tr("{0} ago", ms(s.heartbeat_age_ms)) : "—"}</TableCell>
                </TableRow>
              )
            })}
          </TableBody>
        </Table>
      </Card>
      {open && (
        <Section title={open} description={tr("Its newest 50 tasks.")}>
          <Tabs value={status} onValueChange={(v) => setStatus(v as string)} className="mb-3">
            <TabsList className="max-w-full overflow-x-auto">
              {STATUSES.map((s) => (
                <TabsTrigger key={s} value={s}>
                  {s ? tr(s.charAt(0).toUpperCase() + s.slice(1)) : tr("All")}
                </TabsTrigger>
              ))}
            </TabsList>
          </Tabs>
          {tasks === null ? (
            <p className="text-sm text-muted-foreground">{tr("Loading…")}</p>
          ) : !tasks.length ? (
            <p className="text-sm text-muted-foreground">{tr("None.")}</p>
          ) : (
            <Table className="table-fixed">
              <TableHeader>
                <TableRow>
                  <TableHead className="w-28">{tr("Status")}</TableHead>
                  <TableHead className="w-16 text-right">{tr("Try")}</TableHead>
                  <TableHead>{tr("Key")}</TableHead>
                  <TableHead className="hidden w-44 md:table-cell">{tr("Due")}</TableHead>
                  <TableHead className="hidden md:table-cell">{tr("Result or error")}</TableHead>
                  <TableHead className="w-24">
                    <span className="sr-only">{tr("Actions")}</span>
                  </TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {tasks.map((t) => {
                  const said = t.error ?? (t.result === null || t.result === undefined ? "" : JSON.stringify(t.result))
                  return (
                    <TableRow key={t.id}>
                      <TableCell>
                        <Status s={t.status} />
                      </TableCell>
                      <TableCell className="text-right tabular-nums">{`${n(t.attempt)}/${n(t.attempts) || "·"}`}</TableCell>
                      <TableCell className="truncate font-mono text-xs">
                        <Tip label={t.key}>
                          <span>{t.key}</span>
                        </Tip>
                      </TableCell>
                      <TableCell className="hidden text-muted-foreground tabular-nums md:table-cell">{t.run_at ? new Date(t.run_at).toLocaleString(pageLanguage()) : "—"}</TableCell>
                      <TableCell className={cn("hidden truncate text-xs md:table-cell", t.error ? "text-destructive" : "text-muted-foreground")}>
                        <Tip label={said}>
                          <span>{said}</span>
                        </Tip>
                      </TableCell>
                      <TableCell className="text-right">
                        {t.status === "dead" || t.status === "cancelled" ? (
                          <Button size="sm" variant="outline" onClick={() => act(`/admin/tasks/${t.id}/retry`, tr("Queued again, from its first attempt"))}>
                            {tr("Retry")}
                          </Button>
                        ) : t.status === "pending" ? (
                          <Button size="sm" variant="ghost" onClick={() => act(`/admin/tasks/${t.id}/cancel`, tr("Cancelled: the task will not run"))}>
                            {tr("Cancel")}
                          </Button>
                        ) : null}
                      </TableCell>
                    </TableRow>
                  )
                })}
              </TableBody>
            </Table>
          )}
        </Section>
      )}
    </>
  )
}

const RUN_STATES = ["running", "sleeping", "waiting", "succeeded", "failed", "cancelled"]

function WorkflowsTab({ o }: { o: Overview }) {
  const [runs, setRuns] = React.useState<Row[] | null>(null)
  const load = React.useCallback(() => api().send("/collections/_workflow_runs/records?perPage=50&sort=-updated_at").then((r: { items: Row[] }) => setRuns(r.items), () => setRuns([])), [])
  React.useEffect(() => {
    void load()
    const every = setInterval(load, 2000)
    return () => clearInterval(every)
  }, [load])
  const stop = async (id: string) => {
    try {
      await api().send(`/admin/workflows/${id}/cancel`, { method: "POST" })
      notify(tr("Run stopped: it will not be resumed"))
      void load()
    } catch (e) {
      complain(e)
    }
  }
  const names = Object.keys(o.workflows).sort()
  if (!names.length) return <Nothing title={tr("No workflow has run yet")} hint={tr('Start one from server code with ctx.workflow("name").start(input); its code is workflows/<name>.js.')} />
  return (
    <>
      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,14rem),1fr))] gap-2 md:gap-3">
        {names.map((w) => {
          const s = o.workflows[w]!
          return (
            <Card key={w} className="gap-2 px-4 py-3">
              <span className="font-medium">{w}</span>
              <div className="flex flex-wrap gap-1.5">
                {RUN_STATES.filter((k) => n(s[k])).map((k) => (
                  <Badge key={k} variant={TONE[k]}>{`${tr(k)} ${n(s[k])}`}</Badge>
                ))}
              </div>
            </Card>
          )
        })}
      </div>
      <Section title={tr("Recent runs")}>
        <Table className="table-fixed">
          <TableHeader>
            <TableRow>
              <TableHead className="w-36">{tr("Workflow")}</TableHead>
              <TableHead className="w-28">{tr("Status")}</TableHead>
              <TableHead className="hidden md:table-cell">{tr("Steps done")}</TableHead>
              <TableHead>{tr("Waiting for")}</TableHead>
              <TableHead className="w-20">
                <span className="sr-only">{tr("Actions")}</span>
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {(runs ?? []).map((r) => {
              const steps = Object.keys(r.steps ?? {})
              const w = r.waiting ?? null
              const until = w?.until ? tr("until {0}", new Date(w.until).toLocaleString(pageLanguage())) : ""
              return (
                <TableRow key={r.id}>
                  <TableCell className="truncate font-medium">{r.workflow}</TableCell>
                  <TableCell>
                    <Status s={r.status} />
                  </TableCell>
                  <TableCell className="hidden truncate text-xs text-muted-foreground md:table-cell">{steps.length ? steps.join(" → ") : "—"}</TableCell>
                  <TableCell className="truncate text-xs text-muted-foreground">
                    {w ? (w.event ? [w.event, until].filter(Boolean).join(" · ") : until) : r.error ? <span className="text-destructive">{r.error}</span> : null}
                  </TableCell>
                  <TableCell className="text-right">
                    {["running", "sleeping", "waiting"].includes(r.status) && (
                      <Button size="sm" variant="ghost" onClick={() => stop(r.id)}>
                        {tr("Stop")}
                      </Button>
                    )}
                  </TableCell>
                </TableRow>
              )
            })}
          </TableBody>
        </Table>
      </Section>
    </>
  )
}

function StreamsTab({ o }: { o: Overview }) {
  const names = Object.keys(o.streams).sort()
  if (!names.length) return <Nothing title={tr("No streams yet")} hint={tr('Send events with ctx.stream("name").send(data); a consumer is streams/<name>.js with export const from = "name".')} />
  return (
    <>
      {names.map((name) => {
        const s = o.streams[name]!
        return (
          <Section key={name} title={name} description={tr("{0} events, {1} kept · last {2}", n(s.head), n(s.kept), ago(s.last_at))}>
            {s.consumers.length ? (
              <Table>
                <TableHeader>
                  <TableRow>
                    <TableHead>{tr("Consumer")}</TableHead>
                    <TableHead className="text-right">{tr("Read up to")}</TableHead>
                    <TableHead>{tr("Behind")}</TableHead>
                    <TableHead>{tr("Last read")}</TableHead>
                    <TableHead>{tr("State")}</TableHead>
                  </TableRow>
                </TableHeader>
                <TableBody className="tabular-nums">
                  {s.consumers.map((c) => (
                    <TableRow key={c.consumer}>
                      <TableCell className="font-medium">{c.consumer}</TableCell>
                      <TableCell className="text-right">{n(c.position)}</TableCell>
                      <TableCell>
                        <span className="flex items-center gap-2">
                          <span className={cn("h-2 rounded-full", !n(c.lag) && "bg-muted")} style={{ width: Math.max(2, Math.min(160, (n(c.lag) / Math.max(1, n(s.head))) * 160)), ...(n(c.lag) ? { background: BLUE } : {}) }} />
                          <span className="text-muted-foreground">{n(c.lag)}</span>
                        </span>
                      </TableCell>
                      <TableCell className="text-muted-foreground">{ago(c.read_at)}</TableCell>
                      <TableCell className={c.error ? "text-destructive" : "text-muted-foreground"}>
                        {c.error ? tr("retrying (try {0}): {1}", n(c.attempt), c.error) : n(c.lag) ? tr("catching up") : tr("up to date")}
                      </TableCell>
                    </TableRow>
                  ))}
                </TableBody>
              </Table>
            ) : (
              <p className="text-sm text-muted-foreground">{tr("No consumer reads it yet.")}</p>
            )}
          </Section>
        )
      })}
    </>
  )
}
