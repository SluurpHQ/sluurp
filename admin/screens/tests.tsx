/**
 * Tests: the app's own, from its tests/ folder, run as a person would use the app, each in a fresh frame shown beside
 * the list. They run in a page of the core's (`/_/test-runner`: the app's import map, its code frames), framed here
 * and told by message what to run; it tells back how each went. Opened with `?run=<id>` (as `sluurp test` does,
 * in a headless browser), every test runs at once and what happened is sent to the server for it.
 */
import * as React from "react"
import { CircleCheckIcon, CircleIcon, CircleMinusIcon, CircleXIcon, FileCheckIcon, FlaskConicalIcon, LoaderCircleIcon, PlayIcon, SquareIcon } from "lucide-react"

import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { ResizableHandle, ResizablePanel, ResizablePanelGroup } from "@/components/ui/resizable"
import { CodeView } from "@/components/sluurp/code-view"
import { Tip } from "@/components/sluurp/tip"
import { useIsMobile } from "@/hooks/use-mobile"
import { cn } from "cn"
import { api, complain } from "../session"
import { tr } from "../i18n"

type Step = { n: number; depth: number; call: string; status: "pass" | "fail" | string; error?: string; at?: { url: string; line: number; column: number } }
type Result = {
  file: string
  title: string[]
  status: "passed" | "failed" | "skipped" | "running"
  error?: string
  ms: number
  steps: Step[]
  refused?: { method: string; path: string; status: number; message: string }[]
}
type Frame = { source: string; line: number } | null

const token = () => api().authStore?.token ?? ""
const titled = (t: string[]) => t.join(" › ")
const ms = (n: number) => (n >= 1000 ? `${(n / 1000).toFixed(1)} s` : `${Math.round(n)} ms`)

/** The runner page, framed: what is asked of it, and each answer as it comes. */
function useRunner(frame: React.RefObject<HTMLIFrameElement | null>, on: (m: any) => void) {
  const ready = React.useRef<Promise<void> | null>(null)
  const waiting = React.useRef(new Map<number, (f: Frame) => void>())
  const handler = React.useRef(on)
  handler.current = on
  React.useEffect(() => {
    let opened = () => {}
    ready.current = new Promise((ok) => (opened = ok))
    const listen = (e: MessageEvent) => {
      if (e.origin !== location.origin || e.source !== frame.current?.contentWindow || !e.data?.sluurpTests) return
      if (e.data.type === "ready") return opened()
      if (e.data.type === "source") {
        waiting.current.get(e.data.id)?.(e.data.frame?.source ? { source: e.data.frame.source, line: e.data.frame.line } : null)
        return void waiting.current.delete(e.data.id)
      }
      handler.current(e.data)
    }
    addEventListener("message", listen)
    return () => removeEventListener("message", listen)
  }, [frame])
  const send = React.useCallback(async (m: Record<string, unknown>) => {
    await ready.current
    frame.current?.contentWindow?.postMessage({ sluurpTests: true, token: token(), ...m }, location.origin)
  }, [frame])
  const source = React.useCallback((at: { url: string; line: number; column: number }, message = ""): Promise<Frame> => {
    const id = Math.random()
    return new Promise((ok) => {
      waiting.current.set(id, ok)
      void send({ type: "source", id, ...at, message })
    })
  }, [send])
  return { send, source }
}

function StatusIcon({ status, className }: { status: Result["status"] | "pending"; className?: string }) {
  if (status === "passed") return <CircleCheckIcon className={cn("size-4 shrink-0 text-emerald-600 dark:text-emerald-400", className)} />
  if (status === "failed") return <CircleXIcon className={cn("size-4 shrink-0 text-red-600 dark:text-red-400", className)} />
  if (status === "skipped") return <CircleMinusIcon className={cn("size-4 shrink-0 text-muted-foreground", className)} />
  if (status === "running") return <Spinner className={className} />
  return <CircleIcon className={cn("size-4 shrink-0 text-muted-foreground/50", className)} />
}

function Spinner({ className }: { className?: string }) {
  return <LoaderCircleIcon className={cn("size-4 shrink-0 animate-spin text-primary", className)} aria-hidden />
}

/** Lines of a file around one, coloured and numbered as in the file, that line lit. */
function Around({ frame, before, after, tone }: { frame: Frame; before: number; after: number; tone?: "error" | "focus" }) {
  if (!frame) return null
  const lines = frame.source.split(/\r?\n/)
  const from = Math.max(0, frame.line - 1 - before), to = Math.min(lines.length, frame.line + after)
  return <CodeView code={lines.slice(from, to).join("\n")} lineNumbers={lines.slice(from, to).map((_, k) => from + k + 1)} line={frame.line - from} tone={tone} className="max-h-72 rounded-md border text-[11px]" />
}

export function TestsScreen() {
  const mobile = useIsMobile()
  const frame = React.useRef<HTMLIFrameElement>(null)
  const [files, setFiles] = React.useState<string[] | null>(null)
  const [catalog, setCatalog] = React.useState<Record<string, string[][]>>({})
  const [results, setResults] = React.useState<Result[]>([])
  const [live, setLive] = React.useState<Result | null>(null)
  const [chosen, setChosen] = React.useState<Result | null>(null)
  const [notRun, setNotRun] = React.useState<{ file: string; title: string[] } | null>(null)
  const [running, setRunning] = React.useState(false)
  const [paged, setPaged] = React.useState(false)
  const [started, setStarted] = React.useState(false)
  const [planned, setPlanned] = React.useState<Record<string, number>>({})
  const [grep, setGrep] = React.useState(() => new URLSearchParams(location.search).get("grep") ?? "")
  const [folded, setFolded] = React.useState<string[]>([])
  const [elapsed, setElapsed] = React.useState(0)
  const report = React.useRef<{ run?: string; at: number; done?: boolean }>({ at: 0 })
  const resultsNow = React.useRef<Result[]>([])
  // A run the address asks for (`?run=`, as `sluurp test` does): started once the files are listed.
  const asked = React.useRef(new URLSearchParams(location.search).get("run"))
  resultsNow.current = results

  const sendReport = (done: boolean) => {
    const { run, at } = report.current
    if (!run) return
    void fetch("/_/tests/report", {
      method: "POST",
      headers: { Authorization: token(), "Content-Type": "application/json" },
      body: JSON.stringify({ run, report: { done, ms: performance.now() - at, results: resultsNow.current.map(({ steps, ...r }) => ({ ...r, steps: steps.length })) } }),
    }).catch(() => {})
  }

  const { send, source } = useRunner(frame, (m) => {
    if (m.type === "listed") {
      setFiles(m.files)
      setCatalog(m.titles)
      const run = asked.current
      asked.current = null
      if (run) runAll(m.files, undefined, run)
    } else if (m.type === "counted") setPlanned((p) => ({ ...p, ...m.perFile }))
    else if (m.type === "paged") setPaged(m.shown)
    else if (m.type === "stepped") setLive(m.result)
    else if (m.type === "told") {
      setResults((all) => {
        const next = [...all, m.result]
        resultsNow.current = next
        return next
      })
      if (m.result.status === "failed") setChosen((c) => c ?? m.result)
      sendReport(false)
    } else if (m.type === "failed") complain(new Error(m.message))
    else if (m.type === "done") {
      setRunning(false)
      setLive(null)
      sendReport(true)
    }
  })

  React.useEffect(() => {
    void send({ type: "list" })
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  // How long the run has gone on, ticking while it does.
  React.useEffect(() => {
    if (!running) return
    const from = performance.now()
    const tick = setInterval(() => setElapsed(performance.now() - from), 100)
    return () => clearInterval(tick)
  }, [running])

  /** Every test, or a file's, or only these by title (`a › b`): the others' results kept. */
  function runAll(only?: string[], titles?: Record<string, string[]>, run?: string) {
    if (running) return
    const again = (r: Result) => (titles ? (titles[r.file] ?? []).includes(titled(r.title)) : !!only?.includes(r.file))
    setResults((all) => (only || titles ? all.filter((r) => !again(r)) : []))
    setPlanned((p) => (only || titles ? p : {}))
    setChosen(null)
    setNotRun(null)
    setRunning(true)
    setStarted(true)
    report.current = { run, at: performance.now() }
    void send({ type: "run", files: only ?? files ?? [], grep, titles })
  }
  const stop = () => void send({ type: "stop" })

  const matches = (file: string) => (t: string[]) => !grep || `${file} ${titled(t)}`.toLowerCase().includes(grep.toLowerCase())
  const counts = {
    passed: results.filter((r) => r.status === "passed").length,
    failed: results.filter((r) => r.status === "failed").length,
    skipped: results.filter((r) => r.status === "skipped").length,
  }
  const total = results.reduce((n, r) => n + r.ms, 0)
  const plannedTotal = Object.values(planned).reduce((a, b) => a + b, 0)
  const runningFile = running ? Object.keys(planned).find((f) => (planned[f] ?? 0) > results.filter((r) => r.file === f).length) : undefined

  const list = (
    <aside className="h-full min-h-0 overflow-y-auto px-2 pb-2 text-[13px]">
      <div className="sticky top-0 z-10 grid gap-2 bg-background py-2">
        <div className="flex items-center gap-2">
          <Input className="min-w-0 flex-1" placeholder={tr("Filter tests…")} aria-label={tr("Filter tests")} value={grep} onChange={(e) => setGrep(e.target.value)} />
          {running ? (
            <Button size="sm" variant="ghost" onClick={stop}>{tr("Stop")}</Button>
          ) : (
            <Button size="sm" onClick={() => runAll()} disabled={!files?.length}>{grep ? tr("Run shown") : tr("Run all")}</Button>
          )}
        </div>
        {(running || results.length > 0) && (
          <div className="relative flex min-h-6 items-center gap-3 text-xs tabular-nums text-muted-foreground">
            {running && <Spinner />}
            <span>{ms(running ? elapsed : total)}</span>
            {running && !plannedTotal && <span>{tr("Getting a project of its own ready: the app's migrations and seeds…")}</span>}
            {results.length > 0 && <span className="flex items-center gap-1"><StatusIcon status="passed" />{`${counts.passed} ${tr("passed")}`}</span>}
            {counts.failed > 0 && <span className="flex items-center gap-1 text-red-600 dark:text-red-400"><StatusIcon status="failed" />{`${counts.failed} ${tr("failed")}`}</span>}
            {counts.skipped > 0 && <span className="flex items-center gap-1"><StatusIcon status="skipped" />{`${counts.skipped} ${tr("skipped")}`}</span>}
            {counts.failed > 0 && !running && (
              <Button size="sm" variant="ghost" className="ml-auto h-6 px-2 text-xs" onClick={() => {
                const titles: Record<string, string[]> = {}
                for (const r of results.filter((x) => x.status === "failed")) (titles[r.file] ??= []).push(titled(r.title))
                runAll(Object.keys(titles), titles)
              }}>{tr("Rerun failed")}</Button>
            )}
            {running && (
              <span className="pointer-events-none absolute inset-x-0 -bottom-2 h-0.5 overflow-hidden bg-muted">
                <span className="block h-full bg-primary transition-[width] duration-200" style={{ width: `${plannedTotal ? Math.round((results.length / plannedTotal) * 100) : 0}%` }} />
              </span>
            )}
          </div>
        )}
      </div>
      {!files ? (
        <p className="p-2 text-muted-foreground">{tr("Loading…")}</p>
      ) : !files.length ? (
        <p className="p-2 text-muted-foreground">{tr("No tests yet. Put them in tests/, named like notes.test.tsx.")}</p>
      ) : (
        <div className="divide-y overflow-hidden rounded-lg border bg-card">
          {files.filter((file) => !grep || (catalog[file] ?? []).some(matches(file))).map((file) => {
            const mine = results.filter((r) => r.file === file)
            const open = !folded.includes(file)
            const name = file.split("/").pop()!
            const n = planned[file] ?? 0
            const kept = (catalog[file] ?? []).filter(matches(file))
            const failed = mine.filter((r) => r.status === "failed").length
            return (
              <section key={file}>
                <div className="flex items-center gap-3 px-3 py-2.5">
                  <Tip label={open ? tr("Fold {0}", name) : tr("Unfold {0}", name)}>
                    <button type="button" className="flex size-8 shrink-0 items-center justify-center rounded-md bg-muted text-muted-foreground hover:text-foreground" aria-expanded={open} aria-label={open ? tr("Fold {0}", name) : tr("Unfold {0}", name)}
                      onClick={() => setFolded((f) => (open ? [...f, file] : f.filter((x) => x !== file)))}>
                      <FileCheckIcon className="size-4" />
                    </button>
                  </Tip>
                  <span className="min-w-0 flex-1">
                    <span className="block truncate font-medium">{name}</span>
                    <span className="block truncate text-xs text-muted-foreground">{file.slice(0, -name.length)}</span>
                    {running && n > 0 && mine.length < n && (
                      <span className="mt-1.5 block h-1 overflow-hidden rounded-full bg-muted"><span className="block h-full rounded-full bg-primary transition-[width] duration-200" style={{ width: `${Math.round((mine.length / n) * 100)}%` }} /></span>
                    )}
                  </span>
                  <span className="shrink-0 text-xs tabular-nums text-muted-foreground">
                    {running && n && mine.length < n ? `${mine.length}/${n}` : !mine.length ? "" : failed ? <span className="text-red-600 dark:text-red-400">{`${failed} ${tr("failed")}`}</span> : `${mine.length} ${tr("passed")}`}
                  </span>
                  {runningFile === file ? (
                    <Tip label={tr("Stop")}><Button size="icon-sm" variant="ghost" aria-label={tr("Stop")} onClick={stop}><SquareIcon className="size-3 fill-current" /></Button></Tip>
                  ) : (
                    <Tip label={tr("Run {0}", name)}><Button size="icon-sm" variant="ghost" aria-label={tr("Run {0}", name)} disabled={running} onClick={() => runAll([file])}><PlayIcon className="size-4 fill-current" /></Button></Tip>
                  )}
                </div>
                {open && kept.length > 0 && (
                  <div className="px-1.5 pb-1.5">
                    {kept.map((title, i) => {
                      const r = mine.find((x) => titled(x.title) === titled(title))
                      const now = !r && runningFile === file && kept.findIndex((t) => !mine.some((x) => titled(x.title) === titled(t))) === i
                      const picked = (r && chosen === r) || (!r && notRun?.file === file && titled(notRun.title) === titled(title))
                      return (
                        <div key={titled(title)} className="group/test relative">
                          <button type="button" data-result={r?.status ?? "pending"} aria-label={tr("Test: {0}", titled(title))}
                            className={cn("flex w-full items-start gap-2 rounded-md py-1.5 pr-9 pl-2 text-left hover:bg-accent", picked && "bg-accent")}
                            onClick={() => (r ? (setNotRun(null), setChosen(r)) : (setChosen(null), setNotRun({ file, title })))}>
                            <StatusIcon status={r ? r.status : now ? "running" : "pending"} className="mt-px" />
                            <span className={cn("line-clamp-2 min-w-0 flex-1 leading-snug", !r && "text-muted-foreground")}>{titled(title)}</span>
                            <span className="mt-px shrink-0 text-xs tabular-nums text-muted-foreground group-hover/test:invisible">{r ? ms(r.ms) : ""}</span>
                          </button>
                          <Tip label={tr("Run {0}", titled(title))}>
                            <Button size="icon-sm" variant="ghost" className="absolute top-0.5 right-0.5 size-7 opacity-0 group-hover/test:opacity-100 focus-visible:opacity-100 [@media(hover:none)]:opacity-100"
                              aria-label={tr("Run {0}", titled(title))} disabled={running} onClick={() => runAll([file], { [file]: [titled(title)] })}>
                              <PlayIcon className="size-3.5 fill-current" />
                            </Button>
                          </Tip>
                        </div>
                      )
                    })}
                  </div>
                )}
              </section>
            )
          })}
        </div>
      )}
    </aside>
  )

  const shown = chosen ?? (running ? live : null)
  return (
    <div className="flex min-h-0 flex-1 flex-col bg-background">
      <ResizablePanelGroup orientation={mobile ? "vertical" : "horizontal"} className="min-h-0 flex-1">
        <ResizablePanel defaultSize="32%" minSize="18%">{list}</ResizablePanel>
        <ResizableHandle />
        <ResizablePanel defaultSize="68%" minSize="30%">
          <ResizablePanelGroup orientation="vertical" className="h-full min-h-0">
            <ResizablePanel defaultSize="68%" minSize="20%">
              {/* The app as the test uses it: seen, not touched while a test runs. */}
              <div className={cn("relative h-full min-h-0 overflow-hidden bg-muted/40", running && "cursor-not-allowed")}>
                <iframe ref={frame} src="/_/test-runner" title={tr("Tests")} className={cn("absolute inset-0 size-full border-0 bg-background", !paged && "invisible", running && "pointer-events-none")} />
                {!paged && (
                  <div className="absolute inset-0 flex flex-col items-center justify-center gap-2 px-6 text-center text-sm text-balance text-muted-foreground">
                    <FlaskConicalIcon className="size-10 text-muted-foreground/60" strokeWidth={1.5} />
                    <p>{started ? tr("This test uses the API only, so there is no page to watch. Its steps are below.") : tr("Run the tests to watch each one use the app here.")}</p>
                  </div>
                )}
              </div>
            </ResizablePanel>
            <ResizableHandle />
            <ResizablePanel defaultSize="32%" minSize="10%">
              <div className="h-full overflow-y-auto p-3 text-xs">
                {shown ? <Steps result={shown} source={source} /> : notRun ? <NotRun {...notRun} source={source} /> : (
                  <p className="text-muted-foreground">{results.length ? tr("Choose a test to see its steps.") : tr("Each test's steps show here once it has run.")}</p>
                )}
              </div>
            </ResizablePanel>
          </ResizablePanelGroup>
        </ResizablePanel>
      </ResizablePanelGroup>
    </div>
  )
}

type Source = (at: { url: string; line: number; column: number }, message?: string) => Promise<Frame>

/** A test not run yet: its source, from where it is declared. */
function NotRun({ file, title, source }: { file: string; title: string[]; source: Source }) {
  const [frame, setFrame] = React.useState<Frame>(null)
  React.useEffect(() => {
    setFrame(null)
    void source({ url: `/${file}`, line: 1, column: 0 }).then((f) => {
      if (!f) return
      const name = JSON.stringify(title[title.length - 1]).slice(1, -1)
      setFrame({ source: f.source, line: f.source.split(/\r?\n/).findIndex((l) => l.includes(name)) + 1 })
    })
  }, [file, titled(title), source])
  return (
    <div className="grid gap-2">
      <p className="flex items-start gap-2 text-sm font-medium"><StatusIcon status="skipped" /><span className="min-w-0 flex-1">{titled(title)}</span><span className="text-xs font-normal text-muted-foreground">{tr("not run yet")}</span></p>
      {frame ? <Around frame={frame} before={0} after={40} /> : <p className="text-muted-foreground">{tr("Reading its source…")}</p>}
    </div>
  )
}

/** A test's steps: how each went, its call, and its line in the test; a click shows that line above. */
function Steps({ result: r, source }: { result: Result; source: Source }) {
  const [picked, setPicked] = React.useState<number | null>(null)
  const [frame, setFrame] = React.useState<Frame>(null)
  const [lines, setLines] = React.useState<Record<string, number>>({})
  const step = r.steps.find((s) => s.n === picked) ?? r.steps.find((s) => s.status === "fail") ?? r.steps[r.steps.length - 1]
  React.useEffect(() => setPicked(null), [r])
  React.useEffect(() => {
    setFrame(null)
    if (step?.at) void source(step.at, step.error ?? "").then(setFrame)
  }, [step?.at?.url, step?.at?.line, step?.at?.column, source])
  // Each step's line as written (its source map read), asked once each.
  React.useEffect(() => {
    for (const s of r.steps) {
      if (!s.at) continue
      const key = `${s.at.url}:${s.at.line}:${s.at.column}`
      if (key in lines) continue
      setLines((l) => ({ ...l, [key]: 0 }))
      void source(s.at).then((f) => setLines((l) => ({ ...l, [key]: f?.line ?? s.at!.line })))
    }
  }, [r.steps.length])
  return (
    <div className="grid gap-2">
      <p className="flex items-start gap-2 text-sm font-medium"><StatusIcon status={r.status} /><span className="min-w-0 flex-1">{titled(r.title)}</span><span className="text-xs font-normal tabular-nums text-muted-foreground">{ms(r.ms)}</span></p>
      {r.error && <pre className="rounded-md bg-red-500/10 p-2 font-mono whitespace-pre-wrap text-red-700 dark:text-red-300">{r.error}</pre>}
      <Around frame={frame} before={5} after={4} tone={step?.status === "fail" ? "error" : "focus"} />
      {r.refused?.length ? (
        <div className="grid gap-1">
          <p className="font-medium text-muted-foreground">{tr("Refused by the server")}</p>
          {r.refused.map((q, i) => (
            <p key={i} className="flex items-start gap-2 font-mono">
              <span className="shrink-0 rounded bg-muted px-1 tabular-nums">{q.status}</span>
              <span className="min-w-0 flex-1 break-words">{`${q.method} ${q.path}`}{q.message && <span className="text-muted-foreground">{` · ${q.message}`}</span>}</span>
            </p>
          ))}
        </div>
      ) : null}
      <table className="w-full border-separate border-spacing-0 overflow-hidden rounded-md border">
        <thead>
          <tr className="bg-muted/60 text-left text-muted-foreground">
            <th className="w-8 border-b px-2 py-1.5 font-medium">#</th>
            <th className="w-6 border-b py-1.5" />
            <th className="border-b px-2 py-1.5 font-medium">{tr("Step")}</th>
            <th className="w-16 border-b px-2 py-1.5 text-right font-medium">{tr("Line")}</th>
          </tr>
        </thead>
        <tbody>
          {r.steps.map((s) => (
            <tr key={s.n} className={cn("hover:bg-accent/60 [&:not(:last-child)>td]:border-b", picked === s.n ? "bg-accent" : s.status === "fail" && "bg-red-500/5")} onClick={() => setPicked(s.n)}>
              <td className="px-2 py-1.5 align-top tabular-nums text-muted-foreground">{s.n}</td>
              <td className="py-1.5 align-top">{s.status === "pass" ? <CircleCheckIcon className="mt-px size-3.5 text-emerald-600" /> : s.status === "fail" ? <CircleXIcon className="mt-px size-3.5 text-red-600" /> : <span className="mt-px flex size-3.5 items-center justify-center"><span className="size-1 rounded-full bg-muted-foreground/60" /></span>}</td>
              <td className="px-2 py-1.5 align-top font-mono break-words" style={{ paddingLeft: 8 + s.depth * 14 }}>
                {s.call}
                {s.error && s.status === "fail" && <div className="mt-0.5 text-red-600 dark:text-red-400">{s.error}</div>}
              </td>
              <td className="px-2 py-1.5 text-right align-top tabular-nums text-muted-foreground">{s.at ? lines[`${s.at.url}:${s.at.line}:${s.at.column}`] || "" : ""}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  )
}
