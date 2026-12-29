/**
 * The admin's words, in the reader's language, from the same table as before (the app `_admin`). The key is the
 * English, so a screen reads as it says: `tr("Save changes")`; placeholders are positional, `tr("Sent to {0}.", a)`.
 */
import { createI18n } from "@sluurp/client/i18n"
import { languages, table } from "./i18n-table"

export const i18n = createI18n({ table, languages, storageKey: "sluurp.admin", appName: "Sluurp" })

export function tr(english: string, ...args: unknown[]): string {
  const key = english.replace(/\{(\d+)\}/g, "{{$1}}")
  const vars = Object.fromEntries(args.map((a, i) => [String(i), String(a ?? "")]))
  return i18n.text(key, "en") === undefined ? english.replace(/\{(\d+)\}/g, (_, i) => vars[i] ?? "") : i18n.t(key, vars)
}
