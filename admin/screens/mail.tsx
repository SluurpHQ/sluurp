/** Where notifications go out from: one relay per project, as a project is one application with one sender. */
import * as React from "react"

import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { Switch } from "@/components/ui/switch"
import { api, complain, notify } from "../session"
import { Page, Section } from "./parts"
import { tr } from "../i18n"

type Mail = { host?: string; port?: number; username?: string; from?: string; fromName?: string; baseUrl?: string; tls?: boolean; hasPassword?: boolean }

function Field({ id, label, hint, children }: { id: string; label: string; hint?: string; children: React.ReactNode }) {
  return (
    <div className="grid min-w-0 content-start gap-1.5">
      <Label htmlFor={id}>{label}</Label>
      {children}
      {hint && <p className="text-xs text-muted-foreground">{hint}</p>}
    </div>
  )
}

export function MailScreen() {
  const [mail, setMail] = React.useState<Mail | null>(null)
  const [password, setPassword] = React.useState("")
  const [busy, setBusy] = React.useState(false)
  React.useEffect(() => void api().send("/mail").then(setMail, complain), [])
  if (!mail) return <Page><p className="p-2 text-sm text-muted-foreground">{tr("Loading…")}</p></Page>

  const text = (key: keyof Mail) => {
    const v = mail[key]
    return v === undefined || v === null || v === 0 ? "" : String(v)
  }
  const set = (key: keyof Mail) => (e: React.ChangeEvent<HTMLInputElement>) => setMail({ ...mail, [key]: key === "port" ? Number(e.target.value) || 0 : e.target.value })
  const run = async (work: () => Promise<void>) => {
    setBusy(true)
    try {
      await work()
    } catch (e) {
      complain(e)
    } finally {
      setBusy(false)
    }
  }
  const save = () =>
    run(async () => {
      const { hasPassword: _, ...patch } = mail
      // An empty password box leaves the stored one alone.
      setMail(await api().send("/mail", { method: "POST", body: password ? { ...patch, password } : patch }))
      setPassword("")
      notify(tr("Mail settings saved"))
    })
  const test = () =>
    run(async () => {
      const out: { sent: string } = await api().send("/mail/test", { method: "POST", body: {} })
      notify(tr("Sent to {0}", out.sent))
    })

  return (
    <Page>
      <Section title={tr("Outgoing mail")} description={tr("Where notifications are sent from. Without a server here, nothing is sent — which is a perfectly good way to run, and the default.")}>
        <form
          className="grid max-w-3xl gap-4"
          onSubmit={(e) => {
            e.preventDefault()
            void save()
          }}
        >
          <div className="grid gap-4 sm:grid-cols-[1fr_8rem]">
            <Field id="mail-host" label={tr("Server")}>
              <Input id="mail-host" placeholder="smtp.example.com" value={text("host")} onChange={set("host")} />
            </Field>
            <Field id="mail-port" label={tr("Port")} hint={mail.tls === false ? tr("25 when left empty") : tr("587 when left empty")}>
              <Input id="mail-port" inputMode="numeric" placeholder={mail.tls === false ? "25" : "587"} value={text("port")} onChange={set("port")} />
            </Field>
          </div>
          <div className="flex items-start gap-3">
            <Switch id="mail-tls" checked={mail.tls !== false} onCheckedChange={(on) => setMail({ ...mail, tls: on })} />
            <div className="grid gap-1">
              <Label htmlFor="mail-tls">{tr("Encrypt the connection (STARTTLS)")}</Label>
              <p className="text-xs text-muted-foreground">{tr("What mail services ask for, on port 587. Off only for a relay on this machine or network that has no TLS.")}</p>
            </div>
          </div>
          <div className="grid gap-4 sm:grid-cols-2">
            <Field id="mail-username" label={tr("Username")}>
              <Input id="mail-username" autoComplete="off" data-1p-ignore data-lpignore="true" data-bwignore value={text("username")} onChange={set("username")} />
            </Field>
            <Field id="mail-password" label={tr("Password")} hint={tr("Leave blank to keep the one already stored.")}>
              <Input id="mail-password" type="password" autoComplete="new-password" data-1p-ignore data-lpignore="true" data-bwignore placeholder={mail.hasPassword ? tr("unchanged") : ""} value={password} onChange={(e) => setPassword(e.target.value)} />
            </Field>
          </div>
          <div className="grid gap-4 sm:grid-cols-2">
            <Field id="mail-from" label={tr("From")}>
              <Input id="mail-from" type="email" placeholder="noreply@example.com" value={text("from")} onChange={set("from")} />
            </Field>
            <Field id="mail-fromName" label={tr("From name")} hint={tr("Shown beside the address")}>
              <Input id="mail-fromName" placeholder={tr("Your app")} value={text("fromName")} onChange={set("fromName")} />
            </Field>
          </div>
          <Field id="mail-baseUrl" label={tr("Link base")} hint={tr("Where links in notifications point. Defaults to the app's own hostname, which is wrong behind a proxy.")}>
            <Input id="mail-baseUrl" type="url" placeholder="https://app.example.com" value={text("baseUrl")} onChange={set("baseUrl")} />
          </Field>
          <div className="flex flex-wrap gap-2">
            <Button type="submit" disabled={busy}>
              {tr("Save")}
            </Button>
            <Button type="button" variant="outline" disabled={busy} onClick={test}>
              {tr("Send a test to myself")}
            </Button>
          </div>
        </form>
      </Section>
    </Page>
  )
}
