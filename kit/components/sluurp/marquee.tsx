"use client"

import * as React from "react"

import { cn } from "cn"

/**
 * Words cut short that show themselves whole by running past, as a song title in Winamp does: rested on for a moment
 * (anywhere on the row or button they label), they run round at a steady reading pace (the words, a dot, the words
 * again) and stand still as the pointer leaves. Words that fit never move. `always`: running for as long as the words
 * do not fit, for a label nobody can rest on.
 */
function Marquee({ children, className, always = false, ...props }: React.ComponentProps<"span"> & { always?: boolean }) {
  const box = React.useRef<HTMLSpanElement>(null)
  const lap = React.useRef<HTMLSpanElement>(null)
  const [running, setRunning] = React.useState(false)

  React.useEffect(() => {
    const el = box.current
    if (!el) return
    let wait: ReturnType<typeof setTimeout> | undefined
    const start = () => {
      if (el.scrollWidth <= el.clientWidth) return
      wait = setTimeout(() => setRunning(true), always ? 0 : 450)
    }
    const stop = () => {
      clearTimeout(wait)
      setRunning(false)
    }
    if (always) {
      start()
      return () => clearTimeout(wait)
    }
    // Rested on anywhere on what it labels, not only on the words themselves.
    const host = el.closest<HTMLElement>("a, button, [role=menuitem], [role=option], [data-marquee-host]") ?? el
    host.addEventListener("pointerenter", start)
    host.addEventListener("pointerleave", stop)
    return () => {
      clearTimeout(wait)
      host.removeEventListener("pointerenter", start)
      host.removeEventListener("pointerleave", stop)
    }
  }, [always, children])

  React.useLayoutEffect(() => {
    const run = lap.current
    if (!running || !run) return
    const width = run.scrollWidth / 2
    const turn = run.animate([{ transform: "translateX(0)" }, { transform: `translateX(-${width}px)` }], { duration: (width / 40) * 1000, iterations: Infinity })
    return () => turn.cancel()
  }, [running])

  return (
    <span ref={box} data-slot="marquee" className={cn("min-w-0 overflow-hidden whitespace-nowrap", running ? "text-clip [mask-image:linear-gradient(to_right,transparent,black_6px,black_calc(100%-6px),transparent)]" : "text-ellipsis", className)} {...props}>
      {running ? (
        <span ref={lap} className="inline-block whitespace-nowrap">
          {children} {"•"} <span aria-hidden="true">{children} {"•"} </span>
        </span>
      ) : (
        children
      )}
    </span>
  )
}

export { Marquee }
