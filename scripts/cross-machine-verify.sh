#!/usr/bin/env bash
# Cross-machine receipt check, used by CI.
#
#   produce <dir>  build the example fixture repo with an approved spec and an
#                  agent change, run the ladder, sign a receipt, and pack the
#                  repo (with its .git and the receipt) into <dir>/repo.tar.
#   verify <dir>   unpack <dir>/repo.tar on another machine and run
#                  `qedseal verify` on the receipt: signature, subject digests,
#                  and a clean re-run that must give the same verdicts.
#
# Both halves are ignored tests in crates/qedseal/tests/acceptance.rs, so the
# same code runs locally: QEDSEAL_XM_DIR=/tmp/xm cargo test --test acceptance -- --ignored cross_machine
set -euo pipefail
mode=${1:?usage: cross-machine-verify.sh produce|verify <dir>}
dir=${2:?usage: cross-machine-verify.sh produce|verify <dir>}
mkdir -p "$dir"
export QEDSEAL_XM_DIR
QEDSEAL_XM_DIR=$(cd "$dir" && pwd)
case "$mode" in
  produce) cargo test --locked --test acceptance -- --ignored --exact cross_machine_produce --nocapture ;;
  verify) cargo test --locked --test acceptance -- --ignored --exact cross_machine_verify --nocapture ;;
  *) echo "unknown mode: $mode" >&2; exit 2 ;;
esac
