# sqlite-vector, compiled into Sluurp

[sqliteai/sqlite-vector](https://github.com/sqliteai/sqlite-vector), Apache-2.0 (see `LICENSE.md`), at commit `0c2223ada9dce1fa33248c8835a15f51d9a0f655`.

- `src/` and `fp16/` are the library's own, compiled by `build.rs` and registered on every connection (`src/semantic.rs`). Each SIMD kernel is built with its own flags, and the library picks one at run time.
- `sqlite/` holds the headers of the SQLite that rusqlite bundles (libsqlite3-sys 0.38.2). Keep them in step when rusqlite moves.
- One local change, in `src/distance-cpu.c`: `<intrin.h>` in place of `<cpuid.h>` under MSVC, which has no `<cpuid.h>`.
