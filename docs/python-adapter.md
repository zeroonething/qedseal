# The Python adapter

`qedseal-python` runs QEDseal's ladder on Python code. It speaks the same
adapter protocol as the TypeScript adapter ([adapter-protocol.md](adapter-protocol.md)),
so the core, the receipts, the viewer and the GitHub Action work the same way.
It needs Python 3.11 or newer.

## Install

```sh
pip install qedseal-cli "qedseal-python[all]"
qedseal init --agents-md      # in your own terminal, once
```

`qedseal-cli` installs the `qedseal` command as a native binary, so you don't
need Node or Rust. (PyPI didn't allow the plain name `qedseal`.)
`qedseal-python[all]` brings the adapter plus mypy, pytest, Hypothesis, mutmut
and CrossHair. Install them into the environment your project runs in.

- With uv, `uv add --dev qedseal-cli "qedseal-python[all]"`. `qedseal init` sees
  `uv.lock` and runs the adapter through `uv run`.
- With Poetry, `poetry add --group dev qedseal-cli "qedseal-python[all]"`.
  `qedseal init` sees `poetry.lock` and uses `poetry run`.
- With plain pip, activate your virtualenv first. `qedseal init` uses the
  `python3` on PATH.

`qedseal init` picks the Python adapter when the repository has a
`pyproject.toml`, `setup.py`, `setup.cfg` or `requirements.txt` and no
`package.json` or `tsconfig.json`. For a Python backend with a TypeScript
frontend in one repository, pass `qedseal init --adapter python`.

## What each tier runs

| Tier | Step | What runs |
| --- | --- | --- |
| T0 | `mypy` | `python -m mypy` with your mypy config. |
| T0 | `lint` | ruff when `[tool.ruff]`, `ruff.toml` or `.ruff.toml` exists, flake8 when `.flake8` or a `[flake8]` section exists. Skipped when you have neither. |
| T1 | `tests` | `python -m pytest -q`, or `adapterConfig.testCommand`. |
| T2 | `properties` | The approved Hypothesis properties, with a fixed seed and no example database, so a re-run sees the same inputs. |
| T2 | `mutation` | mutmut 3, only on the function's own lines, in a temporary copy of the project. Below the threshold (80% by default) is refused. |
| T4 | `crosshair` | CrossHair on the approved properties, for functions whose spec opts in. |

`adapterConfig` in `qedseal.config.json` can set `typeCommand`, `lintCommand`,
`testCommand`, `pythonPath` (where your packages live, `src` by default when it
exists) and `t4TimeoutS`.

Nothing is written into your project. Caches, mutmut's working copy and
CrossHair's wrappers go to temporary directories, and the tools get a scrubbed
environment, so tokens and cloud credentials never reach them.

## Specs

A spec sits beside the module it covers. `src/shop/pricing.py` gets
`src/shop/pricing.qed.py`.

```python
from hypothesis import assume
from hypothesis import strategies as st
from qedseal_python import define_spec

from shop.pricing import clamp

spec = define_spec(num_runs=200, t4=["clamp"])

ints = st.integers(min_value=-10_000, max_value=10_000)


@spec.property("clamp", x=ints, lo=ints, hi=ints)
def result_is_within_the_range(x: int, lo: int, hi: int) -> None:
    assume(lo <= hi)
    assert lo <= clamp(x, lo, hi) <= hi
```

A property is a plain function with type annotations whose body asserts. The
decorator's first argument is the function it covers. For a method that's the
method's own name, so `"total"` covers `Cart.total`. The keyword arguments are
Hypothesis strategies for the parameters, and a parameter without one uses
`st.from_type` on its annotation. `assume()` works as it does in Hypothesis.

`qedseal spec draft --function clamp` writes a placeholder that fails on
purpose. Replace it with real properties, then a human runs
`qedseal spec approve src/shop/pricing.qed.py`. The core reads spec files
without running them, so keep `spec = define_spec(...)` at the top level and the
`@spec.property(...)` decorators on top-level functions.

## T4 with CrossHair

T2 checks properties on a few hundred generated inputs. T4 asks CrossHair to
check them on every input, symbolically, using the type annotations rather than
the strategies. So an `int` there means any int, and preconditions belong in
`assume()`.

A function gets T4 when its approved spec lists it in `define_spec(t4=[...])`
and T2 passed. The step is accepted only when CrossHair reports that it
explored every path for every property. If it finds an input that breaks a
property, the step is refused and the receipt carries that input. If it runs
out of time (30 s of CPU per property by default, `t4TimeoutS` to change it)
or hits something it can't model, the step is could-not-tell. Most real
functions with loops over strings or big data structures end there, and that's
the honest answer, which is why T4 is opt-in.

There is no T3 adapter yet, so a claim that reaches T4 reads `T4/S3 (T3 not run)`.

A property whose `assume()` rejects every input passes vacuously under
CrossHair. T2 catches that first, since Hypothesis reports it as unsatisfiable
and refuses it, and T4 only runs after T2 passed.

## T5 with Dafny

A function can also opt in to T5 with `define_spec(t5={"clamp": <strategy of
argument tuples>})` and a Dafny model beside the source
(`src/shop/pricing.qed.dfy`). Dafny proves the model, and the adapter's
`differential` step checks that the shipped function returns the same results
as the model translated to Python. [dafny.md](dafny.md) has the details.

## Weakening detection

On top of the TypeScript rules, a Python change is refused when it deletes or
loosens an `assert`, a `self.assert*` call or a `pytest.raises`, removes a test,
skips one (`@pytest.mark.skip`, `skipif`, `xfail`, `unittest.skip`,
`pytestmark`, `pytest.skip()`, `self.skipTest()`), adds `Any`,
`# type: ignore`, `# noqa` or `# pylint: disable`, removes or changes an
approved property, lowers `num_runs` or `max_examples`, or drops a T4 or T5 opt-in.

## Frameworks

Flask, Django and FastAPI projects work as long as the logic QEDseal checks can
be imported and called. The adapter uses your own mypy and pytest config, so
django-stubs and pytest-django work when your project already sets them up.
Specs are best on the pure functions your views and routes call.

## Limits

- mutmut 3 does not run on native Windows. The mutation step is could-not-tell
  there, so use WSL.
- mutmut maps mutants to import names for a `src/` layout or packages at the
  repository root. Other layouts give could-not-tell with an explanation.
- Re-checking a receipt in a clean checkout needs the project's dependencies.
  `qedseal init` sets `verify.installCommand` to `uv sync --frozen`,
  `poetry install`, or a pip install, and `qedseal verify --deps-from <dir>`
  links an existing `.venv` instead.
