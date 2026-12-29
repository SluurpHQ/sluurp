import * as React from "react"
import { RotateCcwIcon } from "lucide-react"

import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from "@/components/ui/alert-dialog"
import { Button } from "@/components/ui/button"
import { AgentSidebar, type MenuEntry } from "@/components/sluurp/agent-sidebar"
import { ChatPanel } from "@/components/sluurp/chat-panel"
import { Tip } from "@/components/sluurp/tip"

type ChatPanelProps = React.ComponentProps<typeof ChatPanel>

/** Start again: asks first, off while there is nothing to lose. */
function StartAgain({ label, onClear, any }: { label: string; onClear: () => void; any: boolean }) {
  const [asking, setAsking] = React.useState(false)
  return (
    <>
      <Tip label={label}>
        <Button variant="ghost" size="icon-sm" className="text-muted-foreground" aria-label={label} disabled={!any} onClick={() => setAsking(true)}>
          <RotateCcwIcon />
        </Button>
      </Tip>
      <AlertDialog open={asking} onOpenChange={setAsking}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>Start a new conversation?</AlertDialogTitle>
            <AlertDialogDescription>This clears the whole conversation. You can't undo this.</AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>Cancel</AlertDialogCancel>
            <AlertDialogAction variant="destructive" onClick={() => (setAsking(false), onClear())}>
              {label}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
    </>
  )
}

/**
 * A conversation with an assistant in its sidebar (a sheet on a phone), with Start again in its head; without
 * `open`, the conversation alone, where it is put.
 */
function AgentChat({
  open,
  onOpenChange,
  placement,
  storageKey,
  wideFrom,
  closeLabel,
  tools,
  menu,
  ...chat
}: ChatPanelProps & {
  open?: boolean
  onOpenChange?: (open: boolean) => void
  placement?: "fixed" | "inline"
  storageKey?: string
  wideFrom?: number
  closeLabel?: string
  tools?: React.ReactNode
  menu?: MenuEntry[]
}) {
  if (open === undefined) return <ChatPanel {...chat} />
  return (
    <AgentSidebar
      open={open}
      onOpenChange={(next) => onOpenChange?.(next)}
      placement={placement}
      storageKey={storageKey}
      wideFrom={wideFrom}
      closeLabel={closeLabel}
      title={chat.title}
      subtitle={chat.subtitle}
      mark={chat.mark}
      menu={menu}
      tools={
        <>
          {tools}
          {chat.onClear && <StartAgain label={chat.words?.clear ?? "Start again"} onClear={chat.onClear} any={chat.turns.length > 0} />}
        </>
      }
    >
      <ChatPanel {...chat} head={false} />
    </AgentSidebar>
  )
}

export { AgentChat }
