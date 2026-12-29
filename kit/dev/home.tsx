// The gallery's front page, and the landing for agency.sluurp.org: a web design studio showing its work. Each site
// is a print on the table — its desktop screenshot in a white frame, its phone screenshot laid over a corner, taped
// down at a slight tilt — that straightens and lifts when pointed at. Only the title moves: its letters drop in, one
// after another, fast (the kit's timeline); nothing moves for those who ask for less motion.
// Screenshots: ../../../sluurp-demosites/shots (refresh with designer-eye's harness/siteshots.mjs).
import { useEffect, useRef } from "react"
import { Block } from "@/components/sluurp/auto-layout"
import { Grid } from "@/components/sluurp/flow"
import { RECIPES } from "@/components/sluurp/recipes"
import { timeline } from "@/lib/tween"
import "../../../sluurp-demosites/node_modules/@fontsource-variable/bricolage-grotesque"
import "../../../sluurp-demosites/node_modules/@fontsource/instrument-serif"
import "../../../sluurp-demosites/node_modules/@fontsource/instrument-serif/400-italic.css"
import "../../../sluurp-demosites/node_modules/@fontsource-variable/caveat"
import bakeryD from "../../../sluurp-demosites/shots/bakery-desktop.webp"
import bakeryP from "../../../sluurp-demosites/shots/bakery-phone.webp"
import studioD from "../../../sluurp-demosites/shots/studio-desktop.webp"
import studioP from "../../../sluurp-demosites/shots/studio-phone.webp"
import farmD from "../../../sluurp-demosites/shots/farm-desktop.webp"
import farmP from "../../../sluurp-demosites/shots/farm-phone.webp"
import kgD from "../../../sluurp-demosites/shots/kindergarten-desktop.webp"
import kgP from "../../../sluurp-demosites/shots/kindergarten-phone.webp"
import bankD from "../../../sluurp-demosites/shots/bank-desktop.webp"
import bankP from "../../../sluurp-demosites/shots/bank-phone.webp"
import artistD from "../../../sluurp-demosites/shots/artist-desktop.webp"
import artistP from "../../../sluurp-demosites/shots/artist-phone.webp"
import designerD from "../../../sluurp-demosites/shots/designer-desktop.webp"
import designerP from "../../../sluurp-demosites/shots/designer-phone.webp"

type Work = { id: string; name: string; what: string; faces: string; desktop: string; phone: string; tilt: number; span?: number }
const WORK: Work[] = [
  { id: "bakery", name: "Crumb & Co", what: "a bakery on Rue Haute, Brussels", faces: "Young Serif · Figtree · Caveat", desktop: bakeryD, phone: bakeryP, tilt: -0.9, span: 2 },
  { id: "studio", name: "Kessler Moro", what: "architects, Zürich", faces: "Instrument Serif · Instrument Sans", desktop: studioD, phone: studioP, tilt: 1.4 },
  { id: "farm", name: "De Linde", what: "an organic farm and its shop", faces: "Young Serif · Karla · Caveat", desktop: farmD, phone: farmP, tilt: -0.8 },
  { id: "kindergarten", name: "Little Acorns", what: "a small kindergarten", faces: "Fredoka · Nunito", desktop: kgD, phone: kgP, tilt: 0.9, span: 2 },
  { id: "bank", name: "Kade", what: "a bank in an app", faces: "Bricolage Grotesque · Geist", desktop: bankD, phone: bankP, tilt: -0.8, span: 2 },
  { id: "artist", name: "Mara Veil", what: "a record and a tour", faces: "Bricolage Grotesque · DM Sans", desktop: artistD, phone: artistP, tilt: 1.1 },
  { id: "designer", name: "Henrike Vos", what: "industrial design, Cologne", faces: "Inter Tight · JetBrains Mono", desktop: designerD, phone: designerP, tilt: -0.6, span: 3 },
]

/** How each print settles, in turn: the slight angle it comes in at (degrees) — a little different for each. */

const display = "font-['Bricolage_Grotesque_Variable']"
const serif = "font-['Instrument_Serif'] italic"
const hand = "font-['Caveat_Variable']"

/** One site as a print on the table: desktop in a white frame, the phone over its corner, a strip of tape. */
function Print({ w }: { w: Work }) {
  return (
    <a href={`/?showcase&site=${w.id}`} className="group block outline-none" style={{ ["--tilt" as string]: `${w.tilt}deg` }}>
      <figure className="relative m-0 grid gap-4">
        <div className="relative rotate-[var(--tilt)] bg-white p-2.5 pb-3 shadow-[0_1px_2px_rgb(40_30_20/.12),0_12px_28px_-10px_rgb(40_30_20/.35)] transition-[rotate,translate,box-shadow] duration-500 ease-out group-hover:-translate-y-1.5 group-hover:rotate-0 group-hover:shadow-[0_2px_4px_rgb(40_30_20/.12),0_26px_50px_-16px_rgb(40_30_20/.45)] group-focus-visible:rotate-0 group-focus-visible:outline-2 group-focus-visible:outline-offset-4 group-focus-visible:outline-[#1f1a14]">
          {/* Tape across the top edge. */}
          <span aria-hidden="true" className="absolute -top-3 left-1/2 h-6 w-24 -translate-x-1/2 -rotate-3 bg-[#efe3c4]/80 shadow-sm mix-blend-multiply" />
          <img src={w.desktop} alt={`${w.name}: the opening of its site on a desktop screen`} loading="lazy" className="block aspect-[16/10] w-full object-cover object-top" />
          {/* The phone, over the bottom corner. */}
          <img src={w.phone} alt={`${w.name} on a phone`} loading="lazy" className="absolute right-3 -bottom-6 aspect-[390/844] w-[19%] min-w-16 rotate-[4deg] rounded-[14px] border-[3px] border-[#1f1a14] object-cover object-top shadow-[0_14px_28px_-10px_rgb(20_15_10/.55)] transition-transform duration-500 ease-out group-hover:rotate-[2deg]" />
        </div>
        {/* Clear of the phone, which hangs 1.5rem below the print. */}
        <figcaption className="grid gap-0.5 pr-[22%] pt-7">
          <span className={`${hand} text-2xl leading-tight text-[#1f1a14]`}>{w.name} — {w.what}</span>
          <span className="text-xs tracking-wide text-[#6b5f50]">{w.faces}</span>
        </figcaption>
      </figure>
    </a>
  )
}

export function Home() {
  const headline = useRef<HTMLHeadingElement>(null)
  useEffect(() => {
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) return
    // Only the title moves, once: its letters drop into place one after another, quickly.
    const letters = headline.current?.querySelectorAll("[data-letter]")
    if (letters?.length) timeline().from(letters, { y: -32, opacity: 0 }, { duration: 0.3, stagger: 0.022, ease: "power3.out" })
  }, [])
  // Words kept whole on a line; each letter its own span.
  const say = (text: string) => text.split(" ").map((w, i) => (
    <span key={i} className="inline-block whitespace-nowrap">
      {[...w].map((c, j) => <span key={j} data-letter className="inline-block">{c}</span>)}&nbsp;
    </span>
  ))
  return (
    <div className="min-h-svh overflow-x-clip bg-[#f4f0e8] text-[#1f1a14] [background-image:radial-gradient(rgb(31_26_20/.05)_1px,transparent_1px)] [background-size:22px_22px]">
      <header className="px-[clamp(1rem,0.5rem+2vw,2.5rem)]">
        <nav className="mx-auto flex max-w-7xl flex-wrap items-center justify-between gap-4 py-6">
          <a href="/" className={`${display} min-h-11 content-center text-xl font-bold tracking-tight`}>sluurp<span className="text-[#d9481f]">.</span>agency</a>
          <div className="flex flex-wrap items-center gap-x-6 gap-y-2 text-sm">
            <a href="#work" className="inline-flex min-h-11 items-center hover:underline">Work</a>
            <a href="#approach" className="inline-flex min-h-11 items-center hover:underline">Approach</a>
            <a href="mailto:hello@agency.sluurp.org" className="inline-flex min-h-11 items-center rounded-[6px] bg-[#1f1a14] px-4 font-medium text-[#f4f0e8] shadow-[inset_0_1px_0_rgb(255_255_255/.15),0_2px_0_#000] transition-transform active:translate-y-px">Start a project</a>
          </div>
        </nav>
      </header>

      <main className="px-[clamp(1rem,0.5rem+2vw,2.5rem)]">
        <section className="@container mx-auto max-w-7xl py-[clamp(4rem,3rem+4vw,7rem)]">
          <div className="grid items-center gap-x-16 gap-y-12 @[60rem]:grid-cols-[minmax(0,1.15fr)_minmax(0,1fr)]">
          <div className="grid gap-10">
          <p className={`${hand} text-2xl text-[#d9481f]`}>a small studio for websites</p>
          <h1 ref={headline} className={`select-none ${display} max-w-[16ch] text-[clamp(2.75rem,1.5rem+6vw,7rem)] leading-[0.95] font-extrabold tracking-[-0.035em] text-balance`}>
            {say("Websites with a")}<span className={`${serif} font-normal tracking-normal`}>{say("sense of place.")}</span>
          </h1>
          <p className="max-w-[52ch] text-lg/8 text-[#4a4036]">
            Bakeries, farms, architects, a kindergarten, a bank. Each site starts from the people who will use it — what they need in the first five seconds — and is built on one kit that lays itself out on any screen, from a phone to a foldable to an ultrawide.
          </p>
          <div className="flex flex-wrap items-center gap-x-6 gap-y-3">
            <a href="#work" className="inline-flex min-h-11 items-center rounded-[6px] bg-[#1f1a14] px-5 font-medium text-[#f4f0e8] shadow-[inset_0_1px_0_rgb(255_255_255/.15),0_2px_0_#000] transition-transform active:translate-y-px">See the work</a>
            <a href="mailto:hello@agency.sluurp.org" className="inline-flex min-h-11 items-center font-medium underline decoration-[#1f1a14]/30 underline-offset-4 hover:decoration-[#1f1a14]">Start a project</a>
          </div>
          </div>
          <div aria-hidden="true" className="hidden @[60rem]:block">
            <div className="relative rotate-[2.2deg] bg-white p-2.5 pb-3 shadow-[0_1px_2px_rgb(40_30_20/.12),0_18px_40px_-12px_rgb(40_30_20/.4)]">
              <span className="absolute -top-3 left-1/2 h-6 w-24 -translate-x-1/2 -rotate-3 bg-[#efe3c4]/80 shadow-sm mix-blend-multiply" />
              <img src={bakeryD} alt="" className="block aspect-[16/10] w-full object-cover object-top" />
              <img src={bakeryP} alt="" className="absolute right-3 -bottom-6 aspect-[390/844] w-[19%] rotate-[4deg] rounded-[14px] border-[3px] border-[#1f1a14] object-cover object-top shadow-[0_14px_28px_-10px_rgb(20_15_10/.55)]" />
            </div>
          </div>
          </div>
        </section>

        <section id="work" className="mx-auto grid max-w-7xl gap-10 py-[clamp(4rem,3rem+4vw,7rem)]">
          <div className="flex flex-wrap items-baseline justify-between gap-4 border-t border-[#1f1a14]/15 pt-6">
            <h2 className={`${display} text-sm font-semibold tracking-[0.18em] uppercase`}>Selected work</h2>
          </div>
          <div>
            <Grid min="20rem" gap="4.5rem">
              {WORK.map((w) => (
                <Block key={w.id} span={w.span}>
                  <Print w={w} />
                </Block>
              ))}
            </Grid>
          </div>
        </section>

        <section id="approach" className="mx-auto grid max-w-7xl gap-10 border-t border-[#1f1a14]/15 py-[clamp(4rem,3rem+4vw,7rem)]">
          <h2 className={`${display} max-w-[22ch] text-[clamp(2rem,1.4rem+2.5vw,3.25rem)] leading-[1.05] font-bold tracking-[-0.02em]`}>
            How we work, <span className={`${serif} font-normal`}>in three steps</span>
          </h2>
          <Grid min="16rem" gap="2.5rem">
            {[
              ["01", "Know the place", "Who it's for, what they must find in five seconds — hours, prices, how to book — and how it should feel."],
              ["02", "Build on the kit", "Auto layout instead of breakpoints: every block says what it needs, and the page works out the rest."],
              ["03", "Measure, then look", "Spacing, rhythm, alignment and contrast measured at every size, then judged by eye, before anything ships."],
            ].map(([n, t, d]) => (
              <Block key={n}>
                <div className="grid gap-3">
                  <span className={`${serif} text-4xl text-[#d9481f]`}>{n}</span>
                  <h3 className={`${display} text-xl font-semibold`}>{t}</h3>
                  <p className="max-w-[38ch] text-[#4a4036]">{d}</p>
                </div>
              </Block>
            ))}
          </Grid>
          {/* Its label on top, and the starting points, all of a kind, an even grid: two by two, four in a row where they fit. */}
          <div className="grid gap-2 pt-4">
            <span className="text-sm text-[#6b5f50]">Starting points</span>
            <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
              {Object.entries(RECIPES).map(([id, r]) => (
                <a key={id} href={`/?render&recipe=${id}&preset=minimal`} className="inline-flex min-h-11 items-center justify-center rounded-[6px] border border-[#1f1a14]/20 bg-white/60 px-4 text-center text-sm transition-colors hover:bg-white">{r.title}</a>
              ))}
            </div>
          </div>
        </section>
      </main>

      <footer className="px-[clamp(1rem,0.5rem+2vw,2.5rem)]">
        <div className="mx-auto flex max-w-7xl flex-wrap items-center justify-between gap-4 border-t border-[#1f1a14]/15 py-8 text-sm text-[#6b5f50]">
          <a href="mailto:hello@agency.sluurp.org" className={`${display} text-lg font-semibold text-[#1f1a14] hover:underline`}>hello@agency.sluurp.org</a>
          <div className="flex flex-wrap items-center gap-x-6 gap-y-2">
            <a href="https://sluurp.org" className="inline-flex min-h-11 items-center gap-2 rounded-[6px] border border-[#1f1a14]/15 bg-white/60 px-3 text-[#1f1a14] transition-colors hover:bg-white">
              Powered by <span className={`${display} font-bold tracking-tight`}>Sluurp</span>
            </a>
          </div>
        </div>
      </footer>
    </div>
  )
}
