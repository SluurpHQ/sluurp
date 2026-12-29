/**
 * Environment: the app's configuration in each environment, where every value comes from, what `.env.example`
 * expects, and what is wrong. Secrets are shown masked and kept encrypted; values set here are kept per environment,
 * below the process's own variables (see `src/config.rs`).
 */
import * as React from "react"
import { CircleXIcon, InfoIcon, LockIcon, PlusIcon } from "lucide-react"
import { cn } from "cn"

import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Switch } from "@/components/ui/switch"
import { FormDialog } from "@/components/sluurp/form-dialog"
import { Tip } from "@/components/sluurp/tip"
import { api, complain, notify, say } from "../session"
import { HeaderSlot } from "../header-slot"
import { ask } from "../shell/ask"
import { Page, Section } from "./parts"
import { tr } from "../i18n"

type Row = { name: string; value: string; secret: boolean; encrypted: boolean; broken: string | null; from: string; over: string[]; public: boolean; expected: boolean }
type Problem = { name: string; level: "error" | "warning" | "info"; says: string }
type Expected = { name: string; about: string; required: boolean; secret: boolean }
type State = { running: string; env: string; envs: string[]; values: Row[]; expected: Expected[]; problems: Problem[]; key: "environment" | "file" }

const LEVEL = { error: "text-destructive", warning: "text-amber-800 dark:text-amber-300", info: "text-muted-foreground" }
const SECRETISH = /SECRET|TOKEN|PASSWORD|KEY|PRIVATE|DSN/i

export function EnvironmentScreen() {
  const [s, setS] = React.useState<State | null>(null)
  const [env, setEnv] = React.useState("")
  const [editing, setEditing] = React.useState<{ name: string; secret: boolean } | null>(null)

  const load = React.useCallback(
    () => api().send(`/admin/environment${env ? `?env=${encodeURIComponent(env)}` : ""}`).then((got: State) => {
      setS(got)
      if (!env) setEnv(got.env)
    }, complain),
    [env],
  )
  React.useEffect(() => void load(), [load])

  const unset = async (name: string) => {
    if (!(await ask(tr("Take {0} away from {1}?", name, env), { body: tr("Its .env files and the server's environment keep theirs."), yes: tr("Unset") }))) return
    try {
      await api().send("/admin/environment", { method: "PUT", body: { env, name, value: null } })
      await load()
    } catch (e) {
      complain(e)
    }
  }

  if (!s) return <Page><p className="p-2 text-sm text-muted-foreground">{tr("Loading…")}</p></Page>
  const envs = s.envs.map((e) => ({ value: e, label: e === s.running ? tr("{0} (this server)", e) : e }))
  return (
    <Page>
      {/* The environment and a new value in the header bar, as the first admin had them. */}
      <HeaderSlot>
        <Select items={envs} value={env} onValueChange={(v) => setEnv(v as string)}>
          <SelectTrigger className="w-36 sm:w-56" aria-label={tr("Environment")}>
            <SelectValue />
          </SelectTrigger>
          <SelectContent><SelectGroup>
            {envs.map((e) => (
              <SelectItem key={e.value} value={e.value}>
                {e.label}
              </SelectItem>
            ))}
          </SelectGroup></SelectContent>
        </Select>
        <Button size="sm" onClick={() => setEditing({ name: "", secret: false })}>
          <PlusIcon data-icon="inline-start" />
          {tr("Value")}
        </Button>
      </HeaderSlot>

      <Section title={tr("Checks")} description={tr("This server runs as {0}. Values come from .env, .env.{1}, the .local files, values set here, and the server's own environment, each over the one before.", s.running, s.env)}>
        {s.problems.length ? (
          <ul className="flex flex-col gap-2 text-sm">
            {s.problems.map((p) => (
              <li key={p.name + p.says} className={cn("flex items-start gap-2", LEVEL[p.level])}>
                {p.level === "error" ? <CircleXIcon className="mt-0.5 size-4 shrink-0" /> : <InfoIcon className="mt-0.5 size-4 shrink-0" />}
                <span>{p.says}</span>
              </li>
            ))}
          </ul>
        ) : (
          <p className="text-sm">{tr("Nothing wrong: every value .env.example asks for is set.")}</p>
        )}
        <p className="mt-3 text-xs text-muted-foreground">
          {s.key === "environment" ? tr("Secrets are encrypted with SLUURP_MASTER_KEY, from the server's environment.") : tr("Secrets are encrypted with master.key in the data directory. In production, give the key as SLUURP_MASTER_KEY instead.")}
        </p>
      </Section>

      <Section title={tr("Values in {0}", s.env)}>
        {!s.values.length ? (
          <p className="text-sm text-muted-foreground">{tr("None set for {0} yet. “Value” adds one.", s.env)}</p>
        ) : (
          // Rows, not a table: on a phone each value keeps to the width, cut short rather than scrolled.
          <ul className="@container flex flex-col divide-y rounded-lg border text-sm">
            {s.values.map((r) => (
              <li key={r.name} className="grid min-w-0 gap-1 px-3 py-2.5 @[40rem]:grid-cols-[minmax(0,14rem)_minmax(0,1fr)_minmax(0,12rem)_auto] @[40rem]:items-center @[40rem]:gap-3">
                <div className="flex min-w-0 items-center gap-2">
                  <span className="truncate font-mono text-xs font-medium">{r.name}</span>
                  {r.public && <Badge variant="outline">{tr("in the browser")}</Badge>}
                </div>
                <div className="flex min-w-0 items-center gap-1 font-mono text-xs">
                  {r.encrypted && (
                    <Tip label={tr("Kept encrypted")}>
                      <LockIcon className="size-3.5 shrink-0 text-muted-foreground" />
                    </Tip>
                  )}
                  <span className="truncate">{r.broken ? <span className="text-destructive">{tr("cannot be read")}</span> : r.value}</span>
                </div>
                <div className="truncate text-xs text-muted-foreground">
                  {r.from}
                  {r.over.length > 0 && tr(" (over {0})", r.over.join(", "))}
                </div>
                <div className="flex gap-1 @[40rem]:justify-end">
                  <Button variant="outline" size="sm" onClick={() => setEditing({ name: r.name, secret: r.secret })}>
                    {tr("Set")}
                  </Button>
                  {r.from === "admin" && (
                    <Button variant="ghost" size="sm" onClick={() => unset(r.name)}>
                      {tr("Unset")}
                    </Button>
                  )}
                </div>
              </li>
            ))}
          </ul>
        )}
      </Section>

      {s.expected.length > 0 && (
        <Section title={tr("What the app expects")} description={tr("From .env.example: each name with a comment above it saying what it is, and required or secret where it is.")}>
          <ul className="flex flex-col divide-y rounded-lg border text-sm">
            {s.expected.map((x) => (
              <li key={x.name} className="flex flex-wrap items-center gap-2 px-3 py-2">
                <span className="font-mono text-xs">{x.name}</span>
                {x.required && <Badge variant="secondary">{tr("required")}</Badge>}
                {x.secret && <Badge variant="secondary">{tr("secret")}</Badge>}
                <span className="min-w-0 flex-1 text-xs text-muted-foreground">{x.about}</span>
              </li>
            ))}
          </ul>
        </Section>
      )}

      {editing && <ValueDialog env={env} name={editing.name} secretAtFirst={editing.secret} onDone={(saved) => (setEditing(null), saved && load())} />}
    </Page>
  )
}

/** A value to set in one environment: its name (new ones only), the value, and whether it is a secret. */
function ValueDialog({ env, name, secretAtFirst, onDone }: { env: string; name: string; secretAtFirst: boolean; onDone: (saved: boolean) => void }) {
  const [n, setN] = React.useState(name)
  const [v, setV] = React.useState("")
  const [secret, setSecret] = React.useState(secretAtFirst || SECRETISH.test(name))
  return (
    <FormDialog
      title={name ? tr("Set {0}", name) : tr("A value")}
      onOpenChange={(open) => !open && onDone(false)}
      onError={complain}
      saveLabel={tr("Save")}
      cancelLabel={tr("Cancel")}
      onSave={async () => {
        const out: { name: string; env: string; overriddenByProcess?: boolean } = await api().send("/admin/environment", { method: "PUT", body: { env, name: n.trim(), value: v, secret } })
        if (out.overriddenByProcess) say({ message: tr("Saved, but the server's own {0} still wins over it", out.name), kind: "info" })
        else notify(tr("{0} saved in {1}", out.name, out.env))
        onDone(true)
      }}
    >
      <div className="grid gap-1.5">
        <Label htmlFor="env-name">{tr("Name")}</Label>
        <Input
          id="env-name"
          className="font-mono"
          value={n}
          placeholder="STRIPE_KEY"
          disabled={!!name}
          onChange={(e) => {
            const up = e.target.value.toUpperCase()
            setN(up)
            if (SECRETISH.test(up)) setSecret(true)
          }}
        />
      </div>
      <div className="grid gap-1.5">
        <Label htmlFor="env-value">{tr("Value")}</Label>
        <Input id="env-value" className="font-mono" type={secret ? "password" : "text"} autoComplete="off" value={v} onChange={(e) => setV(e.target.value)} />
        <p className="text-xs text-muted-foreground">{tr("For {0} only. A variable set in the server's own environment still wins over it.", env)}</p>
      </div>
      <label className="flex items-center gap-2 text-sm">
        <Switch checked={secret} onCheckedChange={setSecret} />
        {tr("Secret: kept encrypted, never shown again")}
      </label>
    </FormDialog>
  )
}
