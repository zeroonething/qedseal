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
