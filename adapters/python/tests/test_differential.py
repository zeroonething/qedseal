"""T5's differential step: the shipped function against a Dafny model translated to Python.

Translating the model needs ``dafny`` (4.11) on PATH. Without it these tests
skip, unless QEDSEAL_REQUIRE_DAFNY=1, where they fail.
"""

from __future__ import annotations

import json
import os
import shutil
import subprocess

import pytest
from hypothesis import strategies as st

from qedseal_python import define_spec
from qedseal_python.differential import run_differential
from qedseal_python.models import DifferentialParams, FunctionRef, ModelRef, RunSettings, SpecRef
from qedseal_python.protocol import handle_line
from qedseal_python.spec import SpecError

from .conftest import listing, write

MODEL = """\
function clamp(x: int, lo: int, hi: int): int
  requires lo <= hi
  ensures lo <= clamp(x, lo, hi) <= hi
{
  if x < lo then lo else if x > hi then hi else x
}

function half(x: int): int
{
  x / 2
}

function reverse(xs: seq<int>): seq<int>
{
  if |xs| == 0 then [] else reverse(xs[1..]) + [xs[0]]
}
"""

PRICING = """\
def clamp(x: int, lo: int, hi: int) -> int:
    if lo > hi:
        raise ValueError("empty range")
    return max(lo, min(x, hi))


def half(x: float) -> float:
    return x / 2


def reverse(xs: list[int]) -> list[int]:
    return xs[::-1]


def discount(price: int) -> int:
    return price


class Cart:
    def total(self) -> int:
        return 0
"""

SPEC = """\
from hypothesis import strategies as st

from qedseal_python import define_spec

small = st.integers(min_value=-20, max_value=20)

spec = define_spec(
    num_runs=150,
    t5={
        "clamp": st.tuples(small, small, small).filter(lambda a: a[1] <= a[2]),
        "half": st.tuples(st.floats(allow_nan=False)),
        "reverse": st.lists(small, max_size=6),
        "discount": st.tuples(small),
        "total": st.tuples(),
    },
)
"""


@pytest.fixture(scope="session")
def translated(tmp_path_factory: pytest.TempPathFactory) -> str:
    """The model translated to Python once, as the core does."""
    dafny = shutil.which("dafny")
    if dafny is None:
        if os.environ.get("QEDSEAL_REQUIRE_DAFNY") == "1":
            pytest.fail("QEDSEAL_REQUIRE_DAFNY is set but dafny is not on PATH")
        pytest.skip("dafny is not on PATH")
    work = tmp_path_factory.mktemp("dafny")
    model = work / "pricing.qed.dfy"
    model.write_text(MODEL, "utf-8")
    proc = subprocess.run(
        [dafny, "translate", "py", "--no-verify", "--include-runtime", "-o", str(work / "model"), str(model)],
        capture_output=True,
        text=True,
        timeout=300,
        check=False,
    )
    assert proc.returncode == 0, proc.stdout + proc.stderr
    out = work / "model-py"
    assert (out / "module_.py").is_file()
    return str(out)


@pytest.fixture
def shop(tmp_path):
    root = tmp_path / "shop"
    write(
        root,
        {
            "pyproject.toml": '[project]\nname = "shop"\nversion = "0"\n',
            "src/shop/__init__.py": "",
            "src/shop/pricing.py": PRICING,
            "src/shop/pricing.qed.py": SPEC,
            "src/shop/pricing.qed.dfy": MODEL,
        },
    )
    return root


def run(root, model_path, name, seed=42):
    (step,) = run_differential(
        DifferentialParams(
            root=str(root),
            adapterConfig={},
            settings=RunSettings(seed=seed, numRuns=100, stepTimeoutMs=120_000),
            function=FunctionRef("src/shop/pricing.py", name, 1, 4),
            spec=SpecRef("src/shop/pricing.qed.py", "h", "S3", []),
            model=ModelRef("src/shop/pricing.qed.dfy", name.rsplit(".", 1)[-1], model_path),
        )
    )
    assert (step["tier"], step["step"]) == ("T3", "differential")
    assert step["details"]["seed"] == seed
    assert step["details"]["model"] == "src/shop/pricing.qed.dfy"
    assert isinstance(step["durationMs"], int)
    return step


def test_a_function_that_matches_its_model_is_accepted(shop, translated):
    before = listing(shop)
    step = run(shop, translated, "clamp", seed=7)
    assert step["verdict"] == "accepted", step["summary"]
    # The spec's num_runs overrides the run's.
    assert step["details"]["numRuns"] == 150
    assert step["summary"] == "clamp matched the proven model on 150 generated inputs (seed 7)"
    assert "counterexample" not in step["details"]
    assert listing(shop) == before


def test_sequences_go_to_the_model_and_back(shop, translated):
    # A list value (not a tuple) is one argument; a Dafny seq comes back as a list.
    step = run(shop, translated, "reverse")
    assert step["verdict"] == "accepted", step["summary"]


def test_a_mismatch_is_refused_with_the_shrunk_counterexample(shop, translated):
    pricing = shop / "src/shop/pricing.py"
    pricing.write_text(
        pricing.read_text("utf-8").replace(
            "    return max(lo, min(x, hi))", "    if x > hi:\n        return hi + 1\n    return max(lo, min(x, hi))"
        ),
        "utf-8",
    )
    step = run(shop, translated, "clamp")
    assert step["verdict"] == "refused", step["summary"]
    assert step["details"]["counterexample"] == "(1, 0, 0)"
    assert step["summary"] == (
        "clamp disagrees with the proven model for arguments (1, 0, 0): "
        "the shipped function returned 1 where the model returns 0 (seed 42)"
    )


def test_a_shipped_function_that_throws_is_refused(shop, translated):
    pricing = shop / "src/shop/pricing.py"
    pricing.write_text(
        pricing.read_text("utf-8").replace(
            "    return max(lo, min(x, hi))",
            "    if x == hi and lo < hi:\n        raise RuntimeError('boom')\n    return max(lo, min(x, hi))",
        ),
        "utf-8",
    )
    step = run(shop, translated, "clamp")
    assert step["verdict"] == "refused", step["summary"]
    assert "the shipped function threw (RuntimeError: boom) where the model returns" in step["summary"]
    assert isinstance(step["details"]["counterexample"], str)


def test_a_model_without_the_function_is_refused(shop, translated):
    step = run(shop, translated, "discount")
    assert step["verdict"] == "refused", step["summary"]
    assert step["summary"] == "the model has no top-level function or method `discount`"


def test_values_the_model_cannot_take_are_could_not_tell(shop, translated):
    step = run(shop, translated, "half")
    assert step["verdict"] == "could-not-tell", step["summary"]
    assert step["summary"].startswith("the differential test cannot compare these values: an argument of type float")


def test_a_function_without_a_t5_entry_is_refused(shop, translated):
    pricing = shop / "src/shop/pricing.py"
    pricing.write_text(pricing.read_text("utf-8") + "\n\ndef other(x: int) -> int:\n    return x\n", "utf-8")
    step = run(shop, translated, "other")
    assert step["verdict"] == "refused", step["summary"]
    assert step["summary"] == (
        'spec src/shop/pricing.qed.py has no t5 entry for other: add `t5={"other": st.tuples(...)}` to define_spec(...)'
    )


def test_a_method_is_could_not_tell(shop, translated):
    step = run(shop, translated, "Cart.total")
    assert step["verdict"] == "could-not-tell", step["summary"]
    assert "differential testing of a method (Cart.total) is not supported yet" in step["summary"]


def test_a_missing_translation_is_refused(shop, tmp_path):
    step = run(shop, str(tmp_path / "nowhere"), "clamp")
    assert step["verdict"] == "refused", step["summary"]
    assert step["summary"].startswith("the translated model could not be loaded")


def test_define_spec_t5_validation():
    strategy = st.tuples(st.integers())
    spec = define_spec(t5={"clamp": strategy})
    assert spec.t5 == {"clamp": strategy}
    assert spec.t5_for("clamp") is strategy
    assert spec.t5_for("Range.clamp") is strategy
    assert spec.t5_for("other") is None
    assert define_spec().t5 == {}
    with pytest.raises(SpecError, match="t5 must be a dict"):
        define_spec(t5=["clamp"])  # type: ignore[arg-type]
    with pytest.raises(SpecError, match="t5 keys must be function names"):
        define_spec(t5={"": strategy})
    with pytest.raises(SpecError, match="t5 keys must be function names"):
        define_spec(t5={1: strategy})  # type: ignore[dict-item]
    with pytest.raises(SpecError, match=r"t5\['clamp'\] must be a Hypothesis strategy, got int"):
        define_spec(t5={"clamp": 3})  # type: ignore[dict-item]


def test_differential_over_the_protocol_needs_a_model(shop):
    params = {
        "root": str(shop),
        "function": {"file": "src/shop/pricing.py", "name": "clamp", "startLine": 1, "endLine": 4},
        "spec": {"file": "src/shop/pricing.qed.py", "properties": [], "t5": True},
        "model": {"file": "src/shop/pricing.qed.dfy", "name": "clamp"},
    }
    bad, _ = handle_line(json.dumps({"id": 1, "method": "differential", "params": params}))
    assert bad["error"]["kind"] == "usage"
    assert bad["error"]["message"] == "params.model needs non-empty string file, name and path"
