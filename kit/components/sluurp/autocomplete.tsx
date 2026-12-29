import * as React from "react"
import { Autocomplete as AutocompletePrimitive } from "@base-ui/react/autocomplete"
import { ChevronDownIcon } from "lucide-react"
import { cn } from "cn"

import { InputGroup, InputGroupAddon, InputGroupButton, InputGroupInput } from "@/components/ui/input-group"
import { useControllable } from "@/hooks/use-controllable"

/**
 * Free text with suggestions under it: those like what is typed (or what `suggestions` gives for it), every one from
 * the chevron. A mark before each (`markOf`, a swatch) and a quieter note after (`noteOf`, where it is from).
 */
function Autocomplete({
  value,
  defaultValue = "",
  onValueChange,
  suggestions = [],
  markOf,
  noteOf,
  placeholder,
  id,
  className,
  "aria-label": ariaLabel,
}: {
  value?: string
  defaultValue?: string
  onValueChange?: (value: string) => void
  suggestions?: string[] | ((typed: string) => string[])
  markOf?: (suggestion: string) => React.ReactNode
  noteOf?: (suggestion: string) => React.ReactNode
  placeholder?: string
  id?: string
  className?: string
  "aria-label"?: string
}) {
  const [text, setText] = useControllable(value, defaultValue, onValueChange)
  const computed = typeof suggestions === "function"
  const items = (computed ? suggestions(text.trim().toLowerCase()) : suggestions).slice(0, 50)
  return (
    <AutocompletePrimitive.Root items={items} value={text} onValueChange={(v) => setText(v)} filter={computed ? null : undefined} openOnInputClick>
      <InputGroup className={className}>
        <AutocompletePrimitive.Input id={id} aria-label={ariaLabel} placeholder={placeholder} render={<InputGroupInput />} />
        {items.length > 0 && (
          <InputGroupAddon align="inline-end">
            <InputGroupButton size="icon-xs" variant="ghost" aria-label={placeholder || "Suggestions"} render={<AutocompletePrimitive.Trigger />}>
              <ChevronDownIcon className="text-muted-foreground" />
            </InputGroupButton>
          </InputGroupAddon>
        )}
      </InputGroup>
      <AutocompletePrimitive.Portal>
        <AutocompletePrimitive.Positioner sideOffset={6} align="start" className="isolate z-50">
          <AutocompletePrimitive.Popup
            data-slot="autocomplete-content"
            className="max-h-(--available-height) w-(--anchor-width) max-w-(--available-width) origin-(--transform-origin) overflow-hidden rounded-lg bg-popover text-popover-foreground shadow-md ring-1 ring-foreground/10 duration-100 data-empty:hidden data-open:animate-in data-open:fade-in-0 data-open:zoom-in-95 data-closed:animate-out data-closed:fade-out-0 data-closed:zoom-out-95"
          >
            <AutocompletePrimitive.List className="max-h-64 scroll-py-1 overflow-y-auto overscroll-contain p-1">
              {(item: string) => (
                <AutocompletePrimitive.Item
                  key={item}
                  value={item}
                  className="flex h-7 cursor-default items-center gap-2 rounded-md px-1.5 font-mono text-xs outline-hidden select-none data-highlighted:bg-accent data-highlighted:text-accent-foreground"
                >
                  {markOf?.(item)}
                  <span className="truncate">{item}</span>
                  {noteOf && <span className="ml-auto shrink-0 pl-2 font-sans text-muted-foreground">{noteOf(item)}</span>}
                </AutocompletePrimitive.Item>
              )}
            </AutocompletePrimitive.List>
          </AutocompletePrimitive.Popup>
        </AutocompletePrimitive.Positioner>
      </AutocompletePrimitive.Portal>
    </AutocompletePrimitive.Root>
  )
}

export { Autocomplete }
