import * as React from "react"
import { CheckIcon, ChevronRightIcon, CircleAlertIcon, CodeXmlIcon, CopyIcon } from "lucide-react"
import { cn } from "cn"

import { Tip } from "@/components/sluurp/tip"
import { highlight } from "@/components/sluurp/code-view"

type FileDiff = { path: string; added: number; removed: number; lines: string[] }

type ToolStep = {
  /** Kept the same as steps are added, so an opened one stays open. */
  id?: string
  name: string
  input?: Record<string, unknown>
  /** What came back, as text. */
  result?: string
  /** The result is a file's text, shown as code under this path. */
  file?: string
  /** The file's text is a range of it from this line: numbered from there. */
  firstLine?: number
  diff?: FileDiff
  /** It failed: its result is the error, in red, counted in "Used 3 tools (1 failed)". */
  error?: boolean
}

// Past this many cells the longest common run is not worth working out: all of before out, all of after in.
const MAX_CELLS = 4_000_000

/** The lines that changed from `before` to `after`, `context` lines around each, the rest folded to "…". */
export function lineDiff(path: string, before: string, after: string, context = 2): FileDiff {
  const a = before ? before.split("\n") : []
  const b = after.split("\n")
  let ops: string[]
  if (a.length * b.length > MAX_CELLS) ops = [...a.map((l) => `-${l}`), ...b.map((l) => `+${l}`)]
  else {
    const n = a.length
    const m = b.length
    const lcs = Array.from({ length: n + 1 }, () => new Uint32Array(m + 1))
    for (let i = n - 1; i >= 0; i--) for (let j = m - 1; j >= 0; j--) lcs[i]![j] = a[i] === b[j] ? lcs[i + 1]![j + 1]! + 1 : Math.max(lcs[i + 1]![j]!, lcs[i]![j + 1]!)
    ops = []
    let i = 0
    let j = 0
    while (i < n || j < m) {
      if (i < n && j < m && a[i] === b[j]) ops.push(` ${a[i++]}`), j++
      else if (j < m && (i === n || lcs[i]![j + 1]! >= lcs[i + 1]![j]!)) ops.push(`+${b[j++]}`)
      else ops.push(`-${a[i++]}`)
    }
  }
  const near = ops.map((_, k) => ops.slice(Math.max(0, k - context), k + context + 1).some((o) => o[0] !== " "))
  const lines: string[] = []
  ops.forEach((o, k) => {
    if (near[k]) lines.push(o)
    else if (lines.at(-1) !== "…") lines.push("…")
  })
  if (lines[0] === "…") lines.shift()
  if (lines.at(-1) === "…") lines.pop()
  return { path, added: ops.filter((o) => o[0] === "+").length, removed: ops.filter((o) => o[0] === "-").length, lines: lines.slice(0, 400) }
}

/** A step in words: its name as a verb, and the file (or a short value) it was given. */
export function sayStep(step: ToolStep): { verb: string; object: string } {
  const name = step.name.replace(/_/g, " ")
  const input = step.input ?? {}
  const path = input.path ?? input.file
  const first = typeof path === "string" ? path.split("/").pop() : Object.values(input).find((v) => typeof v === "string" && v.length < 40)
  return { verb: `${name[0]?.toUpperCase()}${name.slice(1)}`, object: first ? String(first) : "" }
}

const readable = (text: string) => {
  const t = text.trim()
  if (!/^[[{]/.test(t)) return text
  try {
    return JSON.stringify(JSON.parse(t), null, 2)
  } catch {
    return text
  }
}

/** Shown when open, kept drawn after; opening and closing by its height. */
function Reveal({ open, children }: { open: boolean; children: () => React.ReactNode }) {
  const [drawn, setDrawn] = React.useState(open)
  if (open && !drawn) setDrawn(true)
  return (
    <div className={cn("grid min-w-0 transition-[grid-template-rows,opacity] duration-200 ease-out motion-reduce:transition-none", open ? "grid-rows-[1fr] opacity-100" : "grid-rows-[0fr] opacity-0")}>
      <div className="min-h-0 min-w-0 overflow-hidden">{drawn && children()}</div>
    </div>
  )
}

const Chevron = ({ open }: { open: boolean }) => <ChevronRightIcon className={cn("size-3 shrink-0 transition-transform", open && "rotate-90")} />

/** A file's change: its name, lines added and taken out, the lines themselves unfolded. */
function DiffCard({ diff }: { diff: FileDiff }) {
  const [open, setOpen] = React.useState(false)
  return (
    <div className="min-w-0 overflow-hidden rounded-lg border bg-background">
      <button
        type="button"
        className="flex w-full min-w-0 items-center gap-2 px-3 py-2 text-left font-mono outline-none hover:bg-muted/50 focus-visible:ring-3 focus-visible:ring-ring/50"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <CodeXmlIcon className="size-3.5 shrink-0 text-muted-foreground" />
        <span className="min-w-0 flex-1 truncate">{diff.path.split("/").pop()}</span>
        <span className="shrink-0 text-emerald-600 tabular-nums">+{diff.added}</span>
        <span className="shrink-0 text-destructive tabular-nums">-{diff.removed}</span>
        <span className="text-muted-foreground">
          <Chevron open={open} />
        </span>
      </button>
      <Reveal open={open}>
        {() => (
          <pre className="max-h-72 overflow-auto border-t py-1 font-mono text-[10px] leading-4">
            {diff.lines.map((l, i) => (
              <div
                key={i}
                className={cn(
                  "px-3",
                  l === "…" || l[0] === " " ? "text-muted-foreground" : l[0] === "+" ? "bg-emerald-500/10 text-emerald-700 dark:text-emerald-400" : "bg-destructive/10 text-destructive",
                )}
              >
                {l === "…" ? "⋯" : `${l[0] === " " ? " " : l[0]} ${l.slice(1)}`}
              </div>
            ))}
          </pre>
        )}
      </Reveal>
    </div>
  )
}

const shownInput = (step: ToolStep) => Object.entries(step.input ?? {}).filter(([k]) => !(step.diff && k === "content") && !((step.file || step.diff) && k === "path"))

function CopyStep({ step }: { step: ToolStep }) {
  const [done, setDone] = React.useState(false)
  const text = [...shownInput(step).map(([k, v]) => `${k}: ${typeof v === "string" ? v : JSON.stringify(v)}`), step.result ?? ""].filter(Boolean).join("\n")
  return (
    <Tip label={done ? "Copied" : "Copy"}>
      <button
        type="button"
        aria-label="Copy"
        className="absolute top-1.5 right-1.5 z-10 grid size-6 place-items-center rounded-md border bg-background text-muted-foreground opacity-0 transition-opacity duration-300 outline-none group-hover/step:opacity-100 hover:text-foreground focus-visible:opacity-100 focus-visible:ring-3 focus-visible:ring-ring/50 [@media(hover:none)]:opacity-100 [&_svg]:size-3"
        onClick={async () => {
          await navigator.clipboard?.writeText(text).catch(() => {})
          setDone(true)
          setTimeout(() => setDone(false), 1500)
        }}
      >
        {done ? <CheckIcon /> : <CopyIcon />}
      </button>
    </Tip>
  )
}

function StepDetails({ step, className = "px-3 pb-2" }: { step: ToolStep; className?: string }) {
  const entries = shownInput(step)
  const first = step.firstLine ?? 1
  return (
    <div className={cn("group/step relative grid min-w-0 gap-2 border-t bg-muted/30 pt-2 text-[11px]", className)}>
      <CopyStep step={step} />
      {entries.length > 0 && (
        <dl className="grid min-w-0 gap-0.5">
          {entries.map(([k, v]) => (
            <div key={k} className="flex min-w-0 gap-2">
              <dt className="shrink-0 font-mono text-muted-foreground">{k}:</dt>
              <dd className="min-w-0 truncate font-mono">{typeof v === "string" ? v : JSON.stringify(v)}</dd>
            </div>
          ))}
        </dl>
      )}
      {step.diff && <DiffCard diff={step.diff} />}
      {step.result && step.file ? (
        <div className="min-w-0 overflow-hidden rounded-lg border bg-background">
          <pre className="max-h-60 overflow-auto py-1 font-mono text-[10px] leading-4" aria-label={step.file}>
            {step.result.split("\n").map((line, i) => (
              <div key={i} className="flex gap-3 px-3">
                <span className="w-6 shrink-0 text-right text-muted-foreground select-none">{first + i}</span>
                <span className="break-words whitespace-pre-wrap">{highlight(line)}</span>
              </div>
            ))}
          </pre>
        </div>
      ) : step.error ? (
        <p className="flex items-start gap-2 rounded-md bg-destructive/[0.035] p-2 text-xs break-words whitespace-pre-wrap text-destructive/75">
          <CircleAlertIcon className="size-3.5 shrink-0" />
          <span className="min-w-0">{(step.result ?? "").replace(/^error:\s*/i, "")}</span>
        </p>
      ) : step.result ? (
        <pre className="max-h-60 overflow-auto rounded-md bg-muted/50 p-2 font-mono text-[10px] leading-4 break-words whitespace-pre-wrap">{readable(step.result)}</pre>
      ) : step.result === "" ? (
        <p className="text-center text-muted-foreground">Nothing came back.</p>
      ) : null}
    </div>
  )
}

function StepRow({ step, say }: { step: ToolStep; say: (s: ToolStep) => { verb: string; object: string } }) {
  const { verb, object } = say(step)
  const [open, setOpen] = React.useState(false)
  const empty = !shownInput(step).length && !step.diff && !step.result?.trim()
  const title = (
    <>
      <span className={cn("min-w-0 truncate", step.error && "text-destructive")}>
        {verb}
        {object && <span className="font-medium text-foreground"> {object}</span>}
      </span>
      {step.diff && (
        <span className="shrink-0 text-xs tabular-nums">
          <span className="text-emerald-600">+{step.diff.added}</span> <span className="text-destructive">-{step.diff.removed}</span>
        </span>
      )}
    </>
  )
  if (empty)
    return (
      <li className="min-w-0 border-b last:border-b-0">
        <div className="flex w-full min-w-0 items-center gap-1.5 px-3 py-2 text-muted-foreground select-none">{title}</div>
      </li>
    )
  return (
    <li className="min-w-0 border-b last:border-b-0">
      <button
        type="button"
        className="flex w-full min-w-0 items-center gap-1.5 px-3 py-2 text-left text-muted-foreground outline-none select-none hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        {title}
        <Chevron open={open} />
      </button>
      <Reveal open={open}>{() => <StepDetails step={step} />}</Reveal>
    </li>
  )
}

/**
 * What an assistant did with its tools, folded to one line ("Used 3 tools (1 failed)", or the one step said):
 * unfolded, each step with what it was given and what came back, a file's change as a diff.
 */
function AgentToolSteps({
  steps,
  running = false,
  countLabel = (n) => (n === 1 ? "Used 1 tool" : `Used ${n} tools`),
  failedLabel = (n) => ` (${n} failed)`,
  say = sayStep,
  className,
}: {
  steps: ToolStep[]
  /** Still working: the line pulses. */
  running?: boolean
  countLabel?: (n: number) => string
  failedLabel?: (n: number) => string
  say?: (step: ToolStep) => { verb: string; object: string }
  className?: string
}) {
  const [open, setOpen] = React.useState(false)
  const failed = steps.filter((s) => s.error).length
  const one = steps.length === 1 ? steps[0]! : null
  const said = one && say(one)
  return (
    <div data-slot="agent-tool-steps" className={cn("grid w-full min-w-0 gap-2 text-sm", className)}>
      <button
        type="button"
        className="flex w-fit items-center gap-1 rounded-md text-muted-foreground outline-none hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50"
        aria-expanded={open}
        onClick={() => setOpen(!open)}
      >
        <span className={cn(running && "animate-pulse")}>
          {said ? (
            <span className={cn(one.error && "text-destructive")}>{said.object ? `${said.verb} ${said.object}` : said.verb}</span>
          ) : (
            <>
              {countLabel(steps.length)}
              {failed > 0 && <span className="text-destructive">{failedLabel(failed)}</span>}
            </>
          )}
        </span>
        <Chevron open={open} />
      </button>
      <Reveal open={open}>
        {() =>
          one ? (
            <div className="min-w-0 rounded-xl border">
              <StepDetails step={one} className="border-t-0 p-3" />
            </div>
          ) : (
            <ol className="min-w-0 overflow-hidden rounded-xl border">
              {steps.map((s, i) => (
                <StepRow key={s.id ?? `${s.name}-${i}`} step={s} say={say} />
              ))}
            </ol>
          )
        }
      </Reveal>
    </div>
  )
}

export { AgentToolSteps, DiffCard, type ToolStep, type FileDiff }
