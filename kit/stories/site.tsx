import { useState } from "react"
import { Button } from "@/components/ui/button"
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Banner, Contact, Newsletter, Team } from "@/components/sluurp/marketing"
import { RECIPES, Template, type RecipeName } from "@/components/sluurp/recipes"
import { POINTS, PRESETS, seeded } from "@/lib/styles"

const presetItems = Object.entries(POINTS).map(([value, p]) => ({ value, label: p.title }))
const recipeItems = Object.entries(RECIPES).map(([value, r]) => ({ value, label: r.title }))

export const template = {
  Default: () => {
    const [recipe, setRecipe] = useState<RecipeName>("saas")
    const [preset, setPreset] = useState(presetItems[0]!.value)
    const [seed, setSeed] = useState<number | null>(null)
    const style = seed === null ? PRESETS[preset]! : seeded(seed)
    return (
      <div className="grid gap-3">
        <div className="flex flex-wrap items-center gap-2">
          <Select items={recipeItems} value={recipe} onValueChange={(v) => setRecipe(v as RecipeName)}>
            <SelectTrigger aria-label="Recipe" className="w-44">
              <SelectValue />
            </SelectTrigger>
            <SelectContent><SelectGroup>
              {recipeItems.map((r) => (
                <SelectItem key={r.value} value={r.value}>
                  {r.label}
                </SelectItem>
              ))}
            </SelectGroup></SelectContent>
          </Select>
          <Select items={presetItems} value={preset} onValueChange={(v) => (setPreset(v as string), setSeed(null))}>
            <SelectTrigger aria-label="Style" className="w-44">
              <SelectValue />
            </SelectTrigger>
            <SelectContent><SelectGroup>
              {presetItems.map((p) => (
                <SelectItem key={p.value} value={p.value}>
                  {p.label}
                </SelectItem>
              ))}
            </SelectGroup></SelectContent>
          </Select>
          <Button variant="outline" onClick={() => setSeed(Math.floor(Math.random() * 1e6))}>
            Another style
          </Button>
        </div>
        <div className="max-h-[42rem] overflow-auto rounded-xl border">
          <Template recipe={recipe} style={style} />
        </div>
      </div>
    )
  },
}

export const marketing = {
  Banner: () => (
    <Banner action={{ label: "Read more", href: "#" }} onClose={() => {}}>
      Sluurp now runs on Bun.
    </Banner>
  ),
  Newsletter: () => <Newsletter title="Stay in the loop" lead="One email a month, nothing else." onSubscribe={() => new Promise((r) => setTimeout(r, 300))} />,
  Team: () => <Team eyebrow="Team" title="The people" people={[{ name: "Ana Ruiz", role: "Founder", initials: "AR" }, { name: "Leo Grant", role: "Engineering", initials: "LG" }, { name: "Maya Chen", role: "Design", initials: "MC" }]} />,
  Contact: () => <Contact eyebrow="Contact" title="Write to us" ways={[{ label: "Email", value: "hello@example.com", href: "mailto:hello@example.com" }]} onSend={() => new Promise((r) => setTimeout(r, 300))} />,
}
