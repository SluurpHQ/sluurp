import { BoxPlot, Candlestick, Histogram, Waterfall } from "@/components/sluurp/chart-plot"

// The same numbers every time: a seeded spread, so the stories do not change on reload.
const seeded = (seed: number) => () => ((seed = (seed * 16807) % 2147483647) - 1) / 2147483646
const normal = (n: number, mean: number, sd: number, seed: number) => {
  const r = seeded(seed)
  return Array.from({ length: n }, () => mean + sd * Math.sqrt(-2 * Math.log(r() || 1e-9)) * Math.cos(2 * Math.PI * r()))
}

export const histogram = {
  Default: () => <Histogram series={[{ name: "Load time", values: normal(400, 320, 60, 7) }]} formatValue={(v) => `${Math.round(v)}`} />,
  Two: () => (
    <Histogram
      series={[
        { name: "Before", values: normal(300, 340, 70, 3) },
        { name: "After", values: normal(300, 260, 40, 5) },
      ]}
    />
  ),
}

export const boxPlot = {
  Default: () => (
    <BoxPlot
      groups={[
        { name: "Mon", values: normal(60, 40, 8, 1) },
        { name: "Tue", values: normal(60, 46, 10, 2) },
        { name: "Wed", values: [...normal(60, 38, 6, 3), 80, 4] },
      ]}
    />
  ),
  Violin: () => <BoxPlot violin groups={["A", "B", "C"].map((name, i) => ({ name, values: normal(120, 50 + i * 6, 9 + i * 2, i + 11) }))} />,
}

const r = seeded(42)
let price = 100
const CANDLES = Array.from({ length: 24 }, (_, i) => {
  const open = price
  const close = open + (r() - 0.48) * 6
  price = close
  return { label: `D${i + 1}`, open, close, high: Math.max(open, close) + r() * 3, low: Math.min(open, close) - r() * 3 }
})

export const candlestick = {
  Default: () => <Candlestick data={CANDLES} formatValue={(v) => v.toFixed(1)} />,
  OHLC: () => <Candlestick ohlc data={CANDLES} formatValue={(v) => v.toFixed(1)} />,
}

export const waterfall = {
  Default: () => (
    <Waterfall
      formatValue={(v) => `$${v}k`}
      data={[
        { label: "Start", value: 120 },
        { label: "Sales", value: 80 },
        { label: "Refunds", value: -25 },
        { label: "Costs", value: -60 },
        { label: "Q1", value: 0, total: true },
        { label: "Grants", value: 30 },
        { label: "End", value: 0, total: true },
      ]}
    />
  ),
}
