import * as React from "react"
import { cn } from "cn"
import { PauseIcon, PlayIcon } from "lucide-react"
import { useSignal } from "@sluurp/react"

import { Button } from "@/components/ui/button"
import type { Timeline } from "@/lib/tween"

type Bar = { start: number; duration: number; keys: string[] }

const nameOf = (el: Element) => {
  // React writes a bare flag as "true": that names nothing, so the attribute's own name is used.
  const named = (v: string | null) => !!v && v !== "true"
  for (const a of el.getAttributeNames()) if (a.startsWith("data-") && a !== "data-lit" && named(el.getAttribute(a))) return el.getAttribute(a)!
  const d = el.getAttributeNames().find((a) => a.startsWith("data-") && a !== "data-slot")
  return el.id || (d ? d.slice(5) : el.tagName.toLowerCase())
}

/** Bars that run at once go on lanes of their own; ones with the same span share a bar. */
const lanesOf = (bars: Bar[]) => {
  const lanes: Bar[][] = []
  for (const b of [...bars].sort((x, y) => x.start - y.start)) {
    const twin = lanes.flat().find((o) => Math.abs(o.start - b.start) < 1e-6 && Math.abs(o.duration - b.duration) < 1e-6)
    if (twin) {
      twin.keys = [...new Set([...twin.keys, ...b.keys])]
      continue
    }
    const free = lanes.find((lane) => lane.every((o) => o.start + o.duration <= b.start + 1e-6 || b.start + b.duration <= o.start + 1e-6))
    if (free) free.push({ ...b, keys: [...b.keys] })
    else lanes.push([{ ...b, keys: [...b.keys] }])
  }
  return lanes
}

/** A timeline's tweens as bars, an element a row, with its labels, a playhead to drag and a play button. */
function TimelineView({ timeline: tl, name = nameOf, className }: { timeline: Timeline; /** How an element is named on its row. */ name?: (el: Element) => string; className?: string }) {
  const [time] = useSignal(tl.time)
  const [playing] = useSignal(tl.playing)
  const total = tl.duration || 1
  const inRound = Math.abs(time % (total + (tl.options.repeatDelay ?? 0)))
  const rows = React.useMemo(() => {
    const map = new Map<Element, Bar[]>()
    for (const s of tl.segments) map.set(s.el, [...(map.get(s.el) ?? []), s])
    return [...map].map(([el, bars]) => ({ el, lanes: lanesOf(bars) }))
  }, [tl])
  const pct = (t: number) => `${(Math.min(t, total) / total) * 100}%`
  const ticks = Array.from({ length: Math.floor(total / 0.5) + 1 }, (_, i) => i * 0.5)
  const lanesRef = React.useRef<HTMLDivElement>(null)
  const seekAt = (x: number) => {
    const r = lanesRef.current!.getBoundingClientRect()
    tl.pause().seek(Math.max(0, Math.min(1, (x - r.left) / r.width)) * total)
  }
  const drag = (e: React.PointerEvent) => {
    if (e.clientX < lanesRef.current!.getBoundingClientRect().left) return
    seekAt(e.clientX)
    const move = (m: PointerEvent) => seekAt(m.clientX)
    addEventListener("pointermove", move)
    addEventListener("pointerup", () => removeEventListener("pointermove", move), { once: true })
  }
  return (
    <div data-slot="timeline-view" className={cn("grid overflow-hidden rounded-xl border bg-card text-xs select-none", className)}>
      <div className="flex h-9 items-center gap-2 border-b px-1">
        <Button variant="ghost" size="icon-sm" aria-label={playing ? "Pause" : "Play"} onClick={() => (playing ? tl.pause() : tl.play())}>
          {playing ? <PauseIcon /> : <PlayIcon />}
        </Button>
        <span className="font-mono text-muted-foreground tabular-nums">{`${inRound.toFixed(2)}s / ${total.toFixed(2)}s`}</span>
      </div>
      <div className="relative grid grid-cols-[6.5rem_1fr] touch-none" onPointerDown={drag}>
        <span aria-hidden="true" className="pointer-events-none absolute inset-y-0 z-10 border-l border-primary" style={{ left: `calc(6.5rem + (100% - 6.5rem) * ${Math.min(inRound, total) / total})` }} />
        <div className="h-6 border-r border-b" />
        <div ref={lanesRef} className="relative h-6 border-b">
          {ticks.map((t) => (
            <span key={t} className="absolute top-0 h-full border-l pl-1 font-mono text-[10px] leading-6 text-muted-foreground" style={{ left: pct(t) }}>
              {t % 1 === 0 ? `${t}s` : ""}
            </span>
          ))}
          {tl.marks.map((m) => (
            <span key={m.name} className="absolute bottom-0 size-2 -translate-x-1/2 rotate-45 bg-primary" style={{ left: pct(m.at) }} aria-label={m.name} />
          ))}
        </div>
        {rows.map(({ el, lanes }, i) => (
          <React.Fragment key={i}>
            <div className="truncate border-r border-b px-2 py-1.5 font-mono text-muted-foreground">{name(el)}</div>
            <div className="grid gap-1 border-b py-1.5">
              {lanes.map((lane, j) => (
                <div key={j} className="relative h-4">
                  {lane.map((b, k) => (
                    <span
                      key={k}
                      className="absolute inset-y-0 truncate rounded bg-primary/15 px-1 font-mono text-[10px] leading-4 text-primary ring-1 ring-primary/40 ring-inset"
                      style={{ left: pct(b.start), width: `max(3px, ${pct(b.duration)})` }}
                    >
                      {b.keys.join(" ")}
                    </span>
                  ))}
                </div>
              ))}
            </div>
          </React.Fragment>
        ))}
      </div>
    </div>
  )
}

export { TimelineView }
