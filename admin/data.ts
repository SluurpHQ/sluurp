/**
 * What the screens share about a project's data: how a collection and a related record are named, which
 * collections hold people who sign in, and the records of a collection as the API pages them.
 */
import { signal } from "@sluurp/twist/signals"
import { api, collections, type Collection, type Field } from "./session"

export type Row = Record<string, any> & { id: string }
export type Page = { items: Row[]; page: number; perPage: number; totalItems: number; totalPages: number }

/** A collection's name as a heading reads it (`album_photos` is Album photos); Sluurp's own (`_users`) as they are. */
export const displayName = (name: string) => (name.startsWith("_") || !name ? name : (name[0]!.toUpperCase() + name.slice(1)).replaceAll("_", " "))

/** Whether a record of this collection is a person who signs in: an auth collection, or one extending one. */
export const carriesIdentity = (c?: Collection | null) => c?.type === "auth" || Boolean(c?.extends)

/** A collection's fields, as `schema` holds them. */
export const fieldsOf = (c?: Collection | null): Field[] => ((c?.schema as Field[] | undefined) ?? [])

export const collectionNamed = (name: string) => collections.peek().find((c) => c.name === name) ?? null

/** A related record named for a reader: its first two text fields (a given and a family name), else its id. */
export function labelOf(collection: string, record: Row) {
  const named = fieldsOf(collectionNamed(collection))
    .filter((f) => f.type === "text" && record[f.name])
    .slice(0, 2)
    .map((f) => String(record[f.name]))
  return named.length ? named.join(" ") : record.id
}

/** Related records' names, by id, as they are looked up. */
export const relationLabels = signal(new Map<string, string>())

/** Looks up the names of the records `items` point to, for the relation fields of `collection`. */
export async function resolveRelations(collection: Collection, items: Row[]) {
  const known = relationLabels.peek()
  const found = new Map(known)
  await Promise.all(
    fieldsOf(collection)
      .filter((f) => f.relation)
      .map(async (field) => {
        const ids = [...new Set(items.map((r) => r[field.name]).filter(Boolean))].filter((id) => !known.has(id)) as string[]
        if (!ids.length) return
        try {
          const { items: rows } = await api().send(`/collections/${field.relation}/records`, {
            query: { perPage: ids.length, filter: ids.map((id) => `id = ${JSON.stringify(id)}`).join(" || ") },
          })
          for (const row of rows as Row[]) found.set(row.id, labelOf(String(field.relation), row))
        } catch {
          // A collection the caller may not list keeps showing the ids.
        }
      }),
  )
  relationLabels.set(found)
}

/** Records of a related collection whose first text field holds `term`, for a relation picker. */
export async function searchRelation(target: string, term: string): Promise<Row[]> {
  const text = fieldsOf(collectionNamed(target)).find((f) => f.type === "text")
  const filter = term && text ? `${text.name} ~ ${JSON.stringify(term)}` : term ? `id = ${JSON.stringify(term)}` : ""
  const { items } = await api().send(`/collections/${target}/records`, { query: { perPage: 20, filter } })
  const found = new Map(relationLabels.peek())
  for (const row of items as Row[]) found.set(row.id, labelOf(target, row))
  relationLabels.set(found)
  return items
}
