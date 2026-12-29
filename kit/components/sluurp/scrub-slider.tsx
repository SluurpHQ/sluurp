import * as React from "react"
import { cn } from "cn"

import { useControllable } from "@/hooks/use-controllable"

const decimals = (step: number) => (String(step).split(".")[1] ?? "").length

/**
 * A number set by dragging across a field (as in design tools): its name at the start, the number at the end, the
 * track filled up to it. The arrow keys step it (Shift for ten), Home and End go to the ends.
 */
function ScrubSlider({
  label,
  value,
  defaultValue,
  onValueChange,
  min = 0,
  max = 100,
  step = 1,
  format,
  ticks = 7,
  className,
  ...props
}: Omit<React.ComponentProps<"div">, "defaultValue" | "onChange"> & {
  label: React.ReactNode
  value?: number
  defaultValue?: number
  onValueChange?: (value: number) => void
  min?: number
  max?: number
  step?: number
  format?: (value: number) => string
  ticks?: number
}) {
  const [current, setCurrent] = useControllable(value, defaultValue ?? min, onValueChange)
  const track = React.useRef<HTMLDivElement>(null)
  const share = max > min ? Math.min(1, Math.max(0, (current - min) / (max - min))) : 0
  const write = (raw: number) => {
    const n = Math.min(max, Math.max(min, Math.round((raw - min) / step) * step + min))
    const next = Number(n.toFixed(decimals(step)))
    if (next !== current) setCurrent(next)
  }
  const at = (x: number) => {
    const r = track.current!.getBoundingClientRect()
    write(min + ((x - r.left) / r.width) * (max - min))
  }
  return (
    <div
      ref={track}
      role="slider"
      tabIndex={0}
      aria-label={typeof label === "string" ? label : undefined}
      aria-valuemin={min}
      aria-valuemax={max}
      aria-valuenow={current}
      data-slot="scrub-slider"
      className={cn(
        "relative flex h-8 min-w-0 cursor-ew-resize touch-none items-center overflow-hidden rounded-lg bg-muted text-sm outline-none select-none focus-visible:ring-3 focus-visible:ring-ring/50",
        className,
      )}
      onPointerDown={(e) => {
        if (e.button !== 0) return
        e.currentTarget.setPointerCapture(e.pointerId)
        e.currentTarget.focus()
        at(e.clientX)
      }}
      onPointerMove={(e) => e.currentTarget.hasPointerCapture(e.pointerId) && at(e.clientX)}
      onKeyDown={(e) => {
        const by = (e.shiftKey ? 10 : 1) * step
        const next = { ArrowRight: current + by, ArrowUp: current + by, ArrowLeft: current - by, ArrowDown: current - by, Home: min, End: max }[e.key]
        if (next === undefined) return
        e.preventDefault()
        write(next)
      }}
      {...props}
    >
      <span className="pointer-events-none absolute inset-y-0 left-0 bg-foreground/[0.07]" style={{ width: `${share * 100}%` }} />
      <span className="pointer-events-none absolute inset-y-2 w-0.5 -translate-x-1/2 rounded-full bg-foreground/50" style={{ left: `${share * 100}%` }} />
      <span className="pointer-events-none absolute inset-y-0 right-14 left-1/4 flex items-center justify-between" aria-hidden="true">
        {Array.from({ length: ticks }, (_, i) => (
          <span key={i} className="h-2 border-l border-foreground/15" />
        ))}
      </span>
      <span className="relative truncate pr-2 pl-3 text-muted-foreground">{label}</span>
      <span className="relative ml-auto pr-3 font-medium tabular-nums">{format ? format(current) : current.toFixed(decimals(step))}</span>
    </div>
  )
}

export { ScrubSlider }
