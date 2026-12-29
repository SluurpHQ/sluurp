// One page and nothing round it, for designer-eye's harness to load, measure and judge:
//   /?render&recipe=saas&preset=swiss      a recipe in a preset style
//   /?render&recipe=school&seed=42         … in a seeded style
//   /?render&list                          the recipes and presets, as JSON, for the harness to go through
//   /?render&story=Auto%20layout           a story's examples, one under another, with nothing else round them
//   /?render&site=bakery                   a demo site from ../../sluurp-demosites (bakery, studio, farm, …)
// window.__ready is set once the page has drawn and its fonts are in.
import { useEffect, type ReactNode } from "react"
import { RECIPES, Template, type RecipeName } from "@/components/sluurp/recipes"
import { PRESETS, seeded } from "@/lib/styles"
import { stories } from "../stories"
import Bakery from "../../../sluurp-demosites/app/sites/bakery"
import Studio from "../../../sluurp-demosites/app/sites/studio"
import Farm from "../../../sluurp-demosites/app/sites/farm"
import Kindergarten from "../../../sluurp-demosites/app/sites/kindergarten"
import Bank from "../../../sluurp-demosites/app/sites/bank"
import Artist from "../../../sluurp-demosites/app/sites/artist"
import Designer from "../../../sluurp-demosites/app/sites/designer"
// The demo sites beside the kit (sluurp-demosites, ported to React by its port.mjs): ?render&site=bakery
// Read on each render, not kept: a hot update swaps the imports in place, and a table made once would keep the old sites.
const sites = (): Record<string, () => ReactNode> => ({ bakery: Bakery, studio: Studio, farm: Farm, kindergarten: Kindergarten, bank: Bank, artist: Artist, designer: Designer })

export function Render() {
  const q = new URLSearchParams(location.search)
  useEffect(() => {
    void document.fonts.ready.then(() => requestAnimationFrame(() => ((window as any).__ready = true)))
  }, [])
  const site = q.get("site")
  if (site !== null) {
    const all = sites(), Site = all[site]
    if (!Site) return <pre>no site {site}: {Object.keys(all).join(", ")}</pre>
    return (
      <>
        <link rel="stylesheet" href="/demosites.css" />
        <Site />
      </>
    )
  }
  const story = q.get("story")
  if (story !== null) {
    const examples = stories[story] ?? {}
    return (
      <div className="grid gap-8 p-4">
        {Object.entries(examples).map(([title, Example]) => (
          <section key={title} data-example={title}>
            <Example />
          </section>
        ))}
      </div>
    )
  }
  if (q.has("list")) {
    return <pre id="list">{JSON.stringify({ recipes: Object.keys(RECIPES), presets: Object.keys(PRESETS) })}</pre>
  }
  const recipe = (q.get("recipe") ?? "saas") as RecipeName
  const seed = q.get("seed")
  const style = seed !== null ? seeded(Number(seed)) : PRESETS[q.get("preset") ?? Object.keys(PRESETS)[0]!]!
  return <Template recipe={recipe} style={style} />
}
