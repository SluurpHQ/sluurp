import { useState } from "react"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Switch } from "@/components/ui/switch"
import { FieldRow, useForm } from "@/components/sluurp/form"

export const form = {
  Default: () => {
    const [sent, setSent] = useState<string>("")
    const form = useForm({
      values: { name: "", email: "", news: true },
      validate: {
        name: (v) => !String(v).trim() && "Your name, please.",
        email: (v) => !/^\S+@\S+\.\S+$/.test(String(v)) && "An email address, such as ana@example.com.",
      },
      onSubmit: async (values) => {
        await new Promise((r) => setTimeout(r, 400))
        setSent(JSON.stringify(values))
      },
    })
    return (
      <form.Form className="max-w-sm">
        <form.Field name="name" label="Name">
          {(p) => <Input {...p} value={String(p.value)} onChange={(e) => p.onValueChange(e.target.value)} />}
        </form.Field>
        <form.Field name="email" label="Email" description="We never share it.">
          {(p) => <Input {...p} type="email" value={String(p.value)} onChange={(e) => p.onValueChange(e.target.value)} />}
        </form.Field>
        <form.Field name="news" label="Send me the newsletter" orientation="horizontal">
          {(p) => <Switch id={p.id} checked={!!p.value} onCheckedChange={p.onValueChange} />}
        </form.Field>
        <Button type="submit" disabled={form.submitting} className="w-fit">
          Save
        </Button>
        {sent && <code className="text-xs text-muted-foreground">{sent}</code>}
      </form.Form>
    )
  },
}

export const fieldRow = {
  Default: () => {
    const [v, setV] = useState("ab")
    return (
      <FieldRow
        className="max-w-sm"
        label="Username"
        hint="Three letters at least."
        required
        error={v.length < 3 ? "Too short." : null}
        control={(p) => <Input {...p} value={v} onChange={(e) => setV(e.target.value)} />}
      />
    )
  },
}
