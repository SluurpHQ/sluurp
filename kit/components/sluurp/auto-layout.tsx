import * as React from "react"
import { ChevronRightIcon } from "lucide-react"
import { cn } from "cn"

// Auto layout: blocks that arrange and size themselves to the room they are given, with no breakpoints. A block
// says what it needs (how narrow it can usefully get, how wide its content should run, which gives way first,
// whether it may fold); the page works out the rest, for the box it is in, not for certain screen widths.
//
//     <Page>
//       <Block role="main" ideal="70ch">…the lesson…</Block>
//       <Block role="aside" title="Glossary">…</Block>
//       <Block role="aside" title="Related" fold>…</Block>
//     </Page>

/** A CSS length; a number is in rem. */
export type Length = string | number
const css = (v: Length) => (typeof v === "number" ? `${v}rem` : v)

// The space between blocks, growing with the room.
const GAP = "clamp(1rem, 0.25rem + 2.5cqi, 2rem)"

export type Role = "main" | "media" | "aside"
const ROLES: Record<Role, { min: string; grow: number; priority: number }> = {
  main: { min: "30rem", grow: 999, priority: 1 },
  media: { min: "18rem", grow: 1, priority: 2 },
  aside: { min: "15rem", grow: 1, priority: 3 },
}

/** Where a block goes: its order, folded or not, alone on its line; on a foldable open at its fold, its side. */
type Placement = { order: number; folded: boolean; alone: boolean; side?: 1 | 2; rows?: string }

/** The fold of a foldable open like a book, where the page crosses it: from its left edge, in the page's own pixels. */
type Fold = { left: number; width: number }

/**
 * The fold, when the screen is two side by side (the Viewport Segments API: `window.viewport.segments`, else CSS's
 * `env(viewport-segment-*)`), as it lies across the given box; null on one screen, or when the box does not cross it.
 */
function foldAcross(el: HTMLElement): Fold | null {
  let gap: { left: number; right: number } | null = null
  const segments = (window as any).viewport?.segments as DOMRect[] | undefined
  if (segments?.length === 2 && Math.abs(segments[0]!.top - segments[1]!.top) < 1) {
    const [a, b] = [...segments].sort((x, y) => x.left - y.left)
    gap = { left: a!.right, right: b!.left }
  } else if (matchMedia("(horizontal-viewport-segments: 2)").matches) {
    const probe = document.createElement("div")
    probe.style.cssText = "position:fixed;visibility:hidden;left:env(viewport-segment-right 0 0);right:calc(100vw - env(viewport-segment-left 1 0))"
    document.body.append(probe)
    const r = probe.getBoundingClientRect()
    probe.remove()
    if (r.width >= 0 && r.left > 0) gap = { left: r.left, right: r.right }
  }
  if (!gap) return null
  const box = el.getBoundingClientRect()
  if (gap.left <= box.left || gap.right >= box.right) return null
  return { left: gap.left - box.left, width: Math.max(0, gap.right - gap.left) }
}
const Placements = React.createContext<Map<string, Placement> | null>(null)
/** A Page whose blocks share a line equally (`even`), not the main one taking what is left. */
const Even = React.createContext(false)

/** A part of a page: how narrow it can usefully get, how wide its content runs, which gives way first, whether it folds. */
function Block({
  role,
  min,
  ideal,
  priority,
  fold,
  title,
  span,
  rows,
  className,
  style,
  children,
  ...props
}: React.ComponentProps<"div"> & {
  /** `main` takes the room left, `aside` keeps its own width, `media` is a picture or a demo. */
  role?: Role
  /** How narrow it can get and still be useful: below this it goes on a line of its own. */
  min?: Length
  /** How wide its content should run (a line of text reads best at about 70ch). */
  ideal?: Length
  /** Which blocks stay beside the main one longest: 1 first. */
  priority?: number
  /** With no room beside the others, folded into a line with its title that opens it, not below in full. */
  fold?: boolean
  title?: React.ReactNode
  /** In a Grid: how many columns it takes, when there are that many. */
  span?: number
  /** In a Grid: how many rows it takes, while there is more than one column. */
  rows?: number
}) {
  const id = React.useId()
  const placed = React.useContext(Placements)?.get(id) ?? { order: 0, folded: false, alone: true }
  const even = React.useContext(Even)
  const [open, setOpen] = React.useState(false)
  const r = role ? ROLES[role] : undefined
  const least = min !== undefined ? css(min) : (r?.min ?? "16rem")
  const body = ideal !== undefined ? <div style={{ maxInlineSize: css(ideal), marginInline: placed.alone ? "auto" : "0 auto" }}>{children}</div> : children
  return (
    <div
      data-block={role ?? ""}
      data-block-id={id}
      data-min={least}
      data-priority={priority ?? r?.priority ?? 2}
      data-fold={fold ? "" : undefined}
      data-span={span}
      data-rows={rows}
      data-open={open}
      className={cn("group/fold min-w-0", className)}
      style={{
        order: placed.order,
        ...(placed.side
          ? { gridColumn: placed.side, gridRow: placed.rows, alignSelf: "start", minInlineSize: 0 }
          : placed.folded
            ? { flex: "1 1 100%" }
            : // Even: each grows alike from nothing, so a line is shared equally whatever their minimums; else the
              // main block takes what is left and the others keep their own width.
              even
              ? { flex: "1 1 0", minInlineSize: `min(${least}, 100%)` }
              : { flex: `${r?.grow ?? 1} 1 ${least}`, minInlineSize: `min(${least}, 100%)` }),
        ...style,
      }}
      {...props}
    >
      {placed.folded && (
        <button
          type="button"
          className="flex w-full items-center gap-2 rounded-md py-2 text-left text-sm font-medium outline-none focus-visible:ring-3 focus-visible:ring-ring/50"
          aria-expanded={open}
          onClick={() => setOpen(!open)}
        >
          <ChevronRightIcon className="size-4 shrink-0 transition-transform duration-200 group-data-[open=true]/fold:rotate-90" />
          {title ?? "More"}
        </button>
      )}
      <div style={{ display: placed.folded && !open ? "none" : "contents" }}>{body}</div>
    </div>
  )
}

/**
 * Blocks laid out in the room there is: the main one and those that fit beside it on a line, by priority; the rest
 * below in their order, or folded. Worked out before the browser paints, again as it is resized.
 *
 * On a foldable open at its fold (two screens side by side), the page splits at it, as Apple's arrangement views do:
 * the main block on the first screen, the others stacked on the second, each the width of its screen and the fold
 * the space between them — nothing laid across the fold, nothing folded away when a whole screen is free. When a
 * side is too narrow for what goes there, or there is one block, the page lays out as on one screen.
 *
 * `even`: the blocks on a line share it equally — partners, such as a record's cover beside its words, rather than a
 * main block with sidebars. Each still keeps its `min`, and below that they go one under another as before.
 */
function Page({ max = "80rem", gap, even = false, className, style, children, ...props }: React.ComponentProps<"div"> & { max?: Length; gap?: Length; even?: boolean }) {
  const page = React.useRef<HTMLDivElement>(null)
  const [placements, setPlacements] = React.useState(() => new Map<string, Placement>())
  const [split, setSplit] = React.useState<{ columns: string; fold: number; rows: number } | null>(null)
  React.useLayoutEffect(() => {
    const el = page.current!
    let last = ""
    const lay = (force = false) => {
      const width = el.clientWidth
      const fold = foldAcross(el)
      const key = `${width}:${fold ? `${fold.left},${fold.width}` : ""}`
      if (!width || (!force && key === last)) return
      last = key
      const blocks = [...el.children].filter((c): c is HTMLElement => c instanceof HTMLElement && c.dataset.min !== undefined)
      const space = parseFloat(getComputedStyle(el).columnGap) || 0
      const sizes = new Map<string, number>()
      const px = (len: string) => {
        let w = sizes.get(len)
        if (w === undefined) {
          const probe = document.createElement("div")
          probe.style.cssText = `position:absolute;visibility:hidden;inline-size:${len}`
          el.append(probe)
          w = probe.getBoundingClientRect().width
          probe.remove()
          sizes.set(len, w)
        }
        return w
      }
      const ranked = blocks.map((b, i) => ({ b, i, p: Number(b.dataset.priority), w: px(b.dataset.min!) })).sort((a, b) => a.p - b.p || a.i - b.i)
      // At a fold: the first in rank on the first screen, the rest in their order on the second. A side is a whole
      // screen, as a phone is: what a block needs to share a line does not apply, only that a side is a phone's width.
      if (fold && ranked.length >= 2) {
        const first = fold.left, second = width - fold.left - fold.width
        const [lead, ...rest] = ranked
        const phone = px("15rem")
        if (first >= phone && second >= phone) {
          const others = [...rest].sort((a, b) => a.i - b.i)
          const next = new Map<string, Placement>()
          next.set(lead!.b.dataset.blockId!, { order: 0, folded: false, alone: true, side: 1, rows: `1 / span ${others.length}` })
          others.forEach((r, k) => next.set(r.b.dataset.blockId!, { order: k + 1, folded: false, alone: true, side: 2, rows: `${k + 1}` }))
          setSplit({ columns: `${first}px ${second}px`, fold: fold.width, rows: others.length })
          setPlacements((now) => (JSON.stringify([...now]) === JSON.stringify([...next]) ? now : next))
          return
        }
      }
      setSplit(null)
      let used = 0
      const kept = new Set<HTMLElement>()
      for (const r of ranked) {
        const need = (kept.size ? space : 0) + r.w
        if (used + need > width + 0.5 && kept.size) continue
        used += need
        kept.add(r.b)
      }
      const next = new Map<string, Placement>()
      // Those not on the line keep their written place: above it when written before it, else below — read in the
      // order written (WCAG 1.3.2). Priority chooses who shares the line, never who comes first.
      const lineStarts = Math.min(...ranked.filter((r) => kept.has(r.b)).map((r) => r.i))
      for (const r of ranked) {
        const inLine = kept.has(r.b)
        next.set(r.b.dataset.blockId!, { order: inLine ? r.i : r.i < lineStarts ? r.i - 1000 : 1000 + r.i, folded: !inLine && r.b.dataset.fold !== undefined, alone: !inLine || kept.size === 1 })
      }
      setPlacements((now) => (JSON.stringify([...now]) === JSON.stringify([...next]) ? now : next))
    }
    lay()
    // Again in the next frame as it is resized: placing blocks while the observer reports would loop.
    let frame = 0
    const soon = (force = false) => (cancelAnimationFrame(frame), (frame = requestAnimationFrame(() => lay(force))))
    const resized = new ResizeObserver(() => soon())
    const changed = new MutationObserver(() => soon(true))
    // Folding or opening the device changes its segments, not always the page's width.
    const posture = () => soon(true)
    resized.observe(el)
    changed.observe(el, { childList: true })
    addEventListener("resize", posture)
    const segments = matchMedia("(horizontal-viewport-segments: 2)")
    segments.addEventListener("change", posture)
    return () => (resized.disconnect(), changed.disconnect(), cancelAnimationFrame(frame), removeEventListener("resize", posture), segments.removeEventListener("change", posture))
  }, [])
  return (
    <Even.Provider value={even}>
    <Placements.Provider value={placements}>
      <div
        ref={page}
        data-page=""
        data-split={split ? "" : undefined}
        className={cn("mx-auto w-full", split ? "grid items-start" : "flex flex-wrap items-start", className)}
        style={{
          containerType: "inline-size",
          maxInlineSize: css(max),
          gap: gap !== undefined ? css(gap) : GAP,
          // The fold is the space between the two sides; extra height of the first side goes to the second's last row.
          ...(split ? { gridTemplateColumns: split.columns, columnGap: `${split.fold}px`, gridTemplateRows: split.rows > 1 ? `repeat(${split.rows - 1}, auto) 1fr` : "auto" } : {}),
          ...style,
        }}
        {...props}
      >
        {children}
      </div>
    </Placements.Provider>
    </Even.Provider>
  )
}

export { Page, Block }
