/**
 * Ctrl+K (or Cmd+K), and the sidebar's Search: the palette (palette-dialog.tsx), its code fetched the first time it
 * opens, then kept, so it closes as it opened.
 */
import * as React from "react"
import { loadAfresh } from "../load"

const PaletteDialog = React.lazy(() => loadAfresh(() => import("./palette-dialog")).then((m) => ({ default: m.PaletteDialog })))

export function Palette({ onNewCollection }: { onNewCollection: () => void }) {
  const [open, setOpen] = React.useState(false)
  const [wanted, setWanted] = React.useState(false)

  React.useEffect(() => {
    const key = (e: KeyboardEvent) => {
      if (e.key.toLowerCase() !== "k" || !(e.metaKey || e.ctrlKey) || e.altKey || e.shiftKey) return
      e.preventDefault()
      setWanted(true)
      setOpen((o) => !o)
    }
    document.addEventListener("keydown", key)
    return () => document.removeEventListener("keydown", key)
  }, [])

  if (!wanted) return null
  return (
    <React.Suspense>
      <PaletteDialog open={open} setOpen={setOpen} onNewCollection={onNewCollection} />
    </React.Suspense>
  )
}
