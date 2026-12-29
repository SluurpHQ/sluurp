import * as React from "react"

import { Button } from "@/components/ui/button"
import { Block } from "@/components/sluurp/auto-layout"
import { Grid } from "@/components/sluurp/flow"
import { Cta, Faq, FeatureGrid, Hero, LogoCloud, PricingTiers, Section, SectionHead, SiteFooter, SiteNav, StatsBand, Testimonials } from "@/components/sluurp/marketing"
import { styleCss, styleVars, type Style } from "@/lib/styles"

// Whole pages from a recipe: which sections, in which order, from the kit's marketing sections and auto layout, in
// any style. A recipe is the plan of a page (a SaaS homepage, a launch, an agency, a school), not its look: the look
// is a Style, so one recipe in eight styles is eight sites. The words are placeholders to replace.
//
//     <Template recipe="saas" style={PRESETS.swiss} />
//     <Styled value={seeded(7)}>…your own page…</Styled>

/** A page in a style: its tokens on this box, its rules scoped to it, so moving the style restyles all inside at once. */
function Styled({ value, className, children }: { value: Style; className?: string; children?: React.ReactNode }) {
  const id = `style-${React.useId().replace(/:/g, "")}`
  return (
    <div data-style={id} className={className} style={styleVarsObject(styleVars(value))}>
      <style>{styleCss(value, id)}</style>
      {children}
    </div>
  )
}

/** `--a: 1; --b: 2` as React's style object. */
const styleVarsObject = (css: string) =>
  Object.fromEntries(
    css
      .split(";")
      .map((part) => part.trim())
      .filter(Boolean)
      .map((part) => {
        const at = part.indexOf(":")
        const name = part.slice(0, at).trim()
        // React takes custom properties as written, the rest in camelCase (font-family → fontFamily).
        return [name.startsWith("--") ? name : name.replace(/-([a-z])/g, (_, c: string) => c.toUpperCase()), part.slice(at + 1).trim()]
      }),
  ) as React.CSSProperties

/** A section rising into place the first time it is seen (unless the reader asks for less motion). */
function Rise({ children }: { children: React.ReactNode }) {
  const box = React.useRef<HTMLDivElement>(null)
  const [seen, setSeen] = React.useState(false)
  React.useEffect(() => {
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) return setSeen(true)
    const watch = new IntersectionObserver(([e]) => e!.isIntersecting && (setSeen(true), watch.disconnect()), { threshold: 0.15 })
    watch.observe(box.current!)
    return () => watch.disconnect()
  }, [])
  return (
    <div ref={box} className="transition-[opacity,translate] duration-600 ease-[cubic-bezier(0.23,1,0.32,1)]" style={{ opacity: seen ? 1 : 0, translate: seen ? "0 0" : "0 24px" }}>
      {children}
    </div>
  )
}

const media = (ratio = "16/10") => (
  <div className="w-full overflow-hidden rounded-2xl border bg-card p-3 shadow-lg" style={{ aspectRatio: ratio }}>
    <div className="grid h-full grid-cols-[1fr_3fr] gap-3">
      <div className="rounded-xl bg-muted" />
      <div className="grid grid-rows-[auto_1fr] gap-3">
        <div className="h-8 rounded-lg bg-muted" />
        <div className="rounded-xl bg-gradient-to-br from-primary/25 to-primary/5" />
      </div>
    </div>
  </div>
)

const nav = (brand: string, links: string[], action: string) => (
  <SiteNav brand={brand} links={links.map((label) => ({ label, href: `#${label.toLowerCase()}` }))} actions={<Button size="sm">{action}</Button>} />
)
const footer = (brand: string, tagline: string) => (
  <SiteFooter
    brand={brand}
    tagline={tagline}
    columns={[
      { title: "Product", links: [{ label: "Features", href: "#features" }, { label: "Pricing", href: "#pricing" }, { label: "Changelog", href: "#changelog" }] },
      { title: "Company", links: [{ label: "About", href: "#about" }, { label: "Careers", href: "#careers" }, { label: "Contact", href: "#contact" }] },
      { title: "Legal", links: [{ label: "Privacy", href: "#privacy" }, { label: "Terms", href: "#terms" }] },
    ]}
    note={`© ${new Date().getFullYear()} ${brand}`}
  />
)
const tile = (title: string, text: string) => (
  <div className="grid h-full content-start gap-2 rounded-2xl border bg-card p-6 shadow-sm">
    <h3 className="font-medium">{title}</h3>
    <p className="text-sm text-muted-foreground">{text}</p>
  </div>
)

export const RECIPES = {
  saas: {
    title: "SaaS homepage",
    sections: () => [
      nav("Acme", ["Product", "Pricing", "Customers", "Docs"], "Start free"),
      <Hero layout="split" badge="New: workflows" title="Automate the busywork" lead="Acme turns the tasks your team repeats every day into workflows that run themselves." actions={[<Button key="a">Start free</Button>, <Button key="b" variant="outline">Book a demo</Button>]} media={media()} />,
      <LogoCloud label="Trusted by teams at" logos={["Northwind", "Contoso", "Fabrikam", "Tailspin", "Litware"]} />,
      <Section>
        <SectionHead eyebrow="Why Acme" title="Everything in one place" lead="Fewer tools, fewer tabs, fewer things that break." />
        <Grid min="14rem">
          <Block span={2} rows={2}>{tile("Workflows", "Chain steps across your tools, with retries and approvals built in.")}</Block>
          <Block>{tile("Secure", "Encrypted at rest and in transit, with audit logs.")}</Block>
          <Block>{tile("Fast", "Runs start in under a second.")}</Block>
          <Block span={2}>{tile("Integrations", "Slack, Sheets, Postgres and forty more.")}</Block>
          <Block>{tile("Shared views", "One link for the whole team.")}</Block>
        </Grid>
      </Section>,
      <FeatureGrid eyebrow="How it works" title="Three steps to start" features={[{ title: "1. Connect", text: "Link the tools you already use." }, { title: "2. Describe", text: "Say what should happen, in plain words." }, { title: "3. Relax", text: "Acme runs it, and tells you when it needs you." }]} />,
      <Testimonials eyebrow="Customers" title="Teams ship more" quotes={[{ quote: "We cut our weekly reporting from a day to ten minutes.", name: "Maya Chen", role: "Ops lead, Northwind" }, { quote: "The first tool our whole team actually likes.", name: "Leo Grant", role: "CTO, Tailspin" }, { quote: "Set up in an afternoon, saved us a hire.", name: "Ana Ruiz", role: "Founder, Litware" }]} />,
      <PricingTiers eyebrow="Pricing" title="Simple plans" tiers={[{ name: "Starter", price: "$0", per: "per month", features: ["3 workflows", "Community support"], cta: { label: "Start free" } }, { name: "Team", price: "$29", per: "per month", featured: true, tag: "Most popular", features: ["Unlimited workflows", "Approvals", "Priority support"], cta: { label: "Try Team" } }, { name: "Enterprise", price: "Talk to us", features: ["SSO", "Audit logs", "A named engineer"], cta: { label: "Contact sales" } }]} />,
      <Faq eyebrow="FAQ" title="Questions" items={[{ question: "Is there a free plan?", answer: "Yes, with three workflows, for as long as you like." }, { question: "Can I cancel any time?", answer: "Yes. Your data stays yours and can be exported." }]} />,
      <Cta title="Ready when you are" lead="Start free, no card needed." actions={<Button variant="secondary">Start free</Button>} />,
      footer("Acme", "Workflows that run themselves."),
    ],
  },
  launch: {
    title: "Product launch",
    sections: () => [
      nav("Lumen", ["Features", "Specs", "Reviews"], "Pre-order"),
      <Hero badge="Shipping in March" title="Light that follows the day" lead="Lumen shifts from cool morning white to warm evening amber, on its own." actions={[<Button key="a">Pre-order</Button>, <Button key="b" variant="ghost">Watch the film</Button>]} media={media("21/9")} />,
      <StatsBand stats={[{ value: "18h", label: "Battery" }, { value: "2,700K", label: "Warmest" }, { value: "6,500K", label: "Coolest" }, { value: "640g", label: "Weight" }]} />,
      <FeatureGrid eyebrow="Features" title="Designed to disappear" columns={2} features={[{ title: "Circadian", text: "Follows the sun where you are." }, { title: "Quiet", text: "No fan, no hum, no blinking lights." }, { title: "Portable", text: "Carry it from desk to bedside." }, { title: "Lasting", text: "A five-year warranty, repairable parts." }]} />,
      <Testimonials quotes={[{ quote: "The best lamp I have used, and I have reviewed hundreds.", name: "Sam Okafor", role: "Editor, Gearbox" }]} />,
      <Cta title="Be among the first" lead="Pre-orders ship in March." actions={<Button variant="secondary">Pre-order</Button>} />,
      footer("Lumen", "Light that follows the day."),
    ],
  },
  agency: {
    title: "Agency",
    sections: () => [
      nav("Field & Co", ["Work", "Services", "Studio", "Contact"], "Start a project"),
      <Hero title="We make brands people remember" lead="A small studio for identity, websites and campaigns." actions={<Button>See our work</Button>} glow={false} />,
      <Section>
        <SectionHead eyebrow="Selected work" title="Recent projects" align="start" />
        <Grid min="16rem">
          {["Harbor rebrand", "Kiln website", "Orchard campaign", "Atlas app"].map((name, i) => (
            <Block key={name} span={i === 0 ? 2 : 1}>
              <div className="grid gap-3">
                {media(i === 0 ? "16/9" : "4/3")}
                <p className="font-medium">{name}</p>
              </div>
            </Block>
          ))}
        </Grid>
      </Section>,
      <FeatureGrid eyebrow="Services" title="What we do" features={[{ title: "Identity", text: "Names, logos and the system around them." }, { title: "Websites", text: "Fast, accessible, easy to edit." }, { title: "Campaigns", text: "Launches that people talk about." }]} />,
      <Testimonials quotes={[{ quote: "They understood us better than we did.", name: "Ines Moreau", role: "Founder, Kiln" }]} />,
      <Cta title="Have a project in mind?" lead="Tell us about it; we reply within a day." actions={<Button variant="secondary">Start a project</Button>} />,
      footer("Field & Co", "Brands people remember."),
    ],
  },
  school: {
    title: "School",
    sections: () => [
      nav("Springfield School", ["About", "Learning", "Admissions", "News"], "Visit us"),
      <Hero layout="split" badge="Open day: 14 March" title="Where curiosity grows" lead="A school for ages 4 to 18, with small classes and teachers who know every child." actions={[<Button key="a">Book a visit</Button>, <Button key="b" variant="outline">Admissions</Button>]} media={media("4/3")} />,
      <StatsBand stats={[{ value: "18", label: "Pupils to a class" }, { value: "42", label: "Clubs" }, { value: "96%", label: "Go on to university" }, { value: "1902", label: "Founded" }]} />,
      <FeatureGrid eyebrow="Learning" title="Every child, their way" features={[{ title: "Early years", text: "Learning through play, outdoors every day." }, { title: "Primary", text: "Reading, numbers and the world around them." }, { title: "Secondary", text: "Sciences, arts and languages, and help choosing what's next." }]} />,
      <Testimonials eyebrow="Parents" title="In their words" quotes={[{ quote: "Our daughter runs to school in the morning.", name: "Priya Shah", role: "Parent" }, { quote: "The teachers notice everything, and tell us.", name: "Tom Becker", role: "Parent" }]} />,
      <Faq eyebrow="Admissions" title="Good to know" items={[{ question: "When can we apply?", answer: "All year; places for September are offered from January." }, { question: "Is there a bus?", answer: "Yes, three routes, morning and afternoon." }]} />,
      <Cta title="Come and see us" lead="Visits every Tuesday and Thursday morning." actions={<Button variant="secondary">Book a visit</Button>} />,
      footer("Springfield School", "Where curiosity grows."),
    ],
  },
} satisfies Record<string, { title: string; sections: () => React.ReactNode[] }>

export type RecipeName = keyof typeof RECIPES

/** A whole page from a recipe, in a style; its sections rising into place when the style moves. */
function Template({ recipe, style, className }: { recipe: RecipeName; style: Style; className?: string }) {
  return (
    <Styled value={style} className={className}>
      {RECIPES[recipe].sections().map((section, i) => (style.motion ? <Rise key={i}>{section}</Rise> : <React.Fragment key={i}>{section}</React.Fragment>))}
    </Styled>
  )
}

export { Styled, Template }
