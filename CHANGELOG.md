# Changelog

All notable changes to QEDseal are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## [0.1.0] - 2026-12-20

The first release. QEDseal checks the TypeScript and JavaScript functions an AI agent changed, says how strong the evidence is, refuses weakened evidence, and signs a receipt anyone can re-check.

### Added

- `qedseal run` runs an assurance ladder on the functions changed between a base ref and HEAD. T0 is `tsc --noEmit` and ESLint on the changed files, T1 the project's own tests, and T2 the human-approved fast-check properties (fixed seed) plus Stryker mutation testing of the function's own lines, with an 80% threshold by default.
- Every claim carries a tier and a spec label (S0 no spec, S1 not approved, S2 reviewed, S3 approved and signed), shown together as `T2/S3`. Verdicts are accepted, refused or could-not-tell, with exit codes 0, 1 and 3. A timeout or crashed tool is always could-not-tell.
- Weakening detection between base and head. Deleted, removed or skipped tests (including a new `.only`), removed or loosened assertions, changed or removed spec properties, lower run counts, new `as any`, `@ts-ignore`, `@ts-expect-error`, `@ts-nocheck` and `eslint-disable`, a lower mutation score than the base commit's receipt, and weakened config (a newly trusted approval key, a lower threshold or run count, a different adapter) all refuse the run.
- Specs live next to the code in `*.qed.ts` files written with `defineSpec`. `qedseal spec draft` adds an entry that fails until it is filled in. `qedseal spec approve` signs a spec with the human's passphrase-protected approval key and only works in an interactive terminal, never through MCP.
- `qedseal receipt` writes a receipt, an in-toto Statement in a DSSE envelope signed with a local Ed25519 key, that pins the commit and every changed file by digest. Tool output is passed through a redaction filter, and child tools never receive secrets from the environment. `--sarif` also writes a SARIF 2.1.0 report.
- `qedseal verify` checks the signer against the receipt keys trusted by `qedseal.config.json` at the receipt's commit (or `--trust-key`), checks every subject digest, then re-runs all claims in a clean worktree with the receipt's settings and compares every verdict, tier, label and mutation score.
- `qedseal view` serves a local page for a receipt with every claim's tier and spec label, the weakening findings, the signer and a re-check button. `--html` writes it as a static file.
- `qedseal mcp` serves `qedseal_init`, `qedseal_scope`, `qedseal_spec_list`, `qedseal_spec_draft`, `qedseal_run`, `qedseal_explain`, `qedseal_receipt` and `qedseal_verify` over stdio. There is no approve tool.
- `qedseal init` detects the project through its adapter, writes `qedseal.config.json`, creates the receipt key, offers to create the approval key in a terminal, and with `--agents-md` adds a QEDseal block to AGENTS.md. `qedseal scope` and `qedseal doctor` report what changed and what QEDseal sees.
- Every command takes `--json`, and every error has a fixed `kind` and the next command to run.
- Adapter protocol v0, newline-delimited JSON over stdio, so any language can be added as a separate process. The TypeScript adapter ships as `@qedseal/typescript`.
- An Agent Skill (`skills/qedseal/SKILL.md`), the trust model, the receipt format and the adapter protocol are documented in `docs/`.
- Distribution as the `qedseal` npm package with prebuilt binaries for macOS (arm64, x64), Linux (x64, arm64) and Windows (x64), the `qedseal` crate, and binaries on the GitHub release.

### Known limitations

- Receipts are signed with a local key only. Sigstore keyless signing is not in this release.
- Windows binaries are built but the end-to-end tests run on Linux and macOS only.
