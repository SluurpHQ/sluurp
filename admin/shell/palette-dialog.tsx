/**
 * The palette's dialog: everywhere the admin can go, found by typing: every screen, every collection and its settings,
 * a new collection, and records whose words match, asked of each collection a moment after typing stops.
 */
import * as React from "react"
import { useSignal } from "@sluurp/react"
import { DatabaseIcon, FileTextIcon, PlusIcon, SettingsIcon } from "lucide-react"

import { Command, CommandDialog, CommandEmpty, CommandGroup, CommandInput, CommandItem, CommandList } from "@/components/ui/command"
import { api, collections } from "../session"
import { labelOf, type Row } from "../data"
import { go } from "../route"
import { PLATFORM } from "../screens"
import { tr } from "../i18n"

const TEXTUAL = ["text", "email", "url", "editor"]

/** The palette's dialog, open or closed: loaded the first time it opens (see palette.tsx). */
export function PaletteDialog({ open, setOpen, onNewCollection }: { open: boolean; setOpen: (open: boolean) => void; onNewCollection: () => void }) {
  const [query, setQuery] = React.useState("")
  const [found, setFound] = React.useState<{ collection: string; row: Row }[]>([])
  const [all] = useSignal(collections)

  // Records: each collection asked for its first three whose words hold the term, once typing pauses; an older
  // answer is dropped when a newer question is out.
  React.useEffect(() => {
    const term = query.trim()
    if (term.length < 2) return setFound([])
    let current = true
    const soon = setTimeout(async () => {
      const quoted = JSON.stringify(term)
      const got = await Promise.all(
        all
          .filter((c) => !c.name.startsWith("_") && c.type !== "view")
          .map(async (c) => {
            const fields = [...(c.fields ?? c.schema ?? []).filter((f: { type: string }) => TEXTUAL.includes(f.type)).map((f: { name: string }) => f.name), ...(c.type === "auth" ? ["email"] : [])]
            if (!fields.length) return []
            try {
              const { items } = await api().send(`/collections/${c.name}/records`, { query: { perPage: 3, filter: fields.map((f: string) => `${f} ~ ${quoted}`).join(" || ") } })
              return items.map((row: Row) => ({ collection: c.name, row }))
            } catch {
              return []
            }
          }),
      )
      if (current) setFound(got.flat())
    }, 180)
    return () => {
      current = false
      clearTimeout(soon)
    }
  }, [query, all])

  const pick = (then: () => void) => () => {
    setOpen(false)
    setQuery("")
    then()
  }
  const shown = all.filter((c) => !c.name.startsWith("_"))

  return (
    <CommandDialog open={open} onOpenChange={setOpen} title={tr("Search")} description={tr("Search screens, collections and records")}>
      {/* Every word typed, in any order: "classes settings" finds the settings of classes. */}
      <Command filter={(value, search) => (search.toLowerCase().split(/\s+/).filter(Boolean).every((w) => value.toLowerCase().includes(w)) ? 1 : 0)}>
      <CommandInput placeholder={tr("Search screens, collections and records…")} value={query} onValueChange={setQuery} />
      <CommandList>
        <CommandEmpty>{tr("Nothing found.")}</CommandEmpty>
        <CommandGroup heading={tr("Screens")}>
          {PLATFORM.map((s) => (
            <CommandItem key={s.id} value={`screen ${s.label()}`} onSelect={pick(() => go(s.id))}>
              <s.icon />
              {s.label()}
            </CommandItem>
          ))}
        </CommandGroup>
        <CommandGroup heading={tr("Collections")}>
          {shown.map((c) => (
            <CommandItem key={c.name} value={`collection ${c.name}`} onSelect={pick(() => go("collections", c.name))}>
              <DatabaseIcon />
              {c.name}
            </CommandItem>
          ))}
          {shown.map((c) => (
            <CommandItem key={`${c.name}-settings`} value={`settings ${c.name} fields schema`} onSelect={pick(() => go("collections", c.name, "settings"))}>
              <SettingsIcon />
              {`${c.name} › ${tr("Settings")}`}
            </CommandItem>
          ))}
        </CommandGroup>
        <CommandGroup heading={tr("Make")}>
          <CommandItem value="new collection" onSelect={pick(onNewCollection)}>
            <PlusIcon />
            {tr("New collection")}
          </CommandItem>
        </CommandGroup>
        {found.length > 0 && (
          <CommandGroup heading={tr("Records")}>
            {found.map(({ collection, row }) => (
              // Found by the server: always kept, whatever the words matched here.
              <CommandItem key={`${collection}:${row.id}`} value={`record ${collection} ${row.id} ${query}`} onSelect={pick(() => go("collections", collection, row.id))}>
                <FileTextIcon />
                <span className="truncate">{labelOf(collection, row) || row.email || row.id}</span>
                <span className="ml-auto shrink-0 text-xs text-muted-foreground">{collection}</span>
              </CommandItem>
            ))}
          </CommandGroup>
        )}
      </CommandList>
      </Command>
    </CommandDialog>
  )
}
