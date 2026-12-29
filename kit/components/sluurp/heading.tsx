import * as React from "react"
import { cn } from "cn"

type Level = 1 | 2 | 3 | 4 | 5 | 6

/** A page's title. `level` is what it is to a screen reader; its size stays the same. */
function Heading({ level = 1, className, ...props }: React.ComponentProps<"h1"> & { level?: Level }) {
  const Tag = `h${level}` as const
  return <Tag data-slot="heading" className={cn("text-xl/8 font-semibold tracking-tight", className)} {...props} />
}

/** A section's title. */
function Subheading({ level = 2, className, ...props }: React.ComponentProps<"h2"> & { level?: Level }) {
  const Tag = `h${level}` as const
  return <Tag data-slot="subheading" className={cn("text-sm/6 font-semibold", className)} {...props} />
}

export { Heading, Subheading }
