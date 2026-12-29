import * as React from "react"
import { cn } from "cn"

import { Slider } from "@/components/ui/slider"
import { useControllable } from "@/hooks/use-controllable"

type ScheduleRow = { id: string; label: React.ReactNode; /** A line under it: a room's size. */ meta?: React.ReactNode }

type ScheduleSlot = {
  id: string
  row: string
  /** Start and end, in minutes from midnight. */
  start: number
  end: number
  title: React.ReactNode
  /** Its kind, for its colour and the legend. */
  kind?: string
  /** A line under its title: who, how many. */
  meta?: React.ReactNode
}

const hhmm = (m: number) => `${String(Math.floor(m / 60)).padStart(2, "0")}:${String(m % 60).padStart(2, "0")}`

/**
 * Bookings on a timeline, a row each (rooms, people): dragged along it and between rows (snapped to `step`
 * minutes), or moved by the arrow keys; where a moved one would land shown as it is dragged, red when it would
 * overlap another (then it goes back). A zoom from hours to minutes.
 */
function Scheduler({
  rows = [],
  slots: given,
  defaultSlots = [],
  onSlotsChange,
  kinds = {},
  from = 8,
  to = 18,
  step = 15,
  scale: startScale = 96,
  rowsLabel = "Rows",
  className,
}: {
  rows?: ScheduleRow[]
  slots?: ScheduleSlot[]
  defaultSlots?: ScheduleSlot[]
  /** Every slot, once one has been moved. */
  onSlotsChange?: (slots: ScheduleSlot[]) => void
  /** Each kind's name and colour, shown as a legend. */
  kinds?: Record<string, { label: React.ReactNode; color: string }>
  from?: number
  to?: number
  step?: number
  /** Pixels per hour, where the zoom starts. */
  scale?: number
  rowsLabel?: React.ReactNode
  className?: string
}) {
  const [all, setAll] = useControllable(given, defaultSlots, onSlotsChange)
  const [scale, setScale] = React.useState(startScale)
  const [dragging, setDragging] = React.useState<{ id: string; row: string; start: number; clash: boolean } | null>(null)
  const hours = Array.from({ length: to - from }, (_, i) => from + i)
  const px = (minutes: number) => ((minutes - from * 60) / 60) * scale
  const clashes = (s: { id: string; row: string; start: number; end: number }) => all.some((o) => o.id !== s.id && o.row === s.row && o.start < s.end && s.start < o.end)
  const grab = (e: React.PointerEvent<HTMLButtonElement>, slot: ScheduleSlot) => {
    if (e.button !== 0) return
    e.preventDefault()
    const el = e.currentTarget
    el.setPointerCapture(e.pointerId)
    const x0 = e.clientX
    const y0 = e.clientY
    const length = slot.end - slot.start
    let moved = false
    let landing: typeof dragging = null
    const place = (m: PointerEvent) => {
      const dx = m.clientX - x0
      if (!moved && Math.abs(dx) < 3 && Math.abs(m.clientY - y0) < 3) return
      moved = true
      const startAt = Math.max(from * 60, Math.min(to * 60 - length, Math.round((slot.start + (dx / scale) * 60) / step) * step))
      const over = [...(el.closest("[data-schedule]")?.querySelectorAll<HTMLElement>("[data-row]") ?? [])].find((r) => {
        const b = r.getBoundingClientRect()
        return m.clientY >= b.top && m.clientY < b.bottom
      })
      const row = over?.dataset.row ?? slot.row
      landing = { id: slot.id, row, start: startAt, clash: clashes({ id: slot.id, row, start: startAt, end: startAt + length }) }
      setDragging(landing)
    }
    const done = (keep: boolean) => {
      el.removeEventListener("pointermove", place)
      el.removeEventListener("pointerup", up)
      removeEventListener("keydown", esc)
      setDragging(null)
      const d = landing
      if (!keep || !d || d.clash || !moved) return
      setAll(all.map((s) => (s.id === slot.id ? { ...s, row: d.row, start: d.start, end: d.start + length } : s)))
    }
    const up = () => done(true)
    const esc = (k: KeyboardEvent) => k.key === "Escape" && done(false)
    el.addEventListener("pointermove", place)
    el.addEventListener("pointerup", up)
    addEventListener("keydown", esc)
  }
  const nudge = (k: React.KeyboardEvent, slot: ScheduleSlot) => {
    const i = rows.findIndex((r) => r.id === slot.row)
    const by = k.key === "ArrowLeft" ? -step : k.key === "ArrowRight" ? step : 0
    const row = k.key === "ArrowUp" ? rows[i - 1]?.id : k.key === "ArrowDown" ? rows[i + 1]?.id : slot.row
    if (!by && row === slot.row) return
    k.preventDefault()
    if (!row) return
    const next = { ...slot, row, start: slot.start + by, end: slot.end + by }
    if (next.start < from * 60 || next.end > to * 60 || clashes(next)) return
    setAll(all.map((s) => (s.id === slot.id ? next : s)))
  }
  const width = (to - from) * scale
  return (
    <div data-slot="scheduler" className={cn("grid gap-3", className)}>
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div className="flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
          {Object.entries(kinds).map(([name, k]) => (
            <span key={name} className="inline-flex items-center gap-1.5">
              <span className="size-2 rounded-full" style={{ background: k.color }} />
              {k.label}
            </span>
          ))}
        </div>
        <label className="flex items-center gap-2 text-xs text-muted-foreground">
          Zoom
          <span className="w-28">
            <Slider min={48} max={240} value={[scale]} onValueChange={(v) => setScale(Array.isArray(v) ? v[0]! : v)} aria-label="Zoom" />
          </span>
        </label>
      </div>
      <div className="overflow-x-auto rounded-xl border">
        <div data-schedule className="grid min-w-max" style={{ gridTemplateColumns: "clamp(6.5rem, 30vw, 11rem) auto" }}>
          <div className="sticky left-0 z-20 flex items-center border-r border-b bg-muted/40 px-3 py-2 text-xs font-medium text-muted-foreground">{rowsLabel}</div>
          <div className="relative h-9 border-b bg-muted/40" style={{ width }}>
            {hours.map((h) => (
              <span key={h} className="absolute top-2 text-xs text-muted-foreground tabular-nums" style={{ left: (h - from) * scale + 6 }}>
                {hhmm(h * 60)}
              </span>
            ))}
          </div>
          {rows.map((r) => (
            <React.Fragment key={r.id}>
              <div className="sticky left-0 z-20 grid content-center border-r border-b bg-background px-3 py-2 last:border-b-0">
                <span className="truncate text-sm font-medium">{r.label}</span>
                {r.meta && <span className="truncate text-xs text-muted-foreground">{r.meta}</span>}
              </div>
              <div data-row={r.id} className="relative h-16 border-b" style={{ width, backgroundImage: `repeating-linear-gradient(to right,var(--border) 0 1px,transparent 1px ${scale}px)` }}>
                {all
                  .filter((s) => s.row === r.id)
                  .map((s) => {
                    const color = kinds[s.kind ?? ""]?.color ?? "var(--primary)"
                    return (
                      <button
                        key={s.id}
                        type="button"
                        data-booking={s.id}
                        aria-label={`${typeof s.title === "string" ? s.title : "Booking"}, ${hhmm(s.start)} to ${hhmm(s.end)}`}
                        onPointerDown={(e) => grab(e, s)}
                        onKeyDown={(e) => nudge(e, s)}
                        className="absolute top-1.5 bottom-1.5 grid cursor-grab touch-none content-center gap-0.5 overflow-hidden rounded-md border-l-[3px] bg-card px-2 text-left shadow-sm ring-1 ring-foreground/10 outline-none select-none focus-visible:ring-3 focus-visible:ring-ring/50 active:cursor-grabbing"
                        style={{ left: px(s.start), width: ((s.end - s.start) / 60) * scale - 4, borderLeftColor: color }}
                      >
                        <span className="truncate text-xs font-medium" style={{ color }}>
                          {s.title}
                        </span>
                        <span className="truncate text-[11px] text-muted-foreground tabular-nums">
                          {hhmm(s.start)}
                          {s.meta && <> · {s.meta}</>}
                        </span>
                      </button>
                    )
                  })}
                {/* Where the one dragged would land in this row: red where it would overlap. */}
                {dragging?.row === r.id &&
                  (() => {
                    const s = all.find((x) => x.id === dragging.id)!
                    return (
                      <span
                        aria-hidden="true"
                        className={cn("pointer-events-none absolute top-1 bottom-1 rounded-md border-2 border-dashed", dragging.clash ? "border-destructive bg-destructive/10" : "border-primary bg-primary/10")}
                        style={{ left: px(dragging.start), width: ((s.end - s.start) / 60) * scale - 4 }}
                      />
                    )
                  })()}
              </div>
            </React.Fragment>
          ))}
        </div>
      </div>
    </div>
  )
}

export { Scheduler, type ScheduleRow, type ScheduleSlot }
