import * as React from "react"
import { cn } from "cn"

import { illustrate, type Kind, type Options } from "@/lib/illustration"

/**
 * A drawn illustration (characters, a face, a blob, sparkles, rings, dots, a squiggle, a badge, capsules):
 * the same seed draws the same picture. It fills its width.
 */
function Illustration({ kind, label, className, ...options }: Options & { kind: Kind; /** What it shows, for screen readers; left out, it is decoration. */ label?: string; className?: string }) {
  const key = JSON.stringify(options)
  // Our own SVG text, drawn from numbers and the colours given: sized to its box, named or hidden.
  const svg = React.useMemo(
    () => illustrate(kind, options).replace(/^<svg([^>]*?)\sheight="[^"]*"/, "<svg$1").replace(/^<svg([^>]*?)\swidth="[^"]*"/, '<svg$1 width="100%"'),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [kind, key]
  )
  return <span data-slot="illustration" className={cn("block [&>svg]:block [&>svg]:h-auto", className)} {...(label ? { role: "img", "aria-label": label } : { "aria-hidden": true })} dangerouslySetInnerHTML={{ __html: svg }} />
}

export { Illustration }
