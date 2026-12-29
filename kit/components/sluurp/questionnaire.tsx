import * as React from "react"
import { cn } from "cn"

import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Kbd } from "@/components/ui/kbd"
import { Progress } from "@/components/ui/progress"
import { useControllable } from "@/hooks/use-controllable"
import { word } from "@/lib/words"

type QuestionnaireChoice = { value: string; label: string; description?: string }

type Answers = Record<string, string | string[]>

type QuestionnaireItem = {
  /** The answer's key. */
  name: string
  prompt: string
  description?: string
  choices?: QuestionnaireChoice[]
  /** Any number of the choices, rather than one. */
  multiple?: boolean
  /** Must be answered to go on; one that need not offers Skip. */
  required?: boolean
  /** A typed answer beside the choices, or instead of them. */
  input?: boolean | { label?: string; placeholder?: string }
  /** Asked only when this holds for the answers so far. */
  when?: (answers: Answers) => boolean
}

const empty = (v: string | string[] | undefined) => (Array.isArray(v) ? v.length === 0 : !v || !String(v).trim())

/**
 * Questions one at a time, as a form people answer: choices pressed or picked by their key (A, B, C), a typed
 * answer, Previous, Skip, Next; questions asked only when earlier answers call for them.
 */
function Questionnaire({
  items,
  answers: answersGiven,
  defaultAnswers = {},
  onAnswersChange,
  active: activeGiven,
  onActiveChange,
  shortcuts = "letters",
  validate,
  onSubmit,
  submitLabel = word("submit"),
  className,
  ...props
}: Omit<React.ComponentProps<"form">, "onSubmit"> & {
  items: QuestionnaireItem[]
  answers?: Answers
  defaultAnswers?: Answers
  onAnswersChange?: (answers: Answers) => void
  /** The question on show, by index. */
  active?: number
  onActiveChange?: (index: number) => void
  shortcuts?: "letters" | "numbers" | false
  /** A question's own check, after `required`: a message, or nothing when it is fine. */
  validate?: (item: QuestionnaireItem, answer: string | string[] | undefined, answers: Answers) => string | undefined | null
  onSubmit?: (answers: Answers) => void
  submitLabel?: string
}) {
  const [answers, setAnswers] = useControllable(answersGiven, defaultAnswers, onAnswersChange)
  const [active, setActive] = useControllable(activeGiven, 0, onActiveChange)
  const [error, setError] = React.useState("")
  const form = React.useRef<HTMLFormElement>(null)
  const applies = (i: number) => !!items[i] && (!items[i]!.when || items[i]!.when!(answers))
  const step = (from: number, by: 1 | -1) => {
    for (let i = from + by; i >= 0 && i < items.length; i += by) if (applies(i)) return i
    return -1
  }
  const clamped = Math.min(Math.max(active, 0), items.length - 1)
  const at = applies(clamped) ? clamped : Math.max(step(clamped, 1), step(clamped, -1), 0)
  const item = items[at]
  const last = step(at, 1) < 0
  const set = (name: string, value: string | string[]) => {
    setError("")
    setAnswers({ ...answers, [name]: value })
  }
  const check = () => {
    if (!item) return true
    const answer = answers[item.name]
    const problem = item.required && empty(answer) ? word("answer-needed") : validate?.(item, answer, answers)
    setError(problem ?? "")
    if (problem) requestAnimationFrame(() => form.current?.querySelector<HTMLElement>("input")?.focus())
    return !problem
  }
  const go = (by: 1 | -1) => {
    setError("")
    const to = step(at, by)
    if (to >= 0) setActive(to)
    requestAnimationFrame(() => form.current?.querySelector<HTMLElement>("fieldset")?.focus())
  }
  const pick = (value: string) => {
    if (!item) return
    if (!item.multiple) return set(item.name, value)
    const now = (answers[item.name] as string[] | undefined) ?? []
    set(item.name, now.includes(value) ? now.filter((v) => v !== value) : [...now, value])
  }
  const key = (i: number) => (shortcuts === "letters" ? String.fromCharCode(65 + i) : shortcuts === "numbers" ? String(i + 1) : "")
  const ids = React.useId()
  const input = item?.input ? (item.input === true ? {} : item.input) : null
  const fixed = new Set((item?.choices ?? []).map((c) => c.value))
  const answer = item ? answers[item.name] : undefined
  const typed = typeof answer === "string" && !fixed.has(answer) ? answer : ""
  return (
    <form
      ref={form}
      data-slot="questionnaire"
      noValidate
      className={cn("grid content-start gap-5", className)}
      onSubmit={(e) => {
        e.preventDefault()
        if (!last) return check() && go(1)
        if (!check()) return
        const asked = new Set(items.filter((_, i) => applies(i)).map((i) => i.name))
        onSubmit?.(Object.fromEntries(Object.entries(answers).filter(([k]) => asked.has(k))))
      }}
      onKeyDown={(e) => {
        if (!item?.choices || !shortcuts || e.ctrlKey || e.metaKey || e.altKey) return
        if ((e.target as HTMLElement).matches("input[type=text], textarea")) return
        const i = item.choices.findIndex((_, n) => key(n).toLowerCase() === e.key.toLowerCase())
        if (i < 0) return
        e.preventDefault()
        pick(item.choices[i]!.value)
      }}
      {...props}
    >
      <div className="grid gap-2">
        <span className="text-xs font-medium text-muted-foreground tabular-nums">
          {word("question-of").replace("{n}", String(at + 1)).replace("{total}", String(items.length))}
        </span>
        <Progress aria-label={word("progress")} value={(last ? 1 : (at + 1) / items.length) * 100} />
      </div>
      {item && (
        <fieldset
          key={item.name}
          data-slot="questionnaire-item"
          tabIndex={-1}
          aria-describedby={[item.description && `${ids}-description`, error && `${ids}-error`].filter(Boolean).join(" ") || undefined}
          aria-invalid={!!error}
          className="grid min-w-0 gap-3 border-0 p-0 outline-none"
        >
          <legend id={`${ids}-title`} className="mb-1 text-base leading-snug font-medium">
            {item.prompt}
          </legend>
          {item.description && (
            <p id={`${ids}-description`} className="-mt-2 text-sm text-muted-foreground">
              {item.description}
            </p>
          )}
          {!!item.choices?.length && (
            <div className="grid gap-2" role={item.multiple ? "group" : "radiogroup"} aria-labelledby={`${ids}-title`}>
              {item.choices.map((c, i) => {
                const chosen = Array.isArray(answer) ? answer.includes(c.value) : answer === c.value
                return (
                  <label
                    key={c.value}
                    data-checked={chosen}
                    className="relative flex items-start gap-3 rounded-lg border bg-background px-3 py-2.5 text-sm transition-colors hover:bg-muted/50 has-focus-visible:ring-3 has-focus-visible:ring-ring/50 data-[checked=true]:border-primary data-[checked=true]:bg-primary/5"
                  >
                    <input
                      type={item.multiple ? "checkbox" : "radio"}
                      name={item.name}
                      value={c.value}
                      checked={chosen}
                      aria-invalid={!!error}
                      className="sr-only"
                      onChange={() => pick(c.value)}
                    />
                    <span className="grid min-w-0 flex-1 gap-0.5">
                      <span className="font-medium">{c.label}</span>
                      {c.description && <span className="text-muted-foreground">{c.description}</span>}
                    </span>
                    {shortcuts && <Kbd aria-hidden="true">{key(i)}</Kbd>}
                  </label>
                )
              })}
            </div>
          )}
          {input && (
            <Input
              type="text"
              defaultValue={typed}
              placeholder={input.placeholder}
              aria-label={input.label ?? word("other-answer")}
              onChange={(e) => e.target.value.trim() && set(item.name, e.target.value)}
            />
          )}
          {error && (
            <p id={`${ids}-error`} role="alert" className="text-sm text-destructive">
              {error}
            </p>
          )}
        </fieldset>
      )}
      <div data-slot="questionnaire-actions" className="flex items-center gap-2">
        {at > 0 && (
          <Button type="button" variant="ghost" onClick={() => go(-1)}>
            {word("previous")}
          </Button>
        )}
        <span className="flex-1" />
        {item && !item.required && !last && (
          <Button
            type="button"
            variant="ghost"
            onClick={() => {
              const { [item.name]: _, ...rest } = answers
              setAnswers(rest)
              go(1)
            }}
          >
            {word("skip")}
          </Button>
        )}
        <Button type="submit">{last ? submitLabel : word("next")}</Button>
      </div>
    </form>
  )
}

export { Questionnaire, type QuestionnaireItem, type QuestionnaireChoice, type Answers }
