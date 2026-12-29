import * as React from "react"
import { BellIcon } from "lucide-react"
import { cn } from "cn"

import { Button } from "@/components/ui/button"
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover"
import { TimeAgo } from "@/components/sluurp/time-ago"
import { word } from "@/lib/words"

type Notification = {
  id: string
  title: React.ReactNode
  body?: React.ReactNode
  time?: string | number | Date
  read?: boolean
}

/** A bell with the unread count, opening the notifications: each opened by `onOpen`, all read by `onReadAll`. */
function NotificationBell({
  items,
  onOpen,
  onReadAll,
  label = word("notifications"),
  empty = word("no-notifications"),
  className,
}: {
  items: Notification[]
  /** One pressed; `close` shuts the panel. */
  onOpen?: (item: Notification, close: () => void) => void
  onReadAll?: () => void
  label?: string
  empty?: React.ReactNode
  className?: string
}) {
  const [open, setOpen] = React.useState(false)
  const unread = items.filter((n) => !n.read).length
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger
        render={<Button variant="ghost" size="icon-sm" className={cn("relative", className)} aria-label={unread ? `${label}, ${word("unread")}: ${unread}` : label} />}
      >
        <BellIcon />
        {unread > 0 && (
          <span className="absolute -top-0.5 -right-0.5 flex h-4 min-w-4 items-center justify-center rounded-full bg-destructive px-1 text-[0.625rem] font-semibold text-white tabular-nums">
            {unread > 99 ? "99+" : unread}
          </span>
        )}
      </PopoverTrigger>
      <PopoverContent align="end" className="w-80 gap-0 p-0">
        <div className="flex items-center justify-between border-b px-3 py-2">
          <span className="font-medium">{label}</span>
          {onReadAll && unread > 0 && (
            <button type="button" className="text-xs text-muted-foreground hover:text-foreground" onClick={onReadAll}>
              {word("read-all")}
            </button>
          )}
        </div>
        {items.length ? (
          <ul className="max-h-96 overflow-y-auto">
            {items.map((n) => (
              <li key={n.id}>
                <button
                  type="button"
                  onClick={() => onOpen?.(n, () => setOpen(false))}
                  className={cn("flex w-full gap-2.5 px-3 py-2.5 text-left hover:bg-accent", !n.read && "bg-primary/5")}
                >
                  <span className={cn("mt-1.5 size-2 shrink-0 rounded-full", n.read ? "bg-transparent" : "bg-primary")} aria-hidden="true" />
                  <span className="grid min-w-0 gap-0.5">
                    <span className={cn(!n.read && "font-medium")}>{n.title}</span>
                    {n.body && <span className="line-clamp-2 text-xs text-muted-foreground">{n.body}</span>}
                    {n.time !== undefined && <TimeAgo className="text-xs text-muted-foreground" time={n.time} />}
                  </span>
                </button>
              </li>
            ))}
          </ul>
        ) : (
          <p className="px-3 py-6 text-center text-muted-foreground">{empty}</p>
        )}
      </PopoverContent>
    </Popover>
  )
}

export { NotificationBell, type Notification }
