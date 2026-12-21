# Contributing to QEDseal

Thanks for helping. Bug reports, weakening tricks QEDseal misses, new language
adapters and code are all welcome.

## Reporting a missed weakening or a wrong verdict

Open an issue with the base and head versions of the file (or a small repro
repo), the command you ran, and the JSON from `qedseal run --json`. A change
that weakens evidence without QEDseal noticing is the most useful report this
project gets.

## Development

You need stable Rust (1.90 or newer), Node 22.12 or newer, and git.

```sh
npm ci                                       # the TypeScript adapter and the fixture's tools
npm run build -w @qedseal/typescript
npm test -w @qedseal/typescript
cargo test                                   # unit, integration and end-to-end tests
cargo clippy --all-targets -- -D warnings
cargo fmt --all --check
```

The Rust end-to-end tests drive the real TypeScript adapter against the example
fixture in `fixtures/example-repo`, so build the adapter first. Nothing in the
test suite needs the network or any credential.

The T5 tests need Dafny 4.11.0 on your `PATH` (see [docs/dafny.md](docs/dafny.md)).
Without it they print a note and pass. CI sets `QEDSEAL_REQUIRE_DAFNY=1`, which
makes a missing Dafny fail them.

The built-in language adapters are tested end to end in
`crates/qedseal/tests/native_e2e.rs`, one test per fixture in
`fixtures/example-<language>`. Each needs that language's toolchain and is
skipped with a note when it is missing, so install the ones you work on. CI
runs one job per language with `QEDSEAL_REQUIRE_NATIVE=<language>`, which makes
a missing toolchain fail, and the main job sets `QEDSEAL_SKIP_NATIVE=1`. These
tests fetch dependencies the fixtures declare (Composer, Mix, pub, Maven,
Gradle, NuGet, crates.io) the first time.

Keep changes small and focused and add a test for any behaviour you change. Two
rules matter more than the rest. A claim must never be stronger than what its
tier proves, and nothing an agent can reach (MCP, the CLI without a terminal,
files in the repo) may approve a spec.

## Writing an adapter for another language

An adapter is any program that speaks the protocol in
[docs/adapter-protocol.md](docs/adapter-protocol.md). It does not have to be
written in Rust or live in this repository. Point `adapter.command` in
`qedseal.config.json` at it and the core works unchanged.

To add a language to the `qedseal` binary itself, add it to `Lang` in
`crates/qedseal/src/core/syntax.rs` with its tree-sitter grammar, its spec and
test paths in `spec/native.rs`, its weakening table in `weaken/native.rs`, and a
`Toolchain` in `crates/qedseal/src/native/`. The mutation engine, the property
runner and the protocol loop are shared. Add a fixture and a case in
`native_e2e.rs`, and a matrix entry in CI's languages job.

## Pull requests

Open pull requests against the `develop` branch. CI runs the adapter tests, the
Rust tests on Linux and macOS, clippy, fmt, a Windows build, and a cross-machine
check where a receipt made on Linux is verified on macOS.

## Releases

Releases run themselves from `main`. To cut one:

1. On `develop`, set the new `version` in `Cargo.toml` (run `cargo build` so
   `Cargo.lock` follows), in `npm/qedseal/package.json` (and its
   `@qedseal/*` dependency versions), and in `adapters/typescript/package.json`,
   then add its section at the top of `CHANGELOG.md`.
2. Open a pull request from `develop` to `main` titled "Release X.Y.Z" and merge
   it with a merge commit once CI is green.

`release.yml` then tags the release on `main`, builds the binaries, creates the
GitHub release with the CHANGELOG section and a Contributors section, and
publishes `qedseal`, `@qedseal/cli-*` and `@qedseal/typescript` to npm with
provenance and the `qedseal` crate to crates.io. Each publish is skipped with a
warning until its credential exists (`NPM_TOKEN` in the `npm` environment,
`CARGO_REGISTRY_TOKEN` in the `crates-io` environment, or trusted publishing),
and a rerun of the workflow finishes whatever was skipped.

## Sign-off

Every commit must be signed off, which certifies that you wrote the change or
otherwise have the right to submit it under the project's license, as described
in the [Developer Certificate of Origin](https://developercertificate.org/).

```sh
git commit -s -m "Detect skipped tests inside describe.each"
```

## License

By contributing, you agree that your contributions are licensed under the
Apache License 2.0, as the project is.
