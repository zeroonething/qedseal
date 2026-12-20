"""T0: types (mypy) and lint (ruff or flake8 on the changed files)."""

from __future__ import annotations

import os
import shutil
import tempfile
from collections.abc import Callable
from pathlib import Path

from qedseal_python.detect import ResolvedConfig, module_missing, python_path_env, resolve_config
from qedseal_python.models import Details, RunCommand, StepParams, StepResult, Tier, Verdict
from qedseal_python.process import ExecResult, run_process, tail, tool_verdict

LINTABLE = (".py", ".pyi")
SUMMARY_LINES = 20

# Exit codes that mean the tool itself did not finish its job, per tool.
# mypy and ruff exit 2 on a crash or a configuration problem; pytest exits 2
# when interrupted, 3 on an internal error, 4 on a usage error and 5 when no
# tests were collected. None of those is a finding.
NOT_A_FINDING: dict[str, set[int]] = {
    "mypy": {2},
    "ruff": {2},
    "pytest": {2, 3, 4, 5},
    "py.test": {2, 3, 4, 5},
}


def tool_name(argv: list[str]) -> str | None:
    """The tool an argv runs: ``python -m <tool>`` or the program's own name."""
    if len(argv) >= 3 and argv[1] == "-m":
        return argv[2]
    if argv:
        base = os.path.basename(argv[0]).lower()
        for suffix in (".exe", ".cmd", ".bat"):
            base = base.removesuffix(suffix)
        return base
    return None


def verdict_for(argv: list[str]) -> Callable[[ExecResult], Verdict]:
    tool = tool_name(argv)
    not_finding = NOT_A_FINDING.get(tool or "", set())

    def verdict_of(r: ExecResult) -> Verdict:
        v = tool_verdict(r)
        if v != "refused":
            return v
        if r.exit_code in not_finding:
            return "could-not-tell"
        # `python -m tool` with the tool not installed is not a finding either.
        if tool is not None and len(argv) >= 3 and argv[1] == "-m" and f"No module named {tool}" in r.stderr:
            return "could-not-tell"
        return v

    return verdict_of


def isolated_cache_env(work: str) -> dict[str, str]:
    """Tool caches go to a temporary directory instead of the repository.

    None of these change a verdict. Hypothesis's example database is kept out
    too, so a test's verdict does not depend on what an earlier local run saved.
    """
    return {
        "MYPY_CACHE_DIR": os.path.join(work, "mypy"),
        "RUFF_CACHE_DIR": os.path.join(work, "ruff"),
        "PYTEST_ADDOPTS": "-p no:cacheprovider",
        "HYPOTHESIS_STORAGE_DIRECTORY": os.path.join(work, "hypothesis"),
    }


def run_tool_step(
    tier: Tier,
    step: str,
    root: str,
    argv: list[str],
    timeout_ms: int,
    label: str,
    python_path: list[str],
    verdict_of: Callable[[ExecResult], Verdict] | None = None,
) -> StepResult:
    """Run one tool step and turn the outcome into a StepResult."""
    command: RunCommand = {"argv": list(argv), "cwd": ".", "timeoutMs": int(timeout_ms)}
    missing = module_missing(argv, root)
    if missing is not None:
        return {
            "tier": tier,
            "step": step,
            "verdict": "could-not-tell",
            "summary": f"{missing} is not installed in this environment; run: python -m pip install {missing}",
            "details": {"toolMissing": missing},
            "command": command,
        }
    work = tempfile.mkdtemp(prefix="qedseal-py-")
    try:
        env = {**python_path_env(root, python_path), **isolated_cache_env(work)}
        r = run_process(argv, root, int(timeout_ms), env)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    verdict = (verdict_of or verdict_for(argv))(r)
    output = "\n".join(s for s in (r.stdout, r.stderr) if s.strip())
    shown = f":\n{tail(output, SUMMARY_LINES)}" if output else ""
    if r.spawn_error is not None:
        summary = f"{label} could not start: {r.spawn_error}"
    elif r.timed_out:
        summary = f"{label} timed out after {int(timeout_ms)} ms"
    elif verdict == "accepted":
        summary = f"{label} passed"
    elif r.exit_code is None:
        summary = f"{label} was killed by {r.signal or 'a signal'}"
    elif verdict == "refused":
        summary = f"{label} failed (exit {r.exit_code}){shown}"
    else:
        summary = f"{label} did not finish (exit {r.exit_code}){shown}"
    details: Details = {"exitCode": r.exit_code}
    if r.timed_out:
        details["timedOut"] = True
    return {
        "tier": tier,
        "step": step,
        "verdict": verdict,
        "summary": summary,
        "details": details,
        "command": command,
        "durationMs": r.duration_ms,
    }


def mypy_step(root: str, cfg: ResolvedConfig, timeout_ms: int) -> StepResult:
    if not cfg.type_command:
        return {"tier": "T0", "step": "mypy", "verdict": "skipped", "summary": "no type command configured"}
    return run_tool_step("T0", "mypy", root, cfg.type_command, timeout_ms, "mypy", cfg.python_path)


SPEC_SUFFIX = ".qed.py"


def lintable_files(root: str, changed_files: list[str]) -> list[str]:
    return [f for f in changed_files if f.endswith(LINTABLE) and Path(root, f).is_file()]


def lint_step(root: str, cfg: ResolvedConfig, changed_files: list[str], timeout_ms: int) -> StepResult:
    if not cfg.lint_command:
        return {"tier": "T0", "step": "lint", "verdict": "skipped", "summary": "no lint command configured"}
    files = lintable_files(root, changed_files)
    if not files:
        return {"tier": "T0", "step": "lint", "verdict": "skipped", "summary": "no changed files to lint"}
    label = tool_name(cfg.lint_command) or "lint"
    argv = [*cfg.lint_command]
    if label == "ruff" and any(f.endswith(SPEC_SUFFIX) for f in files):
        # `pricing.qed.py` is QEDseal's naming convention, not a module name,
        # so ruff's N999 (invalid module name) must not fail the spec file.
        argv.append(f"--extend-per-file-ignores=*{SPEC_SUFFIX}:N999")
    return run_tool_step("T0", "lint", root, [*argv, *files], timeout_ms, label, cfg.python_path)


def run_t0(params: StepParams) -> list[StepResult]:
    cfg = resolve_config(params.root, params.adapterConfig)
    timeout_ms = params.settings.stepTimeoutMs
    return [
        mypy_step(params.root, cfg, timeout_ms),
        lint_step(params.root, cfg, params.changedFiles, timeout_ms),
    ]
