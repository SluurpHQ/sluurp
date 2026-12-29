import * as React from "react"
import { cn } from "cn"

type StackedItem = {
  title: React.ReactNode
  subtitle?: React.ReactNode
  /** At the row's start: an Avatar, an icon. */
  leading?: React.ReactNode
  /** At the row's end: a role, a date, a Badge, a button. */
  meta?: React.ReactNode
  href?: string
}

/** Rows of a title, a line under it, and what goes with it; in a bordered box unless `bordered` is false. */
function StackedList({ items = [], bordered = true, className, ...props }: React.ComponentProps<"ul"> & { items?: StackedItem[]; bordered?: boolean }) {
  return (
    <ul role="list" data-slot="stacked-list" className={cn("divide-y", bordered && "overflow-hidden rounded-xl border", className)} {...props}>
      {items.map((item, i) => {
        const row = (
          <span className="flex items-center gap-3 px-4 py-3">
            {item.leading && <span className="flex shrink-0">{item.leading}</span>}
            <span className="grid min-w-0 flex-1">
              <span className="truncate text-sm font-medium">{item.title}</span>
              {item.subtitle && <span className="truncate text-sm text-muted-foreground">{item.subtitle}</span>}
            </span>
            {item.meta && <span className="flex shrink-0 items-center gap-2 text-sm text-muted-foreground">{item.meta}</span>}
          </span>
        )
        return (
          <li key={i}>
            {item.href ? (
              <a href={item.href} className="block transition-colors hover:bg-muted/50 focus-visible:bg-muted/50 focus-visible:outline-none">
                {row}
              </a>
            ) : (
              row
            )}
          </li>
        )
      })}
    </ul>
  )
}

export { StackedList, type StackedItem }
