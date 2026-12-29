#!/usr/bin/env sh
# A Linux x86_64 release binary, built in Docker, into dist/linux/sluurp.
#
#   scripts/build-linux.sh
#
# What is committed is built, not the working tree: the source is streamed
# into the container rather than mounted, because a build reading a Windows
# drive through Docker's file sharing is several times slower than one on
# the container's own disk. Built on Debian 12 (glibc 2.36), so it runs on
# any Linux as new or newer. Cargo's downloads and the compiled
# dependencies live in two Docker volumes: a second build only compiles
# Sluurp itself.
set -eu
cd "$(dirname "$0")/.."

# Git Bash on Windows rewrites paths in arguments; Docker wants them as-is.
export MSYS_NO_PATHCONV=1
command -v docker >/dev/null 2>&1 || PATH="$PATH:${LOCALAPPDATA:-}/Programs/DockerDesktop/resources/bin:/c/Program Files/Docker/Docker/resources/bin"

git diff --quiet HEAD -- src client ui vendored Cargo.toml Cargo.lock || echo "note: uncommitted changes are not built"
mkdir -p dist/linux
# (Twist beside it, as build.rs reads it: ../twist.)
{ git archive --format=tar --prefix=sluurp/ HEAD; git -C ../twist archive --format=tar --prefix=twist/ HEAD; } | docker run --rm -i \
  -v sluurp-cargo:/usr/local/cargo/registry \
  -v sluurp-target:/target \
  -e CARGO_TARGET_DIR=/target \
  rust:1-bookworm \
  sh -c 'mkdir -p /src && tar xi -C /src && cd /src/sluurp && cargo build --release >&2 && cat /target/release/sluurp' \
  > dist/linux/sluurp.part
mv dist/linux/sluurp.part dist/linux/sluurp
chmod +x dist/linux/sluurp
ls -la dist/linux/sluurp

# What the binary is made of, and anything in it twice (see size-report.py).
python3 scripts/size-report.py dist/linux/sluurp > /dev/null 2>&1 || python scripts/size-report.py dist/linux/sluurp > /dev/null 2>&1 || true
echo "size report: dist/linux/size-report.md"
