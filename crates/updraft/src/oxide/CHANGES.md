# Oxide in Updraft

This folder is Tailwind CSS's scanner, Oxide (`crates/oxide` in the Tailwind CSS repository, v4.3.3, MIT; see
`LICENSE`), as a module of Updraft rather than a crate of its own. Updraft's changes to it are listed here, so they
can be carried over, or offered upstream, when Oxide is updated.

## Speed

- **One walk, in parallel, every time.** Upstream walks the folders synchronously on the first scan and in parallel
  after it (`walk_synchronous` and `walk_parallel` in `scanner/mod.rs`). Updraft always walks in parallel and removed
  `walk_synchronous`. On Windows, a walk mostly waits on the file system and on the filters every file-system call
  goes through, and several threads overlap that even on the first scan.
- **A file's modified time from the directory listing.** Upstream asks each file for its metadata again
  (`path.metadata()`) to learn when it changed. Updraft takes the time from the directory entry the walk already
  read (`modified()` in `scanner/mod.rs`), which costs nothing on Windows. Only a symlink is asked directly, since
  the entry's time is the link's own and not its target's.

Measured on MikroSchool's sources: the scan went from 201 ms to 39 ms. The classes found are the same; the 33 CLI
fixtures in `bench/` are byte for byte Tailwind's output.

## Structure

- **A module, not a crate.** `crate::` paths became `crate::oxide::`, and its uses of the `ignore` crate became
  `crate::ignore::` (Tailwind's fork of it, in `src/ignore`). Oxide's dependencies are Updraft's, under the `scan`
  feature.
- **`ClassifyBytes` is a `macro_rules!` macro.** Upstream derives each byte classifier with a procedural macro from
  its `classification-macros` crate. A procedural macro must be a crate of its own, so Updraft has
  `classify_bytes!` in `mod.rs` instead: the same attributes (`#[bytes(…)]`, `#[bytes_range(…)]`, `#[fallback]`)
  and the same output, a 256-entry `TABLE` made at compile time with `From<u8>` and `From<&u8>`. Each
  `#[derive(…, ClassifyBytes)] enum` is wrapped in `crate::oxide::classify_bytes! { … }`.
- **Its tests** are in `tests/oxide_scanner.rs`. The three that need symlinks skip, with a message, where symlinks
  cannot be made (Windows without Developer Mode or Administrator rights); upstream ignored the error and failed
  on the empty result.
