import * as React from "react"
import { EllipsisIcon } from "lucide-react"
import { cn } from "cn"

import { word } from "@/lib/words"

type Tab = {
  href: string
  icon?: React.ReactNode
  label: string
  /** Unread, on the icon's corner: 0 shows nothing, past 99 is "99+". */
  badge?: number
  current?: boolean
}

const TAB =
  "flex min-h-[49px] min-w-0 flex-col items-center justify-center gap-0.5 px-0.5 text-[10px] leading-[1.1] font-medium text-muted-foreground aria-[current=page]:text-primary [&_svg]:size-6"

/** A phone's bar of places at the bottom of the screen, as iOS draws one, with "More" when `onMore` is given. */
function TabBar({
  tabs,
  label = word("navigation"),
  more = word("more"),
  onMore,
  onGo,
  className,
  ...props
}: React.ComponentProps<"nav"> & { tabs: Tab[]; label?: string; more?: React.ReactNode; onMore?: () => void; onGo?: () => void }) {
  return (
    <nav
      aria-label={label}
      data-slot="tab-bar"
      className={cn(
        "fixed inset-x-0 bottom-0 z-30 grid auto-cols-fr grid-flow-col border-t bg-background/85 px-1 pt-1 pb-[env(safe-area-inset-bottom)] backdrop-blur-xl backdrop-saturate-[1.8]",
        className,
      )}
      {...props}
    >
      {tabs.map((tab) => (
        <a key={tab.href} href={tab.href} className={TAB} aria-current={tab.current ? "page" : undefined} onClick={onGo}>
          <span className="relative">
            {tab.icon}
            {!!tab.badge && tab.badge > 0 && (
              <span className="absolute -top-1 left-3.5 h-[18px] min-w-[18px] rounded-full bg-destructive px-[5px] text-center text-[11px] leading-[18px] font-semibold text-white tabular-nums">
                {tab.badge > 99 ? "99+" : tab.badge}
              </span>
            )}
          </span>
          <span className="max-w-full truncate">{tab.label}</span>
        </a>
      ))}
      {onMore && (
        <button type="button" className={TAB} onClick={onMore}>
          <EllipsisIcon />
          <span className="max-w-full truncate">{more}</span>
        </button>
      )}
    </nav>
  )
}

export { TabBar, type Tab }
