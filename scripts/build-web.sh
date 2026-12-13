#!/usr/bin/env bash
# Build the web page's wasm: the editor and the instrument, compiled to
# wasm32-unknown-unknown. Output: docs/undead_sid.wasm, which the site loads and which is
# committed, so the page works from a plain checkout.
#
# One-time setup: rustup target add wasm32-unknown-unknown
# Rerun after any change to the panel, the parameters, the patches or the chip.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
rustup target list --installed | grep -q '^wasm32-unknown-unknown$' || {
  echo "wasm32 target missing; run: rustup target add wasm32-unknown-unknown" >&2
  exit 1
}
cargo build -p sid-web --release --locked --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/sid_web.wasm docs/undead_sid.wasm
echo "built docs/undead_sid.wasm ($(stat -c%s docs/undead_sid.wasm) bytes)"
