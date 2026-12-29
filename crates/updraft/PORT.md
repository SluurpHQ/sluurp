# Port log: updraft as Tailwind CSS 4.3.3's CLI

Goal: `updraft` writes the same bytes as `@tailwindcss/cli` 4.3.3 for the same input and sources.

## How it is built

- `src/tw/`: Tailwind's compiler ported file by file from `packages/tailwindcss/src` (tag v4.3.3):
  `mod.rs` (index.ts: `parseCss`, `compileAst`, `build`, at-import.ts), `design.rs` (design-system.ts),
  `candidate.rs`, `variants.rs`, `utilities.rs` (incl. `createCssUtility`, legacy utilities), `compile.rs`
  (compileCandidates, sort, property sort), `apply.rs`, `functions.rs` (css-functions.ts), `optimize.rs`
  (optimizeAst + handleNesting), `theme.rs`, `selector.rs` (selector + attribute selector parsers),
  `value.rs`, `utils.rs` (segment, escape, compare, math operators, infer-data-type, …), `property_order.rs`,
  `compat.rs` + `default_theme.rs` (theme() dot paths through the v3 default theme; default_theme.rs is generated
  from compat/default-theme.ts by a script), `sourcemap.rs` (createSourceMap, source-map-js's serializer, the
  magic-string + @jridgewell/remapping step after Lightning CSS).
  `src/css.rs` is css-parser.ts and `toCss`, with source locations and declaration identities (Tailwind's printer
  records positions on shared objects; a clone that keeps the id is that sharing, `fresh_ids` is `cloneAstNode`).
- `cli/`: the `updraft` binary (package `updraft-cli`, a workspace member, built by `cargo build --release --bin
  updraft` in crates/updraft). It holds what the library must not pull into Sluurp: Lightning CSS
  `=1.0.0-alpha.71` (= npm 1.32.0, what @tailwindcss/node 4.3.3 runs; parcel_sourcemap's rkyv broke type inference
  in Sluurp's own code when it was a dependency of the library). `cli/src/optimize.rs` is @tailwindcss/node's
  `optimize()`.
- `src/oxide` and `src/ignore` (feature `scan`): Tailwind's scanner at v4.3.3 and the ignore-file walker under it,
  as modules; their `CHANGES.md` list what Updraft changed.
- The old engine (lib.rs `generate`, `scan`, utilities.rs, variants.rs, more.rs, custom.rs) still serves Sluurp
  and the conformance test; `compile()`/`compile_css()`/`compiler()` use `tw`.

## Measuring (build first: `cargo build --release --bin updraft`)

- `cd bench && node compare.mjs [name] [--diff]`: both CLIs on `bench/fixtures/*` (a `flags` file adds options,
  `MAPFILE` a map file per tool). `node mapdiff.mjs a.css b.css` shows where two inline maps part.
- `node cases.mjs`, `node fuzz.mjs [n] [seed] [classes]`, `node fuzz-css.mjs [n] [seed]` write out/cases.json with
  Tailwind's output (and its optimized and minified forms); `cargo run --release --example cases [-- filter]` compares.
- `node modes.mjs`: stdout, stdin, no input, --cwd, maps to stdout, a missing input.
- `node real.mjs <folders…> [--minify]`: both CLIs on real projects.

## State (2026-10-04)

- Fixtures: 30 of 30 byte for byte (incl. maps inline and to a file, with --minify/--optimize, CRLF + BOM, and the
  official plugins against the real npm packages in bench/plugins: typography (all modifiers and colour themes,
  `className`, `target: legacy`), forms (default, `strategy: "base"`, `strategy: class`), aspect-ratio,
  container-queries).
- Compiler cases: 1000 of 1000 (Tailwind's own test inputs and candidates, all at once, theme() dot paths); fuzzers:
  thousands of random class lists and stylesheets, all byte for byte, optimized and minified forms too.
- Real projects (Sluurp's client, ui, docs, MikroSchool, examples, website, kit, plugins, others): all the same.

## Not done yet

- `@plugin`: the official plugins run as Rust ports (src/tw/plugins) on Tailwind's plugin API and config resolution
  (src/tw/plugin_api.rs, compat.rs); typography's styles.js is generated (scratchpad gen_typography.mjs). Other
  JavaScript plugins and `@config` stop with an error: no JavaScript engine, by decision.
- Error messages: the same conditions, printed plainly rather than in Tailwind's boxed format.
- Watch mode polls; Tailwind uses @parcel/watcher. Rebuilds keep classes seen, as Tailwind's do.
- `@import` of packages resolves `node_modules/<pkg>` with package.json `style`, not the full `exports` map.
- The repository root's Cargo.lock gains `dunce` and `indexmap` under updraft when `cargo check` runs there.
