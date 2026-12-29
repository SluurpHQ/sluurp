# Browser tests

Sluurp's browser tests, against the real binary on a real SQLite file.

```sh
cargo build
cd e2e
pnpm install
pnpm exec playwright install chromium firefox
pnpm test
```

| | |
|---|---|
| `tests/hot-lab.spec.js` | Every kind of edit swaps in place and keeps the page's state (`hot-lab/`) |
| `tests/server-components.spec.js` | `routes/*.tsx`, `"use server"` and islands |
| `tests/sheet.spec.js`, `tests/sheet-shape.spec.js` | The kit's Spreadsheet over Sync, in two browsers at once |
| `tests/website.spec.js` | The website: Markdown docs, the sidebar, islands in a page |
| `support/server.js` | Starting the binary: `start({ app })` serves a folder, `boot({ files })` an app written by the test |

Each test file starts its own server on a temporary data directory and a port
the OS picks, with a superuser, so a run never touches your own data.

The binary is whichever of `target/release` and `target/debug` was built last,
or `SLUURP_BIN`. `E2E_HOT=1` runs every server with hot reload on, as
development does.
