#!/usr/bin/env bash
# Install Dafny for T5 when the repository has a Dafny model (*.qed.dfy) and
# the job has no Dafny of the wanted version yet. Downloads the official
# self-contained release from github.com/dafny-lang/dafny into
# $DAFNY_INSTALL_DIR (default: the runner's tool cache) and puts it on PATH.
#
# Env: INPUT_DAFNY_VERSION (default 4.11.0), DAFNY_INSTALL_DIR, GITHUB_PATH.
# With `--check` it only prints `needed=true|false` and `dir=<install dir>`
# (to $GITHUB_OUTPUT when set), so a cache step can restore the directory first.
set -euo pipefail

version=${INPUT_DAFNY_VERSION:-}
version=${version:-4.11.0}
dir=${DAFNY_INSTALL_DIR:-${RUNNER_TOOL_CACHE:-${RUNNER_TEMP:-/tmp}}/qedseal-dafny/$version}

needed=false
if [[ -n "$(git ls-files '*.qed.dfy' 2>/dev/null)" ]]; then
  needed=true
fi

if [[ "${1:-}" == --check ]]; then
  out=${GITHUB_OUTPUT:-/dev/stdout}
  { echo "needed=$needed"; echo "dir=$dir"; } >>"$out"
  exit 0
fi

if [[ "$needed" != true ]]; then
  echo "no Dafny model (*.qed.dfy) in this repository; Dafny is not needed"
  exit 0
fi

add_to_path() {
  if [[ -n "${GITHUB_PATH:-}" ]]; then
    echo "$1" >>"$GITHUB_PATH"
  fi
}

have=$(dafny --version 2>/dev/null | cut -d+ -f1 || true)
if [[ "$have" == "$version" ]]; then
  echo "Dafny $have is already on PATH"
  exit 0
fi
if [[ -x "$dir/dafny/dafny" ]] && [[ "$("$dir/dafny/dafny" --version | cut -d+ -f1)" == "$version" ]]; then
  echo "Dafny $version from $dir"
  add_to_path "$dir/dafny"
  exit 0
fi

case "$(uname -s)-$(uname -m)" in
  Linux-x86_64) asset="dafny-$version-x64-ubuntu-22.04.zip" ;;
  Darwin-arm64) asset="dafny-$version-arm64-macos-13.zip" ;;
  Darwin-x86_64) asset="dafny-$version-x64-macos-13.zip" ;;
  MINGW*-x86_64 | MSYS*-x86_64 | CYGWIN*-x86_64) asset="dafny-$version-x64-windows-2022.zip" ;;
  *)
    echo "::warning title=QEDseal::Dafny has no release for $(uname -s) $(uname -m); T5 steps will be could-not-tell. Use an x64 Linux, macOS or Windows runner."
    exit 0
    ;;
esac

url="https://github.com/dafny-lang/dafny/releases/download/v$version/$asset"
echo "Installing Dafny $version from $url"
mkdir -p "$dir"
tmp=$(mktemp -d)
curl -fsSL --retry 3 -o "$tmp/dafny.zip" "$url"
unzip -q -o "$tmp/dafny.zip" -d "$dir"
rm -rf "$tmp"
"$dir/dafny/dafny" --version
add_to_path "$dir/dafny"
