import * as React from "react"
import { BugIcon, ChevronRightIcon } from "lucide-react"
import { cn } from "cn"

// Drawn with nothing but React, the browser and Lucide's icons: it shows what broke, so it must not break with it.

/** Where a stack says it was thrown: `app.tsx, line 12`, or nothing. */
export function whereOf(stack: string): string {
  const m = stack.match(/\/([\w.-]+\.(?:js|jsx|ts|tsx)):(\d+)/)
  return m ? `${m[1]}, line ${m[2]}` : ""
}

/** What was thrown, shown in place of what could not be drawn: its kind, message, where, and the stack folded. */
function ErrorCard({
  error,
  title = "It could not be drawn",
  stackLabel = "Stack",
  className,
  ...props
}: React.ComponentProps<"div"> & { error: unknown; title?: string; stackLabel?: string }) {
  const e = (error ?? {}) as Partial<Error>
  const kind = e.name && e.name !== "Error" ? e.name : title
  const stack = String(e.stack ?? "")
  const where = whereOf(stack)
  const lines = stack
    .split("\n")
    .slice(1)
    .map((l) => l.trim().replace(/https?:\/\/[^/]+\//g, ""))
    .filter(Boolean)
  return (
    <div role="alert" data-slot="error-card" className={cn("w-full min-w-0 rounded-xl border bg-card p-3.5 text-sm text-card-foreground shadow-sm", className)} {...props}>
      <div className="flex items-center gap-2 font-semibold">
        <span className="flex size-6 shrink-0 items-center justify-center rounded-full bg-destructive/10 text-destructive">
          <BugIcon className="size-3.5" aria-hidden />
        </span>
        <span className="min-w-0 truncate">{kind}</span>
      </div>
      <p className="mt-2 break-words">{e.message ?? String(error)}</p>
      {where && <p className="mt-0.5 font-mono text-xs text-muted-foreground">{where}</p>}
      {lines.length > 0 && (
        <details className="group mt-3 border-t pt-2 text-xs text-muted-foreground">
          <summary className="flex w-fit list-none items-center gap-1 rounded outline-none hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50 [&::-webkit-details-marker]:hidden">
            <ChevronRightIcon className="size-3 transition-transform group-open:rotate-90" aria-hidden />
            {stackLabel}
          </summary>
          <pre className="mt-1.5 max-h-60 overflow-auto font-mono text-[11px] leading-5 break-all whitespace-pre-wrap">{lines.join("\n")}</pre>
        </details>
      )}
    </div>
  )
}

/** The boundaries on the page: each tries its content again after a hot update (the code may be fixed now). */
const live = new Set<ErrorBoundary>()
const cleared = () => (globalThis as { __sluurpReportCleared?: () => void }).__sluurpReportCleared?.()
if (import.meta.hot)
  import.meta.hot.on("bun:afterUpdate", () => {
    live.forEach((b) => b.state.error && b.setState({ error: null }))
    // Drawn again, and none of them caught anything this time: the dialog goes with what it said.
    setTimeout(() => ![...live].some((b) => b.state.error) && cleared(), 150)
  })

/** What is inside it, or the ErrorCard of what it threw while drawing; drawn again when `resetKey` changes. */
class ErrorBoundary extends React.Component<{ children: React.ReactNode; resetKey?: unknown; className?: string }, { error: unknown; key: unknown }> {
  override state = { error: null as unknown, key: this.props.resetKey }
  static getDerivedStateFromError(error: unknown) {
    return { error }
  }
  static getDerivedStateFromProps(props: { resetKey?: unknown }, state: { error: unknown; key: unknown }) {
    return props.resetKey === state.key ? null : { error: null, key: props.resetKey }
  }
  // While developing, Sluurp's debug dialog says it too: what a boundary catches never reaches the page's own listeners.
  override componentDidCatch(error: unknown) {
    ;(globalThis as { __sluurpReport?: (e: unknown) => void }).__sluurpReport?.(error)
  }
  // And once a hot update draws it again without the error, the dialog goes.
  override componentDidMount() {
    live.add(this)
  }
  override componentWillUnmount() {
    live.delete(this)
  }
  override componentDidUpdate(_: unknown, before: { error: unknown }) {
    if (before.error && !this.state.error) cleared()
  }
  override render() {
    return this.state.error ? <ErrorCard error={this.state.error} className={this.props.className} /> : this.props.children
  }
}

export { ErrorCard, ErrorBoundary }
