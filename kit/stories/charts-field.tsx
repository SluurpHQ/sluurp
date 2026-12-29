import { Contour, Heatmap, Parallel, PolarBars, Splom, Ternary } from "@/components/sluurp/chart-field"

const seeded = (seed: number) => () => ((seed = (seed * 16807) % 2147483647) - 1) / 2147483646

const DAYS = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
const HOURS = ["8", "10", "12", "14", "16", "18", "20"]

export const heatmap = {
  Default: () => {
    const r = seeded(3)
    return <Heatmap rows={DAYS} columns={HOURS} values={DAYS.map((_, i) => HOURS.map((_, j) => (i === 5 && j === 0 ? null : Math.round(20 + 60 * Math.sin((i + j) / 3) ** 2 + r() * 10))))} />
  },
}

export const contour = {
  Default: () => {
    const z = Array.from({ length: 20 }, (_, i) => Array.from({ length: 30 }, (_, j) => Math.sin(i / 4) * Math.cos(j / 5) + Math.exp(-((i - 10) ** 2 + (j - 20) ** 2) / 40)))
    return <Contour z={z} formatValue={(v) => v.toFixed(2)} />
  },
}

const r = seeded(9)
const IRIS = Array.from({ length: 60 }, (_, i) => {
  const g = i % 3
  return { group: ["Setosa", "Versicolor", "Virginica"][g]!, a: 5 + g * 0.8 + r(), b: 3.4 - g * 0.3 + r() * 0.6, c: 1.4 + g * 2 + r(), d: 0.2 + g * 0.8 + r() * 0.4 }
})

export const splom = {
  Default: () => (
    <Splom
      groups={IRIS.map((x) => x.group)}
      dimensions={[
        { name: "Sepal L", values: IRIS.map((x) => x.a) },
        { name: "Sepal W", values: IRIS.map((x) => x.b) },
        { name: "Petal L", values: IRIS.map((x) => x.c) },
        { name: "Petal W", values: IRIS.map((x) => x.d) },
      ]}
      formatValue={(v) => v.toFixed(1)}
    />
  ),
}

export const ternary = {
  Default: () => (
    <Ternary
      axes={["Sand", "Silt", "Clay"]}
      data={Array.from({ length: 24 }, (_, i) => ({ name: `Sample ${i + 1}`, a: r() * 60, b: r() * 40, c: r() * 30, group: i % 2 ? "Field" : "Lab" }))}
    />
  ),
}

export const parallel = {
  Default: () => (
    <Parallel
      labels={IRIS.map((_, i) => `Flower ${i + 1}`)}
      dimensions={[
        { name: "Sepal L", values: IRIS.map((x) => x.a) },
        { name: "Sepal W", values: IRIS.map((x) => x.b) },
        { name: "Petal L", values: IRIS.map((x) => x.c) },
        { name: "Petal W", values: IRIS.map((x) => x.d) },
      ]}
      formatValue={(v) => v.toFixed(1)}
    />
  ),
}

export const polarBars = {
  Default: () => (
    <PolarBars
      labels={["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]}
      series={[
        { name: "Rain", values: [80, 60, 55, 45, 50, 40, 30, 35, 50, 70, 85, 90] },
        { name: "Snow", values: [40, 35, 20, 5, 0, 0, 0, 0, 0, 5, 20, 35] },
      ]}
    />
  ),
}
