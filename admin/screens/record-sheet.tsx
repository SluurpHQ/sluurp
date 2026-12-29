/**
 * A record opened to read and edit, in a sheet beside the list: each field in its own control (a calendar for a
 * date, a picker for a relation, the file itself for a file), saved together; and what else can be done to it
 * (duplicate, copy, delete with undo, and for a person: two-step sign-in, a reset email, a token, sessions ended).
 */
import * as React from "react"
import {
  CopyIcon, EllipsisIcon, XIcon, FileIcon, KeyRoundIcon, LogOutIcon, MailIcon, ShieldOffIcon, Trash2Icon, UploadIcon,
} from "lucide-react"

import { Button } from "@/components/ui/button"
import { Checkbox } from "@/components/ui/checkbox"
import { Combobox, ComboboxContent, ComboboxEmpty, ComboboxInput, ComboboxItem, ComboboxList } from "@/components/ui/combobox"
import {
  DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu"
import { Field, FieldDescription, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Sheet, SheetClose, SheetContent, SheetDescription, SheetFooter, SheetHeader, SheetTitle } from "@/components/ui/sheet"
import { Textarea } from "@/components/ui/textarea"
import { DatePicker } from "@/components/sluurp/date-picker"
import { TagInput } from "@/components/sluurp/tag-input"
import { Dialog, DialogContent, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { useSignal } from "@sluurp/react"
import { api, complain, notify, type Collection, type Field as Fielded } from "../session"
import { carriesIdentity, fieldsOf, relationLabels, searchRelation, type Row } from "../data"
import { ask } from "../shell/ask"
import { titleOf, useForCollection, type Extension } from "../extensions"
import { tr } from "../i18n"
import { SecurityLog } from "./security-log"

export type Draft = Record<string, unknown>

/** The fields a record of `collection` is edited by: for a person, their address, password, verification and roles first. */
export function editedFields(collection: Collection, isNew: boolean): Fielded[] {
  if (!carriesIdentity(collection)) return fieldsOf(collection)
  return [
    { name: "email", type: "email", required: true },
    { name: "password", type: "text", required: isNew },
    { name: "verified", type: "bool" },
    { name: "roles", type: "json" },
    ...fieldsOf(collection),
  ]
}

/** The values as the API takes them: numbers as numbers, JSON parsed, an emptied field as null. */
export function body(fields: Fielded[], draft: Draft) {
  const out: Draft = {}
  for (const f of fields) {
    const raw = draft[f.name]
    if (raw === undefined) continue
    if (f.type === "bool") out[f.name] = Boolean(raw)
    else if (raw === "" || raw === null) out[f.name] = null
    else if (f.type === "number") out[f.name] = Number(raw)
    else if (f.type === "json" && typeof raw === "string") {
      try {
        out[f.name] = JSON.parse(raw)
      } catch {
        throw new Error(tr("{0}: not valid JSON", f.name))
      }
    } else out[f.name] = raw
  }
  return out
}

export function RecordSheet({
  collection,
  record,
  prefill,
  onClose,
  onChanged,
  onDuplicate,
}: {
  collection: Collection
  record: Row | null
  prefill?: Draft
  onClose: () => void
  onChanged: () => void
  onDuplicate: (copy: Draft) => void
}) {
  const isNew = !record
  const fields = editedFields(collection, isNew)
  const [draft, setDraft] = React.useState<Draft>(() => ({ ...(record ?? prefill ?? {}) }))
  const [reason, setReason] = React.useState("")
  const [busy, setBusy] = React.useState(false)
  const set = (name: string) => (value: unknown) => setDraft((d) => ({ ...d, [name]: value }))
  const path = `/collections/${collection.name}/records`
  const history = Boolean(collection.history)

  async function save(e?: React.FormEvent) {
    e?.preventDefault()
    setBusy(true)
    try {
      const why = reason.trim() || undefined
      if (isNew) await api().send(path, { method: "POST", body: body(fields, draft), reason: why })
      else await api().send(`${path}/${record!.id}`, { method: "PATCH", body: body(fields, draft), reason: why })
      notify(isNew ? tr("{0} record created", collection.name) : tr("{0} record updated", collection.name))
      onChanged()
      onClose()
    } catch (err) {
      complain(err)
    } finally {
      setBusy(false)
    }
  }

  // At once, with an Undo: the bin keeps what the delete took, cascade and all, so asking first would be asking twice.
  async function remove() {
    try {
      const { bin } = await api().send(`${path}/${record!.id}`, { method: "DELETE", reason: reason.trim() || undefined })
      onClose()
      onChanged()
      notify(tr("Deleted {0}", `${collection.name}/${record!.id}`), {
        label: tr("Undo"),
        onClick: () => void api().restore(bin).then(onChanged, complain),
      })
    } catch (err) {
      complain(err)
    }
  }

  return (
    <Sheet open onOpenChange={(open) => !open && onClose()}>
      <SheetContent className="w-full gap-0 sm:max-w-lg" showCloseButton={false}>
        <SheetHeader className="flex-row items-center gap-1 border-b">
          <div className="grid min-w-0 flex-1 gap-0.5">
            <SheetTitle className="truncate">{isNew ? tr("New {0}", collection.name) : tr("Edit {0}", collection.name)}</SheetTitle>
            {!isNew && <SheetDescription className="truncate font-mono text-xs">{record!.id}</SheetDescription>}
          </div>
          {!isNew && <RecordActions collection={collection} record={record!} onDuplicate={onDuplicate} onDelete={remove} />}
          {/* Beside the menu, the same size, on one line: not pinned to the corner over it. */}
          <SheetClose render={<Button variant="ghost" size="icon-sm" aria-label={tr("Close")} />}>
            <XIcon />
          </SheetClose>
        </SheetHeader>
        <form id="record-form" onSubmit={save} className="min-h-0 flex-1 overflow-y-auto p-4">
          <FieldGroup>
            {fields.map((f) => (
              <Field key={f.name}>
                <FieldLabel htmlFor={`f-${f.name}`}>
                  {f.name}
                  {f.required && <span className="text-destructive">*</span>}
                  <span className="ml-auto text-xs font-normal text-muted-foreground">{f.relation ? `→ ${String(f.relation)}` : f.type}</span>
                </FieldLabel>
                <FieldInput collection={collection} field={f} value={draft[f.name]} onChange={set(f.name)} locked={!isNew && Boolean(f.immutable)} id={record?.id} />
              </Field>
            ))}
            {history && (
              <Field>
                <FieldLabel htmlFor="f-reason">{tr("Reason")}</FieldLabel>
                <Input id="f-reason" value={reason} onChange={(e) => setReason(e.target.value)} placeholder={tr("Why this change, if it needs saying")} />
                <FieldDescription>{tr("Kept in the history.")}</FieldDescription>
              </Field>
            )}
          </FieldGroup>
          {!isNew && (
            <div className="mt-6 grid gap-3 empty:hidden">
              <Blocks collection={collection} record={record!} />
              {carriesIdentity(collection) && <SecurityLog collection={collection} record={record!} />}
            </div>
          )}
        </form>
        <SheetFooter className="flex-row justify-end border-t">
          <Button variant="ghost" onClick={onClose}>
            {tr("Cancel")}
          </Button>
          <Button type="submit" form="record-form" disabled={busy}>
            {isNew ? tr("Create") : tr("Save")}
          </Button>
        </SheetFooter>
      </SheetContent>
    </Sheet>
  )
}

/** One field's control, by its type. A write-once field on a saved record is shown, not edited. */
export function FieldInput({ collection, field, value, onChange, locked, id }: {
  collection: Collection
  field: Fielded
  value: unknown
  onChange: (value: unknown) => void
  locked: boolean
  id?: string
}) {
  const [names] = useSignal(relationLabels)
  const htmlId = `f-${field.name}`
  if (locked) {
    const shown = field.relation ? (names.get(value as string) ?? String(value ?? "")) : value == null ? "" : String(value)
    return <Input id={htmlId} value={shown} disabled placeholder="—" />
  }
  if (field.name === "roles" && carriesIdentity(collection)) {
    return <TagInput id={htmlId} value={Array.isArray(value) ? (value as string[]) : []} onValueChange={onChange} placeholder={tr("Add a role")} />
  }
  if (field.type === "file") return <FileField collection={collection} field={field} id={id} value={(value as string) || null} onChange={onChange} />
  if (field.type === "bool") {
    return (
      <label className="flex items-center gap-2 text-sm">
        <Checkbox id={htmlId} checked={!!value} onCheckedChange={(on) => onChange(on === true)} />
        {tr("Yes")}
      </label>
    )
  }
  if (field.type === "select") {
    const values = ((field.values ?? (field.options as { values?: string[] } | undefined)?.values) as string[] | undefined) ?? []
    return (
      <Select items={values.map((v) => ({ value: v, label: v }))} value={(value as string) ?? null} onValueChange={(v) => onChange(v ?? null)}>
        <SelectTrigger id={htmlId} className="w-full">
          <SelectValue placeholder="—" />
        </SelectTrigger>
        <SelectContent><SelectGroup>
          {values.map((v) => (
            <SelectItem key={v} value={v}>
              {v}
            </SelectItem>
          ))}
        </SelectGroup></SelectContent>
      </Select>
    )
  }
  if (field.type === "json") {
    const text = typeof value === "string" ? value : value == null ? "" : JSON.stringify(value, null, 2)
    return <Textarea id={htmlId} className="min-h-24 font-mono text-xs" value={text} onChange={(e) => onChange(e.target.value)} />
  }
  if (field.relation) return <RelationPicker id={htmlId} target={String(field.relation)} value={(value as string) ?? ""} onChange={onChange} />
  if (field.type === "date") {
    // Midnight UTC of the day picked: a calendar gives local midnight, which east of Greenwich is the day before in UTC.
    const at = value ? new Date(value as string) : null
    return (
      <DatePicker
        id={htmlId}
        className="w-full"
        value={at}
        placeholder={tr("Pick a date")}
        onValueChange={(d) => onChange(d ? new Date(Date.UTC(d.getFullYear(), d.getMonth(), d.getDate())).toISOString() : null)}
      />
    )
  }
  const type = field.type === "number" ? "number" : field.type === "email" ? "email" : field.name === "password" ? "password" : "text"
  return <Input id={htmlId} type={type} value={value == null ? "" : String(value)} onChange={(e) => onChange(e.target.value)} autoComplete={type === "password" ? "new-password" : "off"} />
}

/** A related record chosen by searching its collection; shown by its name, kept by its id. */
export function RelationPicker({ id, target, value, onChange }: { id: string; target: string; value: string; onChange: (id: string | null) => void }) {
  const [names] = useSignal(relationLabels)
  const [found, setFound] = React.useState<string[]>(value ? [value] : [])
  const search = React.useCallback(
    (term: string) =>
      searchRelation(target, term)
        .then((rows) => setFound(rows.map((r) => r.id)))
        .catch(() => {}),
    [target],
  )
  React.useEffect(() => void search(""), [search])
  return (
    <Combobox items={found} value={value || null} onValueChange={(v) => onChange((v as string) ?? null)} onInputValueChange={(t) => void search(t)} itemToStringLabel={(v: string) => names.get(v) ?? v} filter={null}>
      <ComboboxInput id={id} placeholder={tr("Choose a {0}…", target.replace(/s$/, ""))} showClear className="w-full" />
      <ComboboxContent>
        <ComboboxEmpty>{tr("No {0} match that", target)}</ComboboxEmpty>
        <ComboboxList>
          {(v: string) => (
            <ComboboxItem key={v} value={v}>
              {names.get(v) ?? v}
            </ComboboxItem>
          )}
        </ComboboxList>
      </ComboboxContent>
    </Combobox>
  )
}

const IMAGE = /\.(png|jpe?g|gif|webp|avif|svg)$/i
const RESIZABLE = /\.(png|jpe?g|gif|webp)$/i

/** A file field: the file itself (an image as one), uploaded, replaced or removed on the spot, by its own request. */
function FileField({ collection, field, id, value, onChange }: { collection: Collection; field: Fielded; id?: string; value: string | null; onChange: (name: string | null) => void }) {
  const [name, setName] = React.useState(value)
  const [preview, setPreview] = React.useState<string | null>(null)
  const [busy, setBusy] = React.useState(false)
  const picker = React.useRef<HTMLInputElement>(null)
  const files = api().collection(collection.name)
  React.useEffect(() => {
    if (!id || !name || !IMAGE.test(name)) return setPreview(null)
    let url: string | null = null
    files
      .fileObjectUrl(id, field.name, RESIZABLE.test(name) ? { w: 160, h: 160, fit: "cover" } : {})
      .then((u: string) => setPreview((url = u)))
      .catch(() => {})
    return () => {
      if (url) URL.revokeObjectURL(url)
    }
  }, [id, name])
  if (!id) return <p className="text-sm text-muted-foreground">{tr("Save the record first, then add its file.")}</p>
  async function put(file?: File) {
    if (!file) return
    setBusy(true)
    try {
      const saved = await files.upload(id!, field.name, file)
      setName(saved[field.name] ?? file.name)
      onChange(saved[field.name] ?? file.name)
    } catch (err) {
      complain(err)
    } finally {
      setBusy(false)
    }
  }
  async function remove() {
    setBusy(true)
    try {
      await api().send(`/files/${encodeURIComponent(collection.name)}/${encodeURIComponent(id!)}/${encodeURIComponent(field.name)}`, { method: "DELETE" })
      setName(null)
      onChange(null)
    } catch (err) {
      complain(err)
    } finally {
      setBusy(false)
    }
  }
  async function open() {
    const url = await files.fileObjectUrl(id!, field.name)
    window.open(url, "_blank", "noopener")
    setTimeout(() => URL.revokeObjectURL(url), 60_000)
  }
  return (
    <div className="flex items-center gap-3 rounded-lg border p-2" onDragOver={(e) => e.preventDefault()} onDrop={(e) => (e.preventDefault(), void put(e.dataTransfer.files[0]))}>
      <input ref={picker} type="file" hidden onChange={(e) => (void put(e.target.files?.[0]), (e.target.value = ""))} />
      <button type="button" className="grid size-12 shrink-0 place-items-center overflow-hidden rounded-md bg-muted text-muted-foreground" aria-label={tr("Open")} disabled={!name} onClick={open}>
        {preview ? <img src={preview} alt="" className="size-full object-cover" /> : <FileIcon className="size-5" />}
      </button>
      <div className="min-w-0 flex-1">
        <div className="truncate text-sm">{name ?? tr("No file")}</div>
        <div className="text-xs text-muted-foreground">{busy ? tr("Working…") : name ? tr("Drop another to replace it") : tr("Drop one here, or choose")}</div>
      </div>
      <Button variant="outline" size="sm" disabled={busy} onClick={() => picker.current?.click()}>
        <UploadIcon />
        {name ? tr("Replace") : tr("Choose")}
      </Button>
      {name && (
        <Button variant="ghost" size="icon-sm" aria-label={tr("Remove the file")} disabled={busy} onClick={remove}>
          <Trash2Icon />
        </Button>
      )}
    </div>
  )
}

/** Everything a saved record can have done to it besides editing. */
export function RecordActions({ collection, record, onDuplicate, onDelete }: { collection: Collection; record: Row; onDuplicate: (copy: Draft) => void; onDelete: () => void }) {
  const person = carriesIdentity(collection)
  const path = `/collections/${collection.name}/records/${record.id}`
  const [twoStep, setTwoStep] = React.useState(false)
  React.useEffect(() => {
    if (!person) return
    api()
      .send(`${path}/2fa`)
      .then((b: { enabled: boolean }) => setTwoStep(b.enabled))
      .catch(() => setTwoStep(false))
  }, [path, person])

  const copy = async (text: string, what: string) => {
    try {
      await navigator.clipboard.writeText(text)
      notify(tr("{0} copied", what))
    } catch (err) {
      complain(err)
    }
  }
  const run = (f: () => Promise<unknown>) => () => void f().catch(complain)
  // The extensions' actions on this record, each opening a dialog of its own.
  const actions = useForCollection(collection.name).filter((e) => e.module.Action)
  const [action, setAction] = React.useState<Extension | null>(null)
  const Acting = action?.module.Action

  return (
    <>
    {action && Acting && (
      <Dialog open onOpenChange={(open) => !open && setAction(null)}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{titleOf(action)}</DialogTitle>
          </DialogHeader>
          <Acting collection={collection} record={record} close={() => setAction(null)} />
        </DialogContent>
      </Dialog>
    )}
    <DropdownMenu>
      <DropdownMenuTrigger render={<Button variant="ghost" size="icon-sm" aria-label={tr("More actions")} />}>
        <EllipsisIcon />
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end">
        {person && twoStep && (
          <DropdownMenuItem
            onClick={run(async () => {
              if (!(await ask(tr("Turn off two-step sign-in?"), { body: tr("They will sign in with their password or a link alone, and every current session is ended."), yes: tr("Turn off") }))) return
              await api().send(`${path}/2fa`, { method: "DELETE" })
              setTwoStep(false)
              notify(tr("Two-step sign-in is off"))
            })}
          >
            <ShieldOffIcon />
            {tr("Turn off two-step sign-in")}
          </DropdownMenuItem>
        )}
        {person && (
          <>
            <DropdownMenuItem
              onClick={run(async () => {
                const address = String(record.email ?? "")
                if (!address) return complain(tr("This account has no email to send a link to"))
                await api().send(`/collections/${collection.name}/request-password-reset`, { method: "POST", body: { email: address } })
                notify(tr("A reset link is on its way to {0}", address))
              })}
            >
              <MailIcon />
              {tr("Send password reset email")}
            </DropdownMenuItem>
            <DropdownMenuItem
              onClick={run(async () => {
                const { token, expires_in } = await api().send(`${path}/impersonate`, { method: "POST", body: {} })
                await copy(token, tr("A token for this account, good for {0} minutes", Math.round(expires_in / 60)))
              })}
            >
              <KeyRoundIcon />
              {tr("Impersonate")}
            </DropdownMenuItem>
            <DropdownMenuItem
              onClick={run(async () => {
                if (!(await ask(tr("Sign this account out everywhere?"), { body: tr("Every token already issued for it stops working. Their password is unchanged."), yes: tr("Sign out everywhere") }))) return
                await api().send(`${path}/revoke-tokens`, { method: "POST", body: {} })
                notify(tr("Every session for this account is over"))
              })}
            >
              <LogOutIcon />
              {tr("Revoke issued tokens")}
            </DropdownMenuItem>
            <DropdownMenuSeparator />
          </>
        )}
        <DropdownMenuItem onClick={() => void copy(JSON.stringify(record, null, 2), tr("The record, as JSON"))}>
          <CopyIcon />
          {tr("Copy JSON")}
        </DropdownMenuItem>
        <DropdownMenuItem
          onClick={() => {
            // Without what must be unique (its id, its address) or what the server sets.
            const { id: _i, created_at: _c, updated_at: _u, created_by: _cb, updated_by: _ub, email: _e, ...rest } = record
            onDuplicate(rest)
          }}
        >
          <CopyIcon />
          {tr("Duplicate")}
        </DropdownMenuItem>
        <DropdownMenuSeparator />
        {actions.map((e) => (
          <DropdownMenuItem key={e.name} onClick={() => setAction(e)}>
            {titleOf(e)}
          </DropdownMenuItem>
        ))}
        {actions.length > 0 && <DropdownMenuSeparator />}
        <DropdownMenuItem variant="destructive" onClick={onDelete}>
          <Trash2Icon />
          {tr("Delete")}
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
    </>
  )
}

/** The extensions' cards on a record, under its fields (in the sheet's stack of cards). */
export function Blocks({ collection, record }: { collection: Collection; record: Row }) {
  const cards = useForCollection(collection.name).filter((e) => e.module.Block)
  if (!cards.length) return null
  return (
    <>
      {cards.map((e) => {
        const Block = e.module.Block!
        return (
          <section key={e.name} className="grid gap-2 rounded-lg border p-3">
            <h3 className="text-sm font-medium">{titleOf(e)}</h3>
            <Block collection={collection} record={record} />
          </section>
        )
      })}
    </>
  )
}
