#!/usr/bin/env bash
# What a built-in adapter needs beyond the language itself: goimports for Go
# T5 models, Kani for Rust T4 proofs, CBMC for C T4 proofs, and the project's
# dependencies where they live inside the project (vendor/, deps/,
# .dart_tool/) when the job has not fetched them yet.
set -euo pipefail

config=qedseal.config.json
[[ -f "$config" ]] || exit 0
id=$(jq -r '.adapter.id // empty' "$config")

# Do any spec files opt a function in to T4?
t4() { git ls-files | grep -E '\.qed\.|_qed_test\.|QedTest\.|QedSpec\.|QedTests\.' | xargs -r grep -l 'qedseal:.*t4=' 2>/dev/null | grep -q .; }
models() { git ls-files '*.qed.dfy' | grep -q .; }
path_add() { echo "$1" >>"${GITHUB_PATH:-/dev/null}"; export PATH="$1:$PATH"; }

case "$id" in
  go)
    if models && ! command -v goimports >/dev/null 2>&1; then
      echo "Installing goimports (Dafny's Go translation runs it)"
      go install golang.org/x/tools/cmd/goimports@latest
      path_add "$(go env GOPATH)/bin"
    fi
    ;;
  rust)
    if t4 && ! cargo kani --version >/dev/null 2>&1; then
      echo "Installing Kani for the T4 proofs"
      cargo install --locked kani-verifier
      cargo kani setup
    fi
    ;;
  c)
    if t4 && ! command -v cbmc >/dev/null 2>&1; then
      echo "Installing CBMC for the T4 proofs"
      if [[ "$(uname -s)" == Darwin ]]; then
        brew install cbmc
      else
        sudo apt-get update -qq && sudo apt-get install -y -qq cbmc
      fi
    fi
    ;;
  php)
    if [[ -f composer.json && ! -d vendor ]]; then
      composer install --no-interaction --no-progress
    fi
    ;;
  ruby)
    if [[ -f Gemfile ]] && ! bundle check >/dev/null 2>&1; then
      bundle install
    fi
    ;;
  elixir)
    if [[ -f mix.exs && ! -d deps ]]; then
      env MIX_ENV=test mix deps.get
    fi
    ;;
  dart)
    if [[ -f pubspec.yaml && ! -d .dart_tool ]]; then
      if grep -q 'sdk: flutter' pubspec.yaml; then flutter pub get; else dart pub get; fi
    fi
    ;;
  *) ;;
esac
