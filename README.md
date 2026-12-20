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

## How it reads

Every claim is a pair like `T2/S3`. You need both halves.

The tier says how far up the ladder the function got.

- **T0** types and lint pass.
- **T1** the project's existing tests pass.
- **T2** properties a human approved hold on generated inputs, and mutation
  testing of the function's own lines kills at least 80% of mutants. Weak
  properties let mutants live, so T2 also tells you the spec has teeth.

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
`@ts-ignore`, `@ts-expect-error`, `@ts-nocheck` or `eslint-disable`. These are
the shortcuts agents take when a check is in the way.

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
```

Every pull request gets a check, one comment (updated on each push) with a
badge such as `QEDseal: T2/S3 accepted`, every changed function's tier and spec
label, and any weakened evidence with file and line. In a public repository the
receipt is signed keylessly with Sigstore for the workflow's identity and
recorded in the Rekor transparency log, so there is no key to keep. The check
fails when evidence was weakened or a claim was refused; make it required and
such a pull request cannot be merged. Run `npx qedseal init --github` once so
`qedseal verify` trusts the workflow. Setup, inputs, private repositories and
forks: [docs/github-action.md](docs/github-action.md). A live example:
[zeroonething/qedseal-demo](https://github.com/zeroonething/qedseal-demo).

## For agents

QEDseal is built to be driven by an agent and checked by a human.

- **MCP.** `qedseal mcp` serves `qedseal_init`, `qedseal_scope`, `qedseal_spec_list`,
  `qedseal_spec_draft`, `qedseal_run`, `qedseal_explain`, `qedseal_receipt` and
  `qedseal_verify`. There is no approve tool, on purpose.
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
protocol ([docs/adapter-protocol.md](docs/adapter-protocol.md)). TypeScript
and JavaScript come first. Python is next on the roadmap, then C#, Go, Java
and Rust. You can point `adapter.command` in `qedseal.config.json` at your own
adapter today.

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
generated inputs, not all of them. And QEDseal can show that a human approved a
spec, not that the spec is what you meant, so read the properties before you
approve them. [docs/trust-model.md](docs/trust-model.md) has the details.

## Status

0.2.0 adds the GitHub Action and Sigstore keyless signing to 0.1.0's
TypeScript and JavaScript support, tiers T0 to T2, local signing, the viewer,
MCP and the Agent Skill. Not there yet are other languages, a hosted receipt
viewer, and the proof tiers (T5 Dafny, T6 Lean or AnTT). The end-to-end tests
run on Linux and macOS, and Windows is only built so far.

## Install other ways

- npm. `npm install --save-dev qedseal` picks the right binary for your platform.
- Cargo. `cargo install qedseal` builds the core. You still need the
  TypeScript adapter from npm (`@qedseal/typescript`) in the project.
- Binaries for macOS, Linux and Windows are attached to each GitHub release.

## License

Apache-2.0. See [LICENSE](LICENSE) and [NOTICE](NOTICE).

QEDseal is an independent project. It was inspired by the small-kernel,
re-check-everything idea behind Anthropic's AnTT proof checker, but it is not
affiliated with Anthropic and contains none of its code.
