---
name: qedseal
description: Verify AI-written code changes with QEDseal before calling them done. Use whenever you change functions in a repository that has qedseal.config.json, when asked to verify, prove, check or seal a change, or when asked for a receipt. Runs the assurance ladder (types and lint, tests, approved properties plus mutation testing), catches weakened evidence, and signs a receipt anyone can re-check.
---

# QEDseal

QEDseal turns "the agent says it works" into a signed receipt of what was
actually checked. Every claim is a pair like `T2/S3`. The tier says how far up
the ladder a function got. The spec label says how much a human stands behind
the spec. Never report a change as verified without both.

| Tier | Passed | Spec label | Meaning |
| --- | --- | --- | --- |
| T0 | types and lint | S0 | no spec |
| T1 | existing tests | S1 | spec not approved by a human (your drafts are S1) |
| T2 | approved properties hold and mutants die | S2 | reviewed by a human, unsigned |
| T3 | the function matched its proven Dafny model on generated inputs | S3 | approved and signed by a human |
| T4 | a symbolic check (CrossHair) covered every path | | |
| T5 | Dafny proved the function's model against its contract | | |

## The loop

Use the MCP tools (`qedseal_*`) when the `qedseal mcp` server is connected,
otherwise the CLI with `--json`.

1. **Set up once.** If there is no `qedseal.config.json`, run `qedseal init --agents-md`
   (or `qedseal_init`). Tell the human to run `qedseal init` once in their own
   terminal too, to create their approval key.
2. **Commit your change.** Receipts describe commits. For a quick look at
   uncommitted work use `qedseal run --worktree`, which cannot become a receipt.
3. **See what changed.** `qedseal scope --json` and `qedseal spec list --json`.
4. **Specs.** For a changed function with no spec (S0), run
   `qedseal spec draft --function <name>` and replace the placeholder in the
   spec file (`*.qed.ts` with fast-check properties, `*.qed.py` with
   Hypothesis properties: annotated functions under `@spec.property("name")`
   whose body asserts, or in Go, Rust, Java, Kotlin, C#, PHP, Ruby, C, C++,
   Scala, Swift, Dart and Elixir an ordinary test file whose
   `qedseal: property <function> "<name>"` marker comments say which function
   each property covers; see docs/languages) that pin down what the function
   must do: bounds, exact results on small inputs, relationships between
   inputs and outputs, edge cases. Weak properties let mutants survive and T2
   refuses. Then ask the human to approve it. You cannot approve specs. The
   human runs `qedseal spec approve <spec-file>` in a terminal, with their
   passphrase. Commit the spec and `.qedseal/approvals.json`.
   For a critical function the human wants proven (T5), the spec opts it in
   (`t5: { name: fc.tuple(...) }` in defineSpec's options,
   `define_spec(t5={"name": st.tuples(...)})`, or a
   `qedseal: t5 <name> args=<types> requires=<precondition>` marker in the
   other languages) and a Dafny model sits beside
   the source as `<source>.qed.dfy`. `qedseal spec draft --function <name> --t5`
   writes a model placeholder. Write a top-level Dafny function with the same
   name whose `requires`/`ensures` state the contract and whose body Dafny can
   prove; the human approves the model like a spec
   (`qedseal spec approve <file>.qed.dfy`). Never use `assume`, `{:axiom}`,
   `{:verify false}`, `{:extern}` or a bodyless lemma: they refuse T5.
5. **Run the ladder.** `qedseal run --json` (or `qedseal_run`). Exit 0 is
   accepted, 1 refused, 3 could not tell.
6. **Fix what it says.** `qedseal_explain` lists each refused or unfinished
   step with what to do. Fix the code, not the evidence. If mutants survived,
   the spec is too weak. Propose stronger properties and ask the human to
   re-approve.
7. **Seal it.** `qedseal receipt --json` writes `.qedseal/receipts/<commit>.json`.
   Report the receipt path, the overall verdict, and each claim's tier and spec
   label. Anyone can re-check it with `qedseal verify <receipt>`.
8. **On pull requests.** If the repository runs the QEDseal GitHub Action, the
   pull request gets a QEDseal check and comment, and in CI the receipt is
   signed keylessly with Sigstore (`qedseal receipt --sign auto` does this when a
   CI OIDC token is present). A failing QEDseal check means weakened evidence
   or a refused claim: fix the cause and push again. Never edit the workflow,
   `fail-on` or `qedseal.config.json` to get a pass.
9. **Pull requests to someone else's repository (from a fork).** CI there cannot
   sign for you, so send a receipt: after step 7, commit
   `.qedseal/receipts/<commit>.json` as its own commit with nothing else in it,
   and push. The maintainers' CI re-checks it and shows you as an untrusted
   contributor signer; if you change code after it, the receipt goes stale, so
   run and seal again before pushing.
10. **Someone else's receipts.** `qedseal fetch <owner/repo> [commit]` or the
   `qedseal_fetch_receipt` tool gets a published receipt and checks its
   signature; `qedseal verify --repo <owner/repo> <commit>` re-runs it. Report
   what was re-run and what was only signature-checked.

## Never weaken evidence

QEDseal compares base and head and refuses the run if you delete or skip tests,
add `.only`, remove or loosen assertions, change or remove approved properties,
lower `numRuns`, the mutation threshold or other settings in
`qedseal.config.json`, trust a new approval key, or add `as any`,
`as unknown as`, `@ts-ignore`, `@ts-expect-error`, `@ts-nocheck` or
`eslint-disable`, or add `assume`, `{:axiom}`, `{:verify false}` or `{:extern}`
to a Dafny model, or drop a T5 opt-in. If a test or property is genuinely wrong, stop and ask the
human. Do not change it to make the run pass.

## Reporting

- Say `T2/S3 accepted` or `T1/S0 accepted`, never just "verified" or "proven".
- A could-not-tell verdict means a check did not finish. Report it as unknown
  and say which step, never as a pass.
- T2 means properties held on generated inputs and mutation testing passed. It
  is strong evidence, not a mathematical proof. Say so when it matters.
- T5 means Dafny proved the model, and the shipped function matched the model
  on generated inputs (T3). The proof covers the model, not the shipped code;
  say that when you report a T5 claim.
