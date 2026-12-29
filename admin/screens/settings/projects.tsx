/** The project's schema to take elsewhere, and the server's projects, each its own database. */
import * as React from "react"
import { useSignal } from "@sluurp/react"
import { DownloadIcon, Trash2Icon } from "lucide-react"

import { Button } from "@/components/ui/button"
import { Checkbox } from "@/components/ui/checkbox"
import { CodeView } from "@/components/sluurp/code-view"
import { Tip } from "@/components/sluurp/tip"
import { api, collections, complain, loadProjects, notify, project, projects, switchProject } from "../../session"
import { ask } from "../../shell/ask"
import { Section } from "../parts"
import { tr } from "../../i18n"

export function ExportSection() {
  const [all] = useSignal(collections)
  const [current] = useSignal(project)
  const names = all.filter((c) => !c.name.startsWith("_")).map((c) => c.name)
  const [taking, setTaking] = React.useState<string[] | null>(null)
  const [doc, setDoc] = React.useState("")
  const chosen = taking ?? names
  const key = chosen.join(",")
  React.useEffect(() => {
    if (!chosen.length) return setDoc("")
    const everything = chosen.length === names.length
    api()
      .send("/export", everything ? {} : { query: { only: key } })
      .then((d: unknown) => setDoc(JSON.stringify(d, null, 2)), complain)
  }, [key, names.length])
  const download = () => {
    const link = document.createElement("a")
    link.href = URL.createObjectURL(new Blob([doc], { type: "application/json" }))
    link.download = `${current}-schema.json`
    link.click()
  }
  return (
    <Section title={tr("Export collections")} description={tr("The schema of this project, in the shape an import takes. What comes out goes back in: into another environment, or into this one after something went wrong.")}>
      <div className="grid gap-3 md:grid-cols-[12rem_minmax(0,1fr)]">
        <div className="grid max-h-96 content-start gap-1 overflow-y-auto">
          <div className="flex gap-1 pb-1">
            <Button size="xs" variant="outline" onClick={() => setTaking([...names])}>
              {tr("All")}
            </Button>
            <Button size="xs" variant="outline" onClick={() => setTaking([])}>
              {tr("None")}
            </Button>
          </div>
          {names.map((n) => (
            <label key={n} className="flex items-center gap-2 text-sm">
              <Checkbox checked={chosen.includes(n)} onCheckedChange={(on) => setTaking(on ? [...chosen, n] : chosen.filter((x) => x !== n))} />
              <span className="truncate font-mono text-xs">{n}</span>
            </label>
          ))}
        </div>
        {doc ? <CodeView code={doc} numbers={false} className="h-96 rounded-md border" /> : <p className="text-sm text-muted-foreground">{tr("Nothing selected.")}</p>}
      </div>
      <Button className="mt-3" disabled={!doc} onClick={download}>
        <DownloadIcon data-icon="inline-start" />
        {tr("Download as JSON")}
      </Button>
    </Section>
  )
}

export function ProjectsSection() {
  const [all] = useSignal(projects)
  const [current] = useSignal(project)
  const remove = async (name: string) => {
    if (!(await ask(tr("Delete the project {0}?", name), { body: tr("Its data and files are moved to snapshots/deleted on the server, where they can be put back by hand."), yes: tr("Delete project"), danger: true }))) return
    try {
      // Asked from another project: the one being deleted can't be open for the asking.
      if (current === name) await switchProject("default")
      const out = await api().send(`/projects/${encodeURIComponent(name)}`, { method: "DELETE" })
      await loadProjects()
      notify(out.moved ? tr("Project deleted; kept at {0}", out.keptAt) : tr("Project deleted; its data moves to {0} once nothing on the server uses it", out.keptAt))
    } catch (e) {
      complain(e)
    }
  }
  return (
    <Section
      title={tr("Projects")}
      description={tr("Each one is its own database file, with its own collections, its own accounts and its own signing secret. An application's data lives in one; the application itself is the files being served, which is a different thing and may not be registered here at all.")}
    >
      <ul className="grid gap-1">
        {all.map((name) => (
          <li key={name} className="flex min-h-9 items-center gap-2 text-sm">
            <span className="min-w-0 flex-1 truncate">
              {name}
              {name === current && <span className="text-muted-foreground">{` · ${tr("open here")}`}</span>}
            </span>
            {name !== "default" && (
              <Tip label={tr("Delete {0}", name)}>
                <Button variant="ghost" size="icon" className="text-muted-foreground hover:text-destructive" aria-label={tr("Delete {0}", name)} onClick={() => remove(name)}>
                  <Trash2Icon />
                </Button>
              </Tip>
            )}
          </li>
        ))}
      </ul>
    </Section>
  )
}
