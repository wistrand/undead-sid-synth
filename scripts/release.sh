#!/usr/bin/env bash
# Makes a release in two steps, with the trying out between them. User-run.
#
#   scripts/release.sh            checks, version, notes, commit, tag, push. The tag starts
#                                 .github/workflows/release.yml, which tests and builds the
#                                 three archives into a draft that only you can see
#   (download the archives from the draft and try them)
#   scripts/release.sh --publish  asks where you tried it, adds that to the notes and
#                                 publishes the draft
#   scripts/release.sh --check    only the checks; commits, tags and pushes nothing
#
# Something wrong with the draft, or no draft because a test failed: fix it, commit, push
# and run scripts/release.sh again. A version that was never published is made anew under
# the same number. Needs git, and gh logged in as the repository's owner; that account does
# not have to be the active one.
#
# The version is YYYY.M.N, one more than the highest published one of this month. The notes
# are .github/release-notes/next.md. In the pages,
# everything from a line with "<!-- unreleased -->" to one with "<!-- /unreleased -->" is
# taken out. The pages' wasm is rebuilt, since it carries the version.
set -euo pipefail
cd "$(dirname "$0")/.."

chip=../undead-sid
notes=.github/release-notes
pages="docs/index.html docs/reference.html docs/lab.html docs/activity.html docs/grains.html docs/mcp.html"
scripts="docs/player.js docs/lab.js docs/lab-worklet.js docs/grains.js"
wasm="docs/undead_sid.wasm docs/sid_lab.wasm"
# The tools for an AI assistant as the page gives them out: they carry the version too.
mcp="docs/UndeadSID.mcpb docs/UndeadSID-MCP.zip"
only_check=0
publish=0
case "${1:-}" in
  "") ;;
  --check) only_check=1 ;;
  --publish) publish=1 ;;
  *) echo "usage: scripts/release.sh [--check | --publish]" >&2; exit 2 ;;
esac

stop() { echo "release: $*" >&2; exit 1; }

# gh as the repository's owner, whichever account is the active one: another account does
# not see drafts, and one would look as if it were not there. Switches nothing globally.
owner="$(git remote get-url origin | sed -E 's#^.*github\.com[:/]([^/]+)/.*$#\1#')"
token="$(command gh auth token --user "$owner")" || stop "gh has no login for $owner: run gh auth login"
gh() { GH_TOKEN="$token" command gh "$@"; }
[ "$(gh repo view --json viewerPermission -q .viewerPermission)" = ADMIN ] || stop "gh as $owner may not edit releases here"

# What GitHub has for a tag: published, draft or none.
state() {
  local answer
  if answer="$(gh release view "$1" --json isDraft -q .isDraft 2>&1)"; then
    if [ "$answer" = true ]; then echo draft; else echo published; fi
  elif [[ "$answer" == *"release not found"* ]]; then
    echo none
  else
    stop "asking GitHub about $1 failed: $answer"
  fi
}

if [ "$publish" = 1 ]; then
  git fetch --quiet --tags origin
  tag="$(git tag --list 'v[0-9]*' | sort -V | tail -1)"
  now="$(state "$tag")"
  [ "$now" = draft ] || stop "$tag has no draft to publish (GitHub: $now)"
  # Three archives, each with its checksum. Fewer: still building, or a build failed.
  files="$(gh release view "$tag" --json assets -q '.assets | length')"
  [ "$files" = 6 ] || stop "the draft of $tag has $files of 6 files: see https://github.com/wistrand/undead-sid-synth/actions"
  read -r -p "Where did you try $tag? (for example \"REAPER on Linux\"; empty stops): " tested
  [ -n "$tested" ] || stop "stopped, nothing was changed"
  text="$(mktemp)"
  trap 'rm -f "$text"' EXIT
  # Before the install line, and only once if an earlier try got this far.
  gh release view "$tag" --json body -q .body | tr -d '\r' | grep -v '^Tested in ' |
    awk -v line="Tested in ${tested%.}." '/^Install: / && !done { print line; print ""; done = 1 } { print } END { if (!done) print line }' |
    cat -s > "$text"
  echo
  cat "$text"
  echo
  read -r -p "Publish $tag with these notes? [y/N] " answer
  [ "$answer" = y ] || stop "stopped, nothing was changed"
  gh release edit "$tag" --notes-file "$text" --draft=false
  exit 0
fi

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
again=0
if [ -n "$last" ]; then
  now="$(state "v$month.$last")"
  [ "$now" = published ] || again=1
fi
if [ "$again" = 1 ]; then version="$month.$last"; else version="$month.$((${last:-0} + 1))"; fi
tag="v$version"

# The notes: next.md, or for a version made anew its notes with next.md's items added.
compose() {
  if [ "$again" = 1 ] && [ -f "$notes/$tag.md" ]; then
    awk -v items="$(grep '^- ' "$notes/next.md" || true)" '
      /^- / { listed = 1 }
      listed && !/^- / && !added { if (items != "") print items; added = 1 }
      { print }
      END { if (!added && items != "") print items }' "$notes/$tag.md"
  else
    cat "$notes/next.md"
  fi
}
compose | grep -q '^- ' || stop "$notes/next.md lists no changes"
for page in $pages; do
  [ "$(grep -c '<!-- unreleased -->' "$page")" = "$(grep -c '<!-- /unreleased -->' "$page")" ] || stop "$page has an unreleased mark without its other half"
done

echo "Checking $tag: the pages' wasm, then the tests."
scripts/build-web.sh
git diff --quiet -- $wasm || stop "the pages' wasm was out of date and is now rebuilt: raise the ?v= in the pages and VERSION in $scripts, look at the pages, commit and push"
cargo test --release --workspace --locked < /dev/null

echo
echo "$tag, from $(git rev-parse --short HEAD) and undead-sid $(git -C "$chip" rev-parse --short HEAD):"
echo
compose
echo
[ "$again" = 0 ] || echo "$tag was never published (GitHub: $now). It is replaced."
if [ "$only_check" = 1 ]; then
  echo "All checks passed. Nothing was changed."
  exit 0
fi

read -r -p "Commit, tag and push $tag? [y/N] " answer
[ "$answer" = y ] || stop "stopped, nothing was changed"

changed="Cargo.toml Cargo.lock $pages $scripts $wasm $mcp $notes/next.md"
undo() {
  git restore --staged --worktree -- $changed
  if git cat-file -e "HEAD:$notes/$tag.md" 2> /dev/null; then
    git restore --staged --worktree -- "$notes/$tag.md"
  else
    git rm -q --cached --ignore-unmatch -- "$notes/$tag.md"
    rm -f "$notes/$tag.md"
  fi
  echo "release: failed before the commit; the files are as they were" >&2
}
trap undo EXIT

sed -i "0,/^version = \".*\"/s//version = \"$version\"/" Cargo.toml
cargo update --workspace --offline --quiet
compose > "$notes/$tag.md.new"
mv "$notes/$tag.md.new" "$notes/$tag.md"
grep -v '^- ' "$notes/next.md" | cat -s > "$notes/next.md.new"
mv "$notes/next.md.new" "$notes/next.md"
sed -i '/<!-- unreleased -->/,/<!-- \/unreleased -->/d' $pages
# Browsers keep the old wasm and script until the address changes.
sed -i "s/?v=[0-9A-Za-z.]*/?v=$version/g" $pages
# The scripts' static imports carry it too; a bare ?v=' + VERSION is left as it is.
sed -i "s/?v=[0-9A-Za-z.][0-9A-Za-z.]*/?v=$version/g" $scripts
sed -i "s/const VERSION = '[^']*'/const VERSION = '$version'/" $scripts
scripts/build-web.sh
scripts/build-mcp.sh
git add -- $changed "$notes/$tag.md"
# Nothing to commit when a version is made anew with only commits of its own in between.
git diff --cached --quiet || git commit --quiet -m "$version"
trap - EXIT

if [ "$again" = 1 ]; then
  # The workflow makes its own draft, and a moved tag is refused by the push.
  [ "$now" = none ] || gh release delete "$tag" --yes
  git tag --delete "$tag" > /dev/null
  git push --quiet origin ":refs/tags/$tag"
fi
git tag "$tag"
git push --atomic origin main "$tag" || stop "$tag is committed and tagged here but not pushed; try again: git push --atomic origin main $tag"
echo
echo "Building: https://github.com/wistrand/undead-sid-synth/actions"
echo "The draft, with the three archives to try: https://github.com/wistrand/undead-sid-synth/releases"
echo "When they work: scripts/release.sh --publish"
