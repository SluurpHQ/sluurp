import * as React from "react"
import { CheckIcon, ChevronDownIcon, DicesIcon } from "lucide-react"
import { cn } from "cn"

import { Button } from "@/components/ui/button"
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu"
import { Select, SelectContent, SelectGroup, SelectItem, SelectLabel, SelectSeparator, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Tip } from "@/components/sluurp/tip"
import type { ShadcnTheme } from "@/lib/theme"
import { PALETTE_THEMES, randomTheme, SHADCN_THEMES, SLUURP_THEMES, shadcnTheme } from "@/lib/themes"
import { word } from "@/lib/words"

const Dot = ({ colour }: { colour: string }) => <span aria-hidden="true" className="size-3.5 shrink-0 rounded-full ring-1 ring-foreground/10" style={{ background: colour }} />

/** A theme by name: shadcn's, then those made from palettes, each with its colour, and a die for another. */
function ThemePicker({
  value = null,
  onValueChange,
  defaultLabel = word("reset"),
  id,
  "aria-label": ariaLabel = word("theme-choose"),
  className,
}: {
  /** The chosen theme's name; anything else is the default. */
  value?: string | null
  /** A theme's name, or null for the default. */
  onValueChange?: (name: string | null) => void
  defaultLabel?: string
  id?: string
  "aria-label"?: string
  className?: string
}) {
  const named = shadcnTheme(value)?.name ?? ""
  const shuffle = word("theme-shuffle")
  const option = (t: ShadcnTheme) => (
    <SelectItem key={t.name} value={t.name}>
      <Dot colour={(t.light.brand ?? t.light.primary)!} />
      {t.title}
    </SelectItem>
  )
  return (
    <div className={cn("flex min-w-0 items-center gap-1", className)}>
      <Select value={named} onValueChange={(v) => onValueChange?.((v as string) || null)}>
        <SelectTrigger id={id} aria-label={ariaLabel} className="min-w-0 flex-1">
          <SelectValue>
            {(v: string) => {
              const t = shadcnTheme(v)
              return (
                <span className="flex items-center gap-2">
                  <Dot colour={t?.light.brand ?? t?.light.primary ?? "var(--muted-foreground)"} />
                  {t?.title ?? defaultLabel}
                </span>
              )
            }}
          </SelectValue>
        </SelectTrigger>
        <SelectContent>
          <SelectItem value="">
            <Dot colour="var(--muted-foreground)" />
            {defaultLabel}
          </SelectItem>
          <SelectSeparator />
          <SelectGroup>
            <SelectLabel>Sluurp</SelectLabel>
            {SLUURP_THEMES.map(option)}
          </SelectGroup>
          <SelectSeparator />
          <SelectGroup>
            <SelectLabel>shadcn/ui</SelectLabel>
            {SHADCN_THEMES.map(option)}
          </SelectGroup>
          <SelectSeparator />
          <SelectGroup>
            <SelectLabel>{word("theme-from-palettes")}</SelectLabel>
            {PALETTE_THEMES.map(option)}
          </SelectGroup>
        </SelectContent>
      </Select>
      <Tip label={shuffle}>
        <Button variant="ghost" size="icon-sm" className="shrink-0" aria-label={shuffle} onClick={() => onValueChange?.(randomTheme(named || null))}>
          <DicesIcon />
        </Button>
      </Tip>
    </div>
  )
}

const same = (a: string[] | null, b: string[] | null) => JSON.stringify(a) === JSON.stringify(b)

function Strip({ palette, plain, className }: { palette: string[] | null; plain: string; className?: string }) {
  return palette ? (
    <span className={cn("flex h-5 overflow-hidden rounded-sm border", className)}>
      {palette.map((colour, i) => (
        <span key={i} className="flex-1" style={{ background: colour }} />
      ))}
    </span>
  ) : (
    <span className={cn("flex h-5 items-center rounded-sm bg-muted px-2 text-xs text-muted-foreground", className)}>{plain}</span>
  )
}

/** Colours to choose from: the plain choice first (what stands behind, "the school's own"), then the palettes, each as it is. */
function PalettePicker({
  value,
  onValueChange,
  plain,
  offered,
  label = "Colours",
  optionLabel = (n) => `Colours ${n}`,
}: {
  value: string[] | null
  onValueChange: (palette: string[] | null) => void
  plain: string
  offered: string[][]
  label?: string
  optionLabel?: (n: number) => string
}) {
  return (
    <DropdownMenu>
      <DropdownMenuTrigger render={<Button type="button" variant="outline" className="w-full justify-between gap-2 px-2 font-normal" aria-label={label} />}>
        <Strip palette={value} plain={plain} className="w-44" />
        <ChevronDownIcon className="text-muted-foreground" />
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="w-64">
        {[null, ...offered].map((palette, i) => (
          <DropdownMenuItem key={i} aria-label={palette ? optionLabel(i) : plain} onClick={() => onValueChange(palette)}>
            <Strip palette={palette} plain={plain} className="w-40" />
            {same(value, palette) && <CheckIcon className="ml-auto" />}
          </DropdownMenuItem>
        ))}
      </DropdownMenuContent>
    </DropdownMenu>
  )
}

export { ThemePicker, PalettePicker }
