import * as React from "react"
import { ChevronLeftIcon, ChevronRightIcon } from "lucide-react"
import { cn } from "cn"

import { Button } from "@/components/ui/button"
import { pageLanguage } from "@/lib/locale"

/** `month` (`YYYY-MM`) moved by `by` months: `2026-01` back one is `2025-12`. */
export function moveMonth(month: string, by: number) {
  const [y, m] = month.split("-").map(Number)
  const d = new Date(y!, m! - 1 + by, 1)
  return `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}`
}

const thisMonth = () => {
  const now = new Date()
  return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}`
}

/** A month, `YYYY-MM`, between buttons to the one before and after, named in the page's language. */
function MonthSwitcher({
  value,
  defaultValue,
  onValueChange,
  locale,
  previousLabel = "Previous month",
  nextLabel = "Next month",
  className,
  ...props
}: Omit<React.ComponentProps<"div">, "defaultValue"> & {
  value?: string
  defaultValue?: string
  onValueChange?: (month: string) => void
  locale?: string
  previousLabel?: string
  nextLabel?: string
}) {
  const [own, setOwn] = React.useState(defaultValue ?? thisMonth)
  const month = value ?? own
  const [y, m] = month.split("-").map(Number)
  const lang = locale ?? pageLanguage() ?? "en"
  const name = new Intl.DateTimeFormat(lang, { month: "long", year: "numeric" }).format(new Date(y!, m! - 1, 1))
  const go = (by: number) => {
    const next = moveMonth(month, by)
    if (value === undefined) setOwn(next)
    onValueChange?.(next)
  }
  return (
    <div data-slot="month-switcher" className={cn("inline-flex h-8 items-center rounded-lg border border-input", className)} {...props}>
      <Button variant="ghost" size="icon-sm" className="rounded-r-none" aria-label={previousLabel} onClick={() => go(-1)}>
        <ChevronLeftIcon />
      </Button>
      <span className="min-w-32 px-1 text-center text-sm font-medium capitalize tabular-nums" aria-live="polite">
        {name}
      </span>
      <Button variant="ghost" size="icon-sm" className="rounded-l-none" aria-label={nextLabel} onClick={() => go(1)}>
        <ChevronRightIcon />
      </Button>
    </div>
  )
}

export { MonthSwitcher }
