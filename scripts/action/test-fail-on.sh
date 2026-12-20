#!/usr/bin/env bash
# Tests for the action's fail-on and signing decisions (scripts/action/lib.sh).
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
# shellcheck source=scripts/action/lib.sh
source "$here/lib.sh"

failures=0
check() {
  local want=$1 got=$2 what=$3
  if [[ "$got" != "$want"* ]]; then
    echo "FAIL $what: want '$want...', got '$got'"
    failures=$((failures + 1))
  else
    echo "ok   $what"
  fi
}

# decide <fail-on> <verdict> <weakenings> <refused-claims> <run-exit-code>
check pass "$(decide weakened,refused accepted 0 0 0)" "accepted passes"
check fail "$(decide weakened,refused refused 2 0 1)" "weakened fails by default"
check fail "$(decide weakened,refused refused 0 1 1)" "refused fails by default"
check pass "$(decide weakened,refused could-not-tell 0 0 3)" "could-not-tell passes by default"
check pass "$(decide weakened refused 0 1 1)" "refused passes with fail-on weakened"
check fail "$(decide weakened refused 1 1 1)" "weakened fails with fail-on weakened"
check pass "$(decide refused refused 2 0 1)" "weakening alone passes with fail-on refused"
check fail "$(decide refused refused 1 1 1)" "a refused claim fails with fail-on refused"
check fail "$(decide 'weakened, refused, could-not-tell' could-not-tell 0 0 3)" "could-not-tell fails when listed (spaces allowed)"
check pass "$(decide none refused 3 2 1)" "none never fails"
check fail "$(decide none accepted 0 0 2)" "a usage error always fails"

# resolve_signing <signing> <private> <oidc> <receipt-key given>
check sigstore "$(resolve_signing auto false true false)" "auto in a public repo with OIDC: sigstore"
check local "$(resolve_signing auto true true true)" "auto in a private repo: local, no Rekor upload"
check local "$(resolve_signing auto true false false)" "auto in a private repo without a key: local (one-off key)"
check skip "$(resolve_signing auto false false false)" "auto in a fork PR: not signed"
check local "$(resolve_signing auto false false true)" "auto without OIDC but with a key: local"
check sigstore "$(resolve_signing sigstore true true false)" "explicit sigstore"
check local "$(resolve_signing local false true false)" "explicit local"
check skip "$(resolve_signing bogus false true false)" "unknown mode is reported"

if ((failures)); then
  echo "$failures check(s) failed"
  exit 1
fi
echo "all action decision checks passed"
