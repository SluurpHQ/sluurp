import { useState } from "react"
import { EllipsisIcon, PlusIcon } from "lucide-react"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { SmartTable, type SmartColumn } from "@/components/sluurp/smart-table"

type Invoice = { id: string; client: string; status: "Paid" | "Due" | "Late"; amount: number; tax: number; issued: string; sent: boolean }

const seeded = (seed: number) => () => ((seed = (seed * 16807) % 2147483647) - 1) / 2147483646
const r = seeded(5)
const CLIENTS = ["Acme", "Globex", "Initech", "Umbrella", "Hooli", "Stark", "Wayne", "Wonka"]
const INVOICES: Invoice[] = Array.from({ length: 60 }, (_, i) => ({
  id: `INV-${String(1000 + i)}`,
  client: CLIENTS[Math.floor(r() * CLIENTS.length)]!,
  status: (["Paid", "Due", "Late"] as const)[Math.floor(r() * 3)]!,
  amount: Math.round(r() * 500000) / 100,
  tax: 0.21,
  issued: new Date(2026, Math.floor(r() * 9), 1 + Math.floor(r() * 27)).toISOString(),
  sent: r() > 0.3,
}))

const COLUMNS: SmartColumn<Invoice>[] = [
  { key: "id", label: "Invoice", width: 120 },
  { key: "client", label: "Client", filter: true },
  {
    key: "status",
    label: "Status",
    filter: true,
    values: ["Late", "Due", "Paid"],
    cell: (row) => <Badge variant={row.status === "Late" ? "destructive" : row.status === "Due" ? "secondary" : "outline"}>{row.status}</Badge>,
  },
  { key: "amount", label: "Amount", type: "number", format: "currency", filter: true },
  { key: "tax", label: "Tax", type: "number", format: "percent", hidden: true },
  { key: "issued", label: "Issued", type: "date" },
  { key: "sent", label: "Sent", type: "bool", filter: true },
]

export const smartTable = {
  Default: () => (
    <SmartTable
      columns={COLUMNS}
      rows={INVOICES}
      rowKey={(row) => row.id}
      search
      hideable
      sortBy={{ key: "issued", desc: true }}
      pageSize={10}
      actions={
        <Button size="sm">
          <PlusIcon />
          New
        </Button>
      }
      rowActions={() => (
        <Button variant="ghost" size="icon-xs" aria-label="More">
          <EllipsisIcon />
        </Button>
      )}
    />
  ),
  Selectable: () => {
    const [picked, setPicked] = useState<Invoice[]>([])
    return (
      <div className="grid gap-2">
        <SmartTable columns={COLUMNS.slice(0, 4)} rows={INVOICES.slice(0, 12)} rowKey={(row) => row.id} selectable selected={picked} onSelectedChange={setPicked} />
        <p className="text-xs text-muted-foreground">{picked.map((p) => p.id).join(", ") || "None ticked"}</p>
      </div>
    )
  },
  Many: () => (
    <SmartTable
      columns={COLUMNS}
      rowKey={(row) => row.id}
      rows={Array.from({ length: 2000 }, (_, i) => ({ ...INVOICES[i % 60]!, id: `INV-${10000 + i}` }))}
      search
    />
  ),
}
