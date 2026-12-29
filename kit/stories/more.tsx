import { useState } from "react"
import { BellIcon, HomeIcon, MessageCircleIcon, SearchIcon } from "lucide-react"
import { Autocomplete } from "@/components/sluurp/autocomplete"
import { ColorPicker } from "@/components/sluurp/color-picker"
import { TabBar } from "@/components/sluurp/tab-bar"
import { TimelineSteps } from "@/components/sluurp/timeline-steps"

const FONTS = ["Inter", "Geist", "Geist Mono", "IBM Plex Sans", "Noto Sans", "Outfit", "Roboto", "Source Serif"]

export const autocomplete = {
  Default: () => {
    const [font, setFont] = useState("")
    return (
      <div className="grid max-w-xs gap-2">
        <Autocomplete value={font} onValueChange={setFont} suggestions={FONTS} placeholder="Font" noteOf={(f) => (f.includes("Mono") ? "mono" : "")} />
        <code className="text-xs text-muted-foreground">{JSON.stringify(font)}</code>
      </div>
    )
  },
}

export const colorPicker = {
  Default: () => {
    const [hex, setHex] = useState("#3b82f6")
    return (
      <div className="flex items-center gap-3">
        <ColorPicker value={hex} onValueChange={setHex} />
        <code className="text-xs text-muted-foreground">{hex}</code>
      </div>
    )
  },
}

export const tabBar = {
  Default: () => (
    <div className="relative h-24 overflow-hidden rounded-lg border [transform:translateZ(0)]">
      <TabBar
        onMore={() => {}}
        tabs={[
          { href: "#Tab bar", label: "Home", icon: <HomeIcon />, current: true },
          { href: "#s", label: "Search", icon: <SearchIcon /> },
          { href: "#m", label: "Messages", icon: <MessageCircleIcon />, badge: 3 },
          { href: "#n", label: "Alerts", icon: <BellIcon />, badge: 120 },
        ]}
      />
    </div>
  ),
}

const STEPS = [
  { title: "Ordered", time: "Mon", status: "completed" as const },
  { title: "Packed", time: "Tue", status: "completed" as const, note: "Left the warehouse at 6pm." },
  { title: "On its way", time: "Wed", status: "current" as const, description: "With the courier." },
  { title: "Delivered", status: "upcoming" as const },
]

export const timelineSteps = {
  Vertical: () => <TimelineSteps className="max-w-md" items={STEPS} />,
  Horizontal: () => <TimelineSteps orientation="horizontal" connector="dashed" items={STEPS} />,
}
