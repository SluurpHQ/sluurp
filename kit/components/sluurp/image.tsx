import * as React from "react"
import type { CollectionClient } from "@sluurp/client"
import { cn } from "cn"

const WIDTHS = [400, 800, 1200, 1600]

/**
 * A stored picture at the size it is shown: a record's file field as an image with a `srcset` of widths (or
 * cropped to `width` × `height` when both are given), lazy, decoded off the main thread, with the faint inner
 * edge a picture should have. `alt` is required: `""` for one that only decorates.
 */
function Image({
  from,
  id,
  field,
  src,
  alt,
  width,
  height,
  fit = "cover",
  format,
  quality,
  widths = WIDTHS,
  sizes,
  loading = "lazy",
  className,
  ...props
}: Omit<React.ComponentProps<"img">, "src" | "alt" | "width" | "height"> & {
  /** The collection the file is in (`client.collection("posts")`). */
  from?: CollectionClient
  id?: string
  field?: string
  /** A plain URL instead, for a picture not stored as a file. */
  src?: string
  alt: string
  width?: number
  height?: number
  fit?: "cover" | "contain"
  format?: string
  quality?: number
  widths?: number[]
  sizes?: string
}) {
  const transform = { fit, format, q: quality } as Record<string, unknown>
  const url = src ?? from!.fileUrl(id!, field!, { ...transform, w: width, h: height } as never)
  const set = src || (width && height) ? undefined : from!.srcset(id!, field!, widths, transform as never)
  return (
    <img
      data-slot="image"
      src={url}
      alt={alt}
      srcSet={set}
      sizes={sizes}
      width={width}
      height={height}
      loading={loading}
      decoding="async"
      className={cn("outline -outline-offset-1 outline-black/8 dark:outline-white/8", className)}
      {...props}
    />
  )
}

export { Image }
