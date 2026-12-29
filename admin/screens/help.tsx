/**
 * Help: Sluurp's own docs (sluurp.org's, embedded) and the docs each installed plugin ships (`docs/*.md`), on how to
 * set it up here and use it in an app. Its own place, apart from the settings: the topics and their pages beside the
 * page being read (on a phone, one then the other). The same pages agents read through the MCP's `help`.
 */
import * as React from "react"
import { ChevronLeftIcon } from "lucide-react"
import { useSignal } from "@sluurp/react"
import { cn } from "cn"
import { api } from "../session"
import { href, where } from "../route"
import { tr } from "../i18n"
import { islandOf, useExtensions } from "../extensions"

type Page = { page: string; title: string; description?: string }
type Topic = { plugin: string; title: string; pages: Page[] }
type Shown = { title: string; description?: string; html: string }

/** A page as the server made it safe: headings, lists, code, tables and links, read comfortably. */
const ARTICLE = cn(
  "max-w-[68ch] text-[15px] leading-7 text-foreground",
  "[&_h1]:mb-4 [&_h1]:text-2xl [&_h1]:font-semibold [&_h1]:tracking-tight [&_h1]:text-balance",
  "[&_h2]:mt-10 [&_h2]:mb-3 [&_h2]:text-lg [&_h2]:font-semibold [&_h2]:text-balance",
  "[&_h3]:mt-8 [&_h3]:mb-2 [&_h3]:font-semibold",
  "[&_p]:my-4 [&_p]:text-pretty [&_ul]:my-4 [&_ul]:list-disc [&_ul]:pl-6 [&_ol]:my-4 [&_ol]:list-decimal [&_ol]:pl-6 [&_li]:my-1",
  "[&_a]:underline [&_a]:underline-offset-2 [&_a]:[text-decoration-skip-ink:auto]",
  "[&_code]:rounded [&_code]:bg-muted [&_code]:px-1 [&_code]:py-0.5 [&_code]:font-mono [&_code]:text-[13px]",
  "[&_pre]:my-4 [&_pre]:overflow-x-auto [&_pre]:rounded-lg [&_pre]:border [&_pre]:bg-muted [&_pre]:p-3 [&_pre]:leading-5 [&_pre_code]:bg-transparent [&_pre_code]:p-0",
  "[&_table]:my-4 [&_table]:w-full [&_table]:text-sm [&_th]:border-b [&_th]:py-2 [&_th]:pr-3 [&_th]:text-left [&_td]:border-b [&_td]:py-2 [&_td]:pr-3",
  "[&_blockquote]:my-4 [&_blockquote]:border-l-2 [&_blockquote]:pl-4 [&_blockquote]:text-muted-foreground",
  "[&_img]:my-4 [&_img]:max-w-full [&_img]:rounded-lg [&_img]:border",
  "[overflow-wrap:break-word]",
)

/** Where the server put a plugin's island in a page: `<div data-help-island="name"></div>`, always a block of its own. */
const ISLAND = /<div data-help-island="([a-z0-9-]+)"><\/div>/

/** A page, cut where it names the plugin's islands: each drawn between the words around it, out of their styles. */
function Article({ plugin, html }: { plugin: string; html: string }) {
  const all = useExtensions()
  const parts = html.split(ISLAND)
  return (
    <div className="max-w-[68ch] text-[15px]">
      {parts.map((part, i) =>
        i % 2 ? <Island key={i} plugin={plugin} name={part} all={all} /> : part.trim() && <article key={i} className={ARTICLE} dangerouslySetInnerHTML={{ __html: part }} />,
      )}
    </div>
  )
}

function Island({ plugin, name, all }: { plugin: string; name: string; all: ReturnType<typeof useExtensions> }) {
  const Part = islandOf(all, plugin, name)
  return (
    <div className="my-6 rounded-lg border bg-card p-4">
      {Part ? <Part /> : <p className="text-sm text-muted-foreground">{tr("This part of the page is shown by the plugin, which has none of that name.")}</p>}
    </div>
  )
}

export function HelpScreen() {
  const [at] = useSignal(where)
  const [topics, setTopics] = React.useState<Topic[] | null>(null)
  const [shown, setShown] = React.useState<Shown | null>(null)
  const [problem, setProblem] = React.useState("")
  const plugin = at.detail
  const page = at.more

  React.useEffect(() => {
    api()
      .send("/help")
      .then((out: { topics: Topic[] }) => setTopics(out.topics))
      .catch(() => setProblem(tr("The docs could not be read.")))
  }, [])

  React.useEffect(() => {
    setShown(null)
    if (!plugin || !page) return
    let live = true
    api()
      .send(`/help/${encodeURIComponent(plugin)}/${encodeURIComponent(page)}`)
      .then((out: Shown) => live && setShown(out))
      .catch(() => live && setProblem(tr("This page could not be read.")))
    return () => void (live = false)
  }, [plugin, page])

  const reading = Boolean(plugin && page)
  return (
    <div className="flex min-h-0 flex-1 overflow-hidden">
      <nav aria-label={tr("Help")} className={cn("w-full shrink-0 overflow-y-auto border-r p-2 md:block md:w-64 md:p-3", reading && "hidden")}>
        {topics === null ? (
          <p className="p-2 text-sm text-muted-foreground">{problem || tr("Loading…")}</p>
        ) : !topics.length ? (
          <p className="p-2 text-sm text-muted-foreground">{tr("No installed plugin has docs yet. A plugin's docs are the Markdown files in its docs folder.")}</p>
        ) : (
          topics.map((t) => (
            <section key={`${t.plugin}:${t.title}`} className="mb-4">
              <h2 className="px-2 pb-1 text-xs font-medium text-muted-foreground">{t.title}</h2>
              <ul>
                {t.pages.map((p) => {
                  const current = plugin === t.plugin && page === p.page
                  return (
                    <li key={p.page}>
                      <a
                        href={href("help", t.plugin, p.page)}
                        aria-current={current ? "page" : undefined}
                        className={cn("block rounded-md px-2 py-1.5 text-sm hover:bg-muted", current && "bg-muted font-medium")}
                      >
                        {p.title}
                      </a>
                    </li>
                  )
                })}
              </ul>
            </section>
          ))
        )}
      </nav>
      <div className={cn("min-w-0 flex-1 overflow-y-auto p-4 md:p-8", !reading && "hidden md:block")}>
        {reading && (
          <a href={href("help")} className="mb-4 inline-flex items-center gap-1 text-sm text-muted-foreground md:hidden">
            <ChevronLeftIcon className="size-4" />
            {tr("Help")}
          </a>
        )}
        {!reading ? (
          <p className="text-sm text-muted-foreground">{tr("Choose a page: Sluurp's own docs, as sluurp.org has them, and each installed plugin's, on how to set it up here and use it in an app.")}</p>
        ) : shown ? (
          <Article plugin={plugin!} html={shown.html} />
        ) : (
          <p className="text-sm text-muted-foreground">{problem || tr("Loading…")}</p>
        )}
      </div>
    </div>
  )
}
