import * as React from "react"
import { cn } from "cn"

import { onScreen } from "@/lib/liquid-glass-fluid"
import { LiquidGlass, type GlassLook } from "@/components/sluurp/liquid-glass"

const POOL = 6

/**
 * A drop of liquid glass dragged over the page. It follows the pointer on a spring, stretches along its way as it
 * speeds up, swells while held and quivers like water when picked up, turned and set down. A smaller drop can
 * trail behind it, and dragged fast it sheds droplets that shrink back into it.
 */
function WaterDroplet({
  size = 110,
  tail = true,
  spray = true,
  returns = true,
  wobble = 1,
  className,
  style,
  ...look
}: Omit<GlassLook, "radius"> & {
  /** How wide the drop is, in px. It is round. */
  size?: number
  /** A small drop trailing behind it as it moves. */
  tail?: boolean
  /** Dragged fast, it sheds small drops that follow it and merge back. */
  spray?: boolean
  /** Let go, it springs back to where it started; false, it stays where it is dropped. */
  returns?: boolean
  /** How strongly it quivers, from 0 (not at all) to about 2. */
  wobble?: number
  /** Where it starts, such as "top-20 left-10": it is placed absolutely in its parent. */
  className?: string
  style?: React.CSSProperties
}) {
  const dropRef = React.useRef<HTMLSpanElement>(null)
  const behindRef = React.useRef<HTMLSpanElement>(null)
  const beadRefs = React.useRef<(HTMLSpanElement | null)[]>([])
  const small = Math.round(size * 0.3)

  React.useEffect(() => {
    const drop = dropRef.current!
    const behind = behindRef.current
    const big = size
    // One spring a frame: it chases where it is dragged, overshooting a little. w and q: two wobbles, along and on the diagonal.
    const at = { x: 0, y: 0, vx: 0, vy: 0, s: 1, vs: 0, w: 0, vw: 0, q: 0, vq: 0 }
    const start = (big - small) / 2
    const trail = { x: start, y: start, vx: 0, vy: 0 }
    const to = { x: 0, y: 0, s: 1 }
    let grab: [number, number] | null = null
    let shed = 0
    // Water given to its droplets: it is that much smaller, and gets it back as each comes home.
    let lost = 0
    let given = 0
    let turn = 0
    const beads = spray ? beadRefs.current.flatMap((el) => (el ? [{ el, d: 10, share: 0, out: false, born: 0, x: 0, y: 0, ox: 0, oy: 0 }] : [])) : []
    const drip = (speed: number, jolt: number) => {
      if (!beads.length || performance.now() - shed < 70) return
      shed = performance.now()
      const bead = beads[turn++ % beads.length]!
      if (bead.out) lost = Math.max(0, lost - bead.share)
      // A sharp start, stop or turn throws off a large one, a steady glide small ones.
      const d = Math.round(Math.max(16, big * Math.min(0.8, 0.3 + jolt * 0.12 + Math.random() * 0.1)))
      const ux = at.vx / speed
      const uy = at.vy / speed
      const side = (Math.random() - 0.5) * big * 0.4
      const x = at.x + big / 2 - ux * big * 0.5 - uy * side - d / 2
      const y = at.y + big / 2 - uy * big * 0.5 + ux * side - d / 2
      bead.d = d
      const glass = bead.el.firstElementChild as HTMLElement
      glass.style.width = glass.style.height = `${d}px`
      ;[bead.x, bead.y, bead.ox, bead.oy] = [x, y, x - at.x, y - at.y]
      bead.el.style.transform = `translate(${x}px, ${y}px)`
      bead.share = Math.min(0.3, (d / big) ** 3 * 8)
      lost = Math.min(0.75, lost + bead.share)
      ;[bead.out, bead.born] = [true, performance.now()]
      bead.el.style.opacity = "1"
    }
    const screen = onScreen(drop)
    let frame = requestAnimationFrame(function step() {
      frame = requestAnimationFrame(step)
      if (!screen.seen()) return
      const [was, wasY] = [at.vx, at.vy]
      for (const [k, v] of [["x", "vx"], ["y", "vy"]] as const) {
        at[v] = (at[v] + (to[k] - at[k]) * (grab ? 0.035 : 0.022)) * 0.88
        at[k] += at[v]
      }
      // It shrinks at once as a drop leaves, and grows back more slowly.
      given += (lost - given) * (lost > given ? 0.3 : 0.05)
      at.vs = (at.vs + (to.s * Math.cbrt(1 - given) - at.s) * 0.18) * 0.7
      at.s += at.vs
      at.vw += Math.min(0.12, Math.hypot(at.vx - was, at.vy - wasY) * 0.012) * wobble
      at.vw = (at.vw - at.w * 0.24) * 0.93
      at.w += at.vw
      const across = Math.hypot(at.vx, at.vy) > 0.01 ? ((at.vx - was) * -at.vy + (at.vy - wasY) * at.vx) / Math.hypot(at.vx, at.vy) : 0
      at.vq += Math.max(-0.1, Math.min(0.1, across * 0.01)) * wobble
      at.vq = (at.vq - at.q * 0.16) * 0.94
      at.q += at.vq
      // Longer the faster it goes; speeding up stretches it, slowing down squashes it.
      const speed = Math.hypot(at.vx, at.vy)
      const along = speed > 0.01 ? ((at.vx - was) * at.vx + (at.vy - wasY) * at.vy) / speed : 0
      const stretch = Math.max(0.6, Math.min(1.8, (1 + Math.min(0.8, speed * 0.02)) * (1 + Math.max(-0.35, Math.min(0.35, along * 0.06)))))
      const angle = Math.atan2(at.vy, at.vx)
      if (grab && speed > 4) drip(speed, Math.hypot(at.vx - was, at.vy - wasY))
      for (const b of beads) {
        if (!b.out) continue
        // Left behind a moment, then drawn back to the drop's middle.
        if (performance.now() - b.born > 450) {
          b.ox += (big / 2 - b.d / 2 - b.ox) * 0.05
          b.oy += (big / 2 - b.d / 2 - b.oy) * 0.05
        }
        b.x += (at.x + b.ox - b.x) * 0.02
        b.y += (at.y + b.oy - b.y) * 0.02
        b.el.style.transform = `translate(${b.x}px, ${b.y}px)`
        if (Math.hypot(at.x + big / 2 - b.x - b.d / 2, at.y + big / 2 - b.y - b.d / 2) < big * 0.3) {
          b.out = false
          b.el.style.opacity = "0"
          lost = Math.max(0, lost - b.share)
        }
      }
      drop.style.transform = `translate(${at.x}px, ${at.y}px) rotate(${angle}rad) scale(${at.s * stretch * (1 + at.w)}, ${(at.s / stretch) * (1 - at.w)}) rotate(${-angle}rad) rotate(45deg) scale(${1 + at.q}, ${1 - at.q}) rotate(-45deg)`
      if (behind) {
        const [cx, cy] = [at.x + start, at.y + start]
        trail.vx = (trail.vx + (cx - trail.x) * 0.08) * 0.8
        trail.vy = (trail.vy + (cy - trail.y) * 0.08) * 0.8
        trail.x += trail.vx
        trail.y += trail.vy
        behind.style.transform = `translate(${trail.x}px, ${trail.y}px)`
        // Seen only once out from under the drop: under it, through the clear glass, it would be a ring.
        behind.style.opacity = String(Math.min(1, Math.max(0, (Math.hypot(cx - trail.x, cy - trail.y) - big * 0.2) / (big * 0.25))))
      }
    })
    const off = new AbortController()
    const o = { signal: off.signal }
    drop.addEventListener(
      "pointerdown",
      (e) => {
        drop.setPointerCapture(e.pointerId)
        grab = [e.clientX - to.x, e.clientY - to.y]
        at.vw += 0.16 * wobble
        at.vq += 0.08 * wobble
      },
      o
    )
    drop.addEventListener("pointermove", (e) => grab && ([to.x, to.y] = [e.clientX - grab[0], e.clientY - grab[1]]), o)
    const letGo = () => {
      if (!grab) return
      grab = null
      at.vw -= 0.1 * wobble
      if (returns) [to.x, to.y] = [0, 0]
    }
    drop.addEventListener("pointerup", letGo, o)
    drop.addEventListener("pointercancel", letGo, o)
    return () => {
      cancelAnimationFrame(frame)
      screen.stop()
      off.abort()
    }
  }, [size, small, spray, returns, wobble])

  return (
    <span data-slot="water-droplet" className={cn("absolute block size-0", className)} style={style}>
      {spray &&
        Array.from({ length: POOL }, (_, i) => (
          <span key={i} ref={(el) => void (beadRefs.current[i] = el)} aria-hidden="true" className="pointer-events-none absolute top-0 left-0 block opacity-0">
            <LiquidGlass {...look} radius="round" bezel={4} style={{ width: 10, height: 10 }} />
          </span>
        ))}
      {tail && (
        <span ref={behindRef} className="pointer-events-none absolute top-0 left-0 block">
          <LiquidGlass {...look} radius="round" bezel={Math.min(12, small / 3)} style={{ width: small, height: small }} />
        </span>
      )}
      <span ref={dropRef} className="group absolute top-0 left-0 block cursor-grab touch-none select-none active:cursor-grabbing">
        {/* Pressed, it swells. */}
        <span className="block transition-[scale] duration-300 ease-[cubic-bezier(.34,1.56,.64,1)] group-active:scale-[1.15]">
          <LiquidGlass {...look} radius="round" style={{ width: size, height: size }} />
        </span>
      </span>
    </span>
  )
}

export { WaterDroplet }
