# Trust model

QEDseal is built on one rule. A claim is never stronger than the evidence
behind it, and the receipt says exactly how strong that evidence is. This page
says what each part of a receipt proves, what it does not prove, and what you
still have to trust.

## Every claim is a pair

A claim reads like `T2/S3`. The tier says how far up the ladder the function
got. The spec label says how much a human stands behind the spec it was
checked against. Read both halves. `T2/S1` means the properties held and the
mutants died, but nobody approved those properties, so they may not say what
you wanted.

### Tiers (how far it got)

| Tier | What passed | What it does not prove |
| --- | --- | --- |
| T0 | The project type-checks (`tsc --noEmit`, or mypy for Python) and the changed files pass the project's lint rules. | Anything about behaviour. |
| T1 | The project's existing tests pass. | That the tests cover the change, or that they were any good. |
| T2 | Every approved property held on generated inputs (fast-check, Hypothesis, rapid, proptest, jqwik, FsCheck, ScalaCheck, StreamData or QEDseal's own runner, fixed seed), and mutation testing of the function's own lines (Stryker, mutmut, or QEDseal's engine for the built-in languages) killed at least the threshold of mutants (80% by default). | That the code is correct for inputs the properties do not describe, or for a different seed. Properties are tests over many inputs, not a proof. |
| T3 | For a function opted in to T5, the shipped function returned the same results as its proven Dafny model on every generated argument tuple the spec describes (fixed seed). | That they agree on other inputs. It is a test over many inputs, not all of them. |
| T4 | A checker covered every input for a function whose spec opts in: CrossHair explored every path of every approved Python property, Kani proved a Rust proof harness, or CBMC proved a C harness, with no failing input. | Anything the properties or harnesses do not say, behaviour the checker cannot model or bound (reported as could-not-tell, not as a pass, including unwinding bounds), or the code outside the function. |
| T5 | Dafny proved the function's model (`*.qed.dfy`, approved by a human) meets its contract, with no `assume`, axiom, `{:verify false}`, extern or bodyless lemma. See [dafny.md](dafny.md). | That the shipped function is correct. The proof covers the model, and T3 is what ties the model to the shipped code. It also does not prove the contract is what you meant. |
| T6 | Reserved for kernel-checked proof. | |

A tier is reached only when it and every tier below it had at least one
accepted step and no step that was refused or could not tell. A skipped step
does not apply (lint with no linter configured, for example), and a tier with
only skipped steps stops the climb, so a skipped T2 (no approved spec) leaves
the claim at T1. T0 to T2 always run. A tier nothing ran at (T3 or T4 when the
spec does not opt in) is passed over, and the claim says so, as in
`T4/S3 (T3 not run)` or `T5/S3 (T4 not run)`. T5 needs its T3 differential step:
if the adapter has none, that step is skipped and the claim stays below T5.
T5 runs only when the model is approved too (S2 or S3).

### Spec labels (who stands behind the spec)

| Label | Meaning |
| --- | --- |
| S0 | No spec for the function. |
| S1 | A spec exists but no human approved this exact version. Agent drafts are S1, and so is any spec edited after approval. |
| S2 | A human recorded a review in a terminal, without signing it. |
| S3 | A human approved this exact version and signed it with their approval key. |

T2 runs only for S2 and S3 specs.

### Verdicts

`accepted` means the check ran and passed. `refused` means it ran and found a
problem. `could-not-tell` means it did not finish (timeout, crash, missing tool,
resource limit), and QEDseal never reports that as a pass or a failure. Exit
codes are 0, 1 and 3, and 2 is a usage error.

## Why an agent cannot approve its own spec

There are two keys on a developer's machine.

- The **receipt key** signs receipts. It is not encrypted, so an agent can
  produce receipts unattended. A receipt signature says which machine ran the
  checks and that the receipt was not changed afterwards. Nothing more.
- The **approval key** signs spec approvals. It is encrypted with a passphrase
  only the human knows, and `qedseal spec approve` unlocks it only in an
  interactive terminal. The MCP server has no approval tool, and it marks its
  own process so the approval code refuses there too.

An approval binds the spec file's SHA-256 to the approval key. If anyone edits
the spec afterwards, the hash no longer matches and the label drops to S1. A
forged approval record fails the signature check. A signature by a key the
repository does not trust as an approval key stays S1.

The trusted approval keys live in `qedseal.config.json`, which is a file in the
repository. An agent could add its own key there. QEDseal reports any new
trusted approval key, a lower mutation threshold, a lower run count or a
changed adapter command between base and head as a `config-weakened` finding,
and that refuses the run.

## Weakened evidence

Between base and head QEDseal looks for tests that were deleted, removed or
skipped (including a new `.only`), assertions that were removed or loosened,
spec properties that were removed or changed, lower run counts, new `as any`,
`as unknown as`, `@ts-ignore`, `@ts-expect-error`, `@ts-nocheck`,
`eslint-disable`, each built-in language's skips, looser assertions, lint
suppressions and type escapes (`t.Skip`, `#[ignore]`, `@Disabled`, `Skip =`,
`markTestSkipped`, `xit`, `GTEST_SKIP`, `@tag :skip`, `//nolint`, `#[allow]`,
`@SuppressWarnings`, `#pragma warning disable`, `@phpstan-ignore`,
`rubocop:disable`, `NOLINT`, `swiftlint:disable`, `unsafe`, `interface{}`,
`dynamic`, `T.untyped` and more, see docs/languages), a lower `runs=` in a
spec, a lower mutation score than the base commit's receipt, a T5
opt-in dropped, a Dafny model deleted or given an `assume`, `{:axiom}`,
`{:verify false}` or `{:extern}`, and weakened config (including a changed
Dafny command or a lower Dafny time limit). Any finding refuses the run. These are syntactic checks.
A determined agent can find a weakening they do not cover, and reports of
those are the most useful bug reports the project gets.

## What `qedseal verify` checks

1. The receipt is signed by a key that `qedseal.config.json` at the receipt's
   commit trusts as a receipt key, or that you pass with `--trust-key`. A
   Sigstore (keyless) receipt is instead checked against the Sigstore trust
   root: the Fulcio certificate chain, its signed certificate timestamp, the
   Rekor inclusion proof and checkpoint, and that the signature was logged while
   the certificate was valid. Its certificate identity (the CI workflow and
   issuer) must be one that `trustedIdentities` in `qedseal.config.json` at the
   receipt's commit lists, or that you pass with `--trust-identity`.
2. The signature covers the whole statement (DSSE over the in-toto Statement),
   and for a Sigstore receipt the receipt's own envelope is exactly the one the
   bundle signed.
3. Every subject digest matches the file at that commit.
4. Unless `--no-rerun` is given, it checks the commit out into a clean
   worktree, installs dependencies (or links them with `--deps-from`), re-runs
   the ladder with the receipt's own settings (seed, run count, threshold,
   timeout), and compares every verdict, tier, label, mutation score and
   weakening. Any difference refuses the receipt.

## Contributor receipts

A receipt sent with a pull request from a fork is signed by its author, whom
your repository does not trust. `qedseal verify --contributor` still checks
everything it can: the signature against the key or certificate the receipt
carries (a local key must match its own keyid; a Sigstore certificate must chain
to the Sigstore root and be in Rekor), every file digest, and a clean re-run of
every claim. It reports the signer as untrusted instead of refusing the receipt.
So a contributor receipt tells you who claims what, and the re-run tells you
whether the claims hold; the signature adds nothing your repository vouches for.
Only receipts signed by a key or workflow your `qedseal.config.json` trusts are
trusted receipts.

A fork pull request's CI run uses the workflow file from the fork, so its
results are as trustworthy as that file. The comment workflow that posts them
runs in your repository but executes nothing from the pull request: it reads the
run's bundle as data, escapes it, and takes the pull request number and head
commit from GitHub rather than from the bundle.

## The browser check is not a re-run

The [hosted viewer](hosted-viewer.md) checks a published receipt's signature,
certificate chain, Rekor inclusion proof, signer and file digests in the browser.
That shows the receipt is intact and from a signer the repository trusts. It
does not run anything, so it cannot show the claims still hold; the viewer says
so and gives the `qedseal verify --repo` command that does. The browser does not
check the Sigstore signed certificate timestamp; the CLI does.

## What you still trust

- The tools themselves: your compiler, linters, test runner and property
  library (TypeScript, ESLint, fast-check and Stryker, mypy, pytest,
  Hypothesis, mutmut and CrossHair, or the toolchain of a built-in language,
  with Kani or CBMC for T4), and Dafny with its compiler for T5, at the
  versions the receipt records. For the built-in languages the mutation
  engine and the property runner are part of the `qedseal` binary itself.
- That the spec says what you meant. QEDseal can show a human approved it. It
  cannot show the human was right. Read the properties before approving them.
- The repository's own `qedseal.config.json` at the receipt's commit, for which
  receipt keys to trust. Pin a key with `--trust-key` when that matters.
- The machine that signed the receipt. A receipt key on a compromised machine
  signs whatever it is given, which is why `verify` re-runs the claims instead
  of taking them on trust. For Sigstore receipts that machine is the CI runner,
  and you also trust GitHub's OIDC issuer, Fulcio and Rekor (the Sigstore
  public-good instance) to issue certificates only to the workflow they name.
- For Sigstore receipts, who can change the trusted workflow file: anyone who
  can push to it can make it sign. Protect `.github/workflows/` with branch
  protection or CODEOWNERS.
- For published receipts, GitHub: the hosted viewer and `qedseal verify --repo`
  read the receipt, the config and the files from GitHub. The checks above catch
  a changed receipt or file, not a repository whose trusted keys were replaced
  in its own history.
- QEDseal itself. It is young and not audited. Please report anything that
  makes a claim look stronger than it is (see SECURITY.md).

QEDseal is an independent project. It was inspired by the small-kernel,
re-check-everything design of Anthropic's AnTT proof checker, but it is not
affiliated with Anthropic and contains none of its code.
