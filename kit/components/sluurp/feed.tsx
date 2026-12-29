import * as React from "react"
import { cn } from "cn"

type FeedItem = {
  /** Who did it, first in the line, in bold. */
  who?: React.ReactNode
  what: React.ReactNode
  /** When, as it should read: "2h", "Yesterday". */
  when?: React.ReactNode
  /** In its dot: an icon or an Avatar; a small dot without one. */
  icon?: React.ReactNode
  /** A few words under the line, set apart. */
  note?: React.ReactNode
}

/** What happened, newest first, joined by a line. */
function Feed({ items = [], className, ...props }: React.ComponentProps<"ul"> & { items?: FeedItem[] }) {
  return (
    <ul role="list" data-slot="feed" className={cn("grid", className)} {...props}>
      {items.map((item, i) => (
        <li key={i} className="relative flex gap-3 pb-6 last:pb-0">
          {i < items.length - 1 && <span aria-hidden="true" className="absolute top-8 bottom-0 left-4 w-px -translate-x-1/2 bg-border" />}
          <span className="relative flex size-8 shrink-0 items-center justify-center rounded-full bg-muted text-muted-foreground ring-4 ring-background [&_svg]:size-4">
            {item.icon ?? <span className="size-1.5 rounded-full bg-muted-foreground/60" />}
          </span>
          <div className="min-w-0 flex-1 pt-1.5">
            <div className="flex flex-wrap items-baseline justify-between gap-x-4 gap-y-0.5 text-sm">
              <p className="text-muted-foreground">
                {item.who && <span className="font-medium text-foreground">{item.who} </span>}
                {item.what}
              </p>
              {item.when && <time className="shrink-0 text-xs text-muted-foreground tabular-nums">{item.when}</time>}
            </div>
            {item.note && <p className="mt-2 rounded-lg border px-3 py-2 text-sm text-muted-foreground">{item.note}</p>}
          </div>
        </li>
      ))}
    </ul>
  )
}

export { Feed, type FeedItem }
