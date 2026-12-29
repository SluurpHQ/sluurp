/**
 * A question to confirm before doing something that cannot simply be undone: `if (await ask(…)) …`. Drawn once by
 * the shell (`<Asking />`); the answer is the promise's.
 */
import { signal } from "@sluurp/twist/signals"
import { useSignal } from "@sluurp/react"

import {
  AlertDialog, AlertDialogAction, AlertDialogCancel, AlertDialogContent, AlertDialogDescription, AlertDialogFooter,
  AlertDialogHeader, AlertDialogTitle,
} from "@/components/ui/alert-dialog"
import { tr } from "../i18n"

type Question = { title: string; body?: string; yes: string; danger?: boolean; answer: (yes: boolean) => void }
const asking = signal<Question | null>(null)

export function ask(title: string, options: { body?: string; yes?: string; danger?: boolean } = {}): Promise<boolean> {
  return new Promise((answer) => asking.set({ title, body: options.body, yes: options.yes ?? tr("Continue"), danger: options.danger, answer }))
}

export function Asking() {
  const [q] = useSignal(asking)
  const close = (yes: boolean) => {
    q?.answer(yes)
    asking.set(null)
  }
  return (
    <AlertDialog open={!!q} onOpenChange={(open) => !open && close(false)}>
      <AlertDialogContent>
        <AlertDialogHeader>
          <AlertDialogTitle>{q?.title}</AlertDialogTitle>
          {q?.body && <AlertDialogDescription>{q.body}</AlertDialogDescription>}
        </AlertDialogHeader>
        <AlertDialogFooter>
          <AlertDialogCancel>{tr("Cancel")}</AlertDialogCancel>
          <AlertDialogAction variant={q?.danger ? "destructive" : "default"} onClick={() => close(true)}>
            {q?.yes}
          </AlertDialogAction>
        </AlertDialogFooter>
      </AlertDialogContent>
    </AlertDialog>
  )
}
