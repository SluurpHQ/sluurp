"use client"

import * as React from "react"

import { cn } from "cn"

export type SwipeAction = { label: string; destructive?: boolean; onAction: () => void }

const WIDTH = 76

/**
 * A row that swipes left on a touch screen to show its quick actions behind it, as a mail app's rows do. Tapping an
 * action does it and closes the row. With a mouse, nothing moves: the row's own buttons do the same things.
 */
function SwipeRow({ actions, className, children, ...props }: React.ComponentProps<"div"> & { actions: SwipeAction[] }) {
  const front = React.useRef<HTMLDivElement>(null)
  const [open, setOpen] = React.useState(false)
  const width = WIDTH * actions.length

  const place = (x: number, animate: boolean) => {
    const el = front.current
    if (!el) return
    el.style.transition = animate ? "transform 180ms ease-out" : "none"
    el.style.transform = x ? `translateX(${x}px)` : ""
  }
  const close = () => {
    setOpen(false)
    place(0, true)
  }

  const down = (e: React.PointerEvent) => {
    if (e.pointerType !== "touch" || !actions.length) return
    const [x0, y0] = [e.clientX, e.clientY]
    const from = open ? -width : 0
    let sideways: boolean | null = null
    const move = (m: PointerEvent) => {
      const dx = m.clientX - x0
      const dy = m.clientY - y0
      sideways ??= Math.abs(dx) > 6 ? Math.abs(dx) > Math.abs(dy) : Math.abs(dy) > 6 ? false : null
      if (sideways) place(Math.max(-width - 24, Math.min(0, from + dx)), false)
    }
    const up = (u: PointerEvent) => {
      removeEventListener("pointermove", move)
      removeEventListener("pointerup", up)
      removeEventListener("pointercancel", up)
      if (!sideways) return
      const opened = from + u.clientX - x0 < -width / 2
      setOpen(opened)
      place(opened ? -width : 0, true)
      // The finger lifting is not a tap on the row.
      addEventListener("click", (c) => (c.preventDefault(), c.stopPropagation()), { capture: true, once: true })
    }
    addEventListener("pointermove", move)
    addEventListener("pointerup", up)
    addEventListener("pointercancel", up)
  }

  return (
    <div data-slot="swipe-row" className={cn("relative overflow-hidden", className)} {...props}>
      {actions.length > 0 && (
        <div className="absolute inset-y-0 right-0 flex" aria-hidden={!open}>
          {actions.map((a) => (
            <button
              key={a.label}
              type="button"
              tabIndex={open ? 0 : -1}
              className={cn("w-[76px] text-[13px] font-medium", a.destructive ? "bg-destructive text-white" : "bg-primary text-primary-foreground")}
              onClick={(e) => {
                e.stopPropagation()
                close()
                a.onAction()
              }}
            >
              {a.label}
            </button>
          ))}
        </div>
      )}
      <div ref={front} className="relative touch-pan-y bg-background" onPointerDown={down}>
        {children}
      </div>
    </div>
  )
}

export { SwipeRow }
