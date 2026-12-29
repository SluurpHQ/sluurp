import { useState } from "react"
import { FileCodeIcon, FileJsonIcon, MaximizeIcon } from "lucide-react"
import { Button } from "@/components/ui/button"
import { CodeView } from "@/components/sluurp/code-view"
import { FileTabs } from "@/components/sluurp/file-tabs"
import { NotificationBell, type Notification } from "@/components/sluurp/notification-bell"
import { ScrollReveal } from "@/components/sluurp/scroll-reveal"
import { ZoomBar } from "@/components/sluurp/zoom-bar"

const SAMPLE = `import { useState } from "react"

// A counter, as small as it gets.
export function Counter({ start = 0 }) {
  const [count, setCount] = useState(start)
  return <button className="btn" onClick={() => setCount(count + 1)}>{count}</button>
}`

export const codeView = {
  Default: () => <CodeView className="max-h-60 rounded-lg border" code={SAMPLE} line={5} />,
  Error: () => <CodeView className="rounded-lg border" code={SAMPLE} line={6} tone="error" lineNumbers={[40, 41, 42, 43, 44, 45, 46]} />,
  Editable: () => {
    const [code, setCode] = useState(SAMPLE)
    return <CodeView className="max-h-60 rounded-lg border" code={code} onChange={setCode} editable />
  },
}

export const fileTabs = {
  Default: () => {
    const [files, setFiles] = useState([
      { label: "app.tsx", icon: <FileCodeIcon />, closable: true, dirty: true },
      { label: "schema.json", icon: <FileJsonIcon />, closable: true },
      { label: "styles.css", closable: true },
      { label: "routes/index.tsx", icon: <FileCodeIcon />, closable: true },
      { label: "islands/counter.tsx", icon: <FileCodeIcon />, closable: true },
    ])
    const [at, setAt] = useState(0)
    return (
      <div className="max-w-md overflow-hidden rounded-lg border">
        <FileTabs
          tabs={files}
          value={at}
          onValueChange={setAt}
          onClose={(i) => setFiles(files.filter((_, j) => j !== i))}
          onReorder={(from, to) => {
            const next = [...files]
            next.splice(to, 0, ...next.splice(from, 1))
            setFiles(next)
            setAt(to)
          }}
        />
        <p className="p-3 text-sm text-muted-foreground">{files[at]?.label}</p>
      </div>
    )
  },
}

export const notificationBell = {
  Default: () => {
    const [items, setItems] = useState<Notification[]>([
      { id: "1", title: "Ana commented", body: "Looks good, ship it.", time: Date.now() - 5 * 60_000 },
      { id: "2", title: "Build passed", time: Date.now() - 3600_000 },
      { id: "3", title: "Invoice paid", body: "$349.00", time: Date.now() - 86400_000, read: true },
    ])
    return (
      <NotificationBell
        items={items}
        onOpen={(n, close) => (setItems(items.map((m) => (m.id === n.id ? { ...m, read: true } : m))), close())}
        onReadAll={() => setItems(items.map((m) => ({ ...m, read: true })))}
      />
    )
  },
}

export const zoomBar = {
  Default: () => {
    const [zoom, setZoom] = useState(1)
    return (
      <ZoomBar value={zoom} onValueChange={setZoom}>
        <Button size="icon-xs" variant="ghost" aria-label="Fit">
          <MaximizeIcon />
        </Button>
      </ZoomBar>
    )
  },
  Endless: () => <ZoomBar max={Infinity} min={0} step={50} />,
}

const shade = (hue: number) => <div style={{ background: `linear-gradient(135deg, hsl(${hue} 70% 60%), hsl(${hue + 40} 70% 40%))` }} />

export const scrollReveal = {
  Default: () => (
    <ScrollReveal
      parts={[
        { title: "Write a schema", text: "Collections, fields and rules, in one file.", media: shade(200) },
        { title: "Render a page", text: "Routes are React; islands wake in the browser.", media: shade(260) },
        { title: "Ship one binary", text: "The server, the database and the site, together.", media: shade(320) },
      ]}
    />
  ),
}
