#!/usr/bin/env bash
# Build the tools for an AI assistant as a Node program: dist/mcp/undead-sid-mcp.mjs and
# the server beside it, dist/mcp/undead_sid_mcp.wasm (crates/sid-mcp, compiled to
# wasm32-unknown-unknown), with dist/mcp/README.md on installing them, and the same as a
# bundle for Claude Desktop, dist/UndeadSID.mcpb (a zip: manifest.json, icon.png, server/,
# the license). Run it with: node dist/mcp/undead-sid-mcp.mjs [FOLDER]
#
# One-time setup: rustup target add wasm32-unknown-unknown. The bundle needs zip.
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cd "$root"
rustup target list --installed | grep -q '^wasm32-unknown-unknown$' || {
  echo "wasm32 target missing; run: rustup target add wasm32-unknown-unknown" >&2
  exit 1
}
cargo build -p sid-mcp --release --locked --target wasm32-unknown-unknown
mkdir -p dist/mcp
cp target/wasm32-unknown-unknown/release/sid_mcp.wasm dist/mcp/undead_sid_mcp.wasm
cp crates/sid-mcp/undead-sid-mcp.mjs dist/mcp/undead-sid-mcp.mjs
cp crates/sid-mcp/README.md dist/mcp/README.md
echo "built dist/mcp/undead_sid_mcp.wasm ($(stat -c%s dist/mcp/undead_sid_mcp.wasm) bytes)"
echo "run:   node dist/mcp/undead-sid-mcp.mjs [FOLDER]"

# The bundle: the manifest with the workspace's version, the two files under server/.
command -v zip >/dev/null || { echo "no zip: dist/UndeadSID.mcpb not made" >&2; exit 0; }
version="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
mkdir -p "$stage/server"
sed "s/\"version\": \"0.0.0\"/\"version\": \"$version\"/" crates/sid-mcp/manifest.json > "$stage/manifest.json"
grep -q "\"version\": \"$version\"" "$stage/manifest.json" || { echo "the manifest's version was not set" >&2; exit 1; }
cp dist/mcp/undead-sid-mcp.mjs dist/mcp/undead_sid_mcp.wasm "$stage/server/"
cp LICENSE THIRD-PARTY-NOTICES.md crates/sid-mcp/README.md crates/sid-mcp/icon.png "$stage/"
rm -f dist/UndeadSID.mcpb
(cd "$stage" && zip -q -r -X "$root/dist/UndeadSID.mcpb" .)
echo "built dist/UndeadSID.mcpb ($(stat -c%s dist/UndeadSID.mcpb) bytes, version $version)"
