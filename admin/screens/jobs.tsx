/**
 * Scheduled jobs: what runs by itself, when it will next, and how it went. The backup once it has a schedule, and
 * every module in an app's `jobs/`, found by reading its source. Run now runs a job as its schedule would and waits.
 */
import * as React from "react"
import { ChevronRightIcon, LoaderCircleIcon, PlayIcon } from "lucide-react"
import { cn } from "cn"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Switch } from "@/components/ui/switch"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { CodeView } from "@/components/sluurp/code-view"
import { Tip } from "@/components/sluurp/tip"
import { useIsMobile } from "@/hooks/use-mobile"
import { api, complain, say } from "../session"
import { cronWords } from "../cron-words"
import { Page } from "./parts"
import { tr } from "../i18n"
import { pageLanguage } from "@/lib/locale"

type Run = { started: string; ms: number; ok: boolean; message?: string; trigger: string }
type Job = { id: string; label: string; schedule: string; enabled: boolean; next?: string; runs: Run[] }

/** Held for this long, a job runs: a click alone does nothing, so none runs by a slip. */
const HOLD = 5000

const when = (iso?: string) => {
  if (!iso) return "—"
  const d = new Date(iso)
  const year = d.getFullYear() === new Date().getFullYear() ? undefined : "numeric"
  return d.toLocaleString(pageLanguage(), { day: "numeric", month: "short", year, hour: "2-digit", minute: "2-digit" })
}


export function JobsScreen() {
  const [jobs, setJobs] = React.useState<Job[] | null>(null)
  const [running, setRunning] = React.useState<string | null>(null)
  const [opened, setOpened] = React.useState<string | null>(null)
  const mobile = useIsMobile()

  const load = React.useCallback(() => api().send("/crons").then((r: { items: Job[] }) => setJobs(r.items), complain), [])
  React.useEffect(() => void load(), [load])

  const enable = async (job: Job, on: boolean) => {
    try {
      await api().send(`/crons/${encodeURIComponent(job.id)}/enabled`, { method: "PUT", body: { enabled: on } })
      await load()
    } catch (e) {
      complain(e)
    }
  }
  const runNow = async (job: Job) => {
    setRunning(job.id)
    try {
      const run: Run = await api().send(`/crons/${encodeURIComponent(job.id)}/run`, { method: "POST", body: {} })
      say({ message: run.message ?? `${job.label}: ${run.ok ? tr("done") : tr("failed")}, ${run.ms} ms`, kind: run.ok ? "success" : "error" })
      await load()
    } catch (e) {
      complain(e)
    } finally {
      setRunning(null)
    }
  }
  const toggle = (id: string) => setOpened((o) => (o === id ? null : id))

  if (!jobs) return <Page><p className="p-2 text-sm text-muted-foreground">{tr("Loading…")}</p></Page>
  return (
    <Page>
      {mobile ? (
        <div className="grid gap-2">
          {jobs.map((job) => (
            <div key={job.id} className="rounded-lg border bg-card">
              <div className="flex items-start gap-2 p-3">
                <button type="button" className="min-w-0 flex-1 text-left" onClick={() => toggle(job.id)}>
                  <div className="font-medium">{job.label}</div>
                  <div className="truncate font-mono text-xs text-muted-foreground">{job.id}</div>
                  <div className="mt-2 flex flex-wrap items-center gap-x-3 gap-y-1 text-xs">
                    <Schedule job={job} />
                    <span className="text-muted-foreground">{`${tr("Next")}: ${when(job.next)}`}</span>
                    <Status run={job.runs[0]} />
                  </div>
                </button>
                <RunNow busy={running === job.id} onRun={() => runNow(job)} />
                <Switch checked={job.enabled} aria-label={tr("Enabled")} onCheckedChange={(on) => enable(job, on)} />
              </div>
              {opened === job.id && (
                <div className="border-t bg-muted/40 p-3">
                  <Opened job={job} />
                </div>
              )}
            </div>
          ))}
        </div>
      ) : (
        <div className="rounded-lg border">
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead className="w-10">
                  <span className="sr-only">{tr("Run")}</span>
                </TableHead>
                <TableHead>{tr("Job")}</TableHead>
                <TableHead>{tr("Schedule")}</TableHead>
                <TableHead>{tr("Enabled")}</TableHead>
                <TableHead>{tr("Next")}</TableHead>
                <TableHead>{tr("Last")}</TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {jobs.map((job) => (
                <React.Fragment key={job.id}>
                  <TableRow className="cursor-default" onClick={() => toggle(job.id)}>
                    <TableCell onClick={(e) => e.stopPropagation()}>
                      <RunNow busy={running === job.id} onRun={() => runNow(job)} />
                    </TableCell>
                    <TableCell>
                      <div className="flex items-center gap-1.5 font-medium">
                        <ChevronRightIcon className={cn("size-3.5 text-muted-foreground transition-transform", opened === job.id && "rotate-90")} />
                        {job.label}
                      </div>
                      <div className="pl-5 font-mono text-xs text-muted-foreground">{job.id}</div>
                    </TableCell>
                    <TableCell>
                      <Schedule job={job} />
                    </TableCell>
                    <TableCell onClick={(e) => e.stopPropagation()}>
                      <Switch checked={job.enabled} aria-label={tr("Enabled")} onCheckedChange={(on) => enable(job, on)} />
                    </TableCell>
                    <TableCell className="tabular-nums">{when(job.next)}</TableCell>
                    <TableCell>
                      <Status run={job.runs[0]} />
                    </TableCell>
                  </TableRow>
                  {opened === job.id && (
                    <TableRow className="hover:bg-transparent">
                      <TableCell colSpan={6} className="bg-muted/40 whitespace-normal">
                        <Opened job={job} />
                      </TableCell>
                    </TableRow>
                  )}
                </React.Fragment>
              ))}
            </TableBody>
          </Table>
        </div>
      )}
      <p className="px-1 text-sm text-pretty text-muted-foreground">
        {tr("An app's jobs are the modules in its")} <code>jobs/</code> {tr("directory, each exporting a")} <code>schedule</code> {tr("such as")} <code>"0 6 * * 1-5"</code>{" "}
        {tr("and a default function. They run as the system, and nothing in")} <code>jobs/</code> {tr("is ever served over HTTP.")}
      </p>
    </Page>
  )
}

/** Run now by holding: a ring fills around the play icon, lifting early lets go; a spinner while it runs. */
function RunNow({ busy, onRun }: { busy: boolean; onRun: () => void }) {
  const [arming, setArming] = React.useState(false)
  const timer = React.useRef(0)
  const stop = () => {
    clearTimeout(timer.current)
    setArming(false)
  }
  return (
    <Tip label={tr("Hold for 5 seconds to run now")}>
      <Button
        variant="ghost"
        size="icon-sm"
        aria-label={tr("Run now")}
        disabled={busy}
        className="relative touch-none hover:bg-transparent active:bg-transparent dark:hover:bg-transparent"
        onPointerDown={(e) => {
          if (e.button !== 0) return
          setArming(true)
          timer.current = window.setTimeout(() => {
            setArming(false)
            onRun()
          }, HOLD)
        }}
        onPointerUp={stop}
        onPointerLeave={stop}
        onPointerCancel={stop}
        onClick={(e) => e.stopPropagation()}
      >
        {busy ? <LoaderCircleIcon className="animate-spin" /> : <PlayIcon />}
        {arming && (
          <svg viewBox="0 0 24 24" className="pointer-events-none absolute inset-0 m-auto size-7 -rotate-90 text-primary" fill="none" aria-hidden="true">
            <circle cx="12" cy="12" r="10.5" stroke="currentColor" strokeOpacity=".15" strokeWidth="1.5" />
            <circle cx="12" cy="12" r="10.5" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" pathLength={100} strokeDasharray="100" className="animate-[run-arm_5s_linear_forwards] [stroke-dashoffset:100]" />
            <style>{"@keyframes run-arm{to{stroke-dashoffset:0}}"}</style>
          </svg>
        )}
      </Button>
    </Tip>
  )
}

function Status({ run }: { run?: Run }) {
  if (!run) return <span className="text-muted-foreground">{tr("never")}</span>
  return (
    <span className="inline-flex items-center gap-2">
      <Badge variant={run.ok ? "secondary" : "destructive"}>{run.ok ? tr("ok") : tr("failed")}</Badge>
      <span className="text-muted-foreground tabular-nums">{when(run.started)}</span>
    </span>
  )
}

/** A job's schedule as a pill, said in words on hover. */
function Schedule({ job }: { job: Job }) {
  return (
    <Tip label={cronWords(job.schedule)}>
      <Badge variant="secondary" className={cn("font-mono font-normal", !job.enabled && "opacity-60")}>
        {job.schedule}
      </Badge>
    </Tip>
  )
}

/** A job opened: its source (none for the backup), and its runs since the server started. */
function Opened({ job }: { job: Job }) {
  const [source, setSource] = React.useState<string | null>(null)
  React.useEffect(() => {
    api()
      .send(`/crons/${encodeURIComponent(job.id)}/source`)
      .then((r: { source: string | null }) => setSource(r.source), () => setSource(null))
  }, [job.id])
  return (
    <div className="grid gap-3">
      {source && <CodeView code={source} className="max-h-80 rounded-md border bg-background" />}
      {job.runs.length ? (
        <ul className="grid gap-1 text-xs">
          {job.runs.map((run, i) => (
            <li key={i} className="flex flex-wrap gap-3 font-mono">
              <span>{when(run.started)}</span>
              <span className={run.ok ? "" : "text-destructive"}>{run.ok ? tr("ok") : tr("failed")}</span>
              <span className="text-muted-foreground">{`${run.ms} ms · ${run.trigger}`}</span>
              {run.message && <span className="text-muted-foreground">{run.message}</span>}
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-sm text-muted-foreground">{tr("No runs since the server started.")}</p>
      )}
    </div>
  )
}
