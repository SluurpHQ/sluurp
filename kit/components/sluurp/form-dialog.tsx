import * as React from "react"

import { Button } from "@/components/ui/button"
import { Dialog, DialogContent, DialogDescription, DialogFooter, DialogHeader, DialogTitle } from "@/components/ui/dialog"

/**
 * A form in a dialog, with Cancel and Save. Enter in a field saves too. `onSave` returning `false` keeps it open;
 * a throw keeps it open and goes to `onError`. Save waits for a save in progress, and for `ready` (a name typed to confirm).
 */
function FormDialog({
  open,
  defaultOpen = true,
  onOpenChange,
  title,
  description,
  children,
  onSave,
  onError = console.error,
  saveLabel = "Save",
  cancelLabel = "Cancel",
  ready = true,
  className = "sm:max-w-xl",
}: {
  open?: boolean
  defaultOpen?: boolean
  onOpenChange?: (open: boolean) => void
  title: React.ReactNode
  description?: React.ReactNode
  children: React.ReactNode
  onSave: () => unknown
  onError?: (error: unknown) => void
  saveLabel?: React.ReactNode
  cancelLabel?: React.ReactNode
  /** Whether Save may be pressed yet. */
  ready?: boolean
  className?: string
}) {
  const [own, setOwn] = React.useState(defaultOpen)
  const shown = open ?? own
  const setShown = (next: boolean) => {
    if (open === undefined) setOwn(next)
    onOpenChange?.(next)
  }
  const [busy, setBusy] = React.useState(false)
  const save = async (e?: React.FormEvent) => {
    e?.preventDefault()
    if (busy || !ready) return
    setBusy(true)
    try {
      if ((await onSave()) !== false) setShown(false)
    } catch (error) {
      onError(error)
    } finally {
      setBusy(false)
    }
  }
  return (
    <Dialog open={shown} onOpenChange={setShown}>
      <DialogContent className={className}>
        <DialogHeader>
          <DialogTitle>{title}</DialogTitle>
          {description && <DialogDescription>{description}</DialogDescription>}
        </DialogHeader>
        <form onSubmit={save} className="flex flex-col gap-4">
          {children}
          <button type="submit" hidden />
        </form>
        <DialogFooter>
          <Button variant="ghost" onClick={() => setShown(false)}>
            {cancelLabel}
          </Button>
          <Button disabled={busy || !ready} onClick={() => save()}>
            {saveLabel}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

export { FormDialog }
