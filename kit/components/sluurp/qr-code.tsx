"use client"

import * as React from "react"
import qrcode from "qrcode-generator"

import { cn } from "cn"

// Text is written as UTF-8 bytes, as other readers expect.
qrcode.stringToBytes = qrcode.stringToBytesFuncs["UTF-8"]!

/**
 * The code's SVG path for `text`, at the medium correction level (it survives a crease or a smudge): one square per
 * dark module, no quiet zone. Null when the text does not fit in a code (about 2 KB).
 */
function qrPath(text: string): { size: number; d: string } | null {
  const qr = qrcode(0, "M")
  try {
    qr.addData(text, "Byte")
    qr.make()
  } catch {
    return null
  }
  const size = qr.getModuleCount()
  let d = ""
  for (let y = 0; y < size; y++) for (let x = 0; x < size; x++) if (qr.isDark(y, x)) d += `M${x} ${y}h1v1h-1z`
  return { size, d }
}

/** A QR code inline, in `currentColor`, so it takes the colour of the text around it (dark mode included). */
function QrCode({ text, label, className }: { text: string; label?: string; className?: string }) {
  const code = React.useMemo(() => qrPath(text), [text])
  return (
    <svg role="img" aria-label={label} viewBox={code ? `0 0 ${code.size} ${code.size}` : "0 0 1 1"} shapeRendering="crispEdges" className={cn("size-32", className)}>
      {code && <path d={code.d} fill="currentColor" />}
    </svg>
  )
}

export { QrCode }
