# QEDseal

Signed, re-checkable receipts for code your AI agent wrote.

[![CI](https://github.com/zeroonething/qedseal/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/zeroonething/qedseal/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/zeroonething/qedseal?label=release)](https://github.com/zeroonething/qedseal/releases/latest)
[![npm](https://img.shields.io/npm/v/qedseal?label=npm)](https://www.npmjs.com/package/qedseal)
[![crates.io](https://img.shields.io/crates/v/qedseal?label=crates.io)](https://crates.io/crates/qedseal)
[![PyPI](https://img.shields.io/pypi/v/qedseal-cli?label=PyPI)](https://pypi.org/project/qedseal-cli/)
[![GitHub Action](https://img.shields.io/badge/GitHub%20Action-zeroonething%2Fqedseal%40v0-2088FF?logo=githubactions&logoColor=white)](docs/github-action.md)
[![Languages](https://img.shields.io/badge/languages-16-8250df)](#languages-and-frameworks)
[![License](https://img.shields.io/github/license/zeroonething/qedseal)](LICENSE)

AI agents write more code than anyone can read. QEDseal checks the functions an
agent changed, tells you exactly how strong the evidence is, catches the agent
when it weakens tests or specs to get a pass, and signs a receipt that anyone
can re-check on their own machine. It works the same way in 16 languages, from
TypeScript and Python to Go, Rust, Java, C# and Swift.

<p align="center">
  <img src="docs/assets/ladder.svg" alt="The QEDseal ladder, from T0 types and lint up to T6 a kernel-checked proof" width="760">
</p>

```text
$ qedseal run
T5/S3  accepted        Clamp (pricing/clamp.go:5-10)
    T0 build       accepted        `go build ./...` passed
    T0 vet         accepted        `go vet ./...` passed
    T0 lint        skipped         no linter configured (.golangci.yml or staticcheck.conf)
    T1 tests       accepted        `go test -count=1 ./...` passed
    T2 properties  accepted        3 approved properties of Clamp passed (seed 42, 200 runs each)
    T2 mutation    accepted        mutation score 85.71% for pricing/clamp.go:5-10 (6 of 7 viable mutants killed) meets the threshold of 80%
    T3 differential accepted        Clamp matched the proven model on 200 generated inputs (seed 42)
    T5 dafny       accepted        Dafny proved the model: 1 verified, 0 errors
verdict: accepted (every claim reached at least T5: a Dafny model is proven against the contract)
```

## Contents

- [How it works](#how-it-works)
- [How a claim reads](#how-a-claim-reads)
- [What it catches](#what-it-catches)
- [Languages and frameworks](#languages-and-frameworks)
- [Quick start](#quick-start)
- [On pull requests](#on-pull-requests)
- [Public receipts and outside contributors](#public-receipts-and-outside-contributors)
- [For agents](#for-agents)
- [What a receipt proves, and what it doesn't](#what-a-receipt-proves-and-what-it-doesnt)
- [Status](#status)

## The name

QED is short for quod erat demonstrandum, Latin for "which was to be
demonstrated". Mathematicians write it at the end of a proof. Here it stands for
the ladder, where an agent's "it works" has to be backed by evidence instead of
just being said. The seal is the signed receipt. It records what was actually
checked, with a pair like `T2/S3`, and it shows if anyone tampers with it.

## How it works

The core is one Rust binary. It finds the functions a change touched, checks the
diff for weakened evidence, and climbs the ladder for each function through a
language adapter. Then it signs what happened into a receipt that anyone can
re-run later.

```mermaid
flowchart LR
    dev["You or your agent<br/>CLI, MCP, Agent Skill"] --> core

    subgraph core["qedseal (one binary)"]
        direction TB
        scope["Scope<br/>changed functions"] --> weaken["Weakening check<br/>tests, specs, suppressions"]
        weaken --> ladder["Ladder<br/>T0 to T5 per function"]
        ladder --> receipt["Receipt<br/>in-toto statement, DSSE"]
    end

    ladder <-->|"adapter protocol<br/>JSON lines"| adapters

    subgraph adapters["Language adapters"]
        direction TB
        builtin["Built in<br/>Go, Rust, Java, Kotlin, C#, PHP,<br/>Ruby, C, C++, Scala, Swift, Dart, Elixir"]
        external["Packages<br/>TypeScript, JavaScript, Python"]
    end

    adapters --> tools["Your toolchain<br/>compiler, linters, tests,<br/>property libraries, Kani, CBMC"]
    ladder --> dafny["Dafny<br/>proves T5 models"]

    receipt --> sign{"Signed with"}
    sign -->|local| key["Ed25519 key"]
    sign -->|CI| sigstore["Sigstore + Rekor"]
    receipt --> out["PR comment, check, SARIF,<br/>local and hosted viewer"]
    out --> verify["qedseal verify<br/>re-runs every claim"]
```

Each run goes the same way, whatever the language.

```mermaid
flowchart TD
    A["git diff base..head"] --> B["Changed functions"]
    A --> W{"Evidence weakened?<br/>deleted test, skipped test,<br/>looser assertion, lint suppression"}
    W -->|yes| R["Run refused"]
    B --> T0["T0 compiler, types, linters"]
    T0 --> T1["T1 the project's tests"]
    T1 --> S{"Spec approved<br/>by a human?"}
    S -->|"no (S0 or S1)"| C2["Claim stops at T1"]
    S -->|"yes (S2 or S3)"| T2["T2 approved properties<br/>plus mutation testing"]
    T2 --> T4["T4 every input<br/>(opt-in)"]
    T4 --> T5["T5 Dafny proof of the model<br/>T3 differential test (opt-in)"]
    T5 --> V["Verdict and signed receipt"]
    C2 --> V
```

Every adapter speaks the same protocol
([docs/adapter-protocol.md](docs/adapter-protocol.md)), so a verdict means the
same thing in Go as it does in Ruby. For the 13 built-in languages, mutation
testing is one engine inside QEDseal, so a mutation score is comparable across
them too.

## How a claim reads

Every claim is a pair like `T2/S3`. You need both halves.

The tier says how far up the ladder the function got.

- **T0** the compiler, type checker and configured linters pass.
- **T1** the project's existing tests pass.
- **T2** properties a human approved hold on generated inputs, and mutation
  testing of the function's own lines kills at least 80% of mutants. Weak
  properties let mutants live, so T2 also tells you the spec has teeth.
- **T3** (with T5) the shipped function returned the same results as its proven
  Dafny model on generated inputs.
- **T4** (opt-in) a checker covered every input of the approved properties.
  CrossHair for Python, Kani for Rust, CBMC for C.
- **T5** (opt-in) Dafny proved a model of the function, which a human approved,
  against its contract, and T3 tied the model to the shipped code. The proof
  covers the model, not the shipped code. See [docs/dafny.md](docs/dafny.md).
- **T6** (planned) a kernel-checked proof in Lean.

The spec label says how much a human stands behind the spec.

- **S0** no spec.
- **S1** a spec nobody approved, like an agent's draft, or one edited after approval.
- **S2** reviewed by a human, unsigned.
- **S3** approved and signed by a human.

The verdict is `accepted`, `refused` or `could-not-tell`. A timeout, a crashed
tool or a missing toolchain is could-not-tell, never a pass and never a
failure. QEDseal never prints "verified" on its own.

## What it catches

Between your base branch and the change, QEDseal refuses the run when the
agent took a shortcut to get a pass. That means a test deleted or skipped, an
assertion removed or loosened (`assertEquals` to `assertNotNull`, `eq` to
`be_truthy`), an approved property changed or removed, a run count or
threshold lowered, a new approval key trusted, or a suppression added. It knows
each language's version of these, like `t.Skip` and `//nolint` in Go,
`#[ignore]` and `#[allow]` in Rust, `@Disabled` and `@SuppressWarnings` in Java,
`Skip =` and `#pragma warning disable` in C#, `markTestSkipped` and
`@phpstan-ignore` in PHP, `xit` and `rubocop:disable` in Ruby, `.skip`,
`as any` and `@ts-ignore` in TypeScript, and `pytest.skip` and
`# type: ignore` in Python.

## Languages and frameworks

| Language | Frameworks | T0 | T1 | T2 properties | T2 mutation | T4 | T5 |
| --- | --- | --- | --- | --- | --- | --- | --- |
| TypeScript, JavaScript | React, Next.js, Node, NestJS | tsc, ESLint | Vitest, Jest, any | fast-check | Stryker | | Dafny to JavaScript |
| Python | Django, Flask, FastAPI | mypy, ruff, flake8 | pytest | Hypothesis | mutmut | CrossHair | Dafny to Python |
| Go | Gin, Echo, net/http | go build, go vet, golangci-lint | go test | rapid | QEDseal | | Dafny to Go |
| Rust | Axum, Actix | cargo check, clippy | cargo test | proptest | QEDseal | Kani | Dafny to Rust (beta) |
| Java | Spring Boot, Quarkus | Maven or Gradle, Checkstyle, SpotBugs | JUnit | jqwik | QEDseal | | Dafny to Java |
| Kotlin | Spring Boot, Ktor | Gradle or Maven, detekt, ktlint | JUnit | jqwik | QEDseal | | Dafny to Java |
| C# | ASP.NET Core | dotnet build and analyzers | dotnet test | FsCheck | QEDseal | | Dafny to C# |
| PHP | Laravel, Symfony | php -l, PHPStan, Psalm | PHPUnit, Pest | QEDseal runner | QEDseal | | |
| Ruby | Rails | ruby -wc, RuboCop, Sorbet, Steep | RSpec, Minitest | QEDseal runner | QEDseal | | |
| C | CMake, Make | compiler, clang-tidy | CTest | QEDseal runner | QEDseal | CBMC | |
| C++ | CMake, Make | compiler, clang-tidy | CTest | QEDseal runner | QEDseal | | |
| Scala | Play, Pekko | sbt compile, scalafmt, scalafix | sbt test | ScalaCheck | QEDseal | | Dafny to Java |
| Swift | Vapor, SwiftPM | swift build, SwiftLint | swift test | QEDseal runner | QEDseal | | |
| Dart | Flutter | dart analyze | dart test, flutter test | QEDseal runner | QEDseal | | |
| Elixir | Phoenix | mix compile, Credo | mix test | StreamData | QEDseal | | |

Linters run only when your project configures them. "QEDseal runner" means
properties are plain functions in your language that return true or false, and
QEDseal generates their inputs from the run's seed, so there is no library to
add. Each language has its own page in [docs/languages](docs/languages/README.md)
with the spec format, what runs at each tier, and the limits.

## Quick start

You need git and your language's own toolchain. QEDseal itself is one binary.

```sh
npm install --save-dev qedseal          # Node projects
pip install qedseal-cli                 # anywhere with Python
cargo install qedseal                   # anywhere with Rust
```

Then in your repository, once, in your own terminal (it creates the approval
key a human uses to sign specs):

```sh
qedseal init --agents-md
```

`qedseal init` picks the adapter from your build files (go.mod, Cargo.toml,
pom.xml, build.gradle, *.csproj, composer.json, Gemfile, CMakeLists.txt,
build.sbt, Package.swift, pubspec.yaml, mix.exs, package.json or
pyproject.toml). After an agent changes code and commits, the loop is the same
everywhere.

```sh
qedseal run                                  # the ladder on the changed functions
qedseal spec draft --function clamp          # an agent fills in the properties
qedseal spec approve pricing/clamp_qed_test.go   # you approve, with your passphrase
qedseal run
qedseal receipt                              # writes .qedseal/receipts/<commit>.json
qedseal verify .qedseal/receipts/<commit>.json
qedseal view .qedseal/receipts/<commit>.json # a local page with every claim
```

A spec is an ordinary test in your language. Marker comments tell QEDseal which
function each property covers, so it can read the spec without running it.
Here is Go with rapid.

```go
// qedseal: runs=200
// qedseal: property Clamp "the result is within the range"
func TestQedClampWithinRange(t *testing.T) {
	rapid.Check(t, func(t *rapid.T) {
		lo := rapid.IntRange(-10000, 10000).Draw(t, "lo")
		hi := rapid.IntRange(lo, 10000).Draw(t, "hi")
		x := rapid.IntRange(-20000, 20000).Draw(t, "x")
		if got := Clamp(x, lo, hi); got < lo || got > hi {
			t.Fatalf("Clamp(%d, %d, %d) = %d", x, lo, hi, got)
		}
	})
}
```

And Ruby with the QEDseal runner, where the marker gives the input types.

```ruby
# qedseal: property clamp "values in range are unchanged" args=int(-10000..10000), int(-10000..10000), int(-10000..10000)
def qed_clamp_identity(lo, hi, x)
  return nil unless lo <= x && x <= hi # outside the precondition

  Shop::Pricing.clamp(x, lo, hi) == x
end
```

TypeScript uses `*.qed.ts` files with fast-check and Python uses `*.qed.py`
files with Hypothesis, see [docs/python-adapter.md](docs/python-adapter.md).
Every language's spec location and format is in
[docs/languages](docs/languages/README.md).

## On pull requests

```yaml
permissions:
  contents: read
  pull-requests: write # the QEDseal comment
  id-token: write # Sigstore keyless signing
steps:
  - uses: actions/checkout@v6
    with:
      fetch-depth: 0
  - uses: zeroonething/qedseal@v0
    with:
      publish: true # on default-branch pushes; needs contents: write
```

The action installs QEDseal and the toolchain your project needs (Go, Rust,
a JDK with Maven or Gradle, .NET, PHP, Ruby, CMake and CBMC, sbt, Swift, Dart,
Elixir, Node or Python), then runs the ladder on the pull request.

```mermaid
sequenceDiagram
    autonumber
    participant Dev as Developer or agent
    participant GH as GitHub
    participant Act as QEDseal Action
    participant Sig as Sigstore and Rekor
    participant View as Hosted viewer

    Dev->>GH: push a pull request
    GH->>Act: run the workflow
    Act->>Act: qedseal run on the changed functions
    Act->>Sig: sign the receipt with the workflow identity
    Sig-->>Act: certificate and transparency log entry
    Act->>GH: check, PR comment with T-tier badge, SARIF
    Note over GH: a required check blocks weakened evidence
    GH->>Act: merge, push to the default branch
    Act->>GH: publish the receipt to qedseal-receipts
    View->>GH: anyone opens owner/repo
    View->>View: checks signature, Rekor entry and digests in the browser
```

Every pull request gets a check and one comment, updated on each push, with a
badge such as `QEDseal: T2/S3 accepted`, every changed function's tier and spec
label, and any weakened evidence with file and line. In a public repository the
receipt is signed keylessly with Sigstore for the workflow's identity and
recorded in the Rekor transparency log, so there is no key to keep. Make the
check required and a pull request that weakens evidence cannot be merged. Run
`qedseal init --github` once so `qedseal verify` trusts the workflow. Setup,
inputs, private repositories and forks are in
[docs/github-action.md](docs/github-action.md). A live example is
[zeroonething/qedseal-demo](https://github.com/zeroonething/qedseal-demo).

## Public receipts and outside contributors

With `publish: true`, every receipt from your default branch lands in the
repository's own `qedseal-receipts` branch. Anyone can open them on the hosted
viewer, which checks each receipt's signature, transparency log entry, signer
and file digests in the browser.

```text
https://zeroonething.github.io/qedseal/#/<owner>/<repo>
```

Or re-check one fully, re-running every claim, on their own machine.

```sh
qedseal verify --repo <owner>/<repo> latest
```

Pull requests from forks can arrive with a receipt. The contributor runs
`qedseal run` and `qedseal receipt` in their fork and commits the receipt. CI
re-checks it without privileges and shows the contributor as an untrusted
signer, and a small comment workflow that runs no pull request code posts the
result. See [docs/hosted-viewer.md](docs/hosted-viewer.md),
[docs/receipt-registry.md](docs/receipt-registry.md) and
[docs/github-action.md](docs/github-action.md#pull-requests-from-forks).

## For agents

QEDseal is built to be driven by an agent and checked by a human.

- **MCP.** `qedseal mcp` serves `qedseal_init`, `qedseal_scope`, `qedseal_spec_list`,
  `qedseal_spec_draft`, `qedseal_run`, `qedseal_explain`, `qedseal_receipt`,
  `qedseal_verify` and `qedseal_fetch_receipt`. There is no approve tool, on purpose.
- **CLI.** Every command takes `--json`, and errors carry a fixed `kind` and the
  next command to run. Exit codes are 0 accepted, 1 refused, 2 usage, 3 could not tell.
- **Agent Skill.** [`skills/qedseal/SKILL.md`](skills/qedseal/SKILL.md).
- **AGENTS.md.** `qedseal init --agents-md` adds a short block with the rules.

For Claude Code, add it to `.mcp.json`.

```json
{ "mcpServers": { "qedseal": { "command": "npx", "args": ["qedseal", "mcp"] } } }
```

In the 0.1.0 acceptance run, Claude Code added a function, set QEDseal up,
drafted and wrote the spec, ran the ladder and wrote the receipt through MCP.
The only step a human did was the approval. Details are in
[docs/acceptance-0.1.0.md](docs/acceptance-0.1.0.md).

## What a receipt proves, and what it doesn't

A receipt is an in-toto statement in a DSSE envelope, signed with a local
Ed25519 key or, in CI, keylessly with Sigstore
([docs/receipt-format-v0.md](docs/receipt-format-v0.md)). `qedseal verify`
checks the signer (the key, or the Sigstore certificate, Rekor entry and
workflow identity) against the repository's config, checks every file digest,
then re-runs every claim in a clean checkout with the same seed and settings
and compares the results. A receipt that was edited, or signed on a machine
that lied, does not survive that.

T2 is strong evidence, not a mathematical proof. Properties are checked on many
generated inputs, not all of them, and some mutants can't be killed by any test
because they don't change behaviour, which is why the threshold is 80% and not
100%. T4 covers every input, but only for what the checker can model, and it
often runs out of time or unwinding depth on real code, which it reports as
could-not-tell. T5 proves a model, and the shipped function is only tested
against it. And QEDseal can show that a human approved a spec, not that the
spec is what you meant, so read the properties before you approve them.
[docs/trust-model.md](docs/trust-model.md) has the details.

## How fast

On the TypeScript fixture, a full ladder for one changed function (tsc, eslint,
vitest, the approved properties and mutation testing) took 3.7 s on an Apple M1
Max. Compiled languages take longer because every mutant is rebuilt, so
mutation testing is capped at 24 mutants per function by default and stops
with could-not-tell when it runs past the step timeout. Bigger projects take
longer, mostly in your own test suite and in mutation testing.

## Status

0.6.0 adds 13 languages through adapters built into the `qedseal` binary. Go,
Rust, Java, Kotlin, C#, PHP, Ruby, C, C++, Scala, Swift, Dart and Elixir get
the same loop as TypeScript and Python, with Kani and CBMC as T4 and Dafny
models for Go, Rust, Java, Kotlin, Scala and C# as T5. It builds on 0.5.0's T5
Dafny models, 0.4.0's public receipts, 0.3.0's Python support, 0.2.0's GitHub
Action and Sigstore signing, and 0.1.0's TypeScript support, local signing, the
local viewer, MCP and the Agent Skill. Not there yet are T6, fuzzing as its own
tier, and Windows end-to-end runs (Windows is built, and C and C++ need a POSIX
shell there). See [CHANGELOG.md](CHANGELOG.md).

## Install other ways

- npm. `npm install --save-dev qedseal` picks the right binary for your platform.
- pip. `pip install qedseal-cli` installs the same `qedseal` binary as a platform wheel.
- Cargo. `cargo install qedseal` builds it from source.
- Binaries for macOS, Linux and Windows are attached to each GitHub release.

TypeScript projects also need `@qedseal/typescript` from npm, and Python
projects `qedseal-python` from PyPI. Every other language's adapter is built
into the binary.

## Contributing

Issues and pull requests are welcome. [CONTRIBUTING.md](CONTRIBUTING.md) says
how to build and test, and the fixtures in [fixtures](fixtures) show a working
project for every language. Please read the
[code of conduct](CODE_OF_CONDUCT.md), and report security issues the way
[SECURITY.md](SECURITY.md) describes.

## License

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).

QEDseal is an independent project. It was inspired by the small-kernel,
re-check-everything idea behind Anthropic's AnTT proof checker, but it is not
affiliated with Anthropic and contains none of its code.
