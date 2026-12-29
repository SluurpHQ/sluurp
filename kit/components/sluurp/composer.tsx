import * as React from "react"
import { PlusIcon, SendIcon, SmilePlusIcon, UploadIcon } from "lucide-react"
import { cn } from "cn"

import { Button } from "@/components/ui/button"
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from "@/components/ui/dropdown-menu"
import { InputGroup, InputGroupAddon, InputGroupTextarea } from "@/components/ui/input-group"
import { EmojiPicker } from "@/components/sluurp/emoji-picker"
import { Tip } from "@/components/sluurp/tip"
import { useControllable } from "@/hooks/use-controllable"

type ComposerMedia = {
  id: string
  /** Where it is shown from here (an object URL of the file, say). */
  url: string
  type: string
}

type Labels = { send: string; attach: string; remove: string; emoji: string; upload: string }

/**
 * Words and pictures to send, as a chat or a feed writes them: a field that grows, an emoji picker in it, photos or
 * videos added from the device (picked or dropped) or from `sources`, Enter to send. Cleared once sent, kept when
 * sending throws.
 */
function Composer({
  value,
  defaultValue = "",
  onValueChange,
  placeholder = "Write something",
  onSend,
  upload,
  sources = [],
  accept = "image/*,video/*",
  maxMedia = 4,
  maxLength = 20000,
  autoFocus = false,
  ready = true,
  onError = console.error,
  labels = {},
  className,
}: {
  value?: string
  defaultValue?: string
  onValueChange?: (text: string) => void
  placeholder?: string
  onSend: (sent: { text: string; media: ComposerMedia[] }) => unknown
  /** A file made ready to send (shrunk, uploaded): what it becomes. Without it, nothing can be added. */
  upload?: (file: File) => Promise<ComposerMedia>
  /** Other places to add from (a photo library): with any, + opens a menu of Upload and these. */
  sources?: { label: string; icon?: React.ReactNode; pick: () => Promise<ComposerMedia[]> }[]
  accept?: string
  maxMedia?: number
  maxLength?: number
  autoFocus?: boolean
  /** Whether it may send now (a feed chosen, say), besides having something to send. */
  ready?: boolean
  onError?: (error: unknown) => void
  labels?: Partial<Labels>
  className?: string
}) {
  const words: Labels = { send: "Send", attach: "Add a photo or video", remove: "Remove", emoji: "Add an emoji", upload: "Upload", ...labels }
  const [text, setText] = useControllable(value, defaultValue, onValueChange)
  const [media, setMedia] = React.useState<ComposerMedia[]>([])
  const [busy, setBusy] = React.useState(false)
  const [dragging, setDragging] = React.useState(false)
  const picker = React.useRef<HTMLInputElement>(null)
  const field = React.useRef<HTMLTextAreaElement>(null)
  const attach = async (files: File[]) => {
    if (!upload) return
    for (const file of files.slice(0, maxMedia - media.length)) {
      try {
        const made = await upload(file)
        setMedia((all) => [...all, made])
      } catch (error) {
        onError(error)
      }
    }
    if (picker.current) picker.current.value = ""
  }
  const can = !busy && ready && (!!text.trim() || media.length > 0)
  const send = async (e?: React.FormEvent) => {
    e?.preventDefault()
    if (!can) return
    setBusy(true)
    try {
      await onSend({ text, media })
      for (const m of media) if (m.url.startsWith("blob:")) URL.revokeObjectURL(m.url)
      setText("")
      setMedia([])
    } catch (error) {
      onError(error)
    } finally {
      setBusy(false)
    }
  }
  // An emoji put where the caret is, the caret after it.
  const putEmoji = (emoji: string) => {
    const box = field.current
    const [start, end] = [box?.selectionStart ?? text.length, box?.selectionEnd ?? text.length]
    setText(text.slice(0, start) + emoji + text.slice(end))
    requestAnimationFrame(() => {
      box?.focus()
      box?.setSelectionRange(start + emoji.length, start + emoji.length)
    })
  }
  const round = "size-10 shrink-0 rounded-full text-primary hover:bg-primary/10 [&_svg:not([class*='size-'])]:size-5"
  const full = media.length >= maxMedia
  return (
    <form
      data-slot="composer"
      className={cn("grid min-w-0 gap-2 rounded-lg transition-colors", dragging && "bg-primary/5 ring-2 ring-primary/40 ring-inset", className)}
      onSubmit={send}
      onDragOver={(e) => {
        if (!upload || !e.dataTransfer.types.includes("Files")) return
        e.preventDefault()
        setDragging(true)
      }}
      onDragLeave={(e) => !e.currentTarget.contains(e.relatedTarget as Node) && setDragging(false)}
      onDrop={(e) => {
        e.preventDefault()
        setDragging(false)
        void attach([...e.dataTransfer.files].filter((f) => /^(image|video)\//.test(f.type)))
      }}
    >
      <input ref={picker} type="file" accept={accept} multiple className="hidden" onChange={(e) => void attach([...(e.target.files ?? [])])} />
      {media.length > 0 && (
        <div className="grid grid-cols-4 gap-2">
          {media.map((m) => (
            <div key={m.id} className="relative overflow-hidden rounded-md border">
              {m.type.startsWith("video/") ? <video src={m.url} className="aspect-square w-full object-cover" /> : <img src={m.url} alt="" className="aspect-square w-full object-cover" />}
              <Button type="button" variant="secondary" size="xs" className="absolute top-1 right-1" onClick={() => setMedia(media.filter((x) => x.id !== m.id))}>
                {words.remove}
              </Button>
            </div>
          ))}
        </div>
      )}
      <div className="flex items-end gap-1.5">
        {upload &&
          (sources.length ? (
            <DropdownMenu>
              <DropdownMenuTrigger render={<Button type="button" variant="ghost" size="icon" className={round} aria-label={words.attach} disabled={full} />}>
                <PlusIcon />
              </DropdownMenuTrigger>
              <DropdownMenuContent align="start">
                <DropdownMenuItem onClick={() => picker.current?.click()}>
                  <UploadIcon />
                  {words.upload}
                </DropdownMenuItem>
                {sources.map((source) => (
                  <DropdownMenuItem
                    key={source.label}
                    onClick={async () => {
                      try {
                        const chosen = await source.pick()
                        setMedia((all) => [...all, ...chosen].slice(0, maxMedia))
                      } catch (error) {
                        onError(error)
                      }
                    }}
                  >
                    {source.icon}
                    {source.label}
                  </DropdownMenuItem>
                ))}
              </DropdownMenuContent>
            </DropdownMenu>
          ) : (
            <Tip label={words.attach}>
              <Button type="button" variant="ghost" size="icon" className={round} aria-label={words.attach} disabled={full} onClick={() => picker.current?.click()}>
                <PlusIcon />
              </Button>
            </Tip>
          ))}
        <InputGroup className="min-h-10 flex-1 rounded-3xl">
          <InputGroupTextarea
            ref={field}
            rows={1}
            value={text}
            maxLength={maxLength}
            autoFocus={autoFocus}
            placeholder={placeholder}
            aria-label={placeholder}
            className="max-h-40 min-h-0 py-2.5 pl-4"
            onChange={(e) => setText(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
                e.preventDefault()
                void send()
              }
            }}
          />
          <InputGroupAddon align="inline-end" className="self-stretch items-end p-0 has-[>button]:mr-0">
            <EmojiPicker side="top" align="end" onSelect={putEmoji}>
              <Button type="button" variant="ghost" size="icon" className="m-0.5 size-9 shrink-0 rounded-full text-primary hover:bg-primary/10 hover:text-primary" aria-label={words.emoji}>
                <SmilePlusIcon />
              </Button>
            </EmojiPicker>
          </InputGroupAddon>
        </InputGroup>
        <Button type="submit" variant="ghost" size="icon" className={round} aria-label={words.send} disabled={!can}>
          <SendIcon />
        </Button>
      </div>
      {text.length > maxLength - 1000 && (
        <span className={cn("text-right text-xs tabular-nums", text.length > maxLength - 100 ? "text-destructive" : "text-muted-foreground")}>{maxLength - text.length}</span>
      )}
    </form>
  )
}

export { Composer, type ComposerMedia }
