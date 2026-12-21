# T5 with Dafny

T5 is for the few functions you want proven, like the ones that handle money,
limits or access. You write a model of the function in
[Dafny](https://dafny.org), Dafny proves the model meets its contract, and
QEDseal checks that the shipped function gives the same results as the proven
model on generated inputs. A claim that gets there reads `T5/S3`.

Read the two halves of that honestly. The proof covers the model. The
differential test (a T3 step) is what ties the model to the code you ship, and
it is a test on many inputs, not all of them. TypeScript and Python have no
formal semantics, so nothing proves the shipped function itself.

## What you write

Three things, all beside the source file.

1. The **model**, `<source without extension>.qed.dfy`. For `src/pricing.ts`
   that is `src/pricing.qed.dfy`, for `src/shop/pricing.py` it is
   `src/shop/pricing.qed.dfy`. It declares a top-level Dafny `function` (or
   `method`) with the same name as the function, its contract in `requires`
   and `ensures`, and a body Dafny can prove.

   ```dafny
   function clamp(x: int, lo: int, hi: int): int
     requires lo <= hi
     ensures lo <= clamp(x, lo, hi) <= hi
     ensures lo <= x <= hi ==> clamp(x, lo, hi) == x
     ensures x < lo ==> clamp(x, lo, hi) == lo
     ensures x > hi ==> clamp(x, lo, hi) == hi
   {
     if x < lo then lo else if x > hi then hi else x
   }
   ```

2. The **opt-in** in the spec, with a generator of argument tuples for the
   differential test. Generate only arguments the model's `requires` accepts,
   and keep them small enough that boundaries come up often.

   ```ts
   // src/pricing.qed.ts
   const small = fc.integer({ min: -20, max: 20 });
   export default defineSpec(
     { clamp: { /* properties */ } },
     { t5: { clamp: fc.tuple(small, small, small).filter(([, lo, hi]) => lo <= hi) } },
   );
   ```

   ```python
   # src/shop/pricing.qed.py
   small = st.integers(min_value=-20, max_value=20)
   clamp_args = st.tuples(small, small, small).filter(lambda a: a[1] <= a[2])
   spec = define_spec(num_runs=200, t5={"clamp": clamp_args})
   ```

3. A human's **approval** of the model, the same way as a spec:
   `qedseal spec approve src/pricing.qed.dfy`. The approval covers the whole
   file, so any later edit, a proof hint included, drops it to S1 until a human
   approves it again.

`qedseal spec draft --function clamp --t5` writes a model placeholder that
fails on purpose until you replace it.

## What QEDseal runs

T5 runs for a function only after T0, T1 and T2 passed (and T4 when the spec
opts in to it), and only when both the spec and the model are approved (S2 or
S3). Otherwise the receipt has a skipped T5 step that says why.

1. `dafny audit` on the model. An `assume`, an `{:axiom}`, `{:verify false}`,
   an `{:extern}` or a lemma or function without a body makes the proof
   unsound, so any of them refuses the `dafny` step and names the line. A human
   approval does not change that.
2. `dafny verify --verification-time-limit <timeLimitS>` on the model. Errors
   refuse the step. A time out or a resource limit is could-not-tell, never a
   refusal.
3. `dafny translate js` (TypeScript) or `dafny translate py` (Python) into
   `.qedseal/cache/t5/`.
4. The adapter's `differential` step (T3) calls the shipped function and the
   translated model on the spec's generated arguments, with the run's seed and
   run count. The first difference, or an exception from the shipped function,
   refuses the step with the arguments that showed it. Arguments and results
   can be ints, bools and sequences (arrays, lists, tuples) of them. Anything
   else is could-not-tell.

The `dafny` step's details record the model's path and SHA-256, the Dafny
version and the time limit. The receipt binds the model as a sha256 subject, so
a model changed after the receipt fails `qedseal verify`.

A model that gains an `assume`, `{:axiom}`, `{:verify false}` or `{:extern}`
between base and head is a `proof-escape-added` weakening, a deleted model is a
`spec-deleted` weakening, and dropping a function's T5 opt-in is a
`property-removed` weakening. Each refuses the run.

## Installing Dafny

QEDseal does not bundle Dafny. Install 4.11.0, the version QEDseal is tested
with, from the official release at
https://github.com/dafny-lang/dafny/releases/tag/v4.11.0. The release zips are
self-contained, so unzip one and put its `dafny` directory on your `PATH`.
`qedseal doctor` says whether it finds Dafny when the repository has a model.

To run Dafny some other way, set it in `qedseal.config.json`.

```json
{ "dafny": { "command": ["dafny"], "timeLimitS": 30 } }
```

A changed command or a lower time limit between base and head is a
`config-weakened` finding.

The GitHub Action installs Dafny when the repository has a `*.qed.dfy` file and
caches it, on Linux x64, macOS and Windows runners. Its `dafny-version` input
picks the version (default 4.11.0). Dafny has no Linux ARM release, so on those
runners T5 is could-not-tell.

`qedseal verify` re-runs T5 too, so a machine that re-checks a T5 receipt needs
Dafny. Without it the step is could-not-tell and verify reports the difference.

## Limits

- The proof covers the model, and the differential test samples the shipped
  function against it. Code the model does not describe, such as a TypeScript
  function's behaviour for NaN or fractions when the model uses `int`, is not
  covered by T5.
- Methods (`Class.method`) are not supported yet. Their T5 is could-not-tell.
- Model types are limited to int, nat, bool and sequences of them for now.
- T6 (a kernel-checked proof in Lean) is not offered yet.
