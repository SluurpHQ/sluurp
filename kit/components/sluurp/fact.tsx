import * as React from "react"
import { cn } from "cn"

/** A small labelled value: the label above, the value cut short when it is too long. */
function Fact({ label, className, children, ...props }: React.ComponentProps<"div"> & { label: React.ReactNode }) {
  return (
    <div data-slot="fact" className={cn("min-w-0", className)} {...props}>
      <div className="text-xs text-muted-foreground">{label}</div>
      <div className="truncate text-sm">{children}</div>
    </div>
  )
}

export { Fact }
