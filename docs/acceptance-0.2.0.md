# 0.2.0 acceptance run

The GitHub Action and Sigstore keyless signing, checked on a real public
repository, [zeroonething/qedseal-demo](https://github.com/zeroonething/qedseal-demo),
on 2026-12-20. The demo is the example pricing library from `fixtures/example-repo`
with `qedseal init --github` run on it and a workflow that uses the action
(pinned to a commit of this repository's `feat/0.2.0` branch, because the
organization requires actions pinned to a full commit SHA). Its `main` branch has
a ruleset that requires the `qedseal` check.

The demo's specs are not approved by a human, so every claim is `S1` and stops at
T1. That is the honest label: approval is a terminal step with the human's
passphrase, which neither the action nor an agent can take.

## A clean pull request passes

[Pull request #1](https://github.com/zeroonething/qedseal-demo/pull/1) rewrites
`clamp` as `Math.min(Math.max(x, lo), hi)`.

- The `qedseal` check passed and the pull request is mergeable (merge state
  `CLEAN`).
- The comment shows `QEDseal: T1/S1 accepted`, the claim
  `clamp | src/pricing.ts:17 | T1/S1 | accepted`, the signer
  `Sigstore keyless, identity https://github.com/zeroonething/qedseal-demo/.github/workflows/qedseal.yml@refs/pull/1/merge`
  and a link to its Rekor log entry.
- The branch was pushed three times; the pull request has exactly one QEDseal
  comment, updated in place.

## A second machine re-checks the CI receipt

The receipt from the first run (commit `b8e7019`, the pull request's merge
commit) was downloaded from the workflow artifact and verified on a Mac with no
QEDseal keys:

```text
$ qedseal verify b8e7019bd09dfc0e833b5e5cb181bc28fe70a716.json --deps-from .
signature valid, 1 subject digest(s) match, and a clean re-run gave the same verdicts (accepted)
signer: https://github.com/zeroonething/qedseal-demo/.github/workflows/qedseal.yml@refs/pull/1/merge (trusted by qedseal.config.json at b8e7019bd09d)
verify: accepted
```

## A pull request that weakens evidence is blocked

[Pull request #2](https://github.com/zeroonething/qedseal-demo/pull/2) changes
`applyDiscount` to round discounts down, adds `as any`, and deletes the
assertion that would have caught it.

- The `qedseal` check failed and the pull request is `BLOCKED`;
  `gh pr merge 2 --merge` refuses it.
- The comment shows `QEDseal: --/S1 refused` and lists both weakenings:
  `assertion-removed` at `src/pricing.test.ts:34` and `type-escape-added` at
  `src/pricing.ts:44`.
- The receipt is still signed keylessly and logged in Rekor, so the refusal is
  as re-checkable as an acceptance.

## Keyless signing and tamper checks in CI

The `sigstore-produce` job in this repository's CI signs a fixture receipt with
the workflow's OIDC identity, then checks, against the live Sigstore services:
a trusted workflow verifies; no trust, a different workflow, a receipt whose
payload was swapped, and a bundle with a damaged signature are each refused
(exit 1). `sigstore-verify` re-checks the same receipt on macOS. Both pass on
every push and same-repository pull request.

## Time

Action step on the demo (GitHub-hosted `ubuntu-latest`), with qedseal built
from source because 0.2.0 was not on npm yet: 146 s for the clean pull request
and 193 s for the weakening one; most of that is `cargo build`. The ladder itself
takes seconds on this project (3.7 s per function locally in 0.1.0's acceptance
test).
