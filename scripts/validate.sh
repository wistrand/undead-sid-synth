#!/usr/bin/env bash
# Runs Steinberg's VST 3 validator on a packaged plugin: it loads the module and puts its
# parameters, states, buses and processing through about fifty checks. Fails if one fails.
#
#   scripts/validate.sh dist/linux/UndeadSID.vst3      (dist/macos, dist/windows)
#
# User-run, and run by .github/workflows/tests.yml on all three platforms (Git Bash on
# Windows). The first run downloads the VST 3 SDK (MIT since 3.8) and builds the validator
# into target/vst3-validator. Needs git, CMake 3.25 and a C++ compiler. It is a tool for
# checking only: nothing of it is linked into the plugin or shipped.
set -euo pipefail
cd "$(dirname "$0")/.."

# VST 3 SDK 3.8.1, v3.8.1_build_84. Its submodules are fixed by the commit.
commit=3cdf9ca5d1f5b1b21e0a86832aa4abe55607bd96
work="target/vst3-validator/$commit"

[ $# = 1 ] || { echo "usage: scripts/validate.sh BUNDLE.vst3" >&2; exit 2; }
[ -d "$1" ] || { echo "no plugin at $1" >&2; exit 1; }
bundle="$(cd "$1" && pwd)"

# The programs the build leaves: .exe on Windows.
find_validator() {
  for program in "$work/build/bin/Release/validator" "$work/build/bin/Release/validator.exe" "$work/build/bin/validator"; do
    if [ -f "$program" ]; then echo "$program"; return; fi
  done
}

if [ -z "$(find_validator)" ]; then
  rm -rf "$work"
  mkdir -p "$work/sdk"
  git -C "$work/sdk" init --quiet
  git -C "$work/sdk" remote add origin https://github.com/steinbergmedia/vst3sdk.git
  git -C "$work/sdk" fetch --quiet --depth 1 origin "$commit"
  git -C "$work/sdk" -c advice.detachedHead=false checkout --quiet FETCH_HEAD
  git -C "$work/sdk" submodule --quiet update --init --depth 1 base cmake pluginterfaces public.sdk
  cmake -S "$work/sdk" -B "$work/build" -DCMAKE_BUILD_TYPE=Release \
    -DSMTG_ENABLE_VSTGUI_SUPPORT=OFF -DSMTG_ENABLE_VST3_PLUGIN_EXAMPLES=OFF -DSMTG_ENABLE_VST3_HOSTING_EXAMPLES=OFF
  cmake --build "$work/build" --config Release --target validator --parallel 4
fi

validator="$(find_validator)"
[ -n "$validator" ] || { echo "the validator was built, but not where it is looked for" >&2; exit 1; }
case "$(uname -s)" in
  MINGW* | MSYS*) bundle="$(cygpath -m "$bundle")" ;;
esac
"$validator" "$bundle"
