/**
 * A collection's own settings: its fields, its API rules, its history, and deleting it. The fields are a list of
 * rows, since a schema is a list and what one does to it is add a row, remove a row, or change a flag.
 */
import * as React from "react"
import { useSignal } from "@sluurp/react"
import { ArrowLeftIcon, AsteriskIcon, EllipsisIcon, EraserIcon, EyeIcon, EyeOffIcon, LockIcon, PlusIcon, Trash2Icon } from "lucide-react"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { DropdownMenu, DropdownMenuCheckboxItem, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from "@/components/ui/dropdown-menu"
import { Field as FormField, FieldDescription, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Switch } from "@/components/ui/switch"
import { TagInput } from "@/components/sluurp/tag-input"
import { FormDialog } from "@/components/sluurp/form-dialog"
import { Tip } from "@/components/sluurp/tip"
import { api, collections, complain, counts, loadCollections, notify, type Collection, type Field } from "../session"
import { carriesIdentity, fieldsOf } from "../data"
import { ask } from "../shell/ask"
import { go, href } from "../route"
import { FIELD_TYPES } from "./new-collection"
import { Page, Section } from "./parts"
import { tr } from "../i18n"

/** One row of the field list. */
type Row = { key: string; name: string; type: string; required: boolean; unique: boolean; immutable: boolean; visible: string; writable: string; relation: string; values: string[]; existing: boolean; rules: boolean }
type Carried = Record<string, { visible?: string; writable?: string }>

const ACTIONS = ["list", "view", "create", "update", "delete"]
const OWN = ["id", "created_at", "updated_at", "created_by", "updated_by"]
const CARRIED = ["email", "roles", "verified"]

const rowOf = (f: Field, i: number): Row => ({
  key: `existing-${i}-${f.name}`,
  name: f.name,
  type: f.type,
  required: Boolean(f.required),
  unique: Boolean(f.unique),
  immutable: Boolean(f.immutable),
  visible: String(f.visible ?? ""),
  writable: String(f.writable ?? ""),
  relation: String(f.relation ?? ""),
  values: (f.values as string[] | undefined) ?? [],
  existing: true,
  rules: Boolean(f.visible || f.writable),
})
/** What the server stores of a row: a rule left empty is absent, as no rule already means anyone. */
const fieldOf = (r: Row): Field => ({
  name: r.name.trim(),
  type: r.type,
  required: r.required,
  unique: r.unique,
  immutable: r.immutable,
  ...(r.visible.trim() ? { visible: r.visible.trim() } : {}),
  ...(r.writable.trim() ? { writable: r.writable.trim() } : {}),
  ...(r.type === "relation" ? { relation: r.relation.trim() } : {}),
  ...(r.type === "select" ? { values: r.values } : {}),
})
const same = (f: Field) => JSON.stringify({ ...fieldOf(rowOf(f, 0)) })
const pruned = (carried: Carried): Carried =>
  Object.fromEntries(
    Object.entries(carried)
      .map(([name, r]) => [name, { ...(r.visible?.trim() ? { visible: r.visible.trim() } : {}), ...(r.writable?.trim() ? { writable: r.writable.trim() } : {}) }] as const)
      .filter(([, r]) => Object.keys(r).length),
  )

export function CollectionSettings({ name }: { name: string }) {
  const [all] = useSignal(collections)
  const collection = all.find((c) => c.name === name)
  if (!collection) return <p className="p-6 text-sm text-muted-foreground">{tr("No collection {0}.", name)}</p>
  // Read afresh when the collection changes: another collection, or this one saved.
  return <Settings key={`${collection.name}:${JSON.stringify(collection.schema)}`} collection={collection} />
}

function Settings({ collection: c }: { collection: Collection }) {
  const [rows, setRows] = React.useState<Row[]>(() => fieldsOf(c).map(rowOf))
  const [rules, setRules] = React.useState<Record<string, string | undefined>>(() => ({ ...((c.rules as Record<string, string>) ?? {}) }))
  const [carried, setCarried] = React.useState<Carried>(() => JSON.parse(JSON.stringify(c.carried ?? {})))
  const [saving, setSaving] = React.useState(false)
  const [deleting, setDeleting] = React.useState(false)
  const [all] = useSignal(collections)
  const managed = c.name.startsWith("_")

  const dirty =
    JSON.stringify(fieldsOf(c).map(same)) !== JSON.stringify(rows.map((r) => JSON.stringify(fieldOf(r)))) ||
    JSON.stringify(c.rules ?? {}) !== JSON.stringify(rules) ||
    JSON.stringify(c.carried ?? {}) !== JSON.stringify(pruned(carried))
  const change = (key: string, to: Partial<Row>) => setRows(rows.map((r) => (r.key === key ? { ...r, ...to } : r)))

  const save = async () => {
    const fields = rows.map(fieldOf)
    if (fields.some((f) => !f.name)) return complain(new Error(tr("Every field needs a name: one row is still blank.")))
    // Dropping a field drops its data, which is not something to discover afterwards.
    const removed = fieldsOf(c).filter((before) => !fields.some((after) => after.name === before.name)).map((f) => f.name)
    if (removed.length && !(await ask(tr("Remove {0}?", removed.join(", ")), { body: tr("The values stored in it are deleted with it."), yes: tr("Remove and save"), danger: true }))) return
    setSaving(true)
    try {
      await api().send(`/collections/${c.name}`, { method: "PATCH", body: { schema: fields, rules, carried: pruned(carried) } })
      await loadCollections()
      notify(tr("{0} saved", c.name))
    } catch (e) {
      complain(e)
    } finally {
      setSaving(false)
    }
  }
  const history = async (on: boolean) => {
    try {
      await api().send(`/collections/${c.name}`, { method: "PATCH", body: { history: on } })
      await loadCollections()
      notify(on ? tr("Every change to {0} is kept from now on", c.name) : tr("History stopped; what was kept stays readable"))
    } catch (e) {
      complain(e)
    }
  }
  const add = () => setRows([...rows, { key: `new-${Date.now()}`, name: "", type: "text", required: false, unique: false, immutable: false, visible: "", writable: "", relation: "", values: [], existing: false, rules: false }])
  const targets = all.map((x) => ({ value: x.name, label: x.name }))
  const types = FIELD_TYPES.map((t) => ({ value: t, label: t }))

  return (
    <Page>
      <div className="flex items-center gap-2">
        <Tip label={tr("Back to records")}>
          <Button variant="ghost" size="icon" aria-label={tr("Back to records")} nativeButton={false} render={<a href={href("collections", c.name)} />}>
            <ArrowLeftIcon />
          </Button>
        </Tip>
        <h1 className="min-w-0 flex-1 truncate font-medium">{tr("{0} settings", c.name)}</h1>
        {(dirty || saving) && (
          <Button disabled={saving} onClick={save}>
            {saving ? tr("Saving…") : tr("Save changes")}
          </Button>
        )}
      </div>

      <Section
        title={tr("Fields")}
        action={
          <Button variant="outline" size="sm" onClick={add}>
            <PlusIcon data-icon="inline-start" />
            {tr("Add a field")}
          </Button>
        }
      >
        <div className="mb-3 flex flex-wrap gap-2">
          {OWN.map((n) => (
            <Tip key={n} label={n === "id" ? tr("Made for every record; never changes") : tr("Set by the server")}>
              <span tabIndex={0} className="inline-flex h-7 items-center rounded-md bg-muted px-2.5 font-mono text-xs text-muted-foreground">
                {n}
              </span>
            </Tip>
          ))}
        </div>
        <div className="grid divide-y rounded-lg border">
          {rows.map((r) => (
            <div key={r.key} className="grid gap-2 p-2">
              <div className="grid grid-cols-[minmax(0,1fr)_minmax(0,11rem)_3.5rem_auto] items-center gap-2">
                <Input className="font-mono text-xs md:text-xs" placeholder="name" aria-label={tr("Field name")} value={r.name} disabled={r.existing} onChange={(e) => change(r.key, { name: e.target.value })} />
                {r.existing ? (
                  <Badge variant="secondary" className="max-w-full justify-self-start truncate font-mono font-normal">
                    {r.type === "relation" ? `relation → ${r.relation}` : r.type}
                  </Badge>
                ) : (
                  <Select items={types} value={r.type} onValueChange={(v) => change(r.key, { type: v as string })}>
                    <SelectTrigger className="w-full font-mono text-xs" aria-label={tr("Type")}>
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
                )}
                <span className="flex items-center gap-1">
                {r.required && (
                  <Tip label={tr("Must have a value")}>
                    <AsteriskIcon className="size-4 text-destructive" aria-label={tr("Required")} />
                  </Tip>
                )}
                {r.immutable && (
                  <Tip label={tr("Set when the record is made; fixed after that")}>
                    <LockIcon className="size-4 text-muted-foreground" aria-label={tr("Write-once")} />
                  </Tip>
                )}
                {(r.visible || r.writable) && <EyeOffIcon className="size-4 text-muted-foreground" aria-label={tr("Has rules")} />}
                </span>
                <DropdownMenu>
                  <DropdownMenuTrigger render={<Button variant="ghost" size="icon" aria-label={tr("Options for {0}", r.name || tr("this field"))} />}>
                    <EllipsisIcon />
                  </DropdownMenuTrigger>
                  <DropdownMenuContent align="end">
                    <DropdownMenuCheckboxItem checked={r.required} onCheckedChange={(on) => change(r.key, { required: on })}>
                      {tr("Required")}
                    </DropdownMenuCheckboxItem>
                    <DropdownMenuCheckboxItem checked={r.immutable} onCheckedChange={(on) => change(r.key, { immutable: on })}>
                      {tr("Write-once")}
                    </DropdownMenuCheckboxItem>
                    {!r.existing && (
                      <DropdownMenuCheckboxItem checked={r.unique} onCheckedChange={(on) => change(r.key, { unique: on })}>
                        {tr("Unique")}
                      </DropdownMenuCheckboxItem>
                    )}
                    <DropdownMenuItem onClick={() => change(r.key, { rules: true })}>
                      <EyeIcon />
                      {tr("Who may see or change it")}
                    </DropdownMenuItem>
                    <DropdownMenuSeparator />
                    <DropdownMenuItem variant="destructive" onClick={() => setRows(rows.filter((x) => x.key !== r.key))}>
                      <Trash2Icon />
                      {tr("Remove {0}", r.name || tr("this field"))}
                    </DropdownMenuItem>
                  </DropdownMenuContent>
                </DropdownMenu>
              </div>
              {r.type === "select" && <TagInput value={r.values} onValueChange={(values) => change(r.key, { values })} placeholder={tr("Type a value, then Enter")} />}
              {r.type === "relation" && !r.existing && (
                <Select items={targets} value={r.relation || null} onValueChange={(v) => change(r.key, { relation: (v as string) ?? "" })}>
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
              {(r.rules || r.visible || r.writable) && <FieldRules visible={r.visible} writable={r.writable} onChange={(to) => change(r.key, to)} id={r.key} />}
            </div>
          ))}
        </div>
        {carriesIdentity(c) && (
          <div className="mt-4 grid gap-2">
            <p className="text-sm text-muted-foreground">
              {tr("Carried from {0}: the same person in every application that holds them, so the column is not this collection's to change. Who may read it, and who may set it, is.", String(c.extends ?? tr("the identity")))}
            </p>
            <div className="grid divide-y rounded-lg border">
              {CARRIED.map((n) => (
                <div key={n} className="grid gap-2 p-2">
                  <div className="flex items-center gap-2">
                    <span className="flex-1 font-mono text-sm">{n}</span>
                    <Badge variant="secondary" className="font-normal">
                      {tr("carried")}
                    </Badge>
                  </div>
                  <FieldRules
                    id={`carried-${n}`}
                    visible={carried[n]?.visible ?? ""}
                    writable={carried[n]?.writable ?? ""}
                    writableHint={n === "roles" ? tr("administrators only") : undefined}
                    onChange={(to) => setCarried({ ...carried, [n]: { ...(carried[n] ?? {}), ...to } })}
                  />
                </div>
              ))}
            </div>
          </div>
        )}
      </Section>

      <Section
        title={tr("API rules")}
        description={
          <>
            {tr("An empty rule means anyone; a rule left off entirely means only an administrator. Written in the filter language, with")} <code>@request.auth</code> {tr("for the caller.")}
          </>
        }
      >
        <div className="grid gap-2">
          {ACTIONS.map((action) => (
            <div key={action} className="flex items-center gap-2">
              <label htmlFor={`rule-${action}`} className="w-16 shrink-0 font-mono text-xs text-muted-foreground">
                {action}
              </label>
              <Input
                id={`rule-${action}`}
                className="min-w-0 flex-1 font-mono text-xs"
                spellCheck={false}
                autoCapitalize="off"
                autoComplete="off"
                placeholder={rules[action] === undefined ? tr("administrators only") : tr("anyone")}
                value={rules[action] ?? ""}
                onChange={(e) => setRules({ ...rules, [action]: e.target.value })}
              />
              <Tip label={tr("Remove the rule, leaving it to administrators only")}>
                <Button
                  variant="ghost"
                  size="icon"
                  aria-label={tr("Clear the {0} rule", action)}
                  onClick={() => {
                    const next = { ...rules }
                    delete next[action]
                    setRules(next)
                  }}
                >
                  <EraserIcon />
                </Button>
              </Tip>
            </div>
          ))}
        </div>
      </Section>

      <Section title={tr("History")} description={tr("Keep every change to every record: who made it, when and why, with each version restorable and lists readable as they stood at any date. Roughly doubles what a write stores.")}>
        <label className="flex items-center gap-3 text-sm">
          <Switch checked={Boolean(c.history)} onCheckedChange={history} />
          {tr("Keep history")}
        </label>
      </Section>

      {managed ? (
        <Section title={tr("Managed by Sluurp")} description={tr("This collection belongs to a feature: it goes when the form, page or feature it belongs to is deleted.")}>
          {null}
        </Section>
      ) : (
        <Section title={<span className="text-destructive">{tr("Delete this collection")}</span>} description={tr("The collection and every record in it. There is no undo.")}>
          <Button variant="destructive" className="w-fit" onClick={() => setDeleting(true)}>
            {tr("Delete collection")}
          </Button>
        </Section>
      )}
      {deleting && <DeleteCollection collection={c} onClose={() => setDeleting(false)} />}
    </Page>
  )
}

/** Who may see a field, and who may set it: two rules, a line each. */
function FieldRules({ id, visible, writable, writableHint, onChange }: { id: string; visible: string; writable: string; writableHint?: string; onChange: (to: { visible?: string; writable?: string }) => void }) {
  const line = (key: "visible" | "writable", label: string, hint: string, value: string) => (
    <div className="flex flex-wrap items-center gap-2">
      <label htmlFor={`${key}-${id}`} className="w-24 shrink-0 text-xs text-muted-foreground">
        {label}
      </label>
      <Input id={`${key}-${id}`} className="min-w-0 flex-1 basis-60 font-mono text-xs" spellCheck={false} autoCapitalize="off" autoComplete="off" placeholder={hint} value={value} onChange={(e) => onChange({ [key]: e.target.value })} />
    </div>
  )
  return (
    <div className="grid gap-2 rounded-md bg-muted/40 p-2">
      {line("visible", tr("visible to"), tr('everyone, such as @request.auth.roles ~ "staff"'), visible)}
      {line("writable", tr("writable by"), writableHint ?? tr("anyone who may write the record"), writable)}
    </div>
  )
}

/** Deleting a collection asks for its name, since there is no undo. */
function DeleteCollection({ collection: c, onClose }: { collection: Collection; onClose: () => void }) {
  const [typed, setTyped] = React.useState("")
  const [count] = useSignal(counts)
  const n = count.get(c.name)
  return (
    <FormDialog
      title={tr("Delete {0}", c.name)}
      description={tr("This deletes the collection and every record in it. There is no undo, and no snapshot is taken.")}
      saveLabel={tr("Delete this collection")}
      cancelLabel={tr("Cancel")}
      ready={typed.trim() === c.name}
      onOpenChange={(open) => !open && onClose()}
      onError={complain}
      onSave={async () => {
        if (typed.trim() !== c.name) throw new Error(tr("Type {0} to confirm.", c.name))
        await api().send(`/collections/${c.name}`, { method: "DELETE" })
        notify(tr("Collection {0} deleted", c.name))
        await loadCollections()
        go("collections")
        onClose()
      }}
    >
      {n ? <p className="text-sm">{n === 1 ? tr("1 record will be deleted.") : tr("{0} records will be deleted.", n)}</p> : null}
      <FormField>
        <FieldLabel htmlFor="delete-name">{tr("Type {0} to confirm", c.name)}</FieldLabel>
        <Input id="delete-name" autoComplete="off" placeholder={c.name} value={typed} onChange={(e) => setTyped(e.target.value)} />
        <FieldDescription>{tr("The name, exactly.")}</FieldDescription>
      </FormField>
    </FormDialog>
  )
}
