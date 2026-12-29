import * as React from "react"
import { ChevronLeftIcon, ChevronRightIcon } from "lucide-react"

import { Button } from "@/components/ui/button"
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog"

type LightboxItem = { src: string; alt?: string; caption?: string }

/** Pictures one at a time in a dialog: arrows, the arrow keys, or a swipe to move between them. */
function Lightbox({
  items,
  start = 0,
  open,
  defaultOpen = true,
  onOpenChange,
  previousLabel = "Previous",
  nextLabel = "Next",
}: {
  items: LightboxItem[]
  start?: number
  open?: boolean
  defaultOpen?: boolean
  onOpenChange?: (open: boolean) => void
  previousLabel?: string
  nextLabel?: string
}) {
  const [at, setAt] = React.useState(() => Math.min(Math.max(start, 0), items.length - 1))
  const x0 = React.useRef(0)
  const step = (by: number) => setAt((now) => (now + by + items.length) % items.length)
  const count = `${at + 1} / ${items.length}`
  const item = items[at]
  return (
    <Dialog open={open} defaultOpen={open === undefined ? defaultOpen : undefined} onOpenChange={onOpenChange}>
      <DialogContent className="sm:max-w-4xl">
        <DialogHeader>
          <DialogTitle>{item?.caption || count}</DialogTitle>
        </DialogHeader>
        <div
          className="grid gap-2 outline-none"
          tabIndex={0}
          onKeyDown={(e) => {
            if (e.key === "ArrowRight") step(1)
            if (e.key === "ArrowLeft") step(-1)
          }}
          onTouchStart={(e) => (x0.current = e.touches[0]!.clientX)}
          onTouchEnd={(e) => {
            const dx = e.changedTouches[0]!.clientX - x0.current
            if (Math.abs(dx) > 40) step(dx < 0 ? 1 : -1)
          }}
        >
          <img src={item?.src} alt={item?.alt ?? item?.caption ?? ""} className="max-h-[70vh] w-full rounded-lg object-contain" />
          {items.length > 1 && (
            <div className="flex items-center justify-between">
              <Button variant="ghost" size="icon" aria-label={previousLabel} onClick={() => step(-1)}>
                <ChevronLeftIcon />
              </Button>
              <span className="text-xs text-muted-foreground tabular-nums">{count}</span>
              <Button variant="ghost" size="icon" aria-label={nextLabel} onClick={() => step(1)}>
                <ChevronRightIcon />
              </Button>
            </div>
          )}
        </div>
      </DialogContent>
    </Dialog>
  )
}

export { Lightbox, type LightboxItem }
