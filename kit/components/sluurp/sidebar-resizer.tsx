"use client"

import * as React from "react"
import { useSignal } from "@sluurp/react"

import { cn } from "cn"
import { useSidebar } from "@/components/ui/sidebar"
import { remembered } from "@/lib/remembered"
import { Tip } from "@/components/sluurp/tip"

const NARROWEST = 200
const WIDEST = 480
/** Dragged narrower than this, the sidebar folds to its rail of icons. */
const FOLD = 150

const width = remembered("sluurp.sidebar.width", 256)

/**
 * The width the sidebar was left at, for `<SidebarProvider style={useSidebarWidth()}>`: drawn at it from the first
 * frame, not at shadcn's default and then widened.
 */
function useSidebarWidth(): React.CSSProperties {
  const [w] = useSignal(width)
  return { "--sidebar-width": `${w}px` } as React.CSSProperties
}

/**
 * The sidebar's edge, to drag: wider or narrower, kept where it was left; dragged past a name's worth it folds to its
 * rail of icons, and dragged out again it opens. A click without a drag folds and opens it, as shadcn's rail does.
 * Put inside `<Sidebar>` in place of `<SidebarRail>`, with the provider's width from `useSidebarWidth()`.
 */
function SidebarResizer({ className }: { className?: string }) {
  const { state, setOpen, isMobile, toggleSidebar } = useSidebar()
  const [w, setW] = useSignal(width)
  const [dragging, setDragging] = React.useState(false)
  const edge = React.useRef<HTMLButtonElement>(null)

  const down = (e: React.PointerEvent) => {
    if (e.button !== 0 || isMobile) return
    e.preventDefault()
    const x0 = e.clientX
    const from = state === "collapsed" ? 0 : w
    const wrapper = edge.current?.closest<HTMLElement>("[data-slot=sidebar-wrapper]")
    // Followed at once: the sidebar's own width transition would trail the pointer.
    const still = wrapper ? [...wrapper.querySelectorAll<HTMLElement>("[data-slot=sidebar-gap], [data-slot=sidebar-container]")] : []
    let moved = false
    const move = (m: PointerEvent) => {
      const dx = m.clientX - x0
      if (!moved && Math.abs(dx) < 4) return
      if (!moved) {
        for (const el of still) el.style.transition = "none"
        setDragging(true)
      }
      moved = true
      const next = from + dx
      if (next < FOLD) return setOpen(false)
      setOpen(true)
      setW(Math.round(Math.min(WIDEST, Math.max(NARROWEST, next))))
    }
    const up = () => {
      removeEventListener("pointermove", move)
      removeEventListener("pointerup", up)
      for (const el of still) el.style.transition = ""
      setDragging(false)
      if (!moved) toggleSidebar()
    }
    addEventListener("pointermove", move)
    addEventListener("pointerup", up)
  }

  return (
    <Tip label="Resize" side="right">
    <button
      ref={edge}
      type="button"
      data-sidebar="rail"
      data-slot="sidebar-rail"
      aria-label="Resize the sidebar"
      tabIndex={-1}
      onPointerDown={down}
      onKeyDown={(e) => {
        if (e.key === "ArrowLeft" || e.key === "ArrowRight") setW(Math.min(WIDEST, Math.max(NARROWEST, w + (e.key === "ArrowLeft" ? -16 : 16))))
      }}
      className={cn(
        "group/resizer absolute inset-y-0 z-20 hidden w-4 -translate-x-1/2 cursor-col-resize items-center justify-center outline-none group-data-[side=left]:-right-4 group-data-[side=right]:left-0 sm:flex",
        className,
      )}
    >
      {/* The pill: under the pointer, darker while dragged, in the ring's colour on keyboard focus. */}
      <span
        aria-hidden="true"
        className={cn(
          "pointer-events-none h-8 w-[3px] rounded-full bg-muted-foreground/50 opacity-0 transition-opacity duration-150 group-hover/resizer:opacity-100 group-focus-visible/resizer:bg-ring group-focus-visible/resizer:opacity-100",
          dragging && "bg-muted-foreground/70 opacity-100",
        )}
      />
    </button>
    </Tip>
  )
}

export { SidebarResizer, useSidebarWidth }
