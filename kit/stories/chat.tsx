import { useState } from "react"
import { Button } from "@/components/ui/button"
import { AgentAskField } from "@/components/sluurp/agent-ask-field"
import { AgentChat } from "@/components/sluurp/agent-chat"
import { AgentToolSteps, lineDiff, type ToolStep } from "@/components/sluurp/agent-tool-steps"
import { type ChatTurn } from "@/components/sluurp/chat-panel"
import { Composer } from "@/components/sluurp/composer"
import { Markdown } from "@/components/sluurp/markdown"
import { ReviewPanel } from "@/components/sluurp/review-panel"

const STEPS: ToolStep[] = [
  { id: "1", name: "read_file", input: { path: "app/schema.json" }, file: "app/schema.json", result: '{\n  "notes": { "title": "text" }\n}' },
  { id: "2", name: "write_file", input: { path: "app/schema.json" }, diff: lineDiff("app/schema.json", '{\n  "notes": { "title": "text" }\n}', '{\n  "notes": { "title": "text", "done": "bool" }\n}') },
  { id: "3", name: "run_tests", error: true, result: "error: 1 failed" },
]

const TURNS: ChatTurn[] = [
  { id: "a", role: "user", text: "Add a done flag to notes", created_at: new Date(Date.now() - 60_000).toISOString() },
  ...STEPS.map((tool) => ({ id: `t${tool.id}`, role: "tool" as const, text: tool.name, tool })),
  {
    id: "b",
    role: "assistant",
    text: "Done. Notes now have a **done** flag:\n\n```json\n{ \"done\": \"bool\" }\n```\n\nOne test failed; see [the docs](https://sluurp.org).",
    created_at: new Date(Date.now() - 50_000).toISOString(),
  },
]

export const markdown = {
  Default: () => <Markdown className="max-w-prose text-sm" text={"# A heading\n\nSome **bold**, *italic* and `code`.\n\n- one\n- two\n\n> a quote\n\n1. first\n2. second"} />,
}

export const agentToolSteps = {
  Several: () => <AgentToolSteps className="max-w-lg" steps={STEPS} />,
  One: () => <AgentToolSteps className="max-w-lg" steps={[STEPS[0]!]} />,
}

export const chatPanel = {
  Default: () => {
    const [turns, setTurns] = useState(TURNS)
    const [asking, setAsking] = useState(false)
    return (
      <div className="h-[32rem] overflow-hidden rounded-xl border">
        <AgentChat
          title="Assistant"
          subtitle="Answers about this app"
          turns={turns}
          asking={asking}
          onAsk={async (text) => {
            setTurns((all) => [...all, { id: String(Date.now()), role: "user", text, created_at: new Date().toISOString() }])
            setAsking(true)
            await new Promise((r) => setTimeout(r, 900))
            setTurns((all) => [...all, { id: `${Date.now()}a`, role: "assistant", text: `You asked: *${text}*`, created_at: new Date().toISOString() }])
            setAsking(false)
          }}
          onStop={() => setAsking(false)}
          onRetry={() => {}}
          onEdit={(turn, text) => setTurns((all) => [...all.slice(0, all.indexOf(turn)), { ...turn, text }])}
          onClear={() => setTurns([])}
        />
      </div>
    )
  },
  Sidebar: () => {
    const [open, setOpen] = useState(false)
    return (
      <>
        <Button onClick={() => setOpen(true)}>Open the assistant</Button>
        <AgentChat open={open} onOpenChange={setOpen} title="Assistant" turns={TURNS} asking={false} onAsk={() => {}} onClear={() => {}} />
      </>
    )
  },
}

export const agentAskField = {
  Default: () => {
    const [asked, setAsked] = useState<string[]>([])
    return <AgentAskField onAsk={(q) => setAsked([...asked, q])} count={asked.length} onOpen={() => alert(asked.join("\n"))} />
  },
}

export const composer = {
  Default: () => {
    const [sent, setSent] = useState<string[]>([])
    return (
      <div className="grid max-w-md gap-3">
        <ul className="text-sm">
          {sent.map((s, i) => (
            <li key={i}>{s}</li>
          ))}
        </ul>
        <Composer
          onSend={({ text }) => setSent([...sent, text])}
          upload={async (file) => ({ id: file.name + Date.now(), url: URL.createObjectURL(file), type: file.type })}
        />
      </div>
    )
  },
}

export const reviewPanel = {
  Default: () => (
    <div className="flex h-64 max-w-xl">
      <ReviewPanel
        onReview={() => {}}
        onPreview={() => {}}
        onFixInCode={() => {}}
        reviews={[
          {
            label: "390 px",
            score: 64,
            findings: [
              { severity: 3, check: "contrast", text: "Text #9ca3af on #ffffff is 2.5:1; it needs 4.5:1." },
              { severity: 2, check: "spacing", text: "The gap in .card is 12px; its neighbours use 16px." },
              { severity: 1, check: "type", text: "“Read more” could be sentence case." },
            ],
          },
          { label: "1280 px", score: 88, findings: [] },
        ]}
      />
    </div>
  ),
}
