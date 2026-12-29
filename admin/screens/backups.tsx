/**
 * Backups: take one, keep taking them, and get one out. Each is a copy of every project, one database file apiece,
 * taken without stopping anybody writing. Scheduled ones are pruned to the number kept; ones taken by hand are left.
 * Restoring is not a button: it means stopping the server, and the screen says how.
 */
import * as React from "react"
import { CopyIcon, DownloadIcon, Trash2Icon } from "lucide-react"

import { Button } from "@/components/ui/button"
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuSeparator, DropdownMenuTrigger } from "@/components/ui/dropdown-menu"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { Switch } from "@/components/ui/switch"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { NumberInput } from "@/components/sluurp/number-input"
import { Tip } from "@/components/sluurp/tip"
import { api, complain, notify } from "../session"
import { HeaderSlot } from "../header-slot"
import { ask } from "../shell/ask"
import { fmt } from "../format"
import { Page, Section } from "./parts"
import { OffsiteSections } from "./offsite"
import { tr } from "../i18n"
import { pageLanguage } from "@/lib/locale"

type Backup = { name: string; reason: string; created_at: string; bytes: number; projects: string[] }
type Plan = { enabled: boolean; schedule: string; keep: number }

// The day and month, and the time to the minute; the year only when not this one.
const when = (iso: string) => {
  if (!iso) return "—"
  const d = new Date(iso)
  const year = d.getFullYear() === new Date().getFullYear() ? undefined : "numeric"
  return d.toLocaleString(pageLanguage(), { day: "numeric", month: "short", year, hour: "2-digit", minute: "2-digit" })
}

const copy = async (command: string) => {
  await navigator.clipboard?.writeText(command).catch(() => {})
  notify(tr("Copied"))
}

/** Fetched with the Authorization header and handed over as a file: a link cannot carry the header. */
async function download(backup: Backup, project: string) {
  const res = await fetch(`${api().baseUrl}/api/backups/${encodeURIComponent(backup.name)}/${encodeURIComponent(project)}.db`, { headers: { Authorization: `Bearer ${api().authStore.token}` } })
  if (!res.ok) throw new Error(tr("Download failed: {0}", res.status))
  const link = document.createElement("a")
  link.href = URL.createObjectURL(await res.blob())
  link.download = `${backup.name}-${project}.db`
  link.click()
  setTimeout(() => URL.revokeObjectURL(link.href), 10_000)
}


export function BackupsScreen() {
  const [list, setList] = React.useState<Backup[] | null>(null)
  const [plan, setPlan] = React.useState<Plan | null>(null)
  const [dirty, setDirty] = React.useState(false)
  const [taking, setTaking] = React.useState(false)

  const load = React.useCallback(async () => {
    try {
      const [l, p]: [{ items: Backup[] }, Plan] = await Promise.all([api().send("/backups"), api().send("/backups/schedule")])
      setList(l.items)
      setPlan(p)
      setDirty(false)
    } catch (e) {
      complain(e)
    }
  }, [])
  React.useEffect(() => void load(), [load])

  const edit = (to: Partial<Plan>) => {
    setPlan((p) => p && { ...p, ...to })
    setDirty(true)
  }
  const takeNow = async () => {
    setTaking(true)
    try {
      const taken: Backup = await api().send("/backups", { method: "POST", body: {} })
      notify(tr("Backup taken: {0} projects, {1}", taken.projects.length, fmt.bytes(taken.bytes)))
      await load()
    } catch (e) {
      complain(e)
    } finally {
      setTaking(false)
    }
  }
  const saveSchedule = async () => {
    if (!plan) return
    try {
      await api().send("/backups/schedule", { method: "PUT", body: { ...plan, schedule: plan.schedule.trim() } })
      setDirty(false)
      notify(plan.enabled ? tr("Runs on “{0}”, keeping {1}", plan.schedule.trim(), plan.keep) : tr("Scheduled backups are off"))
    } catch (e) {
      complain(e)
    }
  }
  const remove = async (b: Backup) => {
    if (!(await ask(tr("Delete the backup taken {0}?", when(b.created_at)), { body: tr("This cannot be undone."), yes: tr("Delete backup"), danger: true }))) return
    try {
      await api().send(`/backups/${encodeURIComponent(b.name)}`, { method: "DELETE" })
      await load()
    } catch (e) {
      complain(e)
    }
  }

  return (
    <Page>
      <Section
        title={tr("Schedule")}
        description={tr("Five-field cron in UTC: minute, hour, day, month, weekday. 0 3 * * * is every night at three. Only scheduled backups are pruned to the number kept.")}
      >
        {plan && (
          <div className="flex flex-wrap items-end gap-4">
            <label className="flex h-8 items-center gap-2 text-sm">
              <Switch checked={plan.enabled} onCheckedChange={(on) => edit({ enabled: on })} />
              {tr("Scheduled backups")}
            </label>
            <div className="grid gap-1.5">
              <Label htmlFor="backup-schedule">{tr("Schedule")}</Label>
              <Input id="backup-schedule" className="w-44 font-mono" value={plan.schedule} onChange={(e) => edit({ schedule: e.target.value })} />
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor="backup-keep">{tr("Keep")}</Label>
              <NumberInput id="backup-keep" className="w-24" min={1} max={365} value={plan.keep} onValueChange={(n) => edit({ keep: n })} />
            </div>
            <Button variant="outline" disabled={!dirty} onClick={saveSchedule}>
              {tr("Save schedule")}
            </Button>
          </div>
        )}
      </Section>

      <Section
        title={tr("Backups")}
        description={tr("Newest first. Each holds one database file per project.")}
      >
        {/* Its main button in the header bar, as the first admin had it. */}
        <HeaderSlot>
          <Button size="sm" disabled={taking} onClick={takeNow}>
            {taking ? tr("Backing up…") : tr("Back up now")}
          </Button>
        </HeaderSlot>
        {list === null ? (
          <p className="text-sm text-muted-foreground">{tr("Loading…")}</p>
        ) : !list.length ? (
          <p className="text-sm text-muted-foreground">{tr("None yet. “Back up now” takes one.")}</p>
        ) : (
          <Table>
            <TableHeader>
              <TableRow>
                <TableHead>{tr("Taken")}</TableHead>
                <TableHead>{tr("Why")}</TableHead>
                <TableHead className="hidden sm:table-cell">{tr("Projects")}</TableHead>
                <TableHead className="text-right">{tr("Size")}</TableHead>
                <TableHead>
                  <span className="sr-only">{tr("Actions")}</span>
                </TableHead>
              </TableRow>
            </TableHeader>
            <TableBody>
              {list.map((b) => (
                <TableRow key={b.name}>
                  <TableCell className="tabular-nums">{when(b.created_at)}</TableCell>
                  <TableCell>{b.reason}</TableCell>
                  <TableCell className="hidden max-w-60 truncate text-muted-foreground sm:table-cell">{b.projects.join(", ")}</TableCell>
                  <TableCell className="text-right tabular-nums">{fmt.bytes(b.bytes)}</TableCell>
                  <TableCell className="w-20 text-right whitespace-nowrap">
                    <DropdownMenu>
                      <Tip label={tr("Download or restore")}>
                        <DropdownMenuTrigger render={<Button variant="ghost" size="icon-sm" aria-label={tr("Download or restore {0}", b.name)} />}>
                          <DownloadIcon />
                        </DropdownMenuTrigger>
                      </Tip>
                      <DropdownMenuContent align="end">
                        {b.projects.map((p) => (
                          <DropdownMenuItem key={p} onClick={() => download(b, p).catch(complain)}>
                            {tr("Download {0}", `${p}.db`)}
                          </DropdownMenuItem>
                        ))}
                        <DropdownMenuSeparator />
                        <DropdownMenuItem onClick={() => copy(`sluurp restore ${b.name}`)}>{tr("Copy the restore command")}</DropdownMenuItem>
                      </DropdownMenuContent>
                    </DropdownMenu>
                    <Tip label={tr("Delete")}>
                      <Button variant="ghost" size="icon-sm" className="text-muted-foreground" aria-label={tr("Delete backup {0}", b.name)} onClick={() => remove(b)}>
                        <Trash2Icon />
                      </Button>
                    </Tip>
                  </TableCell>
                </TableRow>
              ))}
            </TableBody>
          </Table>
        )}
      </Section>

      <OffsiteSections onFetched={load} />

      <Section title={tr("Restoring")} description={tr("With the server stopped, on its machine. What is there now is kept first, as a backup of its own; migrations bring an older one up to date when the server starts.")}>
        <div className="group/copy relative w-fit max-w-full">
          <code className="block rounded-md bg-muted py-1.5 pr-10 pl-3 font-mono text-sm">sluurp restore latest</code>
          <Tip label={tr("Copy")}>
            <Button
              variant="ghost"
              size="icon-sm"
              aria-label={tr("Copy")}
              onClick={() => copy("sluurp restore latest")}
              className="absolute top-1/2 right-1 -translate-y-1/2 opacity-0 transition-opacity group-hover/copy:opacity-100 focus-visible:opacity-100 [@media(hover:none)]:opacity-100"
            >
              <CopyIcon />
            </Button>
          </Tip>
        </div>
        <p className="mt-2 text-sm text-muted-foreground">{tr("Or a backup's own name, from its menu above; --project for one project only; --from-offsite to fetch it from offsite first, as on a new machine.")}</p>
      </Section>
    </Page>
  )
}
