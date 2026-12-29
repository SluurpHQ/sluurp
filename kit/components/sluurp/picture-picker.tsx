import * as React from "react"
import { cn } from "cn"
import { EraserIcon, UploadIcon } from "lucide-react"

import { Button } from "@/components/ui/button"
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog"
import { Slider } from "@/components/ui/slider"
import { resizeImage, type Crop, type ResizeOptions } from "@/lib/image"
import { word } from "@/lib/words"

const VIEW = 280

/** Which square of a picture to keep: shown in a square frame, dragged to move, zoomed with the slider or the wheel. */
function CropDialog({ file, onDone }: { file: Blob | null; onDone: (crop: Crop | null) => void }) {
  const canvas = React.useRef<HTMLCanvasElement>(null)
  const [bitmap, setBitmap] = React.useState<ImageBitmap | null>(null)
  const [zoom, setZoom] = React.useState(1)
  const at = React.useRef({ x: 0, y: 0 })
  const from = React.useRef<{ px: number; py: number; x: number; y: number } | null>(null)

  React.useEffect(() => {
    if (!file) return
    let live = true
    createImageBitmap(file, { imageOrientation: "from-image" }).then((b) => {
      if (!live) return b.close()
      const side = Math.min(b.width, b.height)
      at.current = { x: (b.width - side) / 2, y: (b.height - side) / 2 }
      setZoom(1)
      setBitmap(b)
    })
    return () => {
      live = false
      setBitmap((b) => (b?.close(), null))
    }
  }, [file])

  const side = bitmap ? Math.min(bitmap.width, bitmap.height) : 0
  const size = side / zoom
  const clamp = () => {
    if (!bitmap) return
    at.current.x = Math.min(Math.max(at.current.x, 0), bitmap.width - size)
    at.current.y = Math.min(Math.max(at.current.y, 0), bitmap.height - size)
  }
  const draw = () => {
    const c = canvas.current
    if (!c || !bitmap) return
    clamp()
    const g = c.getContext("2d")!
    g.imageSmoothingQuality = "high"
    g.drawImage(bitmap, at.current.x, at.current.y, size, size, 0, 0, c.width, c.height)
  }
  React.useLayoutEffect(draw)

  const zoomTo = (next: number) => {
    const before = size
    const z = Math.min(4, Math.max(1, next))
    // About the centre of what is shown.
    at.current.x += (before - side / z) / 2
    at.current.y += (before - side / z) / 2
    setZoom(z)
  }

  return (
    <Dialog open={!!file} onOpenChange={(open) => !open && onDone(null)}>
      <DialogContent className="sm:max-w-sm">
        <DialogHeader>
          <DialogTitle>{word("crop-title")}</DialogTitle>
          <DialogDescription>{word("crop-about")}</DialogDescription>
        </DialogHeader>
        <div className="grid gap-4" data-crop="">
          <div className="mx-auto aspect-square w-full max-w-[280px]">
            <canvas
              ref={canvas}
              width={VIEW * 2}
              height={VIEW * 2}
              aria-hidden="true"
              className="block size-full cursor-grab touch-none rounded-2xl bg-muted active:cursor-grabbing"
              onPointerDown={(e) => {
                e.currentTarget.setPointerCapture(e.pointerId)
                from.current = { px: e.clientX, py: e.clientY, ...at.current }
              }}
              onPointerMove={(e) => {
                const f = from.current
                if (!f) return
                const per = size / e.currentTarget.getBoundingClientRect().width
                at.current = { x: f.x - (e.clientX - f.px) * per, y: f.y - (e.clientY - f.py) * per }
                draw()
              }}
              onPointerUp={() => (from.current = null)}
              onPointerCancel={() => (from.current = null)}
              onWheel={(e) => zoomTo(zoom * (e.deltaY < 0 ? 1.1 : 1 / 1.1))}
            />
          </div>
          <Slider value={[zoom]} min={1} max={4} step={0.05} onValueChange={(v) => zoomTo(Array.isArray(v) ? v[0]! : v)} aria-label={word("zoom")} />
        </div>
        <DialogFooter>
          <Button variant="outline" onClick={() => onDone(null)}>
            {word("cancel")}
          </Button>
          <Button
            data-crop-save=""
            onClick={() => {
              clamp()
              onDone({ x: Math.round(at.current.x), y: Math.round(at.current.y), width: Math.round(size), height: Math.round(size) })
            }}
          >
            {word("save")}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/**
 * The picture as its own "change" button: hovering dims it and shows an upload mark, pressing opens the file
 * chooser, a square is chosen, and the file arrives cropped and resized. An eraser at its corner clears it.
 */
function PicturePicker({
  children,
  onPick,
  onError,
  label,
  busy = false,
  resize,
  onClear,
  clearable = !!onClear,
  clearLabel = word("remove"),
  crop = true,
  id,
  className,
}: {
  /** The picture as it is now (an Avatar or an img). */
  children: React.ReactNode
  /** Called with the resized file. */
  onPick: (file: File) => void | Promise<void>
  onError?: (error: unknown) => void
  /** Its accessible name. */
  label: string
  /** An upload under way: the picture dims and cannot be picked. */
  busy?: boolean
  resize?: ResizeOptions
  onClear?: () => void | Promise<void>
  clearable?: boolean
  clearLabel?: string
  /** Offer a crop before saving. */
  crop?: boolean
  id?: string
  className?: string
}) {
  const input = React.useRef<HTMLInputElement>(null)
  const [cropping, setCropping] = React.useState<File | null>(null)
  const finish = async (file: File, region?: Crop) => {
    try {
      await onPick(await resizeImage(file, { ...resize, crop: region }))
    } catch (error) {
      onError?.(error)
    }
  }
  return (
    <span data-slot="picture-picker" className="group/wrap relative inline-flex shrink-0 self-start">
      <button
        type="button"
        id={id}
        aria-label={label}
        aria-busy={busy}
        disabled={busy}
        onClick={() => input.current?.click()}
        className={cn("group/picture relative shrink-0 rounded-2xl outline-none focus-visible:ring-[3px] focus-visible:ring-ring/50 disabled:cursor-wait", className)}
      >
        <span className="block transition-opacity group-hover/picture:opacity-40 group-focus-visible/picture:opacity-40 group-disabled/picture:opacity-40">{children}</span>
        <span className="pointer-events-none absolute inset-0 grid place-items-center opacity-0 transition-opacity group-hover/picture:opacity-100 group-focus-visible/picture:opacity-100 group-disabled/picture:opacity-100">
          <span className="grid size-9 translate-y-1 place-items-center rounded-full bg-black/85 text-white shadow transition-transform group-hover/picture:translate-y-0 group-disabled/picture:animate-pulse [&_svg]:size-4">
            <UploadIcon />
          </span>
        </span>
      </button>
      {/* Beside the button, not in it: a control inside a control is two things to a screen reader. */}
      <input
        ref={input}
        type="file"
        accept="image/*"
        className="sr-only"
        tabIndex={-1}
        aria-hidden="true"
        onChange={(e) => {
          const file = e.target.files?.[0]
          e.target.value = ""
          if (!file) return
          if (!file.type.startsWith("image/")) return onError?.(new Error("not-image"))
          if (crop) setCropping(file)
          else void finish(file)
        }}
      />
      {onClear && clearable && !busy && (
        <button
          type="button"
          aria-label={clearLabel}
          onClick={() => void onClear()}
          className="absolute -top-2 -right-2 z-10 grid size-7 place-items-center rounded-full border bg-background text-foreground opacity-0 shadow-sm transition-opacity group-hover/wrap:opacity-100 hover:bg-muted focus-visible:opacity-100 focus-visible:ring-[3px] focus-visible:ring-ring/50 focus-visible:outline-none [@media(hover:none)]:opacity-100 [&_svg]:size-3.5"
        >
          <EraserIcon />
        </button>
      )}
      <CropDialog
        file={cropping}
        onDone={(region) => {
          const file = cropping
          setCropping(null)
          if (file && region) void finish(file, region)
        }}
      />
    </span>
  )
}

export { PicturePicker }
