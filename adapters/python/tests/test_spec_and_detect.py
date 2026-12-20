from __future__ import annotations

import os
import sys

import pytest
from hypothesis import strategies as st

from qedseal_python import SpecError, define_spec
from qedseal_python.detect import detect, resolve_config

from .conftest import write


def test_define_spec_registers_properties_in_order():
    spec = define_spec(num_runs=50, t4=["clamp"])

    @spec.property("clamp", x=st.integers())
    def first(x: int) -> None:
        pass

    @spec.property("clamp")
    def second(x: int) -> None:
        pass

    @spec.property("total")
    def third() -> None:
        pass

    assert spec.num_runs == 50
    assert spec.t4 == ["clamp"]
    registry = spec.registry()
    assert list(registry) == ["clamp", "total"]
    assert [p.name for p in registry["clamp"]] == ["first", "second"]
    name, fn, strategies = registry["clamp"][0]
    assert (name, fn) == ("first", first)
    assert set(strategies) == {"x"}
    # A method is keyed by its bare name: "total" covers Cart.total.
    assert [p.name for p in spec.properties_for("Cart.total")] == ["third"]
    assert spec.properties_for("missing") == []
    # The decorated function is returned unchanged.
    assert first(1) is None


def test_define_spec_defaults_and_errors():
    spec = define_spec()
    assert spec.num_runs is None
    assert spec.t4 == []
    with pytest.raises(SpecError):
        define_spec(num_runs=0)
    with pytest.raises(SpecError):
        define_spec(t4="clamp")

    @spec.property("f")
    def p() -> None:
        pass

    with pytest.raises(SpecError):
        spec.property("f")(p)


def test_detect(tmp_path):
    assert detect(str(tmp_path / "missing"))["supported"] is False
    assert detect(str(tmp_path))["supported"] is False

    write(tmp_path, {"requirements-dev.txt": "pytest\n"})
    result = detect(str(tmp_path))
    assert result["supported"] is True
    assert "requirements-dev.txt found" in result["reasons"]
    s = result["suggested"]
    assert s["pythonPath"] == ["."]
    assert s["lintCommand"] == []
    assert s["typeCommand"][1:] == ["-m", "mypy", "."]
    assert s["testCommand"][1:] == ["-m", "pytest", "-q"]

    write(tmp_path, {"setup.cfg": "[flake8]\nmax-line-length = 100\n[mypy]\nfiles = pkg\n", "src/pkg/__init__.py": ""})
    s = detect(str(tmp_path))["suggested"]
    assert s["lintCommand"][1:] == ["-m", "flake8"]
    assert s["typeCommand"][1:] == ["-m", "mypy"]
    assert s["pythonPath"] == ["src", "."]

    write(tmp_path, {"ruff.toml": ""})
    assert detect(str(tmp_path))["suggested"]["lintCommand"][1:] == ["-m", "ruff", "check"]


def test_commands_say_python_not_a_machine_path(tmp_path, monkeypatch):
    write(tmp_path, {"pyproject.toml": "[tool.ruff]\n"})
    monkeypatch.setattr(sys, "executable", str(tmp_path / ".venv" / "bin" / "python"))
    s = detect(str(tmp_path))["suggested"]
    assert s["testCommand"][0] == s["typeCommand"][0] == s["lintCommand"][0] == "python"


def test_python_runs_as_the_adapters_own_interpreter(tmp_path):
    from qedseal_python.process import run_process

    r = run_process(["python", "-c", "import sys; print(sys.executable)"], str(tmp_path), 30_000)
    assert r.exit_code == 0, r.stderr
    assert os.path.samefile(r.stdout.strip(), sys.executable)


def test_adapter_config_overrides(tmp_path):
    cfg = resolve_config(
        str(tmp_path),
        {"typeCommand": ["mypy"], "lintCommand": [], "testCommand": ["pytest"], "pythonPath": ["lib"]},
    )
    assert (cfg.type_command, cfg.lint_command, cfg.test_command, cfg.python_path) == (
        ["mypy"],
        [],
        ["pytest"],
        ["lib"],
    )
