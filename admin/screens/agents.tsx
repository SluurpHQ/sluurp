/**
 * Outside agents (Claude Code, Cursor, Codex…) on this app through Sluurp's MCP server: their keys, how to connect
 * one, and what they did, each change with a way to take it back.
 */
import * as React from "react"
import { CopyIcon } from "lucide-react"

import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Select, SelectContent, SelectGroup, SelectItem, SelectTrigger, SelectValue } from "@/components/ui/select"
import { Tip } from "@/components/sluurp/tip"
import { api, complain, notify } from "../session"
import { Page, Section } from "./parts"
import { tr } from "../i18n"
import { pageLanguage } from "@/lib/locale"

type Key = { id: string; name: string; scope: string; project: string; at: number }
type Tools = { key: boolean; liveTools: number; ownTools: number }
type Done = { n: number; at: number; tool: string; args: string; ok: boolean; said: string; undo: string | null; undone: boolean }

const scopes = () => [
  { value: "write", label: tr("Reads and writes") },
  { value: "read", label: tr("Reads only") },
]

/** Text to copy, with Copy inside its box at the top right, shown while pointed at (always, on touch). */
function Copyable({ text, block }: { text: string; block?: boolean }) {
  return (
    <div className="group/copy relative">
      {block ? (
        <pre className="overflow-x-auto rounded-md bg-muted p-2 pr-10 font-mono text-xs select-all">{text}</pre>
      ) : (
        <code className="block rounded-md bg-muted p-2 pr-10 font-mono text-xs break-all select-all">{text}</code>
      )}
      <Tip label={tr("Copy")}>
        <Button
          variant="ghost"
          size="icon-sm"
          aria-label={tr("Copy")}
          onClick={() => navigator.clipboard?.writeText(text).then(() => notify(tr("Copied")))}
          className="absolute top-1 right-1 opacity-0 transition-opacity group-hover/copy:opacity-100 focus-visible:opacity-100 [@media(hover:none)]:opacity-100"
        >
          <CopyIcon />
        </Button>
      </Tip>
    </div>
  )
}

export function AgentsScreen() {
  const [keys, setKeys] = React.useState<Key[]>([])
  const [tools, setTools] = React.useState<Tools | null>(null)
  const [made, setMade] = React.useState("")
  const [name, setName] = React.useState("")
  const [scope, setScope] = React.useState("write")

  const read = React.useCallback(async () => {
    setKeys(await api().send("/admin/mcp/keys").catch(() => []))
    setTools(await api().send("/admin/mcp").catch(() => null))
  }, [])
  React.useEffect(() => void read(), [read])

  const make = async () => {
    try {
      setMade((await api().send("/admin/mcp/key", { method: "POST", body: { name, scope } })).key)
      setName("")
      await read()
    } catch (e) {
      complain(e)
    }
  }
  const drop = async (id: string) => {
    try {
      await api().send(`/admin/mcp/keys/${id}`, { method: "DELETE" })
      setMade("")
      await read()
    } catch (e) {
      complain(e)
    }
  }

  // Signed in with OAuth when no key is given: the agent opens this admin to be allowed.
  const url = `${location.origin}/mcp`
  const claude = made ? `claude mcp add --transport http sluurp ${url} --header "Authorization: Bearer ${made}"` : `claude mcp add --transport http sluurp ${url}`
  const json = JSON.stringify({ mcpServers: { sluurp: made ? { url, headers: { Authorization: `Bearer ${made}` } } : { url } } }, null, 2)

  return (
    <Page>
      <Section
        title={tr("Outside agents")}
        description={tr(
          "Let Claude Code, Cursor, Codex or any agent that speaks MCP work on this app: read and change its components, compile them, see its data model. While the Storyboard is open here, they can also look at components at every size, review their design, run their tests and drive the Playground, with the same tools as the Storyboard's own agent.",
        )}
      >
        <div className="flex flex-col gap-3">
          {keys.length ? (
            <ul className="flex flex-col divide-y rounded-lg border text-sm">
              {keys.map((k) => (
                <li key={k.id} className="flex items-center gap-3 px-3 py-2">
                  <span className="min-w-0 flex-1 truncate">{k.name}</span>
                  <span className="hidden text-xs text-muted-foreground sm:inline">{k.scope === "read" ? tr("Reads only") : tr("Reads and writes")}</span>
                  <span className="text-xs text-muted-foreground">{k.project}</span>
                  <Button size="sm" variant="outline" onClick={() => drop(k.id)}>
                    {tr("Remove")}
                  </Button>
                </li>
              ))}
            </ul>
          ) : (
            <p className="text-sm">{tr("No key yet: agents can't connect.")}</p>
          )}
          <form
            className="flex flex-wrap items-center gap-2"
            onSubmit={(e) => {
              e.preventDefault()
              void make()
            }}
          >
            <Input className="w-48" value={name} onChange={(e) => setName(e.target.value)} placeholder={tr("Name, e.g. Claude Code")} aria-label={tr("Key name")} />
            <Select items={scopes()} value={scope} onValueChange={(v) => setScope(v as string)}>
              <SelectTrigger className="w-44" aria-label={tr("What it may do")}>
                <SelectValue />
              </SelectTrigger>
              <SelectContent><SelectGroup>
                {scopes().map((s) => (
                  <SelectItem key={s.value} value={s.value}>
                    {s.label}
                  </SelectItem>
                ))}
              </SelectGroup></SelectContent>
            </Select>
            <Button type="submit">{tr("Make a key")}</Button>
          </form>
          <p className="text-sm text-muted-foreground">
            {tr("No key is needed: an agent that signs in (OAuth) opens this admin for you to allow it, and its key is listed here. Or make one by hand. A read-only key can look, read and check, and changes nothing.")}
          </p>
          {made && (
            <p className="text-sm">
              {tr("The key is shown this once:")} <code className="font-mono text-xs break-all select-all">{made}</code>
            </p>
          )}
          <p className="text-sm font-medium">{tr("Claude Code")}</p>
          <Copyable text={claude} />
          <p className="text-sm font-medium">{tr("Cursor, Windsurf, Claude Desktop and others (mcp.json)")}</p>
          <Copyable text={json} block />
          {tools && (
            <p className="text-sm text-muted-foreground">
              {tools.liveTools ? tr("The Storyboard is open: {0} tools of its own besides the server's {1}.", tools.liveTools, tools.ownTools) : tr("{0} tools now; open the Storyboard for its live ones too.", tools.ownTools)}
            </p>
          )}
          <p className="text-sm text-muted-foreground">{tr("Prompts come with it: new-component, improve-component and fix-design, as slash commands in the agent.")}</p>
        </div>
      </Section>
      <Section title={tr("Activity")}>
        <Activity />
      </Section>
    </Page>
  )
}

/** What agents did, the latest first, kept up every two seconds while shown. */
function Activity() {
  const [done, setDone] = React.useState<Done[]>([])
  const read = React.useCallback(() => api().send("/admin/mcp/activity").then((got: Done[]) => setDone(got.reverse()), () => {}), [])
  React.useEffect(() => {
    void read()
    const every = setInterval(read, 2000)
    return () => clearInterval(every)
  }, [read])
  const undo = async (n: number) => {
    try {
      await api().send(`/admin/mcp/undo/${n}`, { method: "POST" })
      await read()
    } catch (e) {
      complain(e)
    }
  }
  if (!done.length) return <p className="text-sm text-muted-foreground">{tr("Nothing yet: what agents do shows here as they do it.")}</p>
  return (
    <ul className="flex max-h-96 flex-col divide-y overflow-y-auto rounded-lg border text-sm">
      {done.map((d) => (
        <li key={d.n} className="flex items-start gap-3 px-3 py-2">
          <span className="shrink-0 text-xs text-muted-foreground tabular-nums">{new Date(d.at * 1000).toLocaleTimeString(pageLanguage(), { hour: "2-digit", minute: "2-digit", second: "2-digit", hour12: false })}</span>
          <div className="min-w-0 flex-1">
            <p className={d.ok ? "truncate font-mono text-xs" : "truncate font-mono text-xs text-destructive"}>
              {d.tool} <span className="text-muted-foreground">{d.args}</span>
            </p>
            <p className="truncate text-xs text-muted-foreground">{d.said}</p>
          </div>
          {d.undo &&
            (d.undone ? (
              <span className="text-xs text-muted-foreground">{tr("Undone")}</span>
            ) : (
              <Button size="sm" variant="outline" onClick={() => undo(d.n)}>
                {tr("Undo")}
              </Button>
            ))}
        </li>
      ))}
    </ul>
  )
}
