/**
 * An account's security log, in its record sheet: sign-ins, wrong passwords, password and key changes, two-step and
 * passkeys, newest first, each with when, from which address and place, and on what device (the server's
 * __security_log, read as a superuser).
 */
import * as React from "react"
import { pageLanguage } from "@/lib/locale"
import { api, type Collection } from "../session"
import type { Row } from "../data"
import { tr } from "../i18n"

type Entry = { id: string; event: string; detail?: string; ip?: string; location?: string; device?: string; created_at: string }

/** What happened, in words: the event, and how or by whom when the log says. */
function said(e: Entry): string {
  const how = e.detail ?? ""
  switch (e.event) {
    case "signed-in":
      if (how.startsWith("oauth:")) return tr("Signed in with {0}", how.slice(6))
      return (
        { password: tr("Signed in with a password"), link: tr("Signed in with an emailed link"), "two-step": tr("Signed in with a password and a code"), passkey: tr("Signed in with a passkey"), development: tr("Signed in while developing") }[how] ??
        tr("Signed in")
      )
    case "sign-in-failed":
      return tr("Wrong password")
    case "password-changed":
      return { administrator: tr("Password changed by an administrator"), "reset-link": tr("Password set again with a reset link") }[how] ?? tr("Password changed")
    case "two-step-on":
      return tr("Two-step sign-in turned on")
    case "two-step-off":
      return tr("Two-step sign-in turned off")
    case "keys-made":
      return tr("Encryption keys made")
    case "keys-replaced":
      return tr("Encryption keys replaced")
    case "keys-locked-again":
      return tr("Encryption keys locked with the new password")
    case "passkey-added":
      return tr("Passkey added")
    case "passkey-removed":
      return tr("Passkey removed")
    default:
      return e.event
  }
}

const when = (at: string) => new Date(at).toLocaleString(pageLanguage(), { day: "numeric", month: "short", year: "numeric", hour: "2-digit", minute: "2-digit" })

export function SecurityLog({ collection, record }: { collection: Collection; record: Row }) {
  const [entries, setEntries] = React.useState<Entry[] | null>(null)
  const [failed, setFailed] = React.useState(false)
  React.useEffect(() => {
    let live = true
    api()
      .send(`/collections/${encodeURIComponent(collection.name)}/records/${encodeURIComponent(String(record.id))}/security-log`, { query: { limit: 50 } })
      .then((out: { items: Entry[] }) => live && setEntries(out.items))
      .catch(() => live && setFailed(true))
    return () => void (live = false)
  }, [collection.name, record.id])
  return (
    <section className="grid gap-2 rounded-lg border p-3" aria-labelledby="security-log">
      <div>
        <h3 id="security-log" className="text-sm font-medium">{tr("Security log")}</h3>
        <p className="text-xs text-muted-foreground">{tr("Sign-ins and changes to this account's password, keys and two-step sign-in, newest first.")}</p>
      </div>
      {failed ? (
        <p className="text-sm text-muted-foreground">{tr("The log could not be read.")}</p>
      ) : entries === null ? (
        <p className="text-sm text-muted-foreground">{tr("Loading…")}</p>
      ) : !entries.length ? (
        <p className="text-sm text-muted-foreground">{tr("Nothing recorded yet.")}</p>
      ) : (
        <ul className="grid gap-2">
          {entries.map((e) => (
            <li key={e.id} className="grid gap-0.5">
              <span className={e.event === "sign-in-failed" ? "text-sm text-destructive" : "text-sm"}>{said(e)}</span>
              <span className="text-xs text-muted-foreground tabular-nums [overflow-wrap:anywhere]">
                {[when(e.created_at), e.ip, e.location, e.device].filter(Boolean).join(" · ")}
              </span>
            </li>
          ))}
        </ul>
      )}
    </section>
  )
}
