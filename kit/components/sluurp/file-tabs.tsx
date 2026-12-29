import * as React from "react"
import { XIcon } from "lucide-react"
import { cn } from "cn"

import { ScrollRow } from "@/components/sluurp/scroll-row"

type FileTabItem = {
  label: string
  /** Before the name: the file's kind. */
  icon?: React.ReactNode
  /** Changes not saved yet: a dot beside the name. */
  dirty?: boolean
  /** Has a close button. */
  closable?: boolean
}

type Labels = { earlier?: string; more?: string; close?: (name: string) => string; notSaved?: string }

/** One editor tab: its name, a dot while unsaved, and a × (shown on hover, or always when chosen). */
function FileTab({
  item,
  selected,
  indicator = "bottom",
  onClose,
  labels = {},
  className,
  ...props
}: React.ComponentProps<"button"> & { item: FileTabItem; selected: boolean; indicator?: "top" | "bottom"; onClose?: () => void; labels?: Labels }) {
  return (
    <button
      type="button"
      role="tab"
      aria-selected={selected}
      className={cn(
        "group/tab relative flex h-9 shrink-0 items-center gap-1.5 border-r px-3 font-mono text-xs after:absolute after:inset-x-0 after:h-0.5",
        indicator === "top" ? "after:top-0" : "after:bottom-0",
        selected ? "bg-background text-foreground after:bg-primary" : "text-muted-foreground hover:bg-background/60",
        "data-[drop=after]:shadow-[inset_-2px_0_0_var(--primary)] data-[drop=before]:shadow-[inset_2px_0_0_var(--primary)]",
        className,
      )}
      {...props}
    >
      {item.icon && <span className="flex size-3.5 [&>svg]:size-3.5">{item.icon}</span>}
      {item.label}
      {item.dirty && <span className="size-1.5 shrink-0 rounded-full bg-orange-500" role="img" aria-label={labels.notSaved ?? "Not saved"} />}
      {item.closable && onClose && (
        <span
          role="button"
          aria-label={labels.close ? labels.close(item.label) : `Close ${item.label}`}
          className={cn(
            "-mr-1 ml-0.5 flex size-4 items-center justify-center rounded text-muted-foreground hover:bg-foreground/10 hover:text-foreground",
            selected ? "opacity-100" : "opacity-0 group-hover/tab:opacity-100",
          )}
          onClick={(e) => (e.stopPropagation(), onClose())}
        >
          <XIcon className="size-3" />
        </span>
      )}
    </button>
  )
}

/** An editor's row of open files: one chosen, closed by ×, dragged onto another's place to reorder. */
function FileTabs({
  tabs,
  value,
  onValueChange,
  indicator = "bottom",
  onReorder,
  onClose,
  label = "Files",
  labels = {},
  className,
}: {
  tabs: FileTabItem[]
  value: number
  onValueChange: (index: number) => void
  indicator?: "top" | "bottom"
  onReorder?: (from: number, to: number) => void
  onClose?: (index: number) => void
  label?: string
  labels?: Labels
  className?: string
}) {
  const [drop, setDrop] = React.useState<{ at: number; after: boolean } | null>(null)
  const from = React.useRef<number | null>(null)
  return (
    <ScrollRow
      role="tablist"
      aria-label={label}
      className={cn("h-9 shrink-0 border-b bg-muted/60", className)}
      ground="var(--muted)"
      arrowClassName="border-b"
      inView={value}
      labels={{ earlier: labels.earlier ?? "Earlier files", more: labels.more ?? "More files" }}
    >
      {tabs.map((item, i) => (
        <FileTab
          key={i}
          item={item}
          indicator={indicator}
          labels={labels}
          selected={value === i}
          onClick={() => onValueChange(i)}
          onClose={onClose ? () => onClose(i) : undefined}
          {...(onReorder && {
            draggable: true,
            "data-drop": drop?.at === i && from.current !== null && from.current !== i ? (drop.after ? "after" : "before") : undefined,
            onDragStart: (e: React.DragEvent) => {
              from.current = i
              e.dataTransfer.setData("text/plain", item.label)
              e.dataTransfer.effectAllowed = "move"
            },
            onDragOver: (e: React.DragEvent<HTMLButtonElement>) => {
              if (from.current === null) return
              e.preventDefault()
              const r = e.currentTarget.getBoundingClientRect()
              setDrop({ at: i, after: e.clientX > r.left + r.width / 2 })
            },
            onDragEnd: () => ((from.current = null), setDrop(null)),
            onDrop: (e: React.DragEvent) => {
              e.preventDefault()
              const was = from.current
              from.current = null
              setDrop(null)
              if (was === null || was === i || !drop) return
              let to = drop.after ? i + 1 : i
              if (was < to) to -= 1
              if (to !== was) onReorder(was, to)
            },
          })}
        />
      ))}
    </ScrollRow>
  )
}

export { FileTabs, FileTab, type FileTabItem }
