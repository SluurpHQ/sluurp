/**
 * Signing in as a superuser: email and password, then a code when two-step sign-in is on; on a server with nobody
 * yet, making its first superuser (with the setup code a new server prints, when it asks for one).
 */
import * as React from "react"
import { useSignal } from "@sluurp/react"
import { DropletIcon } from "lucide-react"

import { Button } from "@/components/ui/button"
import { Field, FieldDescription, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Input } from "@/components/ui/input"
import { AuthCard } from "@/components/sluurp/auth-card"
import { api, explain, health, signedIn } from "../session"
import { tr } from "../i18n"

export function SignIn() {
  const [server] = useSignal(health)
  const install = server.installed === false
  const [email, setEmail] = React.useState("")
  const [password, setPassword] = React.useState("")
  const [setup, setSetup] = React.useState("")
  const [ticket, setTicket] = React.useState<string | null>(null)
  const [code, setCode] = React.useState("")
  const [failure, setFailure] = React.useState("")
  const [working, setWorking] = React.useState(false)

  async function submit(e?: React.FormEvent) {
    e?.preventDefault()
    setFailure("")
    setWorking(true)
    try {
      const admins = api().collection("_superusers")
      if (ticket) {
        await admins.verifyTwoFactor(ticket, code.trim())
      } else {
        if (!email || !password) return setFailure(tr("Email and password are both required."))
        if (install) await api().installSuperuser(email, password, setup)
        const out = await admins.authWithPassword(email, password)
        if (out.mfaRequired) {
          setTicket(out.ticket ?? null)
          setPassword("")
          return
        }
      }
      await signedIn()
    } catch (err) {
      // Too many wrong codes ends the challenge on the server: start over rather than keep a form that cannot work.
      if (ticket && /start again/.test(explain(err))) setTicket(null)
      setCode("")
      setFailure(explain(err))
    } finally {
      setWorking(false)
    }
  }

  return (
    <AuthCard
      brand="Sluurp"
      mark={<DropletIcon />}
      title={install ? tr("Welcome to Sluurp") : tr("Sign in")}
      description={install ? tr("Create the administrator of this server to start.") : tr("Sign in as an administrator of this server.")}
    >
      <form onSubmit={submit}>
        <FieldGroup>
          {ticket ? (
            <Field>
              <FieldLabel htmlFor="admin-code">{tr("Code")}</FieldLabel>
              <Input id="admin-code" inputMode="numeric" autoComplete="one-time-code" value={code} onChange={(e) => setCode(e.target.value)} autoFocus />
              <FieldDescription>{tr("The code from your authenticator app.")}</FieldDescription>
            </Field>
          ) : (
            <>
              <Field>
                <FieldLabel htmlFor="admin-email">{tr("Email")}</FieldLabel>
                <Input id="admin-email" type="email" autoComplete="username" value={email} onChange={(e) => setEmail(e.target.value)} autoFocus />
              </Field>
              <Field>
                <FieldLabel htmlFor="admin-password">{tr("Password")}</FieldLabel>
                <Input id="admin-password" type="password" autoComplete={install ? "new-password" : "current-password"} value={password} onChange={(e) => setPassword(e.target.value)} />
              </Field>
              {install && (
                <Field>
                  <FieldLabel htmlFor="admin-setup">{tr("Setup code")}</FieldLabel>
                  <Input id="admin-setup" className="font-mono tracking-wider" autoComplete="off" spellCheck={false} value={setup} onChange={(e) => setSetup(e.target.value)} />
                  <FieldDescription>{tr("Printed in the server's log when it started, for setting it up from another computer.")}</FieldDescription>
                </Field>
              )}
            </>
          )}
          {failure && <p role="alert" className="text-sm text-destructive">{failure}</p>}
          <Button type="submit" className="w-full" disabled={working}>
            {ticket ? tr("Verify") : install ? tr("Create and sign in") : tr("Sign in")}
          </Button>
        </FieldGroup>
      </form>
    </AuthCard>
  )
}
