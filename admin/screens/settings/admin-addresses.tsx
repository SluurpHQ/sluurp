/** Where administrators, and agents with an MCP key, may act from. */
import * as React from "react"

import { Button } from "@/components/ui/button"
import { Textarea } from "@/components/ui/textarea"
import { api, complain, notify } from "../../session"
import { Section } from "../parts"
import { tr } from "../../i18n"

export function AdminAddressesSection() {
  const [ips, setIps] = React.useState("")
  const [you, setYou] = React.useState<string | null>(null)
  React.useEffect(() => {
    api()
      .send("/superuser-ips")
      .then((out: { ips: string; you: string | null }) => (setIps(out.ips), setYou(out.you)), complain)
  }, [])
  const save = async () => {
    try {
      const out = await api().send("/superuser-ips", { method: "PUT", body: { ips } })
      setIps(out.ips)
      notify(tr("Administrator addresses saved"))
    } catch (e) {
      complain(e)
    }
  }

  return (
    <Section
      title={tr("Administrator addresses")}
      description={tr("Administrators, and agents with an MCP key, can act only from these addresses: one address or range a line, such as 203.0.113.7 or 10.0.0.0/8. Leave it empty to allow any address. This server's own machine is always allowed, so a wrong list can be undone from there.")}
    >
      <div className="grid gap-3">
        <Textarea className="h-28 font-mono text-xs" spellCheck={false} value={ips} onChange={(e) => setIps(e.target.value)} placeholder={tr("Any address")} aria-label={tr("Addresses administrators may act from")} />
        {you && <p className="text-xs text-muted-foreground">{tr("Your address now: {0}.", you)}</p>}
        <Button className="w-fit" onClick={save}>
          {tr("Save")}
        </Button>
      </div>
    </Section>
  )
}
