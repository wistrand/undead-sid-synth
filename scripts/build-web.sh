#!/usr/bin/env bash
# Build the web pages' wasm, compiled to wasm32-unknown-unknown: docs/undead_sid.wasm, the
# editor and the instrument, and docs/sid_lab.wasm, the lab page's. The site loads them and
# they are committed, so the pages work from a plain checkout.
#
# One-time setup: rustup target add wasm32-unknown-unknown
# Rerun after any change to the panel, the parameters, the patches, the lab or the chip.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
rustup target list --installed | grep -q '^wasm32-unknown-unknown$' || {
  echo "wasm32 target missing; run: rustup target add wasm32-unknown-unknown" >&2
  exit 1
}
cargo build -p sid-web --release --locked --target wasm32-unknown-unknown
cargo build -p sid-lab --release --locked --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/sid_web.wasm docs/undead_sid.wasm
cp target/wasm32-unknown-unknown/release/sid_lab.wasm docs/sid_lab.wasm
for wasm in docs/undead_sid.wasm docs/sid_lab.wasm; do
  echo "built $wasm ($(stat -c%s "$wasm") bytes)"
done
