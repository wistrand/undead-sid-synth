#!/usr/bin/env bash
# Build the tools for an AI assistant as a Node program: dist/mcp/undead-sid-mcp.mjs and
# the server beside it, dist/mcp/undead_sid_mcp.wasm (crates/sid-mcp, compiled to
# wasm32-unknown-unknown), with dist/mcp/README.md on installing them, and the same as a
# bundle for Claude Desktop, dist/UndeadSID.mcpb (a zip: manifest.json, icon.png, server/,
# the license), and dist/UndeadSID-MCP.zip, the two files with the README and the license
# for an install by hand. Run it with: node dist/mcp/undead-sid-mcp.mjs [FOLDER]
#
# The bundle and the archive are also written to docs/, where the web page gives them
# out (docs/mcp.html): committed build products, like the pages' wasm. Rerun after any
# change to the server, the song layer, the chip or the synth, and commit both.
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
command -v zip >/dev/null || { echo "no zip: the bundle and the archive were not made, and docs/ has the old ones" >&2; exit 1; }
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

# The archive for an install by hand: one folder with the two files and what goes with them.
mkdir -p "$stage/zip/UndeadSID-MCP"
cp dist/mcp/undead-sid-mcp.mjs dist/mcp/undead_sid_mcp.wasm crates/sid-mcp/README.md LICENSE THIRD-PARTY-NOTICES.md "$stage/zip/UndeadSID-MCP/"
rm -f dist/UndeadSID-MCP.zip
(cd "$stage/zip" && zip -q -r -X "$root/dist/UndeadSID-MCP.zip" UndeadSID-MCP)
echo "built dist/UndeadSID-MCP.zip ($(stat -c%s dist/UndeadSID-MCP.zip) bytes)"
cp dist/UndeadSID.mcpb dist/UndeadSID-MCP.zip docs/
echo "copied both to docs/"
