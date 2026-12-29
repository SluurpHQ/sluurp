---
title: Development
description: Build Sluurp from source, run it while you change it, and test it.
section: Development
order: 1
---

# Development

<p class="lead">Working on Sluurp itself: Rust builds the binary, Node runs the browser tests, and this website is a Sluurp app you can serve with your build.</p>

## Prerequisites

| What | Why |
|---|---|
| [Rust](https://rustup.rs), stable | the server; edition 2024 |
| a C compiler | SQLite, libgit2 and QuickJS are built from source: Xcode's command line tools on macOS, `build-essential` on Linux, Visual Studio's C++ build tools on Windows |
| `pkg-config` and `libssl-dev` (Linux only) | libgit2 links the system's OpenSSL |
| [Node](https://nodejs.org) 22+ and [pnpm](https://pnpm.io) | browser and client unit tests only; nothing from Node ships in the binary |

```sh title="Terminal"
git clone https://github.com/SluurpHQ/sluurp
cd sluurp
cargo build
```

The first build compiles the C libraries and takes a few minutes; incremental builds take seconds.

## Running in development

```sh title="Terminal"
cargo run -- superuser you@example.com a-long-password
cargo run -- serve --public website
```

`serve` hot-reloads by default:

- saving a `.tsx`, `.ts`, `.js` or `.css` file swaps the module in place on open pages;
- saving a Markdown page, layout or server route re-renders the page.

Rust changes need a rebuild and restart. On Windows a running `sluurp.exe` can't be overwritten, so [`scripts/dev-server.mjs`](https://github.com/SluurpHQ/sluurp/blob/main/scripts/dev-server.mjs) (`node scripts/dev-server.mjs PORT --public DIR`) builds once and runs a copy, leaving `cargo build` free.

Errors show in the dev overlay with the source line and a link to open it in your editor; non-fatal ones are counted in a corner badge.

## Tests

```sh title="Terminal"
# Server unit tests, plus integration tests in tests/it against a real server and database
cargo test

# Client unit tests (e.g. the chart language)
node --test tests/client/*.test.ts

# Browser tests, against the binary and a real database
cd e2e
pnpm install
pnpm exec playwright install chromium
pnpm test
```

`pnpm run smoke` in [`e2e/`](https://github.com/SluurpHQ/sluurp/tree/main/e2e) runs a quick subset. CI runs everything on Linux and Windows, plus `cargo fmt --check` and `cargo clippy -- -D warnings`.

## Benchmarks

```sh title="Terminal"
cargo run --release -- bench
```

Benchmarks the storage layer (create, read, list, update, delete, `asOf`) with one and many concurrent callers, against the same operations on bare SQLite, and prints an overall score. `--json` prints raw numbers and `--out FILE` saves them; that's where the table in [Why SQLite](/docs/why-sqlite) comes from. Always benchmark a release build; debug numbers are meaningless.

## A release

Pushing a tag like `v0.2.0` runs [`.github/workflows/release.yml`](https://github.com/SluurpHQ/sluurp/blob/main/.github/workflows/release.yml), which builds for Linux (x64, arm64), macOS (Intel, Apple silicon) and Windows and attaches the binaries with checksums to a GitHub release. [`install.sh`](https://github.com/SluurpHQ/sluurp/blob/main/install.sh) and [`install.ps1`](https://github.com/SluurpHQ/sluurp/blob/main/install.ps1) install the latest one.
