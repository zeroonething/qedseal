#!/usr/bin/env bash
# Shared helpers for the GitHub Action scripts. Sourced, never run.

# decide <fail-on> <verdict> <weakenings> <refused-claims> <run-exit-code>
# Prints "fail <reason>" or "pass". fail-on is a comma-separated list of
# weakened, refused, could-not-tell, or "none".
decide() {
  local fail_on=",${1// /}," verdict=$2 weakenings=$3 refused=$4 code=$5
  if [[ "$code" == 2 ]]; then
    echo "fail qedseal could not run (usage or setup error); see the log"
    return
  fi
  if [[ "$fail_on" == *,none,* ]]; then
    echo pass
    return
  fi
  if [[ "$fail_on" == *,weakened,* && "$weakenings" -gt 0 ]]; then
    echo "fail evidence was weakened ($weakenings finding(s))"
    return
  fi
  if [[ "$fail_on" == *,refused,* && ( "$refused" -gt 0 || ( "$verdict" == refused && "$weakenings" -eq 0 ) ) ]]; then
    echo "fail claims were refused"
    return
  fi
  if [[ "$fail_on" == *,could-not-tell,* && "$verdict" == could-not-tell ]]; then
    echo "fail qedseal could not tell"
    return
  fi
  echo pass
}

# resolve_signing <signing input> <repo private: true|false> <oidc available: true|false> <receipt key given: true|false>
# Prints sigstore, local, or "skip <reason>".
resolve_signing() {
  local signing=$1 private=$2 oidc=$3 key=$4
  case "$signing" in
    sigstore) echo sigstore ;;
    local) echo local ;;
    auto)
      if [[ "$private" == true ]]; then
        echo local
      elif [[ "$oidc" == true ]]; then
        echo sigstore
      elif [[ "$key" == true ]]; then
        echo local
      else
        echo "skip no OIDC token (fork pull requests and workflows without id-token: write get none)"
      fi
      ;;
    *) echo "skip unknown signing mode '$signing' (use auto, sigstore or local)" ;;
  esac
}

# should_publish <publish input> <event name> <ref> <default branch> <receipt path>
# Prints "yes" or "no <reason>". Receipts are published only from pushes to
# the default branch, never from pull requests or forks.
should_publish() {
  local publish=$1 event=$2 ref=$3 default_branch=$4 receipt=$5
  if [[ "$publish" != true ]]; then
    echo "no publishing is off (publish: false)"
  elif [[ -z "$receipt" ]]; then
    echo "no there is no signed receipt to publish"
  elif [[ "$event" != push ]]; then
    echo "no receipts are published only from pushes to the default branch, not from $event events"
  elif [[ "$ref" != "refs/heads/$default_branch" ]]; then
    echo "no receipts are published only from the default branch ($default_branch), not $ref"
  else
    echo yes
  fi
}

# viewer_url <owner/repo> [commit]
viewer_url() {
  local url="https://zeroonething.github.io/qedseal/#/$1"
  [[ -n "${2:-}" ]] && url="$url/$2"
  echo "$url"
}

# push_base <event name> <commit before the push>
# Prints the base for a push: the commit before it, so the run checks what the
# push changed. Prints nothing for other events and for a new branch (all
# zeros), which keep the config's baseRef.
push_base() {
  local event=$1 before=$2
  if [[ "$event" == push && -n "$before" && ! "$before" =~ ^0+$ ]]; then
    echo "$before"
  fi
}
