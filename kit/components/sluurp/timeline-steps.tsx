import * as React from "react"
import { CheckIcon } from "lucide-react"
import { cn } from "cn"

type TimelineStep = {
  title: React.ReactNode
  description?: React.ReactNode
  time?: React.ReactNode
  /** In its circle: an icon, an Avatar, initials. Without one, a tick when completed, else its number. */
  icon?: React.ReactNode
  /** Done, the one now, still to come, or none of these. */
  status?: "default" | "completed" | "current" | "upcoming"
  /** Something under it, set apart: a comment, a quote. */
  note?: React.ReactNode
}

const SIZE = { sm: "size-6 text-[11px] [&_svg]:size-3", default: "size-8 text-xs [&_svg]:size-4", lg: "size-10 text-sm [&_svg]:size-5" }
const HALF = { sm: "0.75rem", default: "1rem", lg: "1.25rem" }

function Circle({ step, index, size }: { step: TimelineStep; index: number; size: keyof typeof SIZE }) {
  const status = step.status ?? "default"
  return (
    <span
      className={cn(
        "relative z-10 flex shrink-0 items-center justify-center overflow-hidden rounded-full border-2 font-semibold tabular-nums ring-4 ring-background",
        SIZE[size],
        status === "completed" && "border-primary bg-primary text-primary-foreground",
        status === "current" && "border-primary bg-background text-primary",
        status === "upcoming" && "border-dashed border-border bg-background text-muted-foreground",
        status === "default" && "border-border bg-muted text-muted-foreground",
      )}
    >
      {step.icon ?? (status === "completed" ? <CheckIcon strokeWidth={3} /> : status === "current" ? <span className="size-2 rounded-full bg-primary" /> : index + 1)}
    </span>
  )
}

/** Steps along a line, down or across: what happened and what is to come, each in a circle by its state. */
function TimelineSteps({
  items = [],
  orientation = "vertical",
  connector = "solid",
  size = "default",
  className,
  ...props
}: React.ComponentProps<"ol"> & { items?: TimelineStep[]; orientation?: "vertical" | "horizontal"; connector?: "solid" | "dashed" | "dotted"; size?: keyof typeof SIZE }) {
  const line = connector === "dashed" ? "border-dashed" : connector === "dotted" ? "border-dotted" : "border-solid"
  if (orientation === "horizontal") {
    return (
      <ol data-slot="timeline-steps" className={cn("flex w-full overflow-x-auto", className)} {...props}>
        {items.map((step, i) => (
          <li key={i} className="relative flex min-w-32 flex-1 flex-col gap-3 pr-4" aria-current={step.status === "current" ? "step" : undefined}>
            {i < items.length - 1 && (
              <span
                aria-hidden="true"
                className={cn("absolute right-0 left-0 border-t-2", line, step.status === "completed" ? "border-primary" : "border-border")}
                style={{ top: `calc(${HALF[size]} - 1px)` }}
              />
            )}
            <Circle step={step} index={i} size={size} />
            <span className="grid gap-0.5">
              <span className={cn("text-sm font-medium", step.status === "upcoming" && "text-muted-foreground")}>{step.title}</span>
              {step.description && <span className="text-sm text-muted-foreground">{step.description}</span>}
              {step.time && <time className="text-xs text-muted-foreground">{step.time}</time>}
            </span>
          </li>
        ))}
      </ol>
    )
  }
  return (
    <ol data-slot="timeline-steps" className={cn("grid", className)} {...props}>
      {items.map((step, i) => (
        <li key={i} className="relative flex gap-4 pb-8 last:pb-0" aria-current={step.status === "current" ? "step" : undefined}>
          {i < items.length - 1 && (
            <span
              aria-hidden="true"
              className={cn("absolute bottom-0 border-l-2", line, step.status === "completed" ? "border-primary" : "border-border")}
              style={{ left: `calc(${HALF[size]} - 1px)`, top: `calc(${HALF[size]} * 2)` }}
            />
          )}
          <Circle step={step} index={i} size={size} />
          <div className="grid min-w-0 flex-1 gap-1 pt-1">
            <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-0.5">
              <p className={cn("text-sm font-medium", step.status === "upcoming" && "text-muted-foreground")}>{step.title}</p>
              {step.time && <time className="text-xs text-muted-foreground tabular-nums">{step.time}</time>}
            </div>
            {step.description && <p className="text-sm text-muted-foreground">{step.description}</p>}
            {step.note && <p className="mt-1 rounded-lg border bg-muted/30 px-3 py-2 text-sm text-muted-foreground">{step.note}</p>}
          </div>
        </li>
      ))}
    </ol>
  )
}

export { TimelineSteps, type TimelineStep }
