/**
 * The project's REST API, tried from here: every endpoint the OpenAPI document describes (`/api/openapi.json`),
 * grouped as it groups them; one chosen, its parameters and body filled in, sent as the one signed in or as somebody
 * who signs in to the app, and the answer shown, with the `curl` that does the same from a terminal.
 */
import * as React from "react"
import { useSignal } from "@sluurp/react"
import { ArrowLeftIcon, CheckIcon, ClockIcon, CopyIcon, DownloadIcon, PlayIcon, SearchIcon, XIcon } from "lucide-react"
import { cn } from "cn"

import { Button } from "@/components/ui/button"
import { Combobox, ComboboxContent, ComboboxEmpty, ComboboxInput, ComboboxItem, ComboboxList } from "@/components/ui/combobox"
import { Empty, EmptyDescription, EmptyHeader, EmptyTitle } from "@/components/ui/empty"
import { Input } from "@/components/ui/input"
import { CompleteInput, type Suggest } from "@/components/sluurp/complete-input"
import { fieldsSuggest, filterSuggest } from "../filter-suggest"
import { CodeView } from "@/components/sluurp/code-view"
import { Tip } from "@/components/sluurp/tip"
import { api, project } from "../session"
import { tr } from "../i18n"
import { pageLanguage } from "@/lib/locale"

type Param = { name: string; in: "path" | "query"; required?: boolean; description?: string; schema?: { enum?: unknown[] } }
type Operation = { key: string; method: string; path: string; tag: string; summary: string; description: string; params: Param[]; body: unknown }
type Answer = { status: number; ms: number; text: string; at?: number }
/** One request sent: what, when, with what, as whom, and what came back. */
type Sent = { key: string; values: Record<string, string>; body: string; status: number; at: number; ms?: number; answer?: string; as?: string; asName?: string }

const HISTORY = "sluurp.api.history"
/** An answer kept up to this long: a whole page of records is not needed to remember one. */
const KEEP = 20_000
const STATUS: Record<number, string> = {
  200: "OK", 201: "Created", 204: "No content", 400: "Bad request", 401: "Not signed in", 403: "Forbidden",
  404: "Not found", 409: "Conflict", 413: "Too large", 422: "Invalid", 429: "Too many requests", 500: "Server error",
}
// Each method's colour as a flat ground, the word darker in it.
const METHOD: Record<string, string> = {
  GET: "bg-[oklch(95.1%_0.026_236.824)] text-sky-800 dark:bg-[oklch(29.3%_0.066_243.157)] dark:text-sky-200",
  POST: "bg-[oklch(95%_0.052_163.051)] text-emerald-800 dark:bg-[oklch(26.2%_0.051_172.552)] dark:text-emerald-200",
  PATCH: "bg-[oklch(96.2%_0.059_95.617)] text-amber-800 dark:bg-[oklch(27.9%_0.077_45.635)] dark:text-amber-200",
  DELETE: "bg-[oklch(94.1%_0.03_12.58)] text-rose-800 dark:bg-[oklch(27.1%_0.105_12.094)] dark:text-rose-200",
}
const MYSELF = () => tr("myself (superuser)")

/** `album_photos` → "Album photos"; `_users` → "Users". */
/** A parameter's help as it is typed, by its name: a filter, fields to sort, expand or pick; nothing for the rest. */
const suggestFor = (collection: string, param: string): Suggest => {
  if (param === "filter") return filterSuggest(collection)
  if (param === "sort") return fieldsSuggest(collection, "sort")
  if (param === "expand") return fieldsSuggest(collection, "expand")
  if (param === "fields") return fieldsSuggest(collection, "list")
  return (before) => ({ from: before.length, items: [] })
}

const groupName = (tag: string) => {
  const words = tag.replace(/^_/, "").replace(/_/g, " ")
  return words.charAt(0).toUpperCase() + words.slice(1)
}
/** A path that may wrap after each slash rather than inside a word. */
const slashed = (path: string) => path.split("/").flatMap((part, i) => (i ? ["/", <wbr key={i} />, part] : [part]))
/** When, the short way for one row: "now", "5m", "14:02", "26 Sep". */
const ago = (at: number) => {
  const s = (Date.now() - at) / 1000
  if (s < 45) return tr("now")
  if (s < 3600) return tr("{0}m", Math.round(s / 60))
  const d = new Date(at)
  if (new Date().toDateString() === d.toDateString()) return d.toLocaleTimeString(pageLanguage(), { hour: "2-digit", minute: "2-digit", hourCycle: "h23" })
  return d.toLocaleDateString(pageLanguage(), { day: "numeric", month: "short" })
}
/** A parameter's help, split: an example goes inside the input; the words inside when short, else under it. */
const DEFAULTS: Record<string, string> = { page: "1", perPage: "30" }
const helpOf = (p: Param) => {
  const d = p.description ?? ""
  const example = /`([^`]+)`\s*$/.exec(d)?.[1]
  const words = (example ? d.slice(0, d.lastIndexOf("`" + example)) : d).replace(/[\s,:;]*(e\.g\.)?[\s,:;]*$/, "").replace(/`/g, "")
  if (example) return { inside: example, under: words }
  if (words.length <= 36) return { inside: (words || DEFAULTS[p.name] || "").toLowerCase(), under: "" }
  return { inside: DEFAULTS[p.name] ?? "", under: words }
}

const readHistory = (): Sent[] => {
  try {
    return JSON.parse(localStorage.getItem(HISTORY) ?? "[]")
  } catch {
    return []
  }
}
const writeHistory = (all: Sent[]) => {
  try {
    localStorage.setItem(HISTORY, JSON.stringify(all))
  } catch {
    // Full: keep fewer, without their answers.
    try {
      localStorage.setItem(HISTORY, JSON.stringify(all.slice(0, 10).map((h, i) => (i ? { ...h, answer: undefined } : h))))
    } catch {
      // Not kept in a private window.
    }
  }
}

function Method({ m }: { m: string }) {
  return <span className={cn("inline-flex w-14 shrink-0 justify-center rounded-[3px] px-1.5 py-0.5 font-mono text-[10px] font-semibold", METHOD[m])}>{m}</span>
}

/** A copy button that says it copied: a check for a moment. */
function CopyButton({ text, label, className }: { text: () => string; label: string; className?: string }) {
  const [copied, setCopied] = React.useState(false)
  return (
    <Tip label={copied ? tr("Copied") : label}>
      <Button
        variant="ghost"
        size="icon"
        className={className}
        aria-label={label}
        onClick={async () => {
          await navigator.clipboard?.writeText(text()).catch(() => {})
          setCopied(true)
          setTimeout(() => setCopied(false), 1500)
        }}
      >
        {copied ? <CheckIcon className="text-emerald-600 dark:text-emerald-400" /> : <CopyIcon />}
      </Button>
    </Tip>
  )
}

export function ApiScreen() {
  const [doc, setDoc] = React.useState<any>(null)
  const [problem, setProblem] = React.useState("")
  const [chosen, setChosen] = React.useState<Operation | null>(null)
  const [values, setValues] = React.useState<Record<string, string>>({})
  const [body, setBody] = React.useState("")
  const [answer, setAnswer] = React.useState<Answer | null>(null)
  const [sending, setSending] = React.useState(false)
  const [history, setHistory] = React.useState<Sent[]>(readHistory)
  const [current, setCurrent] = React.useState<Sent | null>(null)
  const [asWho, setAsWho] = React.useState("")
  const names = React.useRef(new Map<string, string>([["", MYSELF()]])).current
  const tokens = React.useRef(new Map<string, { token: string; until: number }>()).current
  const drafts = React.useRef(new Map<string, { values: Record<string, string>; body: string }>()).current
  const [on] = useSignal(project)

  React.useEffect(() => {
    api().send("/openapi.json").then(setDoc, (e: Error) => setProblem(e?.message ?? String(e)))
  }, [])

  const operations = React.useMemo<Operation[]>(() => {
    const out: Operation[] = []
    for (const [path, item] of Object.entries<any>(doc?.paths ?? {})) {
      for (const method of ["get", "post", "patch", "delete"]) {
        const op = item[method]
        if (!op) continue
        out.push({
          key: `${method} ${path}`,
          method: method.toUpperCase(),
          path,
          tag: op.tags?.[0] ?? "",
          summary: op.summary ?? "",
          description: op.description ?? "",
          params: op.parameters ?? [],
          body: op.requestBody?.content?.["application/json"]?.schema ?? null,
        })
      }
    }
    return out
  }, [doc])

  /** An example body from a schema: each writable field with a value of its type. */
  const exampleOf = (schema: any): Record<string, unknown> => {
    const s = schema?.$ref ? (doc?.components?.schemas?.[String(schema.$ref).split("/").pop()!] ?? {}) : schema
    const out: Record<string, unknown> = {}
    for (const [name, p] of Object.entries<any>(s?.properties ?? {})) {
      if (p.readOnly) continue
      out[name] = p.enum?.[0] ?? (p.type === "number" ? 0 : p.type === "boolean" ? false : p.format === "date-time" ? new Date().toISOString() : p.type === "string" ? "" : null)
    }
    return out
  }

  const pick = (op: Operation, from?: { values: Record<string, string>; body: string }, sent?: Sent) => {
    if (chosen) drafts.set(chosen.key, { values, body })
    const kept = from ?? drafts.get(op.key)
    setCurrent(sent ?? null)
    setChosen(op)
    setValues(kept?.values ?? {})
    setAnswer(sent?.answer !== undefined ? { status: sent.status, ms: sent.ms ?? 0, text: sent.answer, at: sent.at } : null)
    if (sent) {
      if (sent.as) names.set(sent.as, sent.asName ?? sent.as)
      setAsWho(sent.as ?? "")
    }
    setBody(kept?.body ?? (op.body ? JSON.stringify(exampleOf(op.body), null, 2) : ""))
  }

  /** The URL as it would be sent: path filled, query given, another project named. */
  const urlOf = (op: Operation) => {
    const path = op.path.replace(/\{(\w+)\}/g, (_, name: string) => encodeURIComponent(values[name] ?? `{${name}}`))
    const query = new URLSearchParams()
    for (const p of op.params) if (p.in === "query" && values[p.name]) query.set(p.name, values[p.name]!)
    if (on && on !== "default") query.set("project", on)
    const q = query.toString()
    return `${location.origin}${path}${q ? `?${q}` : ""}`
  }
  const curlOf = (op: Operation) => {
    const token = api().authStore?.token ?? ""
    const parts = [`curl -X ${op.method} '${urlOf(op)}'`, `  -H 'Authorization: ${token ? `${token.slice(0, 12)}…` : "<token>"}'`]
    if (op.body && body.trim()) parts.push(`  -H 'Content-Type: application/json'`, `  -d '${body.replace(/'/g, "'\\''")}'`)
    return parts.join(" \\\n")
  }
  /** The token to send with: yours, or theirs, asked for once and kept a few minutes (`impersonate`, logged). */
  const tokenFor = async (): Promise<string> => {
    if (!asWho) return api().authStore?.token ?? ""
    const kept = tokens.get(asWho)
    if (kept && kept.until > Date.now()) return kept.token
    const [collection, id] = asWho.split(":")
    const got = await api().send(`/collections/${collection}/records/${id}/impersonate`, { method: "POST", body: { ttl: 600 } })
    tokens.set(asWho, { token: got.token, until: Date.now() + 540_000 })
    return got.token
  }
  const send = async () => {
    const op = chosen
    if (!op) return
    setSending(true)
    const started = performance.now()
    try {
      const response = await fetch(urlOf(op), {
        method: op.method,
        // Sent by hand: its answer, whatever it is, is not a fault of the page.
        headers: { Authorization: await tokenFor(), "X-Sluurp-Try": "1", ...(op.body ? { "Content-Type": "application/json" } : {}) },
        body: op.body && body.trim() ? body : undefined,
      })
      const raw = await response.text()
      let text = raw
      try {
        text = JSON.stringify(JSON.parse(raw), null, 2)
      } catch {
        // Not JSON: shown as it came.
      }
      const ms = Math.round(performance.now() - started)
      setAnswer({ status: response.status, ms, text })
      const entry: Sent = { key: op.key, values, body: op.body ? body : "", status: response.status, at: Date.now(), ms, answer: text.length > KEEP ? `${text.slice(0, KEEP)}\n…` : text, as: asWho || undefined, asName: asWho ? names.get(asWho) : undefined }
      const next = [entry, ...history].slice(0, 20)
      setHistory(next)
      setCurrent(entry)
      writeHistory(next)
    } catch (e) {
      setAnswer({ status: 0, ms: Math.round(performance.now() - started), text: String((e as Error)?.message ?? e) })
    } finally {
      setSending(false)
    }
  }
  const forget = (entry: Sent) => {
    const next = history.filter((h) => h !== entry)
    setHistory(next)
    writeHistory(next)
  }
  const download = () => {
    const link = document.createElement("a")
    link.href = URL.createObjectURL(new Blob([JSON.stringify(doc, null, 2)], { type: "application/json" }))
    link.download = "openapi.json"
    link.click()
  }

  if (problem)
    return (
      <Empty className="flex-1">
        <EmptyHeader>
          <EmptyTitle>{tr("The API's description could not be read")}</EmptyTitle>
          <EmptyDescription>{problem}</EmptyDescription>
        </EmptyHeader>
      </Empty>
    )
  return (
    <div className="flex min-h-0 flex-1 flex-col md:flex-row">
      <List operations={operations} history={history} chosen={chosen} current={current} onPick={pick} onForget={forget} onDownload={download} exampleOf={exampleOf} />
      <div className={cn("min-h-0 min-w-0 flex-1 overflow-y-auto p-2 md:block md:p-3", chosen ? "block" : "hidden")}>
        {!chosen ? (
          <Empty className="h-full">
            <EmptyHeader>
              <EmptyTitle>{tr("Pick an endpoint to try it")}</EmptyTitle>
            </EmptyHeader>
          </Empty>
        ) : (
          <div className="grid max-w-3xl grid-cols-1 gap-2 md:gap-3">
            <div className="min-w-0 overflow-hidden rounded-lg border bg-card">
              <div className="flex min-w-0 items-center gap-2 border-b bg-muted/40 p-3">
                <Button variant="ghost" size="icon" className="-ml-1 shrink-0 md:hidden" aria-label={tr("All endpoints")} onClick={() => setChosen(null)}>
                  <ArrowLeftIcon />
                </Button>
                <Method m={chosen.method} />
                <code className="min-w-0 flex-1 font-mono text-sm [overflow-wrap:anywhere]">{slashed(chosen.path)}</code>
                <CopyButton text={() => curlOf(chosen)} label={tr("Copy as curl")} className="shrink-0" />
                <Tip label={tr("Send")}>
                  <Button size="icon" className="shrink-0" aria-label={tr("Send")} onClick={send} disabled={sending}>
                    <PlayIcon />
                  </Button>
                </Tip>
              </div>
              <dl className="grid grid-cols-1 gap-x-3 gap-y-1 p-3 text-sm sm:grid-cols-[7rem_minmax(0,1fr)] sm:items-center sm:gap-y-3">
                <dt className="text-muted-foreground">{tr("Does")}</dt>
                <dd className="font-medium">{chosen.summary}</dd>
                <dt className="mt-2 text-muted-foreground sm:mt-0">{tr("Access")}</dt>
                <dd className="min-w-0">
                  <Rule text={chosen.description} />
                </dd>
                <dt className="mt-2 text-muted-foreground sm:mt-0">{tr("Send as")}</dt>
                <dd className="min-w-0">
                  <SendAs value={asWho} onChange={setAsWho} names={names} />
                </dd>
              </dl>
            </div>

            <div className="min-w-0 overflow-hidden rounded-lg border bg-card">
              <Address url={urlOf(chosen)} />
              <div className="grid grid-cols-1 gap-x-3 gap-y-1 p-3 text-sm sm:grid-cols-[7rem_minmax(0,1fr)] sm:items-center sm:gap-y-3">
                {chosen.params.map((p) => {
                  const help = helpOf(p)
                  return (
                    <React.Fragment key={p.name}>
                      <label htmlFor={`param-${p.name}`} className="mt-2 truncate font-mono text-xs first:mt-0 sm:mt-0 sm:self-start sm:leading-8">
                        {p.name}
                        {p.required && <span className="text-destructive">*</span>} {p.in !== "query" && <span className="text-muted-foreground">{p.in}</span>}
                      </label>
                      <div className="grid min-w-0 gap-1">
                        {/* What may come next from the collection's fields: a filter's words, the fields to sort or expand by. */}
                        <CompleteInput
                          id={`param-${p.name}`}
                          placeholder={help.inside}
                          value={values[p.name] ?? ""}
                          onValueChange={(v) => setValues((all) => ({ ...all, [p.name]: v }))}
                          onEnter={() => void send()}
                          spacing={p.name === "filter"}
                          suggest={suggestFor(chosen.tag, p.name)}
                        />
                        {help.under && <span className="text-xs text-muted-foreground">{help.under}</span>}
                      </div>
                    </React.Fragment>
                  )
                })}
                {chosen.body ? (
                  <>
                    <span className="mt-2 self-start text-muted-foreground sm:mt-1.5">{tr("Body")}</span>
                    <CodeView code={body} editable numbers={false} onChange={setBody} className="rounded-md border bg-background text-[11px]" />
                  </>
                ) : null}
                {!chosen.params.length && !chosen.body && <span className="text-muted-foreground sm:col-span-2">{tr("Nothing to fill in")}</span>}
              </div>
            </div>

            {answer && (
              <div className="min-w-0 overflow-hidden rounded-lg border bg-card">
                <div className="flex items-center gap-2 border-b bg-muted/40 p-3 text-sm">
                  <span className={cn("rounded px-1.5 py-0.5 font-mono text-xs font-semibold", answer.status >= 200 && answer.status < 300 ? "bg-emerald-500/15 text-emerald-700 dark:text-emerald-300" : "bg-rose-500/15 text-rose-700 dark:text-rose-300")}>{answer.status || "—"}</span>
                  <span className="font-medium">{STATUS[answer.status] ?? (answer.status ? "" : tr("No answer"))}</span>
                  <span className="ml-auto text-muted-foreground tabular-nums">
                    {answer.at ? `${ago(answer.at)} · ` : ""}
                    {answer.ms} ms
                  </span>
                  <CopyButton text={() => answer.text} label={tr("Copy")} className="-my-1 size-7" />
                </div>
                <CodeView code={answer.text} numbers={false} className="max-h-[28rem]" />
              </div>
            )}
          </div>
        )}
      </div>
    </div>
  )
}

/** The URL a request goes to, its parts told apart. */
function Address({ url: href }: { url: string }) {
  const url = new URL(href)
  return (
    <div className="border-b bg-muted/40 p-3 font-mono text-xs leading-relaxed [overflow-wrap:anywhere]">
      <span className="text-muted-foreground">{url.origin}</span>
      <span className="font-medium">{slashed(decodeURIComponent(url.pathname))}</span>
      {[...url.searchParams.entries()].map(([k, v], i) => (
        <React.Fragment key={k}>
          <span className="text-muted-foreground">{i ? "&" : "?"}</span>
          <span className="text-sky-700 dark:text-sky-300">{k}</span>
          <span className="text-muted-foreground">=</span>
          <span className="text-amber-700 dark:text-amber-300">{v}</span>
        </React.Fragment>
      ))}
    </div>
  )
}

/** Who a request is sent as: you, or somebody who signs in to the app, found by email. */
function SendAs({ value, onChange, names }: { value: string; onChange: (v: string) => void; names: Map<string, string> }) {
  const [found, setFound] = React.useState<string[]>([""])
  const search = async (term: string) => {
    const words = term.trim()
    try {
      const page = await api().send("/collections/_users/records", { query: { perPage: 20, sort: "email", filter: words ? `email ~ ${JSON.stringify(words)}` : "" } })
      const keys = (page.items ?? []).map((u: { id: string; email?: string }) => {
        const key = `_users:${u.id}`
        names.set(key, String(u.email ?? u.id))
        return key
      })
      setFound(["", ...keys])
    } catch {
      setFound([""])
    }
  }
  React.useEffect(() => void search(""), [])
  return (
    <Combobox items={found} value={value} onValueChange={(v) => onChange((v as string) ?? "")} onInputValueChange={(t) => void search(t)} itemToStringLabel={(v: string) => names.get(v) ?? v} filter={null}>
      <ComboboxInput placeholder={MYSELF()} className="w-full" />
      <ComboboxContent>
        <ComboboxEmpty>{tr("Nobody matches that")}</ComboboxEmpty>
        <ComboboxList>
          {(v: string) => (
            <ComboboxItem key={v} value={v}>
              {names.get(v) ?? v}
            </ComboboxItem>
          )}
        </ComboboxList>
      </ComboboxContent>
    </Combobox>
  )
}

/** "Access rule: `…`": words as they are, or the rule coloured. */
function Rule({ text }: { text: string }) {
  const code = /`([^`]*)`/.exec(text)?.[1]
  if (!code) return <span className="block rounded-md bg-muted/60 px-2.5 py-1.5 font-mono text-xs leading-relaxed">{text.replace(/^Access rule:\s*/, "")}</span>
  const parts = code.split(/("[^"]*"|'[^']*'|@[\w.]+|&&|\|\||[!?]?[=~<>]=?|\b(?:null|true|false)\b|\b\d+(?:\.\d+)?\b)/)
  const tone = (t: string) =>
    /^["']/.test(t) ? "text-amber-700 dark:text-amber-300"
    : t.startsWith("@") ? "text-violet-700 dark:text-violet-300"
    : /^(&&|\|\|)$/.test(t) ? "font-semibold text-muted-foreground"
    : /^[!?=~<>]/.test(t) ? "text-muted-foreground"
    : /^(null|true|false|\d)/.test(t) ? "text-sky-700 dark:text-sky-300"
    : ""
  return (
    <code className="block rounded-md bg-muted/60 px-2.5 py-1.5 font-mono text-xs leading-relaxed break-words">
      {parts.map((t, i) => (i % 2 ? <span key={i} className={tone(t)}>{t}</span> : t))}
    </code>
  )
}

function List({
  operations, history, chosen, current, onPick, onForget, onDownload, exampleOf,
}: {
  operations: Operation[]
  history: Sent[]
  chosen: Operation | null
  current: Sent | null
  onPick: (op: Operation, from?: { values: Record<string, string>; body: string }, sent?: Sent) => void
  onForget: (s: Sent) => void
  onDownload: () => void
  exampleOf: (schema: unknown) => Record<string, unknown>
}) {
  const [find, setFind] = React.useState("")
  // Every word somewhere: the collection, what it does, the method or the path.
  const terms = find.trim().toLowerCase().split(/\s+/).filter(Boolean)
  const shown = operations.filter((o) => terms.every((t) => `${o.method} ${o.path} ${o.summary} ${groupName(o.tag)}`.toLowerCase().includes(t)))
  const rank = (t: string) => (t.startsWith("_") ? 1 : 0)
  const tags = [...new Set(shown.map((o) => o.tag))].sort((a, b) => rank(a) - rank(b))
  const byKey = new Map(operations.map((o) => [o.key, o]))
  const recent = history.filter((h) => byKey.has(h.key))
  const row = "flex w-full min-w-0 items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs"
  return (
    <div className={cn("min-h-0 flex-1 flex-col md:flex md:w-80 md:flex-none md:shrink-0 md:border-r", chosen ? "hidden" : "flex")}>
      <div className="flex items-center gap-1 border-b p-2">
        <div className="relative min-w-0 flex-1">
          <SearchIcon className="pointer-events-none absolute top-1/2 left-2.5 size-4 -translate-y-1/2 text-muted-foreground" />
          <Input type="search" className="pl-8" value={find} onChange={(e) => setFind(e.target.value)} placeholder={tr("Find an endpoint")} aria-label={tr("Find an endpoint")} />
        </div>
        <Tip label={tr("Download openapi.json")}>
          <Button variant="ghost" size="icon" aria-label={tr("Download openapi.json")} onClick={onDownload}>
            <DownloadIcon />
          </Button>
        </Tip>
      </div>
      {recent.length > 0 && (
        <div className="flex max-h-[40%] shrink-0 flex-col gap-0.5 overflow-x-hidden overflow-y-auto border-b p-2">
          <p className="flex items-center gap-1.5 px-2 py-1 text-xs font-medium text-muted-foreground">
            <ClockIcon className="size-3.5" />
            {tr("Recent")}
          </p>
          {recent.map((h, i) => {
            const o = byKey.get(h.key)!
            const ok = h.status >= 200 && h.status < 300
            const typed = Object.entries(h.values).filter(([, v]) => v).map(([k, v]) => `${k}=${v}`).join(" ")
            return (
              <div key={`${h.at}-${i}`} className="group relative">
                <button type="button" aria-current={current === h || undefined} className={cn(row, current === h ? "bg-accent" : "hover:bg-accent/60")} onClick={() => onPick(o, { values: h.values, body: h.body || (o.body ? JSON.stringify(exampleOf(o.body), null, 2) : "") }, h)}>
                  <Method m={o.method} />
                  <span className="min-w-0 shrink truncate text-sm">{`${groupName(o.tag)} · ${o.summary}`}</span>
                  <span className="min-w-0 flex-1 basis-0 truncate font-mono text-[11px] text-muted-foreground">
                    {typed}
                    {h.asName ? ` · ${tr("as")} ${h.asName}` : ""}
                  </span>
                  <span className="shrink-0 text-[11px] text-muted-foreground tabular-nums">{ago(h.at)}</span>
                  <span className={cn("shrink-0 font-mono text-[11px] max-md:mr-7 md:group-hover:opacity-0", ok ? "text-emerald-700 dark:text-emerald-300" : "text-rose-700 dark:text-rose-300")}>{h.status || "—"}</span>
                </button>
                <div className="absolute inset-y-0 right-1 flex items-center">
                  <Tip label={tr("Remove from recent")}>
                    <Button variant="ghost" size="icon-sm" aria-label={tr("Remove from recent")} className="text-muted-foreground md:opacity-0 md:group-hover:opacity-100 md:focus-visible:opacity-100" onClick={() => onForget(h)}>
                      <XIcon />
                    </Button>
                  </Tip>
                </div>
              </div>
            )
          })}
        </div>
      )}
      <div className="min-h-0 flex-1 overflow-y-auto p-2">
        {!tags.length && <p className="px-2 py-6 text-center text-sm text-muted-foreground">{operations.length ? tr("No endpoint matches") : tr("Loading…")}</p>}
        {tags.map((tag) => (
          <div key={tag} className="grid gap-0.5 border-t pt-2 pb-2 first:border-t-0 first:pt-0">
            <p className="flex items-center gap-1.5 px-2 py-1 text-xs font-medium text-muted-foreground">
              {groupName(tag)}
              {tag.startsWith("_") && <span className="rounded border px-1 text-[10px] font-normal">{tr("managed")}</span>}
            </p>
            {shown
              .filter((o) => o.tag === tag)
              .map((o) => (
                <button key={o.key} type="button" aria-current={chosen?.key === o.key ? "page" : undefined} className={cn(row, chosen?.key === o.key ? "bg-accent" : "hover:bg-accent/60")} onClick={() => onPick(o)}>
                  <Method m={o.method} />
                  <span className="min-w-0 truncate text-sm">{o.summary || o.path}</span>
                </button>
              ))}
          </div>
        ))}
      </div>
    </div>
  )
}
