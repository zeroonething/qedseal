from __future__ import annotations

import sys

from qedseal_python.models import RunSettings, StepParams
from qedseal_python.process import run_process
from qedseal_python.t0 import run_t0
from qedseal_python.t1 import run_t1

from .conftest import listing, write


def params(root, changed=(), config=None, timeout_ms=120_000):
    return StepParams(
        root=str(root),
        adapterConfig=config or {},
        settings=RunSettings(stepTimeoutMs=timeout_ms),
        changedFiles=list(changed),
        functions=[],
    )


def test_t0_accepts_a_clean_project_and_leaves_no_files(project):
    before = listing(project)
    mypy, lint = run_t0(params(project, ["src/shop/pricing.py"]))
    assert (mypy["tier"], mypy["step"], mypy["verdict"]) == ("T0", "mypy", "accepted"), mypy["summary"]
    assert (lint["step"], lint["verdict"]) == ("lint", "accepted"), lint["summary"]
    assert lint["command"]["argv"][-1] == "src/shop/pricing.py"
    assert mypy["command"]["cwd"] == "."
    assert isinstance(mypy["durationMs"], int)
    assert listing(project) == before


def test_t0_refuses_type_and_lint_errors(project):
    write(project, {"src/shop/bad.py": "import os\n\n\ndef f() -> int:\n    return 'x'\n"})
    mypy, lint = run_t0(params(project, ["src/shop/bad.py"]))
    assert mypy["verdict"] == "refused"
    assert "Incompatible return value" in mypy["summary"]
    assert lint["verdict"] == "refused"
    assert "F401" in lint["summary"]


def test_ruff_does_not_flag_the_spec_file_name(project):
    # N999 (invalid module name) would flag every `*.qed.py`; the adapter turns it off for them.
    (project / "pyproject.toml").write_text(
        '[project]\nname = "shop"\nversion = "0"\n\n[tool.ruff.lint]\nextend-select = ["N"]\n'
    )
    _, lint = run_t0(params(project, ["src/shop/pricing.qed.py"]))
    assert lint["verdict"] == "accepted", lint["summary"]
    assert "--extend-per-file-ignores=*.qed.py:N999" in lint["command"]["argv"]
    _, lint = run_t0(params(project, ["src/shop/pricing.py"]))
    assert not any(a.startswith("--extend-per-file-ignores") for a in lint["command"]["argv"])


def test_t0_lint_skipped_without_a_linter_or_changed_files(project):
    (project / "pyproject.toml").write_text('[project]\nname = "shop"\nversion = "0"\n')
    _, lint = run_t0(params(project, ["src/shop/pricing.py"]))
    assert (lint["verdict"], lint["summary"]) == ("skipped", "no lint command configured")
    _, lint = run_t0(params(project, [], {"lintCommand": [sys.executable, "-m", "ruff", "check"]}))
    assert (lint["verdict"], lint["summary"]) == ("skipped", "no changed files to lint")


def test_missing_tool_is_could_not_tell(project):
    mypy, _ = run_t0(params(project, config={"typeCommand": [sys.executable, "-m", "no_such_type_checker"]}))
    assert mypy["verdict"] == "could-not-tell"
    assert mypy["details"] == {"toolMissing": "no_such_type_checker"}
    (tests,) = run_t1(params(project, config={"testCommand": ["/no/such/program"]}))
    assert tests["verdict"] == "could-not-tell"
    assert "could not start" in tests["summary"]


def test_t1_runs_the_project_tests(project):
    (tests,) = run_t1(params(project))
    assert (tests["tier"], tests["step"], tests["verdict"]) == ("T1", "tests", "accepted"), tests["summary"]
    write(project, {"tests/test_fail.py": "def test_fails() -> None:\n    assert 1 == 2\n"})
    (tests,) = run_t1(params(project))
    assert tests["verdict"] == "refused"
    assert tests["details"]["exitCode"] == 1


def test_no_tests_collected_is_not_a_refusal(tmp_path):
    write(tmp_path, {"pyproject.toml": ""})
    (tests,) = run_t1(params(tmp_path))
    assert tests["verdict"] == "could-not-tell"
    assert tests["details"]["exitCode"] == 5


def test_a_timeout_is_never_a_refusal(project):
    config = {"testCommand": [sys.executable, "-c", "import time; time.sleep(30)"]}
    (tests,) = run_t1(params(project, config=config, timeout_ms=500))
    assert tests["verdict"] == "could-not-tell"
    assert tests["details"]["timedOut"] is True
    assert "timed out after 500 ms" in tests["summary"]
    assert tests["durationMs"] < 10_000


def test_secrets_are_not_forwarded(project, monkeypatch):
    monkeypatch.setenv("GITHUB_TOKEN", "ghp_fake")
    monkeypatch.setenv("AWS_SECRET_ACCESS_KEY", "fake-secret")
    monkeypatch.setenv("PYTHONPATH", "/parent/path")
    script = "import json, os; print(json.dumps(dict(os.environ)))"
    r = run_process([sys.executable, "-c", script], str(project), 30_000, {"PYTHONPATH": "/ours"})
    assert r.exit_code == 0
    import json

    env = json.loads(r.stdout)
    assert "GITHUB_TOKEN" not in env
    assert "AWS_SECRET_ACCESS_KEY" not in env
    assert env["PYTHONPATH"] == "/ours"
    assert env["PATH"]
    assert env["PYTHONHASHSEED"] == "0"
    # The same holds for a project's own test command.
    check = "import os, sys; sys.exit(1 if {'GITHUB_TOKEN', 'AWS_SECRET_ACCESS_KEY'} & set(os.environ) else 0)"
    (tests,) = run_t1(params(project, config={"testCommand": [sys.executable, "-c", check]}))
    assert tests["verdict"] == "accepted"
