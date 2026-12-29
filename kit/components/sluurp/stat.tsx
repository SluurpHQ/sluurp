import * as React from "react"
import { cn } from "cn"

import { Badge } from "@/components/ui/badge"
import { Card } from "@/components/ui/card"

/** A number and what it is, with how it changed: green when up, red when down (read from `change` unless `trend`). */
function Stat({
  label,
  value,
  change,
  trend,
  since,
  className,
  ...props
}: React.ComponentProps<"div"> & { label?: React.ReactNode; value?: React.ReactNode; change?: React.ReactNode; trend?: "up" | "down" | "flat"; since?: React.ReactNode }) {
  const said = typeof change === "string" ? change.trim() : ""
  const way = trend ?? (said.startsWith("-") ? "down" : said.startsWith("+") ? "up" : "flat")
  return (
    <Card data-slot="stat" className={cn("gap-2 px-5", className)} {...props}>
      <p className="text-sm text-muted-foreground">{label}</p>
      <p className="text-3xl/none font-semibold tracking-tight tabular-nums">{value}</p>
      {change !== undefined && (
        <p className="flex flex-wrap items-center gap-1.5 text-xs">
          <Badge
            variant={way === "down" ? "destructive" : "secondary"}
            className={cn("tabular-nums", way === "up" && "bg-emerald-500/10 text-emerald-700 dark:text-emerald-400")}
          >
            {change}
          </Badge>
          {since && <span className="text-muted-foreground">{since}</span>}
        </p>
      )}
    </Card>
  )
}

/** Stats side by side, as many to a row as fit. */
function StatGroup({ className, ...props }: React.ComponentProps<"div">) {
  return <div data-slot="stat-group" className={cn("grid grid-cols-[repeat(auto-fit,minmax(min(100%,12rem),1fr))] gap-4", className)} {...props} />
}

export { Stat, StatGroup }
