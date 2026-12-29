import * as React from "react"
import { MinusIcon, PlusIcon } from "lucide-react"
import { cn } from "cn"

import { Button } from "@/components/ui/button"
import { Tip } from "@/components/sluurp/tip"
import { useControllable } from "@/hooks/use-controllable"

/** A zoom said as people say it: a percentage up to 1000%, then times ("12×", "3.4k×", "2.1e7×"). */
const said = (k: number) => {
  if (k < 10) return `${Math.round(k * 100)}%`
  if (k < 1000) return `${Math.round(k)}×`
  if (k < 1e6) return `${(k / 1000).toPrecision(2)}k×`
  return `${k.toExponential(1).replace("+", "")}×`
}

/**
 * A view's zoom: − and + by `step` percent (times that much each press when there is no largest), the percentage
 * pressed for 100% or dragged up and down to zoom. `NaN` is a zoom with no one value: "—". More buttons go after +.
 */
function ZoomBar({
  value,
  defaultValue = 1,
  onValueChange,
  step = 10,
  min = 10,
  max = 500,
  format = said,
  onZoomOut,
  onZoomIn,
  onReset,
  zoomOutLabel = "Zoom out",
  zoomInLabel = "Zoom in",
  resetLabel = "Back to 100%",
  className,
  children,
}: {
  /** How far it is zoomed, 1 being 100%. */
  value?: number
  defaultValue?: number
  onValueChange?: (zoom: number) => void
  step?: number
  min?: number
  max?: number
  format?: (zoom: number) => string
  /** Called instead of the usual step, for a view that zooms its own way. */
  onZoomOut?: () => void
  onZoomIn?: () => void
  onReset?: () => void
  zoomOutLabel?: string
  zoomInLabel?: string
  resetLabel?: string
  className?: string
  children?: React.ReactNode
}) {
  const [zoom, setZoom] = useControllable(value, defaultValue, onValueChange)
  const now = Number.isFinite(zoom) ? zoom : undefined
  const to = (k: number) => {
    const kept = Math.max(min / 100, Math.min(max / 100, k))
    setZoom(kept < 10 ? Math.round(kept * 100) / 100 : kept)
  }
  const stepBy = (sign: 1 | -1) => {
    const k = now ?? 1
    to(Number.isFinite(max) ? k + (sign * step) / 100 : k * (1 + step / 100) ** sign)
  }
  const dragged = React.useRef(false)
  return (
    <div
      data-slot="zoom-bar"
      role="toolbar"
      aria-label="Zoom"
      className={cn("flex w-fit items-center gap-px rounded-lg border bg-background p-0.5 shadow-sm select-none [&_svg]:size-3.5", className)}
      onPointerDown={(e) => e.stopPropagation()}
    >
      <Tip label={zoomOutLabel}>
        <Button size="icon-xs" variant="ghost" aria-label={zoomOutLabel} onClick={onZoomOut ?? (() => stepBy(-1))}>
          <MinusIcon />
        </Button>
      </Tip>
      <Tip label={resetLabel}>
        <button
          type="button"
          className="h-5 min-w-10 cursor-ns-resize rounded px-1 text-center text-[11px] text-muted-foreground tabular-nums hover:bg-accent"
          onPointerDown={(e) => {
            const from = now ?? 1
            const y = e.clientY
            const el = e.currentTarget
            el.setPointerCapture(e.pointerId)
            const follow = (m: PointerEvent) => {
              if (Math.abs(m.clientY - y) < 3 && !dragged.current) return
              dragged.current = true
              to(from * 2 ** ((y - m.clientY) / 120))
            }
            el.addEventListener("pointermove", follow)
            el.addEventListener("pointerup", () => el.removeEventListener("pointermove", follow), { once: true })
          }}
          onClick={() => {
            if (dragged.current) return void (dragged.current = false)
            ;(onReset ?? (() => to(1)))()
          }}
        >
          {now === undefined ? "—" : format(now)}
        </button>
      </Tip>
      <Tip label={zoomInLabel}>
        <Button size="icon-xs" variant="ghost" aria-label={zoomInLabel} onClick={onZoomIn ?? (() => stepBy(1))}>
          <PlusIcon />
        </Button>
      </Tip>
      {children}
    </div>
  )
}

export { ZoomBar }
