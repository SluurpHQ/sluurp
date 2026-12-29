import * as React from "react"

type Over = { id: string; after: boolean }

const read = (key: string): string[] => {
  try {
    const v = JSON.parse(localStorage.getItem(key) ?? "[]")
    return Array.isArray(v) ? v.filter((x): x is string => typeof x === "string") : []
  } catch {
    return []
  }
}

/** Whether a point is in the lower half of a row: dropped there, the item goes after it. */
const half = (row: Element, y: number) => {
  const r = row.getBoundingClientRect()
  return y > r.top + r.height / 2
}

/**
 * A list each person orders by hand, kept in this browser under `key`: rows dragged (a long press with a finger, Alt
 * and an arrow key on the keyboard), the order laid over the app's own so new rows land after their neighbours.
 *
 *   const nav = useReorder("app.nav")
 *   const ids = nav.ordered(["feed", "pages", "people"])
 *   ids.map((id) => <li key={id} {...nav.row(id, ids)}>…</li>)
 *
 * `skip` names what inside a row starts no drag (a drop zone of its own).
 */
function useReorder(key: string, { skip }: { skip?: string } = {}) {
  const [order, setOrder] = React.useState(() => read(key))
  const [moving, setMoving] = React.useState<string | null>(null)
  const [over, setOver] = React.useState<Over | null>(null)

  const ordered = <T extends string>(ids: T[]): T[] => {
    const out = order.filter((id): id is T => ids.includes(id as T))
    ids.forEach((id, i) => {
      if (out.includes(id)) return
      // After whatever came before it in the app's own order.
      const before = ids
        .slice(0, i)
        .reverse()
        .find((b) => out.includes(b))
      out.splice(before ? out.indexOf(before) + 1 : 0, 0, id)
    })
    return out
  }

  const move = (id: string, before: string | null, all: string[]) => {
    const next = all.filter((x) => x !== id)
    next.splice(before && next.includes(before) ? next.indexOf(before) : next.length, 0, id)
    setOrder(next)
    try {
      localStorage.setItem(key, JSON.stringify(next))
    } catch {
      /* kept until the page closes */
    }
  }

  const land = (all: string[], from: string | null, at: Over | null) => {
    if (!from || !at || at.id === from) return
    const i = all.indexOf(at.id)
    move(from, at.after ? (all[i + 1] ?? null) : at.id, all)
  }

  const skipped = (target: EventTarget | null) => !!skip && !!(target as Element | null)?.closest?.(skip)

  /** What a row needs: drag, drop, the keyboard's moves, and how it looks while something moves over it. */
  const row = (id: string, all: string[]) => {
    const landing = moving && moving !== id && over?.id === id ? over : null
    return {
      "data-reorder": key,
      "data-reorder-id": id,
      "data-dragging": moving === id || undefined,
      "data-landing": landing ? (landing.after ? "after" : "before") : undefined,
      draggable: true,
      onPointerDown: (e: React.PointerEvent) => {
        if (e.pointerType !== "touch" || skipped(e.target)) return
        const [x0, y0] = [e.clientX, e.clientY]
        let held = false
        let at: Over | null = null
        const still = (t: TouchEvent) => t.preventDefault()
        const timer = setTimeout(() => {
          held = true
          setMoving(id)
          navigator.vibrate?.(10)
          addEventListener("touchmove", still, { passive: false })
        }, 350)
        const onMove = (m: PointerEvent) => {
          if (!held) {
            if (Math.hypot(m.clientX - x0, m.clientY - y0) > 8) end()
            return
          }
          const target = document.elementFromPoint(m.clientX, m.clientY)?.closest(`[data-reorder="${key}"]`)
          const to = target?.getAttribute("data-reorder-id")
          at = target && to ? { id: to, after: half(target, m.clientY) } : null
          setOver(at)
        }
        const up = () => {
          if (held) {
            land(all, id, at)
            // The press that moved is not also a click that opens the row.
            addEventListener("click", (c) => (c.preventDefault(), c.stopPropagation()), { capture: true, once: true })
          }
          end()
        }
        const end = () => {
          clearTimeout(timer)
          removeEventListener("pointermove", onMove)
          removeEventListener("pointerup", up)
          removeEventListener("pointercancel", end)
          removeEventListener("touchmove", still)
          if (held) {
            setMoving(null)
            setOver(null)
          }
        }
        addEventListener("pointermove", onMove)
        addEventListener("pointerup", up)
        addEventListener("pointercancel", end)
      },
      onContextMenu: (e: React.MouseEvent) => moving && e.preventDefault(),
      onDragStart: (e: React.DragEvent<HTMLElement>) => {
        if (skipped(e.target)) return
        setMoving(id)
        e.dataTransfer.setData("text/plain", id)
        e.dataTransfer.effectAllowed = "move"
        const box = e.currentTarget.getBoundingClientRect()
        e.dataTransfer.setDragImage(e.currentTarget, e.clientX - box.left, e.clientY - box.top)
      },
      onDragEnd: () => {
        setMoving(null)
        setOver(null)
      },
      onDragOver: (e: React.DragEvent) => {
        if (!moving) return
        e.preventDefault()
        setOver({ id, after: half(e.currentTarget, e.clientY) })
      },
      onDrop: (e: React.DragEvent) => {
        if (!moving) return
        e.preventDefault()
        e.stopPropagation()
        land(all, moving, over)
        setMoving(null)
        setOver(null)
      },
      // Alt and an arrow key: the keyboard's way to move a row.
      onKeyDown: (e: React.KeyboardEvent<HTMLElement>) => {
        if (!e.altKey || (e.key !== "ArrowUp" && e.key !== "ArrowDown")) return
        e.preventDefault()
        const i = all.indexOf(id)
        const to = e.key === "ArrowUp" ? i - 1 : i + 2
        if (to < 0 || to > all.length) return
        move(id, all[to] ?? null, all)
        const keep = e.currentTarget
        requestAnimationFrame(() => document.querySelector<HTMLElement>(`[data-reorder="${key}"][data-reorder-id="${id}"]`)?.focus() ?? keep.focus())
      },
    }
  }

  return { ordered, row, move, moving }
}

/** The look of a row being moved and of where it would land: put on the row (`relative` it). */
const REORDER_ROW =
  "relative data-dragging:opacity-50 data-landing:before:absolute data-landing:before:inset-x-1 data-landing:before:h-0.5 data-landing:before:rounded-full data-landing:before:bg-ring data-[landing=after]:before:-bottom-0.5 data-[landing=before]:before:-top-0.5"

export { useReorder, REORDER_ROW }
