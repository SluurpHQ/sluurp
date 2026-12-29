#!/usr/bin/env sh
# sluurp on Bun for Linux x86_64, into dist/linux/sluurp: the core addon built in Docker (as build-linux.sh
# builds the Rust-only binary), the admin and Bun around it compiled here for Linux.
#
#   scripts/build-linux-bun.sh
set -eu
cd "$(dirname "$0")/.."
export MSYS_NO_PATHCONV=1
command -v docker >/dev/null 2>&1 || PATH="$PATH:${LOCALAPPDATA:-}/Programs/DockerDesktop/resources/bin:/c/Program Files/Docker/Docker/resources/bin"

git diff --quiet HEAD -- src client ui host vendored Cargo.toml Cargo.lock || echo "note: uncommitted changes to the core are not built"
mkdir -p dist/linux
# (Twist beside it, as build.rs and the addon read it: ../twist.)
{ git archive --format=tar --prefix=sluurp/ HEAD; git -C ../twist archive --format=tar --prefix=twist/ HEAD; git -C ../sluurp-website archive --format=tar --prefix=sluurp-website/ HEAD routes/docs; } | docker run --rm -i \
  -v sluurp-cargo:/usr/local/cargo/registry \
  -v sluurp-target:/target \
  -e CARGO_TARGET_DIR=/target \
  rust:1-bookworm \
  sh -c 'mkdir -p /src && tar xi -C /src && cd /src/sluurp/host/addon && cargo build --release >&2 && cat /target/release/libsluurp_addon.so' \
  > dist/linux/sluurp_addon.so.part
mv dist/linux/sluurp_addon.so.part dist/linux/sluurp_addon.so

# Sluurp's client, built and embedded (before the admin, which uses it).
bun host/packages/pack.ts
bun scripts/embed-client.ts
bun scripts/build-admin.ts
# The Linux addon in the executable for as long as it is compiled; the one there before put back after.
cp host/sluurp.node host/sluurp.node.keep
trap 'mv host/sluurp.node.keep host/sluurp.node' EXIT
cp dist/linux/sluurp_addon.so host/sluurp.node
bun scripts/embed-twist.ts
(cd host && bun build --compile --target=bun-linux-x64 --compile-autoload-tsconfig --compile-autoload-package-json main.ts runtime/script-worker.ts --outfile ../dist/linux/sluurp)
ls -la dist/linux/sluurp
