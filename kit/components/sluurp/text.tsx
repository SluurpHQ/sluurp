import * as React from "react"
import { cn } from "cn"

function Text({ className, ...props }: React.ComponentProps<"p">) {
  return <p data-slot="text" className={cn("text-sm/6 text-muted-foreground", className)} {...props} />
}

function TextLink({ className, ...props }: React.ComponentProps<"a">) {
  return (
    <a
      data-slot="text-link"
      className={cn("text-foreground underline decoration-foreground/40 underline-offset-2 [text-decoration-skip-ink:auto] hover:decoration-foreground", className)}
      {...props}
    />
  )
}

function Strong({ className, ...props }: React.ComponentProps<"strong">) {
  return <strong data-slot="strong" className={cn("font-medium text-foreground", className)} {...props} />
}

function Code({ className, ...props }: React.ComponentProps<"code">) {
  return <code data-slot="code" className={cn("rounded border bg-muted px-1 py-px font-mono text-[0.85em] font-medium", className)} {...props} />
}

export { Text, TextLink, Strong, Code }
