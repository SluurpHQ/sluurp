import * as React from "react"
import { cn } from "cn"

import { Breadcrumb, BreadcrumbItem, BreadcrumbLink, BreadcrumbList, BreadcrumbPage, BreadcrumbSeparator } from "@/components/ui/breadcrumb"
import { DotsSeparator } from "@/components/sluurp/dots-separator"
import { bandStyle } from "@/lib/band"

type Crumb = { label: React.ReactNode; href?: string }

/**
 * An app's bar over its page: `start` (a sidebar's trigger) and a rule after it, where you are, then `tools` and
 * `end`. Given a `tint`, a band of that colour with words made to read on it.
 */
function AppHeader({
  crumbs = [],
  tint,
  start,
  tools,
  end,
  className,
  style,
  ...props
}: React.ComponentProps<"header"> & {
  crumbs?: Crumb[]
  tint?: [number, number, number] | string | null
  start?: React.ReactNode
  tools?: React.ReactNode
  end?: React.ReactNode
}) {
  return (
    <header
      data-slot="app-header"
      className={cn(
        "sticky top-0 z-10 flex h-[calc(3.5rem+env(safe-area-inset-top))] shrink-0 items-center gap-2 border-b bg-[var(--band,var(--background))] px-3 pt-[env(safe-area-inset-top)] text-foreground md:px-4",
        className,
      )}
      style={{ ...bandStyle(tint), ...style }}
      {...props}
    >
      {start}
      {start && <DotsSeparator className="mr-1" />}
      <Breadcrumb className="min-w-0 flex-1">
        <BreadcrumbList className="flex-nowrap">
          {crumbs.map((crumb, i) => {
            const last = i === crumbs.length - 1
            return (
              <React.Fragment key={i}>
                <BreadcrumbItem className={cn("min-w-0", !last && "hidden md:inline-flex")}>
                  {last || !crumb.href ? <BreadcrumbPage className="truncate">{crumb.label}</BreadcrumbPage> : <BreadcrumbLink href={crumb.href}>{crumb.label}</BreadcrumbLink>}
                </BreadcrumbItem>
                {!last && <BreadcrumbSeparator className="hidden md:block" />}
              </React.Fragment>
            )
          })}
        </BreadcrumbList>
      </Breadcrumb>
      {tools && <div className="flex shrink-0 items-center gap-2">{tools}</div>}
      {end}
    </header>
  )
}

export { AppHeader, type Crumb }
