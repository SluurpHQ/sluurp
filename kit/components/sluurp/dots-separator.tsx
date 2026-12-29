import * as React from "react"

import { cn } from "cn"

/**
 * A quiet break between groups in a bar: three small dots, the middle one lit. Vertical by default, between a
 * sidebar's button and where you are; horizontal between stacked groups.
 */
function DotsSeparator({
  orientation = "vertical",
  className,
  ...props
}: React.ComponentProps<"div"> & { orientation?: "vertical" | "horizontal" }) {
  const dot = (lit: boolean) => (
    <span className={cn("size-[3px] rounded-full", lit ? "bg-current opacity-70 shadow-[0_0_4px_currentColor]" : "bg-current opacity-30")} />
  )
  return (
    <div
      role="none"
      data-slot="dots-separator"
      data-orientation={orientation}
      className={cn("flex shrink-0 items-center justify-center gap-[3px] text-muted-foreground", orientation === "vertical" ? "flex-col px-1.5" : "py-1.5", className)}
      {...props}
    >
      {dot(false)}
      {dot(true)}
      {dot(false)}
    </div>
  )
}

export { DotsSeparator }
