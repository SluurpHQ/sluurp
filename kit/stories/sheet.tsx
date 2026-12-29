import { useMemo } from "react"
import { memoryStore, Spreadsheet } from "@/components/sluurp/spreadsheet"

const BUDGET = {
  A1: "Item",
  B1: "Qty",
  C1: "Price",
  D1: "Total",
  A2: "Apples",
  B2: "12",
  C2: "0.5",
  D2: "=B2*C2",
  A3: "Pears",
  B3: "8",
  C3: "0.75",
  D3: "=B3*C3",
  A4: "Plums",
  B4: "20",
  C4: "0.4",
  D4: "=B4*C4",
  A5: "Total",
  D5: "=SUM(D2:D4)",
  A6: "Goal",
  D6: "=D5/30",
}

export const spreadsheet = {
  Default: () => {
    const store = useMemo(() => memoryStore(BUDGET), [])
    return (
      <Spreadsheet
        store={store}
        columns={4}
        rows={6}
        renderers={{
          progress: {
            options: "colour",
            render: (value, _ref, _sheet, [colour = "bg-emerald-500"]) => (
              <div className="h-2 rounded-full bg-muted">
                <div className={`h-2 rounded-full ${colour}`} style={{ width: `${Math.max(0, Math.min(1, Number(value))) * 100}%` }} />
              </div>
            ),
          },
        }}
        format={(value, ref) => (ref === "D5" ? "bg-amber-100 font-semibold" : typeof value === "number" && ref.startsWith("D") && value > 7 ? "text-emerald-700" : "")}
      />
    )
  },
}
