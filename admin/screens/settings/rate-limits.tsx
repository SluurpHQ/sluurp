/**
 * Rate limits: an ordered list of rules, the first match counting each request, per address. Saved as a whole,
 * since order is part of what the rules mean: a broad rule above a narrow one hides it. Off until turned on.
 */
import * as React from "react"
import { ChevronDownIcon, ChevronUpIcon, PlusIcon, Trash2Icon } from "lucide-react"

import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Switch } from "@/components/ui/switch"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { NumberInput } from "@/components/sluurp/number-input"
import { Tip } from "@/components/sluurp/tip"
import { api, complain, notify } from "../../session"
import { Section } from "../parts"
import { tr } from "../../i18n"

type Rule = { label: string; path: string; methods: string[]; audience: "all" | "guest" | "signed"; max: number; window: number }
type Ban = { ip: string; seconds: number; bans: number; last: string }

/** How long is left, in words: "14 min", "3 h". */
const left = (s: number) => (s >= 3600 ? `${Math.round(s / 3600)} h` : `${Math.max(1, Math.round(s / 60))} min`)

function Choice({ items, value, onChange, label, className }: { items: { value: string; label: string }[]; value: string; onChange: (v: string) => void; label: string; className?: string }) {
  return (
    <Select items={items} value={value} onValueChange={(v) => onChange(v as string)}>
      <SelectTrigger className={className} aria-label={label}>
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

export function RateLimitsSection() {
  const [enabled, setEnabled] = React.useState(false)
  const [rules, setRules] = React.useState<Rule[]>([])
  const [suggested, setSuggested] = React.useState<Rule[]>([])
  const [dirty, setDirty] = React.useState(false)
  const [scanners, setScanners] = React.useState(true)
  const [bans, setBans] = React.useState<Ban[]>([])
  React.useEffect(() => {
    api()
      .send("/rate-limits")
      .then((out: { enabled: boolean; rules: Rule[]; suggested?: Rule[]; scanners?: boolean; bans?: Ban[] }) => {
        setEnabled(out.enabled)
        setRules(out.rules)
        setSuggested(out.suggested ?? [])
        setScanners(out.scanners ?? true)
        setBans(out.bans ?? [])
      }, complain)
  }, [])
  const letIn = async (ip: string) => {
    try {
      await api().send(`/rate-limits/bans/${encodeURIComponent(ip)}`, { method: "DELETE" })
      setBans((b) => b.filter((x) => x.ip !== ip))
      notify(tr("{0} can come in again", ip))
    } catch (e) {
      complain(e)
    }
  }
  const edit = (next: Rule[]) => {
    setRules(next)
    setDirty(true)
  }
  const change = (i: number, to: Partial<Rule>) => edit(rules.map((r, j) => (j === i ? { ...r, ...to } : r)))
  const move = (i: number, by: number) => {
    const list = [...rules]
    const [rule] = list.splice(i, 1)
    list.splice(i + by, 0, rule!)
    edit(list)
  }
  const save = async () => {
    try {
      const out: { rules: Rule[] } = await api().send("/rate-limits", { method: "PUT", body: { enabled, rules, scanners } })
      setRules(out.rules)
      setDirty(false)
      notify(enabled ? tr("Rate limits saved: {0} rules in force", out.rules.length) : tr("Rate limits switched off"))
    } catch (e) {
      complain(e)
    }
  }
  const methods = [{ value: "any", label: tr("Any") }, ...["GET", "POST", "PATCH", "PUT", "DELETE"].map((m) => ({ value: m, label: m }))]
  const audiences = [
    { value: "all", label: tr("Anyone") },
    { value: "guest", label: tr("Guests") },
    { value: "signed", label: tr("Signed in") },
  ]

  return (
    <Section title={tr("Rate limits")} description={tr("Rules in order; the first that matches a request counts it, per address, and past its maximum the request is refused with 429. * is one path segment and ** at the end is everything below.")}>
      <div className="flex flex-wrap items-center gap-3 pb-3">
        <label className="flex items-center gap-2 text-sm">
          <Switch checked={enabled} onCheckedChange={(on) => (setEnabled(on), setDirty(true))} />
          {tr("Rate limits")}
        </label>
        <Tip label={tr("Refuse the bots that try paths like /.env or /wp-login.php: after a few, their address is shut out for a while, longer each time.")}>
          <label className="flex items-center gap-2 text-sm">
            <Switch checked={scanners} onCheckedChange={(on) => (setScanners(on), setDirty(true))} />
            {tr("Shut out scanners")}
          </label>
        </Tip>
        <span className="flex-1" />
        {suggested.length > 0 && !rules.length && (
          <Button variant="outline" size="sm" onClick={() => edit([...suggested])}>
            {tr("Start from the suggestions")}
          </Button>
        )}
        <Button variant="outline" size="sm" onClick={() => edit([...rules, { label: "", path: "/api/**", methods: [], audience: "all", max: 100, window: 60 }])}>
          <PlusIcon data-icon="inline-start" />
          {tr("Add a rule")}
        </Button>
        <Button size="sm" disabled={!dirty} onClick={save}>
          {tr("Save changes")}
        </Button>
      </div>
      {rules.length ? (
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>{tr("Label")}</TableHead>
              <TableHead>{tr("Path")}</TableHead>
              <TableHead>{tr("Method")}</TableHead>
              <TableHead>{tr("Who")}</TableHead>
              <TableHead>{tr("Allowed")}</TableHead>
              <TableHead>
                <span className="sr-only">{tr("Order and remove")}</span>
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {rules.map((r, i) => (
              <TableRow key={i}>
                <TableCell>
                  <Input className="min-w-32" aria-label={tr("Label")} placeholder={tr("What it is for")} value={r.label} onChange={(e) => change(i, { label: e.target.value })} />
                </TableCell>
                <TableCell>
                  <Input className="min-w-32 font-mono text-xs" aria-label={tr("Path")} value={r.path} onChange={(e) => change(i, { path: e.target.value })} />
                </TableCell>
                <TableCell>
                  <Choice className="w-28" label={tr("Method")} items={methods} value={r.methods[0] ?? "any"} onChange={(v) => change(i, { methods: v === "any" ? [] : [v] })} />
                </TableCell>
                <TableCell>
                  <Choice className="w-32" label={tr("Who")} items={audiences} value={r.audience} onChange={(v) => change(i, { audience: v as Rule["audience"] })} />
                </TableCell>
                <TableCell>
                  <span className="inline-flex items-center gap-1 text-sm whitespace-nowrap">
                    <NumberInput className="w-20" min={1} aria-label={tr("Maximum")} value={r.max} onValueChange={(n) => change(i, { max: n })} />
                    {tr("per")}
                    <NumberInput className="w-20" min={1} aria-label={tr("Seconds")} value={r.window} onValueChange={(n) => change(i, { window: n })} />s
                  </span>
                </TableCell>
                <TableCell className="text-right whitespace-nowrap">
                  <Tip label={tr("Move up")}>
                    <Button variant="ghost" size="icon" aria-label={tr("Move up")} disabled={i === 0} onClick={() => move(i, -1)}>
                      <ChevronUpIcon />
                    </Button>
                  </Tip>
                  <Tip label={tr("Move down")}>
                    <Button variant="ghost" size="icon" aria-label={tr("Move down")} disabled={i === rules.length - 1} onClick={() => move(i, 1)}>
                      <ChevronDownIcon />
                    </Button>
                  </Tip>
                  <Tip label={tr("Remove")}>
                    <Button variant="ghost" size="icon" aria-label={tr("Remove {0}", r.label || r.path)} onClick={() => edit(rules.filter((_, j) => j !== i))}>
                      <Trash2Icon />
                    </Button>
                  </Tip>
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      ) : (
        <p className="text-sm text-muted-foreground">{tr("No rules. Every request is let through, however many there are.")}</p>
      )}
      {bans.length > 0 && (
        <Table className="mt-3">
          <TableHeader>
            <TableRow>
              <TableHead>{tr("Shut out")}</TableHead>
              <TableHead>{tr("Last asked for")}</TableHead>
              <TableHead>{tr("Time left")}</TableHead>
              <TableHead>
                <span className="sr-only">{tr("Let in")}</span>
              </TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {bans.map((b) => (
              <TableRow key={b.ip}>
                <TableCell className="font-mono text-xs">{b.ip}</TableCell>
                <TableCell className="max-w-64 truncate font-mono text-xs text-muted-foreground">{b.last}</TableCell>
                <TableCell className="text-sm whitespace-nowrap tabular-nums">
                  {left(b.seconds)}
                  {b.bans > 1 ? ` · ${tr("{0} times", b.bans)}` : ""}
                </TableCell>
                <TableCell className="text-right">
                  <Button variant="outline" size="sm" onClick={() => letIn(b.ip)}>
                    {tr("Let in")}
                  </Button>
                </TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      )}
    </Section>
  )
}
