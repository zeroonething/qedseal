# 0.3.0 acceptance run

The Python adapter, checked on the example fixture and on a public demo
repository, before the release was published. The demo ran the action from the
feat/0.3.0 branch, so it built qedseal from source and installed qedseal-python
from the action's own source.

## The fixture

`crates/qedseal/tests/python_e2e.rs` on `fixtures/example-python`, through the
real binary and the real adapter (Python 3.13, mypy 2.5.0, pytest 9.2.0,
Hypothesis 6.177.1, mutmut 3.10.0, crosshair-tool 0.0.118).

- A clean refactor of `clamp` and `apply_discount` is accepted.
  `apply_discount` reaches T2/S3 with mypy, pytest, 4 properties and mutation
  testing accepted. `clamp` reaches T4/S3 because CrossHair confirmed all 4 of
  its properties over every path, and the pull request comment reads
  `T4/S3 (T3 not run)`. The signed receipt then passes `qedseal verify`.
- A planted bug in `clamp` that only fires when `x - lo == 104729` and
  `hi - x == 3` passes the properties, which never generate such inputs. T4
  refuses it with a counterexample, the claim stays at T2 and the run is
  refused.
- One change that deletes an assert, skips a test, lowers `num_runs`, removes a
  property and the T4 opt-in, and adds `# type: ignore` is refused, with each
  finding at its file and line.

The clean test, which is `qedseal init`, a spec approval, one run of the ladder
on two functions including T4, a receipt and a `qedseal verify` re-run, took
18.6 s on an Apple M1 Max.

CI runs the same tests on Linux and macOS, and the adapter's own suite on
Python 3.11 and 3.13.

## The demo

[zeroonething/qedseal-demo-python](https://github.com/zeroonething/qedseal-demo-python)
is a small FastAPI service with ruff, mypy and pytest, a spec for `clamp` and
`apply_discount`, and `main` protected by a ruleset that requires the `qedseal`
check.

- [Pull request #1](https://github.com/zeroonething/qedseal-demo-python/pull/1)
  refactors `apply_discount`. The check passes and the comment shows
  `apply_discount` at T1/S1 accepted, signed keylessly with Sigstore (Rekor log
  entry 4509376660). GitHub reports it mergeable.
- [Pull request #2](https://github.com/zeroonething/qedseal-demo-python/pull/2)
  caps discounts at 90% and adds `@pytest.mark.skip` to the test that disagrees.
  The check fails with `test-skipped` at `tests/test_pricing.py:18`, and the
  ruleset blocks the merge.
- The receipt from pull request #1, signed on a GitHub Linux runner, was
  downloaded and verified on a Mac with `qedseal verify --deps-from`. The
  signature, the trusted workflow identity and a clean re-run all matched
  (accepted).

The demo's spec is not approved by a human, so its claims stop at T1/S1. Spec
approval needs a person at a terminal with the approval key, and the agent that
ran this release has no such key on purpose. T2 and T4 on approved specs are
covered by the fixture tests above.

The action step took 3 min 31 s on pull request #1 and 2 min 28 s on pull
request #2, most of it building qedseal from source because 0.3.0 was not
published yet.
