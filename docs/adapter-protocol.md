# QEDseal adapter protocol v0

The QEDseal core (the `qedseal` binary) knows nothing about any one language. It
reaches a language through an **adapter**: a separate process that runs that
language's tools and reports results in a fixed shape. The TypeScript adapter
(`@qedseal/typescript`) was the first one and the Python adapter
(`qedseal-python`, [python-adapter.md](python-adapter.md)) the second. Since
0.6.0 the `qedseal` binary also carries adapters for Go, Rust, Java, Kotlin,
C#, PHP, Ruby, C, C++, Scala, Swift, Dart and Elixir
([languages](languages/README.md)). They run as `qedseal adapter <language>`
and speak this same protocol over stdin and stdout, so the core treats them
like any other adapter process.

The adapter is configured in `qedseal.config.json`:

```json
{
  "adapter": {
    "id": "typescript",
    "command": ["node", "node_modules/@qedseal/typescript/dist/main.js"]
  },
  "adapterConfig": { "tsconfig": "tsconfig.json", "testCommand": ["npx", "vitest", "run"] }
}
```

`command` is run with the repository root as its working directory. Any program
that speaks this protocol can be put there; the core does not change. A built-in
adapter's command is `["qedseal", "adapter", "<language>"]`, and the core starts
it from its own executable, whatever `qedseal` is on PATH.

## Transport

- One JSON object per line (newline-delimited JSON), UTF-8.
- The core writes **requests** to the adapter's stdin and reads **responses**
  from its stdout. The adapter must not write anything else to stdout; logs go to
  stderr.
- Requests are sent one at a time; the core waits for the response with the same
  `id` before sending the next request.
- The core closes stdin (or sends `shutdown`) when done. The adapter exits 0.
- The core applies a timeout to every request (`settings.stepTimeoutMs` plus a
  margin). A request that times out, or an adapter that exits early, yields the
  verdict **could-not-tell** for the steps it covered, never refused.

```json
{"id": 1, "method": "detect", "params": {"root": "/abs/repo"}}
{"id": 1, "result": {"supported": true, "reasons": ["tsconfig.json found"], "suggested": {}}}
```

An error response:

```json
{"id": 2, "error": {"kind": "tool-missing", "message": "typescript is not installed", "next": "npm install --save-dev typescript"}}
```

`kind` uses the same closed set as the CLI's errors (see
`crates/qedseal/src/core/errors.rs`).

## Shared types

All keys are camelCase. Paths are repository-relative with `/` separators.
Line numbers are 1-based and inclusive.

```ts
type Tier = "T0" | "T1" | "T2" | "T3" | "T4" | "T5" | "T6";
type SpecLabel = "S0" | "S1" | "S2" | "S3";
type Verdict = "accepted" | "refused" | "could-not-tell" | "skipped";

interface FunctionRef { file: string; name: string; startLine: number; endLine: number; sourceHash: string }
interface SpecRef { file: string; hash: string; label: SpecLabel; properties: string[] }
interface RunCommand { argv: string[]; cwd: string; timeoutMs: number }
interface RunSettings { seed: number; numRuns: number; mutationThreshold: number; stepTimeoutMs: number }

interface StepResult {
  tier: Tier;
  step: string;              // stable id: "tsc", "eslint", "tests", "properties", "mutation"
  verdict: Verdict;
  summary: string;           // one or a few lines a human can read
  details?: Record<string, string | number | boolean | null>; // values a re-check compares
  command?: RunCommand;      // how to re-run this step
  durationMs?: number;
}

interface ToolVersion { name: string; version: string }
```

## Methods

### `detect`

Can this adapter handle the repository?

- params: `{ root: string }`
- result: `{ supported: boolean, reasons: string[], suggested: object }`

`suggested` is merged into `adapterConfig` by `qedseal init`. For TypeScript it
may hold `tsconfig`, `testCommand` and `lintCommand`. For Python it may hold
`pythonPath`, `typeCommand`, `lintCommand` and `testCommand`. The built-in
adapters read `testCommand`, `lintCommand` and `mutationMaxMutants`.

### `toolVersions`

- params: `{ root, adapterConfig }`
- result: `ToolVersion[]` — every tool whose output a verdict depends on,
  including the adapter itself. Receipts record these so a re-check can pin them.

### `t0`, `t1`

- params: `{ root, adapterConfig, settings: RunSettings, changedFiles: string[], functions: FunctionRef[] }`
- result: `StepResult[]` with `tier` `"T0"` (types, lint) or `"T1"` (tests).

T0 and T1 are project-scoped; the core attaches their results to every changed
function's claim.

### `t2`

- params: `{ root, adapterConfig, settings, function: FunctionRef, spec: SpecRef }`
- result: `StepResult[]` with `tier` `"T2"`. The TypeScript adapter returns a
  `properties` step (approved properties run with `settings.seed` and
  `settings.numRuns`) and a `mutation` step (mutation testing limited to the
  function's lines; `details.mutationScore` 0-100; refused below
  `settings.mutationThreshold`).

The core calls `t2` only for functions whose spec label is S2 or S3. Without an
approved spec, the core records a `skipped` T2 step itself.

### `t4` (optional)

- params: the same as `t2`. `spec.t4` is `true`.
- result: `StepResult[]` with `tier` `"T4"`. The Python adapter returns one
  `crosshair` step, the built-in Rust adapter a `kani` step and the built-in C
  adapter a `cbmc` step.

The core calls `t4` only for a function whose approved spec opts in, and only
after the function reached T2. The step is accepted only when the check covered
every case. A counterexample is refused (put it in `details.counterexample`),
and running out of time or meeting something the checker cannot model is
could-not-tell.

An adapter without a T4 check answers `t4` like any method it does not know,
with a `usage` error whose message starts with `unknown method`. The core then
records a skipped T4 step.

### `differential` (optional)

- params: the same as `t2`, plus `model`:
  `{ file: string, name: string, path: string }`. `file` is the repo-relative
  Dafny model (`*.qed.dfy`), `name` the function or method in it, and `path`
  the absolute path of its translation: a `.js` file from
  `dafny translate js --include-runtime` for TypeScript, or the directory
  `dafny translate py --include-runtime` wrote (holding `module_.py`) for
  Python. For the built-in adapters it is the directory or file
  `dafny translate go|java|cs|rs` wrote (Go, Java for Java, Kotlin and Scala, C#,
  and Rust with `--enforce-determinism`). `spec.t5` is `true`.
- result: `StepResult[]` with one `differential` step of `tier` `"T3"`.

The core calls it for a function whose approved spec opts in to T5, after
`dafny verify` proved the approved model (see [dafny.md](dafny.md)). The adapter
generates argument tuples with the spec's T5 generator, the run's seed and run
count (the built-in adapters generate the argument types the spec's
`qedseal: t5` marker declares), and calls the shipped function and the model's
`name` on each. It is
accepted when every result matched, refused on the first mismatch or an
exception from the shipped function (put the arguments in
`details.counterexample`), and could-not-tell when it cannot run or compare the
values. The TypeScript and Python adapters and the built-in Go, Rust, Java,
Kotlin, Scala and C# adapters implement it.

An adapter without it answers `unknown method`, and the core records a skipped
T3 step, which keeps the claim below T5.

### `shutdown`

- params: `{}`
- result: `{}`; the adapter then exits.

## Verdict rules every adapter must follow

- `accepted`: the tool ran to completion and passed.
- `refused`: the tool ran to completion and found a problem.
- `could-not-tell`: the tool did not finish — timeout, crash, missing tool,
  resource limit. **A limit is never a refusal.**
- `skipped`: the step does not apply.
- Child tools must not receive secrets from the environment. Forward only what
  the tool needs (PATH, HOME, locale, temp dirs).
- Results must be deterministic for the same inputs: fixed seeds, no wall-clock
  or network dependence in what decides a verdict.

## Versioning

This is protocol v0. Breaking changes bump the version; `detect` will carry a
`protocolVersion` field from v1 on.
