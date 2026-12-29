/**
 * The apps this server answers for: each binds a frontend to a project, with a hostname, the channel whose bundle is
 * served, and whether a stranger may open an account.
 */
import * as React from "react"
import { useSignal } from "@sluurp/react"

import { Field, FieldDescription, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@/components/ui/table"
import { api, complain, notify, projects } from "../../session"
import { EditSheet, Section } from "../parts"
import { tr } from "../../i18n"

type App = { name: string; project: string; channel: string; host?: string | null; signups?: string }

const signupsOf = () => [
  { value: "closed", label: tr("Closed: nobody new") },
  { value: "invite", label: tr("Invite: only with a link") },
  { value: "open", label: tr("Open: anybody may join") },
]

export function AppsSection() {
  const [apps, setApps] = React.useState<App[]>([])
  const [open, setOpen] = React.useState<App | null>(null)
  const load = React.useCallback(() => api().send("/apps").then((r: { registered?: App[] }) => setApps(r.registered ?? []), complain), [])
  React.useEffect(() => void load(), [load])
  return (
    <Section title={tr("Apps")} description={tr("One app is one frontend bound to one project. A server with no app registered still serves this dashboard and the API.")}>
      {apps.length ? (
        <Table>
          <TableHeader>
            <TableRow>
              <TableHead>{tr("App")}</TableHead>
              <TableHead>{tr("Hostname")}</TableHead>
              <TableHead className="hidden sm:table-cell">{tr("Project")}</TableHead>
              <TableHead className="hidden sm:table-cell">{tr("Channel")}</TableHead>
              <TableHead>{tr("Sign-ups")}</TableHead>
            </TableRow>
          </TableHeader>
          <TableBody>
            {apps.map((a) => (
              <TableRow key={a.name} className="cursor-default" onClick={() => setOpen(a)}>
                <TableCell className="font-medium">{a.name}</TableCell>
                <TableCell className="font-mono text-xs">{a.host ?? "—"}</TableCell>
                <TableCell className="hidden sm:table-cell">{a.project}</TableCell>
                <TableCell className="hidden sm:table-cell">{a.channel}</TableCell>
                <TableCell>{a.signups ?? "closed"}</TableCell>
              </TableRow>
            ))}
          </TableBody>
        </Table>
      ) : (
        <div className="grid gap-1 text-sm">
          <p>{tr("No app registered.")}</p>
          <p className="text-xs text-muted-foreground">
            {tr("An app served from a directory (")}
            <code className="font-mono">sluurp serve --public ./app</code>
            {tr(") needs no registration. Registering one adds a hostname to answer on, a channel whose bundle is served, and whether a stranger may sign up.")}
          </p>
        </div>
      )}
      {open && <AppSheet app={open} onClose={() => setOpen(null)} onSaved={load} />}
    </Section>
  )
}

function AppSheet({ app, onClose, onSaved }: { app: App; onClose: () => void; onSaved: () => void }) {
  const [all] = useSignal(projects)
  const [host, setHost] = React.useState(app.host ?? "")
  const [project, setProject] = React.useState(app.project)
  const [channel, setChannel] = React.useState(app.channel)
  const [signups, setSignups] = React.useState(app.signups ?? "closed")
  const owners = all.map((p) => ({ value: p, label: p }))
  const ways = signupsOf()
  return (
    <EditSheet
      title={tr("Settings for {0}", app.name)}
      onClose={onClose}
      onSave={async () => {
        // An explicit null unbinds the hostname; the server keeps what it has for anything left out.
        await api().send(`/apps/${app.name}`, { method: "PATCH", body: { host: host.trim() || null, project: project.trim(), channel: channel.trim(), signups } })
        notify(tr("App {0} saved", app.name))
        onSaved()
      }}
    >
      <Field>
        <FieldLabel htmlFor="app-host">{tr("Hostname")}</FieldLabel>
        <Input id="app-host" autoComplete="off" placeholder="school.example.com" value={host} onChange={(e) => setHost(e.target.value)} />
        <FieldDescription>{tr("What this app answers on. Empty means it is only the server's default app.")}</FieldDescription>
      </Field>
      <Field>
        <FieldLabel>{tr("Project")}</FieldLabel>
        <Select items={owners} value={project} onValueChange={(v) => setProject(v as string)}>
          <SelectTrigger className="w-full">
            <SelectValue />
          </SelectTrigger>
          <SelectContent><SelectGroup>
            {owners.map((o) => (
              <SelectItem key={o.value} value={o.value}>
                {o.label}
              </SelectItem>
            ))}
          </SelectGroup></SelectContent>
        </Select>
        <FieldDescription>{tr("Where this app's data lives. Not negotiable per request.")}</FieldDescription>
      </Field>
      <Field>
        <FieldLabel htmlFor="app-channel">{tr("Channel")}</FieldLabel>
        <Input id="app-channel" autoComplete="off" placeholder="production" value={channel} onChange={(e) => setChannel(e.target.value)} />
        <FieldDescription>{tr("Whose bundle is served: usually production.")}</FieldDescription>
      </Field>
      <Field>
        <FieldLabel>{tr("Sign-ups")}</FieldLabel>
        <Select items={ways} value={signups} onValueChange={(v) => setSignups(v as string)}>
          <SelectTrigger className="w-full">
            <SelectValue />
          </SelectTrigger>
          <SelectContent><SelectGroup>
            {ways.map((w) => (
              <SelectItem key={w.value} value={w.value}>
                {w.label}
              </SelectItem>
            ))}
          </SelectGroup></SelectContent>
        </Select>
        <FieldDescription>{tr("Whether a stranger may open an account in this app's project.")}</FieldDescription>
      </Field>
    </EditSheet>
  )
}
