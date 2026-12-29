import * as React from "react"
import { cn } from "cn"

import { ZoomBar } from "@/components/sluurp/zoom-bar"

type CanvasView = { x: number; y: number; zoom: number }

/** What a board can be asked to do from outside it. */
type CanvasHandle = {
  /** A drag begun elsewhere (inside a frame), at a point of the page: the board follows it until `release`. */
  grab: (clientX: number, clientY: number) => void
  move: (clientX: number, clientY: number) => void
  release: () => void
  /** Zoomed by `factor` about a point of the board's box (its middle when none is given). */
  zoomBy: (factor: number, px?: number, py?: number) => void
  /** Moved and zoomed to a view. */
  set: (view: Partial<CanvasView>) => void
  view: () => CanvasView
  el: HTMLDivElement
}

const DOT = 16

/** A place on a whole device pixel: text drawn between two is blurred. */
const onPixel = (v: number) => {
  const dpr = devicePixelRatio > 0 ? devicePixelRatio : 1
  return Math.round(v * dpr) / dpr
}

/**
 * A board to lay things on: dragged with the middle button (or Space and a drag), scrolled with the wheel, zoomed
 * with Ctrl or ⌘ and the wheel at the pointer, or with its zoom bar. Small pluses mark it out, 16px apart at any
 * zoom. What it holds is laid out in the board's own pixels and zoomed as a page is (CSS zoom), so text stays crisp.
 * A pan writes styles, not state: what is on it is not rendered again as it moves.
 */
function InfiniteCanvas({
  defaultView = { x: 0, y: 0, zoom: 1 },
  onViewChange,
  min = 0.1,
  max = 5,
  zoomBar = true,
  handleRef,
  onPress,
  tools,
  overlay,
  className,
  children,
  ...rest
}: Omit<React.ComponentProps<"div">, "onPointerDown"> & {
  defaultView?: CanvasView
  /** Each time it is moved or zoomed. */
  onViewChange?: (view: CanvasView) => void
  min?: number
  max?: number
  /** The zoom bar in its corner; on unless turned off. */
  zoomBar?: boolean
  /** Its handle: to pan it from a drag that began inside a frame, or to move it from outside. */
  handleRef?: React.Ref<CanvasHandle>
  /** A left press on the board itself (not a middle one, nor with Space held): to select, draw a marquee… */
  onPress?: (e: React.PointerEvent<HTMLDivElement>) => void
  /** More buttons in its zoom bar (fit, arrange, full screen…). */
  tools?: React.ReactNode
  /** Drawn over the board in its own pixels, not moved or zoomed with it: a marquee, a hint. */
  overlay?: React.ReactNode
}) {
  const viewRef = React.useRef<HTMLDivElement>(null)
  const layerRef = React.useRef<HTMLDivElement>(null)
  const plusRef = React.useRef<HTMLCanvasElement>(null)
  const v = React.useRef({ ...defaultView })
  const [zoom, setZoom] = React.useState(defaultView.zoom)
  const [spacing, setSpacing] = React.useState(false)
  const [held, setHeld] = React.useState(false)
  const hold = React.useRef<[number, number, number, number] | null>(null)
  const told = React.useRef(onViewChange)
  told.current = onViewChange

  const paint = React.useCallback(() => {
    const c = plusRef.current
    if (!c) return
    const { x, y, zoom: k } = v.current
    const dpr = devicePixelRatio || 1
    const [w, h] = [c.clientWidth, c.clientHeight]
    if (!w || !h) return
    if (c.width !== Math.round(w * dpr) || c.height !== Math.round(h * dpr)) [c.width, c.height] = [Math.round(w * dpr), Math.round(h * dpr)]
    const g = c.getContext("2d")!
    g.clearRect(0, 0, c.width, c.height)
    let gap = DOT * k
    while (gap < 12) gap *= 2
    g.fillStyle = getComputedStyle(c).color
    const arm = Math.round(2 * dpr)
    const [ox, oy] = [((Math.round(x) % gap) + gap) % gap, ((Math.round(y) % gap) + gap) % gap]
    for (let px = ox; px < w + gap; px += gap)
      for (let py = oy; py < h + gap; py += gap) {
        const cx = Math.round(px * dpr)
        const cy = Math.round(py * dpr)
        g.fillRect(cx - arm, cy, arm * 2 + 1, 1)
        g.fillRect(cx, cy - arm, 1, arm * 2 + 1)
      }
  }, [])

  // Moved: the layer's transform and zoom written, the pluses repainted on the next frame.
  const queued = React.useRef(0)
  const apply = React.useCallback(
    (next: Partial<CanvasView>) => {
      Object.assign(v.current, next)
      const { x, y, zoom: k } = v.current
      const layer = layerRef.current
      if (layer) {
        layer.style.transform = `translate(${onPixel(x) / k}px,${onPixel(y) / k}px)`
        layer.style.zoom = String(k)
        layer.style.setProperty("--k", String(1 / k))
      }
      setZoom(k)
      told.current?.({ ...v.current })
      if (!queued.current)
        queued.current = requestAnimationFrame(() => {
          queued.current = 0
          paint()
        })
    },
    [paint]
  )

  const zoomBy = React.useCallback(
    (factor: number, px?: number, py?: number) => {
      const el = viewRef.current!
      const [ax, ay] = [px ?? el.clientWidth / 2, py ?? el.clientHeight / 2]
      const { x, y, zoom: now } = v.current
      const k = Math.max(min, Math.min(max, now * factor))
      // The point under the pointer stays where it is.
      const [wx, wy] = [(ax - x) / now, (ay - y) / now]
      apply({ x: ax - wx * k, y: ay - wy * k, zoom: k })
    },
    [apply, min, max]
  )
  // To the next whole ten percent, eased over a few frames.
  const step = (dir: 1 | -1) => {
    const now = Math.round(v.current.zoom * 100)
    const to = Math.max(min * 100, dir > 0 ? Math.floor(now / 10) * 10 + 10 : Math.ceil(now / 10) * 10 - 10) / 100
    const [from, t0] = [v.current.zoom, performance.now()]
    const tick = (t: number) => {
      const p = Math.min(1, (t - t0) / 180)
      const e = 1 - (1 - p) ** 3
      zoomBy((from * (to / from) ** e) / v.current.zoom)
      if (p < 1) requestAnimationFrame(tick)
    }
    requestAnimationFrame(tick)
  }
  const grab = (sx: number, sy: number) => {
    hold.current = [sx, sy, v.current.x, v.current.y]
    setHeld(true)
  }
  const move = (sx: number, sy: number) => {
    const h = hold.current
    if (h) apply({ x: h[2] + sx - h[0], y: h[3] + sy - h[1] })
  }
  const release = () => {
    hold.current = null
    setHeld(false)
  }
  const reset = (clientX: number, clientY: number) => {
    const r = viewRef.current!.getBoundingClientRect()
    zoomBy(1 / v.current.zoom, clientX - r.left, clientY - r.top)
  }
  const spaceRef = React.useRef(false)
  spaceRef.current = spacing

  React.useImperativeHandle(handleRef, () => ({ grab, move, release, zoomBy, set: apply, view: () => ({ ...v.current }), el: viewRef.current! }))

  React.useEffect(() => {
    const el = viewRef.current!
    apply({})
    // A wheel's turn gathered into notches; Ctrl or ⌘ zooms, else it scrolls. Not passive, so the page stays.
    let wheeled = 0
    const wheel = (e: WheelEvent) => {
      e.preventDefault()
      if (!(e.ctrlKey || e.metaKey)) return apply({ x: v.current.x - e.deltaX, y: v.current.y - e.deltaY })
      wheeled += e.deltaY || e.deltaX
      if (Math.abs(wheeled) < 40) return
      const dir = Math.sign(-wheeled)
      wheeled = 0
      const r = el.getBoundingClientRect()
      // The step grows with the zoom: 10% below 100%, 20% to 200%, 40% to 400%, 80% past it.
      const now = v.current.zoom
      const at = dir > 0 ? now : now - 0.001
      const by = at < 1 ? 0.1 : at < 2 ? 0.2 : at < 4 ? 0.4 : 0.8
      zoomBy(Math.max(min, Math.round((now + dir * by) / by) * by) / now, e.clientX - r.left, e.clientY - r.top)
    }
    // The middle button (or Space and a press) grabs it from anywhere on it; with Ctrl or ⌘, back to 100%.
    const grabbing = (e: PointerEvent) => {
      if (e.button === 1 && (e.ctrlKey || e.metaKey)) {
        e.preventDefault()
        e.stopPropagation()
        return reset(e.clientX, e.clientY)
      }
      if (e.button !== 1 && !(e.button === 0 && spaceRef.current)) return
      e.preventDefault()
      e.stopPropagation()
      grab(e.clientX, e.clientY)
    }
    const noMiddle = (e: MouseEvent) => e.button === 1 && e.preventDefault()
    const onKey = (e: KeyboardEvent) => {
      if (e.key !== " " || (e.target as HTMLElement)?.closest?.("textarea,input,[contenteditable]")) return
      if (e.type === "keydown") e.preventDefault()
      setSpacing(e.type === "keydown")
    }
    const sized = new ResizeObserver(paint)
    sized.observe(plusRef.current!)
    el.addEventListener("wheel", wheel, { passive: false })
    el.addEventListener("pointerdown", grabbing, true)
    el.addEventListener("mousedown", noMiddle)
    el.addEventListener("auxclick", noMiddle, true)
    addEventListener("keydown", onKey)
    addEventListener("keyup", onKey)
    return () => {
      sized.disconnect()
      el.removeEventListener("wheel", wheel)
      el.removeEventListener("pointerdown", grabbing, true)
      el.removeEventListener("mousedown", noMiddle)
      el.removeEventListener("auxclick", noMiddle, true)
      removeEventListener("keydown", onKey)
      removeEventListener("keyup", onKey)
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [])

  return (
    <div {...rest} ref={viewRef} data-slot="infinite-canvas" onPointerDown={onPress} className={cn("relative size-full touch-none overflow-hidden bg-muted select-none", className)}>
      <canvas ref={plusRef} aria-hidden="true" className="pointer-events-none absolute inset-0 size-full text-foreground/10" />
      {/* Moved with a transform, not left/top: a pan slides what is drawn instead of laying it out again. */}
      <div ref={layerRef} className="absolute top-0 left-0 will-change-transform">
        {children}
      </div>
      {overlay}
      {spacing && !held && <div className="absolute inset-0 z-10 cursor-grab" />}
      {held && <div className="absolute inset-0 z-10 cursor-grabbing" onPointerMove={(e) => (e.buttons & 5 ? move(e.clientX, e.clientY) : release())} onPointerUp={release} />}
      {zoomBar && (
        <ZoomBar className="absolute right-3 bottom-3 z-20" value={zoom} onZoomOut={() => step(-1)} onZoomIn={() => step(1)} onReset={() => zoomBy(1 / v.current.zoom)}>
          {tools}
        </ZoomBar>
      )}
    </div>
  )
}

export { InfiniteCanvas, type CanvasHandle, type CanvasView }
