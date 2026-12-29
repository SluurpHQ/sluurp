/**
 * Media: the project's library of pictures and files, for content to use. Each is a row in the managed `_media`
 * collection (its file, its words for those who cannot see it, a caption, a folder), readable by anyone. Dropped on
 * the page or chosen with Upload; opened to describe, copy its address, or delete.
 */
import * as React from "react"
import { CopyIcon, PlusIcon, SearchIcon, Trash2Icon } from "lucide-react"
import { cn } from "cn"

import { Button } from "@/components/ui/button"
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty"
import { Field, FieldDescription, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { Sheet, SheetContent, SheetFooter, SheetHeader, SheetTitle } from "@/components/ui/sheet"
import { Textarea } from "@/components/ui/textarea"
import { Tip } from "@/components/sluurp/tip"
import { api, complain, notify } from "../session"
import { HeaderSlot } from "../header-slot"
import { ask } from "../shell/ask"
import { Page } from "./parts"
import { tr } from "../i18n"

export type Media = { id: string; file?: string; alt?: string; caption?: string; folder?: string; created_at?: string }

const MEDIA = "_media"
const IMAGE = /\.(png|jpe?g|gif|webp|avif|svg)$/i
const lib = () => api().collection<Media>(MEDIA)

/** Where a file is, for a site: anyone may read it. */
export const mediaUrl = (m: Media) => `/api/files/${MEDIA}/${m.id}/file`

/** What a search asks the server for: the words in any of the file's texts. */
const searching = (q: string) => {
  const words = JSON.stringify(q.trim())
  return q.trim() ? ["file", "alt", "caption", "folder"].map((f) => `${f} ~ ${words}`).join(" || ") : undefined
}

export function MediaScreen() {
  const [items, setItems] = React.useState<Media[] | null>(null)
  const [search, setSearch] = React.useState("")
  const [busy, setBusy] = React.useState(0)
  const [open, setOpen] = React.useState<Media | null>(null)
  const [dropping, setDropping] = React.useState(false)

  React.useEffect(() => {
    const soon = setTimeout(async () => {
      try {
        const filter = searching(search)
        setItems(await lib().listAll(filter ? { sort: "-created_at", filter } : { sort: "-created_at" }))
      } catch (e) {
        complain(e)
      }
    }, search ? 250 : 0)
    return () => clearTimeout(soon)
  }, [search])

  const upload = async (files: FileList | File[] | null | undefined) => {
    const list = [...(files ?? [])]
    setBusy((n) => n + list.length)
    for (const file of list) {
      try {
        const alt = file.name.replace(/\.[^.]+$/, "").replace(/[-_]+/g, " ")
        const saved = await lib().createWithFile({ alt }, "file", file)
        setItems((all) => [saved as Media, ...(all ?? [])])
      } catch (e) {
        complain(e)
      } finally {
        setBusy((n) => n - 1)
      }
    }
  }
  const choose = () => {
    const input = document.createElement("input")
    input.type = "file"
    input.multiple = true
    input.onchange = () => upload(input.files)
    input.click()
  }

  return (
    <Page
      className={cn(dropping && "outline-2 -outline-offset-4 outline-primary outline-dashed")}
      onDragOver={(e) => {
        if (!e.dataTransfer.types.includes("Files")) return
        e.preventDefault()
        setDropping(true)
      }}
      onDragLeave={(e) => e.currentTarget === e.target && setDropping(false)}
      onDrop={(e) => {
        e.preventDefault()
        setDropping(false)
        void upload(e.dataTransfer.files)
      }}
    >
      {/* The search and Upload in the header bar, as the first admin had them. */}
      <HeaderSlot>
        <div className="relative w-36 min-w-0 sm:w-48">
          <SearchIcon className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground" />
          <Input type="search" className="h-8 pl-8" placeholder={tr("Search")} aria-label={tr("Search media")} value={search} onChange={(e) => setSearch(e.target.value)} />
        </div>
        <Button size="sm" onClick={choose}>
          <PlusIcon data-icon="inline-start" />
          {busy ? tr("Uploading {0}…", busy) : tr("Upload")}
        </Button>
      </HeaderSlot>
      {items === null ? null : !items.length ? (
        <Empty className="flex-1">
          <EmptyHeader>
            <EmptyTitle>{search.trim() ? tr("Nothing matches") : tr("No files yet")}</EmptyTitle>
            <EmptyDescription>{search.trim() ? tr("No file's name or words match {0}.", search.trim()) : tr("Drop pictures here, or choose them with Upload. Content then picks them from here.")}</EmptyDescription>
          </EmptyHeader>
        </Empty>
      ) : (
        <div className="grid grid-cols-[repeat(auto-fill,minmax(8.5rem,1fr))] gap-2">
          {items.map((m) => (
            <button key={m.id} type="button" className="grid min-w-0 gap-1.5 rounded-lg p-1 text-left hover:bg-accent focus-visible:outline-2" onClick={() => setOpen(m)}>
              <Thumb m={m} />
              <span className="truncate text-xs">{m.alt || m.file}</span>
              {!m.alt && <span className="text-[11px] text-amber-700 dark:text-amber-400">{tr("No description")}</span>}
            </button>
          ))}
        </div>
      )}
      {open && (
        <MediaSheet
          m={open}
          onClose={() => setOpen(null)}
          onSaved={(saved) => setItems((all) => all?.map((x) => (x.id === saved.id ? { ...x, ...saved } : x)) ?? null)}
          onDeleted={(id) => setItems((all) => all?.filter((x) => x.id !== id) ?? null)}
        />
      )}
    </Page>
  )
}

/** A thumbnail, fetched as the signed-in admin (the project may not be the default one). */
function Thumb({ m, size = 320 }: { m: Media; size?: number }) {
  const [src, setSrc] = React.useState("")
  React.useEffect(() => {
    if (!m.file || !IMAGE.test(m.file)) return
    let gone = false
    lib()
      .fileObjectUrl(m.id, "file", /\.svg$/i.test(m.file) ? {} : { w: size, h: size, fit: "cover" })
      .then((url) => !gone && setSrc(url), () => {})
    return () => void (gone = true)
  }, [m.id, m.file, size])
  return (
    <div className="grid aspect-square w-full place-items-center overflow-hidden rounded-md border bg-muted">
      {src ? (
        <img src={src} alt={m.alt ?? ""} className="size-full object-cover outline-1 -outline-offset-1 outline-black/8 dark:outline-white/8" />
      ) : (
        <span className="font-mono text-xs text-muted-foreground uppercase">{m.file?.split(".").pop() ?? ""}</span>
      )}
    </div>
  )
}

function MediaSheet({ m, onClose, onSaved, onDeleted }: { m: Media; onClose: () => void; onSaved: (m: Media) => void; onDeleted: (id: string) => void }) {
  const [d, setD] = React.useState({ alt: m.alt ?? "", caption: m.caption ?? "", folder: m.folder ?? "" })
  const save = async (e?: React.FormEvent) => {
    e?.preventDefault()
    try {
      onSaved((await lib().update(m.id, d)) as Media)
      notify(tr("Saved"))
      onClose()
    } catch (err) {
      complain(err)
    }
  }
  const remove = async () => {
    if (!(await ask(tr("Delete this file?"), { body: tr("Pages that show it will show nothing in its place."), yes: tr("Delete file"), danger: true }))) return
    try {
      await lib().delete(m.id)
      onDeleted(m.id)
      onClose()
    } catch (err) {
      complain(err)
    }
  }
  const copy = () => navigator.clipboard.writeText(new URL(mediaUrl(m), location.origin).href).then(() => notify(tr("Copied the file's address")), complain)

  return (
    <Sheet open onOpenChange={(o) => !o && onClose()}>
      <SheetContent className="w-full gap-0 sm:max-w-md">
        <SheetHeader className="flex-row items-center gap-2 border-b pr-12">
          <SheetTitle className="min-w-0 flex-1 truncate">{m.file ?? tr("File")}</SheetTitle>
          <Tip label={tr("Delete")}>
            <Button variant="ghost" size="icon" aria-label={tr("Delete")} onClick={remove}>
              <Trash2Icon />
            </Button>
          </Tip>
        </SheetHeader>
        <form id="media-form" onSubmit={save} className="min-h-0 flex-1 overflow-y-auto p-4">
          <FieldGroup>
            <Thumb m={m} size={800} />
            <Field>
              <FieldLabel htmlFor="media-alt">{tr("Description")}</FieldLabel>
              <Input id="media-alt" value={d.alt} onChange={(e) => setD({ ...d, alt: e.target.value })} />
              <FieldDescription>{tr("Read aloud to people who cannot see the picture, and shown when it does not load.")}</FieldDescription>
            </Field>
            <Field>
              <FieldLabel htmlFor="media-caption">{tr("Caption")}</FieldLabel>
              <Textarea id="media-caption" value={d.caption} onChange={(e) => setD({ ...d, caption: e.target.value })} />
            </Field>
            <Field>
              <FieldLabel htmlFor="media-folder">{tr("Folder")}</FieldLabel>
              <Input id="media-folder" placeholder={tr("None")} value={d.folder} onChange={(e) => setD({ ...d, folder: e.target.value })} />
            </Field>
            <Button type="button" variant="outline" className="w-fit" onClick={copy}>
              <CopyIcon data-icon="inline-start" />
              {tr("Copy address")}
            </Button>
          </FieldGroup>
        </form>
        <SheetFooter className="flex-row justify-end border-t">
          <Button variant="ghost" onClick={onClose}>
            {tr("Cancel")}
          </Button>
          <Button type="submit" form="media-form">
            {tr("Save")}
          </Button>
        </SheetFooter>
      </SheetContent>
    </Sheet>
  )
}
