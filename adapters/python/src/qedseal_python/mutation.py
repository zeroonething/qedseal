"""mutmut 3 mutation testing limited to one function, with the spec's approved
properties as the only tests.

mutmut writes a ``mutants/`` directory and reads its settings from
``pyproject.toml``, so it never runs in the user's repository: the project is
copied to a temporary directory (without ``.git``, virtualenvs, ``mutants/``
and caches), mutmut's settings and one generated pytest test are written into
that copy, and the copy is deleted afterwards.

mutmut names mutants ``<module>.x_<function>__mutmut_<n>`` for functions and
``<module>.xǁ<Class>ǁ<method>__mutmut_<n>`` for methods, where ``<module>`` is
the file's path with a leading ``src.`` dropped. The run is limited to one
function by passing that name with ``__mutmut_*`` to ``mutmut run``, and only
that file is mutated (``only_mutate``).

Re-run by hand with ``python -P -m qedseal_python.mutation ...`` (the step's
recorded command), which prints the step result as JSON.
"""

from __future__ import annotations

import argparse
import importlib.util
import json
import math
import os
import re
import shutil
import sys
import tempfile
from collections.abc import Iterable
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from qedseal_python.detect import display, python_command, python_path_env
from qedseal_python.models import Details, FunctionRef, RunCommand, RunSettings, StepResult
from qedseal_python.process import ExecResult, run_process, tail

# Fixed worker count: results must not depend on the machine's core count.
MUTMUT_MAX_CHILDREN = 2
SURVIVORS_SHOWN = 5
SUMMARY_LINES = 20
CLASS_SEPARATOR = "ǁ"
TEST_DIR = "qedseal_mutation_tests"
PYTEST_INI = "qedseal-pytest.ini"

# Directories never copied into the temporary project.
SKIP_DIRS = {
    ".git",
    ".hg",
    ".svn",
    ".jj",
    "mutants",
    "__pycache__",
    ".mypy_cache",
    ".pytest_cache",
    ".ruff_cache",
    ".hypothesis",
    ".tox",
    ".nox",
    ".venv",
    "venv",
    "node_modules",
    ".stryker-tmp",
    ".qedseal",
}

# mutmut 3 exit codes per mutant (mutmut/stats.py status_by_exit_code).
KILLED_CODES = {1, 3, 37}
SURVIVED_CODES = {0}
NO_TESTS_CODES = {5, 33}
TIMEOUT_CODES = {36, 24, -24, 152, 255}


@dataclass
class MutationInput:
    root: str
    settings: RunSettings
    fn: FunctionRef
    spec_file: str
    properties: list[str]
    python_path: list[str] = field(default_factory=lambda: ["."])


@dataclass
class Survivor:
    name: str
    line: int
    column: int
    status: str
    change: str = ""


@dataclass
class MutationCounts:
    killed: int = 0
    survived: int = 0
    timed_out: int = 0
    no_coverage: int = 0
    errors: int = 0
    total: int = 0
    survivors: list[Survivor] = field(default_factory=list)


def mangled_name(function_name: str) -> str:
    """mutmut's key for a function (``x_clamp``) or method (``xǁCartǁtotal``)."""
    parts = function_name.split(".")
    if len(parts) == 1:
        return f"x_{parts[0]}"
    return f"x{CLASS_SEPARATOR}{parts[-2]}{CLASS_SEPARATOR}{parts[-1]}"


def mutmut_module(file: str) -> str:
    """The module name mutmut derives from a repo-relative path."""
    module = file.removesuffix(".py").replace("/", ".")
    module = module.removeprefix("src.")
    return module.removesuffix(".__init__")


def import_names(file: str, python_path: list[str]) -> list[str]:
    """The module names ``file`` is importable as, one per python path entry that holds it."""
    names = []
    for entry in python_path:
        prefix = display(os.path.normpath(entry))
        if prefix == ".":
            rel = file
        elif file.startswith(prefix + "/"):
            rel = file[len(prefix) + 1 :]
        else:
            continue
        names.append(rel.removesuffix(".py").replace("/", ".").removesuffix(".__init__"))
    return names


def source_paths_for(file: str) -> list[str]:
    parts = file.split("/")
    return [parts[0]] if len(parts) > 1 else [file]


def round_score(detected: int, scored: int) -> int | float:
    """Percent with two decimals, rounded half up like the TypeScript adapter."""
    value = math.floor(detected / scored * 10000 + 0.5) / 100
    return int(value) if value.is_integer() else value


def _ignore(directory: str, names: list[str]) -> set[str]:
    ignored = set()
    for name in names:
        path = os.path.join(directory, name)
        if (name in SKIP_DIRS and os.path.isdir(path)) or os.path.isfile(os.path.join(path, "pyvenv.cfg")):
            ignored.add(name)
    return ignored


def copy_project(root: str, dest: str) -> None:
    shutil.copytree(root, dest, symlinks=True, ignore=_ignore, dirs_exist_ok=False)


def _toml(value: Any) -> str:
    # JSON strings, arrays and booleans are valid TOML for the values written here.
    return json.dumps(value, ensure_ascii=False)


def write_config(project: str, inp: MutationInput, module: str, mangled: str) -> None:
    """mutmut's settings, pytest's ini and the generated test, in the temporary copy only."""
    for name in ("pyproject.toml", "setup.cfg"):
        path = Path(project, name)
        if path.is_file() or path.is_symlink():
            path.unlink()
    mutants_dir = str(Path(project, "mutants"))
    pytest_args = [
        "-c",
        str(Path(project, PYTEST_INI)),
        f"--confcutdir={mutants_dir}",
        "-p",
        "no:cacheprovider",
    ]
    only = re.sub(r"([\[\]*?])", r"[\1]", inp.fn.file)
    lines = [
        "[tool.mutmut]",
        f"source_paths = {_toml(source_paths_for(inp.fn.file))}",
        f"only_mutate = {_toml([only])}",
        f"also_copy = {_toml([TEST_DIR + '/'])}",
        f"pytest_add_cli_args = {_toml(pytest_args)}",
        f"pytest_add_cli_args_test_selection = {_toml([TEST_DIR + '/'])}",
        "use_git_change_detection = false",
        "debug = false",
        "",
    ]
    Path(project, "pyproject.toml").write_text("\n".join(lines), "utf-8")
    Path(project, PYTEST_INI).write_text("[pytest]\n", "utf-8")
    tests = Path(project, TEST_DIR)
    tests.mkdir()
    spec_abs = str(Path(project, inp.spec_file))
    test_source = "\n".join(
        [
            "# Generated by qedseal-python for mutation testing; lives only in a temporary copy.",
            "from qedseal_python.props_runner import check_properties",
            "",
            "",
            "def test_qedseal_properties() -> None:",
            f"    check_properties({spec_abs!r}, {inp.fn.name!r}, {inp.properties!r},"
            f" {inp.settings.seed!r}, {inp.settings.numRuns!r})",
            "",
        ]
    )
    (tests / "test_qedseal_properties.py").write_text(test_source, "utf-8")


def read_meta(project: str, file: str) -> dict[str, Any] | None:
    path = Path(project, "mutants", file + ".meta")
    try:
        data = json.loads(path.read_text("utf-8"))
    except (OSError, ValueError):
        return None
    return data if isinstance(data, dict) else None


def _mutant_number(name: str) -> int:
    tail_part = name.rpartition("__mutmut_")[2]
    return int(tail_part) if tail_part.isdigit() else 0


def count_meta(meta: dict[str, Any], prefix: str) -> MutationCounts:
    counts = MutationCounts()
    codes = meta.get("exit_code_by_key") or {}
    spans = meta.get("source_span_by_key") or {}
    for name, code in codes.items():
        if not name.startswith(prefix):
            continue
        counts.total += 1
        if code in KILLED_CODES:
            counts.killed += 1
            continue
        if code in TIMEOUT_CODES:
            counts.timed_out += 1
            continue
        if code in SURVIVED_CODES:
            counts.survived += 1
            status = "Survived"
        elif code in NO_TESTS_CODES:
            counts.no_coverage += 1
            status = "NoCoverage"
        else:
            # Not checked, skipped, suspicious, segfault: neither detected nor undetected.
            counts.errors += 1
            continue
        span = spans.get(name) or [0, 0, 0, 0]
        line = int(span[0]) if len(span) > 0 else 0
        column = int(span[1]) + 1 if len(span) > 1 else 0
        counts.survivors.append(Survivor(name, line, column, status))
    counts.survivors.sort(key=lambda s: (s.line, s.column, _mutant_number(s.name)))
    return counts


def matching_keys(meta: dict[str, Any] | None, prefix: str) -> int:
    if meta is None:
        return 0
    return sum(1 for name in (meta.get("exit_code_by_key") or {}) if name.startswith(prefix))


_DIFF_SCRIPT = """
import json, sys
from mutmut.mutation.diff_apply import get_diff_for_mutant
out = {}
for name in sys.argv[1:]:
    try:
        out[name] = get_diff_for_mutant(name)
    except Exception:
        out[name] = ""
sys.stdout.write(json.dumps(out))
"""


def _one_line(s: str) -> str:
    flat = " ".join(s.split())
    return flat if len(flat) <= 60 else flat[:57] + "..."


def describe_survivors(project: str, survivors: Iterable[Survivor], env: dict[str, str]) -> None:
    """Fill in each shown survivor's change from mutmut's own diff. Best effort."""
    shown = list(survivors)
    if not shown:
        return
    r = run_process([sys.executable, "-P", "-c", _DIFF_SCRIPT, *[s.name for s in shown]], project, 60_000, env)
    if r.exit_code != 0:
        return
    try:
        diffs = json.loads(r.stdout)
    except ValueError:
        return
    for s in shown:
        diff = diffs.get(s.name, "") if isinstance(diffs, dict) else ""
        added = [ln[1:] for ln in diff.splitlines() if ln.startswith("+") and not ln.startswith("+++")]
        removed = [ln[1:] for ln in diff.splitlines() if ln.startswith("-") and not ln.startswith("---")]
        if added:
            s.change = f"`{_one_line(added[0])}`"
        elif removed:
            s.change = f"removes `{_one_line(removed[0])}`"


def recorded_command(inp: MutationInput) -> RunCommand:
    argv = [
        python_command(inp.root),
        "-P",
        "-m",
        "qedseal_python.mutation",
        "--root",
        ".",
        "--spec",
        inp.spec_file,
        "--function",
        inp.fn.name,
        "--file",
        inp.fn.file,
        "--start-line",
        str(inp.fn.startLine),
        "--end-line",
        str(inp.fn.endLine),
        "--seed",
        str(inp.settings.seed),
        "--num-runs",
        str(inp.settings.numRuns),
        "--threshold",
        f"{inp.settings.mutationThreshold:g}",
        "--timeout-ms",
        str(int(inp.settings.stepTimeoutMs)),
    ]
    for entry in inp.python_path:
        argv += ["--python-path", entry]
    for prop in inp.properties:
        argv += ["--property", prop]
    return {"argv": argv, "cwd": ".", "timeoutMs": int(inp.settings.stepTimeoutMs)}


def mutation_step(inp: MutationInput) -> StepResult:
    settings, fn = inp.settings, inp.fn
    timeout_ms = int(settings.stepTimeoutMs)
    threshold = settings.mutationThreshold
    threshold_value: int | float = int(threshold) if float(threshold).is_integer() else threshold
    rng = f"{fn.file}:{fn.startLine}-{fn.endLine}"
    command = recorded_command(inp)

    def result(verdict: str, summary: str, details: Details, duration: int | None = None) -> StepResult:
        out: StepResult = {
            "tier": "T2",
            "step": "mutation",
            "verdict": verdict,  # type: ignore[typeddict-item]
            "summary": summary,
            "details": details,
            "command": command,
        }
        if duration is not None:
            out["durationMs"] = duration
        return out

    if sys.platform == "win32":
        return result(
            "could-not-tell",
            "mutmut 3 does not run on native Windows; run QEDseal under WSL for the mutation step",
            {"threshold": threshold_value, "unsupportedPlatform": "win32"},
        )
    if importlib.util.find_spec("mutmut") is None:
        return result(
            "could-not-tell",
            "mutmut is not installed; run: python -m pip install 'mutmut>=3'",
            {"toolMissing": "mutmut", "threshold": threshold_value},
        )

    module = mutmut_module(fn.file)
    if not fn.file.endswith(".py") or module not in import_names(fn.file, inp.python_path):
        return result(
            "could-not-tell",
            f"mutmut names {fn.file} as module {module}, but the code is imported as "
            f"{', '.join(import_names(fn.file, inp.python_path)) or 'nothing on pythonPath'}; "
            "mutation testing supports a src/ layout and packages at the repository root",
            {"threshold": threshold_value},
        )
    mangled = mangled_name(fn.name)
    prefix = f"{module}.{mangled}__mutmut_"
    pattern = prefix + "*"

    work = tempfile.mkdtemp(prefix="qedseal-mutmut-")
    try:
        project = os.path.join(work, "project")
        copy_project(inp.root, project)
        write_config(project, inp, module, mangled)
        env = {
            **python_path_env(project, inp.python_path),
            "HYPOTHESIS_STORAGE_DIRECTORY": os.path.join(work, "hypothesis"),
            "PYTEST_DISABLE_PLUGIN_AUTOLOAD": "1",
        }
        argv = [sys.executable, "-P", "-m", "mutmut", "run", "--max-children", str(MUTMUT_MAX_CHILDREN), pattern]
        r = run_process(argv, project, timeout_ms, env)
        output = "\n".join(s for s in (r.stdout, r.stderr) if s.strip())
        meta = read_meta(project, fn.file)

        def failed(why: str, res: ExecResult) -> StepResult:
            shown = f":\n{tail(output, SUMMARY_LINES)}" if output else ""
            return result(
                "could-not-tell",
                why + shown,
                {"exitCode": res.exit_code, "timedOut": res.timed_out, "threshold": threshold_value},
                res.duration_ms,
            )

        if r.spawn_error is not None:
            return failed(f"mutmut could not start: {r.spawn_error}", r)
        if r.timed_out:
            return failed(f"mutmut timed out after {timeout_ms} ms", r)
        if r.exit_code is None:
            return failed(f"mutmut was killed by {r.signal or 'a signal'}", r)

        no_mutants_summary = f"no mutants generated in {rng}, so mutation testing says nothing about this function"
        if r.exit_code != 0:
            if meta is not None and matching_keys(meta, prefix) == 0:
                return result(
                    "skipped",
                    no_mutants_summary,
                    {"mutationScore": None, "total": 0, "threshold": threshold_value, "mutantPattern": pattern},
                    r.duration_ms,
                )
            return failed(f"mutmut did not finish (exit {r.exit_code})", r)
        if meta is None:
            return failed("mutmut finished but wrote no results for this file", r)

        c = count_meta(meta, prefix)
        detected = c.killed + c.timed_out
        undetected = c.survived + c.no_coverage
        scored = detected + undetected
        score = None if scored == 0 else round_score(detected, scored)
        details: Details = {
            "mutationScore": score,
            "killed": c.killed,
            "survived": c.survived,
            "timedOut": c.timed_out,
            "noCoverage": c.no_coverage,
            "errors": c.errors,
            "total": c.total,
            "threshold": threshold_value,
            "mutantPattern": pattern,
        }
        if score is None:
            return result("skipped", no_mutants_summary, details, r.duration_ms)
        counted = f"mutation score {score}% ({detected} of {scored} mutants detected)"
        if score >= threshold:
            return result("accepted", f"{counted} meets the threshold of {threshold_value}%", details, r.duration_ms)
        shown = c.survivors[:SURVIVORS_SHOWN]
        describe_survivors(project, shown, env)
        lines = [
            f"{counted} is below the threshold of {threshold_value}%; "
            f"the approved properties pass on these mutants of {fn.file}:"
        ]
        for s in shown:
            what = f"  {s.line}:{s.column} {s.name.rpartition('.')[2]}"
            if s.change:
                what += f" {s.change}"
            if s.status == "NoCoverage":
                what += " (not covered)"
            lines.append(what)
        if len(c.survivors) > SURVIVORS_SHOWN:
            lines.append(f"  ... and {len(c.survivors) - SURVIVORS_SHOWN} more")
        return result("refused", "\n".join(lines), details, r.duration_ms)
    finally:
        shutil.rmtree(work, ignore_errors=True)


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="qedseal_python.mutation")
    parser.add_argument("--root", required=True)
    parser.add_argument("--spec", required=True)
    parser.add_argument("--function", required=True)
    parser.add_argument("--file", required=True)
    parser.add_argument("--start-line", type=int, default=0)
    parser.add_argument("--end-line", type=int, default=0)
    parser.add_argument("--seed", type=int, default=RunSettings.seed)
    parser.add_argument("--num-runs", type=int, default=RunSettings.numRuns)
    parser.add_argument("--threshold", type=float, default=RunSettings.mutationThreshold)
    parser.add_argument("--timeout-ms", type=int, default=RunSettings.stepTimeoutMs)
    parser.add_argument("--python-path", action="append", default=[])
    parser.add_argument("--property", action="append", default=[])
    args = parser.parse_args(argv)
    root = os.path.abspath(args.root)
    inp = MutationInput(
        root=root,
        settings=RunSettings(args.seed, args.num_runs, args.threshold, args.timeout_ms),
        fn=FunctionRef(args.file, args.function, args.start_line, args.end_line),
        spec_file=args.spec,
        properties=args.property,
        python_path=args.python_path or ["."],
    )
    step = mutation_step(inp)
    sys.stdout.write(json.dumps(step, ensure_ascii=False) + "\n")
    return {"accepted": 0, "refused": 1}.get(step["verdict"], 3)


if __name__ == "__main__":
    sys.exit(main())
