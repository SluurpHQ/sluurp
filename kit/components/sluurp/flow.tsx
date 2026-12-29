import * as React from "react"
import { cn } from "cn"

// Layout without breakpoints: each piece arranges what it holds from the room it is given, so an app fits a phone,
// a tablet, a desktop, a sidebar or a pinned window without a single `md:`. Each is a container
// (`container-type: inline-size`): what is inside sizes itself to it (`cqi`, `@container` variants), never to
// the screen; gaps grow with the room between a floor and a ceiling.

/** A gap that grows with its container: from 0.5rem in a narrow one to 1.5rem in a wide one. */
export const FLUID_GAP = "clamp(0.5rem, 0.25rem + 2cqi, 1.5rem)"

// A container takes no width from what it holds (that is what lets it be measured): so it fills the room it is given.
const container: React.CSSProperties = { containerType: "inline-size", inlineSize: "100%" }
const gapOf = (gap?: string) => (!gap || gap === "fluid" ? FLUID_GAP : gap)
/** A gap's row and column parts, as CSS's `gap` reads one or two values (spaces inside clamp() and calc() kept). */
const gapsOf = (gap?: string) => {
  const parts: string[] = []
  let depth = 0, word = ""
  for (const c of gapOf(gap).trim() + " ") {
    depth += c === "(" ? 1 : c === ")" ? -1 : 0
    if (/\s/.test(c) && !depth) { if (word) parts.push(word); word = "" } else word += c
  }
  return { rowGap: gapOf(parts[0]), columnGap: gapOf(parts[1] ?? parts[0]) }
}

type Flow = React.ComponentProps<"div"> & {
  /** The space between its children: a length, or "fluid" (the default) to grow with the room. */
  gap?: string
}

// Spans, dividers in the gaps, and what Fit and Decor detect in CSS where it can (scroll timelines, anchors).
const FLOW_CSS = `
@property --sluurp-gap{syntax:"<length>";inherits:true;initial-value:0px}
@property --sluurp-row-gap{syntax:"<length>";inherits:true;initial-value:0px}
@property --sluurp-cell{syntax:"<length>";inherits:true;initial-value:0px}
@property --sluurp-cols{syntax:"<integer>";inherits:true;initial-value:1}
@property --sluurp-col{syntax:"<integer>";inherits:true;initial-value:0}
@property --sluurp-row{syntax:"<integer>";inherits:true;initial-value:0}
@property --sluurp-rows{syntax:"<integer>";inherits:true;initial-value:1}
[data-grid]>*{--sluurp-cols:max(1,round(down,(100cqw + var(--sluurp-gap)) / (var(--sluurp-cell) + var(--sluurp-gap))));min-inline-size:0}
@supports (width: calc(sibling-index() * 1px)){[data-grid]>*{--sluurp-col:mod(sibling-index() - 1,var(--sluurp-cols));--sluurp-row:round(down,(sibling-index() - 1) / var(--sluurp-cols));--sluurp-rows:round(up,sibling-count() / var(--sluurp-cols))}}
[data-grid][data-divided]>*{position:relative}
[data-grid][data-divided]>*::before,[data-grid][data-divided]>*::after{content:"";position:absolute;pointer-events:none;border:0 solid var(--border,currentColor)}
[data-grid][data-divided]>*::before{top:calc(var(--sluurp-row-gap) / -2 * min(1,var(--sluurp-row)));bottom:calc(var(--sluurp-row-gap) / -2 * min(1,var(--sluurp-rows) - 1 - var(--sluurp-row)));inset-inline-start:calc(var(--sluurp-gap) / -2);border-inline-start-width:1px;opacity:min(1,var(--sluurp-col))}
[data-grid][data-divided]>*::after{top:calc(var(--sluurp-row-gap) / -2);inset-inline-start:calc(var(--sluurp-gap) / -2 * min(1,var(--sluurp-col)));inset-inline-end:calc(var(--sluurp-gap) / -2 * min(1,var(--sluurp-cols) - 1 - var(--sluurp-col)));border-block-start-width:1px;opacity:min(1,var(--sluurp-row))}
[data-fit]{--sluurp-over:0;position:relative;min-inline-size:0}
[data-fit]>[data-fit-full]{display:flex;flex-wrap:nowrap;align-items:center;white-space:nowrap;overflow:hidden;padding-block:4px;margin-block:-4px}
[data-fit]>[data-fit-short]{display:none}
[data-fit][data-over]>[data-fit-full]{position:absolute;inset-inline:0;top:0;visibility:hidden;pointer-events:none}
[data-fit][data-over]>[data-fit-short]{display:block}
[data-decor]{--sluurp-over:0}
[data-decor-gap]{position:absolute;overflow:hidden;visibility:hidden;pointer-events:none}
[data-decor-gap]::after{content:"";display:block;block-size:1px;inline-size:var(--sluurp-min)}
[data-decor]>[data-decor-art]{transition:opacity .2s}
[data-decor][data-over]>[data-decor-art]{opacity:0;pointer-events:none}
@supports (animation-timeline: --a) and (timeline-scope: --a){
@keyframes sluurp-flip{from,to{--sluurp-over:1}}
[data-fit]{timeline-scope:--sluurp-fit;animation:sluurp-flip 1ms linear both;animation-timeline:--sluurp-fit}
[data-fit]>[data-fit-full]{scroll-timeline:--sluurp-fit x}
[data-decor]{timeline-scope:--sluurp-touch;animation:sluurp-flip 1ms linear both;animation-timeline:--sluurp-touch}
[data-decor-gap]{scroll-timeline:--sluurp-touch x}
@container style(--sluurp-over:1){
[data-fit]>[data-fit-full]{position:absolute;inset-inline:0;top:0;visibility:hidden;pointer-events:none}
[data-fit]>[data-fit-short]{display:block}
[data-decor]>[data-decor-art]{opacity:0;pointer-events:none}
}}
`

/** The rules the flow pieces share, on the page once however many use them. */
const FlowStyles = () => (
  <style href="sluurp-flow" precedence="default">
    {FLOW_CSS}
  </style>
)
const supports = (rule: string) => typeof CSS !== "undefined" && CSS.supports(rule)
const cssDetects = (anchors = false) => supports("animation-timeline: --a") && supports("timeline-scope: --a") && (!anchors || supports("anchor-name: --a"))

/** One under another, an even rhythm. */
function Stack({ gap, className, style, ...props }: Flow) {
  return <div data-slot="stack" className={cn("flex min-w-0 flex-col", className)} style={{ ...container, gap: gapOf(gap), ...style }} {...props} />
}

/** Side by side, wrapping: tags, buttons, a toolbar. */
function Cluster({
  gap,
  justify = "start",
  align = "center",
  className,
  style,
  ...props
}: Flow & { justify?: "start" | "center" | "end" | "between"; align?: "center" | "start" | "end" | "baseline" }) {
  const j = { start: "flex-start", center: "center", end: "flex-end", between: "space-between" }[justify]
  return (
    <div
      data-slot="cluster"
      className={cn("flex w-full min-w-0 flex-wrap", className)}
      style={{ gap: gapOf(gap), justifyContent: j, alignItems: align === "start" ? "flex-start" : align === "end" ? "flex-end" : align, ...style }}
      {...props}
    />
  )
}

/**
 * As many columns as fit, each at least `min` wide (one when even one does not); a child's `data-span` and
 * `data-rows` make a bento, fitted to the columns there are. `divided`, lines in the gaps only.
 *
 * Without spans, the columns divide the children evenly: four with room for three go two and two, three with room
 * for two one under another (Every Layout's Switcher: all at once, never 2 + 1). Only when one column alone would
 * divide them while three or more fit (five, seven) is a short last row kept.
 */
function Grid({ min = "16rem", gap, divided, className, style, children, ...props }: Flow & { min?: string; divided?: boolean }) {
  const grid = React.useRef<HTMLDivElement>(null)
  const { rowGap, columnGap } = gapsOf(gap)
  React.useEffect(() => {
    const el = grid.current!
    const stops: (() => void)[] = []
    // A child's span, kept within the columns there are.
    let last = -1
    const lay = (force = false) => {
      const width = el.clientWidth
      const kids = [...el.children].filter((k): k is HTMLElement => k instanceof HTMLElement && k.tagName !== "STYLE")
      if (!width || (!force && width === last)) return
      last = width
      const probe = document.createElement("div")
      probe.style.cssText = `position:absolute;visibility:hidden;inline-size:${min}`
      ;(el.parentElement ?? document.body).append(probe)
      const cell = Math.min(probe.getBoundingClientRect().width, width)
      probe.remove()
      const space = parseFloat(getComputedStyle(el).columnGap) || 0
      const columns = Math.max(1, Math.floor((width + space) / (cell + space)))
      if (!kids.some((k) => k.dataset.span || k.dataset.rows)) {
        // Columns that divide the children evenly, the most there is room for.
        const n = kids.length
        let even = columns
        if (n > columns && n % columns) {
          even = 1
          for (let d = columns - 1; d >= 2; d--) if (n % d === 0) { even = d; break }
          if (even === 1 && columns >= 3) even = columns
        }
        // Back to as many as fit (the grid's own columns, not none) when they already divide evenly.
        el.style.gridTemplateColumns = even < columns && n > columns ? `repeat(${even},minmax(0,1fr))` : `repeat(auto-fit,minmax(min(100%,${min}),1fr))`
        return
      }
      el.style.gridAutoFlow = "dense"
      for (const k of kids) {
        const span = Math.min(Number(k.dataset.span ?? 1), columns)
        const rows = columns > 1 ? Number(k.dataset.rows ?? 1) : 1
        k.style.gridColumn = span > 1 ? `span ${span}` : ""
        k.style.gridRow = rows > 1 ? `span ${rows}` : ""
      }
    }
    // In the next frame: spans set while the observer reports would size the grid again in the same one.
    let frame = 0
    const soon = (force = false) => (cancelAnimationFrame(frame), (frame = requestAnimationFrame(() => lay(force))))
    const resized = new ResizeObserver(() => soon())
    const changed = new MutationObserver(() => soon(true))
    resized.observe(el)
    changed.observe(el, { childList: true })
    stops.push(() => resized.disconnect(), () => changed.disconnect(), () => cancelAnimationFrame(frame))
    // Where CSS cannot count a child's place, it is set from where each child landed.
    if (!supports("width: calc(sibling-index() * 1px)") || !supports("width: calc(1px * (10px / 1px))")) {
      const place = () => {
        const kids = [...el.children].filter((k): k is HTMLElement => k instanceof HTMLElement && k.tagName !== "STYLE")
        const lefts = [...new Set(kids.map((k) => k.offsetLeft))].sort((a, b) => a - b)
        const tops = [...new Set(kids.map((k) => k.offsetTop))].sort((a, b) => a - b)
        for (const k of kids) {
          k.style.setProperty("--sluurp-cols", String(Math.max(1, lefts.length)))
          k.style.setProperty("--sluurp-rows", String(Math.max(1, tops.length)))
          k.style.setProperty("--sluurp-col", String(lefts.indexOf(k.offsetLeft)))
          k.style.setProperty("--sluurp-row", String(tops.indexOf(k.offsetTop)))
        }
      }
      const later = () => requestAnimationFrame(place)
      const placed = new ResizeObserver(later)
      const moved = new MutationObserver(later)
      placed.observe(el)
      moved.observe(el, { childList: true })
      requestAnimationFrame(place)
      stops.push(() => placed.disconnect(), () => moved.disconnect())
    }
    return () => stops.forEach((s) => s())
  }, [min])
  return (
    <>
      <FlowStyles />
      <div
        ref={grid}
        data-grid=""
        data-divided={divided ? "" : undefined}
        className={cn("grid min-w-0", className)}
        style={
          {
            ...container,
            "--sluurp-gap": columnGap,
            "--sluurp-row-gap": rowGap,
            "--sluurp-cell": min,
            gap: "var(--sluurp-row-gap) var(--sluurp-gap)",
            gridTemplateColumns: `repeat(auto-fit,minmax(min(100%,${min}),1fr))`,
            ...style,
          } as React.CSSProperties
        }
        {...props}
      >
        {children}
      </div>
    </>
  )
}

/** Side by side, or all stacked once the row would be narrower than `threshold`; more than `limit`, always stacked. */
function Switcher({ threshold = "30rem", limit = 4, gap, className, style, children, ...props }: Flow & { threshold?: string; limit?: number }) {
  const kids = React.Children.toArray(children)
  const many = kids.length > limit
  return (
    <div data-slot="switcher" className={cn("flex w-full min-w-0 flex-wrap", className)} style={{ gap: gapOf(gap), ...style }} {...props}>
      {kids.map((c, i) => (
        <div key={i} className="min-w-0" style={many ? { flexBasis: "100%" } : { flexGrow: 1, flexBasis: `calc((${threshold} - 100%) * 999)` }}>
          {c}
        </div>
      ))}
    </div>
  )
}

/** A sidebar beside the content, dropping under it when the content would be narrower than `contentMin`. */
function WithSidebar({
  side,
  at = "left",
  sideWidth = "16rem",
  contentMin = "50%",
  gap,
  className,
  style,
  children,
  ...props
}: Flow & { side?: React.ReactNode; at?: "left" | "right"; sideWidth?: string; contentMin?: string }) {
  const sideEl = (
    <div key="side" className="min-w-0" style={{ flexBasis: sideWidth, flexGrow: 1 }}>
      {side}
    </div>
  )
  const mainEl = (
    <div key="main" className="min-w-0" style={{ ...container, flexBasis: 0, flexGrow: 999, minInlineSize: contentMin }}>
      {children}
    </div>
  )
  return (
    <div data-slot="with-sidebar" className={cn("flex w-full min-w-0 flex-wrap", className)} style={{ gap: gapOf(gap), ...style }} {...props}>
      {at === "left" ? [sideEl, mainEl] : [mainEl, sideEl]}
    </div>
  )
}

/** A comfortable measure, centred, with a gutter that grows with the window to a ceiling. */
function Center({ max = "65ch", gutter = "clamp(1rem, 4vw, 2rem)", className, style, ...props }: React.ComponentProps<"div"> & { max?: string; gutter?: string }) {
  return <div data-slot="center" className={cn("mx-auto box-content w-full", className)} style={{ ...container, maxInlineSize: max, paddingInline: gutter, ...style }} {...props} />
}

/** One row that scrolls sideways, a strip of cards, a bit of the next one showing. */
function Reel({ item = "min(80%, 18rem)", gap, className, style, children, ...props }: Flow & { item?: string }) {
  return (
    <div
      data-slot="reel"
      className={cn("flex w-full min-w-0 snap-x snap-mandatory overflow-x-auto overscroll-x-contain pb-2 [scrollbar-width:thin]", className)}
      style={{ gap: gapOf(gap), ...style }}
      {...props}
    >
      {React.Children.toArray(children).map((c, i) => (
        <div key={i} className="shrink-0 snap-start" style={{ inlineSize: item }}>
          {c}
        </div>
      ))}
    </div>
  )
}

/** Watched as it is resized, where CSS cannot tell: `data-over` while `over()`. */
function useOver(el: React.RefObject<HTMLElement | null>, over: () => boolean, needed: boolean, also: () => Element | null = () => null) {
  React.useEffect(() => {
    const box = el.current
    if (!needed || !box) return
    const check = () => box.toggleAttribute("data-over", over())
    const resized = new ResizeObserver(check)
    resized.observe(box)
    for (const child of box.children) resized.observe(child)
    const other = also()
    if (other) resized.observe(other)
    addEventListener("resize", check)
    requestAnimationFrame(check)
    return () => (resized.disconnect(), removeEventListener("resize", check))
  })
}

/** One row while it fits; `short` (icons for labelled buttons, a menu for links) the moment it would not. */
function Fit({ short, gap, className, children, ...props }: Flow & { short?: React.ReactNode }) {
  const box = React.useRef<HTMLDivElement>(null)
  const full = React.useRef<HTMLDivElement>(null)
  useOver(box, () => !!full.current && full.current.scrollWidth > full.current.clientWidth + 1, !cssDetects())
  return (
    <div ref={box} data-fit="" className={cn("min-w-0", className)} {...props}>
      <FlowStyles />
      <div ref={full} data-fit-full="" style={{ gap: gapOf(gap) }}>
        {children}
      </div>
      <div data-fit-short="">{short}</div>
    </div>
  )
}

/** A decoration that fades before it touches what it must keep clear of (`avoid`, an anchor name). */
function Decor({ avoid, side = "right", min = "1rem", className, children, ...props }: React.ComponentProps<"div"> & { avoid: string; side?: "right" | "left"; min?: string }) {
  const name = `--sluurp-decor-${React.useId().replace(/:/g, "")}`
  const [from, to] = side === "right" ? [`anchor(${name} right)`, `anchor(${avoid} left)`] : [`anchor(${avoid} right)`, `anchor(${name} left)`]
  const box = React.useRef<HTMLDivElement>(null)
  const art = React.useRef<HTMLDivElement>(null)
  const target = () =>
    [...document.querySelectorAll<HTMLElement>("[style*='anchor-name']")].find((t) => t.style.getPropertyValue("anchor-name").trim() === avoid) ?? null
  useOver(
    box,
    () => {
      const t = target()
      if (!t || !art.current || !box.current) return false
      const a = art.current.getBoundingClientRect()
      const b = t.getBoundingClientRect()
      const apart = side === "right" ? b.left - a.right : a.left - b.right
      const px = parseFloat(getComputedStyle(box.current).getPropertyValue("--sluurp-min")) * (min.endsWith("rem") ? parseFloat(getComputedStyle(document.documentElement).fontSize) : 1)
      return a.bottom > b.top && a.top < b.bottom && apart < px
    },
    !cssDetects(true),
    target,
  )
  return (
    <div ref={box} data-decor="" className={className} style={{ "--sluurp-min": min } as React.CSSProperties} aria-hidden="true" {...props}>
      <FlowStyles />
      <div ref={art} data-decor-art="" style={{ anchorName: name } as React.CSSProperties}>
        {children}
      </div>
      <div data-decor-gap="" style={{ left: from, right: to, top: `anchor(${name} top)`, bottom: `anchor(${name} bottom)` }} />
    </div>
  )
}

export { Stack, Cluster, Grid, Switcher, WithSidebar, Center, Reel, Fit, Decor }
