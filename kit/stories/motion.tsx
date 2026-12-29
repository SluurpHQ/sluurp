import { DatabaseIcon, GlobeIcon, LockIcon, ServerIcon, ZapIcon, BoxIcon } from "lucide-react"
import { useState } from "react"
import type { Timeline } from "@/lib/tween"
import { TimelineView } from "@/components/sluurp/timeline-view"
import { BuildUp, FanOut, IsoGrid, IsoStack, TerminalReplay, Words } from "@/components/sluurp/motion-scenes"

export const motion = {
  "Iso stack": () => <IsoStack mark="S" />,
  "Timeline view": () => {
    const [tl, setTl] = useState<Timeline | null>(null)
    return (
      <div className="grid gap-3">
        <FanOut targets={["react", "vue"]} onTimeline={setTl} />
        {tl && <TimelineView timeline={tl} />}
      </div>
    )
  },
  Terminal: () => (
    <TerminalReplay
      loop={2}
      lines={[
        { text: "bunx shadcn@latest add @sluurp/motion", typed: true },
        { text: "✔ Checking registry." },
        { text: "✔ Installing dependencies." },
        { text: "✔ Created 1 file.", tone: "good" },
      ]}
    />
  ),
  "Fan out": () => <FanOut command="bunx shadcn add" prefix="@sluurp/" />,
  "Iso grid": () => (
    <IsoGrid
      items={[
        { name: "Data", icon: <DatabaseIcon /> },
        { name: "Server", icon: <ServerIcon /> },
        { name: "Edge", icon: <GlobeIcon /> },
        { name: "Auth", icon: <LockIcon /> },
        { name: "Sync", icon: <ZapIcon /> },
        { name: "Files", icon: <BoxIcon /> },
      ]}
    />
  ),
  "Build up": () => (
    <BuildUp loop={2} className="grid gap-3">
      <h3 data-build className="text-xl font-semibold">
        <Words>One server, every app</Words>
      </h3>
      <p data-build className="text-muted-foreground">
        Data, auth, files and sync in one binary.
      </p>
      <div data-build className="h-24 rounded-xl border bg-muted/40" />
    </BuildUp>
  ),
}
