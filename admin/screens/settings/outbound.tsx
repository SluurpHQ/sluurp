/**
 * What server code may reach: hosts on this machine or the private network allowed by name, and each script's own
 * hosts and collections, learned as it runs, to hold it to with Only these; rules as AdGuard writes its filters.
 */
import * as React from "react"
import { CheckIcon, LoaderCircleIcon, XIcon } from "lucide-react"

import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Switch } from "@/components/ui/switch"
import { Textarea } from "@/components/ui/textarea"
import { Tip } from "@/components/sluurp/tip"
import { api, complain, notify } from "../../session"
import { Section } from "../parts"
import { tr } from "../../i18n"
import { pageLanguage } from "@/lib/locale"

type Scripts = { seen: Record<string, string[]>; data: Record<string, string[]>; locked: boolean; publicOnly?: boolean; refused: { who: string; host: string; at: number }[]; rules: string }

/** A collection reached (read:grades, write:absences) or a host: each kept in its own list. */
const isData = (h: string) => /^(read|write):/.test(h)

export function OutboundSections() {
  const [hosts, setHosts] = React.useState("")
  const [server, setServer] = React.useState<string[]>([])
  const [scripts, setScripts] = React.useState<Scripts>({ seen: {}, data: {}, locked: false, refused: [], rules: "" })
  const [rules, setRules] = React.useState("")
  const [check, setCheck] = React.useState({ host: "", script: "" })
  const [checked, setChecked] = React.useState("")
  // The refused entry being allowed, shown busy until the server has it.
  const [allowing, setAllowing] = React.useState("")
  React.useEffect(() => {
    api()
      .send("/fetch-allow")
      .then((out: { hosts?: string; server?: string[]; scripts?: Scripts }) => {
        setHosts(out.hosts ?? "")
        setServer(out.server ?? [])
        if (out.scripts) {
          setScripts(out.scripts)
          setRules(out.scripts.rules ?? "")
        }
      }, complain)
  }, [])
  const saveScripts = async (change: Partial<Scripts>) => {
    try {
      setScripts(await api().send("/fetch-scripts", { method: "PUT", body: change }))
      return true
    } catch (e) {
      complain(e)
      return false
    }
  }
  const listOf = (who: string, host: string) => (isData(host) ? "data" : "seen") as "data" | "seen"
  const allow = async (who: string, host: string) => {
    const key = listOf(who, host)
    setAllowing(`${who} ${host}`)
    if (await saveScripts({ [key]: { ...scripts[key], [who]: [...(scripts[key][who] ?? []), host] } })) notify(tr("Allowed {0} for {1}", host, who))
    setAllowing("")
  }
  const takeAway = (who: string, host: string) => {
    const key = listOf(who, host)
    void saveScripts({ [key]: { ...scripts[key], [who]: (scripts[key][who] ?? []).filter((h) => h !== host) } })
  }
  const saveHosts = async () => {
    try {
      const out = await api().send("/fetch-allow", { method: "PUT", body: { hosts } })
      setHosts(out.hosts ?? "")
      notify(tr("Outbound requests saved"))
    } catch (e) {
      complain(e)
    }
  }
  const runCheck = async () => {
    try {
      const out = await api().send(`/fetch-check?host=${encodeURIComponent(check.host)}&script=${encodeURIComponent(check.script)}`)
      setChecked(`${out.allowed ? tr("Allowed") : tr("Refused")}: ${out.why}`)
    } catch (e) {
      complain(e)
    }
  }
  const names = [...new Set([...Object.keys(scripts.seen), ...Object.keys(scripts.data ?? {})])].sort()

  return (
    <>
      <Section
        title={tr("Outbound requests")}
        description={tr("Server code's fetch reaches any address. Turn on Public addresses only to keep functions away from this machine and your network, and list the hosts they may reach anyway, one per line: localhost, db.internal, or *.internal for every name under it.")}
      >
        <div className="grid gap-3">
          <label className="flex items-center gap-3 text-sm">
            <Switch checked={!!scripts.publicOnly} onCheckedChange={(v) => saveScripts({ publicOnly: v })} />
            {tr("Public addresses only")}
          </label>
          <Textarea className="h-28 font-mono text-xs" spellCheck={false} value={hosts} onChange={(e) => setHosts(e.target.value)} placeholder={tr("None")} aria-label={tr("Hosts server code may reach")} />
          {server.length > 0 && <p className="text-xs text-muted-foreground">{tr("Allowed for every project when the server started (--fetch-allow): {0}.", server.join(", "))}</p>}
          <Button className="w-fit" onClick={saveHosts}>
            {tr("Save")}
          </Button>
        </div>
      </Section>

      <Section
        title={tr("Hosts and data each script may reach")}
        description={tr("Every function, hook and job is listed with the hosts its fetch has reached and the collections it has read or written, learned as it runs. Turn on Only these, and each one may reach only its own: a new host or collection is refused and listed below, to allow with a click. Migrations are never held to it.")}
      >
        <div className="grid gap-4">
          <label className="flex items-center gap-3 text-sm">
            <Switch checked={scripts.locked} onCheckedChange={(v) => saveScripts({ locked: v })} />
            {tr("Only these")}
          </label>
          {names.length ? (
            <ul className="flex flex-col divide-y rounded-lg border text-sm">
              {names.map((who) => (
                <li key={who} className="flex flex-wrap items-center gap-2 px-3 py-2">
                  <span className="min-w-40 font-mono text-xs">{who}</span>
                  {[...(scripts.seen[who] ?? []), ...(scripts.data?.[who] ?? [])].map((h) => (
                    <span key={h} className="inline-flex items-center gap-1 rounded-md bg-muted py-0.5 pr-1 pl-2 font-mono text-xs">
                      {h}
                      <Tip label={tr("Take away")}>
                        <Button size="icon-xs" variant="ghost" aria-label={tr("Take away {0}", h)} onClick={() => takeAway(who, h)}>
                          <XIcon />
                        </Button>
                      </Tip>
                    </span>
                  ))}
                </li>
              ))}
            </ul>
          ) : (
            <p className="text-sm text-muted-foreground">{tr("No script has fetched anything yet.")}</p>
          )}
          <div className="grid gap-2">
            <p className="text-sm font-medium">{tr("Rules")}</p>
            <p className="text-xs text-muted-foreground">{tr("One a line, as AdGuard writes its filters. They decide before what was learned.")}</p>
            <Textarea className="h-32 font-mono text-xs" spellCheck={false} value={rules} onChange={(e) => setRules(e.target.value)} placeholder={"@@||api.stripe.com^\n||ads.example.com^\n@@||mail.example.com^$script=newsletter"} aria-label={tr("Outbound rules")} />
            <ul className="list-disc pl-5 text-xs text-muted-foreground">
              <li>
                <code>||example.org^</code> {tr("blocks it and every name under it.")}
              </li>
              <li>
                <code>@@||example.org^</code> {tr("allows it and every name under it.")}
              </li>
              <li>
                <code>@@hooks.example.org</code> {tr("allows that name only; *.example.org any name under it.")}
              </li>
              <li>
                <code>/^track[0-9]+\./</code> {tr("blocks names matching the expression.")}
              </li>
              <li>
                <code>$script=checkout|sync</code> {tr("only for those scripts;")} <code>$important</code> {tr("wins over an allowing rule.")}
              </li>
              <li>
                <code>! …</code> {tr("or")} <code># …</code> {tr("is a comment.")}
              </li>
            </ul>
            <Button className="w-fit" onClick={() => saveScripts({ rules })}>
              {tr("Apply")}
            </Button>
          </div>
          <div className="grid gap-2">
            <p className="text-sm font-medium">{tr("Check a host")}</p>
            <div className="flex flex-wrap items-center gap-2">
              <Input className="w-56" value={check.host} onChange={(e) => setCheck({ ...check, host: e.target.value })} placeholder="api.example.com" aria-label={tr("Host")} />
              <Input className="w-40" value={check.script} onChange={(e) => setCheck({ ...check, script: e.target.value })} placeholder={tr("Script (optional)")} aria-label={tr("Script")} />
              <Button variant="outline" onClick={runCheck}>
                {tr("Check")}
              </Button>
            </div>
            {checked && <p className="text-sm">{checked}</p>}
          </div>
          {scripts.refused.length > 0 && (
            <div className="grid gap-2">
              <p className="text-sm font-medium">{tr("Refused")}</p>
              <ul className="flex flex-col divide-y rounded-lg border text-sm">
                {scripts.refused.map((r) => (
                  <li key={`${r.who}-${r.host}-${r.at}`} className="flex flex-wrap items-center gap-2 px-3 py-2">
                    <span className="min-w-40 font-mono text-xs">{r.who}</span>
                    <span className="flex-1 font-mono text-xs">{r.host}</span>
                    <span className="text-xs text-muted-foreground">{new Date(r.at * 1000).toLocaleString(pageLanguage())}</span>
                    <Button size="sm" variant="outline" disabled={!!allowing} onClick={() => allow(r.who, r.host)}>
                      {allowing === `${r.who} ${r.host}` ? <LoaderCircleIcon className="animate-spin" /> : <CheckIcon />}
                      {tr("Allow")}
                    </Button>
                  </li>
                ))}
              </ul>
            </div>
          )}
        </div>
      </Section>
    </>
  )
}
