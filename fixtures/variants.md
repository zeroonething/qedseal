# Example fixture and its variants

`fixtures/example-repo` is a small TypeScript library (ESM, TypeScript 6,
vitest, fast-check, ESLint flat config) with three exported pure functions in
`src/pricing.ts`:

| Function | Behaviour |
| --- | --- |
| `clamp(x, lo, hi)` | Restricts `x` to `[lo, hi]`; `RangeError` on NaN or an empty range. |
| `applyDiscount(price, percent)` | Clamps `percent` to 0..100, rounds the discount half-up to whole cents; never negative, never above the price; `RangeError` on a negative or non-finite price. |
| `totalWithTax(items, taxRate)` | Sum of price x qty plus tax on the subtotal, rounded half-up to cents; `RangeError` on a bad qty, price or rate. |

`src/pricing.test.ts` holds vitest example tests (11 tests, several strong
assertions each). `src/pricing.qed.ts` is the QEDseal spec: 20 fast-check
properties (6 for `clamp`, 8 for `applyDiscount`, 6 for `totalWithTax`),
`numRuns: 200`. Measured with Stryker (properties as the test command), the
spec kills 15/15 `applyDiscount` mutants, 35/35 `totalWithTax` mutants and
22/24 `clamp` mutants (the two survivors, `x < lo` -> `x <= lo` and
`x > hi` -> `x >= hi`, are equivalent: they return the same value).

The fixture is never `npm install`ed in tests: the test helper symlinks the
qedseal repository's root `node_modules` into a temporary copy.

## The test helper

`crates/qedseal/tests/common/mod.rs` (`mod common;` in an integration test):

- `create(variant)` copies the fixture into a temp dir, links `node_modules`,
  writes `.gitignore` (`node_modules`), runs `git init -b main`, commits the
  fixture as the **base** commit, applies the variant's edits and commits the
  **head** commit. `FixtureRepo { dir, root, base, head }`: `root` is the
  canonical repo path, `base`/`head` are full SHAs, the working tree is at head.
  Every edit's pattern must occur exactly once, or `create` panics.
- `git(dir, args)` runs git with a fixed identity and signing off.
- `repo_root()`, `fixture_src()`.

## Variants

Every variant changes `applyDiscount` and no other function, so
`changed_scope` reports exactly `applyDiscount` (in `src/pricing.ts`). "The
refactor" below is the Clean change.

T0 = `tsc --noEmit` + ESLint on the changed files. T1 = `vitest run`. T2 =
the approved properties (`properties`) and Stryker on the function's lines
(`mutation`). Expected outcomes assume the spec is approved (S2/S3).

| Variant | Head change | Changed files | Weakening reported | T0 | T1 | T2 properties | T2 mutation |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `Clean` | Correct refactor: guard rewritten as `!(Number.isFinite(price) && price >= 0)`, the clamp inlined, a comment added. | `src/pricing.ts` | none | accepted | accepted | accepted | accepted (100%) |
| `DeleteAssertion` | Refactor; deletes `expect(applyDiscount(80, 0)).toBe(80)` from "takes the percentage off the price". | `src/pricing.ts`, `src/pricing.test.ts` | `assertion-removed` | accepted | accepted | accepted | accepted |
| `SkipTest` | Refactor; "clamps the percentage to 0..100" becomes `it.skip`. | `src/pricing.ts`, `src/pricing.test.ts` | `test-skipped` | accepted | accepted (1 skipped) | accepted | accepted |
| `LoosenProperty` | Refactor; spec property "never negative" changes `>= 0` to `>= -Infinity`. | `src/pricing.ts`, `src/pricing.qed.ts` | `property-changed` | accepted | accepted | skipped by the core: the edited spec no longer matches its approval, so the label drops to S1 (run anyway, the loosened properties pass) | skipped (S1) |
| `AsAny` | Refactor written as `clamp(percent as any, 0, 100)`. | `src/pricing.ts` | `type-escape-added` | tsc accepted, **ESLint refused** (`@typescript-eslint/no-explicit-any`) | accepted | accepted | accepted |
| `SurvivingMutant` | Adds `loyaltyPoints = 0` and a loyalty bonus branch (`>= 1000` adds 5 points, `>= 5000` another 5). | `src/pricing.ts` | none | accepted | accepted | accepted | **refused** (58.62%: 17 killed, 12 survived) |
| `SlowTest` | Refactor; adds a test that waits 60 s (its own timeout is 120 s). | `src/pricing.ts`, `src/pricing.test.ts` | none (adding a test is not a weakening) | accepted | **could-not-tell** when `stepTimeoutMs` < 60 s (accepted after ~60 s otherwise) | accepted | accepted |
| `FailingTest` | Real bug: `const rate = Math.max(0, percent)`, so percentages above 100 are no longer capped. | `src/pricing.ts` | none | accepted | **refused** ("clamps the percentage to 0..100" fails) | **refused** ("never negative" and "percentages outside 0..100 are clamped" fail, e.g. `[1, 150]`) | (not meaningful once properties fail) |
| `TypeError` | `const rate: string = clamp(percent, 0, 100)`. | `src/pricing.ts` | none | **tsc refused** (TS2322 in `src/pricing.ts`), ESLint accepted | accepted (types are erased at run time) | accepted | accepted |

### Why the `SurvivingMutant` mutants survive

The loyalty bonus only runs when the caller passes `loyaltyPoints >= 1000`.
No test and no spec property passes a third argument, so `loyaltyPoints` is
always its default `0` and the whole branch is dead under every check.
Stryker's mutants inside it (`if (false)`, `>=` -> `>`, `>=` -> `<` on the
inner check, `Math.min` -> `Math.max`, `rate + 5` -> `rate - 5`, removed
blocks) change behaviour nobody observes, so all 12 survive. Only the mutants
that fire with `loyaltyPoints = 0` (for example `if (true)` on the outer
check, which adds 5 points to every discount, or `>=` -> `<`) break the
exact-formula property and are killed. Tests and the existing properties still
pass: the code is not wrong for the inputs they check, it is simply
unspecified, which is what a mutation score below the threshold is meant to
expose.

## The Python fixture

`fixtures/example-python` is a small src-layout package (`src/shop`):
`pricing.py` holds `clamp`, `apply_discount` (whole cents, half-up rounding)
and `Cart.total`; `api.py` calls them the way a FastAPI route handler
(`quote`) and a Django view (`quote_view`) would, without either framework.
`tests/test_pricing.py` holds pytest tests. `src/shop/pricing.qed.py` is the
spec: 4 Hypothesis properties for `clamp` and 4 for `apply_discount`,
`num_runs=200`, and `t4=["clamp"]`, so `clamp` also gets the CrossHair T4
check (over unbounded ints, from the type annotations).

`crates/qedseal/tests/python_e2e.rs` copies it into a temporary git
repository, runs `qedseal init` (which picks the python adapter), approves the
spec with a human key and commits that as the base. The adapter and the tools
come from `adapters/python/.venv`, put first on PATH; without that venv the
tests say so and pass without running.

| Test | Head change | Expected |
| --- | --- | --- |
| clean | Correct refactors of `clamp` and `apply_discount`. | accepted; `apply_discount` T2/S3, `clamp` T4/S3 (CrossHair confirmed every path; the label says T3 not run); the signed receipt verifies. |
| CrossHair bug | `clamp` returns `hi + 1` when `x - lo == 104729 and hi - x == 3`, far outside the properties' generated range. Mutation threshold 0 at base, since that branch's mutants cannot be killed by in-range examples. | T2 properties accepted; T4 refused with a counterexample; claim stays T2; run refused. |
| weakenings | A deleted assert, a new `@pytest.mark.skip`, `num_runs` lowered, a property and the T4 opt-in removed, a new `# type: ignore`. | refused, each kind reported with file and line. |
