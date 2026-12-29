import * as React from "react"
import { CheckIcon, MenuIcon, PlusIcon, XIcon } from "lucide-react"
import { cn } from "cn"
import { animate } from "@/lib/tween"

import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import { Textarea } from "@/components/ui/textarea"

// A website's sections, each at any width (no breakpoints: containers and clamp()), each taking the page's style
// (see styles and recipes). `data-display` marks display type, `data-figure` big numbers, for a style to reach.

type Head = {
  /** A small label above the title, in a pill. */
  eyebrow?: React.ReactNode
  title?: React.ReactNode
  lead?: React.ReactNode
}

const PAD = "px-[clamp(1rem,0.5rem+2cqi,1.5rem)]"

/** A section's eyebrow, title and lead: centred (the default), or at its start. */
function SectionHead({ eyebrow, title, lead, align = "center", className }: Head & { align?: "center" | "start"; className?: string }) {
  const centre = align === "center"
  return (
    <div data-slot="section-head" data-align={align} className={cn("grid gap-4", centre && "mx-auto max-w-2xl justify-items-center text-center", className)}>
      {centre && <SectionFold />}
      {eyebrow && (
        <span className="inline-flex w-fit items-center gap-1.5 rounded-[min(9999px,calc(var(--radius,1rem)*99))] border bg-background/60 px-3 py-1 text-xs font-medium text-muted-foreground backdrop-blur">
          {eyebrow}
        </span>
      )}
      {title && (
        <h2 data-display className="text-[clamp(1.875rem,1.4rem+2cqi,2.25rem)]/[1.1] font-semibold tracking-tight text-balance">
          {title}
        </h2>
      )}
      {lead && <p className="text-[clamp(1rem,0.9rem+0.5cqi,1.125rem)]/[1.75] text-pretty text-muted-foreground">{lead}</p>}
    </div>
  )
}

/**
 * A section's centred head and a row of logos on a foldable open at its fold, split at it like the hero: the head's
 * eyebrow and title on the first screen, its lead on the second (a head without a lead on the first, from its start);
 * the logos' caption on the first screen, the logos on the second. Each spans the whole screen's width, divided at the
 * screens (env(viewport-segment-*)), so its halves line up with them whatever the section's padding.
 */
const SECTION_FOLD = `@media (horizontal-viewport-segments: 2) {
:is([data-slot="section-head"][data-align="center"], [data-logo-cloud] > div) {
  inline-size: 100vw; max-inline-size: none; margin-inline: calc(50% - 50vw);
  grid-template-columns: env(viewport-segment-width 0 0) env(viewport-segment-width 1 0);
  column-gap: calc(env(viewport-segment-left 1 0) - env(viewport-segment-right 0 0));
  align-items: center; justify-items: start; text-align: start;
}
:is([data-slot="section-head"][data-align="center"], [data-logo-cloud] > div) > :not(style) { grid-column: 1; margin-inline: clamp(1.5rem, 1rem + 2cqi, 2.5rem); }
[data-slot="section-head"][data-align="center"] { grid-template-rows: auto auto; }
[data-slot="section-head"][data-align="center"] > p { grid-column: 2; grid-row: 1 / 3; }
[data-logo-cloud] > div > p + div { grid-column: 2; justify-content: flex-start; }
:is(section, [data-logo-cloud]):has(> div > :is([data-slot="section-head"][data-align="center"], p + div)) { overflow-x: clip; }
[data-logo-cloud] { overflow-x: clip; }
}`

const SectionFold = () => (
  <style href="sluurp-section-fold" precedence="default">
    {SECTION_FOLD}
  </style>
)

/** A section of a page: its room above and below, its content to the page's width. */
function Section({ className, children, ...props }: React.ComponentProps<"section">) {
  return (
    <section data-section className={cn("@container py-[clamp(3rem,2.25rem+3cqi,4.5rem)]", PAD, className)} {...props}>
      <div className="mx-auto grid max-w-6xl gap-12">{children}</div>
    </section>
  )
}

type NavLink = { label: React.ReactNode; href: string }

/** A site's bar: floating as a pill over the page (the default), or a plain bar across its top; a menu where it is narrow. */
function SiteNav({ brand, links = [], actions, floating = true, className }: { brand?: React.ReactNode; links?: NavLink[]; actions?: React.ReactNode; floating?: boolean; className?: string }) {
  const [open, setOpen] = React.useState(false)
  return (
    <header data-site-nav={floating ? "floating" : "plain"} className={cn("@container", floating ? "sticky top-3 z-40 mt-3 px-3" : "sticky top-0 z-40 border-b bg-background/80 backdrop-blur", className)}>
      <NavFold />
      <nav className={cn("mx-auto flex max-w-6xl items-center gap-2 px-3 py-2", floating && "rounded-full border bg-background/80 shadow-[0_8px_30px_-12px_rgb(0_0_0/0.25)] backdrop-blur-xl")}>
        <a href="/" className="flex min-h-10 items-center gap-2 rounded-full px-2 font-semibold">
          {brand}
        </a>
        <span className="mx-auto hidden items-center gap-1 @3xl:flex">
          {links.map((l) => (
            <a key={l.href} href={l.href} className="rounded-full px-3 py-2 text-sm text-muted-foreground transition-colors hover:bg-muted hover:text-foreground">
              {l.label}
            </a>
          ))}
        </span>
        <span className="ml-auto hidden items-center gap-2 @3xl:ml-0 @3xl:flex">{actions}</span>
        <Button variant="ghost" size="icon" className="ml-auto rounded-full @3xl:hidden" aria-label="Menu" aria-expanded={open} onClick={() => setOpen(!open)}>
          {open ? <XIcon /> : <MenuIcon />}
        </Button>
      </nav>
      {open && (
        <div className={cn("mx-auto mt-2 grid max-w-6xl gap-1 border bg-background p-2 shadow-lg @3xl:hidden", floating ? "rounded-2xl" : "rounded-b-2xl")}>
          {links.map((l) => (
            <a key={l.href} href={l.href} className="rounded-xl px-3 py-3 text-sm hover:bg-muted" onClick={() => setOpen(false)}>
              {l.label}
            </a>
          ))}
          {actions && <div className="flex flex-wrap gap-2 border-t px-1 pt-3 pb-1">{actions}</div>}
        </div>
      )}
    </header>
  )
}

/**
 * A site's bar on a foldable open at its fold: the brand on the first screen, the links from the start of the second
 * and the actions at its end — nothing read or tapped on the fold. The bar's own fill and border may run across it,
 * as Apple allows for a header ("span the full width while… content stays inset"). Its first column ends a margin
 * before the fold (the header's and bar's insets: 12px each, the bar's alone when it is not floating); the second
 * starts the same margin after it.
 */
const NAV_FOLD = `@media (horizontal-viewport-segments: 2) {
[data-site-nav] > nav { display: grid; max-inline-size: none; align-items: center;
  column-gap: calc(env(viewport-segment-left 1 0) - env(viewport-segment-right 0 0) + 24px); }
[data-site-nav="floating"] > nav { grid-template-columns: calc(env(viewport-segment-right 0 0) - 36px) 1fr auto; }
[data-site-nav="plain"] > nav { grid-template-columns: calc(env(viewport-segment-right 0 0) - 24px) 1fr auto; }
[data-site-nav] > nav > span { margin: 0; justify-self: start; }
[data-site-nav] > nav > span:last-of-type { justify-self: end; }
}`

const NavFold = () => (
  <style href="sluurp-nav-fold" precedence="default">
    {NAV_FOLD}
  </style>
)

/** A page's opening: a badge, the title, a lead, its actions, and a picture under the words (centred) or beside them (split). */
function Hero({
  badge,
  title,
  lead,
  actions,
  media,
  layout = "center",
  glow = true,
  className,
}: {
  badge?: React.ReactNode
  title?: React.ReactNode
  lead?: React.ReactNode
  actions?: React.ReactNode
  media?: React.ReactNode
  layout?: "center" | "split"
  /** A soft glow of the primary colour behind it. */
  glow?: boolean
  className?: string
}) {
  const split = layout === "split"
  return (
    <section data-hero="" data-hero-spread={media ? undefined : ""} className={cn("@container relative overflow-hidden pt-[clamp(5rem,4rem+4cqi,7rem)] pb-[clamp(3rem,2.25rem+3cqi,4.5rem)]", PAD, className)}>
      <HeroFold />
      {glow && (
        <div
          aria-hidden="true"
          className="pointer-events-none absolute inset-x-0 -top-40 -z-10 h-[36rem] bg-[radial-gradient(50%_60%_at_50%_0%,color-mix(in_oklab,var(--primary)_22%,transparent),transparent)]"
        />
      )}
      <div data-hero-grid="" className={cn("mx-auto grid max-w-6xl gap-12", split ? "grid-cols-[repeat(auto-fit,minmax(min(100%,24rem),1fr))] items-center" : "justify-items-center text-center")}>
        {/* Its words in two parts, the badge and title, then the lead and actions — spaced as one (gap-6 in each and
            between), so that at a fold they can open as a spread, one part on each screen. */}
        <div data-hero-text="" className={cn("grid gap-6", !split && "max-w-3xl justify-items-center")}>
          {(badge || title) && (
            <div data-hero-head="" className={cn("grid gap-6", !split && "justify-items-center")}>
              {badge && (
                <span className="inline-flex w-fit items-center gap-2 rounded-full border bg-background/70 px-3 py-1 text-xs font-medium text-muted-foreground shadow-xs backdrop-blur">
                  {badge}
                </span>
              )}
              {title && (
                <h1 data-display className="text-[clamp(2.25rem,1.2rem+4.5cqi,3.75rem)]/[1.03] font-semibold tracking-tight text-balance">
                  {title}
                </h1>
              )}
            </div>
          )}
          {(lead || actions) && (
            <div data-hero-body="" className={cn("grid gap-6", !split && "justify-items-center")}>
              {lead && <p className={cn("text-[clamp(1rem,0.9rem+0.5cqi,1.125rem)]/[1.75] text-pretty text-muted-foreground", !split && "max-w-2xl")}>{lead}</p>}
              {/* On a phone, one under another, each the column's width; wider, each its own width. */}
              {actions && <div className={cn("flex flex-wrap gap-3 [&>*]:flex-[1_0_auto] [&>*]:justify-center @xl:[&>*]:flex-none", !split && "justify-center")}>{actions}</div>}
            </div>
          )}
        </div>
        {media && <div data-hero-media="" className={cn("w-full min-w-0", !split && "max-w-5xl")}>{media}</div>}
      </div>
    </section>
  )
}

/**
 * A hero on a foldable open at its fold (two screens side by side): split at it, nothing laid across. With a
 * picture, the words on the first screen and the picture on the second; without, a spread — the badge and title on
 * the first, the lead and actions on the second. Each side is its screen's width (env(viewport-segment-width)), the
 * fold the space between them, and what is on a side centred in it. On one screen the hero is as it always was.
 */
const HERO_FOLD = `@media (horizontal-viewport-segments: 2) {
[data-hero] { padding-inline: 0; }
[data-hero] > [data-hero-grid] {
  max-inline-size: none; justify-items: stretch; align-items: center; text-align: start;
  grid-template-columns: env(viewport-segment-width 0 0) env(viewport-segment-width 1 0);
  column-gap: calc(env(viewport-segment-left 1 0) - env(viewport-segment-right 0 0));
}
[data-hero] > [data-hero-grid] > * { max-inline-size: none; min-inline-size: 0; padding-inline: clamp(1.5rem, 1rem + 2cqi, 2.5rem); }
[data-hero][data-hero-spread] > [data-hero-grid] > [data-hero-text] {
  grid-column: 1 / -1; display: grid; padding-inline: 0; align-items: center;
  grid-template-columns: subgrid;
}
[data-hero][data-hero-spread] [data-hero-text] > * { padding-inline: clamp(1.5rem, 1rem + 2cqi, 2.5rem); }
[data-hero] :is([data-hero-text], [data-hero-head], [data-hero-body]) { justify-items: start; }
[data-hero] [data-hero-text] :is(p, div) { max-inline-size: none; justify-content: flex-start; }
[data-hero] [data-hero-body] > div > * { flex: none; }
}`

const HeroFold = () => (
  <style href="sluurp-hero-fold" precedence="default">
    {HERO_FOLD}
  </style>
)

/** A window's frame round a picture of the product: three dots, a soft shadow. */
function ProductFrame({ className, children }: { className?: string; children?: React.ReactNode }) {
  return (
    <div className={cn("overflow-hidden rounded-2xl border bg-card shadow-[0_30px_80px_-30px_rgb(0_0_0/0.35)] ring-1 ring-foreground/5", className)}>
      <div className="flex items-center gap-1.5 border-b bg-muted/40 px-4 py-2.5">
        <span className="size-2.5 rounded-full bg-foreground/15" />
        <span className="size-2.5 rounded-full bg-foreground/15" />
        <span className="size-2.5 rounded-full bg-foreground/15" />
      </div>
      <div className="min-w-0">{children}</div>
    </div>
  )
}

type Feature = { icon?: React.ReactNode; title: React.ReactNode; text?: React.ReactNode; href?: string }

/** What it does, as cards: at most `columns` to a row, fewer as the room narrows. */
function FeatureGrid({ eyebrow, title, lead, features = [], columns = 3, className }: Head & { features?: Feature[]; columns?: 2 | 3 | 4; className?: string }) {
  return (
    <Section className={className}>
      <SectionHead eyebrow={eyebrow} title={title} lead={lead} />
      <div className="grid gap-4" style={{ gridTemplateColumns: `repeat(auto-fit,minmax(min(100%,max(15rem,(100% - ${columns - 1}rem) / ${columns})),1fr))` }}>
        {features.map((f, i) => {
          const body = (
            <span className="grid gap-3">
              {f.icon && <span className="flex size-10 items-center justify-center rounded-xl border bg-background text-primary shadow-xs [&_svg]:size-5">{f.icon}</span>}
              <span className="font-semibold">{f.title}</span>
              {f.text && <span className="text-sm/6 text-muted-foreground">{f.text}</span>}
            </span>
          )
          const box = "block h-full rounded-2xl border bg-card p-6 transition-colors"
          return f.href ? (
            <a key={i} href={f.href} className={cn(box, "hover:border-foreground/20 hover:bg-muted/30")}>
              {body}
            </a>
          ) : (
            <div key={i} className={box}>
              {body}
            </div>
          )
        })}
      </div>
    </Section>
  )
}

/** Logos (images, svgs or names) of those who use it, quiet and grey, under a line. */
function LogoCloud({ label, logos = [], className }: { label?: React.ReactNode; logos?: React.ReactNode[]; className?: string }) {
  return (
    <section data-logo-cloud="" className={cn("py-12", PAD, className)}>
      <SectionFold />
      <div className="mx-auto grid max-w-6xl gap-8">
        {label && <p className="text-center text-sm text-muted-foreground">{label}</p>}
        <div className="flex flex-wrap items-center justify-center gap-x-12 gap-y-6 text-muted-foreground/80 grayscale [&_img]:h-7 [&_svg]:h-7">
          {logos.map((l, i) => (
            <span key={i} className="flex items-center text-lg font-semibold tracking-tight">
              {l}
            </span>
          ))}
        </div>
      </div>
    </section>
  )
}

type Tier = {
  name: React.ReactNode
  description?: React.ReactNode
  /** The price as it should read: "$29". With `prices`, one for each period. */
  price?: React.ReactNode
  prices?: Record<string, React.ReactNode>
  per?: React.ReactNode
  features?: React.ReactNode[]
  cta?: { label: React.ReactNode; href?: string; onClick?: () => void }
  /** Set apart as the one to choose. */
  featured?: boolean
  /** A small label on it: "Most popular". */
  tag?: React.ReactNode
}

/** Prices, a card a tier, the featured one set apart; a switch between periods when they give `prices`. */
function PricingTiers({
  eyebrow,
  title,
  lead,
  tiers = [],
  periods,
  note,
  className,
}: Head & { tiers?: Tier[]; periods?: { value: string; label: React.ReactNode }[]; note?: React.ReactNode; className?: string }) {
  const [period, setPeriod] = React.useState(periods?.[0]?.value ?? "")
  return (
    <Section className={className}>
      <SectionHead eyebrow={eyebrow} title={title} lead={lead} />
      {!!periods?.length && (
        <div className="-mt-4 flex justify-center">
          <div role="radiogroup" className="inline-flex rounded-full border bg-muted/50 p-1">
            {periods.map((p) => (
              <button
                key={p.value}
                type="button"
                role="radio"
                aria-checked={period === p.value}
                onClick={() => setPeriod(p.value)}
                className={cn(
                  "min-h-9 rounded-full px-3 text-sm font-medium whitespace-nowrap transition-colors",
                  period === p.value ? "bg-background text-foreground shadow-xs" : "text-muted-foreground hover:text-foreground",
                )}
              >
                {p.label}
              </button>
            ))}
          </div>
        </div>
      )}
      <div className={cn("mx-auto grid w-full grid-cols-[repeat(auto-fit,minmax(min(100%,16rem),1fr))] gap-4", tiers.length >= 3 ? "max-w-6xl" : "max-w-4xl")}>
        {tiers.map((t, i) => (
          <div key={i} className={cn("relative flex flex-col gap-6 rounded-3xl border p-7", t.featured ? "bg-foreground text-background shadow-[0_30px_70px_-30px_rgb(0_0_0/0.5)]" : "bg-card")}>
            <div className="grid gap-2">
              <div className="flex items-center justify-between gap-3">
                <h3 className="text-lg font-semibold">{t.name}</h3>
                {t.tag && <span className={cn("rounded-full px-2.5 py-0.5 text-xs font-medium", t.featured ? "bg-background/15" : "bg-primary/10 text-primary")}>{t.tag}</span>}
              </div>
              {t.description && <p className={cn("text-sm/6", t.featured ? "text-background/70" : "text-muted-foreground")}>{t.description}</p>}
            </div>
            <p className="flex items-baseline gap-1.5">
              <span data-figure className="text-4xl font-semibold tracking-tight tabular-nums">
                {t.prices ? t.prices[period] : t.price}
              </span>
              {t.per && <span className={cn("text-sm", t.featured ? "text-background/70" : "text-muted-foreground")}>{t.per}</span>}
            </p>
            {t.cta && (
              <a
                href={t.cta.href}
                onClick={t.cta.onClick}
                className={cn(
                  "inline-flex min-h-11 items-center justify-center rounded-full px-5 text-sm font-semibold transition-opacity hover:opacity-90",
                  t.featured ? "bg-background text-foreground" : "bg-foreground text-background",
                )}
              >
                {t.cta.label}
              </a>
            )}
            {!!t.features?.length && (
              <ul className="grid gap-3 text-sm/6">
                {t.features.map((f, j) => (
                  <li key={j} className="flex gap-3">
                    <CheckIcon className={cn("mt-1 size-4 shrink-0", t.featured ? "text-background" : "text-primary")} />
                    <span>{f}</span>
                  </li>
                ))}
              </ul>
            )}
          </div>
        ))}
      </div>
      {note && <p className="-mt-4 text-center text-sm text-muted-foreground">{note}</p>}
    </Section>
  )
}

type Quote = { quote: React.ReactNode; name: React.ReactNode; role?: React.ReactNode; avatar?: React.ReactNode }

/** What people say: one, large and centred; several, as cards in columns. */
function Testimonials({ eyebrow, title, lead, quotes = [], className }: Head & { quotes?: Quote[]; className?: string }) {
  const who = (q: Quote) => (
    <figcaption className="flex items-center gap-3">
      {q.avatar && <span className="flex shrink-0 [&_img]:size-10 [&_img]:rounded-full">{q.avatar}</span>}
      <span className="grid text-sm">
        <span className="font-semibold">{q.name}</span>
        {q.role && <span className="text-muted-foreground">{q.role}</span>}
      </span>
    </figcaption>
  )
  return (
    <Section className={className}>
      {(title || eyebrow) && <SectionHead eyebrow={eyebrow} title={title} lead={lead} />}
      {quotes.length === 1 ? (
        <figure className="mx-auto grid max-w-3xl justify-items-center gap-8 text-center">
          <blockquote data-display className="text-[clamp(1.5rem,1.2rem+1.5cqi,1.875rem)]/[1.4] font-medium tracking-tight text-balance">
            “{quotes[0]!.quote}”
          </blockquote>
          {who(quotes[0]!)}
        </figure>
      ) : (
        <div className="columns-[18rem] gap-4">
          {quotes.map((q, i) => (
            <figure key={i} className="mb-4 grid break-inside-avoid gap-6 rounded-2xl border bg-card p-6">
              <blockquote className="text-sm/7">“{q.quote}”</blockquote>
              {who(q)}
            </figure>
          ))}
        </div>
      )}
    </Section>
  )
}

/** Questions and their answers, each opened in place. */
/**
 * Any accordion's item — a `<details>` with its content in a `[data-answer]` wrapper (overflow hidden), its
 * `<summary>` calling this on click (after preventDefault) — opened or closed with the kit's tweens: opening grows it to its height and fades it in on a spring that
 * does not overshoot; closing is shorter and plainer (an exit is subtler than an entrance), and the details close only
 * once it has. A click while it moves takes over from where it is. Instant for those who ask for less motion.
 */
async function toggleDisclosure(details: HTMLDetailsElement) {
  const answer = details.querySelector<HTMLElement>("[data-answer]")
  if (!answer) return
  const still = matchMedia("(prefers-reduced-motion: reduce)").matches
  const opening = details.dataset.open !== "true"
  details.dataset.open = String(opening)
  if (opening) {
    // From where it is when a close is taken over, else from nothing; set before it shows, so it does not flash open.
    const from = details.open ? answer.offsetHeight : 0
    answer.style.height = `${from}px`
    details.open = true
    const height = answer.scrollHeight
    await animate(answer, { height: [`${from}px`, `${height}px`], opacity: [from ? Number(getComputedStyle(answer).opacity) : 0, 1] }, still ? { duration: 0 } : { type: "spring", bounce: 0, duration: 0.35 })
    if (details.dataset.open === "true") answer.style.height = ""
  } else {
    await animate(answer, { height: [`${answer.offsetHeight}px`, "0px"], opacity: [1, 0] }, still ? { duration: 0 } : { duration: 0.22, ease: "easeOut" })
    if (details.dataset.open === "false") {
      details.open = false
      answer.style.height = ""
      answer.style.opacity = ""
    }
  }
}

function Faq({ id, eyebrow, title, lead, items = [], className }: Head & { id?: string; items?: { question: React.ReactNode; answer: React.ReactNode }[]; className?: string }) {
  return (
    <Section id={id} className={className}>
      <SectionHead eyebrow={eyebrow} title={title} lead={lead} />
      <div data-slot="faq" className="mx-auto grid w-full max-w-3xl divide-y rounded-2xl border">
        {items.map((it, i) => (
          <details key={i} data-slot="faq-item" className="group px-5" data-open="false">
            <summary
              className="flex min-h-14 cursor-pointer list-none items-center justify-between gap-4 py-4 font-medium [&::-webkit-details-marker]:hidden"
              onClick={(e) => {
                e.preventDefault()
                void toggleDisclosure(e.currentTarget.parentElement as HTMLDetailsElement)
              }}
            >
              {it.question}
              <PlusIcon className="size-4 shrink-0 text-muted-foreground transition-transform duration-200 group-data-[open=true]:rotate-45" />
            </summary>
            <div data-answer="" className="overflow-hidden">
              <div className="max-w-[65ch] pb-5 text-sm/[1.6] text-muted-foreground">{it.answer}</div>
            </div>
          </details>
        ))}
      </div>
    </Section>
  )
}

/** A last call to act, on the primary colour. */
function Cta({ title, lead, actions, className }: { title?: React.ReactNode; lead?: React.ReactNode; actions?: React.ReactNode; className?: string }) {
  return (
    <section className={cn("@container py-16", PAD, className)}>
      <div className="relative mx-auto grid max-w-6xl justify-items-center gap-6 overflow-hidden rounded-3xl bg-primary px-6 py-[clamp(3.5rem,3rem+2cqi,4.5rem)] text-center text-primary-foreground">
        <div aria-hidden="true" className="pointer-events-none absolute inset-0 bg-[radial-gradient(70%_90%_at_50%_-20%,color-mix(in_oklab,white_22%,transparent),transparent)]" />
        {title && (
          <h2 data-display className="relative max-w-2xl text-[clamp(1.875rem,1.4rem+2cqi,2.25rem)]/[1.1] font-semibold tracking-tight text-balance">
            {title}
          </h2>
        )}
        {lead && <p className="relative max-w-xl text-base/7 text-primary-foreground/80">{lead}</p>}
        {actions && <div className="relative flex flex-wrap justify-center gap-3">{actions}</div>}
      </div>
    </section>
  )
}

/** An address given for the newsletter; thanks once given. */
function Newsletter({
  title,
  lead,
  onSubscribe,
  button = "Subscribe",
  thanks = "Thanks. Check your inbox to confirm.",
  className,
}: {
  title?: React.ReactNode
  lead?: React.ReactNode
  onSubscribe?: (email: string) => void | Promise<void>
  button?: React.ReactNode
  thanks?: React.ReactNode
  className?: string
}) {
  const [done, setDone] = React.useState(false)
  return (
    <section className={cn("@container py-16", PAD, className)}>
      <div className="mx-auto grid max-w-6xl grid-cols-[repeat(auto-fit,minmax(min(100%,22rem),1fr))] items-center gap-8 rounded-3xl border bg-card p-[clamp(2rem,1.5rem+2cqi,2.5rem)]">
        <div className="grid gap-2">
          {title && <h2 className="text-2xl font-semibold tracking-tight">{title}</h2>}
          {lead && <p className="text-sm/6 text-muted-foreground">{lead}</p>}
        </div>
        {done ? (
          <p role="status" className="text-sm font-medium">
            {thanks}
          </p>
        ) : (
          <form
            className="flex flex-wrap gap-2 [&>button]:flex-[1_0_auto] [&>input]:flex-[1_1_14rem]"
            onSubmit={async (e) => {
              e.preventDefault()
              await onSubscribe?.(String(new FormData(e.currentTarget).get("email") ?? ""))
              setDone(true)
            }}
          >
            <Input type="email" name="email" required autoComplete="email" placeholder="you@example.com" aria-label="Email" className="h-11 min-w-0 flex-1 rounded-full px-4" />
            <Button type="submit" className="h-11 rounded-full px-5">
              {button}
            </Button>
          </form>
        )}
      </div>
    </section>
  )
}

/** A line across the top of a site: news, a link, and a ×. */
function Banner({ action, onClose, className, children }: { action?: { label: React.ReactNode; href: string }; onClose?: () => void; className?: string; children?: React.ReactNode }) {
  const [shown, setShown] = React.useState(true)
  if (!shown) return null
  return (
    <div className={cn("relative flex items-center justify-center gap-x-3 gap-y-1 bg-foreground px-10 py-2.5 text-center text-sm text-background", className)}>
      <p>
        {children}
        {action && (
          <a href={action.href} className="ml-2 font-semibold whitespace-nowrap underline underline-offset-4">
            {action.label} →
          </a>
        )}
      </p>
      {onClose && (
        <button type="button" aria-label="Close" className="absolute right-2 flex size-8 items-center justify-center rounded-full hover:bg-background/10" onClick={() => (setShown(false), onClose())}>
          <XIcon className="size-4" />
        </button>
      )}
    </div>
  )
}

/** A site's footer: its name and line, columns of links, and the copyright. */
/** A site's footer: its name and line, columns of links, and a bottom row with a note and, at its end, `end` (a credit, a badge). */
function SiteFooter({ brand, tagline, columns = [], note, end, className }: { brand?: React.ReactNode; tagline?: React.ReactNode; columns?: { title: React.ReactNode; links: NavLink[] }[]; note?: React.ReactNode; end?: React.ReactNode; className?: string }) {
  return (
    <footer className={cn("@container border-t pt-14 pb-8", PAD, className)}>
      <div className="mx-auto grid max-w-6xl gap-12">
        <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,18rem),1fr))] gap-10">
          <div className="grid content-start gap-3">
            <span className="font-semibold">{brand}</span>
            {tagline && <p className="max-w-xs text-sm/6 text-muted-foreground">{tagline}</p>}
          </div>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,8rem),1fr))] gap-8">
            {columns.map((c, i) => (
              <div key={i} className="grid min-w-0 content-start gap-3">
                <p className="text-sm font-semibold">{c.title}</p>
                <ul className="grid gap-2">
                  {c.links.map((l) => (
                    <li key={l.href}>
                      <a href={l.href} className="text-sm [overflow-wrap:anywhere] text-muted-foreground hover:text-foreground">
                        {l.label}
                      </a>
                    </li>
                  ))}
                </ul>
              </div>
            ))}
          </div>
        </div>
        {(note || end) && (
          <div className="flex flex-wrap items-center justify-between gap-x-6 gap-y-2 border-t pt-6 text-xs text-muted-foreground">
            {note && <p className="max-w-[65ch]">{note}</p>}
            {end}
          </div>
        )}
      </div>
    </footer>
  )
}

/** Big numbers and what they are, side by side as fit. */
function StatsBand({ eyebrow, title, lead, stats = [], className }: Head & { stats?: { value: React.ReactNode; label: React.ReactNode }[]; className?: string }) {
  return (
    <Section className={className}>
      {(title || eyebrow) && <SectionHead eyebrow={eyebrow} title={title} lead={lead} />}
      <dl className="flex flex-wrap gap-px overflow-hidden rounded-3xl border bg-border [&>*]:flex-[1_1_10rem]">
        {stats.map((s, i) => (
          <div key={i} className="grid gap-2 bg-background p-[clamp(1.5rem,1rem+2cqi,2rem)]">
            <dt className="text-sm text-muted-foreground">{s.label}</dt>
            <dd data-figure className="order-first text-[clamp(1.875rem,1rem+4cqi,3rem)] font-semibold tracking-tight tabular-nums">
              {s.value}
            </dd>
          </div>
        ))}
      </dl>
    </Section>
  )
}

type Person = { name: React.ReactNode; role?: React.ReactNode; photo?: string; initials?: string; href?: string }

/** The people, a photo (or initials) each, their name and role. */
function Team({ eyebrow, title, lead, people = [], className }: Head & { people?: Person[]; className?: string }) {
  return (
    <Section className={className}>
      <SectionHead eyebrow={eyebrow} title={title} lead={lead} />
      <ul role="list" className="grid grid-cols-[repeat(auto-fill,minmax(min(45%,11rem),1fr))] gap-x-6 gap-y-10">
        {people.map((p, i) => (
          <li key={i} className="grid gap-3">
            <div className="flex aspect-square items-center justify-center overflow-hidden rounded-2xl bg-muted text-2xl font-semibold text-muted-foreground">
              {p.photo ? <img src={p.photo} alt="" className="size-full object-cover" loading="lazy" /> : p.initials}
            </div>
            <div className="grid">
              <span className="font-medium">
                {p.href ? (
                  <a href={p.href} className="hover:underline">
                    {p.name}
                  </a>
                ) : (
                  p.name
                )}
              </span>
              {p.role && <span className="text-sm text-muted-foreground">{p.role}</span>}
            </div>
          </li>
        ))}
      </ul>
    </Section>
  )
}

type Post = { title: React.ReactNode; excerpt?: React.ReactNode; href?: string; image?: string; date?: React.ReactNode; tag?: React.ReactNode; author?: React.ReactNode }

/** The latest posts as cards: a picture, a tag and date, the title (the whole card its link), an excerpt. */
function BlogCards({ eyebrow, title, lead, posts = [], className }: Head & { posts?: Post[]; className?: string }) {
  return (
    <Section className={className}>
      <SectionHead eyebrow={eyebrow} title={title} lead={lead} />
      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,18rem),1fr))] gap-8">
        {posts.map((p, i) => (
          <article key={i} className="group relative grid content-start gap-4">
            <div className="aspect-[16/10] overflow-hidden rounded-2xl bg-muted">
              {p.image && <img src={p.image} alt="" loading="lazy" className="size-full object-cover transition-transform duration-500 group-hover:scale-[1.03]" />}
            </div>
            <div className="flex flex-wrap items-center gap-x-3 gap-y-1 text-xs text-muted-foreground">
              {p.tag && <span className="rounded-full bg-muted px-2.5 py-0.5 font-medium text-foreground">{p.tag}</span>}
              {p.date && <time>{p.date}</time>}
            </div>
            <h3 className="text-lg/snug font-semibold tracking-tight">
              {p.href ? (
                <a href={p.href} className="after:absolute after:inset-0 after:content-['']">
                  {p.title}
                </a>
              ) : (
                p.title
              )}
            </h3>
            {p.excerpt && <p className="line-clamp-3 text-sm/6 text-muted-foreground">{p.excerpt}</p>}
            {p.author && <p className="text-sm font-medium">{p.author}</p>}
          </article>
        ))}
      </div>
    </Section>
  )
}

/** Ways to reach you beside a form to write; thanks once sent. */
function Contact({
  eyebrow,
  title,
  lead,
  ways = [],
  onSend,
  thanks = "Thanks. We'll write back soon.",
  className,
}: Head & {
  ways?: { label: React.ReactNode; value: React.ReactNode; href?: string }[]
  onSend?: (message: { name: string; email: string; message: string }) => void | Promise<void>
  thanks?: React.ReactNode
  className?: string
}) {
  const [sent, setSent] = React.useState(false)
  const ids = React.useId()
  return (
    <Section className={className}>
      <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,22rem),1fr))] gap-12">
        <div className="grid content-start gap-8">
          <SectionHead eyebrow={eyebrow} title={title} lead={lead} align="start" />
          <dl className="grid gap-4">
            {ways.map((w, i) => (
              <div key={i} className="grid gap-0.5">
                <dt className="text-sm text-muted-foreground">{w.label}</dt>
                <dd className="font-medium">
                  {w.href ? (
                    <a href={w.href} className="hover:underline">
                      {w.value}
                    </a>
                  ) : (
                    w.value
                  )}
                </dd>
              </div>
            ))}
          </dl>
        </div>
        {sent ? (
          <p role="status" className="self-center rounded-2xl border bg-card p-8 text-center font-medium">
            {thanks}
          </p>
        ) : (
          <form
            className="grid gap-4 rounded-3xl border bg-card p-[clamp(1.5rem,1rem+2cqi,2rem)]"
            onSubmit={async (e) => {
              e.preventDefault()
              const f = new FormData(e.currentTarget)
              await onSend?.({ name: String(f.get("name") ?? ""), email: String(f.get("email") ?? ""), message: String(f.get("message") ?? "") })
              setSent(true)
            }}
          >
            <div className="grid grid-cols-[repeat(auto-fit,minmax(min(100%,12rem),1fr))] gap-4">
              <div className="grid gap-1.5">
                <Label htmlFor={`${ids}-name`}>Name</Label>
                <Input id={`${ids}-name`} name="name" required autoComplete="name" className="h-11" />
              </div>
              <div className="grid gap-1.5">
                <Label htmlFor={`${ids}-email`}>Email</Label>
                <Input id={`${ids}-email`} name="email" type="email" required autoComplete="email" className="h-11" />
              </div>
            </div>
            <div className="grid gap-1.5">
              <Label htmlFor={`${ids}-message`}>Message</Label>
              <Textarea id={`${ids}-message`} name="message" required rows={5} />
            </div>
            <Button type="submit" className="h-11 rounded-full">
              Send
            </Button>
          </form>
        )}
      </div>
    </Section>
  )
}

export {
  SectionHead,
  Section,
  SiteNav,
  Hero,
  ProductFrame,
  FeatureGrid,
  LogoCloud,
  PricingTiers,
  Testimonials,
  Faq,
  toggleDisclosure,
  Cta,
  Newsletter,
  Banner,
  SiteFooter,
  StatsBand,
  Team,
  BlogCards,
  Contact,
  type NavLink,
  type Feature,
  type Tier,
  type Quote,
  type Person,
  type Post,
}
