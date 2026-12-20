#!/usr/bin/env bash
# Install the qedseal CLI for the GitHub Action: the requested version from
# npm, or (when that version is not published yet) built from the action's
# own source with cargo.
set -euo pipefail

action_dir=${GITHUB_ACTION_PATH:?}
version=${INPUT_VERSION:-}
if [[ -z "$version" ]]; then
  version=$(node -p "require('$action_dir/npm/qedseal/package.json').version")
fi

if command -v qedseal >/dev/null 2>&1 && [[ "$(qedseal --version)" == "qedseal $version" ]]; then
  echo "qedseal $version is already installed"
  exit 0
fi

if npm view "qedseal@$version" version >/dev/null 2>&1; then
  echo "Installing qedseal $version from npm"
  prefix="$RUNNER_TEMP/qedseal-npm"
  npm install --global --prefix "$prefix" --no-audit --no-fund "qedseal@$version" >/dev/null
  bin="$prefix/bin"
  [[ -d "$bin" ]] || bin="$prefix" # Windows puts the shims in the prefix itself
else
  echo "qedseal $version is not on npm; building it from the action's source"
  if ! command -v cargo >/dev/null 2>&1; then
    echo "::error title=QEDseal::cargo is needed to build qedseal $version from source; install a Rust toolchain or pass version: <published version>"
    exit 1
  fi
  cargo build --release --locked -p qedseal --manifest-path "$action_dir/Cargo.toml"
  bin="$action_dir/target/release"
fi
echo "$bin" >>"$GITHUB_PATH"
"$bin/qedseal" --version
