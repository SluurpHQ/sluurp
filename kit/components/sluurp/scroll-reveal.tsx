import * as React from "react"
import { cn } from "cn"

type RevealPart = {
  title: React.ReactNode
  text?: React.ReactNode
  /** Its picture, beside the parts: an img, a video, anything. */
  media?: React.ReactNode
  /** Its number as it should read; "01", "02"… when not given. */
  label?: React.ReactNode
}

/**
 * A story told part by part as the page scrolls: the part at the middle of the screen lit, a line filling beside it,
 * its picture held beside them (under each, on a narrow container).
 */
function ScrollReveal({ parts = [], side = "right", className, ...props }: React.ComponentProps<"section"> & { parts?: RevealPart[]; side?: "right" | "left" }) {
  const rows = React.useRef<(HTMLLIElement | null)[]>([])
  const [active, setActive] = React.useState(0)
  const [fills, setFills] = React.useState<number[]>(() => parts.map(() => 0))
  React.useEffect(() => {
    let frame = 0
    const measure = () => {
      const mid = innerHeight / 2
      let now = 0
      setFills(
        rows.current.map((el, i) => {
          const r = el!.getBoundingClientRect()
          if (r.top < mid) now = i
          return Math.max(0, Math.min(1, (mid - r.top) / Math.max(1, r.height)))
        }),
      )
      setActive(now)
    }
    const soon = () => (cancelAnimationFrame(frame), (frame = requestAnimationFrame(measure)))
    addEventListener("scroll", soon, { capture: true, passive: true })
    addEventListener("resize", soon)
    soon()
    return () => (cancelAnimationFrame(frame), removeEventListener("scroll", soon, { capture: true }), removeEventListener("resize", soon))
  }, [parts.length])
  return (
    <section data-slot="scroll-reveal" className={cn("@container", className)} {...props}>
      <div className="grid gap-10 @3xl:grid-cols-2 @3xl:gap-16">
        <ol className={cn("grid gap-16 py-[20vh]", side === "left" && "@3xl:order-2")}>
          {parts.map((part, i) => {
            const lit = active === i
            return (
              <li key={i} ref={(el) => void (rows.current[i] = el)} className="grid gap-4">
                <span className={cn("text-2xl font-medium tabular-nums transition-colors duration-500", lit ? "text-foreground" : "text-muted-foreground/60")}>
                  {part.label ?? String(i + 1).padStart(2, "0")}
                </span>
                <div className="relative grid gap-3 pl-8">
                  <span aria-hidden="true" className="absolute top-0 bottom-0 left-0 w-0.5 rounded-full bg-border" />
                  <span aria-hidden="true" className="absolute top-0 left-0 w-0.5 rounded-full bg-primary" style={{ height: `${(fills[i] ?? 0) * 100}%` }} />
                  <h3 className={cn("text-2xl/tight font-semibold tracking-tight text-balance transition-colors duration-500 @xl:text-3xl/tight", lit ? "text-foreground" : "text-muted-foreground/60")}>
                    {part.title}
                  </h3>
                  {part.text && <p className={cn("max-w-md text-base/7 text-pretty transition-colors duration-500", lit ? "text-muted-foreground" : "text-muted-foreground/50")}>{part.text}</p>}
                  {part.media && <div className="mt-4 overflow-hidden rounded-2xl @3xl:hidden">{part.media}</div>}
                </div>
              </li>
            )
          })}
        </ol>
        <div className={cn("hidden @3xl:block", side === "left" && "@3xl:order-1")}>
          <div className="sticky top-[10vh] h-[80vh] overflow-hidden rounded-3xl bg-muted">
            {parts.map((part, i) => (
              <div
                key={i}
                aria-hidden={active !== i}
                className={cn(
                  "absolute inset-0 transition-[opacity,scale] duration-700 ease-out motion-reduce:transition-none [&>*]:size-full [&>img]:object-cover",
                  active === i ? "scale-100 opacity-100" : "scale-[1.04] opacity-0",
                )}
              >
                {part.media}
              </div>
            ))}
          </div>
        </div>
      </div>
    </section>
  )
}

export { ScrollReveal, type RevealPart }
