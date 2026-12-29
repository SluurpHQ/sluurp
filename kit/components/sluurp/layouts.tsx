import * as React from "react"
import { MenuIcon, XIcon } from "lucide-react"
import { cn } from "cn"

import { Button } from "@/components/ui/button"
import { Sheet, SheetContent, SheetHeader, SheetTitle } from "@/components/ui/sheet"

// An application's page frames: a bar across the top with the page under it (StackedLayout), or a sidebar beside
// it (SidebarLayout); and a grid of cards for things with a picture (GridList). No breakpoints: a bar's links fold
// into a menu when they no longer fit it, a sidebar slides away when the page beside it would be squeezed.

const GUTTER: React.CSSProperties = { paddingInline: "clamp(1rem, 0.5rem + 2.5cqi, 2rem)" }

/** Whether `el` is narrower than `need()` px, kept up as it is resized. */
function useNarrower(el: React.RefObject<HTMLElement | null>, need: () => number) {
  const [is, setIs] = React.useState(false)
  React.useLayoutEffect(() => {
    const box = el.current!
    const look = () => setIs(box.clientWidth > 0 && box.clientWidth < need())
    const resized = new ResizeObserver(look)
    resized.observe(box)
    look()
    return () => resized.disconnect()
  }, [])
  return is
}

type NavbarLink = { label: React.ReactNode; href: string; current?: boolean }

/** An app's bar: its name, its places (folded into a menu when they no longer fit), and what goes at its end. */
function Navbar({ brand, links = [], end, className }: { brand?: React.ReactNode; links?: NavbarLink[]; end?: React.ReactNode; className?: string }) {
  const nav = React.useRef<HTMLElement>(null)
  const need = React.useRef(0)
  const [open, setOpen] = React.useState(false)
  // What the bar needs, measured with every part laid out (the links are kept, hidden, while folded).
  React.useLayoutEffect(() => {
    const parts = [...nav.current!.children].filter((c) => !(c as HTMLElement).dataset.menu) as HTMLElement[]
    need.current = parts.reduce((w, c) => w + c.scrollWidth, 0) + 48 + 8 * parts.length
  })
  const folded = useNarrower(nav, () => need.current)
  return (
    <div data-slot="navbar" className={cn("border-b bg-background", className)} style={{ containerType: "inline-size" }}>
      <nav ref={nav} className="mx-auto flex h-14 max-w-6xl items-center gap-2" style={GUTTER}>
        {folded && (
          <Button data-menu="1" variant="ghost" size="icon" className="-ml-2" aria-label="Menu" aria-expanded={open} onClick={() => setOpen(!open)}>
            {open ? <XIcon /> : <MenuIcon />}
          </Button>
        )}
        <span className="flex items-center gap-2 font-semibold">{brand}</span>
        <span className={cn("ml-4 flex items-center gap-1", folded && "invisible absolute")} aria-hidden={folded || undefined}>
          {links.map((l) => (
            <a
              key={l.href}
              href={l.href}
              aria-current={l.current ? "page" : undefined}
              className={cn(
                "relative rounded-md px-3 py-2 text-sm transition-colors hover:bg-muted",
                l.current ? "font-medium text-foreground after:absolute after:inset-x-3 after:-bottom-[11px] after:h-0.5 after:rounded-full after:bg-foreground" : "text-muted-foreground hover:text-foreground",
              )}
            >
              {l.label}
            </a>
          ))}
        </span>
        <span className="ml-auto flex items-center gap-2">{end}</span>
      </nav>
      {open && folded && (
        <div className="grid gap-1 border-t px-4 py-2">
          {links.map((l) => (
            <a
              key={l.href}
              href={l.href}
              aria-current={l.current ? "page" : undefined}
              className={cn("rounded-md px-3 py-2.5 text-sm", l.current ? "bg-muted font-medium" : "text-muted-foreground")}
              onClick={() => setOpen(false)}
            >
              {l.label}
            </a>
          ))}
        </div>
      )}
    </div>
  )
}

/** A bar across the top (a Navbar) and the page under it, its title row first. */
function StackedLayout({ navbar, header, className, children }: { navbar?: React.ReactNode; header?: React.ReactNode; className?: string; children?: React.ReactNode }) {
  return (
    <div data-slot="stacked-layout" className={cn("flex min-h-full w-full flex-col bg-muted/30", className)} style={{ containerType: "inline-size" }}>
      {navbar}
      <main className="mx-auto grid w-full max-w-6xl flex-1 content-start gap-6 py-8" style={GUTTER}>
        {header && <div className="flex flex-wrap items-end justify-between gap-4">{header}</div>}
        {children}
      </main>
    </div>
  )
}

/** A sidebar beside the page; where the page would be squeezed, behind a menu button in a bar, sliding in. */
function SidebarLayout({ sidebar, brand, className, children }: { sidebar?: React.ReactNode; brand?: React.ReactNode; className?: string; children?: React.ReactNode }) {
  const box = React.useRef<HTMLDivElement>(null)
  const [open, setOpen] = React.useState(false)
  const tight = useNarrower(box, () => 56 * (parseFloat(getComputedStyle(document.documentElement).fontSize) || 16))
  return (
    <div ref={box} data-slot="sidebar-layout" className={cn("relative flex min-h-full w-full bg-muted/30", className)}>
      {!tight && <aside className="w-64 shrink-0 border-r bg-background">{sidebar}</aside>}
      <Sheet open={open && tight} onOpenChange={setOpen}>
        <SheetContent side="left" className="w-72 max-w-[85%] p-0" onClick={(e) => (e.target as Element).closest("a") && setOpen(false)}>
          <SheetHeader className="sr-only">
            <SheetTitle>Menu</SheetTitle>
          </SheetHeader>
          {sidebar}
        </SheetContent>
      </Sheet>
      <div className="flex min-w-0 flex-1 flex-col">
        {tight && (
          <div className="flex h-14 items-center gap-2 border-b bg-background px-4">
            <Button variant="ghost" size="icon" className="-ml-2" aria-label="Menu" onClick={() => setOpen(true)}>
              <MenuIcon />
            </Button>
            <span className="font-semibold">{brand}</span>
          </div>
        )}
        <main className="grid flex-1 content-start gap-6" style={{ containerType: "inline-size", padding: "clamp(1rem, 0.5rem + 2.5cqi, 2rem)" }}>
          {children}
        </main>
      </div>
    </div>
  )
}

type GridItem = {
  title: React.ReactNode
  subtitle?: React.ReactNode
  /** A picture's address, or a mark (an icon, initials) in its place. */
  image?: string
  mark?: React.ReactNode
  /** Under the title: a Badge, a date, a count. */
  meta?: React.ReactNode
  href?: string
}

/** Things with a picture, as cards, as many to a row as fit. */
function GridList({ items = [], className }: { items?: GridItem[]; className?: string }) {
  return (
    <ul role="list" data-slot="grid-list" className={cn("grid gap-4", className)} style={{ gridTemplateColumns: "repeat(auto-fill,minmax(min(100%,17rem),1fr))" }}>
      {items.map((it, i) => {
        const body = (
          <span className="flex items-center gap-4 p-4">
            <span className="flex size-12 shrink-0 items-center justify-center overflow-hidden rounded-xl bg-muted text-sm font-semibold text-muted-foreground [&_svg]:size-5">
              {it.image ? <img src={it.image} alt="" className="size-full object-cover outline -outline-offset-1 outline-black/8 dark:outline-white/8" /> : it.mark}
            </span>
            <span className="grid min-w-0 flex-1 gap-0.5">
              <span className="truncate text-sm font-medium">{it.title}</span>
              {it.subtitle && <span className="truncate text-sm text-muted-foreground">{it.subtitle}</span>}
              {it.meta && <span className="mt-1 flex flex-wrap items-center gap-2 text-xs text-muted-foreground">{it.meta}</span>}
            </span>
          </span>
        )
        return (
          <li key={i} className="rounded-2xl border bg-card transition-colors has-[a:hover]:border-foreground/20">
            {it.href ? (
              <a href={it.href} className="block rounded-2xl outline-none focus-visible:ring-3 focus-visible:ring-ring/50">
                {body}
              </a>
            ) : (
              body
            )}
          </li>
        )
      })}
    </ul>
  )
}

export { Navbar, StackedLayout, SidebarLayout, GridList, type NavbarLink, type GridItem }
