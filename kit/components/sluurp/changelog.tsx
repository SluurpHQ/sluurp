import * as React from "react"
import { cn } from "cn"

import { Badge } from "@/components/ui/badge"

type ChangelogData = {
  version: string | null
  entries: { version: string | null; date: string; sections: { title: string; items: string[] }[] }[]
}

// Each changelog fetched once a page, however many show it.
const fetched = new Map<string, Promise<ChangelogData>>()
const load = (of: string) => {
  if (!fetched.has(of))
    fetched.set(
      of,
      fetch(`/api/${of}/changelog`)
        .then((r) => (r.ok ? r.json() : { version: null, entries: [] }))
        .catch(() => ({ version: null, entries: [] })),
    )
  return fetched.get(of)!
}

/** The app's changelog (or Sluurp's own), as written in its CHANGELOG.md, or as given. */
function useChangelog(of: "app" | "sluurp", data?: ChangelogData) {
  const [got, setGot] = React.useState<ChangelogData | null>(data ?? null)
  React.useEffect(() => {
    if (!data) load(of).then(setGot)
  }, [of, data])
  return got
}

/** An item's words: `code`, **bold** and [links](…) as Markdown has them, nothing else. */
function Inline({ text }: { text: string }) {
  const out: React.ReactNode[] = []
  let at = 0
  for (const m of text.matchAll(/`([^`]+)`|\*\*([^*]+)\*\*|\[([^\]]+)\]\(([^)\s]+)\)/g)) {
    if (m.index > at) out.push(text.slice(at, m.index))
    if (m[1] !== undefined)
      out.push(
        <code key={m.index} className="rounded bg-muted px-1 py-0.5 font-mono text-[0.85em]">
          {m[1]}
        </code>,
      )
    else if (m[2] !== undefined)
      out.push(
        <strong key={m.index} className="font-semibold text-foreground">
          {m[2]}
        </strong>,
      )
    else
      out.push(
        /^(https?:|\/|#)/.test(m[4]!) ? (
          <a key={m.index} className="underline underline-offset-2" href={m[4]}>
            {m[3]}
          </a>
        ) : (
          m[3]
        ),
      )
    at = m.index + m[0].length
  }
  if (at < text.length) out.push(text.slice(at))
  return out
}

/** The version, as a badge (a link to the changelog with `href`). */
function Version({ of = "app", data, prefix = "v", href, className }: { of?: "app" | "sluurp"; data?: ChangelogData; prefix?: string; href?: string; className?: string }) {
  const got = useChangelog(of, data)
  if (!got?.version) return null
  const badge = (
    <Badge variant="outline" className={cn("font-mono text-xs tabular-nums", className)}>
      {prefix}
      {got.version}
    </Badge>
  )
  return href ? (
    <a href={href} aria-label={`Version ${got.version}: what's new`}>
      {badge}
    </a>
  ) : (
    badge
  )
}

/** What changed, version by version, newest first: the newest `limit`, and Unreleased unless `released`. */
function Changelog({ of = "app", data, limit, released = false, className }: { of?: "app" | "sluurp"; data?: ChangelogData; limit?: number; released?: boolean; className?: string }) {
  const got = useChangelog(of, data)
  const all = (got?.entries ?? []).filter((e) => !released || e.version)
  return (
    <div data-slot="changelog" className={cn("grid gap-8", className)}>
      {!got ? (
        <p className="text-sm text-muted-foreground">Loading…</p>
      ) : !all.length ? (
        <p className="text-sm text-muted-foreground">No changes written down yet.</p>
      ) : (
        all.slice(0, limit && limit > 0 ? limit : all.length).map((e, i) => (
          <section key={e.version ?? `unreleased-${i}`} className="grid gap-3">
            <header className="flex flex-wrap items-baseline gap-x-3 gap-y-1">
              <h3 className="text-lg font-semibold tracking-tight">{e.version ? `v${e.version}` : "Unreleased"}</h3>
              {e.date && (
                <time className="text-sm text-muted-foreground" dateTime={e.date}>
                  {e.date}
                </time>
              )}
            </header>
            {e.sections.map((s, k) => (
              <div key={k} className="grid gap-1.5">
                {s.title && <h4 className="text-xs font-semibold tracking-wide text-muted-foreground uppercase">{s.title}</h4>}
                <ul className="grid list-disc gap-1.5 pl-5 text-sm leading-relaxed text-muted-foreground">
                  {s.items.map((item, j) => (
                    <li key={j}>
                      <Inline text={item} />
                    </li>
                  ))}
                </ul>
              </div>
            ))}
          </section>
        ))
      )}
    </div>
  )
}

export { Changelog, Version, type ChangelogData }
