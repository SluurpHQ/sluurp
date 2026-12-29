import * as React from "react"
import { useLive } from "@sluurp/react"

/**
 * A collection's records drawn by `children` (a function of a record), kept current as they are added, changed and
 * removed: `empty` where there are none, nothing while they are on their way.
 *
 *     <Records from="posts" sort="-created" filter='status = "published"'>{(post) => <PostCard post={post} />}</Records>
 */
function Records<Row extends Record<string, any> = Record<string, any>>({
  from,
  sort,
  filter,
  expand,
  limit = 20,
  empty = null,
  children,
}: {
  from: string
  /** A field to sort by, `-` first for newest or largest first. */
  sort?: string
  /** Which records: the API's filter, `status = "published"`. */
  filter?: string
  /** Related records to embed, by field. */
  expand?: string
  limit?: number
  empty?: React.ReactNode
  children: (record: Row, index: number) => React.ReactNode
}) {
  const { rows, ready } = useLive<Row>(from, { sort, filter, expand, limit })
  if (!rows.length) return ready ? empty : null
  return rows.slice(0, limit).map((row, i) => <React.Fragment key={row.id ?? i}>{children(row, i)}</React.Fragment>)
}

export { Records }
