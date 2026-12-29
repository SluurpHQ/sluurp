/**
 * Storage: how much the project may hold, how much each person may, and the exceptions. A person's own allowance
 * comes first, then the first rule they pass (in the rules' language over the uploader), then the default.
 */
import * as React from "react"
import { PlusIcon, Trash2Icon } from "lucide-react"

import { Button } from "@/components/ui/button"
import { Combobox, ComboboxContent, ComboboxEmpty, ComboboxInput, ComboboxItem, ComboboxList } from "@/components/ui/combobox"
import { Field, FieldDescription, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { Tip } from "@/components/sluurp/tip"
import { api, collections, complain, notify } from "../../session"
import { Section } from "../parts"
import { tr } from "../../i18n"

type Person = { person: string; used: number; usedText: string; quota: number | null; quotaText: string | null }
type Rule = { rule: string; quotaText: string }
type PerPerson = { defaultText?: string; items: Person[]; rules?: Rule[] }
type Place = { dir: string; freeText?: string; totalText?: string; bucket?: { name: string } }

/** A size box that saves on Enter and when it is left, only when changed. */
function SizeBox({ value, onSave, placeholder, id, label }: { value: string; onSave: (v: string) => void; placeholder: string; id?: string; label?: string }) {
  const [text, setText] = React.useState(value)
  React.useEffect(() => setText(value), [value])
  const commit = () => text !== value && onSave(text)
  return <Input id={id} aria-label={label} className="w-32" placeholder={placeholder} value={text} onChange={(e) => setText(e.target.value)} onBlur={commit} onKeyDown={(e) => e.key === "Enter" && (e.preventDefault(), commit())} />
}

function Remove({ label, onClick }: { label: string; onClick: () => void }) {
  return (
    <Tip label={label}>
      <Button variant="ghost" size="icon-sm" aria-label={label} className="text-muted-foreground" onClick={onClick}>
        <Trash2Icon />
      </Button>
    </Tip>
  )
}

export function StorageSection() {
  const [used, setUsed] = React.useState("")
  const [place, setPlace] = React.useState<Place | null>(null)
  const [quota, setQuota] = React.useState("")
  const [per, setPer] = React.useState<PerPerson>({ items: [] })
  const [names, setNames] = React.useState(new Map<string, string>())
  const [adding, setAdding] = React.useState<string | null>(null)
  const [rules, setRules] = React.useState<Rule[]>([])

  const took = (p: PerPerson) => {
    setPer(p)
    setRules((p.rules ?? []).map((r) => ({ rule: r.rule, quotaText: r.quotaText })))
  }
  React.useEffect(() => {
    void (async () => {
      try {
        const [project, people] = await Promise.all([api().send("/storage"), api().send("/storage/people")])
        setUsed(project.usedText)
        setPlace(project.place ?? null)
        setQuota(project.quotaText ?? "")
        took(people)
        // Names where there is an identity collection to find them in; ids where not.
        const list = collections.peek().some((c) => c.name === "users") ? await api().collection("users").listAll().catch(() => []) : []
        setNames(new Map(list.map((u: any) => [u.id, [u.first_name, u.family_name].filter(Boolean).join(" ") || u.name || u.email || u.id])))
      } catch (e) {
        complain(e)
      }
    })()
  }, [])
  const nameOf = (id: string) => names.get(id) ?? id
  const run = (work: () => Promise<void>) => work().catch(complain)

  const saveProject = (v: string) =>
    run(async () => {
      const out = await api().send("/storage", { method: "POST", body: { quota: v } })
      setQuota(out.quotaText ?? "")
      notify(out.quotaText ? tr("The project may hold {0}", out.quotaText) : tr("No limit for the project"))
    })
  const saveDefault = (v: string) =>
    run(async () => {
      const out = await api().send("/storage/people", { method: "PUT", body: { quota: v } })
      took(out)
      notify(out.defaultText ? tr("Everybody may upload {0}", out.defaultText) : tr("No limit per person"))
    })
  const savePerson = (person: string, v: string) =>
    run(async () => {
      took(await api().send(`/storage/people/${encodeURIComponent(person)}`, { method: "PUT", body: { quota: v } }))
      setAdding(null)
      notify(v ? tr("{0} may upload {1}", nameOf(person), v) : tr("{0} is on the default", nameOf(person)))
    })
  const saveRules = (next: Rule[]) =>
    run(async () => {
      took(await api().send("/storage/rules", { method: "PUT", body: { rules: next.map((r) => ({ rule: r.rule, quota: r.quotaText })) } }))
      notify(tr("Storage rules saved"))
    })

  const own = per.items.filter((p) => p.quota !== null)
  const choices = [...names].filter(([id]) => !own.some((p) => p.person === id)).map(([id]) => id)
  const heaviest = [...per.items].filter((p) => p.used > 0).sort((a, b) => b.used - a.used).slice(0, 5)

  return (
    <Section title={tr("Storage")} description={tr("Every upload counts against the project and against whoever made it. Write a size, such as 2 GB, or leave a box empty for no limit.")}>
      <div className="grid gap-4">
        <div className="flex flex-wrap gap-4">
          <Field className="w-auto">
            <FieldLabel htmlFor="project-quota">{tr("The project")}</FieldLabel>
            <SizeBox id="project-quota" value={quota} onSave={saveProject} placeholder={tr("No limit")} />
            <FieldDescription>{tr("{0} used", used)}</FieldDescription>
          </Field>
          <Field className="w-auto">
            <FieldLabel htmlFor="person-default">{tr("Each person, by default")}</FieldLabel>
            <SizeBox id="person-default" value={per.defaultText ?? ""} onSave={saveDefault} placeholder={tr("No limit")} />
          </Field>
        </div>
        {place && (
          <p className="text-sm text-muted-foreground">
            {place.freeText ? tr("Files are kept in {0}, with {1} free of {2}.", place.dir, place.freeText, place.totalText ?? "") : tr("Files are kept in {0}.", place.dir)}{" "}
            {place.bucket ? tr("Each is copied to the S3 bucket {0} too.", place.bucket.name) : tr("Set SLUURP_FILES to keep them elsewhere, or add an S3 bucket to share them between servers.")}
          </p>
        )}
        <div className="grid gap-2">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <p className="text-sm font-medium">{tr("Exceptions")}</p>
            <div className="flex flex-wrap gap-2">
              <Combobox items={choices} value={adding} onValueChange={(v) => setAdding((v as string) || null)} itemToStringLabel={(id: string) => nameOf(id)}>
                <ComboboxInput className="w-44" placeholder={tr("A person…")} />
                <ComboboxContent>
                  <ComboboxEmpty>{tr("Nobody matches that")}</ComboboxEmpty>
                  <ComboboxList>
                    {(id: string) => (
                      <ComboboxItem key={id} value={id}>
                        {nameOf(id)}
                      </ComboboxItem>
                    )}
                  </ComboboxList>
                </ComboboxContent>
              </Combobox>
              <Button variant="outline" onClick={() => setRules([...rules, { rule: "", quotaText: "" }])}>
                <PlusIcon data-icon="inline-start" />
                {tr("A rule")}
              </Button>
            </div>
          </div>
          {!own.length && !rules.length && !adding ? (
            <p className="text-sm text-muted-foreground">{tr("None: everybody is on the default.")}</p>
          ) : (
            <Table>
              <TableHeader>
                <TableRow>
                  <TableHead>{tr("Who")}</TableHead>
                  <TableHead>{tr("Allowance")}</TableHead>
                  <TableHead className="w-10">
                    <span className="sr-only">{tr("Remove")}</span>
                  </TableHead>
                </TableRow>
              </TableHeader>
              <TableBody>
                {adding && !own.some((p) => p.person === adding) && (
                  <TableRow>
                    <TableCell>{nameOf(adding)}</TableCell>
                    <TableCell>
                      <SizeBox value="" onSave={(v) => savePerson(adding, v)} placeholder={tr("such as 2 GB")} label={tr("Allowance for {0}", nameOf(adding))} />
                    </TableCell>
                    <TableCell>
                      <Remove label={tr("Cancel")} onClick={() => setAdding(null)} />
                    </TableCell>
                  </TableRow>
                )}
                {own.map((p) => (
                  <TableRow key={p.person}>
                    <TableCell>
                      {nameOf(p.person)} <span className="text-xs text-muted-foreground">{`· ${tr("{0} used", p.usedText)}`}</span>
                    </TableCell>
                    <TableCell>
                      <SizeBox value={p.quotaText ?? ""} onSave={(v) => savePerson(p.person, v)} placeholder={tr("Default")} label={tr("Allowance for {0}", nameOf(p.person))} />
                    </TableCell>
                    <TableCell>
                      <Remove label={tr("Back to the default")} onClick={() => savePerson(p.person, "")} />
                    </TableCell>
                  </TableRow>
                ))}
                {rules.map((r, i) => (
                  <RuleRow key={i} rule={r} onSave={(next) => saveRules(rules.map((x, j) => (j === i ? next : x)))} onRemove={() => saveRules(rules.filter((_, j) => j !== i))} />
                ))}
              </TableBody>
            </Table>
          )}
        </div>
        {heaviest.length > 0 && (
          <div className="grid gap-2">
            <p className="text-sm font-medium">{tr("Using the most")}</p>
            <Table>
              <TableBody>
                {heaviest.map((p) => (
                  <TableRow key={p.person}>
                    <TableCell>{nameOf(p.person)}</TableCell>
                    <TableCell className="text-right tabular-nums">{p.usedText}</TableCell>
                  </TableRow>
                ))}
              </TableBody>
            </Table>
          </div>
        )}
      </div>
    </Section>
  )
}

function RuleRow({ rule, onSave, onRemove }: { rule: Rule; onSave: (r: Rule) => void; onRemove: () => void }) {
  const [text, setText] = React.useState(rule.rule)
  const commit = (size = rule.quotaText) => text.trim() && size.trim() && (text !== rule.rule || size !== rule.quotaText) && onSave({ rule: text, quotaText: size })
  return (
    <TableRow>
      <TableCell>
        <Input className="font-mono text-xs" aria-label={tr("Rule")} placeholder={'@request.auth.roles ~ "staff"'} value={text} onChange={(e) => setText(e.target.value)} onBlur={() => commit()} onKeyDown={(e) => e.key === "Enter" && commit()} />
      </TableCell>
      <TableCell>
        <SizeBox value={rule.quotaText} onSave={(v) => commit(v)} placeholder={tr("such as 5 GB")} label={tr("Allowance for the rule")} />
      </TableCell>
      <TableCell>
        <Remove label={tr("Remove the rule")} onClick={onRemove} />
      </TableCell>
    </TableRow>
  )
}
