import * as React from "react"
import { ChevronDownIcon, ChevronUpIcon } from "lucide-react"
import { cn } from "cn"

import { useControllable } from "@/hooks/use-controllable"

const tidy = (n: number) => Math.round(n * 1e4) / 1e4

/**
 * A number, typed or stepped: the arrows beside it, ↑ ↓ (Shift for ten), or the wheel while it has focus. Kept
 * between `min` and `max`. `NaN` is no number yet: the field shows `placeholder`, and a step starts from it.
 */
function NumberInput({
  value,
  defaultValue = 0,
  onValueChange,
  min,
  max,
  step = 1,
  placeholder,
  className,
  ...props
}: Omit<React.ComponentProps<"input">, "value" | "defaultValue" | "min" | "max" | "step"> & {
  value?: number
  defaultValue?: number
  onValueChange?: (value: number) => void
  min?: number
  max?: number
  step?: number
}) {
  const [current, setCurrent] = useControllable(value, defaultValue, onValueChange)
  const input = React.useRef<HTMLInputElement>(null)
  const commit = (n: number) => Number.isFinite(n) && setCurrent(tidy(Math.min(max ?? Infinity, Math.max(min ?? -Infinity, n))))
  const by = (k: number) => commit((Number.isFinite(current) ? current : parseFloat(placeholder ?? "") || 0) + k * step)
  const by$ = React.useRef(by)
  by$.current = by
  React.useEffect(() => {
    const el = input.current!
    // The wheel steps it while it has focus; elsewhere the page scrolls.
    const wheel = (e: WheelEvent) => {
      if (document.activeElement !== el) return
      e.preventDefault()
      by$.current(e.deltaY < 0 ? 1 : -1)
    }
    el.addEventListener("wheel", wheel, { passive: false })
    return () => el.removeEventListener("wheel", wheel)
  }, [])
  const arrow = (up: boolean) => (
    <button
      type="button"
      tabIndex={-1}
      aria-label={up ? "Increase" : "Decrease"}
      className="flex w-6 flex-1 items-center justify-center text-muted-foreground hover:bg-accent hover:text-foreground"
      onPointerDown={(e) => e.preventDefault()}
      onClick={() => by(up ? 1 : -1)}
    >
      {up ? <ChevronUpIcon className="size-3" /> : <ChevronDownIcon className="size-3" />}
    </button>
  )
  return (
    <div data-slot="number-input" className={cn("relative flex h-8 w-full min-w-0", className)}>
      <input
        ref={input}
        type="text"
        inputMode="decimal"
        placeholder={placeholder}
        value={Number.isFinite(current) ? String(tidy(current)) : ""}
        className="h-full w-full min-w-0 rounded-lg border border-input bg-transparent py-1 pr-7 pl-2.5 text-base tabular-nums transition-colors outline-none focus-visible:border-ring focus-visible:ring-3 focus-visible:ring-ring/50 md:text-sm dark:bg-input/30"
        onChange={(e) => {
          const text = e.target.value.trim()
          if (text === "" && placeholder !== undefined) setCurrent(NaN)
          else if (text !== "" && text !== "-") commit(Number(text))
        }}
        onKeyDown={(e) => {
          if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return
          e.preventDefault()
          by((e.key === "ArrowUp" ? 1 : -1) * (e.shiftKey ? 10 : 1))
        }}
        {...props}
      />
      <span className="absolute inset-y-px right-px flex flex-col overflow-hidden rounded-r-[calc(var(--radius-lg)-1px)] border-l border-input">
        {arrow(true)}
        <span className="border-t border-input" />
        {arrow(false)}
      </span>
    </div>
  )
}

export { NumberInput }
