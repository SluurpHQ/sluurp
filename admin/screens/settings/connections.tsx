/**
 * Browser connections: where an app's pages may connect, said to the browser with Chrome's connection allowlists
 * (see `src/connections.rs`). Reported first, so nothing breaks; what pages tried to reach is listed, to allow with
 * a press; then enforced.
 */
import * as React from "react"

import { Button } from "@/components/ui/button"
import { Switch } from "@/components/ui/switch"
import { Tabs, TabsList, TabsTrigger } from "@/components/ui/tabs"
import { Textarea } from "@/components/ui/textarea"
import { api, complain, notify } from "../../session"
import { Section } from "../parts"
import { tr } from "../../i18n"

type Policy = { mode: "off" | "report" | "enforce"; allow: string[]; redirects: boolean; webrtc: boolean }
type Seen = Record<string, { count: number; page?: string }>

export function ConnectionsSection() {
  const [policy, setPolicy] = React.useState<Policy>({ mode: "report", allow: [], redirects: true, webrtc: false })
  const [seen, setSeen] = React.useState<Seen>({})
  const [draft, setDraft] = React.useState("")
  const took = (out: { policy: Policy; seen?: Seen }) => {
    setPolicy(out.policy)
    setSeen(out.seen ?? {})
    setDraft(out.policy.allow.join("\n"))
  }
  React.useEffect(() => void api().send("/admin/connections").then(took, complain), [])
  const save = async (change: Partial<Policy>) => {
    try {
      const next = { ...policy, allow: draft.split("\n").map((l) => l.trim()).filter(Boolean), ...change }
      took(await api().send("/admin/connections", { method: "PUT", body: next }))
      notify(tr("Browser connections saved: sent with the next page"))
    } catch (e) {
      complain(e)
    }
  }
  const list = Object.entries(seen).sort((a, b) => b[1].count - a[1].count)
  const hint = { report: tr("Lists what pages reach, and blocks nothing."), enforce: tr("The browser refuses anything not listed."), off: tr("Nothing is said to the browser.") }[policy.mode]

  return (
    <Section
      title={tr("Browser connections")}
      description={tr("Where your app's pages may connect, enforced by the browser (Chrome 152 and later): a script you embed, or code an agent wrote, can't send data anywhere you haven't listed. The page's own server is always allowed. Start with Report only, allow what is listed below, then enforce.")}
    >
      <div className="grid gap-4">
        <div className="grid gap-2">
          <Tabs value={policy.mode} onValueChange={(v) => save({ mode: v as Policy["mode"] })}>
            <TabsList>
              <TabsTrigger value="report">{tr("Report only")}</TabsTrigger>
              <TabsTrigger value="enforce">{tr("Enforce")}</TabsTrigger>
              <TabsTrigger value="off">{tr("Off")}</TabsTrigger>
            </TabsList>
          </Tabs>
          <p className="text-xs text-muted-foreground">{hint}</p>
        </div>
        <div className="grid gap-2">
          <p className="text-sm font-medium">{tr("Allowed")}</p>
          <Textarea className="h-24 font-mono text-xs" spellCheck={false} value={draft} onChange={(e) => setDraft(e.target.value)} placeholder={"https://api.stripe.com/*\nhttps://*.example.com/*"} aria-label={tr("Allowed addresses")} />
          <p className="text-xs text-muted-foreground">{tr("One URL pattern a line: https://api.example.com/* for everything there, * in a name for any name under it.")}</p>
          <div className="flex flex-wrap items-center gap-4">
            <label className="flex items-center gap-2 text-sm">
              <Switch checked={policy.redirects} onCheckedChange={(v) => save({ redirects: v })} />
              {tr("Follow redirects")}
            </label>
            <label className="flex items-center gap-2 text-sm">
              <Switch checked={policy.webrtc} onCheckedChange={(v) => save({ webrtc: v })} />
              {tr("Allow WebRTC (calls, peer to peer)")}
            </label>
            <Button onClick={() => save({})}>{tr("Save")}</Button>
          </div>
        </div>
        {list.length ? (
          <div className="grid gap-2">
            <p className="text-sm font-medium">{tr("Reached, but not allowed")}</p>
            <ul className="flex flex-col divide-y rounded-lg border text-sm">
              {list.map(([origin, s]) => (
                <li key={origin} className="flex flex-wrap items-center gap-2 px-3 py-2">
                  <span className="min-w-0 flex-1 truncate font-mono text-xs">{origin}</span>
                  <span className="text-xs text-muted-foreground tabular-nums">{tr("{0} times", s.count)}</span>
                  {s.page && <span className="max-w-48 truncate text-xs text-muted-foreground">{s.page}</span>}
                  <Button variant="outline" size="sm" onClick={() => save({ allow: [...new Set([...policy.allow, `${origin}/*`])] })}>
                    {tr("Allow")}
                  </Button>
                </li>
              ))}
            </ul>
          </div>
        ) : (
          <p className="text-sm text-muted-foreground">{policy.mode === "off" ? tr("Off: nothing is reported.") : tr("Nothing reached outside the list yet.")}</p>
        )}
      </div>
    </Section>
  )
}
