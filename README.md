# QEDseal

Signed, re-checkable receipts for code your AI agent wrote.

AI agents write more code than anyone can read. QEDseal checks the functions an
agent changed, tells you exactly how strong the evidence is, catches the agent
when it weakens tests or specs to get a pass, and signs a receipt that anyone
can re-check on their own machine.

```text
$ npx qedseal run
T2/S3  accepted        bulkDiscount (src/pricing.ts:53-67)
    T0 tsc         accepted        tsc --noEmit passed
    T0 eslint      accepted        eslint passed
    T1 tests       accepted        npx vitest run passed
    T2 properties  accepted        8 approved properties of bulkDiscount passed (seed 42, 200 runs each)
    T2 mutation    accepted        mutation score 100% (25 of 25 mutants detected) meets the threshold of 80%
verdict: accepted
```

## The name

QED is short for quod erat demonstrandum, Latin for "which was to be
demonstrated". Mathematicians write it at the end of a proof. Here it stands for
the ladder, where an agent's "it works" has to be backed by evidence instead of
just being said. The seal is the signed receipt. It records what was actually
checked, with a pair like `T2/S3`, and it shows if anyone tampers with it. So
the name means roughly a signed stamp that the claim was proven.

## How it reads

Every claim is a pair like `T2/S3`. You need both halves.

The tier says how far up the ladder the function got.

- **T0** types and lint pass.
- **T1** the project's existing tests pass.
- **T2** properties a human approved hold on generated inputs, and mutation
  testing of the function's own lines kills at least 80% of mutants. Weak
  properties let mutants live, so T2 also tells you the spec has teeth.
- **T3** (with T5) the shipped function returned the same results as its proven
  Dafny model on generated inputs.
- **T4** (Python, opt-in) CrossHair checked the approved properties on every
  path, not just generated inputs. Such a claim reads `T4/S3 (T3 not run)`.
- **T5** (opt-in) Dafny proved a model of the function, which a human approved,
  against its contract, and T3 tied the model to the shipped code. The proof
  covers the model, not the shipped code. See [docs/dafny.md](docs/dafny.md).

The spec label says how much a human stands behind the spec.

- **S0** no spec.
- **S1** a spec nobody approved, like an agent's draft, or one edited after approval.
- **S2** reviewed by a human, unsigned.
- **S3** approved and signed by a human.

The verdict is `accepted`, `refused` or `could-not-tell`. A timeout or a crashed
tool is could-not-tell, never a pass and never a failure. QEDseal never prints
"verified" on its own.

## What it catches

Between your base branch and the change, QEDseal refuses the run if tests were
deleted or skipped (a new `.only` too), assertions were removed or loosened,
approved spec properties were changed or removed, run counts or thresholds went
down, a new approval key was trusted, or someone added `as any`,
`@ts-ignore`, `@ts-expect-error`, `@ts-nocheck` or `eslint-disable`. In Python
it's the same idea with `assert`, `@pytest.mark.skip`, `pytest.skip()`, `Any`,
`# type: ignore` and `# noqa`. These are the shortcuts agents take when a check
is in the way.

## Quick start (TypeScript)

You need Node 22.12 or newer and git.

```sh
npm install --save-dev qedseal @qedseal/typescript fast-check
npx qedseal init --agents-md      # run it in your own terminal once, it creates your approval key
```

Then, after an agent changes code and commits:

```sh
npx qedseal run                   # the ladder on the changed functions
npx qedseal spec draft --function applyDiscount   # an agent fills in the properties
npx qedseal spec approve src/pricing.qed.ts       # you approve, in a terminal, with your passphrase
npx qedseal run
npx qedseal receipt               # writes .qedseal/receipts/<commit>.json
npx qedseal verify .qedseal/receipts/<commit>.json
npx qedseal view .qedseal/receipts/<commit>.json  # a local page with every claim
```

A spec is a `*.qed.ts` file next to the code.

```ts
import fc from "fast-check";
import { defineSpec } from "@qedseal/typescript";
import { applyDiscount } from "./pricing.js";

export default defineSpec({
  applyDiscount: {
    "never negative": fc.property(fc.nat(), fc.integer({ min: 0, max: 100 }), (p, d) => applyDiscount(p, d) >= 0),
    "never above the price": fc.property(fc.nat(), fc.integer({ min: 0, max: 100 }), (p, d) => applyDiscount(p, d) <= p),
  },
});
```

## Quick start (Python)

You need Python 3.11 or newer and git. No Node needed.

```sh
pip install qedseal-cli "qedseal-python[all]"    # into the project's environment
qedseal init --agents-md
```

Then the same loop as above, with `qedseal` instead of `npx qedseal`. A spec is
a `*.qed.py` file next to the module, with Hypothesis properties.

```python
from hypothesis import strategies as st
from qedseal_python import define_spec

from shop.pricing import apply_discount

spec = define_spec(num_runs=200)

cents = st.integers(min_value=0, max_value=10_000_000)


@spec.property("apply_discount", price=cents, percent=st.integers(0, 100))
def never_negative_and_never_above_the_price(price: int, percent: int) -> None:
    assert 0 <= apply_discount(price, percent) <= price
```

T0 is mypy and your linter, T1 pytest, T2 the properties plus mutmut, and T4
CrossHair for functions you opt in with `define_spec(t4=["apply_discount"])`.
It works the same in Flask, Django and FastAPI projects.
[docs/python-adapter.md](docs/python-adapter.md) has the details.

## On pull requests (GitHub Action)

```yaml
permissions:
  contents: read
  pull-requests: write # the QEDseal comment
  id-token: write # Sigstore keyless signing
steps:
  - uses: actions/checkout@v6
    with:
      fetch-depth: 0
  - run: npm ci
  - uses: zeroonething/qedseal@v0
    with:
      publish: true # on default-branch pushes; needs contents: write
```

Every pull request gets a check, one comment (updated on each push) with a
badge such as `QEDseal: T2/S3 accepted`, every changed function's tier and spec
label, and any weakened evidence with file and line. In a public repository the
receipt is signed keylessly with Sigstore for the workflow's identity and
recorded in the Rekor transparency log, so there is no key to keep. The check
fails when evidence was weakened or a claim was refused; make it required and
such a pull request cannot be merged. For a Python project, set up Python and
your dependencies instead of `npm ci`, and the action installs the Python
adapter itself. Run `npx qedseal init --github` once so
`qedseal verify` trusts the workflow. Setup, inputs, private repositories and
forks: [docs/github-action.md](docs/github-action.md). A live example:
[zeroonething/qedseal-demo](https://github.com/zeroonething/qedseal-demo).

## Public receipts and outside contributors

Add `publish: true` to the action and every receipt from your default branch
lands in the repository's own `qedseal-receipts` branch. Anyone can then open
them on the hosted viewer, which checks each receipt's signature, transparency
log entry, signer and file digests in the browser:

```text
https://zeroonething.github.io/qedseal/#/<owner>/<repo>
```

or re-check one fully, re-running every claim, on their own machine:

```sh
npx qedseal verify --repo <owner>/<repo> latest
```

Pull requests from forks can arrive with a receipt. The contributor runs
`qedseal run` and `qedseal receipt` in their fork and commits the receipt; CI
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

In the release acceptance run, Claude Code added a function, set QEDseal up,
drafted and wrote the spec, ran the ladder and wrote the receipt through MCP.
The only step a human did was the approval. Details in
[docs/acceptance-0.1.0.md](docs/acceptance-0.1.0.md).

## How fast

On the example fixture, a full ladder for one changed function (tsc, eslint,
vitest, the approved properties and mutation testing) took 3.7 s on an Apple M1
Max. The acceptance test fails if it goes over 120 s. Bigger projects will take
longer, mostly in your own test suite and in mutation testing.

## Any language

The core is one Rust binary and knows nothing about TypeScript. A language is
plugged in through an adapter, a separate process that speaks a small JSON
protocol ([docs/adapter-protocol.md](docs/adapter-protocol.md)). TypeScript,
JavaScript and Python are supported. C#, Go, Java and Rust are on the roadmap.
You can point `adapter.command` in `qedseal.config.json` at your own adapter
today.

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
generated inputs, not all of them. T4 covers every input of the properties, but
only for the property and the function CrossHair can model, and it often runs
out of time on real code, which it reports as could-not-tell. T5 proves a
model, and the shipped function is only tested against it. And QEDseal can show that a human approved a
spec, not that the spec is what you meant, so read the properties before you
approve them. [docs/trust-model.md](docs/trust-model.md) has the details.

## Status

0.5.0 adds T5: a Dafny model of a critical function, proven against its
contract and differential-tested against the shipped TypeScript or Python
function. It builds on 0.4.0's public receipts (the `qedseal-receipts` branch,
the hosted viewer, `qedseal verify --repo` and contributor receipts for fork
pull requests), 0.3.0's Python support (mypy, pytest, Hypothesis, mutmut, and
CrossHair as an opt-in T4), 0.2.0's GitHub Action and Sigstore keyless signing,
and 0.1.0's TypeScript and JavaScript support, local signing, the local viewer,
MCP and the Agent Skill. Not there yet are more languages, fuzzing for T3 on
its own, and T6 (a kernel-checked proof in Lean or AnTT).
The end-to-end tests run on Linux and macOS, and Windows is only built so far.

## Install other ways

- npm. `npm install --save-dev qedseal` picks the right binary for your platform.
- pip. `pip install qedseal-cli` installs the same `qedseal` binary as a platform wheel.
- Cargo. `cargo install qedseal` builds the core. You still need the
  TypeScript adapter from npm (`@qedseal/typescript`) in the project.
- Binaries for macOS, Linux and Windows are attached to each GitHub release.

## License

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).

QEDseal is an independent project. It was inspired by the small-kernel,
re-check-everything idea behind Anthropic's AnTT proof checker, but it is not
affiliated with Anthropic and contains none of its code.
