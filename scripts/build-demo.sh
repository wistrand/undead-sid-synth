#!/bin/sh
# The page's demo (docs/demo/): the project's own tune clean_room.sid in four forms.
# The tune, its own sound, the export's notes played by UndeadSID's instruments, and the
# export. Rerun after a change to the extractor, the instrument or the export, and after
# clean_room.sid changes. Needs lame and unzip. Takes about half a minute.
#
# This is the one place tune-derived files are committed: clean_room.sid was written for
# the project (see undead-sid's CLAUDE.md). Never point it at another tune. The lab page's
# other demos, kite_circuit.sid and neon_drift.sid, are copied along; nothing is made from them.
set -eu
cd "$(dirname "$0")/.."
tune="${UNDEAD_SID:-../undead-sid}/docs/tunes/clean_room.sid"
[ -f "$tune" ] || { echo "no $tune" >&2; exit 1; }
out=docs/demo
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cargo build --release -p sid-standalone
bin=target/release/undead-sid

# Both sounds from one export, then the export a visitor downloads, without them.
"$bin" --export "$work/sound.zip" --sid "$tune" --reference --replay > /dev/null
"$bin" --export "$work/clean_room-export.zip" --sid "$tune" --reaper --ableton > /dev/null
unzip -q "$work/sound.zip" reference.wav replay.wav -d "$work"

mkdir -p "$out"
cp "$tune" "$out/clean_room.sid"
cp "$(dirname "$tune")/kite_circuit.sid" "$out/kite_circuit.sid"
cp "$(dirname "$tune")/neon_drift.sid" "$out/neon_drift.sid"
cp "$work/clean_room-export.zip" "$out/clean_room-export.zip"
lame --quiet -m m -b 96 "$work/reference.wav" "$out/clean_room-tune.mp3"
lame --quiet -m m -b 96 "$work/replay.wav" "$out/clean_room-undeadsid.mp3"
ls -l "$out"
