/**
 * Making a collection: a name and a first few fields. Smaller than its settings on purpose: this is the moment
 * somebody describes the shape of a thing; rules, indexes and write-once flags come later, in its settings.
 */
import * as React from "react"
import { useSignal } from "@sluurp/react"
import { PlusIcon, XIcon } from "lucide-react"

import { Button } from "@/components/ui/button"
import { Checkbox } from "@/components/ui/checkbox"
import { Field, FieldDescription, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { TagInput } from "@/components/sluurp/tag-input"
import { FormDialog } from "@/components/sluurp/form-dialog"
import { Tip } from "@/components/sluurp/tip"
import { api, collections, complain, loadCollections, notify } from "../session"
import { go } from "../route"
import { tr } from "../i18n"

export const FIELD_TYPES = ["text", "number", "bool", "email", "url", "date", "json", "select", "relation", "file"]

type Row = { id: number; name: string; type: string; required: boolean; unique: boolean; target: string; values: string[] }
let next = 1
const blank = (): Row => ({ id: next++, name: "", type: "text", required: false, unique: false, target: "", values: [] })

export function NewCollection({ onClose }: { onClose: () => void }) {
  const [all] = useSignal(collections)
  const [name, setName] = React.useState("")
  const [rows, setRows] = React.useState<Row[]>(() => [blank()])
  const change = (id: number, to: Partial<Row>) => setRows(rows.map((r) => (r.id === id ? { ...r, ...to } : r)))
  const targets = all.map((c) => ({ value: c.name, label: c.name }))
  const types = FIELD_TYPES.map((t) => ({ value: t, label: t }))

  const create = async () => {
    const made = name.trim()
    const schema = rows
      .filter((r) => r.name.trim())
      .map((r) => ({ name: r.name.trim(), type: r.type, required: r.required, unique: r.unique, ...(r.type === "select" ? { values: r.values } : {}), ...(r.type === "relation" ? { relation: r.target } : {}) }))
    await api().send("/collections", { method: "POST", body: { name: made, schema } })
    notify(tr("Collection {0} made", made))
    await loadCollections()
    go("collections", made)
    onClose()
  }

  return (
    <FormDialog title={tr("New collection")} saveLabel={tr("Create")} cancelLabel={tr("Cancel")} onOpenChange={(open) => !open && onClose()} onError={complain} onSave={create}>
      <Field>
        <FieldLabel htmlFor="new-collection-name">{tr("Name")}</FieldLabel>
        <Input id="new-collection-name" autoFocus className="font-mono" value={name} placeholder="posts" onChange={(e) => setName(e.target.value)} />
        <FieldDescription>{tr("Small letters, digits and _.")}</FieldDescription>
      </Field>
      <div className="grid gap-3">
        <Label>{tr("Fields")}</Label>
        {rows.map((r) => (
          <div key={r.id} className="grid gap-2 rounded-lg border p-2">
            <div className="flex flex-wrap items-center gap-2">
              <Input className="min-w-0 flex-1 basis-32 font-mono" placeholder="field_name" aria-label={tr("Field name")} value={r.name} onChange={(e) => change(r.id, { name: e.target.value })} />
              <Select items={types} value={r.type} onValueChange={(v) => change(r.id, { type: v as string })}>
                <SelectTrigger className="w-28" aria-label={tr("Type")}>
                  <SelectValue />
                </SelectTrigger>
                <SelectContent><SelectGroup>
                  {types.map((t) => (
                    <SelectItem key={t.value} value={t.value}>
                      {t.label}
                    </SelectItem>
                  ))}
                </SelectGroup></SelectContent>
              </Select>
              <Tip label={tr("Remove")}>
                <Button variant="ghost" size="icon" aria-label={tr("Remove")} onClick={() => setRows(rows.filter((x) => x.id !== r.id))}>
                  <XIcon />
                </Button>
              </Tip>
            </div>
            {r.type === "select" && <TagInput value={r.values} onValueChange={(values) => change(r.id, { values })} placeholder={tr("Type a value, then Enter")} />}
            {r.type === "relation" && (
              <Select items={targets} value={r.target || null} onValueChange={(v) => change(r.id, { target: (v as string) ?? "" })}>
                <SelectTrigger className="w-full" aria-label={tr("Target collection")}>
                  <SelectValue placeholder={tr("Target collection")} />
                </SelectTrigger>
                <SelectContent><SelectGroup>
                  {targets.map((t) => (
                    <SelectItem key={t.value} value={t.value}>
                      {t.label}
                    </SelectItem>
                  ))}
                </SelectGroup></SelectContent>
              </Select>
            )}
            <div className="flex gap-4 text-sm">
              {(["required", "unique"] as const).map((flag) => (
                <label key={flag} className="flex items-center gap-2">
                  <Checkbox checked={r[flag]} onCheckedChange={(on) => change(r.id, { [flag]: on === true })} />
                  {flag === "required" ? tr("Required") : tr("Unique")}
                </label>
              ))}
            </div>
          </div>
        ))}
        <Button variant="outline" className="w-fit" onClick={() => setRows([...rows, blank()])}>
          <PlusIcon data-icon="inline-start" />
          {tr("Add field")}
        </Button>
      </div>
    </FormDialog>
  )
}
