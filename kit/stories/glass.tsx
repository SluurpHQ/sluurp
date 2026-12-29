import { useState } from "react"
import { Slider } from "@/components/ui/slider"
import { FluidGround, LiquidGlass } from "@/components/sluurp/liquid-glass"
import { WaterDroplet } from "@/components/sluurp/water-droplet"

export const liquidGlass = {
  "Over a fluid": () => {
    const [ior, setIor] = useState(1.5)
    return (
      <div className="grid gap-3">
        <FluidGround className="grid h-72 place-items-center rounded-xl">
          <LiquidGlass className="grid h-28 w-64 place-items-center text-lg font-semibold text-white" ior={ior}>
            Liquid glass
          </LiquidGlass>
        </FluidGround>
        <label className="flex items-center gap-3 text-sm text-muted-foreground">
          Refraction
          <span className="w-48">
            <Slider min={1} max={2.4} step={0.05} value={[ior]} onValueChange={(v) => setIor(Array.isArray(v) ? v[0]! : v)} />
          </span>
        </label>
      </div>
    )
  },
  Frosted: () => (
    <div className="grid h-48 place-items-center rounded-xl bg-[linear-gradient(135deg,#f59e0b,#ec4899,#6366f1)]">
      <LiquidGlass className="px-6 py-4 text-sm font-medium">Frosted, over the page</LiquidGlass>
    </div>
  ),
  "Water droplet": () => (
    <FluidGround className="h-80 rounded-xl" colours={["#22d3ee", "#a78bfa", "#f472b6", "#fbbf24"]}>
      <WaterDroplet className="top-24 left-24" />
    </FluidGround>
  ),
}
