# ignore in Updraft

This folder is the `ignore` crate as Tailwind CSS keeps it for Oxide (from ripgrep, by Andrew Gallant, Unlicense or
MIT; see `COPYING`, `LICENSE-MIT` and `UNLICENSE`), as a module of Updraft rather than a crate of its own.

Its code is unchanged except for what being a module takes:

- `crate::` paths became `crate::ignore::`.
- `#![deny(missing_docs)]` was removed: an inner attribute of the crate, which a module of Updraft cannot carry.
- Its doc examples use `updraft::ignore::` for `ignore::`.
- Its integration tests are `tests/ignore_matched_path_or_any_parents.rs` and `tests/ignore_skip_bom.rs`, their
  `.gitignore` fixtures beside them.

Its dependencies are Updraft's, under the `scan` feature.
