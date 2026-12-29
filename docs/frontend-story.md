# Is Sluurp's frontend story new?

A question asked a while ago and owed: is the way Sluurp builds frontends
genuinely novel — "is it genius?" — or a good arrangement of known parts?

**Short answer: no single part is new; the arrangement is unusual, and the
arrangement is where the value is.** The honest pitch is "everything an app
needs from the browser side, already agreeing with the server, with nothing
to build", not "a new way to build UIs".

## What it actually is

- **No build step.** The server compiles `.tsx` with oxc as it is asked for
  it, serves an import map it owns, and vendors third-party code byte-exact
  with hashes (`sluurp add`, `vendor/`, `vendored/`). Deploying is copying
  files, or `sluurp compile` into one binary (or a desktop window).
- **Fine-grained reactivity over real DOM.** `@sluurp/twist/signals` (≈250 lines)
  and a JSX runtime (≈300) that renders once and updates only what reads a
  signal. A component is a function that runs once.
- **A kit** — a familiar look and behaviour, without React — and the core
  screens built on it: pages/wiki, feeds, chat, billing, translations.
- **The server's model reaches the browser unchanged.** The same rule
  language guards REST, realtime and field visibility; the client library
  speaks it; live records are filtered per subscriber by those rules.
- **Things apps usually bolt on are built in**: end-to-end encryption keyed
  per conversation, translation of the running app in place (by people
  who are not developers, with sessions and live cursors), islands and
  live views, hot reload that keeps component state.

## Where each part comes from

| Part | Prior art |
|---|---|
| No build, import maps, vendored ESM | Rails 7 importmap-rails, Deno, the "buildless" movement |
| Signals over real DOM, components run once | SolidJS (and Preact Signals, S.js before them) |
| Islands / server-driven live views | Astro and Fresh; Phoenix LiveView, Livewire, Hotwire |
| One binary, admin UI, rules as filters | PocketBase (closest relative overall) |
| Realtime filtered by the same rules | Firebase/Supabase row-level security |
| Kit | React component kits, Radix |

## What is genuinely unusual

1. **The seams are gone.** Elsewhere these parts come from different
   projects that meet at a JSON boundary. Here the translation bar knows
   the rule engine, the chat's encryption knows the file store, the page
   editor's tables are collections with the page's rules. That is rare, and
   it is why features like "translate this app while it runs" or "a page's
   table is a real collection" are cheap here and expensive anywhere else.
2. **Buildless + typed + single binary** together. Deno comes closest, but
   it is a runtime, not an application server with a data model.
3. **Non-developers change the running app** — words (translations), data
   shapes (pages' tables) — through the same machinery developers use.

## What it costs — be clear-eyed

- **Solid without Solid's compiler.** Solid's compiler wraps reactive reads
  for you; here the author writes `() =>` by hand. Forget one and a value
  is frozen; add one in the wrong place and a block rebuilds itself. Several
  bugs this week were exactly that (a sheet rebuilding on every change, a
  dashboard redrawing thousands of times on a flood of events).
- **No ecosystem.** React components do not run here; everything the kit
  lacks must be written or ported.
- **No bundling means many requests** and no tree-shaking. HTTP/2 and
  caching make it fine for a school's app; it would not be for a large
  public site's first paint.
- **Type checking is out of band** (`tsc --noEmit`): the server compiles
  what it is given, errors and all.
- **SEO/SSR is partial** (islands and live views, not full server
  rendering of the component tree).

## Verdict

Not genius in the sense of a new idea — each primitive has a well-known
ancestor, and the reactive core deliberately re-implements a known design.
It is *good judgement at integration*: PocketBase's "one binary", Solid's
model, Rails' "no build", and a set of features (e2e, live translation,
pages) that only make sense once those are fused. The defensible claim is
that a small team can ship a real, private, multilingual app with no
toolchain at all. The biggest risk to that claim is the hand-written
reactivity; a small compile step inside the server (oxc already runs
there) that wraps reactive JSX expressions automatically would remove the
largest class of bugs without adding a build step for anybody.

## Update (2026-09-23)

The suggestion above is prototyped: `// @sluurp reactive` at the top of a
`.tsx` has the server wrap its dynamic JSX in arrows before compiling it
(`src/autowrap.rs`), leaving handlers, refs, components and their props as
written. A real app's account settings dropped its fifteen hand-written
arrows and still follows a change of language live. Opt-in, per file, until
it has been lived with.

## Update (after Solid 2.0 RC)

Solid 2.0 made data loading part of the reactive graph, and so has Sluurp:
a `computed` may return a promise. The last answer keeps showing while a
new one loads, and kit `Loading` replaces hand-written loading flags.

Sluurp also has split effects (`effect(compute, apply)`), `optimistic`,
and `flush()`.

Solid's compiler now runs on oxc in Rust, like ours. But turning on
automatic wrapping for every file of a real app broke most of it,
because code written for expressions that run once changes meaning when
they are wrapped. So wrapping stays opt-in per file, with
`SLUURP_REACTIVE=all` for trying it out.

## Update (2026-10-02): reactive by default

Wrapping is now on for every file (`src/reactive_jsx.rs`, after the JSX
transform; `// @sluurp static` opts a file out). What broke it before was
fixed where it lived, not worked around:

- Components are built untracked, as Solid's are, so a wrapped expression
  that builds one doesn't build it again on every signal it read.
- Components are JSX (`<Button>`, not `Button({…})`), so every one goes
  through that path. About 1,000 calls were converted by a codemod.
- A component's dynamic props are getters kept in a memo, and its JSX
  children are getters, built when read. Destructured props are read as
  props, as Vue 3.5 compiles them, so a component written the natural way
  follows its props.
- Calls to `sluurp/ui` and `@sluurp/twist/signals` (`each`, `fresh`,
  `computed`) aren't wrapped: what they return is already followed.
- `Show`, `For`, `Switch`/`Match` cover what plain wrapping can't: content
  that holds what somebody is doing, built only when the answer flips.

About 900 hand-written arrows were removed by a second codemod, only where
the compiler writes back exactly the same arrow.
