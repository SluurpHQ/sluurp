import { useState } from "react"
import { MonthSwitcher } from "@/components/sluurp/month-switcher"

export default {
  Default: () => <MonthSwitcher defaultValue="2026-10" />,
  Controlled: () => {
    const [month, setMonth] = useState("2026-01")
    return (
      <div className="flex items-center gap-3">
        <MonthSwitcher value={month} onValueChange={setMonth} />
        <code className="text-sm text-muted-foreground">{month}</code>
      </div>
    )
  },
  French: () => <MonthSwitcher defaultValue="2026-10" locale="fr" previousLabel="Mois précédent" nextLabel="Mois suivant" />,
}
