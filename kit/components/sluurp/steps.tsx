import * as React from "react"
import { CheckIcon } from "lucide-react"
import { cn } from "cn"

type Step = {
  name: React.ReactNode
  description?: React.ReactNode
  /** Done, the one now, or still to come (the default). */
  status?: "done" | "current" | "upcoming"
  /** Where pressing it goes, for a step that can be gone back to. */
  href?: string
}

/** Where someone is in a process of steps: across on a wide container, down on a phone. */
function Steps({
  steps = [],
  orientation = "horizontal",
  className,
  ...props
}: React.ComponentProps<"nav"> & { steps?: Step[]; orientation?: "horizontal" | "vertical" }) {
  const across = orientation === "horizontal"
  return (
    <nav aria-label="Progress" data-slot="steps" className={cn("@container", className)} {...props}>
      <ol className={cn("grid gap-4", across && "@2xl:flex @2xl:gap-0")}>
        {steps.map((step, i) => {
          const status = step.status ?? "upcoming"
          const body = (
            <span className="flex items-center gap-3">
              <span
                className={cn(
                  "flex size-8 shrink-0 items-center justify-center rounded-full border-2 text-sm font-semibold tabular-nums",
                  status === "done" && "border-primary bg-primary text-primary-foreground",
                  status === "current" && "border-primary text-primary",
                  status === "upcoming" && "border-border text-muted-foreground",
                )}
              >
                {status === "done" ? <CheckIcon className="size-3.5" strokeWidth={3} /> : i + 1}
              </span>
              <span className="grid min-w-0">
                <span className={cn("text-sm font-medium", status === "upcoming" && "text-muted-foreground")}>{step.name}</span>
                {step.description && <span className="text-sm text-muted-foreground">{step.description}</span>}
              </span>
            </span>
          )
          return (
            <li key={i} className={cn("relative flex items-center", across && "@2xl:flex-1")} aria-current={status === "current" ? "step" : undefined}>
              {step.href && status !== "upcoming" ? (
                <a href={step.href} className="rounded-md outline-none focus-visible:ring-3 focus-visible:ring-ring/50">
                  {body}
                </a>
              ) : (
                body
              )}
              {i < steps.length - 1 && (
                <span aria-hidden="true" className={cn("mx-4 hidden h-0.5 flex-1 rounded-full", across && "@2xl:block", status === "done" ? "bg-primary" : "bg-border")} />
              )}
            </li>
          )
        })}
      </ol>
    </nav>
  )
}

export { Steps, type Step }
