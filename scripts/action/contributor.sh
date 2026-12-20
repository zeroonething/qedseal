#!/usr/bin/env bash
# Fork pull requests: check the receipt the contributor committed (if any)
# without trusting their signer, and write the bundle the comment workflow
# (a separate workflow_run job) renders the pull request comment from.
# Usage: contributor.sh <base commit> <out dir>. Prints the bundle path.
# Env: PR_NUMBER, PR_HEAD_SHA.
set -uo pipefail

base=$1
out_dir=$2
top=$(git rev-parse --show-toplevel)
head=${PR_HEAD_SHA:-HEAD}

deps=()
if [[ -d "$top/node_modules" || -d "$top/.venv" ]]; then
  deps=(--deps-from "$top")
fi

contributor="$out_dir/contributor.json"
if ! (cd "$top" && qedseal --json verify --contributor --base "$base" --head "$head" ${deps[@]+"${deps[@]}"}) >"$contributor" 2>"$out_dir/contributor.log"; then
  # An error object instead of a report: record it as an invalid receipt.
  problem=$(jq -r '.error.message // empty' "$contributor" 2>/dev/null || true)
  [[ -n "$problem" ]] || problem="qedseal verify --contributor failed: $(tail -n 3 "$out_dir/contributor.log" | tr '\n' ' ')"
  jq -n --arg p "$problem" '{status: "invalid", changedAfter: [], problem: $p}' >"$contributor"
fi

bundle_dir="$out_dir/pr-bundle"
mkdir -p "$bundle_dir"
jq -n \
  --argjson pr "${PR_NUMBER:?}" \
  --arg head "$(git -C "$top" rev-parse "$head")" \
  --slurpfile run "$top/.qedseal/cache/last-run.json" \
  --slurpfile contributor "$contributor" \
  '{schema: "https://qedseal.dev/pr-bundle/v0", pr: $pr, headSha: $head, run: $run[0], contributor: $contributor[0]}' \
  >"$bundle_dir/qedseal-pr-bundle.json"
echo "$bundle_dir/qedseal-pr-bundle.json"
