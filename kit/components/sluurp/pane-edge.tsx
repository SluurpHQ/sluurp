"use client"

import * as React from "react"

import { cn } from "cn"

/**
 * The edge between a list and what it opens, to resize the list: dragged, arrowed, or Enter to fold it to a rail (of
 * icons, avatars) and back. Nothing rests between the rail and `snap`, the narrowest a list with words is: it falls to
 * whichever is nearer. The list's width is the caller's to keep (a `remembered` signal keeps it between visits).
 */
function PaneEdge({
  width,
  onWidth,
  rail,
  open,
  widest,
  snap,
  controls,
  className,
}: {
  width: number
  onWidth: (width: number) => void
  /** The width folded: the list's icons alone. */
  rail: number
  /** The width it unfolds to. */
  open: number
  widest: number
  snap: number
  /** The id of the list it resizes. */
  controls?: string
  className?: string
}) {
  const [dragging, setDragging] = React.useState(false)
  const held = (pixels: number) => {
    const w = Math.min(widest, Math.max(rail, pixels))
    return w < snap ? (w < (rail + snap) / 2 ? rail : snap) : w
  }
  const set = (w: number) => onWidth(held(w))
  const down = (e: React.PointerEvent) => {
    if (e.button !== 0) return
    e.preventDefault()
    const x0 = e.clientX
    const from = width
    setDragging(true)
    const move = (m: PointerEvent) => set(from + m.clientX - x0)
    const up = () => {
      removeEventListener("pointermove", move)
      removeEventListener("pointerup", up)
      setDragging(false)
    }
    addEventListener("pointermove", move)
    addEventListener("pointerup", up)
  }
  return (
    <div
      role="separator"
      tabIndex={0}
      aria-orientation="vertical"
      aria-controls={controls}
      aria-valuenow={Math.round(width)}
      aria-valuemin={rail}
      aria-valuemax={widest}
      data-slot="pane-edge"
      className={cn(
        "group/edge relative z-10 flex w-px shrink-0 cursor-col-resize touch-none items-center justify-center bg-border outline-none after:absolute after:inset-y-0 after:-left-1.5 after:w-3",
        className,
      )}
      onPointerDown={down}
      onKeyDown={(e) => {
        if (e.key === "ArrowLeft" || e.key === "ArrowRight") {
          e.preventDefault()
          set(width + (e.key === "ArrowLeft" ? -8 : 8))
        } else if (e.key === "Enter") set(width < snap ? open : rail)
      }}
    >
      {/* The pill, as the sidebar's edge has it: under the pointer, darker while dragged, the ring's colour on focus. */}
      <span
        aria-hidden="true"
        className={cn(
          "pointer-events-none absolute h-8 w-[3px] rounded-full bg-muted-foreground/50 opacity-0 transition-opacity duration-150 group-hover/edge:opacity-100 group-focus-visible/edge:bg-ring group-focus-visible/edge:opacity-100",
          dragging && "bg-muted-foreground/70 opacity-100",
        )}
      />
    </div>
  )
}

export { PaneEdge }
