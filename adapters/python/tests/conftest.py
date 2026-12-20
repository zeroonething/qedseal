from __future__ import annotations

import json
import subprocess
import sys
import textwrap
from collections.abc import Callable
from pathlib import Path
from typing import Any

import pytest

PRICING = """\
def discount(price: int, pct: int) -> int:
    return price - price * pct // 100


class Cart:
    def __init__(self, prices: list[int]) -> None:
        self.prices = prices

    def total(self) -> int:
        result = 0
        for p in self.prices:
            result = result + p
        return result


def noop() -> None:
    pass
"""

SPEC = """\
from hypothesis import assume
from hypothesis import strategies as st
from qedseal_python import define_spec

from shop.pricing import Cart, discount, noop

spec = define_spec(t4=["discount"])


@spec.property("discount", price=st.integers(0, 10_000), pct=st.integers(0, 100))
def matches_the_formula(price: int, pct: int) -> None:
    assert discount(price, pct) == price - price * pct // 100


@spec.property("discount", price=st.integers(0, 10_000))
def zero_percent_is_identity(price: int) -> None:
    assert discount(price, 0) == price


@spec.property("discount", price=st.integers(-10, 10_000), pct=st.integers(-10, 110))
def never_above_price(price: int, pct: int) -> None:
    assume(price >= 0 and 0 <= pct <= 100)
    assert discount(price, pct) <= price


@spec.property("total", prices=st.lists(st.integers(-100, 100), max_size=5))
def total_is_sum(prices: list[int]) -> None:
    assert Cart(prices).total() == sum(prices)


@spec.property("noop")
def runs_without_error() -> None:
    noop()
"""


def write(root: Path, files: dict[str, str]) -> None:
    for name, content in files.items():
        path = root / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(textwrap.dedent(content), "utf-8")


@pytest.fixture
def project(tmp_path: Path) -> Path:
    """A tiny src-layout project with a spec, a passing test and ruff configured."""
    root = tmp_path / "proj"
    write(
        root,
        {
            "pyproject.toml": '[project]\nname = "shop"\nversion = "0"\n\n[tool.ruff]\n',
            "src/shop/__init__.py": "",
            "src/shop/pricing.py": PRICING,
            "src/shop/pricing.qed.py": SPEC,
            "tests/test_pricing.py": (
                "from shop.pricing import discount\n\n\n"
                "def test_discount() -> None:\n    assert discount(100, 10) == 90\n"
            ),
        },
    )
    return root


def listing(root: Path) -> list[str]:
    return sorted(str(p.relative_to(root)) for p in root.rglob("*"))


AdapterRun = Callable[[list[dict[str, Any]], Path], tuple[list[dict[str, Any]], subprocess.CompletedProcess[str]]]


@pytest.fixture
def run_adapter() -> AdapterRun:
    def run(requests: list[dict[str, Any]], cwd: Path) -> tuple[list[dict[str, Any]], subprocess.CompletedProcess[str]]:
        stdin = "".join(json.dumps(r) + "\n" for r in requests)
        proc = subprocess.run(
            [sys.executable, "-P", "-m", "qedseal_python"],
            input=stdin,
            capture_output=True,
            text=True,
            cwd=cwd,
            timeout=300,
            check=False,
        )
        responses = [json.loads(line) for line in proc.stdout.splitlines()]
        return responses, proc

    return run
