# updraft

Tailwind CSS v4 in Rust: a list of classes in, the stylesheet Tailwind writes out. No Node, no build step.

```rust
use std::collections::BTreeSet;

let classes: BTreeSet<String> = updraft::scan(r#"<div class="flex gap-2 md:hover:bg-sky-500/50">"#);
let sheet = updraft::generate(&classes);
println!("{}", sheet.css);
```

It understands Tailwind's CSS too: `@theme`, `@utility`, `@custom-variant`, `@variant`, `@apply` and `theme()`.

## Command line

The same options as Tailwind's CLI, so it can stand in for `npx @tailwindcss/cli`:

```bash
updraft -i src/app.css -o dist/app.css --watch --minify
```

| Option | |
|---|---|
| `-i`, `--input` | The input CSS, `-` for stdin. Without one: `@import "tailwindcss";` |
| `-o`, `--output` | Where to write, `-` (the default) for stdout |
| `-w`, `--watch` | Rebuild when the input or a source changes |
| `--poll[=ms]` | How often to look for changes while watching (100 ms) |
| `-m`, `--minify` | Optimize and minify |
| `--optimize` | Optimize without minifying |
| `--cwd` | The working folder |
| `-s`, `--silent` | Errors only |

Classes are found as Tailwind finds them:
- Every file in the input's folder is scanned, apart from what `.gitignore` leaves out and `node_modules`, lock files,
  images and other binaries.
- `@import "tailwindcss" source("../src")` scans another folder instead, and `source(none)` scans none.
- `@source "../lib"`, `@source "../**/*.md"` and `@source not "./legacy"` add and remove paths and patterns.
- `@source inline("…")` adds classes directly.

`--map` (source maps) is not made yet.

## Versions

Updraft's version is the Tailwind version it matches plus its own release: `4.3.3u00`, then `4.3.3u01` for a fix.
Cargo takes three numbers, so it is published as `4.3.300`, `4.3.301`, and so on: Tailwind's patch times 100 plus
Updraft's release.

## Checked against Tailwind's own tests

`cargo test` runs Tailwind's own test cases (from its repository, at a pinned commit: `scripts/tailwind-conformance.mjs`
writes `data/tailwind-conformance.json`) and compares the output declaration by declaration. All 7026 cases pass. Any case that stops matching fails the run,
unless it is listed in `data/tailwind-conformance-gaps.txt`, which is empty now. The report is `target/tailwind-conformance.txt`.

## Benchmark

The same work for both: every candidate of Tailwind's tests to a stylesheet, and the classes in a folder of sources.

    cargo run --release --example bench
    cd bench && npm install && node tailwind.mjs

On one machine (Windows, 16 threads), Tailwind 4.3.3:

| | Updraft | Tailwind |
|---|---|---|
| Generate 6,681 candidates, from scratch | 19 ms | 34 ms |
| The same again | 0.44 ms | 0.18 ms |
| One class more, as after an edit | 3.1 ms | 5.6 ms |
| Scan 240 files (2.4 MB), from scratch | 12 ms, files already read | 73 ms, reading included |
| Scan them again, one file changed | 3.0 ms | |

Both remember each class's rules while running, as a dev server or `--watch` does, so a rebuild works out only the
classes it has not seen. `scan_all` scans files in parallel, one per core, and remembers each file's classes by its
contents, so an unchanged file is not scanned again. Updraft starts again when the theme or custom CSS changes, and `updraft::forget()` starts it again
by hand.

The scan figures are not alike yet: Tailwind's includes reading the files, and this scanner keeps more candidates.

## Licence

MIT, as Tailwind CSS is.
