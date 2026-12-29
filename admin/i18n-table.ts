/**
 * The admin's words as the page gets them: here, every language at once (developing, i18n.json read as it is edited).
 * A release ships English only and fetches the reader's language when it is chosen (scripts/build-admin.ts writes
 * that version of this module).
 */
import all from "./i18n.json" with { type: "json" }

export const table: Record<string, unknown> = all
export const languages: Record<string, () => Promise<Record<string, string>>> | undefined = undefined
