#!/bin/sh
# The web page's pictures of the panel: docs/screenshot.png (the whole panel) and, for the
# reference page, docs/panel-ring.png and docs/panel-tune.png (parts of it) and
# docs/panel-back.png (its other side while it plays Clean Room) and docs/panel-grains.png
# (the grains page with three keys held). Rerun after a
# change to the panel. Needs ImageMagick (magick).
set -eu
cd "$(dirname "$0")/.."
tune="${UNDEAD_SID:-../undead-sid}/docs/tunes/clean_room.sid"
[ -f "$tune" ] || { echo "no $tune" >&2; exit 1; }
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
# Without the commit, which would make every picture a new one.
export UNDEADSID_NO_COMMIT=1
cargo run --release -p sid-params --features editor,tune --example panel_shots -- "$work" "$tune"
# Few colors and no date, so the same picture is the same file.
magick "$work/panel.ppm" -strip -define png:exclude-chunks=date,time PNG8:docs/screenshot.png
magick "$work/ring.ppm" -crop 936x352+12+104 +repage -strip -define png:exclude-chunks=date,time PNG8:docs/panel-ring.png
magick "$work/back.ppm" -strip -define png:exclude-chunks=date,time PNG8:docs/panel-back.png
magick "$work/grains.ppm" -strip -define png:exclude-chunks=date,time PNG8:docs/panel-grains.png
magick "$work/tune.ppm" -crop 424x112+524+464 +repage -strip -define png:exclude-chunks=date,time PNG8:docs/panel-tune.png
ls -l docs/*.png
