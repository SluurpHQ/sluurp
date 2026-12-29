import { useEffect, useState, type ComponentType } from "react"
import { cn } from "cn"
import { stories } from "../stories"

const names = Object.keys(stories).sort()
const current = () => decodeURIComponent(location.hash.slice(1)) || names[0]!

export function Gallery() {
  const [name, setName] = useState(current)
  useEffect(() => {
    const follow = () => setName(current())
    addEventListener("hashchange", follow)
    return () => removeEventListener("hashchange", follow)
  }, [])
  const story = stories[name] ?? {}
  return (
    <div className="flex min-h-svh flex-col md:flex-row">
      <nav className="flex shrink-0 gap-1 overflow-x-auto border-b p-2 md:w-56 md:flex-col md:border-r md:border-b-0">
        {names.map((n) => (
          <a key={n} href={`#${n}`} className={cn("rounded-md px-2 py-1 text-sm whitespace-nowrap hover:bg-muted", n === name && "bg-muted font-medium")}>
            {n}
          </a>
        ))}
      </nav>
      <main className="flex min-w-0 flex-1 flex-col gap-6 p-4 md:p-8">
        <h1 className="text-2xl font-semibold">{name}</h1>
        {Object.entries(story as Record<string, ComponentType>).map(([title, Story]) => (
          <section key={title} className="flex flex-col gap-3">
            <h2 className="text-sm font-medium text-muted-foreground">{title}</h2>
            <div className="rounded-xl border p-4 md:p-6">
              <Story />
            </div>
          </section>
        ))}
      </main>
    </div>
  )
}
