#!/usr/bin/env bash
# Gives the standalone a desktop entry for this user, so that GNOME shows its icon:
# GNOME takes a window's icon from the entry whose StartupWMClass is the window's class
# ("UndeadSID", set in crates/sid-editor/src/open.rs), not from the window. User-run.
#
#   scripts/install-desktop.sh [path to the undead-sid program]    # default: target/release/undead-sid
#   scripts/install-desktop.sh --remove
set -euo pipefail
cd "$(dirname "$0")/.."

data="${XDG_DATA_HOME:-$HOME/.local/share}"
entry="$data/applications/undead-sid.desktop"
icon="$data/icons/hicolor/scalable/apps/undead-sid.svg"

if [ "${1:-}" = "--remove" ]; then
  rm -f "$entry" "$icon"
  echo "removed $entry and $icon"
  exit 0
fi

program="$(realpath "${1:-target/release/undead-sid}")"
if [ ! -x "$program" ]; then
  echo "no program at $program: cargo build --release -p sid-standalone" >&2
  exit 1
fi

mkdir -p "$(dirname "$entry")" "$(dirname "$icon")"
cp docs/logo.svg "$icon"
cat > "$entry" <<EOF
[Desktop Entry]
Type=Application
Name=UndeadSID
Comment=The SID chip as a synthesizer
Exec="$program"
Icon=undead-sid
StartupWMClass=UndeadSID
Categories=AudioVideo;Audio;
Terminal=false
EOF
command -v update-desktop-database >/dev/null && update-desktop-database "$(dirname "$entry")" || true
echo "wrote $entry and $icon"
