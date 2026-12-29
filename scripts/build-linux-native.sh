#!/usr/bin/env sh
# A Linux x86_64 release binary, built on this machine (Linux or WSL), into
# dist/linux/sluurp: scripts/build-linux.sh without Docker.
#
#   scripts/build-linux-native.sh
#
# What is committed is built, not the working tree: HEAD is unpacked into a
# folder of its own and built there, sharing this checkout's target/ so the
# dependencies are not compiled again. The binary needs the glibc it was
# built against or newer on the server; the version is said at the end.
set -eu
cd "$(dirname "$0")/.."
root=$(pwd)
git diff --quiet HEAD -- src client ui vendored Cargo.toml Cargo.lock || echo "note: uncommitted changes are not built"
src=$(mktemp -d)
trap 'rm -rf "$src"' EXIT
git archive --format=tar HEAD | tar x -C "$src"
# Into the folder Cargo builds in here (shared by every crate under sluurp-all), from the copy outside it.
target=$(cargo metadata --format-version 1 --no-deps | node -pe "JSON.parse(require('fs').readFileSync(0)).target_directory")
(cd "$src" && CARGO_TARGET_DIR="$target" cargo build --release)
mkdir -p dist/linux
cp "$target/release/sluurp" dist/linux/sluurp.part
mv dist/linux/sluurp.part dist/linux/sluurp
chmod +x dist/linux/sluurp
echo "dist/linux/sluurp, built at $(git rev-parse --short HEAD); needs glibc $(ldd --version | head -1 | awk '{print $NF}') or newer"
