/**
 * The System screen's live charts: the last six hours a point a minute, sliding left as time passes. Drawn on a
 * canvas every frame at the time it is now, so it moves rather than steps. The newest point is the minute under way,
 * from the server's per-second counts scaled to a whole minute. Point at it for a minute's values.
 */
import * as React from "react"

import { api } from "../../session"
import { pageLanguage } from "@/lib/locale"

/** A minute's (or a second's) requests, errors, and mean and slowest response time. */
export type Bucket = { requests: number; errors: number; avgMs: number; maxMs: number }
type Second = Bucket & { second: number }
type Minute = Bucket & { minute: number }
export type Line = { label: string; color: string; value: (b: Bucket) => number }

const HOURS = 6
const NONE: Bucket = { requests: 0, errors: 0, avgMs: 0, maxMs: 0 }
const seconds = new Map<number, Second>()
const minutes = new Map<number, Minute>()
let serverLead = 0
let lastSecond = 0
let lastMinute = 0

/** Asks the server every second for what is new since last asked, while the screen is shown. */
export function useLive() {
  React.useEffect(() => {
    const tick = async () => {
      try {
        const now = Math.floor(Date.now() / 1000 + serverLead)
        const since = lastSecond || now - 600
        const from = lastMinute ? lastMinute - 1 : Math.floor(now / 60) - HOURS * 60
        const got: { now: number; seconds: Second[]; minutes: Minute[] } = await api().send(`/admin/live?since=${since}&minutes=${from}`)
        serverLead = got.now - Date.now() / 1000
        for (const s of got.seconds) seconds.set(s.second, s)
        for (const m of got.minutes) minutes.set(m.minute, m)
        // The second and minute under way are asked again next time: they are still filling.
        lastSecond = Math.max(lastSecond, got.now - 2)
        lastMinute = Math.max(lastMinute, Math.floor(got.now / 60) - 1)
        for (const k of seconds.keys()) if (k < got.now - 700) seconds.delete(k)
        for (const k of minutes.keys()) if (k < Math.floor(got.now / 60) - HOURS * 60 - 5) minutes.delete(k)
      } catch {
        // The next tick asks again.
      }
    }
    void tick()
    const every = setInterval(tick, 1000)
    return () => clearInterval(every)
  }, [])
}

/** The minute under way so far, scaled to a whole minute. */
function soFar(minute: number, now: number): Bucket {
  let requests = 0
  let errors = 0
  let total = 0
  let maxMs = 0
  for (let t = minute * 60; t < now; t++) {
    const s = seconds.get(t)
    if (!s) continue
    requests += s.requests
    errors += s.errors
    total += s.avgMs * s.requests
    maxMs = Math.max(maxMs, s.maxMs)
  }
  const k = 60 / Math.max(10, now - minute * 60)
  return { requests: requests * k, errors: errors * k, avgMs: requests ? total / requests : 0, maxMs }
}

const nice = (n: number) => {
  if (n <= 1) return 1
  const p = 10 ** Math.floor(Math.log10(n))
  return [1, 2, 2.5, 5, 10].map((k) => k * p).find((v) => v >= n) ?? 10 * p
}
/** A step of 1, 2 or 5 times a power of ten, at least `value`. */
const roundStep = (value: number) => {
  if (value <= 0) return 1
  const magnitude = 10 ** Math.floor(Math.log10(value))
  const scaled = value / magnitude
  return (scaled <= 1 ? 1 : scaled <= 2 ? 2 : scaled <= 5 ? 5 : 10) * magnitude
}
const clock = (t: number) => new Date(t * 1000).toLocaleTimeString(pageLanguage(), { hour: "2-digit", minute: "2-digit" })
const num = (v: number) => (Number.isInteger(v) ? v : Math.round(v * 10) / 10).toLocaleString(pageLanguage())

export function LiveChart({ lines, unit = "", height = 200 }: { lines: Line[]; unit?: string; height?: number }) {
  const box = React.useRef<HTMLDivElement>(null)
  const canvas = React.useRef<HTMLCanvasElement>(null)
  const probe = React.useRef<HTMLSpanElement>(null)
  // Read each frame, so the lines given last are drawn.
  const drawn = React.useRef(lines)
  drawn.current = lines

  React.useEffect(() => {
    const el = box.current!
    const resolve = (c: string) => {
      probe.current!.style.color = c
      return getComputedStyle(probe.current!).color
    }
    let pointer: number | null = null
    const move = (e: PointerEvent) => (pointer = e.clientX - el.getBoundingClientRect().left)
    const leave = () => (pointer = null)
    el.addEventListener("pointermove", move)
    el.addEventListener("pointerleave", leave)
    let frame = 0
    let shownMax = 0
    const draw = () => {
      frame = requestAnimationFrame(draw)
      const lines = drawn.current
      const dpr = devicePixelRatio || 1
      const w = el.clientWidth
      const h = el.clientHeight
      if (!w || !h) return
      const c = canvas.current!
      if (c.width !== Math.round(w * dpr) || c.height !== Math.round(h * dpr)) {
        c.width = Math.round(w * dpr)
        c.height = Math.round(h * dpr)
      }
      const g = c.getContext("2d")!
      g.setTransform(dpr, 0, 0, dpr, 0, 0)
      g.clearRect(0, 0, w, h)
      const ink = getComputedStyle(el).color
      const muted = resolve("var(--muted-foreground)")
      const rule = resolve("var(--border)")
      let peak = 0
      for (const [, b] of minutes) for (const l of lines) peak = Math.max(peak, l.value(b))
      g.font = "11px ui-sans-serif, system-ui, sans-serif"
      const roughTop = nice(Math.max(peak, 1) * 1.1)
      const step = roundStep(roughTop / 3)
      const tickTop = Math.ceil(roughTop / step) * step
      const ticks: number[] = []
      for (let v = 0; v <= tickTop + step / 2; v += step) ticks.push(v)
      const left = Math.ceil(Math.max(...ticks.map((v) => g.measureText(`${num(v)}${unit}`).width))) + 14
      const right = 8
      const top = 8
      const bottom = 22
      const plotW = w - left - right
      const plotH = h - top - bottom
      const now = Date.now() / 1000 + serverLead
      const span = HOURS * 3600
      const x = (t: number) => left + plotW - ((now - t) / span) * plotW
      const current = Math.floor(now / 60)
      const points: { t: number; minute: number; b: Bucket }[] = []
      for (let m = current - HOURS * 60 - 1; m < current; m++) points.push({ t: (m + 1) * 60, minute: m, b: minutes.get(m) ?? NONE })
      points.push({ t: now, minute: current, b: soFar(current, Math.floor(now)) })
      let max = 0
      for (const p of points) for (const l of lines) max = Math.max(max, l.value(p.b))
      // The scale eased to its new top over a few frames, not jumped.
      const target = Math.max(tickTop, nice(max * 1.1))
      shownMax = shownMax ? shownMax + (target - shownMax) * 0.12 : target
      if (Math.abs(shownMax - target) < target * 0.002) shownMax = target
      const y = (v: number) => top + plotH - (v / shownMax) * plotH
      g.textBaseline = "middle"
      for (const v of ticks) {
        if (v > target + 1e-9) break
        const yy = Math.round(y(v)) + 0.5
        g.strokeStyle = rule
        g.lineWidth = 1
        g.beginPath()
        g.moveTo(left, yy)
        g.lineTo(w - right, yy)
        g.stroke()
        g.fillStyle = muted
        g.textAlign = "right"
        g.fillText(`${num(v)}${unit}`, left - 6, yy)
      }
      g.save()
      g.beginPath()
      g.rect(left, 0, plotW, h)
      g.clip()
      // The hours along the bottom, every 1, 2, 3 or 6 so they never run together on a phone.
      g.textAlign = "center"
      g.fillStyle = muted
      const room = g.measureText(clock(now)).width + 16
      const hours = [1, 2, 3, 6].find((n) => ((n * 3600) / span) * plotW >= room) ?? 6
      for (let t = Math.ceil((now - span) / (3600 * hours)) * 3600 * hours; t <= now; t += 3600 * hours) {
        const label = clock(t)
        const half = g.measureText(label).width / 2
        if (x(t) - half >= left && x(t) + half <= w - right) g.fillText(label, x(t), h - 10)
      }
      for (const l of lines) {
        g.strokeStyle = resolve(l.color)
        g.lineWidth = 2
        g.lineJoin = "round"
        g.beginPath()
        points.forEach((p, i) => (i ? g.lineTo(x(p.t), y(l.value(p.b))) : g.moveTo(x(p.t), y(l.value(p.b)))))
        g.stroke()
      }
      if (pointer !== null && pointer > left) {
        const at = now - ((left + plotW - pointer) / plotW) * span
        const p = points.reduce((a, b) => (Math.abs(b.t - at) < Math.abs(a.t - at) ? b : a))
        const px = x(p.t)
        g.strokeStyle = muted
        g.lineWidth = 1
        g.beginPath()
        g.moveTo(px, top)
        g.lineTo(px, top + plotH)
        g.stroke()
        const said = [clock(p.minute * 60), ...lines.map((l) => `${l.label} ${num(l.value(p.b))}${unit}`)].join("   ")
        const tw = g.measureText(said).width + 12
        const bx = Math.min(Math.max(left, px - tw / 2), w - right - tw)
        g.fillStyle = resolve("var(--popover)")
        g.strokeStyle = rule
        g.beginPath()
        g.roundRect(bx, top, tw, 20, 5)
        g.fill()
        g.stroke()
        g.fillStyle = ink
        g.textAlign = "left"
        g.fillText(said, bx + 6, top + 10)
      }
      g.restore()
    }
    frame = requestAnimationFrame(draw)
    return () => {
      cancelAnimationFrame(frame)
      el.removeEventListener("pointermove", move)
      el.removeEventListener("pointerleave", leave)
    }
  }, [unit])

  return (
    <div ref={box} className="relative w-full" style={{ height }}>
      <canvas ref={canvas} className="absolute inset-0 size-full" />
      <span ref={probe} className="hidden" />
    </div>
  )
}
