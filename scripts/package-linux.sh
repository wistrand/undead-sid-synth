#!/usr/bin/env bash
# Builds sid-vst3 and packages dist/UndeadSID-Linux-x64.tar.gz. User-run: the first build
# downloads the vst3 crate. Set SKIP_BUILD=1 to package an existing build.
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
target="${CARGO_TARGET_DIR:-$root/target}"
dist="$root/dist"
stage="$dist/linux"
archive="UndeadSID-Linux-x64.tar.gz"

if [ "${SKIP_BUILD:-0}" != "1" ]; then
  (cd "$root" && cargo build --release --locked -p sid-vst3 "$@")
fi

rm -rf "$stage"
mkdir -p "$stage/UndeadSID.vst3/Contents/x86_64-linux"
cp "$target/release/libsid_vst3.so" "$stage/UndeadSID.vst3/Contents/x86_64-linux/UndeadSID.so"
cp "$root/LICENSE" "$root/THIRD-PARTY-NOTICES.md" "$stage/"
cp "$root/docs/INSTALL.md" "$stage/INSTALL.md"

tar -C "$stage" -czf "$dist/$archive" UndeadSID.vst3 LICENSE THIRD-PARTY-NOTICES.md INSTALL.md
(cd "$dist" && sha256sum "$archive" > "$archive.sha256")
echo "$dist/$archive"
