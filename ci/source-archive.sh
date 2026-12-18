#!/usr/bin/env bash
# Makes TaperBench's complete source for a release: the repository (without
# .git) plus the source of every crate in Cargo.lock and in the test
# plugin's Cargo.lock (`cargo vendor`), with a .cargo/config.toml that
# builds from it. Then checks the archive is complete: unpacked into an
# empty folder, with an empty Cargo home and no network, Cargo must resolve
# the whole workspace and build `taper`.
#
#   ci/source-archive.sh VERSION OUT_DIR
#
# Writes OUT_DIR/taperbench-VERSION-source.tar.xz. Run from the repository.
set -euo pipefail
ver="$1"
out="$(cd "$2" && pwd)"
name="taperbench-$ver"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

# A clean copy of the tracked files (what the release tag holds).
mkdir "$work/$name"
git archive --format=tar HEAD | tar -x -C "$work/$name"

cd "$work/$name"
mkdir -p .cargo
# Every platform's crates, not only this one's.
cargo vendor --locked --versioned-dirs \
  --sync crates/test-plugin/Cargo.toml vendor > .cargo/config.toml
cat > BUILDING-FROM-THIS-ARCHIVE.md <<NOTE
# Building TaperBench $ver from this archive

This archive is TaperBench's complete source: the repository at tag
v$ver, and in \`vendor/\` the source of every Rust crate it builds from
(LAME and the other C libraries those crates carry included), exactly as
\`Cargo.lock\` pins them. \`.cargo/config.toml\` points Cargo at \`vendor/\`,
so nothing is downloaded.

Install Rust $(grep -m1 '^rust-version' Cargo.toml | cut -d'"' -f2) or later, CMake and a C compiler (on Linux,
also the ALSA headers: \`libasound2-dev\` on Debian and Ubuntu), then:

    cargo build --release --frozen --offline

To change a vendored crate (to relink with a changed LAME, say), edit it
under \`vendor/\`, delete the \`"files"\` entries from its
\`.cargo-checksum.json\` (leave \`{"files":{},"package":null}\`) and build
again.
NOTE
cd "$work"
tar -cJf "$out/$name-source.tar.xz" "$name"

# The check: a fresh unpack, an empty Cargo home, no network.
mkdir check
tar -xJf "$out/$name-source.tar.xz" -C check
cd "check/$name"
export CARGO_HOME="$work/cargo-home" CARGO_NET_OFFLINE=true
mkdir -p "$CARGO_HOME"
cargo metadata --frozen --offline --format-version 1 > /dev/null
(cd crates/test-plugin && cargo metadata --frozen --offline --format-version 1 > /dev/null)
cargo check --frozen --offline -p taper-cli
echo "complete: $out/$name-source.tar.xz ($(du -h "$out/$name-source.tar.xz" | cut -f1))"
