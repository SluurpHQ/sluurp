import * as React from "react"
import { cn } from "cn"

/** A link shown as a card: its site, title, description and picture (beside the words from `sm` up). */
function LinkCard({
  href,
  site,
  title,
  description,
  image,
  className,
  ...props
}: Omit<React.ComponentProps<"a">, "title"> & { href: string; site?: string | null; title: React.ReactNode; description?: React.ReactNode; image?: string | null }) {
  let host = href
  try {
    host = new URL(href).hostname
  } catch {}
  return (
    <a
      data-slot="link-card"
      href={href}
      target="_blank"
      rel="noopener noreferrer nofollow"
      className={cn("@container flex overflow-hidden rounded-lg border transition-colors hover:bg-accent/40", className)}
      {...props}
    >
      {image && <img src={image} alt="" loading="lazy" className="hidden w-32 shrink-0 object-cover outline -outline-offset-1 outline-black/8 @sm:block dark:outline-white/8" />}
      <span className="grid min-w-0 gap-0.5 p-3">
        <span className="truncate text-xs text-muted-foreground">{site || host}</span>
        <span className="line-clamp-2 text-sm font-medium">{title}</span>
        {description && <span className="line-clamp-2 text-xs text-muted-foreground">{description}</span>}
      </span>
    </a>
  )
}

export { LinkCard }
