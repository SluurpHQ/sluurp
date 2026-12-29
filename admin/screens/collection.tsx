/**
 * A collection's records, the screen the admin opens on: a table, because the question asked of it is usually which
 * of these is different, and aligned columns answer that. Sorted, filtered (the API's own filter, as an app writes
 * it) and paged by the server; a row opens the record; ticked rows are exported or deleted together.
 */
import * as React from "react"
import { useSignal } from "@sluurp/react"
import { CheckIcon, DownloadIcon, PlusIcon, SearchIcon, SettingsIcon, Trash2Icon, XIcon } from "lucide-react"

import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Pager } from "@/components/sluurp/pager"
import { SmartTable, type SmartColumn, type TableLook } from "@/components/sluurp/smart-table"
import { Tip } from "@/components/sluurp/tip"
import { api, collections, complain, counts, notify, type Collection } from "../session"
import { carriesIdentity, fieldsOf, relationLabels, resolveRelations, type Page, type Row } from "../data"
import { go, href, where } from "../route"
import { RecordSheet } from "./record-sheet"
import { titleOf, useForCollection, type Extension } from "../extensions"
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { tr } from "../i18n"

const PER_PAGE = 30

export function CollectionScreen() {
  const [at] = useSignal(where)
  const [all] = useSignal(collections)
  const collection = all.find((c) => c.name === at.detail) ?? all.find((c) => !c.name.startsWith("_")) ?? null
  if (!collection) return <p className="p-6 text-sm text-muted-foreground">{tr("This project has no collections yet.")}</p>
  // A new collection, a new screen: its sort, filter, page and ticks start afresh.
  return <Records key={collection.name} collection={collection} />
}

/** The administrators: the managed `_superusers` collection's records. */
export function SuperusersScreen() {
  const [all] = useSignal(collections)
  const collection = all.find((c) => c.name === "_superusers")
  if (!collection) return null
  return <Records collection={collection} />
}

function Records({ collection }: { collection: Collection }) {
  // The extensions that have a say here: their tools, their strip, their own sheet for a record.
  const mine = useForCollection(collection.name)
  const Editor = mine.find((e) => e.module.Editor)?.module.Editor
  const [names] = useSignal(relationLabels)
  const [page, setPage] = React.useState(1)
  const [typed, setTyped] = React.useState("")
  const [filter, setFilter] = React.useState("")
  const [sort, setSort] = React.useState<{ key: string; desc?: boolean } | null>({ key: "created_at", desc: true })
  const [data, setData] = React.useState<Page | null>(null)
  const [failure, setFailure] = React.useState("")
  const [picked, setPicked] = React.useState<Row[]>([])
  const [open, setOpen] = React.useState<{ record: Row | null; prefill?: Record<string, unknown> } | null>(null)
  const isView = collection.type === "view"
  // A record's own address, `#/collections/<name>/<id>`: opened from a link, the palette or a reload.
  const [at] = useSignal(where)
  const addressed = at.more && at.more !== "settings" ? at.more : null
  React.useEffect(() => {
    if (!addressed) return setOpen((o) => (o?.record ? null : o))
    if (open?.record?.id === addressed) return
    api()
      .send(`/collections/${collection.name}/records/${addressed}`)
      .then((record: Row) => setOpen({ record }), (e: unknown) => (complain(e), go("collections", collection.name)))
  }, [addressed, collection.name])
  const close = () => (addressed ? go("collections", collection.name) : setOpen(null))
  // An extension's bulk action on the ticked records, in a dialog of its own.
  const [bulk, setBulk] = React.useState<Extension | null>(null)
  const Bulk = bulk?.module.Bulk

  const load = React.useCallback(async () => {
    try {
      const sortBy = sort ? `${sort.desc ? "-" : ""}${sort.key}` : ""
      const result: Page = await api().send(`/collections/${collection.name}/records`, { query: { page, perPage: PER_PAGE, sort: sortBy, filter } })
      setData(result)
      setFailure("")
      if (!filter) counts.set(new Map(counts.peek()).set(collection.name, result.totalItems))
      void resolveRelations(collection, result.items)
    } catch (err) {
      setFailure(err instanceof Error ? err.message : String(err))
    }
  }, [collection, page, filter, sort])
  React.useEffect(() => void load(), [load])

  const columns = React.useMemo(() => columnsOf(collection, names), [collection, names])
  const look: TableLook = { order: [], hidden: [], sort, widths: {} }

  async function deletePicked() {
    if (!picked.length) return
    try {
      const bins: string[] = await Promise.all(picked.map((r) => api().send(`/collections/${collection.name}/records/${r.id}`, { method: "DELETE" }).then((o: { bin: string }) => o.bin)))
      setPicked([])
      await load()
      notify(tr("{0} deleted", picked.length), { label: tr("Undo"), onClick: () => void Promise.all(bins.map((b) => api().restore(b))).then(load, complain) })
    } catch (err) {
      complain(err)
    }
  }
  function exportPicked() {
    const blob = new Blob([JSON.stringify(picked, null, 2)], { type: "application/json" })
    const a = Object.assign(document.createElement("a"), { href: URL.createObjectURL(blob), download: `${collection.name}.json` })
    a.click()
    setTimeout(() => URL.revokeObjectURL(a.href), 10_000)
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col gap-3 p-3 md:p-4">
      <form
        className="flex flex-wrap items-center gap-2"
        onSubmit={(e) => {
          e.preventDefault()
          setPage(1)
          setFilter(typed.trim())
        }}
      >
        <div className="relative min-w-0 flex-1 basis-64">
          <SearchIcon className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground" />
          <Input
            className="pl-8 font-mono text-xs"
            value={typed}
            onChange={(e) => setTyped(e.target.value)}
            placeholder={tr("Filter, as the API takes it: status = \"open\" && total > 10")}
            aria-label={tr("Filter")}
          />
        </div>
        {filter && (
          <Button type="button" variant="ghost" onClick={() => (setTyped(""), setFilter(""), setPage(1))}>
            <XIcon />
            {tr("Clear")}
          </Button>
        )}
        <div className="ml-auto flex items-center gap-1">
          {mine.filter((e) => e.module.Tool).map((e) => {
            const Tool = e.module.Tool!
            return <Tool key={e.name} collection={collection} refresh={load} />
          })}
          <Tip label={tr("Settings")}>
            <Button type="button" variant="ghost" size="icon" aria-label={tr("Settings")} nativeButton={false} render={<a href={href("collections", collection.name, "settings")} />}>
              <SettingsIcon />
            </Button>
          </Tip>
          {!isView && (
            <Button type="button" onClick={() => setOpen({ record: null })}>
              <PlusIcon />
              {tr("New record")}
            </Button>
          )}
        </div>
      </form>

      {picked.length > 0 && (
        <div className="flex flex-wrap items-center gap-2 rounded-lg border bg-muted/50 px-3 py-2 text-sm">
          <span className="font-medium">{tr("{0} selected", picked.length)}</span>
          <Button variant="ghost" size="sm" onClick={() => setPicked([])}>
            {tr("Reset")}
          </Button>
          {mine
            .filter((e) => e.module.Bulk)
            .map((e) => (
              <Button key={e.name} variant="outline" size="sm" onClick={() => setBulk(e)}>
                {titleOf(e)}
              </Button>
            ))}
          <div className="ml-auto flex gap-2">
            <Button variant="outline" size="sm" onClick={exportPicked}>
              <DownloadIcon />
              JSON
            </Button>
            {!isView && (
              <Button variant="destructive" size="sm" onClick={deletePicked}>
                <Trash2Icon />
                {tr("Delete")}
              </Button>
            )}
          </div>
        </div>
      )}

      {mine.filter((e) => e.module.Strip).map((e) => {
        const Strip = e.module.Strip!
        return <Strip key={e.name} collection={collection} open={(record) => (setOpen({ record }), go("collections", collection.name, record.id))} />
      })}

      {failure ? (
        <p role="alert" className="rounded-lg border border-destructive/40 p-3 text-sm text-destructive">
          {failure}
        </p>
      ) : (
        <SmartTable<Row>
          remote
          columns={columns}
          rows={data?.items ?? []}
          rowKey={(r) => r.id}
          selectable
          selected={picked}
          onSelectedChange={setPicked}
          onRowClick={(record) => (setOpen({ record }), go("collections", collection.name, record.id))}
          hideable
          storageKey={`admin.${collection.name}`}
          look={look}
          onLookChange={(next) => {
            setSort(next.sort)
            setPage(1)
          }}
          footer={false}
          maxHeight={10_000}
          empty={filter ? tr("Nothing matches that filter.") : tr("No records yet.")}
        />
      )}

      {data && data.totalPages > 1 && (
        <div className="flex flex-wrap items-center justify-between gap-2 text-sm text-muted-foreground">
          <span className="tabular-nums">{tr("{0} records", data.totalItems)}</span>
          <Pager page={page} pages={data.totalPages} onPageChange={setPage} />
        </div>
      )}

      {bulk && Bulk && (
        <Dialog open onOpenChange={(o) => !o && setBulk(null)}>
          <DialogContent>
            <DialogHeader>
              <DialogTitle>{titleOf(bulk)}</DialogTitle>
            </DialogHeader>
            <Bulk collection={collection} ids={picked.map((r) => r.id)} close={() => (setBulk(null), load())} />
          </DialogContent>
        </Dialog>
      )}
      {open && Editor && (
        <Editor collection={collection} record={open.record} prefill={open.prefill} onClose={close} onChanged={load} />
      )}
      {open && !Editor && (
        <RecordSheet
          collection={collection}
          record={open.record}
          prefill={open.prefill}
          onClose={close}
          onChanged={load}
          onDuplicate={(copy) => (go("collections", collection.name), setOpen({ record: null, prefill: copy }))}
        />
      )}
    </div>
  )
}

/** The columns a collection shows: its fields, then when each record was made; a person's address and verification first. */
function columnsOf(collection: Collection, names: Map<string, string>): SmartColumn<Row>[] {
  const person: SmartColumn<Row>[] = carriesIdentity(collection)
    ? [
        { key: "email", label: "email" },
        { key: "verified", label: "verified", type: "bool", cell: (r) => (r.verified ? <CheckIcon className="size-4" /> : null) },
      ]
    : []
  const fields: SmartColumn<Row>[] = fieldsOf(collection).map((f) => ({
    key: f.name,
    label: f.name,
    type: f.type === "number" ? "number" : f.type === "bool" ? "bool" : f.type === "date" ? "date" : "text",
    format: f.type === "date" ? ("date" as const) : undefined,
    text: (r: Row) => shown(r[f.name], f.relation ? names : null),
    cell: (r: Row) =>
      f.type === "bool" ? (r[f.name] ? <CheckIcon className="size-4" /> : null) : <span className="block max-w-80 truncate">{shown(r[f.name], f.relation ? names : null)}</span>,
  }))
  return [
    ...person,
    ...fields,
    { key: "created_at", label: "created", type: "date", format: "date" },
    { key: "id", label: "id", hidden: true, cell: (r) => <span className="font-mono text-xs">{r.id}</span> },
  ]
}

/** A value written for a cell: a related record by its name, a document compactly, a list joined. */
function shown(value: unknown, names: Map<string, string> | null): string {
  if (value === null || value === undefined) return ""
  if (names && typeof value === "string") return names.get(value) ?? value
  if (Array.isArray(value)) return value.map((v) => (names && typeof v === "string" ? (names.get(v) ?? v) : typeof v === "object" ? JSON.stringify(v) : String(v))).join(", ")
  if (typeof value === "object") return JSON.stringify(value)
  return String(value)
}
