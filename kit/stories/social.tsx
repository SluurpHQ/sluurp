import { useState } from "react"
import { SmilePlusIcon } from "lucide-react"
import { Button } from "@/components/ui/button"
import { EmojiPicker } from "@/components/sluurp/emoji-picker"
import { NotificationStack, type NotificationItem } from "@/components/sluurp/notification-stack"
import { Questionnaire, type Answers } from "@/components/sluurp/questionnaire"

export const emojiPicker = {
  Default: () => {
    const [picked, setPicked] = useState("")
    return (
      <div className="flex items-center gap-3">
        <EmojiPicker onSelect={(e) => setPicked(picked + e)} side="bottom" align="start">
          <Button variant="outline" size="icon" aria-label="Add a reaction">
            <SmilePlusIcon />
          </Button>
        </EmojiPicker>
        <span className="text-2xl">{picked}</span>
      </div>
    )
  },
}

export const notificationStack = {
  Default: () => {
    const [items, setItems] = useState<NotificationItem[]>(() =>
      ["Ana commented on your post", "Build passed", "Invoice paid", "Bo joined the team"].map((title, i) => ({
        id: String(i),
        title,
        body: "Pressed, the pile fans out.",
        time: `${i + 1}m`,
        unread: i < 2,
      })),
    )
    const close = (id: string) => setItems((all) => all.filter((it) => it.id !== id))
    return (
      <div className="grid max-w-sm gap-3">
        <Button variant="outline" className="w-fit" onClick={() => setItems((all) => [{ id: String(Date.now()), title: "Build passed", time: "now" }, ...all])}>
          Add one
        </Button>
        <NotificationStack shake={1} closeOnOutsideClick items={items.map((it) => ({ ...it, onClose: () => close(it.id) }))} />
      </div>
    )
  },
}

export const questionnaire = {
  Default: () => {
    const [done, setDone] = useState<Answers | null>(null)
    return done ? (
      <pre className="text-xs">{JSON.stringify(done, null, 2)}</pre>
    ) : (
      <Questionnaire
        className="max-w-md"
        onSubmit={setDone}
        items={[
          {
            name: "role",
            prompt: "What do you do?",
            required: true,
            choices: [
              { value: "dev", label: "I build apps" },
              { value: "design", label: "I design them" },
              { value: "both", label: "Both" },
            ],
          },
          { name: "stack", prompt: "Which tools do you use?", multiple: true, choices: ["React", "Vue", "Svelte"].map((v) => ({ value: v, label: v })), when: (a) => a.role !== "design" },
          { name: "more", prompt: "Anything else?", input: { placeholder: "Tell us" } },
        ]}
      />
    )
  },
}
