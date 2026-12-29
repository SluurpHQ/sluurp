"use client"

import * as React from "react"
import { RefreshCwIcon } from "lucide-react"

import { cn } from "cn"

/**
 * Pull down at the top to fetch again, on a touch screen. The indicator grows as the finger pulls; let go far enough
 * and `onRefresh` runs, the indicator spinning until it settles. `scroller` is what scrolls, when it is not the page.
 */
function PullToRefresh({
  onRefresh,
  scroller,
  className,
  children,
  ...props
}: React.ComponentProps<"div"> & { onRefresh: () => unknown; scroller?: React.RefObject<HTMLElement | null> }) {
  const bar = React.useRef<HTMLDivElement>(null)
  const icon = React.useRef<SVGSVGElement>(null)
  const [busy, setBusy] = React.useState(false)

  const down = (e: React.PointerEvent) => {
    const top = scroller?.current ? scroller.current.scrollTop : (document.scrollingElement?.scrollTop ?? 0)
    if (e.pointerType !== "touch" || busy || top > 0 || !bar.current) return
    const b = bar.current
    const y0 = e.clientY
    let pull = 0
    const move = (m: PointerEvent) => {
      pull = Math.max(0, m.clientY - y0)
      const h = Math.min(72, pull / 2)
      b.style.transition = "none"
      b.style.height = `${h}px`
      if (icon.current) {
        icon.current.style.transform = `rotate(${pull * 2}deg)`
        icon.current.style.opacity = String(Math.min(1, h / 56))
      }
    }
    const up = async () => {
      removeEventListener("pointermove", move)
      removeEventListener("pointerup", up)
      removeEventListener("pointercancel", up)
      b.style.transition = "height 180ms ease-out"
      if (pull / 2 < 56) {
        b.style.height = "0"
        return
      }
      setBusy(true)
      b.style.height = "48px"
      try {
        await onRefresh()
      } finally {
        setBusy(false)
        b.style.height = "0"
      }
    }
    addEventListener("pointermove", move)
    addEventListener("pointerup", up)
    addEventListener("pointercancel", up)
  }

  return (
    <div data-slot="pull-to-refresh" className={className} onPointerDown={down} {...props}>
      <div ref={bar} aria-hidden="true" className="flex h-0 items-center justify-center overflow-hidden text-muted-foreground">
        <RefreshCwIcon ref={icon} className={cn("size-5", busy && "animate-spin")} />
      </div>
      {children}
    </div>
  )
}

export { PullToRefresh }
