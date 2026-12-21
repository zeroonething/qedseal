# Changelog

All notable changes to QEDseal are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## [0.6.0] - 2026-12-21

QEDseal now covers 16 languages. Go, Rust, Java, Kotlin, C#, PHP, Ruby, C, C++, Scala, Swift, Dart and Elixir get the same loop as TypeScript and Python, through adapters built into the `qedseal` binary, so there is nothing extra to install from a registry. Each one runs your own compiler, linters and tests, your property library or QEDseal's own property runner, and one shared mutation engine, so a `T2/S3` means the same thing in every language.

### Added

- Built-in adapters for Go, Rust, Java, Kotlin, C#, PHP, Ruby, C, C++, Scala, Swift, Dart and Elixir, run as `qedseal adapter <language>` over adapter protocol v0 ([docs/languages](docs/languages/README.md)). `qedseal init` picks one from go.mod, Cargo.toml, pom.xml, build.gradle, *.csproj, composer.json, Gemfile, CMakeLists.txt, build.sbt, Package.swift, pubspec.yaml or mix.exs, and `qedseal init --adapter <language>` chooses one by hand.
- T0 runs each language's compiler and the linters the project configures (golangci-lint, clippy, Checkstyle, SpotBugs, detekt, ktlint, .NET analyzers, PHPStan, Psalm, RuboCop, Standard, Sorbet, Steep, clang-tidy, scalafmt, scalafix, SwiftLint, dart analyze, Credo). T1 runs the project's tests.
- Specs in these languages are ordinary test files in the language's test layout, read through marker comments (`qedseal: property <function> "<name>"`, `qedseal: runs=N t4=<function>`, `qedseal: proof <function>`, `qedseal: t5 <function> args=<types> requires=<precondition>`). Properties use rapid, proptest, jqwik, FsCheck, ScalaCheck or StreamData with the run's seed and run count, and in PHP, Ruby, C, C++, Swift and Dart QEDseal's own property runner, where a property is a plain function returning true or false and QEDseal generates its inputs from the seed for the types the marker declares.
- One mutation engine for the built-in languages. It mutates only the function's own lines (operators, negations, branch conditions, emptied `if` bodies, returned values, `min` and `max`, booleans and integer literals), picks up to 24 mutants from the seed (`adapterConfig.mutationMaxMutants`), builds and tests each in a temporary copy of the repository, and leaves mutants that do not compile out of the score.
- T4 with Kani for Rust and CBMC for C, for functions whose spec opts in with a proof harness. Accepted only when every check is proven. A failing input is refused, and an unwinding bound is could-not-tell. C code that calls `exit()` or `abort()` on some input is refused, since CBMC on its own would call that path proved.
- T5 for Go, Rust (Dafny's Rust backend is beta), Java, Kotlin, Scala and C#. QEDseal translates the approved model with Dafny and runs a generated harness that compares the shipped function with the model on seeded inputs, skipping inputs outside the marker's `requires=`.
- Weakening rules for every built-in language from one table: tests removed or skipped (`t.Skip`, `#[ignore]`, `@Disabled`, `Skip =`, `markTestSkipped`, `xit`, `GTEST_SKIP`, `DISABLED_`, `ignore(...)`, `XCTSkip`, `skip:`, `@tag :skip`), skipped or disabled classes, groups and modules around a test, build constraints and `#if 0`, commented-out tests, fewer or looser assertions, approved properties, proofs or T4 and T5 opt-ins changed or removed, a lower `runs=`, and lint suppressions and type escapes added (`//nolint`, `#[allow]`, `@SuppressWarnings`, `#pragma warning disable`, `@phpstan-ignore`, `rubocop:disable`, `NOLINT`, `@nowarn`, `swiftlint:disable`, `// ignore:`, `credo:disable`, `unsafe`, `interface{}`, `dynamic`, `mixed`, `T.untyped`, `asInstanceOf` and more).
- A properties run counts only when it can show that every approved property ran, by name or count from the test runner's report or by a completion line from QEDseal's runner. A filter that matches no test, or shipped code that exits the process with 0, is could-not-tell.
- `qedseal spec draft` writes a placeholder in each language's spec layout that fails on purpose, and `qedseal doctor` names the toolchain pieces a built-in adapter is missing. A missing compiler, build tool or library is could-not-tell with what to install.
- `qedseal init` adds `DefaultItemExcludes` for `*.qed.cs` to Directory.Build.props in C# projects, so specs never compile into a shipped assembly.
- The GitHub Action sets up the toolchain a project's adapter needs when the runner lacks it (Go, Java, sbt, .NET, PHP, Ruby, Elixir, Dart, Swift), plus goimports for Go T5 models, Kani for Rust T4 proofs and CBMC for C T4 proofs, and fetches dependencies that live inside the project (Composer, Bundler, Mix, pub).
- Fixtures for every language in `fixtures/example-<language>`, each tested end to end in CI with its toolchain.
- The README is rewritten, with an architecture diagram, the ladder figure, the run flow, the pull request sequence and a language and framework table.

### Changed

- Child tools also receive the environment variables that locate toolchains (JAVA_HOME, GOPATH, CARGO_HOME, DOTNET_ROOT, GEM_HOME and the like). Tokens and cloud credentials are still dropped.

### Known limitations

- PHP, Ruby, C, C++, Swift, Dart and Elixir have no T5, because Dafny cannot translate to them (C++ lacks unbounded integers). C++ and most other languages have no T4 yet.
- QEDseal's property runner and the T5 harnesses generate ints, bools and lists of ints. Other input types need a property library where the language has one.
- Mutation testing rebuilds the project for each mutant, so JVM, .NET, Scala and Swift projects take minutes per function. Lower `adapterConfig.mutationMaxMutants` or raise `settings.stepTimeoutMs` when it runs out of time, which is reported as could-not-tell.
- Some mutants cannot be killed because they do not change behaviour, which is why the threshold stays at 80%.
- The C and C++ build commands use `sh`, so on Windows they need Git Bash or WSL. The end-to-end tests run on Linux and macOS.

## [0.5.0] - 2026-12-21

T5 is here. A critical function can have a Dafny model beside it that Dafny proves against its contract, and QEDseal checks the shipped TypeScript or Python function gives the same results as the proven model. A claim that gets there reads `T5/S3`. The proof covers the model, and the differential test is what ties it to the shipped code, so read it that way.

### Added

- T5 with Dafny ([docs/dafny.md](docs/dafny.md)). A spec opts a function in with `t5: { name: <arguments generator> }` in defineSpec's options, or `define_spec(t5={"name": <strategy>})` in Python, and its model lives beside the source as `<source>.qed.dfy`. A human approves the model like a spec, with `qedseal spec approve <file>.qed.dfy`. QEDseal runs `dafny audit` and `dafny verify` on it, translates it to JavaScript or Python, and the adapter's new `differential` step (T3) compares the shipped function with the model on the generated arguments, with the run's seed. T5 runs only after T0 to T2 (and T4 when opted in) passed and when both the spec and the model are approved.
- An `assume`, `{:axiom}`, `{:verify false}`, `{:extern}` or a bodyless lemma or function in a model refuses T5, even in an approved model. Adding one between base and head is a new `proof-escape-added` weakening. Deleting a model or dropping a T5 opt-in is a weakening too.
- Dafny time outs and resource limits are could-not-tell, as is a missing Dafny. The Dafny version goes into the receipt's tool versions, and the model the proof used is a sha256 subject, so a model changed afterwards fails `qedseal verify`.
- `qedseal.config.json` takes an optional `dafny` block (`command`, `timeLimitS`, default `["dafny"]` and 30 s). A changed command or a lower time limit is a `config-weakened` finding.
- `qedseal spec draft --function <name> --t5` (and the MCP tool's `t5` flag) writes a model placeholder that fails on purpose. `qedseal doctor` checks Dafny when the repository has a model.
- The adapter protocol gains an optional `differential` method. The TypeScript adapter (which now ships `bignumber.js` for Dafny's JavaScript output) and the Python adapter implement it.
- The GitHub Action installs Dafny when the repository has a `*.qed.dfy` model and caches it. New input `dafny-version` (default 4.11.0).

### Changed

- T3 now means differential or fuzz testing against a reference, and the comment, viewers, Agent Skill and AGENTS.md block explain T3 and T5.

### Known limitations

- T5 covers top-level functions whose arguments and results are ints, bools and sequences of them. Methods and other types are could-not-tell.
- The proof covers the model, and the differential test samples the shipped function on the spec's generated inputs. Behaviour the model does not describe, such as NaN or fractions when the model uses `int`, is not covered.
- Dafny has no Linux ARM release, so on those runners T5 is could-not-tell. Re-checking a T5 receipt needs Dafny on that machine.
- T6 (an export to Lean or AnTT) is not in this release.

## [0.4.1] - 2026-12-21

Published receipts from the default branch now verify with no extra setting.

### Fixed

- On a push, the GitHub Action checks what the push changed: the base is the commit before the push (`github.event.before`), and the config's `baseRef` only for a new branch. In 0.4.0 a push to the default branch was compared with itself, so its published receipt covered no files and `qedseal verify` refused it. If you set `base: ${{ github.event.before }}` as a workaround, you can drop it.
- Every receipt now includes `qedseal.config.json` as a subject, so a Sigstore signature always has a file to bind to, even when nothing else changed. Earlier receipts still verify.
- `qedseal verify --repo` and `qedseal fetch` work with a relative `QEDSEAL_HOME`.
- The fork pull request comment's re-check command no longer ends with a stray space.

## [0.4.0] - 2026-12-21

Receipts go public. A repository publishes its receipts on a branch of its own, anyone can look them up by owner/repo on a hosted viewer and check them in the browser, and pull requests from forks can arrive with a receipt their author signed.

### Added

- `qedseal publish` writes a receipt and `index.json` to the repository's orphan `qedseal-receipts` branch, without touching the working tree. One entry per commit, newest first; publishing a commit again replaces its entry. The layout and the index schema are in [docs/receipt-registry.md](docs/receipt-registry.md).
- The GitHub Action's `publish: true` publishes the signed receipt on pushes to the default branch (never from pull requests), retrying when another job pushed first, and links it in the job summary. New output `published-url`.
- The hosted viewer at https://zeroonething.github.io/qedseal/: open `#/owner/repo` to list a repository's published receipts with their verdicts and tier/spec pairs, and open one to see every claim, the tiers run and not run, and weakened evidence. It re-checks the receipt in the browser: the signature, the Sigstore certificate chain, the Rekor inclusion proof and checkpoint, the signer against the repository's `qedseal.config.json` at that commit, and every file digest against GitHub. It says plainly that this is a signature check, not a re-run, and gives the command for the full re-run. See [docs/hosted-viewer.md](docs/hosted-viewer.md).
- `qedseal verify --repo owner/repo <commit|latest>` and `qedseal fetch` get a published receipt and the repository over git and verify it on any machine. MCP tool `qedseal_fetch_receipt`.
- Contributor receipts for fork pull requests. `qedseal verify --contributor` checks a receipt whose signer the repository does not trust: the signature against the key or certificate in the receipt, the file digests, and a clean re-run, and reports the signer as untrusted. On a fork pull request the action finds the receipt the contributor committed, reports it as stale when code changed after it, runs the ladder as usual, and leaves a bundle for a separate comment workflow ([docs/qedseal-comment.yml](docs/qedseal-comment.yml), using `zeroonething/qedseal/comment@v0`) that posts the comment without running any pull request code.
- `qedseal receipt --sign sigstore` outside CI logs you in to Sigstore in a browser (or with a pasted code when `QEDSEAL_SIGSTORE_OOB=1`), so a contributor can sign with their own identity.
- `qedseal view` prints the hosted link of a published receipt.

### Changed

- The pull request comment escapes Markdown and HTML in text that comes from tools, so a function name or test message can't add links, images or formatting.
- `qedseal verify` reports `signerTrusted`, false only for a contributor's receipt.

### Known limitations

- The browser check doesn't check the Sigstore signed certificate timestamp or RFC 3161 timestamps, and doesn't recompute Rekor's envelope hash; `qedseal verify` checks the certificate timestamp. The viewer lists each of these as not checked.
- The hosted viewer reads public repositories only.
- A fork pull request's CI run uses the workflow file from the fork, so a malicious fork can make its own check pass. Require approval for workflows from outside contributors.

## [0.3.1] - 2026-12-20

The pip install that 0.3.0 promised. PyPI refused the name `qedseal` as too similar to an existing project, so 0.3.0 reached npm, crates.io and GitHub but not PyPI.

### Changed

- The CLI's PyPI package is `qedseal-cli`. `pip install qedseal-cli "qedseal-python[all]"` gives you the `qedseal` command and the Python adapter with no Node. Nothing changed in the CLI or the adapters.

## [0.3.0] - 2026-12-20

QEDseal now checks Python. Python developers get the same loop as TypeScript, installed with pip and no Node, plus a first tier above T2, an opt-in CrossHair check that covers every path.

### Added

- The Python adapter, `qedseal-python` on PyPI. T0 is mypy and ruff or flake8 when the project uses one, T1 pytest, and T2 the approved Hypothesis properties (fixed seed, no example database) plus mutmut on the function's own lines, run in a temporary copy so nothing is written into the project. Python 3.11 or newer. See [docs/python-adapter.md](docs/python-adapter.md).
- Python specs. A `*.qed.py` file beside the module declares properties with `spec = define_spec(...)` and `@spec.property("function", **strategies)` on annotated functions whose body asserts. `qedseal spec draft` writes a Python draft that fails until real properties replace it, and approval works as for TypeScript.
- T4 for Python. A function whose approved spec lists it in `define_spec(t4=[...])` gets a CrossHair check of its properties after T2 passed. It is accepted only when CrossHair explored every path, refused with the counterexample when it found one, and could-not-tell when it ran out of time or met something it can't model. Adapter protocol v0 gains the optional `t4` method, and adapters without it keep working.
- The core reads Python. Changed-function scope (`def`, `async def`, decorated functions, `Class.method`), spec discovery and weakening detection all handle `.py` files. Python weakening rules cover deleted or loosened `assert`, `self.assert*` and `pytest.raises`, removed or skipped tests (`@pytest.mark.skip`, `skipif`, `xfail`, `unittest.skip`, `pytestmark`, `pytest.skip()`, `self.skipTest()`), new `Any`, `# type: ignore`, `# noqa` and `# pylint: disable`, removed or changed properties, lower `num_runs` or `max_examples`, and a dropped T4 opt-in.
- Platform wheels of the CLI for PyPI, for Linux (x64, arm64), macOS (arm64, x64) and Windows (x64). They reached PyPI in 0.3.1, as `qedseal-cli`.
- `qedseal init` picks the Python adapter for Python projects and runs it through `uv run` or `poetry run` when the project locks its environment with them. `qedseal init --adapter typescript|python` chooses explicitly.
- The GitHub Action installs `qedseal-python` of its own version for Python projects.
- `qedseal verify --deps-from` links a `.venv` as well as `node_modules`.
- A Python example fixture with end-to-end tests, and CI jobs for the adapter on Python 3.11 and 3.13 and for the PyPI wheels.
- The README says what the name means.

### Changed

- A tier no adapter offers (T3 today) no longer stops the climb, so a claim can read `T4/S3`. The label, the viewer and the pull request comment then say `T3 not run`. T0 to T2 still always run and must pass.

### Fixed

- A skipped step beside an accepted one in the same tier no longer blocks the tier. Before, a project with no lint command got no tier at all even when its type check, tests and properties passed.
- The TypeScript adapter's protocol test no longer fails at random. Two test files rebuilt `dist/` at the same time, so one could start a half-written adapter.

### Known limitations

- mutmut 3 does not run on native Windows, so the Python mutation step is could-not-tell there.
- CrossHair often runs out of time on functions with loops over strings or large structures. That is reported as could-not-tell, which is why T4 is opt-in.
- There is no T3 (fuzzing or differential testing) in any adapter yet.

## [0.2.0] - 2026-12-20

QEDseal moves to the merge gate. A GitHub Action checks every pull request, comments the result, and blocks weakened evidence, and receipts made in CI are signed keylessly with Sigstore so anyone can check them without a key of ours.

### Added

- The QEDseal GitHub Action (`uses: zeroonething/qedseal@v0`, `action.yml` at the repository root). It installs the qedseal release matching the action, runs the ladder against the pull request's base, signs a receipt, writes the job summary, posts one comment that it updates on every push, uploads the receipt and a SARIF report, and fails the check on the outcomes in `fail-on` (weakened and refused by default; could-not-tell is a warning). See [docs/github-action.md](docs/github-action.md).
- Sigstore keyless signing. `qedseal receipt --sign auto|local|sigstore` (default `auto`) signs with Sigstore when a CI OIDC token is available: a Fulcio certificate for the workflow identity, a DSSE envelope over the statement, and a Rekor transparency-log entry. The bundle, identity and issuer go in the receipt's signer, so receipt format v0 is unchanged. The MCP `qedseal_receipt` tool takes `sign` too.
- `qedseal verify` checks Sigstore receipts: the certificate chain to the Sigstore trust root (fetched through TUF, or the built-in copy with `--offline`), the SCT, the Rekor inclusion proof, the DSSE signature, that the receipt shows exactly what the bundle signed, and that the certificate's workflow is trusted by `trustedIdentities` in `qedseal.config.json` at the receipt's commit or by `--trust-identity`.
- `qedseal init --github` trusts the repository's QEDseal workflow (`--workflow`, `--github-repo` to override).
- `qedseal report [receipt] --format markdown|json` renders a run or receipt as the pull request comment: a badge with the weakest tier/spec label and the verdict, a row per claim, weakening findings with file and line, the signer and Rekor entry, and how to re-check. It never says just "verified".
- `qedseal doctor` reports which signing `auto` would use.
- release.yml moves the `v0` tag to each latest 0.x release.
- A public demo, [zeroonething/qedseal-demo](https://github.com/zeroonething/qedseal-demo), where a clean pull request passes and one that weakens evidence is blocked.

### Changed

- Dependency updates: TypeScript 7 for building the adapter, typescript-eslint, @types/node, tsx, getrandom, and CI actions. The adapter's protocol test no longer pins the TypeScript version.

### Known limitations

- Keyless signing needs a CI OIDC token; it is tested with GitHub Actions only. Fork pull requests get no token, so their runs are reported unsigned in the job summary with no comment.
- Sigstore receipts that are fetched for verification need the network for the TUF trust root unless `--offline` is given; local-key receipts verify offline as before.
- Windows binaries are built but the end-to-end suites run on Linux and macOS only.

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
