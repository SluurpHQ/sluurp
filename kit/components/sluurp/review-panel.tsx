import * as React from "react"
import { CheckIcon, CodeXmlIcon, InfoIcon, OctagonAlertIcon, RotateCwIcon, TriangleAlertIcon, Undo2Icon, WandSparklesIcon } from "lucide-react"
import { cn } from "cn"

import { Button } from "@/components/ui/button"
import { Skeleton } from "@/components/ui/skeleton"
import { ScrollRow } from "@/components/sluurp/scroll-row"
import { Tip } from "@/components/sluurp/tip"
import { useControllable } from "@/hooks/use-controllable"

type ReviewFinding = {
  /** How much it matters: 3 must change, 2 should, 1 could. */
  severity: 1 | 2 | 3
  /** The check that found it: "contrast", "measure". */
  check: string
  /** What is wrong, and what would be right. */
  text: string
  /** The element it is about, outlined while it is pointed at. */
  el?: Element
}

type ReviewResult = {
  /** Which view was reviewed: a screen width, "390 px". */
  label: string
  /** How well it is set, 0 to 100. */
  score: number
  findings: ReviewFinding[]
}

const WORDS = {
  preview: "Preview fixes",
  undo: "Undo preview",
  fixInCode: "Fix in code",
  review: "Review again",
  nothingDrawn: "Nothing drawn to review.",
  nothingToChange: "No issues found.",
}

const MARK: Record<number, string> = { 3: "must", 2: "should", 1: "could" }
const SIGN: Record<number, React.ReactNode> = { 3: <OctagonAlertIcon />, 2: <TriangleAlertIcon />, 1: <InfoIcon /> }
const MEANS: Record<number, string> = {
  3: "Must change: it is broken for some people, such as text too faint to read or a target too small to press.",
  2: "Should change: it looks off to most people, such as spacing that differs from its neighbours.",
  1: "Could change: a small polish, fine to leave if you prefer it as it is.",
}
const TONE: Record<number, string> = { 3: "text-destructive", 2: "text-amber-600", 1: "text-muted-foreground" }

// Colours, quoted words and CSS selectors in a finding's words, set as code; a colour with its swatch.
const CODE = /(#[0-9a-fA-F]{3,8}\b|[“"][^”"]*[”"]|(?:[A-Za-z][\w-]*|\*)?(?:[.#][A-Za-z_-][\w-]*)+(?:[\w.#:[\]-]*)(?:\s*>\s*[\w-]*(?:[.#][\w.:[\]-]+)*)*)/g
const worded = (text: string) => {
  const out: React.ReactNode[] = []
  let at = 0
  for (const m of text.matchAll(CODE)) {
    if (!m[0].trim()) continue
    if (m.index > at) out.push(text.slice(at, m.index))
    out.push(
      <code key={m.index} className="inline-flex items-center gap-1 rounded bg-muted px-1 font-mono text-[11px] text-foreground">
        {/^#[0-9a-fA-F]{3,8}$/.test(m[0]) && <span className="size-2.5 shrink-0 rounded-sm border" style={{ background: m[0] }} />}
        {m[0]}
      </code>,
    )
    at = m.index + m[0].length
  }
  if (at < text.length) out.push(text.slice(at))
  return out
}

function Act({ label, onClick, disabled, children }: { label: string; onClick: () => void; disabled?: boolean; children: React.ReactNode }) {
  return (
    <Tip label={label}>
      <Button size="icon-xs" variant="ghost" aria-label={label} disabled={disabled} onClick={onClick}>
        {children}
      </Button>
    </Tip>
  )
}

/**
 * A design review of a page, view by view: each view's score, its findings by how much they matter (pointed at,
 * the element is outlined), fixes to preview on the page or undo, and the ones worth fixing handed to code.
 */
function ReviewPanel({
  reviews,
  busy = false,
  selected,
  onSelectedChange,
  previewed = [],
  onPreview,
  onUndo,
  onReview,
  onFixInCode,
  onPoint,
  words = {},
}: {
  /** One review per view; null while the first runs. */
  reviews: ReviewResult[] | null
  busy?: boolean
  selected?: number
  onSelectedChange?: (index: number) => void
  /** Fixes shown on the page, not saved, each with the view it was made in. */
  previewed?: { label: string; text: string }[]
  onPreview?: () => void
  onUndo?: () => void
  onReview?: () => void
  /** Given the findings worth fixing (must and should, in every view), for someone to fix in code. */
  onFixInCode?: (findings: string) => void
  onPoint?: (finding: ReviewFinding, on: boolean) => void
  words?: Partial<typeof WORDS>
}) {
  const w = { ...WORDS, ...words }
  const [chosen, setChosen] = useControllable(selected, 0, onSelectedChange)
  const at = Math.min(chosen, Math.max(0, (reviews?.length ?? 1) - 1))
  const shown = reviews?.[at]
  const worth = (reviews ?? []).flatMap((r) => r.findings.filter((f) => f.severity >= 2).map((f) => `at ${r.label}: ${MARK[f.severity]} · ${f.check}: ${f.text}`))
  return (
    <div data-slot="review-panel" className="flex min-h-0 flex-1 flex-col overflow-hidden rounded-lg border bg-background">
      <div className="@container flex h-8 shrink-0 items-center gap-2 border-b p-1 text-xs select-none">
        {!reviews?.length ? (
          busy || !reviews ? (
            <Skeleton className="h-5 w-14" />
          ) : (
            <span className="text-muted-foreground">{w.nothingDrawn}</span>
          )
        ) : (
          <ScrollRow className={cn("min-w-0 flex-1 transition-opacity", busy && "opacity-40")} inView={at}>
            <div className="flex items-center gap-1 whitespace-nowrap">
              {reviews.map((r, i) => {
                const score = (
                  <span
                    className={cn(
                      "rounded px-1 text-xs font-semibold tabular-nums",
                      r.score >= 70 ? "bg-emerald-500/15 text-emerald-600" : r.score >= 40 ? "bg-amber-500/15 text-amber-600" : "bg-destructive/15 text-destructive",
                    )}
                  >
                    {r.score}/100
                  </span>
                )
                if (reviews.length === 1) return <span key={i} className="px-1.5">{score}</span>
                const unit = r.label.match(/\s+\S+$/)?.[0]
                return (
                  <Tip key={i} label={r.label}>
                    <button
                      type="button"
                      aria-label={`${r.label} ${r.score}/100`}
                      aria-pressed={at === i}
                      onClick={() => setChosen(i)}
                      className={cn("flex h-6 shrink-0 items-center gap-1.5 rounded-md px-1.5 whitespace-nowrap", at === i ? "bg-muted" : "opacity-60 hover:opacity-100")}
                    >
                      <span className="hidden text-xs text-muted-foreground tabular-nums @[24rem]:inline">
                        {r.label.replace(/\s+\S+$/, "")}
                        {unit && <span className="hidden @[36rem]:inline">{unit}</span>}
                      </span>
                      {score}
                    </button>
                  </Tip>
                )
              })}
            </div>
          </ScrollRow>
        )}
        <span className="ml-auto flex items-center gap-1">
          {previewed.length > 0 && onUndo ? (
            <Act label={w.undo} onClick={onUndo}>
              <Undo2Icon />
            </Act>
          ) : (
            onPreview && (
              <Act label={w.preview} onClick={onPreview} disabled={busy || !shown?.findings.length}>
                <WandSparklesIcon />
              </Act>
            )
          )}
          {onFixInCode && worth.length > 0 && (
            <Act label={w.fixInCode} onClick={() => onFixInCode(worth.join("\n"))}>
              <CodeXmlIcon />
            </Act>
          )}
          {onReview && (
            <Act label={w.review} onClick={onReview} disabled={busy}>
              <RotateCwIcon className={cn(busy && "animate-spin")} />
            </Act>
          )}
        </span>
      </div>
      <div className="min-h-0 flex-1 overflow-y-auto text-xs">
        {previewed.map((t, i) => (
          <div key={i} className="grid grid-cols-[7rem_minmax(0,1fr)] gap-3 border-b px-3 py-1.5">
            <span className="flex items-center gap-1.5 font-mono text-emerald-600">
              <CheckIcon className="size-3.5" />
              {t.label}
            </span>
            <span className="min-w-0 leading-5 text-muted-foreground">{worded(t.text)}</span>
          </div>
        ))}
        {!shown ? (
          !reviews && (
            <div className="flex flex-col gap-3 p-2" aria-busy="true">
              {[70, 55, 62].map((width) => (
                <div key={width} className="flex gap-3">
                  <Skeleton className="h-4 w-10" />
                  <Skeleton className="h-4" style={{ width: `${width}%` }} />
                </div>
              ))}
            </div>
          )
        ) : !shown.findings.length ? (
          <p className="px-3 py-1.5 text-muted-foreground">{w.nothingToChange}</p>
        ) : (
          [...shown.findings]
            .sort((a, b) => b.severity - a.severity)
            .map((f, i) => (
              <div key={i} className="grid grid-cols-[7rem_minmax(0,1fr)] gap-3 border-b px-3 py-1.5 hover:bg-muted/50" onPointerEnter={() => onPoint?.(f, true)} onPointerLeave={() => onPoint?.(f, false)}>
                <Tip label={MEANS[f.severity]}>
                  <span className={cn("flex w-fit items-center gap-1.5 font-mono [&_svg]:size-3.5", TONE[f.severity])}>
                    {SIGN[f.severity]}
                    {MARK[f.severity]}
                  </span>
                </Tip>
                <span className="min-w-0 leading-5">
                  <span className="font-medium">{f.check}</span> <span className="text-muted-foreground">{worded(f.text)}</span>
                </span>
              </div>
            ))
        )}
      </div>
    </div>
  )
}

export { ReviewPanel, type ReviewFinding, type ReviewResult }
