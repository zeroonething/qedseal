#!/usr/bin/env bash
# Publish one receipt to the repository's qedseal-receipts branch and push it,
# fetching and publishing again when another job pushed first.
# Usage: publish.sh <receipt path>. Run inside the repository; needs a token
# that can push (the checkout's persisted credentials with contents: write).
set -uo pipefail

receipt=$1
branch=qedseal-receipts
attempts=${QEDSEAL_PUBLISH_ATTEMPTS:-5}
out=$(mktemp)
trap 'rm -f "$out"' EXIT

for ((i = 1; i <= attempts; i++)); do
  # Start from the remote branch when it exists; otherwise from nothing.
  if git ls-remote --exit-code --heads origin "$branch" >/dev/null 2>&1; then
    git fetch --quiet origin "+refs/heads/$branch:refs/heads/$branch" || { sleep "$i"; continue; }
  else
    git update-ref -d "refs/heads/$branch" 2>/dev/null || true
  fi
  if ! qedseal --json publish "$receipt" >"$out"; then
    cat "$out"
    echo "qedseal publish failed" >&2
    exit 1
  fi
  if git push --quiet origin "refs/heads/$branch:refs/heads/$branch" 2>/dev/null; then
    cat "$out"
    exit 0
  fi
  echo "push of $branch was rejected (attempt $i of $attempts); fetching and publishing again" >&2
  sleep "$i"
done
echo "could not push $branch after $attempts attempts" >&2
exit 1
