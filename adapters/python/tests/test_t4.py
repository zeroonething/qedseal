from __future__ import annotations

import json

import pytest

from qedseal_python.models import FunctionRef, RunSettings, SpecRef, T2Params
from qedseal_python.protocol import handle_line
from qedseal_python.t2 import run_t2
from qedseal_python.t4 import classify, parse_messages, run_t4

from .conftest import listing, write

MATH = """\
def clamp(x: int, lo: int, hi: int) -> int:
    if x < lo:
        return lo
    if x > hi:
        return hi
    return x


def safe_abs(x: int) -> int:
    if x * 7 == 86_415:  # Only x == 12345; Hypothesis mines literals, so the bug value is not one.
        return -1
    return abs(x)


def checksum(s: str) -> int:
    total = 0
    for ch in s * 3:
        total = (total * 31 + ord(ch)) % 1_000_003
    return total
"""

SPEC = """\
from hypothesis import assume
from hypothesis import strategies as st

from qedseal_python import define_spec
from mathy.ops import checksum, clamp, safe_abs

spec = define_spec(t4=["clamp", "safe_abs", "checksum"])


@spec.property("clamp", lo=st.integers(), x=st.integers(), hi=st.integers())
def stays_in_range(lo: int, x: int, hi: int) -> None:
    assume(lo <= hi)
    assert lo <= clamp(x, lo, hi) <= hi


@spec.property("safe_abs", x=st.integers())
def never_negative(x: int) -> None:
    assert safe_abs(x) >= 0


@spec.property("checksum", s=st.text())
def checksum_is_bounded(s: str) -> None:
    # True for every string, but the loop runs len(s) * 3 times: paths never run out.
    assert 0 <= checksum(s) < 1_000_003


@spec.property("checksum", s=st.text())
def untyped(s) -> None:  # type: ignore[no-untyped-def]
    assert checksum(s) >= 0
"""


@pytest.fixture
def mathy(tmp_path):
    root = tmp_path / "mathy"
    write(
        root,
        {
            "pyproject.toml": '[project]\nname = "mathy"\nversion = "0"\n',
            "src/mathy/__init__.py": "",
            "src/mathy/ops.py": MATH,
            "src/mathy/ops.qed.py": SPEC,
        },
    )
    return root


def params(root, name, properties, t4_timeout_s=10, step_timeout_ms=120_000):
    return T2Params(
        root=str(root),
        adapterConfig={"t4TimeoutS": t4_timeout_s},
        settings=RunSettings(seed=42, numRuns=100, stepTimeoutMs=step_timeout_ms),
        function=FunctionRef("src/mathy/ops.py", name, 1, 6),
        spec=SpecRef("src/mathy/ops.qed.py", "h", "S3", list(properties)),
    )


def test_confirmed_over_all_paths_is_accepted(mathy):
    before = listing(mathy)
    (step,) = run_t4(params(mathy, "clamp", ["stays_in_range"]))
    assert (step["tier"], step["step"], step["verdict"]) == ("T4", "crosshair", "accepted"), step["summary"]
    d = step["details"]
    assert d["perConditionTimeoutS"] == 10
    assert (d["propertiesChecked"], d["propertiesConfirmed"]) == (1, 1)
    assert d["crosshairVersion"] == "0.0.118"
    assert step["command"]["argv"][1:4] == ["-P", "-m", "qedseal_python.t4"]
    assert "--per-condition-timeout" in step["command"]["argv"]
    assert isinstance(step["durationMs"], int)
    assert listing(mathy) == before


def test_counterexample_hypothesis_misses_is_refused(mathy):
    # A run of Hypothesis's examples does not hit x == 12345 ...
    props, _ = run_t2(params(mathy, "safe_abs", ["never_negative"]))
    assert props["verdict"] == "accepted", props["summary"]
    # ... CrossHair solves for it.
    (step,) = run_t4(params(mathy, "safe_abs", ["never_negative"]))
    assert step["verdict"] == "refused", step["summary"]
    assert step["details"]["counterexample"] == "never_negative(12345)"
    assert "never_negative(12345)" in step["summary"]
    assert "AssertionError" in step["summary"]
    assert step["details"]["propertiesConfirmed"] == 0


def test_not_exhausted_within_budget_is_could_not_tell(mathy):
    (step,) = run_t4(params(mathy, "checksum", ["checksum_is_bounded"], t4_timeout_s=1))
    assert step["verdict"] == "could-not-tell", step["summary"]
    assert "could not explore every path" in step["summary"]
    assert step["details"]["perConditionTimeoutS"] == 1
    assert (step["details"]["propertiesChecked"], step["details"]["propertiesConfirmed"]) == (1, 0)


def test_missing_annotation_is_could_not_tell(mathy):
    (step,) = run_t4(params(mathy, "checksum", ["untyped"]))
    assert step["verdict"] == "could-not-tell"
    assert "parameter 's' of property 'untyped' has no type annotation" in step["summary"]


def test_parsing_crosshair_output():
    out = (
        "/t/w.py:10: info: Confirmed over all paths.\n"
        "/t/w.py:20: info: Not confirmed.\n"
        "/t/w.py:33: error: AssertionError:  when calling _qed_t4_p(12345)\n"
        "/t/w.py:43: error: SideEffectDetected: We've blocked a file writing operation on x."
        " when calling _qed_t4_q(0)\n"
    )
    m = parse_messages(out)
    assert [x.line for x in m] == [10, 20, 33, 43]
    assert classify("p", [m[0]]).status == "confirmed"
    assert classify("p", [m[1]]).status == "not-confirmed"
    found = classify("p", [m[2]])
    assert (found.status, found.counterexample) == ("counterexample", "p(12345)")
    # A side effect CrossHair blocked is a limit, not a finding.
    assert classify("q", [m[3]]).status == "problem"
    assert classify("r", []).status == "missing"


def test_t4_over_the_protocol_and_unknown_methods(mathy):
    bad, _ = handle_line(
        json.dumps(
            {
                "id": 1,
                "method": "t4",
                "params": {
                    "root": str(mathy),
                    "adapterConfig": {"t4TimeoutS": 0},
                    "function": {"file": "src/mathy/ops.py", "name": "clamp", "startLine": 1, "endLine": 6},
                    "spec": {"file": "src/mathy/ops.qed.py", "properties": ["stays_in_range"], "t4": True},
                },
            }
        )
    )
    assert bad["error"]["kind"] == "usage"
    assert "t4TimeoutS" in bad["error"]["message"]
    unknown, _ = handle_line('{"id": 2, "method": "t5", "params": {}}')
    assert unknown["error"]["kind"] == "usage"
    assert unknown["error"]["message"].startswith("unknown method: t5")
