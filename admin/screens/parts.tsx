/** Pieces the admin's screens share. */
import * as React from "react"
import { cn } from "cn"

import { Button } from "@/components/ui/button"
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@/components/ui/card"
import { Field, FieldDescription, FieldGroup, FieldLabel } from "@/components/ui/field"
import { Sheet, SheetContent, SheetFooter, SheetHeader, SheetTitle } from "@/components/ui/sheet"
import { complain } from "../session"
import { tr } from "../i18n"

/** A screen's scrolling column of cards, spaced as the page is padded. */
export function Page({ className, ...props }: React.ComponentProps<"div">) {
  // Its sections keep their height and the page scrolls: in a column held to the window, they would shrink to fit.
  return <div className={cn("flex min-h-0 flex-1 flex-col gap-2 overflow-auto p-2 md:gap-3 md:p-3 [&>*]:shrink-0", className)} {...props} />
}

/** A titled card: what it is, a sentence on how to read it, then its content. */
export function Section({ title, description, action, children, className }: { title: React.ReactNode; description?: React.ReactNode; action?: React.ReactNode; children: React.ReactNode; className?: string }) {
  return (
    <Card className={cn("gap-3", className)}>
      <CardHeader>
        <div className="flex items-start justify-between gap-3">
          <div className="grid gap-1">
            <CardTitle role="heading" aria-level={2}>{title}</CardTitle>
            {description && <CardDescription className="text-pretty">{description}</CardDescription>}
          </div>
          {action}
        </div>
      </CardHeader>
      <CardContent className="min-w-0">{children}</CardContent>
    </Card>
  )
}

/**
 * A sheet that edits one thing: its fields scrolling under a title, Save and Cancel at the foot, and Remove (`onRemove`)
 * at its start. Enter in a field saves; a save that throws keeps it open and says why.
 */
export function EditSheet({ title, children, onSave, onClose, onRemove, removeLabel }: { title: React.ReactNode; children: React.ReactNode; onSave: () => Promise<unknown>; onClose: () => void; onRemove?: () => void; removeLabel?: string }) {
  const [busy, setBusy] = React.useState(false)
  const id = React.useId()
  const save = async (e?: React.FormEvent) => {
    e?.preventDefault()
    if (busy) return
    setBusy(true)
    try {
      await onSave()
      onClose()
    } catch (err) {
      complain(err)
    } finally {
      setBusy(false)
    }
  }
  return (
    <Sheet open onOpenChange={(open) => !open && onClose()}>
      <SheetContent className="w-full gap-0 sm:max-w-lg">
        <SheetHeader className="border-b pr-12">
          <SheetTitle className="truncate">{title}</SheetTitle>
        </SheetHeader>
        <form id={id} onSubmit={save} className="min-h-0 flex-1 overflow-y-auto p-4">
          <FieldGroup>{children}</FieldGroup>
        </form>
        <SheetFooter className="flex-row items-center border-t">
          {onRemove && (
            <Button variant="ghost" className="text-destructive" onClick={onRemove}>
              {removeLabel ?? tr("Remove")}
            </Button>
          )}
          <span className="flex-1" />
          <Button variant="ghost" onClick={onClose}>
            {tr("Cancel")}
          </Button>
          <Button type="submit" form={id} disabled={busy}>
            {tr("Save")}
          </Button>
        </SheetFooter>
      </SheetContent>
    </Sheet>
  )
}

/** A field with its label above and its hint below, the label tied to a lone control (it gets the label's id). */
export function Labelled({ label, hint, children, className }: { label: React.ReactNode; hint?: React.ReactNode; children: React.ReactNode; className?: string }) {
  const id = React.useId()
  const control = React.isValidElement<{ id?: string }>(children) && typeof children.type !== "string" ? React.cloneElement(children, { id }) : children
  return (
    <Field className={className}>
      <FieldLabel htmlFor={id}>{label}</FieldLabel>
      {control}
      {hint && <FieldDescription>{hint}</FieldDescription>}
    </Field>
  )
}

/** What each colour of a chart is. */
export function Legend({ items }: { items: [string, string][] }) {
  return (
    <div className="mb-2 flex flex-wrap gap-x-4 gap-y-1 text-xs text-muted-foreground">
      {items.map(([name, color]) => (
        <span key={name} className="inline-flex items-center gap-1.5">
          <i className="size-2.5 rounded-sm" style={{ background: color }} />
          {name}
        </span>
      ))}
    </div>
  )
}
