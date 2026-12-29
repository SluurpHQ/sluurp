import * as React from "react"
import { cn } from "cn"

import { Input } from "@/components/ui/input"

/** One thing that may come next: shown as `text`, put in as `insert` (or `text`), with a quieter `hint`. */
export type Suggestion = { text: string; hint?: string; insert?: string }
/** What may come next from the text before the caret, and where the words it replaces begin. */
export type Suggest = (before: string) => { from: number; items: Suggestion[] }

/**
 * An input that says what may come next where the caret is — a filter's field, its operator, a value — from what is
 * typed before it (`suggest`). It opens on focus, a click, typing, or Ctrl+Space; arrows move through it, Enter or Tab
 * takes one, Escape puts it away. Monospaced and small: what is typed here is code.
 */
function CompleteInput({
  value,
  onValueChange,
  suggest,
  onEnter,
  spacing = true,
  className,
  ...props
}: Omit<React.ComponentProps<"input">, "value" | "onChange"> & {
  value: string
  onValueChange: (value: string) => void
  suggest: Suggest
  /** Enter with nothing to take: run what is typed. */
  onEnter?: () => void
  /** A space after what is taken: words of a filter, yes; a field's name, no. */
  spacing?: boolean
}) {
  const input = React.useRef<HTMLInputElement>(null)
  const [open, setOpen] = React.useState<ReturnType<Suggest> | null>(null)
  const [at, setAt] = React.useState(0)
  const list = React.useId()

  const look = () => {
    const el = input.current
    if (!el) return
    const found = suggest(el.value.slice(0, el.selectionStart ?? el.value.length))
    setOpen(found.items.length ? found : null)
    setAt(0)
  }
  const take = (s: Suggestion) => {
    const el = input.current
    if (!el || !open) return
    const caret = el.selectionStart ?? el.value.length
    const text = s.insert ?? s.text
    // The caret goes inside an empty string's quotes, or after the word and a space; none after an opening bracket or
    // a relation's name, where what follows is typed straight on.
    const back = text.endsWith('("")') ? 2 : text.endsWith('""') ? 1 : 0
    const space = spacing && !back && !/[.(]$/.test(text) && !(s.insert && !s.insert.endsWith('"')) ? " " : ""
    const next = el.value.slice(0, open.from) + text + space + el.value.slice(caret)
    const pos = open.from + text.length + space.length - back
    onValueChange(next)
    setOpen(null)
    requestAnimationFrame(() => {
      el.setSelectionRange(pos, pos)
      look()
    })
  }

  return (
    <div className="relative min-w-0 flex-1" onBlur={(e) => !e.currentTarget.contains(e.relatedTarget as Node | null) && setOpen(null)}>
      <Input
        ref={input}
        value={value}
        autoComplete="off"
        spellCheck={false}
        role="combobox"
        aria-autocomplete="list"
        aria-expanded={!!open}
        aria-controls={list}
        className={cn("font-mono text-xs md:text-xs", className)}
        {...props}
        onChange={(e) => {
          onValueChange(e.target.value)
          requestAnimationFrame(look)
        }}
        onFocus={look}
        onClick={look}
        onKeyDown={(e) => {
          if (e.key === " " && e.ctrlKey) {
            e.preventDefault()
            look()
          } else if (open && (e.key === "ArrowDown" || e.key === "ArrowUp")) {
            e.preventDefault()
            setAt((a) => (a + (e.key === "ArrowDown" ? 1 : open.items.length - 1)) % open.items.length)
          } else if (open && (e.key === "Enter" || e.key === "Tab")) {
            e.preventDefault()
            take(open.items[at]!)
          } else if (open && e.key === "Escape") {
            e.preventDefault()
            setOpen(null)
          } else if (e.key === "Enter") onEnter?.()
        }}
      />
      {open && (
        <div id={list} role="listbox" className="absolute top-full left-0 z-50 mt-1 max-h-64 w-full min-w-56 overflow-y-auto rounded-md border bg-popover p-1 text-popover-foreground shadow-md">
          {open.items.slice(0, 50).map((s, i) => (
            <div
              key={`${s.text}:${i}`}
              role="option"
              aria-selected={i === at}
              className={cn("flex items-center gap-2 rounded-sm px-2 py-1 font-mono text-xs", i === at && "bg-accent text-accent-foreground")}
              onMouseDown={(e) => {
                e.preventDefault()
                take(s)
              }}
              onMouseMove={() => setAt(i)}
            >
              <span className="truncate">{s.text}</span>
              {s.hint && <span className="ml-auto shrink-0 pl-2 font-sans text-[11px] text-muted-foreground">{s.hint}</span>}
            </div>
          ))}
        </div>
      )}
    </div>
  )
}

export { CompleteInput }
