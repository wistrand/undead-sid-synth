#!/usr/bin/env bash
# Prints name, version, license and source of every crate the plugin links, per target.
# User-run: cargo downloads what it lists. Record the output in agent_docs/dependencies.md.
#
#   scripts/dep-review.sh            the workspace as it is
#   scripts/dep-review.sh --editor   a scratch crate with the planned editor dependencies
#                                    (baseview at the commit the plan links, softbuffer)
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
manifest="$root/Cargo.toml"

if [ "${1:-}" = "--editor" ]; then
  scratch="$(mktemp -d)"
  trap 'rm -rf "$scratch"' EXIT
  mkdir -p "$scratch/src"
  : > "$scratch/src/lib.rs"
  cat > "$scratch/Cargo.toml" <<'EOF'
[package]
name = "editor-dep-review"
version = "0.0.0"
edition = "2021"

[dependencies]
baseview = { git = "https://github.com/RustAudio/baseview", rev = "a6fd6fffdad08ccdfa7a196adfafcaebc6f0c994" }
softbuffer = "*"
EOF
  manifest="$scratch/Cargo.toml"
fi

for target in x86_64-unknown-linux-gnu x86_64-pc-windows-msvc aarch64-apple-darwin x86_64-apple-darwin; do
  echo "== $target"
  cargo metadata --format-version 1 --manifest-path "$manifest" --filter-platform "$target" \
    | python3 -I -c '
import json, sys
meta = json.load(sys.stdin)
linked = {node["id"] for node in meta["resolve"]["nodes"]}
members = set(meta["workspace_members"])
rows = sorted(
    (p["name"], p["version"], p.get("license") or "NO LICENSE FIELD", p.get("source") or "path")
    for p in meta["packages"] if p["id"] in linked and p["id"] not in members
)
for row in rows:
    print("  {:28} {:12} {:34} {}".format(*row))
print("  {} crates".format(len(rows)))
'
done
