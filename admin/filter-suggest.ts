/**
 * What may come next in a filter, from the collection's own fields and the language's own words: a field, then through
 * a relation (`pupil.` offers the pupil's fields), then an operator, then a value the field can hold (a choice's words,
 * true or false, `@request.auth.id`), then `&&` or `||`. And for a parameter naming fields (`sort`, `expand`), the
 * fields. For the kit's CompleteInput.
 */
import type { Suggest, Suggestion } from "@/components/sluurp/complete-input"
import { collections } from "./session"

type F = { name: string; type: string; relation?: string; values?: string[] }

const SYSTEM: F[] = [
  { name: "id", type: "text" },
  { name: "created_at", type: "date" },
  { name: "updated_at", type: "date" },
  { name: "created_by", type: "text" },
  { name: "updated_by", type: "text" },
]

const OPERATORS: Suggestion[] = [
  { text: "=", hint: "equals" },
  { text: "!=", hint: "is not" },
  { text: ">", hint: "more than" },
  { text: ">=", hint: "at least" },
  { text: "<", hint: "less than" },
  { text: "<=", hint: "at most" },
  { text: "~", hint: "contains" },
  { text: "!~", hint: "doesn't contain" },
  { text: "^=", hint: "starts with" },
  { text: "$=", hint: "ends with" },
  { text: "in", hint: "one of", insert: 'in ("")' },
  { text: "not in", hint: "none of", insert: 'not in ("")' },
  { text: "?=", hint: "any value is" },
]

const fieldsOf = (name: string | undefined): F[] => {
  const c = collections.peek().find((x) => x.name === name)
  // One the admin does not list (the people behind sign-in): what every row has.
  if (!c) return name ? SYSTEM : []
  const schema = ((c.schema as F[] | undefined) ?? []).map((f) => ({ ...f, values: f.values ?? ((f as { options?: { values?: string[] } }).options?.values) }))
  const identity: F[] = c.type === "auth" || c.extends ? [{ name: "email", type: "email" }, { name: "verified", type: "bool" }] : []
  // A collection's own field by a system field's name (created_by as a link to users) is the one shown, once.
  const own = new Set(schema.map((f) => f.name))
  return [...SYSTEM.filter((f) => !own.has(f.name)), ...identity, ...schema]
}

/** The field a dotted path ends at, walked through relations from `collection`. */
const fieldAt = (collection: string, path: string[]): F | undefined => {
  let from = collection
  for (let i = 0; i < path.length; i++) {
    const f = fieldsOf(from).find((x) => x.name === path[i])
    if (!f) return undefined
    if (i === path.length - 1) return f
    if (f.type !== "relation" || !f.relation) return undefined
    from = f.relation
  }
  return undefined
}

/** A filter over `collection`. */
export const filterSuggest = (collection: string): Suggest => (before) => {
  // Inside an unfinished string: a choice's words, when the field before the operator is a choice; else nothing.
  const quotes = (before.match(/(?<!\\)"/g) ?? []).length
  if (quotes % 2 === 1) {
    const open = before.lastIndexOf('"')
    const m = /([\w.]+)\s*(?:=|!=|\?=|in\s*\(|not\s+in\s*\()\s*(?:"[^"]*"\s*,\s*)*"[^"]*$/.exec(before)
    if (m) {
      const typed = before.slice(open + 1).toLowerCase()
      const values = (fieldAt(collection, m[1]!.split("."))?.values ?? []).filter((v) => v.toLowerCase().startsWith(typed))
      return { from: open + 1, items: values.map((v) => ({ text: v, insert: `${v}"` })) }
    }
    return { from: before.length, items: [] }
  }
  const word = /[\w.@]*$/.exec(before)![0]
  const head = before.slice(0, before.length - word.length).trimEnd()
  const from = before.length - word.length
  const complete = /(?:"[^"]*"|\btrue|\bfalse|\bnull|-?\d+(?:\.\d+)?|@[\w.]+|\))$/.test(head) && !/(?:=|~|<|>|\bin|,|\()\s*$/.test(head)
  const afterOp = /([\w.]+)\s*(=|!=|>=|<=|>|<|~|!~|\^=|\$=|\?=)$/.exec(head)
  if (afterOp) {
    const field = fieldAt(collection, afterOp[1]!.split("."))
    const items: Suggestion[] = []
    if (field?.type === "bool") items.push({ text: "true" }, { text: "false" })
    for (const v of field?.values ?? []) items.push({ text: `"${v}"`, hint: "choice" })
    if (field?.type === "relation" || field?.name === "id") items.push({ text: "@request.auth.id", hint: "who is asking" })
    if (field?.type === "date") items.push({ text: "@now" }, { text: "@days_ago.7" })
    items.push({ text: '""', hint: "words", insert: '""' }, { text: "null" })
    return { from, items: items.filter((s) => s.text.startsWith(word)) }
  }
  const afterField = /([\w.]+)$/.exec(head)
  if (afterField && !complete && !/(&&|\|\||!|\()$/.test(head) && fieldAt(collection, afterField[1]!.split("."))) {
    return { from, items: OPERATORS.filter((o) => o.text.startsWith(word)) }
  }
  if (complete && head) return { from, items: [{ text: "&&", hint: "and" }, { text: "||", hint: "or" }].filter((s) => s.text.startsWith(word)) }
  return { from, items: [...fieldItems(collection, word, (f) => !!f), ...(!word ? [{ text: "!(", hint: "not", insert: "!(" }] : [])] }
}

/** Fields, or fields through relations, starting as `word` does. */
function fieldItems(collection: string, word: string, keep: (f: F) => boolean, taken = new Set<string>()): Suggestion[] {
  const path = word.split(".")
  const typed = path.pop() ?? ""
  let at = collection
  for (const step of path) {
    const f = fieldsOf(at).find((x) => x.name === step)
    if (!f || f.type !== "relation" || !f.relation) return []
    at = f.relation
  }
  const prefix = path.length ? `${path.join(".")}.` : ""
  return fieldsOf(at)
    .filter((f) => keep(f) && f.name.toLowerCase().startsWith(typed.toLowerCase()) && !taken.has(`${prefix}${f.name}`))
    .map((f) => ({ text: `${prefix}${f.name}`, hint: f.type === "relation" ? `→ ${f.relation}` : f.type }))
}

/** A parameter naming fields: one (`field`), a list (`fields`), a list with `-` for descending (`sort`), relations (`expand`). */
export const fieldsSuggest = (collection: string, kind: "one" | "list" | "sort" | "expand"): Suggest => (before) => {
  const start = kind === "one" ? 0 : before.lastIndexOf(",") + 1
  let word = before.slice(start).trimStart()
  let from = before.length - word.length
  const desc = kind === "sort" && word.startsWith("-")
  if (desc) {
    word = word.slice(1)
    from += 1
  }
  const taken = new Set(before.slice(0, start).split(",").map((w) => w.trim().replace(/^-/, "")).filter(Boolean))
  const items = fieldItems(collection, word, (f) => kind !== "expand" || f.type === "relation", taken)
  if (kind === "sort" && !word && !desc) items.push({ text: "-", hint: "descending", insert: "-" })
  return { from, items }
}
