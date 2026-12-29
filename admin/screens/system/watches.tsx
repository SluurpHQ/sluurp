/**
 * The server's measures looked at once a minute, and an alert (raised, and mailed) when one is above a line or
 * unusual against the hour before (see `src/watch.rs`).
 */
import * as React from "react"
import { PlusIcon, Trash2Icon } from "lucide-react"

import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Tip } from "@/components/sluurp/tip"
import { api, complain, notify } from "../../session"
import { tr } from "../../i18n"

type Rule = { measure: string; minutes: number; above: number | null; unusual: boolean }

const measures = () => [
  { value: "avgMs", label: tr("Mean response time (ms)") },
  { value: "maxMs", label: tr("Slowest response (ms)") },
  { value: "requests", label: tr("Requests a minute") },
  { value: "errors", label: tr("Server errors a minute") },
  { value: "errorRate", label: tr("Share of requests failing (%)") },
]
const ways = () => [
  { value: "above", label: tr("above") },
  { value: "unusual", label: tr("unusual") },
]

function Choice({ items, value, onChange, className }: { items: { value: string; label: string }[]; value: string; onChange: (v: string) => void; className?: string }) {
  return (
    <Select items={items} value={value} onValueChange={(v) => onChange(v as string)}>
      <SelectTrigger className={className}>
        <SelectValue />
      </SelectTrigger>
      <SelectContent><SelectGroup>
        {items.map((i) => (
          <SelectItem key={i.value} value={i.value}>
            {i.label}
          </SelectItem>
        ))}
      </SelectGroup></SelectContent>
    </Select>
  )
}

export function Watches() {
  const [email, setEmail] = React.useState("")
  const [rules, setRules] = React.useState<Rule[] | null>(null)
  React.useEffect(() => {
    api()
      .send("/admin/watches")
      .then((w: { email?: string; rules?: Rule[] }) => {
        setEmail(w.email ?? "")
        setRules((w.rules ?? []).map((r) => ({ ...r, above: r.above ?? null, unusual: !!r.unusual })))
      }, complain)
  }, [])
  if (!rules) return <p className="text-sm text-muted-foreground">{tr("Loading…")}</p>
  const change = (i: number, to: Partial<Rule>) => setRules(rules.map((r, k) => (k === i ? { ...r, ...to } : r)))
  const save = () =>
    api()
      .send("/admin/watches", { method: "PUT", body: { email: email.trim(), rules } })
      .then(() => notify(tr("Watches saved")), complain)

  return (
    <div className="grid gap-3">
      <div className="grid gap-1.5 sm:max-w-sm">
        <Label htmlFor="watch-mail">{tr("Mail alerts to")}</Label>
        <Input id="watch-mail" type="email" placeholder="you@example.com" value={email} onChange={(e) => setEmail(e.target.value)} />
      </div>
      {rules.map((r, i) => (
        <div key={i} className="flex flex-wrap items-center gap-2 text-sm">
          <Choice className="w-60" items={measures()} value={r.measure} onChange={(v) => change(i, { measure: v })} />
          <span className="text-muted-foreground">{tr("over the last")}</span>
          <Input type="number" min={1} className="w-16" value={r.minutes} onChange={(e) => change(i, { minutes: Math.max(1, Number(e.target.value) || 1) })} />
          <span className="text-muted-foreground">{tr("min is")}</span>
          <Choice className="w-32" items={ways()} value={r.unusual ? "unusual" : "above"} onChange={(v) => change(i, { unusual: v === "unusual", above: v === "unusual" ? null : (r.above ?? 0) })} />
          {!r.unusual && <Input type="number" className="w-24" value={r.above ?? ""} onChange={(e) => change(i, { above: Number(e.target.value) || 0 })} />}
          <Tip label={tr("Remove")}>
            <Button size="icon" variant="ghost" aria-label={tr("Remove")} onClick={() => setRules(rules.filter((_, k) => k !== i))}>
              <Trash2Icon />
            </Button>
          </Tip>
        </div>
      ))}
      <div className="flex gap-2">
        <Button variant="outline" onClick={() => setRules([...rules, { measure: "avgMs", minutes: 5, above: 200, unusual: false }])}>
          <PlusIcon data-icon="inline-start" />
          {tr("Add a watch")}
        </Button>
        <Button onClick={save}>{tr("Save")}</Button>
      </div>
    </div>
  )
}
