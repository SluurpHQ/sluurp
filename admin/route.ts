/**
 * Where the admin is, in its address, as the old admin wrote it: `#/collections/<name>`, `#/collections/<name>/settings`,
 * `#/logs`, `#/sql`. A reload, or a link, lands there.
 */
import { signal } from "@sluurp/twist/signals"

const read = () => {
  const parts = location.hash.replace(/^#\/?/, "").split(/[/?]/).filter(Boolean)
  return { id: parts[0] ?? "", detail: parts[1] ? decodeURIComponent(parts[1]) : null, more: parts[2] ? decodeURIComponent(parts[2]) : null }
}

export const where = signal(read())
addEventListener("hashchange", () => where.set(read()))

/** A screen's address: `#/collections/posts`. */
export function href(id: string, detail?: string | null, more?: string | null): string {
  return `#/${id}${detail ? `/${encodeURIComponent(detail)}` : ""}${detail && more ? `/${encodeURIComponent(more)}` : ""}`
}

export function go(id: string, detail?: string | null, more?: string | null) {
  location.hash = href(id, detail, more)
}
