#!/usr/bin/env bash
# The GitHub Action's main step: run the ladder, sign a receipt, render the
# report, and decide (from fail-on) whether the job fails. It always exits 0
# and leaves the decision in its outputs, so the comment and artifact steps
# run before the job is failed.
set -uo pipefail

# shellcheck source=scripts/action/lib.sh
source "$GITHUB_ACTION_PATH/scripts/action/lib.sh"

out_dir="$RUNNER_TEMP/qedseal-$GITHUB_RUN_ID-$RANDOM"
mkdir -p "$out_dir"
output() { echo "$1=$2" >>"$GITHUB_OUTPUT"; }
output artifact-dir "$out_dir"

base=${INPUT_BASE:-${PR_BASE_SHA:-}}
if [[ -z "$base" ]]; then
  # A push: check what it changed, when the commit before it is in the clone.
  before=$(push_base "${GITHUB_EVENT_NAME:-}" "${PUSH_BEFORE:-}")
  if [[ -n "$before" ]] && git cat-file -e "$before^{commit}" 2>/dev/null; then
    base=$before
  fi
fi
run_args=(run)
[[ -n "$base" ]] && run_args+=(--base "$base")

echo "::group::qedseal ${run_args[*]}"
qedseal "${run_args[@]}"
run_code=$?
echo "::endgroup::"

if [[ "$run_code" == 2 ]]; then
  output fail true
  output fail-reason "qedseal could not run (usage or setup error); see the log"
  exit 0
fi

# Signing.
oidc=false
[[ -n "${ACTIONS_ID_TOKEN_REQUEST_URL:-}" && -n "${ACTIONS_ID_TOKEN_REQUEST_TOKEN:-}" ]] && oidc=true
has_key=false
[[ -n "${INPUT_RECEIPT_KEY:-}" ]] && has_key=true
read -r sign sign_note <<<"$(resolve_signing "${INPUT_SIGNING:-auto}" "${REPO_PRIVATE:-false}" "$oidc" "$has_key")"

receipt=""
notes=()
if [[ "$sign" == skip ]]; then
  notes+=("Not signed: $sign_note.")
else
  if [[ "$sign" == local ]]; then
    export QEDSEAL_HOME="$RUNNER_TEMP/qedseal-home"
    mkdir -p "$QEDSEAL_HOME/keys"
    if [[ "$has_key" == true ]]; then
      (umask 077 && printf '%s\n' "$INPUT_RECEIPT_KEY" >"$QEDSEAL_HOME/keys/receipt.key")
    else
      notes+=("Signed with a one-off key made for this job: nobody trusts it until its public key is added to qedseal.config.json. Pass \`receipt-key\` from a secret, or use Sigstore in a public repository.")
    fi
  fi
  echo "::group::qedseal receipt --sign $sign"
  if qedseal --json receipt --sign "$sign" --sarif "$out_dir/qedseal.sarif" >"$out_dir/receipt-report.json"; then
    receipt=$(jq -r .receipt "$out_dir/receipt-report.json")
    cp "$(git rev-parse --show-toplevel)/$receipt" "$out_dir/"
    cat "$out_dir/receipt-report.json"
  else
    notes+=("Not signed: \`qedseal receipt --sign $sign\` failed; see the job log. The results below are unsigned.")
    cat "$out_dir/receipt-report.json"
  fi
  echo "::endgroup::"
fi

# Publishing (default-branch pushes only).
read -r pub pub_note <<<"$(should_publish "${INPUT_PUBLISH:-false}" "${GITHUB_EVENT_NAME:-}" "${GITHUB_REF:-}" "${DEFAULT_BRANCH:-}" "$receipt")"
published_url=""
if [[ "$pub" == yes ]]; then
  echo "::group::publish the receipt to qedseal-receipts"
  if (cd "$(git rev-parse --show-toplevel)" && bash "$GITHUB_ACTION_PATH/scripts/action/publish.sh" "$receipt"); then
    published_url=$(viewer_url "$GITHUB_REPOSITORY" "$(jq -r .commit "$out_dir/receipt-report.json")")
    notes+=("Published to the \`qedseal-receipts\` branch: [open it on the hosted viewer]($published_url).")
  else
    notes+=("Not published: pushing to the \`qedseal-receipts\` branch failed; see the job log. The job needs \`permissions: contents: write\`.")
  fi
  echo "::endgroup::"
elif [[ "${INPUT_PUBLISH:-false}" == true ]]; then
  notes+=("Not published: $pub_note.")
fi
output published-url "$published_url"

# Report.
# Run from the repository root so the re-check command shows the receipt's
# path in the repository, not the runner's checkout path.
report_target=()
[[ -n "$receipt" ]] && report_target=("$receipt")
top=$(git rev-parse --show-toplevel)
if ! (cd "$top" && qedseal report "${report_target[@]}" --format json --out "$out_dir/report.json" >/dev/null) ||
  ! (cd "$top" && qedseal report "${report_target[@]}" --format markdown --out "$out_dir/comment.md" >/dev/null); then
  output fail true
  output fail-reason "qedseal report failed; see the log"
  exit 0
fi
if ((${#notes[@]})); then
  {
    echo
    for n in "${notes[@]}"; do echo "> $n"; done
  } >>"$out_dir/comment.md"
fi
# Fork pull requests: the contributor's receipt and the bundle for the
# comment workflow; the fork's comment replaces the plain report.
if [[ -n "${PR_HEAD_REPO:-}" && "$PR_HEAD_REPO" != "${GITHUB_REPOSITORY:-}" ]]; then
  output fork true
  echo "::group::contributor receipt"
  if bundle=$(bash "$GITHUB_ACTION_PATH/scripts/action/contributor.sh" "$base" "$out_dir"); then
    output bundle-dir "$(dirname "$bundle")"
    qedseal --json comment --from "$bundle" --pr "$PR_NUMBER" --head-sha "$(jq -r .headSha "$bundle")" --out "$out_dir/comment.md" >/dev/null ||
      echo "::warning title=QEDseal::could not render the fork comment; the plain report is in the job summary"
  else
    echo "::warning title=QEDseal::could not write the pull request bundle; the comment workflow will have nothing to post"
  fi
  echo "::endgroup::"
fi
cat "$out_dir/comment.md" >>"$GITHUB_STEP_SUMMARY"

verdict=$(jq -r .verdict "$out_dir/report.json")
weakenings=$(jq -r .weakenings "$out_dir/report.json")
refused=$(jq '[.claims[] | select(.verdict == "refused")] | length' "$out_dir/report.json")
output verdict "$verdict"
output receipt "$receipt"
output badge-url "$(jq -r .badgeUrl "$out_dir/report.json")"
output comment-file "$out_dir/comment.md"

read -r decision reason <<<"$(decide "${INPUT_FAIL_ON:-weakened,refused}" "$verdict" "$weakenings" "$refused" "$run_code")"
if [[ "$decision" == fail ]]; then
  output fail true
  output fail-reason "QEDseal: $reason (fail-on: ${INPUT_FAIL_ON:-weakened,refused})"
else
  [[ "$verdict" == could-not-tell ]] && echo "::warning title=QEDseal::could not tell; see the job summary"
  output fail false
fi
exit 0
