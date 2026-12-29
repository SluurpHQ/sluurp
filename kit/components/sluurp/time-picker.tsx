import * as React from "react"
import { ClockIcon } from "lucide-react"
import { cn } from "cn"

import { Button } from "@/components/ui/button"
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover"
import { useControllable } from "@/hooks/use-controllable"
import { word } from "@/lib/words"

const pad = (n: number) => String(n).padStart(2, "0")

/**
 * A time of day, `HH:MM` (24-hour), picked from columns of hours and minutes (every `step` minutes) that open from a
 * button showing it as the page's language writes times: with AM and PM where that is the custom.
 */
function TimePicker({
  value,
  defaultValue = "",
  onValueChange,
  step = 5,
  placeholder = word("pick-time"),
  locale,
  align = "start",
  id,
  className,
}: {
  value?: string
  defaultValue?: string
  onValueChange?: (time: string) => void
  step?: number
  placeholder?: string
  locale?: string
  align?: "start" | "center" | "end"
  id?: string
  className?: string
}) {
  const [time, setTime] = useControllable(value, defaultValue, onValueChange)
  const [open, setOpen] = React.useState(false)
  const [h, m] = time.split(":").map(Number)
  const at = Number.isFinite(h) && Number.isFinite(m) ? { h: h!, m: m! } : null
  const twelve = new Intl.DateTimeFormat(locale, { hour: "numeric" }).resolvedOptions().hourCycle?.startsWith("h1") ?? false
  const pm = (at?.h ?? 0) >= 12
  const set = (hour: number, minute: number) => setTime(`${pad(hour)}:${pad(minute)}`)
  const hours = twelve ? [12, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11] : Array.from({ length: 24 }, (_, i) => i)
  const minutes = Array.from({ length: Math.ceil(60 / step) }, (_, i) => i * step)
  const hourOf = (shown: number) => (twelve ? (shown % 12) + (pm ? 12 : 0) : shown)
  const period = (hour: number) => new Intl.DateTimeFormat(locale, { hour: "numeric" }).formatToParts(new Date(2000, 0, 1, hour)).find((p) => p.type === "dayPeriod")?.value
  // The chosen ones scrolled to the middle of their columns as it opens.
  const panel = React.useRef<HTMLDivElement>(null)
  React.useEffect(() => {
    if (!open) return
    requestAnimationFrame(() =>
      panel.current?.querySelectorAll<HTMLElement>("[aria-selected=true]").forEach((el) => {
        const column = el.parentElement!
        column.scrollTop = el.offsetTop - column.clientHeight / 2 + el.clientHeight / 2
      }),
    )
  }, [open])
  const cell = (text: string, on: boolean, pick: () => void) => (
    <button
      key={text}
      type="button"
      role="option"
      aria-selected={on}
      className={cn(
        "flex h-8 w-full shrink-0 items-center justify-center rounded-md text-sm tabular-nums transition-colors",
        on ? "bg-primary font-medium text-primary-foreground" : "hover:bg-accent hover:text-accent-foreground",
      )}
      onClick={pick}
    >
      {text}
    </button>
  )
  const column = (name: string, children: React.ReactNode) => (
    <div role="listbox" aria-label={name} className="flex h-56 w-14 flex-col gap-0.5 overflow-y-auto overscroll-contain p-1 [scrollbar-width:none]">
      {children}
    </div>
  )
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <PopoverTrigger
        render={<Button id={id} variant="outline" className={cn("w-36 max-w-full min-w-0 justify-start text-left font-normal tabular-nums", !at && "text-muted-foreground", className)} />}
      >
        <ClockIcon />
        <span className="truncate">{at ? new Intl.DateTimeFormat(locale, { hour: "numeric", minute: "2-digit" }).format(new Date(2000, 0, 1, at.h, at.m)) : placeholder}</span>
      </PopoverTrigger>
      <PopoverContent className="w-auto p-0" align={align}>
        <div ref={panel} className="flex divide-x">
          {column(
            word("hour"),
            hours.map((shown) => cell(twelve ? String(shown) : pad(shown), !!at && at.h === hourOf(shown), () => set(hourOf(shown), at?.m ?? 0))),
          )}
          {column(
            word("minute"),
            minutes.map((minute) =>
              cell(pad(minute), at?.m === minute, () => {
                set(at?.h ?? 9, minute)
              }),
            ),
          )}
          {twelve &&
            column("AM/PM", [
              cell(period(9) ?? "AM", !!at && !pm, () => set((at?.h ?? 9) % 12, at?.m ?? 0)),
              cell(period(15) ?? "PM", !!at && pm, () => set(((at?.h ?? 9) % 12) + 12, at?.m ?? 0)),
            ])}
        </div>
      </PopoverContent>
    </Popover>
  )
}

export { TimePicker }
