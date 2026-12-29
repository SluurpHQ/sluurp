# Tailwind conformance

**100% — 6690 of 6690 candidates** from Tailwind's own tests (`utilities.test.ts`, `variants.test.ts`, tailwindcss at `fa81d697`). It started at 52.8%.

## How it works

- `scripts/tailwind-conformance.mjs` downloads the two test files at the pinned commit. It writes every `run([...])` case to `data/tailwind-conformance.json`: the candidates, the input CSS and the expected CSS, with the source commit and the MIT note.
- `src/tailwind/conformance.rs` (part of `cargo test --lib tailwind`) generates each case with our engine and compares the candidates one by one, selector by selector. Before comparing, it resolves values:
  - `var()`s are substituted, using `@property` initial values from either side.
  - Simple `calc()`/`clamp()` expressions are worked out.
  - Colours are compared as sRGB, within a few steps.
  - Logical shorthands, positions, quotes, `odd`/`2n+1`, s/ms and rad/deg are all treated as the same value.
- `data/tailwind-conformance-gaps.txt` lists known gaps, and it is now empty: any failure fails the test.
- `TAILWIND_CONFORMANCE_UPDATE=1` rewrites the list. The report goes to `target/tailwind-conformance.txt`.
- Two kinds of case are not expected to match. Both are artefacts of Tailwind's test setup, which runs without a default theme:
  - a candidate Tailwind leaves empty in a run without a theme, when another run of the tests does make it;
  - a variant naming a default breakpoint that the test's own theme lacks.

## Core and Sluurp's theme

The engine's built-ins are Tailwind's core. Where Sluurp differs, it says so the way an app would, in `custom::SLUURP`. That file is read before the app's CSS, so an app can override it, and every served sheet uses it (`generate_from`, `serve`, `admin`). It declares:
- `@custom-variant dark`: dark chosen on the root with `data-theme`, or the system's dark unless light was chosen.
- `@theme inline` with the radius scale tied to `--radius` (`rounded-sm` = `calc(var(--radius) - 4px)` and so on) and 150ms transitions.

## Behaviour changes worth a look in the kit

- **Bare `ring`** is 1px in `currentcolor`. It was 3px `var(--ring)`.
- **`outline-none`** is now `outline-style: none`. The forced-colours fallback is `outline-hidden`.
- **Bare `rounded`** is Tailwind's 0.25rem, so about 30 small chips (code, badges) go from roughly 8px to 4px corners. `rounded-md` would keep the old look.
- **`bg-radial`** defaults to an ellipse.
- **`order-first`/`order-last`** are ±9999.
- **`group-*`** no longer adds specificity, and **`open:`** no longer matches `data-state="open"`.

## Re-running

Run `node scripts/tailwind-conformance.mjs` to refresh the data (bump `COMMIT` to follow Tailwind), then:

```bash
cargo test --lib tailwind
```
