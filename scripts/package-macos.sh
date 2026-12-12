#!/usr/bin/env bash
# Builds a universal sid-vst3 and packages dist/UndeadSID-macOS-universal.zip.
# User-run on macOS. Needs the Xcode command line tools (lipo, codesign, ditto) and both
# Rust targets: rustup target add aarch64-apple-darwin x86_64-apple-darwin
set -euo pipefail

root="$(cd "$(dirname "$0")/.." && pwd)"
target="${CARGO_TARGET_DIR:-$root/target}"
dist="$root/dist"
stage="$dist/macos"
bundle="$stage/UndeadSID.vst3"
archive="UndeadSID-macOS-universal.zip"
version="$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -n 1)"

for arch in aarch64-apple-darwin x86_64-apple-darwin; do
  (cd "$root" && cargo build --release --locked -p sid-vst3 --target "$arch" "$@")
done

rm -rf "$stage"
mkdir -p "$bundle/Contents/MacOS"
lipo -create \
  "$target/aarch64-apple-darwin/release/libsid_vst3.dylib" \
  "$target/x86_64-apple-darwin/release/libsid_vst3.dylib" \
  -output "$bundle/Contents/MacOS/UndeadSID"
printf 'BNDL????' > "$bundle/Contents/PkgInfo"
cat > "$bundle/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleDevelopmentRegion</key><string>English</string>
  <key>CFBundleExecutable</key><string>UndeadSID</string>
  <key>CFBundleIdentifier</key><string>io.github.wistrand.undeadsid</string>
  <key>CFBundleInfoDictionaryVersion</key><string>6.0</string>
  <key>CFBundleName</key><string>UndeadSID</string>
  <key>CFBundlePackageType</key><string>BNDL</string>
  <key>CFBundleSignature</key><string>????</string>
  <key>CFBundleShortVersionString</key><string>$version</string>
  <key>CFBundleVersion</key><string>$version</string>
</dict>
</plist>
EOF

# Ad-hoc signature (plan: "macOS release decision"). Apple Silicon refuses unsigned code.
codesign --force --sign - "$bundle"
codesign --verify --verbose "$bundle"

cp "$root/LICENSE" "$root/THIRD-PARTY-NOTICES.md" "$stage/"
cp "$root/docs/INSTALL.md" "$stage/INSTALL.md"

rm -f "$dist/$archive"
# ditto keeps the signature and bundle attributes intact; plain zip can break them.
(cd "$dist" && ditto -c -k --sequesterRsrc macos "$archive")
(cd "$dist" && shasum -a 256 "$archive" > "$archive.sha256")
echo "$dist/$archive"
