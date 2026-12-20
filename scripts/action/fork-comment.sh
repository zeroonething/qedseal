#!/usr/bin/env bash
# The comment workflow for fork pull requests (runs on workflow_run, in the
# base repository, with a token that can comment). It checks out and runs no
# pull request code: it downloads the bundle the fork's run left, finds the
# pull request from GitHub's own record of the triggering run, lets qedseal
# refuse a bundle that names another pull request or head, renders the comment
# from the bundle's data (every string escaped), and posts or updates it.
# Env: GH_TOKEN, GITHUB_REPOSITORY, RUN_ID, RUN_EVENT, HEAD_SHA, HEAD_OWNER, HEAD_BRANCH.
set -euo pipefail

if [[ "${RUN_EVENT:-}" != pull_request ]]; then
  echo "The triggering run was a ${RUN_EVENT:-unknown} event, not a pull request; nothing to comment on."
  exit 0
fi

work=$(mktemp -d)
if ! gh run download "${RUN_ID:?}" -R "${GITHUB_REPOSITORY:?}" -n qedseal-pr-bundle -D "$work" >/dev/null 2>&1; then
  echo "The triggering run left no qedseal-pr-bundle artifact (not a fork pull request, or QEDseal did not run); nothing to comment."
  exit 0
fi
bundle="$work/qedseal-pr-bundle.json"

# The pull request comes from GitHub, never from the bundle.
pr=$(gh api -X GET "repos/$GITHUB_REPOSITORY/pulls" -f state=open -f head="${HEAD_OWNER:?}:${HEAD_BRANCH:?}" \
  --jq "[.[] | select(.head.sha == \"${HEAD_SHA:?}\")][0].number // empty")
if [[ -z "$pr" ]]; then
  echo "::notice title=QEDseal::no open pull request has head ${HEAD_SHA}; nothing to comment on"
  exit 0
fi

qedseal --json comment --from "$bundle" --pr "$pr" --head-sha "$HEAD_SHA" --out "$work/comment.md"
PR_NUMBER=$pr COMMENT_FILE="$work/comment.md" bash "$(dirname "$0")/comment.sh"
