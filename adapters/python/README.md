# qedseal-python

The QEDseal adapter for Python. It runs mypy, ruff or flake8, the project's
tests, approved Hypothesis properties and mutmut mutation testing, and reports
the results to the QEDseal core over the
[adapter protocol](https://github.com/zeroonething/qedseal/blob/main/docs/adapter-protocol.md).

Install it into the project's own environment (the adapter runs every tool with
the interpreter it runs in):

```sh
python -m pip install 'qedseal-python[all]'
```

and point `qedseal.config.json` at it:

```json
{ "adapter": { "id": "python", "command": ["python", "-P", "-m", "qedseal_python"] } }
```

## Specs

A spec `<module>.qed.py` sits beside `<module>.py`:

```python
# src/shop/pricing.qed.py covers src/shop/pricing.py
from hypothesis import strategies as st
from qedseal_python import define_spec
from shop.pricing import clamp

spec = define_spec(num_runs=200, t4=["clamp"])  # both keyword arguments are optional


@spec.property("clamp", lo=st.integers(), x=st.integers(), hi=st.integers())
def values_inside_are_unchanged(lo: int, x: int, hi: int) -> None:
    lo, x, hi = sorted([lo, x, hi])
    assert clamp(x, lo, hi) == x
```

The first argument names the function; a method is named by its bare method
name (`"total"` covers `Cart.total`). Keyword arguments are Hypothesis
strategies per parameter; a parameter without one is drawn with
`st.from_type` of its annotation. Properties may call `hypothesis.assume`.

## adapterConfig

| key | default |
| --- | --- |
| `pythonPath` | `["src", "."]` when `src/` exists, else `["."]` |
| `typeCommand` | `python -m mypy` (plus `src` or `.` when the mypy config names no `files`) |
| `lintCommand` | `python -m ruff check` or `python -m flake8` when configured, else none |
| `testCommand` | `python -m pytest -q` |

## License

Apache-2.0
