/**
 * A screen's own controls in the admin's header bar, as the first admin had them: filters, a search, its main button.
 * The shell puts `HeaderSlotTarget` at the bar's end; a screen renders `<HeaderSlot>…</HeaderSlot>` anywhere and its
 * children show there. `fill` lets them take the bar's width beside the title (Logs' filters).
 */
import * as React from "react"
import { createPortal } from "react-dom"
import { signal } from "@sluurp/twist/signals"
import { useSignal } from "@sluurp/react"
import { cn } from "cn"
import { useIsMobile } from "@/hooks/use-mobile"

const target = signal<HTMLElement | null>(null)
const filling = signal(false)

export function HeaderSlotTarget() {
  const [fill] = useSignal(filling)
  return <div ref={(el) => target.set(el)} data-header-slot="" className={cn("flex min-w-0 items-center justify-end gap-2", fill && "flex-[3]")} />
}

export function HeaderSlot({ fill = false, children }: { fill?: boolean; children: React.ReactNode }) {
  const [el] = useSignal(target)
  const phone = useIsMobile()
  // A bar of filters needs the width a phone's header gives the title: there it stays in the page, at the top.
  const inPage = fill && phone
  React.useEffect(() => {
    filling.set(fill && !inPage)
    return () => filling.set(false)
  }, [fill, inPage])
  if (inPage) return <div className="flex min-w-0 items-center gap-2">{children}</div>
  return el ? createPortal(children, el) : null
}
