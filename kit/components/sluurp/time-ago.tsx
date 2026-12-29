import * as React from "react"
import { cn } from "cn"
import { pageLanguage } from "@/lib/locale"

const lang = () => pageLanguage() ?? "en"

/** `time` said from `now` in the page's language, short: "3 min. ago", "in 2 days", "yesterday". */
export function ago(time: string | number | Date, now = Date.now(), language = lang()): string {
  const at = time instanceof Date ? time.getTime() : typeof time === "number" ? time : Date.parse(time)
  if (!Number.isFinite(at)) return ""
  const format = new Intl.RelativeTimeFormat(language, { numeric: "auto", style: "short" })
  const steps: [number, Intl.RelativeTimeFormatUnit][] = [
    [60, "second"],
    [60, "minute"],
    [24, "hour"],
    [7, "day"],
    [4.35, "week"],
    [12, "month"],
    [Infinity, "year"],
  ]
  let value = (at - now) / 1000
  for (const [size, unit] of steps) {
    if (Math.abs(value) < size) return format.format(Math.round(value), unit)
    value /= size
  }
  return ""
}

// One clock for every TimeAgo on the page, ticking each minute while any is shown.
const minute = (() => {
  let now = Date.now()
  const listeners = new Set<() => void>()
  let timer: ReturnType<typeof setInterval> | undefined
  return {
    get: () => now,
    subscribe(changed: () => void) {
      listeners.add(changed)
      timer ??= setInterval(() => {
        now = Date.now()
        listeners.forEach((l) => l())
      }, 60_000)
      return () => {
        listeners.delete(changed)
        if (!listeners.size) timer = (clearInterval(timer), undefined)
      }
    },
  }
})()

/** A time said from now ("5 min. ago"), said again each minute, the full date on hover. */
function TimeAgo({ time, className, ...props }: Omit<React.ComponentProps<"time">, "dateTime"> & { time: string | number | Date }) {
  const now = React.useSyncExternalStore(minute.subscribe, minute.get, minute.get)
  const at = time instanceof Date ? time : new Date(time)
  const valid = Number.isFinite(at.getTime())
  return (
    <time
      data-slot="time-ago"
      className={cn("tabular-nums", className)}
      dateTime={valid ? at.toISOString() : undefined}
      title={valid ? at.toLocaleString(lang(), { dateStyle: "full", timeStyle: "short" }) : undefined}
      suppressHydrationWarning
      {...props}
    >
      {ago(time, now)}
    </time>
  )
}

export { TimeAgo }
