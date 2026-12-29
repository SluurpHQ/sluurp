import { useMemo, useState } from "react"
import { useSignal } from "@sluurp/react"
import { Button } from "@/components/ui/button"
import { PaletteEditor } from "@/components/sluurp/palette-editor"
import { PalettePicker, ThemePicker } from "@/components/sluurp/theme-picker"
import { createTheme, type ThemeChoice } from "@/lib/theme"
import { nicePalettes } from "@/lib/palettes"

// The gallery's own theme: chosen in these stories, painted on the whole page, kept in this browser.
let theme: ReturnType<typeof createTheme> | undefined
const useGalleryTheme = () => useMemo(() => (theme ??= createTheme({ storageKey: "sluurp.kit.theme" })), [])

export const themePicker = {
  Default: () => {
    const t = useGalleryTheme()
    const [mine] = useSignal(t.mine)
    return (
      <div className="flex max-w-sm flex-col gap-3">
        <ThemePicker value={typeof mine === "string" ? mine : null} onValueChange={(name) => t.choose(name)} />
        <div className="flex gap-2">
          <Button>Primary</Button>
          <Button variant="secondary">Secondary</Button>
          <Button variant="outline">Outline</Button>
        </div>
      </div>
    )
  },
}

export const paletteEditor = {
  Default: () => {
    const t = useGalleryTheme()
    const [mine] = useSignal<ThemeChoice>(t.mine)
    const [vivid, setVivid] = useState<number | undefined>(60)
    return (
      <PaletteEditor
        className="max-w-sm"
        value={Array.isArray(mine) ? mine : null}
        onValueChange={(palette) => t.choose(palette)}
        saturation={vivid}
        onSaturationChange={(v) => setVivid(v ?? 60)}
      />
    )
  },
  Picker: () => {
    const t = useGalleryTheme()
    const [mine] = useSignal<ThemeChoice>(t.mine)
    return (
      <div className="max-w-xs">
        <PalettePicker value={Array.isArray(mine) ? mine : null} onValueChange={(p) => t.choose(p)} plain="The default" offered={nicePalettes.slice(0, 8)} />
      </div>
    )
  },
}
