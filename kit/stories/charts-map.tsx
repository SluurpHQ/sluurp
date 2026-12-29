import { GeoMap, TileMap } from "@/components/sluurp/chart-map"

const CITIES = [
  { name: "Brussels", lon: 4.35, lat: 50.85, value: 1200 },
  { name: "Antwerp", lon: 4.4, lat: 51.22, value: 530 },
  { name: "Ghent", lon: 3.72, lat: 51.05, value: 260 },
  { name: "Liège", lon: 5.57, lat: 50.63, value: 197 },
  { name: "Bruges", lon: 3.22, lat: 51.21, value: 118 },
]

export const tileMap = {
  Places: () => <TileMap points={CITIES} />,
  Density: () => <TileMap density points={Array.from({ length: 200 }, (_, i) => ({ lon: 4.35 + Math.sin(i) * 0.4 * (i % 7) / 7, lat: 50.85 + Math.cos(i * 1.3) * 0.25 * (i % 5) / 5 }))} />,
}

export const geoMap = {
  Default: () => (
    <GeoMap
      formatValue={(v) => `${v}%`}
      values={[
        { country: "BEL", value: 72 },
        { country: "FRA", value: 64 },
        { country: "DEU", value: 81 },
        { country: "NLD", value: 77 },
        { country: "ESP", value: 58 },
        { country: "ITA", value: 55 },
        { country: "POL", value: 49 },
      ]}
    />
  ),
}
