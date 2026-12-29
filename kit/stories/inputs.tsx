import { useState } from "react"
import { DatePicker, DateRangePicker } from "@/components/sluurp/date-picker"
import { NumberInput } from "@/components/sluurp/number-input"
import { ScrubSlider } from "@/components/sluurp/scrub-slider"
import { TagInput } from "@/components/sluurp/tag-input"
import { TimePicker } from "@/components/sluurp/time-picker"

const Shown = ({ value }: { value: unknown }) => <code className="text-xs text-muted-foreground">{JSON.stringify(value)}</code>

export const tagInput = {
  Default: () => {
    const [tags, setTags] = useState(["design", "react"])
    return (
      <div className="grid max-w-sm gap-2">
        <TagInput value={tags} onValueChange={setTags} placeholder="Add a tag" />
        <Shown value={tags} />
      </div>
    )
  },
  Disabled: () => <TagInput className="max-w-sm" defaultValue={["read", "only"]} disabled />,
}

export const numberInput = {
  Default: () => {
    const [n, setN] = useState(3)
    return (
      <div className="grid max-w-40 gap-2">
        <NumberInput value={n} onValueChange={setN} min={0} max={10} aria-label="Quantity" />
        <Shown value={n} />
      </div>
    )
  },
  Empty: () => <NumberInput className="max-w-40" defaultValue={NaN} placeholder="Auto" step={0.5} aria-label="Gap" />,
}

export const scrubSlider = {
  Default: () => <ScrubSlider className="max-w-xs" label="Opacity" defaultValue={60} format={(v) => `${v}%`} />,
  Fine: () => <ScrubSlider className="max-w-xs" label="Blur" defaultValue={0.4} min={0} max={2} step={0.1} />,
}

export const datePicker = {
  Single: () => {
    const [date, setDate] = useState<Date | null>(new Date(2026, 9, 5))
    return (
      <div className="grid gap-2">
        <DatePicker value={date} onValueChange={setDate} />
        <Shown value={date} />
      </div>
    )
  },
  Range: () => <DateRangePicker />,
}

export const timePicker = {
  Default: () => {
    const [time, setTime] = useState("09:30")
    return (
      <div className="flex items-center gap-3">
        <TimePicker value={time} onValueChange={setTime} />
        <Shown value={time} />
      </div>
    )
  },
  "12-hour": () => <TimePicker locale="en-US" defaultValue="15:45" step={15} />,
}
