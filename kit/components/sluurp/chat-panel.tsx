import * as React from "react"
import { CheckIcon, ChevronDownIcon, ChevronLeftIcon, CircleAlertIcon, CopyIcon, EllipsisIcon, PencilIcon, RotateCcwIcon, SendIcon, SparklesIcon, XIcon } from "lucide-react"
import { cn } from "cn"

import { Button } from "@/components/ui/button"
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu"
import { InputGroup, InputGroupAddon, InputGroupTextarea } from "@/components/ui/input-group"
import { Textarea } from "@/components/ui/textarea"
import { AgentToolSteps, type ToolStep } from "@/components/sluurp/agent-tool-steps"
import { Markdown } from "@/components/sluurp/markdown"
import { ago } from "@/components/sluurp/time-ago"
import { Tip } from "@/components/sluurp/tip"

type ChatTurn = {
  id: string
  /** "error": why a question got no answer, said where the answer would have been. */
  role: "user" | "assistant" | "tool" | "error"
  text: string
  created_at?: string
  /** A tool's call; else read from `text` ("name {json}"). */
  tool?: ToolStep
}

type Notice = { text: string; tone?: "error" | "info"; action?: { label: string; onClick: () => void }; onDismiss?: () => void }

type Approval = { title: React.ReactNode; detail?: React.ReactNode; onApply: () => void; onSkip: () => void }

const WORDS = {
  placeholder: "Ask anything",
  hello: "Ask a question to begin.",
  thinking: "Thinking…",
  stop: "Stop",
  retry: "Ask again",
  edit: "Edit",
  editReplaces: "Later messages will be replaced.",
  copy: "Copy",
  copied: "Copied",
  clear: "Start again",
  cancel: "Cancel",
  save: "Send",
  send: "Send",
  more: "More",
  back: "Back",
  usedTools: (n: number) => (n === 1 ? "Used 1 tool" : `Used ${n} tools`),
  failed: "It could not answer",
  apply: "Apply",
  skip: "Skip",
  toEnd: "To the latest",
  dismiss: "Dismiss",
}
type ChatWords = typeof WORDS

/** What went wrong, from an error's text: its JSON's `message` when it has one. */
export const failureText = (text: string) => {
  const at = text.indexOf("{")
  if (at >= 0) {
    try {
      const said = JSON.parse(text.slice(at))
      if (said && typeof said.message === "string") return said.message as string
    } catch {}
  }
  return text
}

const stepOf = (t: ChatTurn): ToolStep => {
  if (t.tool) return t.tool
  const at = t.text.indexOf(" ")
  if (at < 0) return { name: t.text }
  try {
    return { name: t.text.slice(0, at), input: JSON.parse(t.text.slice(at + 1)) }
  } catch {
    return { name: t.text.slice(0, at), result: t.text.slice(at + 1) }
  }
}

function useCopy() {
  const [copied, setCopied] = React.useState<string | null>(null)
  const copy = async (id: string, text: string) => {
    await navigator.clipboard?.writeText(text).catch(() => {})
    setCopied(id)
    setTimeout(() => setCopied((now) => (now === id ? null : now)), 1500)
  }
  return [copied, copy] as const
}

function CopyableCode({ code, words }: { code: string; words: ChatWords }) {
  const [copied, copy] = useCopy()
  return (
    <div className="group/code relative max-w-full min-w-0">
      <pre className="m-0 rounded-lg border bg-muted/40 p-3 pr-10 font-mono text-xs leading-5 whitespace-pre-wrap shadow-[inset_0_1px_1px_rgb(0_0_0/0.03)] [overflow-wrap:anywhere]">
        <code>{code}</code>
      </pre>
      <Button
        variant="outline"
        size="icon-sm"
        className="absolute top-[9px] right-[9px] bg-background opacity-0 transition-opacity duration-300 group-hover/code:opacity-100 focus-visible:opacity-100 [@media(hover:none)]:opacity-100"
        aria-label={copied ? words.copied : words.copy}
        onClick={() => copy("code", code)}
      >
        {copied ? <CheckIcon /> : <CopyIcon />}
      </Button>
    </div>
  )
}

function Mark({ mark, className }: { mark?: React.ReactNode; className?: string }) {
  return <span className={cn("flex size-8 shrink-0 items-center justify-center rounded-full bg-primary/10 text-primary [&_svg]:size-3.5", className)}>{mark ?? <SparklesIcon />}</span>
}

function Small({ label, onClick, disabled, children }: { label: string; onClick: () => void; disabled?: boolean; children: React.ReactNode }) {
  return (
    <Tip label={label}>
      <Button variant="ghost" size="icon-xs" className="size-5 text-muted-foreground [&_svg]:size-3" aria-label={label} disabled={disabled} onClick={onClick}>
        {children}
      </Button>
    </Tip>
  )
}

/**
 * A conversation with an assistant: questions and answers (Markdown, code to copy), what it did with its tools,
 * a question edited or asked again, an answer streamed as it is written, Stop, and the box to ask in.
 */
function ChatPanel({
  title,
  subtitle,
  turns,
  asking,
  writing,
  unanswered,
  loaded = true,
  onAsk,
  onStop,
  onRetry,
  onEdit,
  onClear,
  onBack,
  answerActions,
  mark,
  words: given,
  below,
  notice,
  pending,
  disabled = false,
  head = true,
  className,
}: {
  title: React.ReactNode
  subtitle?: React.ReactNode
  turns: ChatTurn[]
  asking: boolean
  /** The answer so far, while it is written. */
  writing?: string
  /** Why the last question has no answer, when it has none. */
  unanswered?: string | null
  loaded?: boolean
  onAsk: (text: string) => unknown
  onStop?: () => void
  /** Ask the last question again, or from this one. */
  onRetry?: (from?: ChatTurn) => void
  onEdit?: (turn: ChatTurn, text: string) => void
  onClear?: () => void
  /** Back to the list it is in, on a phone. */
  onBack?: () => void
  /** An answer's own actions, beside Copy. */
  answerActions?: (turn: ChatTurn) => React.ReactNode
  /** Its mark: the sparkle every AI wears, so it is never taken for a person. */
  mark?: React.ReactNode
  words?: Partial<ChatWords>
  /** Under the box: a menu of modes, a hint of the keys. */
  below?: React.ReactNode
  /** A bar above the box: why the last question has no answer, say. */
  notice?: Notice | null
  /** A change waiting for a yes: what it is, what it changes (a DiffCard), and the two answers. */
  pending?: Approval | null
  /** Nothing can be asked (no model, or not allowed): the box, Send, Try again and Edit are off; say why in `notice`. */
  disabled?: boolean
  /** Its own head; off inside an AgentSidebar, which has one. */
  head?: boolean
  className?: string
}) {
  const w = { ...WORDS, ...given }
  const [question, setQuestion] = React.useState("")
  const [editing, setEditing] = React.useState<string | null>(null)
  const [edited, setEdited] = React.useState("")
  const [copied, copy] = useCopy()
  const [above, setAbove] = React.useState(false)
  const scroller = React.useRef<HTMLUListElement>(null)
  // Kept at the end as the conversation grows, unless scrolled up to read.
  React.useLayoutEffect(() => {
    const el = scroller.current
    if (el && !above) el.scrollTop = el.scrollHeight
  }, [turns, writing, asking, unanswered])
  const ask = async (e?: React.FormEvent) => {
    e?.preventDefault()
    const text = question.trim()
    if (!text || asking) return
    setQuestion("")
    setAbove(false)
    try {
      await onAsk(text)
    } catch {
      setQuestion(text)
    }
  }
  const took = (it: ChatTurn, at: number) => {
    const q = turns.slice(0, at).reverse().find((t) => t.role === "user")
    const ms = q?.created_at && it.created_at ? Date.parse(it.created_at) - Date.parse(q.created_at) : NaN
    if (!(ms >= 0)) return ""
    const s = ms / 1000
    return ` · ${s < 10 ? s.toFixed(1) : Math.round(s)} s`
  }
  const hoverRow = "mt-0.5 flex h-5 items-center gap-0.5 opacity-0 transition-opacity focus-within:opacity-100 group-hover/turn:opacity-100 pointer-coarse:opacity-100"
  return (
    <div data-slot="chat-panel" className={cn("flex h-full min-h-0 w-full min-w-0 flex-col bg-background", className)}>
      {head && (
        <div className="flex h-14 shrink-0 items-center gap-2 border-b px-4 select-none">
          {onBack && (
            <Button variant="ghost" size="icon-sm" className="md:hidden" aria-label={w.back} onClick={onBack}>
              <ChevronLeftIcon />
            </Button>
          )}
          <Mark mark={mark} />
          <span className="grid min-w-0 flex-1">
            <span className="truncate text-sm font-semibold">{title}</span>
            {subtitle && <span className="truncate text-xs text-muted-foreground">{subtitle}</span>}
          </span>
          {onClear && turns.length > 0 && (
            <DropdownMenu>
              <DropdownMenuTrigger render={<Button variant="ghost" size="icon-sm" className="shrink-0 text-muted-foreground" aria-label={w.more} />}>
                <EllipsisIcon />
              </DropdownMenuTrigger>
              <DropdownMenuContent align="end">
                <DropdownMenuItem variant="destructive" onClick={onClear}>
                  {w.clear}
                </DropdownMenuItem>
              </DropdownMenuContent>
            </DropdownMenu>
          )}
        </div>
      )}
      <div className="relative flex min-h-0 flex-1 flex-col">
        <ul
          ref={scroller}
          className="min-h-0 flex-1 overflow-y-auto px-4 pt-4 pb-6"
          onScroll={(e) => {
            const el = e.currentTarget
            setAbove(el.scrollHeight - el.scrollTop - el.clientHeight > 24)
          }}
          aria-live="polite"
        >
          {!turns.length && loaded && (
            <li className="flex flex-col items-center gap-3 px-6 py-12 text-center">
              <Mark mark={mark} className="size-12 [&_svg]:size-6" />
              <p className="max-w-xs text-xs text-muted-foreground">{w.hello}</p>
            </li>
          )}
          {turns.map((it, at) => {
            if (it.role === "tool") {
              // A run of tool calls, drawn once, from its first.
              if (at > 0 && turns[at - 1]!.role === "tool") return null
              const run: ToolStep[] = []
              for (let k = at; k < turns.length && turns[k]!.role === "tool"; k++) run.push({ id: turns[k]!.id, ...stepOf(turns[k]!) })
              const last = turns.at(-1)?.role === "tool" && run.at(-1)?.id === turns.at(-1)!.id
              return (
                <li key={it.id} className="mt-6 first:mt-0">
                  <AgentToolSteps steps={run} running={asking && last} countLabel={w.usedTools} />
                </li>
              )
            }
            if (it.role === "error")
              return (
                <li key={it.id} className="mt-6 first:mt-0">
                  <div role="alert" className="flex items-start gap-2.5 rounded-xl border bg-card p-3 text-sm shadow-sm">
                    <span className="mt-px flex size-[22px] shrink-0 items-center justify-center rounded-full bg-destructive/10 text-destructive/80">
                      <CircleAlertIcon className="size-3.5" />
                    </span>
                    <div className="grid min-w-0 flex-1 gap-0.5">
                      <p className="font-medium">{w.failed}</p>
                      <p className="break-words text-muted-foreground">{failureText(it.text)}</p>
                    </div>
                    {onRetry && (
                      <Button variant="outline" size="xs" className="shrink-0" disabled={asking || disabled} onClick={() => onRetry()}>
                        {w.retry}
                      </Button>
                    )}
                  </div>
                </li>
              )
            const mine = it.role === "user"
            return (
              <li key={it.id} className={cn("group/turn flex items-end gap-2 first:mt-0", mine && "flex-row-reverse", !mine && turns[at - 1]?.role === "tool" ? "mt-3" : "mt-6")}>
                <div className={cn("grid", mine ? "max-w-[80%] justify-items-end" : "w-full min-w-0 justify-items-start")}>
                  {mine && editing === it.id ? (
                    <form
                      className="grid w-[min(32rem,100%)] justify-items-end gap-1.5"
                      onSubmit={(e) => {
                        e.preventDefault()
                        const text = edited.trim()
                        if (!text || text === it.text) return
                        setEditing(null)
                        onEdit?.(it, text)
                      }}
                    >
                      <Textarea
                        autoFocus
                        className="field-sizing-content min-h-0 w-full resize-none rounded-2xl rounded-br-md px-3 py-2 text-sm leading-6"
                        rows={1}
                        value={edited}
                        aria-label={w.edit}
                        onChange={(e) => setEdited(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Escape") setEditing(null)
                          if (e.key === "Enter" && !e.shiftKey) {
                            e.preventDefault()
                            e.currentTarget.form?.requestSubmit()
                          }
                        }}
                      />
                      <div className="flex flex-wrap items-center justify-end gap-1">
                        <span className="text-right text-xs text-muted-foreground">{w.editReplaces}</span>
                        <Button type="button" variant="ghost" size="sm" onClick={() => setEditing(null)}>
                          {w.cancel}
                        </Button>
                        <Button type="submit" size="sm" disabled={!edited.trim() || edited.trim() === it.text}>
                          {w.save}
                        </Button>
                      </div>
                    </form>
                  ) : (
                    <>
                      <div className={cn("text-sm break-words", mine ? "rounded-2xl bg-muted px-3 py-2 whitespace-pre-wrap" : "w-full")}>
                        {mine ? it.text : <Markdown text={it.text} className="gap-3 leading-normal" codeBlock={(code) => <CopyableCode code={code} words={w} />} />}
                      </div>
                      <div className={cn(hoverRow, mine ? "mr-2" : "-ml-1")}>
                        {mine && it.created_at && <span className="mr-1 text-[11px] text-muted-foreground">{ago(it.created_at)}</span>}
                        {mine && onRetry && !asking && (
                          <Small label={w.retry} disabled={disabled} onClick={() => onRetry(it)}>
                            <RotateCcwIcon />
                          </Small>
                        )}
                        {mine && onEdit && (
                          <Small label={w.edit} disabled={disabled} onClick={() => (setEdited(it.text), setEditing(it.id))}>
                            <PencilIcon />
                          </Small>
                        )}
                        {!mine && answerActions?.(it)}
                        <Small label={copied === it.id ? w.copied : w.copy} onClick={() => void copy(it.id, it.text)}>
                          {copied === it.id ? <CheckIcon /> : <CopyIcon />}
                        </Small>
                        {!mine && it.created_at && (
                          <span className="ml-1 text-[11px] text-muted-foreground">
                            {ago(it.created_at)}
                            {took(it, at)}
                          </span>
                        )}
                      </div>
                    </>
                  )}
                </div>
              </li>
            )
          })}
          {asking && (
            <li className="mt-3 flex items-end gap-2">
              {writing ? (
                <div className="w-full min-w-0 text-sm break-words">
                  <Markdown text={writing} />
                </div>
              ) : (
                <>
                  <Mark mark={mark} />
                  <span className="animate-pulse py-2 text-sm text-muted-foreground">{w.thinking}</span>
                </>
              )}
            </li>
          )}
          {unanswered && (
            <li role="status" className="mt-1 flex items-center justify-end gap-2 text-xs text-amber-700 dark:text-amber-500">
              <span className="min-w-0">{unanswered}</span>
              {turns.at(-1)?.role === "user" && onRetry && (
                <Button variant="ghost" size="xs" className="shrink-0" disabled={disabled} onClick={() => onRetry()}>
                  {w.retry}
                </Button>
              )}
            </li>
          )}
        </ul>
        {above && (
          <div className="pointer-events-none absolute inset-x-0 bottom-0 flex h-16 items-end justify-center bg-gradient-to-t from-background to-transparent pb-2">
            <Button
              variant="outline"
              size="icon-sm"
              className="pointer-events-auto rounded-full bg-background shadow-sm"
              aria-label={w.toEnd}
              onClick={() => scroller.current?.scrollTo({ top: scroller.current.scrollHeight, behavior: "smooth" })}
            >
              <ChevronDownIcon />
            </Button>
          </div>
        )}
      </div>
      <div className="grid shrink-0 gap-1.5 px-4 pt-2 pb-4">
        {notice && (
          <div role={(notice.tone ?? "error") === "error" ? "alert" : "status"} className="flex min-w-0 items-center gap-2 rounded-lg border bg-card py-1 pr-1 pl-2.5 text-xs shadow-xs">
            <span className={cn("size-1.5 shrink-0 rounded-full", (notice.tone ?? "error") === "error" ? "bg-destructive/80" : "bg-primary")} />
            <span className="min-w-0 flex-1 truncate">{failureText(notice.text)}</span>
            {notice.action && (
              <Button variant="ghost" size="xs" className="shrink-0" onClick={notice.action.onClick}>
                {notice.action.label}
              </Button>
            )}
            {notice.onDismiss && (
              <Button variant="ghost" size="icon-xs" className="shrink-0 text-muted-foreground" aria-label={w.dismiss} onClick={notice.onDismiss}>
                <XIcon />
              </Button>
            )}
          </div>
        )}
        {pending && (
          <div role="group" aria-label={typeof pending.title === "string" ? pending.title : undefined} className="grid min-w-0 gap-2 rounded-xl border bg-card p-2.5 text-sm shadow-sm">
            <div className="flex min-w-0 items-center gap-2">
              <span className="min-w-0 flex-1 truncate font-medium">{pending.title}</span>
              <Button variant="ghost" size="sm" onClick={pending.onSkip}>
                {w.skip}
              </Button>
              <Button size="sm" onClick={pending.onApply}>
                {w.apply}
              </Button>
            </div>
            {pending.detail}
          </div>
        )}
        <form onSubmit={(e) => void ask(e)}>
          <InputGroup className="min-h-10 rounded-3xl">
            <InputGroupTextarea
              rows={1}
              value={question}
              autoComplete="off"
              placeholder={w.placeholder}
              aria-label={w.placeholder}
              disabled={disabled}
              className="max-h-40 min-h-0 py-2.5"
              onChange={(e) => setQuestion(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                  e.preventDefault()
                  e.currentTarget.form?.requestSubmit()
                }
              }}
            />
            <InputGroupAddon align="inline-end" className="self-end pb-1">
              {asking && onStop ? (
                <Button type="button" variant="ghost" size="icon-sm" className="rounded-full hover:bg-accent [&_svg]:size-[18px]" aria-label={w.stop} onClick={onStop}>
                  {/* A filled square in a ring: the stop every player uses. */}
                  <svg viewBox="0 0 24 24" aria-hidden="true">
                    <circle cx="12" cy="12" r="10" fill="none" stroke="currentColor" strokeWidth="2" />
                    <rect x="8" y="8" width="8" height="8" rx="1.5" fill="currentColor" />
                  </svg>
                </Button>
              ) : (
                <Button type="submit" variant="ghost" size="icon-sm" className="rounded-full text-primary hover:bg-primary/10" disabled={asking || disabled || !question.trim()} aria-label={w.send}>
                  <SendIcon />
                </Button>
              )}
            </InputGroupAddon>
          </InputGroup>
        </form>
        {below && <div className="flex min-w-0 items-center justify-end gap-2 px-1">{below}</div>}
      </div>
    </div>
  )
}

export { ChatPanel, type ChatTurn, type ChatWords, type Notice, type Approval }
