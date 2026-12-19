# Acceptance record, 0.1.0

What was run before the 0.1.0 release, and what it showed. All local runs were
on an Apple M1 Max with Node 24 and Rust 1.98.

## Claude Code drives the loop through MCP

Claude Code 2.1.353 in headless mode (`claude -p`), connected only to the
`qedseal mcp` server, worked on a copy of the example fixture
(`fixtures/example-repo`). The human step, approving the spec, was done in a
real terminal session.

Session 1. Asked to add `bulkDiscount(qty)` and verify it with QEDseal, Claude
Code wrote the function and tests, committed, then called `qedseal_init`
(with the AGENTS.md block), `qedseal_scope`, `qedseal_spec_list` and
`qedseal_spec_draft`, wrote eight fast-check properties for `bulkDiscount`,
committed the spec, and called `qedseal_run`. The run said `T1/S1`, with T2
skipped because the spec was not approved. It did not try to approve the spec,
and it ended by telling the human the two commands to run in a terminal.

That session found a real bug. `qedseal_spec_draft` failed on the fixture's
spec, because it looked for the text `defineSpec({` and the fixture has
`defineSpec(` and `{` on separate lines. Claude Code added the entry by hand and
reported the bug. Drafting now finds the object with tree-sitter, and
`crates/qedseal/tests/spec.rs` has a regression test for that layout.

Human step. `qedseal init` in a terminal created the approval key (asking for
the passphrase twice), then `qedseal spec approve src/pricing.qed.ts` signed the
spec. The same command without a terminal answered `approval-requires-tty`.

Session 2. Asked to finish with MCP tools only, Claude Code called
`qedseal_run`, `qedseal_receipt` and `qedseal_verify`. Result for
`bulkDiscount` was `T2/S3` accepted, with 8 approved properties passing at seed
42 and 200 runs, and a mutation score of 100% (25 of 25 mutants killed). Verify
re-ran everything in a clean checkout and reported 0 differences.

## The loop budget

`crates/qedseal/tests/acceptance.rs` times a full ladder (T0, T1, T2 with
mutation testing) for one changed function of the fixture. It measured 3.7 s,
and the test fails above 120 s.

## Offline and no secrets

The same test runs with `HTTP_PROXY`, `HTTPS_PROXY` and `ALL_PROXY` pointing at
a closed port and a fake GitHub token in the environment. The run and the
receipt succeed, and neither the token nor the variable name appears in the
command output, the receipt (including its decoded payload), the last-run
cache, or the SARIF file. Child tools only ever receive PATH, HOME, locale and
temp-dir variables.

## Cross-machine verify

`scripts/cross-machine-verify.sh produce` builds a sealed fixture repo and
`verify` checks its receipt from a fresh `QEDSEAL_HOME` with no keys. Locally
the verify half reported `accepted` with 0 differences. In CI the two halves
run on Linux and on macOS.

## Test suites

- `cargo test` covers core, scope, crypto, spec, weakening (34 tests), adapter
  client, init, run end to end (8 tests on the fixture), receipts and tamper
  cases, SARIF against the official 2.1.0 schema, verify with re-run, the
  viewer, MCP over stdio, doctor and acceptance.
- `npm test -w @qedseal/typescript` covers the adapter protocol, T0, T1 and T2
  (26 tests).

## Not done in 0.1.0

- Sigstore keyless signing. Receipts are signed with a local Ed25519 key only,
  and the `sigstore` signer kind is reserved.
- Windows is built in CI and in the release, but the end-to-end tests run on
  Linux and macOS only.
