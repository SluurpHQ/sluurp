import { useState } from "react"
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card"
import { InfiniteCanvas, type CanvasView } from "@/components/sluurp/infinite-canvas"

const FRAMES = [
  { title: "Sign in", x: 40, y: 40 },
  { title: "Dashboard", x: 340, y: 40 },
  { title: "Settings", x: 40, y: 260 },
  { title: "Billing", x: 340, y: 260 },
]

export const infiniteCanvas = {
  Board: () => {
    const [view, setView] = useState<CanvasView>({ x: 0, y: 0, zoom: 1 })
    return (
      <div className="grid gap-2">
        <div className="h-96 overflow-hidden rounded-xl border">
          <InfiniteCanvas onViewChange={setView}>
            {FRAMES.map((f) => (
              <Card key={f.title} className="absolute w-64" style={{ left: f.x, top: f.y }}>
                <CardHeader>
                  <CardTitle>{f.title}</CardTitle>
                </CardHeader>
                <CardContent className="text-sm text-muted-foreground">Wheel to scroll, Ctrl and the wheel to zoom, Space and a drag to pan.</CardContent>
              </Card>
            ))}
          </InfiniteCanvas>
        </div>
        <p className="font-mono text-xs text-muted-foreground tabular-nums">
          {Math.round(view.x)}, {Math.round(view.y)} at {Math.round(view.zoom * 100)}%
        </p>
      </div>
    )
  },
}
