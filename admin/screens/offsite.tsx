/**
 * Offsite: encrypted copies of the backups in S3-compatible storage (Cloudflare R2, AWS S3, Backblaze…), copied after
 * each scheduled backup or now, checked, and fetched back to restore. The secret and the passphrase never come back
 * from the server: their boxes say whether one is kept, and a blank box keeps it.
 */
import * as React from "react"
import { EllipsisIcon } from "lucide-react"

import { Button } from "@/components/ui/button"
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { Switch } from "@/components/ui/switch"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { Tip } from "@/components/sluurp/tip"
import { api, complain, notify } from "../session"
import { fmt } from "../format"
import { Section } from "./parts"
import { tr } from "../i18n"
import { pageLanguage } from "@/lib/locale"

type Settings = {
  enabled: boolean
  endpoint: string
  region: string
  bucket: string
  prefix: string
  accessKeyId: string
  hasSecret: boolean
  hasPassphrase: boolean
  usable: boolean
  /** What the server's environment sets, which this screen cannot change. */
  environment: string[]
}
type LastRun = { at: string; ok: boolean; message: string }
type Status = { copy?: LastRun; last_copied?: string; verify?: LastRun; fetch?: LastRun }
type State = { settings: Settings; status: Status; running: string | null }
type Copy = { name: string; reason: string; created_at: string; copied_at: string; bytes: number; stored: number; projects: string[] }
type Text = "endpoint" | "region" | "bucket" | "prefix" | "accessKeyId"

const when = (iso?: string) => {
  if (!iso) return "—"
  const d = new Date(iso)
  const year = d.getFullYear() === new Date().getFullYear() ? undefined : "numeric"
  return d.toLocaleString(pageLanguage(), { day: "numeric", month: "short", year, hour: "2-digit", minute: "2-digit" })
}

// Kept out of password managers: these are a storage service's keys, not this person's sign-in.
const unmanaged = { autoComplete: "off", "data-1p-ignore": true, "data-lpignore": "true", "data-bwignore": true } as const

function Field({ id, label, hint, children }: { id: string; label: string; hint?: string; children: React.ReactNode }) {
  return (
    <div className="grid min-w-0 content-start gap-1.5">
      <Label htmlFor={id}>{label}</Label>
      {children}
      {hint && <p className="text-xs text-muted-foreground">{hint}</p>}
    </div>
  )
}

function Last({ label, run }: { label: string; run?: LastRun }) {
  if (!run) return null
  return (
    <p className="text-sm">
      <span className="text-muted-foreground">{tr("{0} {1}:", label, when(run.at))} </span>
      <span className={run.ok ? "" : "text-destructive"}>{run.message}</span>
    </p>
  )
}

/** The Offsite settings and the copies offsite; `onFetched` reloads the backups here after a fetch. */
export function OffsiteSections({ onFetched }: { onFetched: () => void }) {
  const [state, setState] = React.useState<State | null>(null)
  const [form, setForm] = React.useState<Pick<Settings, Text | "enabled"> | null>(null)
  const [secret, setSecret] = React.useState("")
  const [passphrase, setPassphrase] = React.useState("")
  const [copies, setCopies] = React.useState<Copy[] | null>(null)
  const [listError, setListError] = React.useState("")
  const [saving, setSaving] = React.useState(false)

  const loadList = React.useCallback(async (usable: boolean) => {
    setListError("")
    if (!usable) return setCopies([])
    try {
      setCopies((await api().send("/backups/offsite/list")).items)
    } catch (e) {
      setCopies([])
      setListError(e instanceof Error ? e.message : String(e))
    }
  }, [])

  const take = React.useCallback((s: State) => {
    setState(s)
    setForm({ enabled: s.settings.enabled, endpoint: s.settings.endpoint, region: s.settings.region, bucket: s.settings.bucket, prefix: s.settings.prefix, accessKeyId: s.settings.accessKeyId })
  }, [])

  React.useEffect(() => {
    api()
      .send("/backups/offsite")
      .then((s: State) => {
        take(s)
        return loadList(s.settings.usable)
      })
      .catch(complain)
  }, [take, loadList])

  // A job runs on after the server answers: asked about until it ends, then said.
  const running = state?.running ?? null
  React.useEffect(() => {
    if (!running) return
    const timer = setTimeout(async () => {
      try {
        const s: State = await api().send("/backups/offsite")
        setState(s)
        if (s.running) return
        const last = running === "copying" ? s.status.copy : running === "checking" ? s.status.verify : s.status.fetch
        if (last) (last.ok ? notify : complain)(last.message)
        await loadList(s.settings.usable)
        if (running !== "checking") onFetched()
      } catch (e) {
        complain(e)
      }
    }, 1000)
    return () => clearTimeout(timer)
  }, [state, running, loadList, onFetched])

  if (!state || !form) return null
  const fixed = (name: string) => state.settings.environment.includes(name)
  const edit = (name: Text) => (e: React.ChangeEvent<HTMLInputElement>) => setForm({ ...form, [name]: e.target.value })
  const text = (name: Text, label: string, example?: string) => (
    <Field id={`offsite-${name}`} label={label} hint={fixed(name) ? tr("Set in the server's environment.") : undefined}>
      <Input id={`offsite-${name}`} {...unmanaged} disabled={fixed(name)} placeholder={example} value={form[name]} onChange={edit(name)} />
    </Field>
  )
  const secretBox = (name: "secretAccessKey" | "passphrase", label: string, kept: boolean, value: string, set: (v: string) => void, hint?: string) => (
    <Field id={`offsite-${name}`} label={label} hint={fixed(name) ? tr("Set in the server's environment.") : hint}>
      <Input id={`offsite-${name}`} type="password" {...unmanaged} autoComplete="new-password" disabled={fixed(name)} placeholder={kept ? tr("unchanged") : ""} value={value} onChange={(e) => set(e.target.value)} />
    </Field>
  )

  const save = async () => {
    setSaving(true)
    try {
      const patch: Record<string, unknown> = { enabled: form.enabled }
      for (const name of ["endpoint", "region", "bucket", "prefix", "accessKeyId"] as Text[]) if (!fixed(name)) patch[name] = form[name]
      // A blank box keeps what is kept: it was never filled with it.
      if (secret) patch.secretAccessKey = secret
      if (passphrase) patch.passphrase = passphrase
      const s: State = await api().send("/backups/offsite", { method: "PUT", body: patch })
      take(s)
      setSecret("")
      setPassphrase("")
      notify(tr("Offsite settings saved"))
      await loadList(s.settings.usable)
    } catch (e) {
      complain(e)
    } finally {
      setSaving(false)
    }
  }
  const start = async (path: string, body: object) => {
    try {
      const { running }: { running: string } = await api().send(`/backups/offsite/${path}`, { method: "POST", body })
      setState({ ...state, running })
    } catch (e) {
      complain(e)
    }
  }
  const { status, settings } = state

  return (
    <>
      <Section
        title={tr("Offsite")}
        description={tr("Encrypted copies in S3-compatible storage, such as Cloudflare R2 or AWS S3. Only what changed is sent, and copies are never deleted or replaced. Keep the passphrase in your own records: without it, no copy can be read.")}
      >
        <form
          className="grid max-w-3xl gap-4"
          onSubmit={(e) => {
            e.preventDefault()
            void save()
          }}
        >
          <div className="grid gap-4 sm:grid-cols-[1fr_8rem]">
            {text("endpoint", tr("Endpoint"), "https://<account>.r2.cloudflarestorage.com")}
            {text("region", tr("Region"), "auto")}
          </div>
          <div className="grid gap-4 sm:grid-cols-2">
            {text("bucket", tr("Bucket"), "backups")}
            {text("prefix", tr("Folder"), tr("Optional"))}
          </div>
          <div className="grid gap-4 sm:grid-cols-2">
            {text("accessKeyId", tr("Access key ID"))}
            {secretBox("secretAccessKey", tr("Secret access key"), settings.hasSecret, secret, setSecret)}
          </div>
          {secretBox("passphrase", tr("Passphrase"), settings.hasPassphrase, passphrase, setPassphrase, tr("Encrypts every copy. It can't be recovered, and a new one can't read older copies."))}
          <label className="flex items-center gap-2 text-sm">
            <Switch id="offsite-enabled" checked={form.enabled} onCheckedChange={(on) => setForm({ ...form, enabled: on })} />
            {tr("Copy offsite after each scheduled backup")}
          </label>
          <div className="flex flex-wrap gap-2">
            <Button type="submit" disabled={saving}>
              {tr("Save")}
            </Button>
            <Button type="button" variant="outline" disabled={!settings.usable || !!running} onClick={() => start("copy", { take: true })}>
              {running === "copying" ? tr("Copying…") : tr("Back up and copy now")}
            </Button>
            <Button type="button" variant="outline" disabled={!copies?.length || !!running} onClick={() => start("verify", {})}>
              {running === "checking" ? tr("Checking…") : tr("Check every copy")}
            </Button>
          </div>
          <div className="grid gap-1">
            {settings.usable && !status.copy && <p className="text-sm text-muted-foreground">{tr("Nothing copied yet.")}</p>}
            <Last label={tr("Last copy")} run={status.copy} />
            {status.copy && !status.copy.ok && status.last_copied && <p className="text-sm text-muted-foreground">{tr("Last successful copy {0}.", when(status.last_copied))}</p>}
            <Last label={tr("Last check")} run={status.verify} />
            <Last label={tr("Last fetch")} run={status.fetch} />
          </div>
        </form>
      </Section>

      <Section title={tr("Offsite copies")} description={tr("Newest first. Fetch one to this server, then restore it like any other backup.")}>
        {!settings.usable ? (
          <p className="text-sm text-muted-foreground">{tr("Set up offsite storage above to see its copies.")}</p>
        ) : listError ? (
          <p className="text-sm text-destructive">{listError}</p>
        ) : copies === null ? (
          <p className="text-sm text-muted-foreground">{tr("Loading…")}</p>
        ) : !copies.length ? (
          <p className="text-sm text-muted-foreground">{tr("No copies yet.")}</p>
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>{tr("Taken")}</TableHead>
                <TableHead>{tr("Why")}</TableHead>
                <TableHead className="hidden sm:table-cell">{tr("Projects")}</TableHead>
                <TableHead className="text-right">{tr("Size")}</TableHead>
                <TableHead className="hidden text-right sm:table-cell">{tr("Sent")}</TableHead>
                <TableHead>
                  <span className="sr-only">{tr("Actions")}</span>
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {copies.map((c) => (
                <TableRow key={c.name}>
                  <TableCell className="tabular-nums">{when(c.created_at)}</TableCell>
                  <TableCell>{c.reason}</TableCell>
                  <TableCell className="hidden max-w-60 truncate text-muted-foreground sm:table-cell">{c.projects.join(", ")}</TableCell>
                  <TableCell className="text-right tabular-nums">{fmt.bytes(c.bytes)}</TableCell>
                  <TableCell className="hidden text-right tabular-nums sm:table-cell">{fmt.bytes(c.stored)}</TableCell>
                  <TableCell className="w-12 text-right">
                    <DropdownMenu>
                      <Tip label={tr("Actions")}>
                        <DropdownMenuTrigger render={<Button variant="ghost" size="icon-sm" aria-label={tr("Actions for {0}", c.name)} />}>
                          <EllipsisIcon />
                        </DropdownMenuTrigger>
                      </Tip>
                      <DropdownMenuContent align="end">
                        <DropdownMenuItem disabled={!!running} onClick={() => start("fetch", { name: c.name })}>
                          {tr("Fetch to this server")}
                        </DropdownMenuItem>
                        <DropdownMenuItem disabled={!!running} onClick={() => start("verify", { name: c.name })}>
                          {tr("Check this copy")}
                        </DropdownMenuItem>
                      </DropdownMenuContent>
                    </DropdownMenu>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
      </Section>
    </>
  )
}
