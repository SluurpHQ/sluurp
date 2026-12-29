import { Mesh3D, Scatter3D, Surface } from "@/components/sluurp/chart-3d"

const seeded = (seed: number) => () => ((seed = (seed * 16807) % 2147483647) - 1) / 2147483646
const r = seeded(21)

export const scatter3D = {
  Groups: () => (
    <Scatter3D
      axes={["Width", "Depth", "Height"]}
      data={Array.from({ length: 150 }, (_, i) => {
        const g = i % 3
        return { x: g * 3 + r() * 2, y: g * 2 + r() * 2, z: g + r() * 3, group: ["Small", "Medium", "Large"][g] }
      })}
      formatValue={(v) => v.toFixed(1)}
    />
  ),
  Path: () => <Scatter3D line data={Array.from({ length: 400 }, (_, i) => ({ x: Math.cos(i / 20) * (1 + i / 200), y: Math.sin(i / 20) * (1 + i / 200), z: i / 40 }))} formatValue={(v) => v.toFixed(1)} />,
}

export const surface = {
  Default: () => <Surface z={Array.from({ length: 24 }, (_, i) => Array.from({ length: 24 }, (_, j) => Math.sin(i / 4) * Math.cos(j / 4) * 10))} formatValue={(v) => v.toFixed(1)} />,
}

export const mesh3D = {
  Default: () => (
    <Mesh3D
      data={Array.from({ length: 80 }, () => {
        const x = r() * 10
        const y = r() * 10
        return { x, y, z: Math.sin(x / 2) + Math.cos(y / 3) }
      })}
      formatValue={(v) => v.toFixed(2)}
    />
  ),
}
