// Pictures made ready in the browser: turned upright, cropped, scaled down and re-encoded before they are sent, so a
// 12MB phone photo leaves as a ~150KB JPEG and the server never has to decode it.

export type ResizeOptions = {
  /** Longest side, in pixels (default 1000). */
  size?: number
  /** Crop to a centred square first (default true). */
  square?: boolean
  /** Output type (default image/jpeg). */
  type?: "image/jpeg" | "image/webp" | "image/png"
  /** Encoder quality, 0–1 (default 0.85). */
  quality?: number
  /** The part to keep, in upright source pixels; overrides `square`. */
  crop?: Crop
}

/** A region of a picture, in its upright pixels. */
export type Crop = { x: number; y: number; width: number; height: number }

/** A picture file, upright, cropped, scaled and re-encoded. */
export async function resizeImage(file: Blob, options: ResizeOptions = {}): Promise<File> {
  const { size = 1000, square = true, type = "image/jpeg", quality = 0.85, crop } = options
  // EXIF orientation applied by the decoder: a portrait photo stays portrait.
  const bitmap = await createImageBitmap(file, { imageOrientation: "from-image" })
  try {
    const side = Math.min(bitmap.width, bitmap.height)
    const sw = crop ? crop.width : square ? side : bitmap.width
    const sh = crop ? crop.height : square ? side : bitmap.height
    const sx = crop ? crop.x : (bitmap.width - sw) / 2
    const sy = crop ? crop.y : (bitmap.height - sh) / 2
    const scale = Math.min(1, size / Math.max(sw, sh))
    const w = Math.max(1, Math.round(sw * scale))
    const h = Math.max(1, Math.round(sh * scale))
    const canvas = document.createElement("canvas")
    canvas.width = w
    canvas.height = h
    const ctx = canvas.getContext("2d")!
    // JPEG has no transparency: a transparent PNG goes on white, not black.
    if (type === "image/jpeg") {
      ctx.fillStyle = "#fff"
      ctx.fillRect(0, 0, w, h)
    }
    ctx.imageSmoothingEnabled = true
    ctx.imageSmoothingQuality = "high"
    ctx.drawImage(bitmap, sx, sy, sw, sh, 0, 0, w, h)
    const blob = await new Promise<Blob>((resolve, reject) => canvas.toBlob((b) => (b ? resolve(b) : reject(new Error("could not encode image"))), type, quality))
    const ext = type.split("/")[1]!.replace("jpeg", "jpg")
    const base = (file as File).name?.replace(/\.[^.]*$/, "") || "picture"
    return new File([blob], `${base}.${ext}`, { type })
  } finally {
    bitmap.close()
  }
}

/**
 * A photo about to be sent, made reasonable: upright, its longest side at most `size`, as a JPEG. Returned unchanged
 * when it is not a photo (a document, a GIF that may move, an SVG), already small enough, or would come out bigger.
 */
export async function shrinkPhoto(file: File, { size = 2048, quality = 0.85 }: { size?: number; quality?: number } = {}): Promise<File> {
  if (!/^image\/(jpeg|png|webp|heic|heif|avif)$/.test(file.type)) return file
  try {
    const bitmap = await createImageBitmap(file, { imageOrientation: "from-image" })
    const longest = Math.max(bitmap.width, bitmap.height)
    bitmap.close()
    if (longest <= size && file.size < 1024 * 1024) return file
    const made = await resizeImage(file, { size, square: false, quality, type: file.type === "image/png" ? "image/png" : "image/jpeg" })
    return made.size < file.size ? made : file
  } catch {
    // A format this browser cannot decode goes as it came.
    return file
  }
}
