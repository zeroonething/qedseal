#!/usr/bin/env bash
# Post the QEDseal report as one pull request comment, updating the earlier
# one (found by its marker line) instead of adding another.
set -euo pipefail

marker='<!-- qedseal-report -->'
repo=${GITHUB_REPOSITORY:?}
pr=${PR_NUMBER:?}
body_file=${COMMENT_FILE:?}

existing=$(gh api --paginate "repos/$repo/issues/$pr/comments" \
  --jq ".[] | select(.body | startswith(\"$marker\")) | .id" 2>/dev/null | head -n 1) || existing=""

payload=$(jq -Rs '{body: .}' "$body_file")
if [[ -n "$existing" ]]; then
  if gh api --method PATCH "repos/$repo/issues/comments/$existing" --input - <<<"$payload" >/dev/null; then
    echo "Updated QEDseal comment $existing on #$pr"
    exit 0
  fi
elif gh api --method POST "repos/$repo/issues/$pr/comments" --input - <<<"$payload" >/dev/null; then
  echo "Posted QEDseal comment on #$pr"
  exit 0
fi
# Fork pull requests get a read-only token; the job summary still has the report.
echo "::notice title=QEDseal::could not write the pull request comment (read-only token, e.g. a fork pull request); the report is in the job summary"
