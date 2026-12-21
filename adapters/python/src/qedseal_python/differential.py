"""T3 for T5: the shipped function against its proven Dafny model.

The core proves the model (``pricing.qed.dfy`` beside ``pricing.py``) and
translates it to Python (``dafny translate py``): a directory holding
``module_.py``, ``_dafny/`` and ``System_/``, where the model's function is
``module_.default__.<name>``. This module draws argument tuples from the spec's
``t5`` strategy for the function and checks that the shipped function returns
what the model returns on each. The proof covers the model; this is what ties
it to the code that ships.

The adapter runs the check in its own process, as T2 runs props_runner, so a
hang or crash cannot take the adapter down::

    python -P -m qedseal_python.differential --root <dir> --spec <file>
        --function <name> --source <file> --model <dir> --seed <n> --num-runs <n>
        [--python-path <dir>]...

stdout: one ``{"differential": true, "ok", "numRuns", "seed",
"counterexample"?, "error"?}`` line when the test ran, or a ``{"summary": ...}``
line when it stopped early.

Exit codes: 0 the shipped function matched the model; 1 it did not, or the
spec or model is not usable for this function (refused); 2 the test could not
run or cannot judge these values (could-not-tell).
"""

from __future__ import annotations

import argparse
import importlib
import json
import os
import shutil
import sys
import tempfile
import typing
from collections.abc import Callable
from pathlib import Path
from types import ModuleType
from typing import TYPE_CHECKING, Any, TextIO

from qedseal_python.models import Details, DifferentialParams, StepResult
from qedseal_python.process import run_process, tail

if TYPE_CHECKING:
    from hypothesis.strategies import SearchStrategy

EXIT_FAILED = 1
EXIT_CANNOT_RUN = 2
SUMMARY_LINES = 10

# The top-level modules of a translated model. A fresh import must not reuse
# another model's copies.
MODEL_MODULES = ("module_", "_dafny", "System_")


class Unsupported(Exception):
    """A value the differential test cannot pass to, or read back from, the model."""


class Problem(Exception):
    """The test cannot go ahead. ``exit_code`` says whether that is a refusal or could-not-tell."""

    def __init__(self, message: str, exit_code: int) -> None:
        super().__init__(message)
        self.exit_code = exit_code


def _message(e: BaseException) -> str:
    text = str(e).strip()
    name = type(e).__name__
    return f"{name}: {text}" if text else name


# ---------------------------------------------------------------------------
# The model and the shipped function
# ---------------------------------------------------------------------------


def _forget_model_modules() -> None:
    prefixes = tuple(m + "." for m in MODEL_MODULES)
    for name in list(sys.modules):
        if name in MODEL_MODULES or name.startswith(prefixes):
            del sys.modules[name]


def load_model(path: Path, name: str) -> tuple[Callable[..., Any], ModuleType]:
    """``module_.default__.<name>`` of the translated model, and its ``_dafny`` runtime."""
    if not (path / "module_.py").is_file():
        raise Problem(f"the translated model could not be loaded: {path} holds no module_.py", EXIT_FAILED)
    _forget_model_modules()
    entry = str(path)
    if entry in sys.path:
        sys.path.remove(entry)
    sys.path.insert(0, entry)
    importlib.invalidate_caches()
    try:
        module = importlib.import_module("module_")
        runtime = importlib.import_module("_dafny")
    except Exception as e:
        raise Problem(f"the translated model could not be loaded: {_message(e)}", EXIT_FAILED) from e
    default = getattr(module, "default__", None)
    fn = getattr(default, name, None) if default is not None else None
    if not callable(fn):
        raise Problem(f"the model has no top-level function or method `{name}`", EXIT_FAILED)
    return typing.cast(Callable[..., Any], fn), runtime


def load_shipped(source: str, function: str, python_path: list[str]) -> Callable[..., Any]:
    """Import the module holding ``function`` the way the spec does, through the python path."""
    from qedseal_python.mutation import import_names

    names = import_names(source, python_path)
    if not names:
        listed = ", ".join(python_path)
        raise Problem(
            f"the shipped function could not be loaded: {source} is not under the python path ({listed})",
            EXIT_CANNOT_RUN,
        )
    errors: list[str] = []
    for module_name in names:
        try:
            module = importlib.import_module(module_name)
        except Exception as e:
            errors.append(f"{module_name}: {_message(e)}")
            continue
        fn = getattr(module, function, None)
        if callable(fn):
            return typing.cast(Callable[..., Any], fn)
        errors.append(f"{source} has no function {function}")
    raise Problem(f"the shipped function could not be loaded: {'; '.join(errors)}", EXIT_CANNOT_RUN)


def to_dafny(value: Any, runtime: ModuleType) -> Any:
    """A Python argument as the translated model takes it."""
    if isinstance(value, bool | int):
        return value
    if isinstance(value, list | tuple):
        return runtime.SeqWithoutIsStrInference([to_dafny(v, runtime) for v in value])
    raise Unsupported(f"an argument of type {type(value).__name__} ({value!r})")


def from_dafny(value: Any, runtime: ModuleType) -> Any:
    """A model result in the shape ``normalize`` gives the shipped result."""
    if isinstance(value, bool | int):
        return value
    if isinstance(value, runtime.Seq):
        return [from_dafny(v, runtime) for v in value.Elements]
    raise Unsupported(f"the model returned a value of an unsupported type ({type(value).__name__})")


def normalize(value: Any) -> Any:
    """The shipped result in the same shape as ``from_dafny``'s: sequences become lists."""
    if isinstance(value, list | tuple):
        return [normalize(v) for v in value]
    return value


def same(a: Any, b: Any) -> bool:
    if isinstance(a, list) and isinstance(b, list):
        return len(a) == len(b) and all(same(x, y) for x, y in zip(a, b, strict=True))
    if isinstance(a, list) or isinstance(b, list):
        return False
    # True == 1 in Python; a bool and an int are different results here.
    if isinstance(a, bool) or isinstance(b, bool):
        return type(a) is type(b) and a == b
    if isinstance(a, int) and isinstance(b, int):
        return a == b
    return False


# ---------------------------------------------------------------------------
# The test
# ---------------------------------------------------------------------------


class _State:
    def __init__(self) -> None:
        self.example: str | None = None
        self.mismatch: str | None = None
        self.unsupported: str | None = None


def build_test(
    strategy: SearchStrategy[Any],
    shipped: Callable[..., Any],
    model: Callable[..., Any],
    runtime: ModuleType,
    seed: int,
    num_runs: int,
    state: _State,
) -> Callable[[], None]:
    """The comparison wrapped in ``@given``, with T2's pinned, deterministic settings."""
    from hypothesis import HealthCheck, Phase, Verbosity, given, settings
    from hypothesis import seed as hypothesis_seed

    def compare(value: Any) -> None:
        # Hypothesis replays the shrunk example last, so these end as the counterexample.
        state.example = repr(value)
        state.mismatch = None
        args = value if isinstance(value, tuple) else (value,)
        try:
            expected = from_dafny(model(*(to_dafny(a, runtime) for a in args)), runtime)
        except Unsupported as e:
            state.unsupported = str(e)
            return  # Stop judging; reported as could-not-tell.
        except Exception as e:
            state.mismatch = f"the model threw ({_message(e)})"
            raise AssertionError(state.mismatch) from e
        try:
            actual = normalize(shipped(*args))
        except Exception as e:
            state.mismatch = f"the shipped function threw ({_message(e)}) where the model returns {expected!r}"
            raise AssertionError(state.mismatch) from e
        if not same(actual, expected):
            state.mismatch = f"the shipped function returned {actual!r} where the model returns {expected!r}"
            raise AssertionError(state.mismatch)

    test = given(strategy)(compare)
    test = settings(
        max_examples=num_runs,
        database=None,
        deadline=None,
        derandomize=False,
        print_blob=False,
        report_multiple_bugs=False,
        verbosity=Verbosity.quiet,
        suppress_health_check=[HealthCheck.too_slow],
        phases=[Phase.explicit, Phase.reuse, Phase.generate, Phase.target, Phase.shrink],
    )(test)
    test = hypothesis_seed(seed)(test)
    return typing.cast(Callable[[], None], test)


def check(args: argparse.Namespace, emit: Callable[[dict[str, Any]], None]) -> int:
    from qedseal_python.props_runner import CannotRun, SpecProblem, effective_num_runs, load_spec, setup_path

    root = Path(args.root).resolve()
    os.chdir(root)
    python_path = args.python_path or ["."]
    setup_path(root, python_path)
    try:
        from hypothesis.errors import Flaky
    except ImportError as e:
        emit({"summary": f"hypothesis could not be loaded ({e}); run: python -m pip install hypothesis"})
        return EXIT_CANNOT_RUN

    try:
        spec = load_spec(root / args.spec)
    except CannotRun as e:
        emit({"summary": str(e)})
        return EXIT_CANNOT_RUN
    except SpecProblem as e:
        emit({"summary": str(e)})
        return EXIT_FAILED
    num_runs = effective_num_runs(spec, args.num_runs)
    key = args.function.rsplit(".", 1)[-1]
    strategy = spec.t5_for(args.function)
    if strategy is None:
        emit(
            {
                "summary": f"spec {args.spec} has no t5 entry for {key}: "
                f'add `t5={{"{key}": st.tuples(...)}}` to define_spec(...)',
                "numRuns": num_runs,
            }
        )
        return EXIT_FAILED
    if "." in args.function:
        emit(
            {
                "summary": f"differential testing of a method ({args.function}) is not supported yet; "
                "T5 covers top-level functions",
                "numRuns": num_runs,
            }
        )
        return EXIT_CANNOT_RUN
    try:
        model, runtime = load_model(Path(args.model).resolve(), key)
        shipped = load_shipped(args.source, args.function, python_path)
    except Problem as e:
        emit({"summary": str(e), "numRuns": num_runs})
        return e.exit_code

    state = _State()
    line: dict[str, Any] = {"differential": True, "ok": False, "numRuns": num_runs, "seed": args.seed}
    try:
        build_test(strategy, shipped, model, runtime, args.seed, num_runs, state)()
    except Flaky as e:
        emit(
            {
                "summary": f"Hypothesis found the differential test of {args.function} flaky, "
                f"so it cannot tell: {_message(e)}",
                "numRuns": num_runs,
            }
        )
        return EXIT_CANNOT_RUN
    except Exception as e:
        if state.unsupported is None:
            if state.example is not None and state.mismatch is not None:
                line["counterexample"] = state.example
            line["error"] = state.mismatch or _message(e)
    else:
        line["ok"] = True
    if state.unsupported is not None:
        emit(
            {"summary": f"the differential test cannot compare these values: {state.unsupported}", "numRuns": num_runs}
        )
        return EXIT_CANNOT_RUN
    emit(line)
    return 0 if line["ok"] else EXIT_FAILED


def _parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(prog="qedseal_python.differential", exit_on_error=False, add_help=False)
    parser.add_argument("--root", required=True)
    parser.add_argument("--spec", required=True)
    parser.add_argument("--function", required=True)
    parser.add_argument("--source", required=True)
    parser.add_argument("--model", required=True)
    parser.add_argument("--seed", required=True, type=int)
    parser.add_argument("--num-runs", required=True, type=int)
    parser.add_argument("--python-path", action="append", default=[])
    return parser.parse_args(argv)


def main(argv: list[str] | None = None, out: TextIO | None = None) -> int:
    real_out = out or sys.stdout
    # Anything the spec, the model or the code under test prints goes to stderr.
    sys.stdout = sys.stderr

    def emit(obj: dict[str, Any]) -> None:
        real_out.write(json.dumps(obj, ensure_ascii=False) + "\n")
        real_out.flush()

    try:
        args = _parse_args(sys.argv[1:] if argv is None else argv)
    except (argparse.ArgumentError, SystemExit) as e:
        emit({"summary": f"differential runner: {e}"})
        return EXIT_CANNOT_RUN
    if args.num_runs < 1:
        emit({"summary": "differential runner: --num-runs must be a positive integer"})
        return EXIT_CANNOT_RUN
    try:
        return check(args, emit)
    except Exception as e:
        emit({"summary": f"the differential runner crashed: {_message(e)}"})
        return EXIT_CANNOT_RUN


# ---------------------------------------------------------------------------
# The adapter side
# ---------------------------------------------------------------------------


def runner_args(params: DifferentialParams, python_path: list[str], model_path: str) -> list[str]:
    args = [
        "--root",
        ".",
        "--spec",
        params.spec.file,
        "--function",
        params.function.name,
        "--source",
        params.function.file,
        "--model",
        model_path,
        "--seed",
        str(params.settings.seed),
        "--num-runs",
        str(params.settings.numRuns),
    ]
    for entry in python_path:
        args += ["--python-path", entry]
    return args


def parse_lines(stdout: str) -> tuple[dict[str, Any] | None, dict[str, Any] | None]:
    """The result line and the last summary line, either possibly missing."""
    result: dict[str, Any] | None = None
    summary: dict[str, Any] | None = None
    for raw in stdout.splitlines():
        if not raw.strip():
            continue
        try:
            obj = json.loads(raw)
        except ValueError:
            continue  # Something wrote to stdout.
        if not isinstance(obj, dict):
            continue
        if obj.get("differential") is True:
            result = obj
        elif isinstance(obj.get("summary"), str):
            summary = obj
    return result, summary


def run_differential(params: DifferentialParams) -> list[StepResult]:
    from qedseal_python.detect import resolve_config

    cfg = resolve_config(params.root, params.adapterConfig)
    settings = params.settings
    timeout_ms = int(settings.stepTimeoutMs)
    model_path = params.model.path
    if not os.path.isabs(model_path):
        model_path = os.path.join(params.root, model_path)
    args = runner_args(params, cfg.python_path, model_path)
    work = tempfile.mkdtemp(prefix="qedseal-differential-")
    try:
        env = {"HYPOTHESIS_STORAGE_DIRECTORY": os.path.join(work, "hypothesis")}
        r = run_process(
            [sys.executable, "-P", "-m", "qedseal_python.differential", *args], params.root, timeout_ms, env
        )
    finally:
        shutil.rmtree(work, ignore_errors=True)
    result, summary_line = parse_lines(r.stdout)
    summary = summary_line.get("summary") if summary_line else None
    num_runs = (result or summary_line or {}).get("numRuns", settings.numRuns)
    details: Details = {
        "seed": settings.seed,
        "numRuns": num_runs if isinstance(num_runs, int) else settings.numRuns,
        "model": params.model.file,
    }
    fn = params.function.name
    what = f"{fn} against the proven model {params.model.file}"
    stderr = f":\n{tail(r.stderr, SUMMARY_LINES)}" if r.stderr.strip() else ""

    def step(verdict: str, text: str) -> list[StepResult]:
        return [
            {
                "tier": "T3",
                "step": "differential",
                "verdict": verdict,  # type: ignore[typeddict-item]
                "summary": text,
                "details": details,
                "durationMs": r.duration_ms,
            }
        ]

    if r.spawn_error is not None:
        return step("could-not-tell", f"the differential runner could not start: {r.spawn_error}")
    if r.timed_out:
        details["timedOut"] = True
        return step("could-not-tell", f"the differential test of {what} timed out after {timeout_ms} ms")
    if r.exit_code is None:
        return step("could-not-tell", f"the differential test of {what} was killed by {r.signal or 'a signal'}")
    if r.exit_code == 0 and result is not None and result.get("ok") is True:
        return step(
            "accepted",
            f"{fn} matched the proven model on {details['numRuns']} generated inputs (seed {settings.seed})",
        )
    if r.exit_code == EXIT_FAILED and result is not None:
        ce = result.get("counterexample")
        if isinstance(ce, str):
            details["counterexample"] = ce
        at = f" for arguments {ce}" if isinstance(ce, str) else ""
        error = result.get("error") or "mismatch"
        return step("refused", f"{fn} disagrees with the proven model{at}: {error} (seed {settings.seed})")
    if r.exit_code == EXIT_FAILED:
        return step("refused", summary or f"the differential test of {what} failed{stderr}")
    if r.exit_code == EXIT_CANNOT_RUN:
        return step("could-not-tell", summary or f"the differential test of {what} could not run{stderr}")
    return step("could-not-tell", f"the differential test of {what} did not finish (exit {r.exit_code}){stderr}")


if __name__ == "__main__":
    sys.exit(main())
