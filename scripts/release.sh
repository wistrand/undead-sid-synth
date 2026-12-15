#!/usr/bin/env bash
# Makes a release: checks, version, notes, commit, tag, push. User-run. The pushed tag
# starts .github/workflows/release.yml, which builds the three archives into a draft
# release. Nothing is public until the draft is published by hand.
#
#   scripts/release.sh          asks before it changes anything
#   scripts/release.sh --check  only the checks; commits, tags and pushes nothing
#
# The version is YYYY.M.N, one more than the highest tag of this month. The notes are
# .github/release-notes/next.md plus the answer to "Tested in". In the two pages,
# everything from a line with "<!-- unreleased -->" to one with "<!-- /unreleased -->" is
# taken out. The page's wasm is rebuilt, since it carries the version.
set -euo pipefail
cd "$(dirname "$0")/.."

chip=../undead-sid
notes=.github/release-notes
pages="docs/index.html docs/reference.html"
wasm=docs/undead_sid.wasm
only_check=0
case "${1:-}" in
  "") ;;
  --check) only_check=1 ;;
  *) echo "usage: scripts/release.sh [--check]" >&2; exit 2 ;;
esac

stop() { echo "release: $*" >&2; exit 1; }

# The workflow builds what is on GitHub, in both repositories.
for repo in . "$chip"; do
  name="$(basename "$(cd "$repo" && pwd)")"
  [ -z "$(git -C "$repo" status --porcelain)" ] || stop "$name has uncommitted changes"
  [ "$(git -C "$repo" branch --show-current)" = main ] || stop "$name is not on main"
  git -C "$repo" fetch --quiet --tags origin main
  [ "$(git -C "$repo" rev-parse HEAD)" = "$(git -C "$repo" rev-parse origin/main)" ] || stop "$name and its origin/main differ: push or pull first"
done

month="$(date +%Y.%-m)"
last="$(git tag --list "v$month.*" | sed "s/^v$month\\.//" | grep -E '^[0-9]+$' | sort -n | tail -1 || true)"
version="$month.$((${last:-0} + 1))"
tag="v$version"

grep -q '^- ' "$notes/next.md" || stop "$notes/next.md lists no changes"
for page in $pages; do
  [ "$(grep -c '<!-- unreleased -->' "$page")" = "$(grep -c '<!-- /unreleased -->' "$page")" ] || stop "$page has an unreleased mark without its other half"
done

echo "Checking $tag: the page's wasm, then the tests."
scripts/build-web.sh
git diff --quiet -- "$wasm" || stop "$wasm was out of date and is now rebuilt: raise the ?v= in the pages and VERSION in docs/player.js, look at the page, commit and push"
cargo test --release --workspace --locked < /dev/null

echo
echo "$tag, from $(git rev-parse --short HEAD) and undead-sid $(git -C "$chip" rev-parse --short HEAD):"
echo
cat "$notes/next.md"
echo
if [ "$only_check" = 1 ]; then
  echo "All checks passed. Nothing was changed."
  exit 0
fi

read -r -p 'Tested in (for example "REAPER on Linux"; empty stops): ' tested
[ -n "$tested" ] || stop "stopped, nothing was changed"
read -r -p "Commit, tag and push $tag? [y/N] " answer
[ "$answer" = y ] || stop "stopped, nothing was changed"

changed="Cargo.toml Cargo.lock $pages docs/player.js $wasm $notes/next.md"
undo() {
  git restore --staged --worktree -- $changed
  git rm -q --cached --ignore-unmatch -- "$notes/$tag.md"
  rm -f "$notes/$tag.md"
  echo "release: failed before the commit; the files are as they were" >&2
}
trap undo EXIT

sed -i "0,/^version = \".*\"/s//version = \"$version\"/" Cargo.toml
cargo update --workspace --offline --quiet
{ cat "$notes/next.md"; echo "Tested in ${tested%.}."; } > "$notes/$tag.md"
grep -v '^- ' "$notes/$tag.md" | grep -v '^Tested in ' | cat -s > "$notes/next.md.new"
mv "$notes/next.md.new" "$notes/next.md"
sed -i '/<!-- unreleased -->/,/<!-- \/unreleased -->/d' $pages
# Browsers keep the old wasm and script until the address changes.
sed -i "s/?v=[0-9A-Za-z.]*/?v=$version/g" $pages
sed -i "s/const VERSION = '[^']*'/const VERSION = '$version'/" docs/player.js
scripts/build-web.sh
git add -- $changed "$notes/$tag.md"
git commit --quiet -m "Release $tag"
trap - EXIT

git tag "$tag"
git push --atomic origin main "$tag" || stop "$tag is committed and tagged here but not pushed; try again: git push --atomic origin main $tag"
echo
echo "Building: https://github.com/wistrand/undead-sid-synth/actions"
echo "The draft, to publish when the three archives are there: https://github.com/wistrand/undead-sid-synth/releases"
