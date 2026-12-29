import { Funnel, Sankey, Sunburst, Treemap, type Node } from "@/components/sluurp/chart-hierarchy"

const BUDGET: Node[] = [
  { name: "Product", children: [{ name: "Design", value: 30 }, { name: "Engineering", value: 90 }, { name: "Research", value: 20 }] },
  { name: "Sales", children: [{ name: "Field", value: 40 }, { name: "Inside", value: 25 }] },
  { name: "Support", value: 35 },
  { name: "Admin", children: [{ name: "Finance", value: 15 }, { name: "Legal", value: 10 }] },
]

export const treemap = {
  Default: () => <Treemap data={BUDGET} formatValue={(v) => `$${v}k`} />,
  Icicle: () => <Treemap icicle data={BUDGET} formatValue={(v) => `$${v}k`} />,
}

export const sunburst = {
  Default: () => <Sunburst data={BUDGET} formatValue={(v) => `$${v}k`} />,
}

export const sankey = {
  Default: () => (
    <Sankey
      links={[
        { source: "Visits", target: "Sign-ups", value: 400 },
        { source: "Visits", target: "Left", value: 600 },
        { source: "Sign-ups", target: "Trials", value: 260 },
        { source: "Sign-ups", target: "Inactive", value: 140 },
        { source: "Trials", target: "Paid", value: 90 },
        { source: "Trials", target: "Churned", value: 170 },
      ]}
    />
  ),
}

export const funnel = {
  Default: () => (
    <Funnel
      data={[
        { name: "Visits", value: 1000 },
        { name: "Sign-ups", value: 400 },
        { name: "Trials", value: 260 },
        { name: "Paid", value: 90 },
      ]}
    />
  ),
}
