import * as React from "react"
import { BellIcon, XIcon } from "lucide-react"
import { cn } from "cn"

import { Button } from "@/components/ui/button"
import { useControllable } from "@/hooks/use-controllable"
import { word } from "@/lib/words"

type NotificationItem = {
  id: string
  title: string
  body?: string
  /** Short and relative: "6m", "2d". */
  time?: string
  unread?: boolean
  icon?: React.ReactNode
  /** Its mark's colour, over the stack's. */
  tint?: string
  onOpen?: () => void
  /** All its words shown, however many lines (an error to be read whole); two lines otherwise. */
  wrap?: boolean
  /** Its words a link, opened in a new tab. */
  href?: string
  /** One thing to do about it, beside its words: Undo. */
  action?: { label: string; onClick: () => void }
  /** A × at its corner, taking it away. */
  onClose?: () => void
}

type Grouped = NotificationItem & { count: number }

const SHRINK = 0.05
// A spring's settle, as a curve: a little past the place, then back.
const SPRING = "cubic-bezier(0.34, 1.36, 0.64, 1)"

/**
 * Notifications as a pile of cards, the newest on top and a few peeking out under it; pressed, the pile fans out
 * into a list. The same said again in a row is counted on its card (×2). Closes them itself after `autoClose`
 * milliseconds, waiting while the pointer is over it.
 */
function NotificationStack({
  items = [],
  peek = 3,
  step = 10,
  gap = 8,
  shake = 0,
  direction = "below",
  tint = "#f59e0b",
  icon,
  groupRepeats = true,
  autoClose = 0,
  autoCloseMode = "each",
  closeOnOutsideClick = false,
  expanded,
  defaultExpanded = false,
  onExpandedChange,
  className,
  ...props
}: Omit<React.ComponentProps<"div">, "children"> & {
  items?: NotificationItem[]
  /** How many cards show folded: the first and those peeking. */
  peek?: number
  /** How far each card under the front one peeks out, in px. */
  step?: number
  /** The room between cards fanned out, in px; below 0, each overlaps the one before. */
  gap?: number
  /** How untidy the pile is, in degrees: each card under the front turned about that much, one way then the other. */
  shake?: number
  direction?: "below" | "above"
  /** Each card's mark's colour: a wash of it behind it. */
  tint?: string
  icon?: React.ReactNode
  groupRepeats?: boolean
  autoClose?: number
  autoCloseMode?: "each" | "all"
  closeOnOutsideClick?: boolean
  expanded?: boolean
  defaultExpanded?: boolean
  onExpandedChange?: (expanded: boolean) => void
}) {
  const [open, setOpen] = useControllable(expanded, defaultExpanded, onExpandedChange)
  const toggle = (next: boolean) => {
    if (next && items.length < 2) return
    setOpen(next)
  }
  // Folded, the same one said again in a row is one card, counted.
  const shown: Grouped[] = React.useMemo(() => {
    if (!groupRepeats || open) return items.map((it) => ({ ...it, count: 1 }))
    const out: (Grouped & { runs: NotificationItem[] })[] = []
    for (const it of items) {
      const last = out[out.length - 1]
      if (last && last.title === it.title && last.body === it.body && last.href === it.href) last.runs.push(it)
      else out.push({ ...it, count: 1, runs: [it] })
    }
    return out.map(({ runs, ...g }) => ({
      ...g,
      id: runs[runs.length - 1]!.id,
      count: runs.length,
      onClose: runs.some((r) => r.onClose) ? () => runs.forEach((r) => r.onClose?.()) : undefined,
    }))
  }, [items, groupRepeats, open])
  React.useEffect(() => {
    if (items.length < 2 && open) setOpen(false)
  }, [items.length])

  const root = React.useRef<HTMLDivElement>(null)
  const list = React.useRef<HTMLUListElement>(null)
  const seen = React.useRef(new Set<string>())
  const [width, setWidth] = React.useState(0)
  React.useEffect(() => {
    const resized = new ResizeObserver(([e]) => setWidth(Math.round(e!.contentRect.width)))
    resized.observe(root.current!)
    return () => resized.disconnect()
  }, [])
  // Every card to its place, and the list to its height, for the state it is in.
  React.useLayoutEffect(() => {
    const ul = list.current!
    const cards = [...ul.children] as HTMLElement[]
    if (!cards.length) return void (ul.style.height = "0px")
    const above = direction === "above"
    const heights = cards.map((c) => c.offsetHeight)
    const lift = (Math.min(peek, cards.length) - 1) * step
    let top = 0
    cards.forEach((card, i) => {
      const depth = Math.min(i, peek - 1)
      const rotate = open || i === 0 ? 0 : (i % 2 ? 1 : -1) * shake * (0.6 + (0.4 * depth) / Math.max(1, peek - 1))
      const corner = (card.offsetWidth / 2) * Math.abs(Math.sin((rotate * Math.PI) / 180))
      const y = open ? top : above ? lift - depth * step - corner : heights[0]! - heights[i]! + depth * step + corner
      const scale = open ? 1 : Math.max(0.8, 1 - depth * SHRINK)
      const id = card.dataset.id!
      const place = `translateY(${y}px) scale(${scale}) rotate(${rotate}deg)`
      if (!seen.current.has(id) && seen.current.size) {
        // Arriving: from a little way off, faded, then to its place.
        card.style.transition = "none"
        card.style.transform = `translateY(${y + (above ? 1 : -1) * Math.max(16, heights[i]! * 0.35)}px) scale(${scale})`
        card.style.opacity = "0"
        card.getBoundingClientRect()
      }
      seen.current.add(id)
      card.style.transition = `transform 0.5s ${SPRING}, opacity 0.3s ease-out`
      card.style.transform = place
      card.style.transformOrigin = above && !open ? "top" : "bottom"
      card.style.opacity = open || i < peek ? "1" : "0"
      card.style.zIndex = String(cards.length - i)
      const veil = card.querySelector<HTMLElement>("[data-veil]")
      if (veil) veil.style.opacity = String(open || i >= peek ? 0 : Math.min(0.9, depth * Math.max(0, 0.4 - step * 0.015)))
      card.inert = !open && i > 0
      top += heights[i]! + gap
    })
    ul.style.transition = `height 0.5s ${SPRING}`
    ul.style.height = `${open ? top - gap : heights[0]! + lift}px`
  }, [shown, open, peek, step, gap, shake, direction, width])

  // Closed by itself, `autoClose` after it came (or after the latest), waiting while the pointer is over it.
  const latest = React.useRef(items)
  latest.current = shown
  React.useEffect(() => {
    if (autoClose <= 0) return
    const since = new Map<string, number>()
    const tick = setInterval(() => {
      const now = Date.now()
      if (root.current?.matches(":hover") || open) {
        for (const [id, at] of since) since.set(id, at + 250)
        return
      }
      const cards = latest.current
      for (const it of cards) if (!since.has(it.id)) since.set(it.id, now)
      for (const id of [...since.keys()]) if (!cards.some((it) => it.id === id)) since.delete(id)
      const newest = Math.max(0, ...since.values())
      for (const it of cards) if (now >= (autoCloseMode === "all" ? newest : since.get(it.id)!) + autoClose) it.onClose?.()
    }, 250)
    return () => clearInterval(tick)
  }, [autoClose, autoCloseMode, open])
  React.useEffect(() => {
    if (!closeOnOutsideClick || !open) return
    const outside = (e: MouseEvent) => !root.current?.contains(e.target as Node) && setOpen(false)
    document.addEventListener("click", outside, true)
    return () => document.removeEventListener("click", outside, true)
  }, [closeOnOutsideClick, open])

  return (
    <div ref={root} data-slot="notification-stack" className={cn("grid gap-2", className)} onKeyDown={(e) => e.key === "Escape" && open && toggle(false)} {...props}>
      <ul ref={list} className="relative" aria-label={word("notifications")}>
        {shown.map((item) => {
          const colour = item.tint ?? tint
          return (
            <li key={item.id} data-id={item.id} className="group/card absolute inset-x-0 top-0 origin-bottom will-change-transform motion-reduce:transition-none">
              <span data-veil aria-hidden="true" className="pointer-events-none absolute inset-0 z-10 rounded-xl bg-background opacity-0 transition-opacity duration-300" />
              <div
                role="button"
                tabIndex={0}
                aria-expanded={open}
                className="relative flex w-full cursor-default items-start gap-3 rounded-xl border bg-card p-4 text-left text-card-foreground shadow-[0_1px_2px_rgb(0_0_0/0.06),0_6px_16px_-4px_rgb(0_0_0/0.12)] transition-colors hover:[background-image:linear-gradient(var(--accent),var(--accent))] focus-visible:ring-3 focus-visible:ring-ring/50 focus-visible:outline-none"
                onClick={(e) => {
                  if ((e.target as Element).closest("a, button")) return
                  if (open) item.onOpen?.()
                  else toggle(true)
                }}
                onKeyDown={(e) => {
                  if (e.target !== e.currentTarget || (e.key !== "Enter" && e.key !== " ")) return
                  e.preventDefault()
                  e.currentTarget.click()
                }}
              >
                <span
                  className="flex size-10 shrink-0 items-center justify-center rounded-lg [&_svg]:size-[18px]"
                  style={{ color: colour, background: `color-mix(in oklab, ${colour} 14%, transparent)` }}
                >
                  {item.icon ?? icon ?? <BellIcon />}
                </span>
                <span className="grid min-w-0 flex-1 gap-0.5">
                  <span className="flex min-w-0 items-center gap-1.5">
                    <span className="truncate text-sm font-medium">{item.title}</span>
                    {item.count > 1 && (
                      <span className="inline-flex shrink-0 overflow-hidden rounded-full bg-muted px-1.5 text-xs font-medium text-muted-foreground tabular-nums">
                        ×
                        <span key={item.count} className="inline-block animate-in fade-in slide-in-from-bottom-full duration-300">
                          {item.count}
                        </span>
                      </span>
                    )}
                  </span>
                  {item.body &&
                    (item.href ? (
                      <a href={item.href} target="_blank" rel="noopener noreferrer" className="truncate text-sm text-muted-foreground underline underline-offset-2 hover:text-foreground">
                        {item.body}
                      </a>
                    ) : (
                      <span className={cn("text-sm text-muted-foreground", item.wrap ? "break-words whitespace-pre-line" : "line-clamp-2")}>{item.body}</span>
                    ))}
                </span>
                <span className="flex shrink-0 flex-col items-end gap-1.5">
                  {item.time && <span className="text-xs text-muted-foreground tabular-nums">{item.time}</span>}
                  {item.unread && <span className="size-2 rounded-full bg-primary" aria-label={word("unread")} />}
                </span>
                {item.action && (
                  <Button variant="outline" size="sm" className="shrink-0 self-center" onClick={item.action.onClick}>
                    {item.action.label}
                  </Button>
                )}
                {item.onClose && (
                  <button
                    type="button"
                    aria-label={word("close")}
                    className="-mt-1 -mr-2 grid size-6 shrink-0 place-items-center rounded-md text-muted-foreground hover:bg-accent hover:text-foreground"
                    onClick={item.onClose}
                  >
                    <XIcon className="size-3.5" />
                  </button>
                )}
              </div>
            </li>
          )
        })}
      </ul>
    </div>
  )
}

export { NotificationStack, type NotificationItem }
