"""T4: check a function's approved properties with CrossHair over all paths.

CrossHair's ``asserts`` analysis treats the leading ``assert`` statements of a
function as its preconditions and any later failure as a counterexample. A
spec's properties assert in their bodies, so each property is wrapped in a
generated function that leads with ``assert True`` and calls the property,
turning Hypothesis's ``assume()`` into a pruned path instead of a failure::

    def _qed_t4_<property>(<the property's parameters>) -> None:
        assert True
        try:
            <property>(<parameters>)
        except UnsatisfiedAssumption:
            return

The wrapper's annotations are the property's resolved type hints (strategy
keyword arguments are not used: CrossHair works from the annotations). The
wrapper lives in a temporary directory, never in the repository.

Verdicts are strict. Accepted only when CrossHair reports ``Confirmed over all
paths.`` for every property; refused only when it reports a concrete failing
input (``... when calling <call>``) for an exception raised by the property or
the code under test; could-not-tell for ``Not confirmed.`` (the budget ran out
before every path was explored), side effects CrossHair blocked, CrossHair's
own errors, a missing annotation, or a timeout.

The adapter runs this module as a child process, which is also the step's
recorded command::

    python -P -m qedseal_python.t4 --root . --spec <file> --function <name>
        --per-condition-timeout <s> --timeout-ms <ms>
        [--python-path <dir>]... [--property <name>]...

It prints the step result as one JSON line on stdout.
"""

from __future__ import annotations

import argparse
import importlib.util
import inspect
import json
import math
import os
import re
import shutil
import sys
import tempfile
import time
import typing
from dataclasses import dataclass
from importlib import metadata
from pathlib import Path
from typing import Any, TextIO

from qedseal_python.detect import ConfigError, python_command, resolve_config
from qedseal_python.models import Details, RunCommand, StepResult, T2Params, Verdict
from qedseal_python.process import run_process, tail

DEFAULT_T4_TIMEOUT_S = 30
SUMMARY_LINES = 20
WRAPPER_PREFIX = "_qed_t4_"
# Time kept back from the step's timeout so the runner can still report after CrossHair is stopped.
REPORT_MARGIN_MS = 2_000

# Exceptions that come from CrossHair itself, from its side-effect guard, or from
# Hypothesis being used outside @given. None of them is a finding about the code.
NOT_A_FINDING = {
    "SideEffectDetected",
    "NotDeterministic",
    "CrossHairInternal",
    "ControlFlowException",
    "UnexploredPath",
    "UnknownSatisfiability",
    "PathTimeout",
    "CrosshairUnsupported",
    "IgnoreAttempt",
    "ErrorDuringImport",
    "InvalidDirective",
    "TraceException",
    "PreconditionFailed",
    "PostconditionFailed",
    "HypothesisException",
    "InvalidArgument",
    "Frozen",
}

MESSAGE = re.compile(r"^(?P<file>.+?):(?P<line>\d+): (?P<level>info|error): (?P<desc>.*)$")
CONFIRMED = "Confirmed over all paths."
NOT_CONFIRMED = "Not confirmed."


class _Problem(Exception):
    """The step cannot say anything: could-not-tell with this summary."""


@dataclass
class Message:
    file: str
    line: int
    level: str
    desc: str


@dataclass
class Outcome:
    prop: str
    status: str  # confirmed | not-confirmed | counterexample | problem | missing
    detail: str = ""
    counterexample: str | None = None


def crosshair_version() -> str | None:
    try:
        return metadata.version("crosshair-tool")
    except metadata.PackageNotFoundError:
        return None


def t4_timeout_s(adapter_config: dict[str, Any]) -> float:
    value = adapter_config.get("t4TimeoutS")
    if value is None:
        return DEFAULT_T4_TIMEOUT_S
    if isinstance(value, bool) or not isinstance(value, int | float) or not math.isfinite(value) or value <= 0:
        raise ConfigError("adapterConfig.t4TimeoutS must be a positive number of seconds")
    return value


def _num(value: float) -> int | float:
    return int(value) if float(value).is_integer() else value


# ---------------------------------------------------------------------------
# The runner (child process)
# ---------------------------------------------------------------------------


def wrapper_parameters(prop_name: str, fn: Any) -> tuple[list[str], dict[str, Any]]:
    """The property's parameter names and resolved annotations; _Problem when CrossHair cannot use them."""
    try:
        signature = inspect.signature(fn)
    except (TypeError, ValueError) as e:
        raise _Problem(f"property {prop_name!r} has no inspectable signature: {e}") from e
    try:
        hints = typing.get_type_hints(fn)
    except Exception as e:
        raise _Problem(f"the annotations of property {prop_name!r} could not be resolved: {e}") from e
    names: list[str] = []
    for p in signature.parameters.values():
        if p.kind not in (p.POSITIONAL_OR_KEYWORD, p.KEYWORD_ONLY):
            raise _Problem(
                f"property {prop_name!r} has a {p.kind.description} parameter {p.name!r}; T4 needs named ones"
            )
        if p.name not in hints:
            raise _Problem(
                f"parameter {p.name!r} of property {prop_name!r} has no type annotation; "
                "CrossHair needs one for every parameter"
            )
        names.append(p.name)
    annotations = {n: hints[n] for n in names}
    annotations["return"] = type(None)
    return names, annotations


def load_properties(
    spec_file: str, function: str, properties: list[str]
) -> dict[str, tuple[Any, list[str], dict[str, Any]]]:
    """Called by the generated wrapper module: property name -> (function, parameter names, annotations)."""
    from qedseal_python.props_runner import load_spec, select_properties

    spec = load_spec(Path(spec_file))
    out: dict[str, tuple[Any, list[str], dict[str, Any]]] = {}
    for prop in select_properties(spec, spec_file, function, properties):
        names, annotations = wrapper_parameters(prop.name, prop.function)
        out[prop.name] = (prop.function, names, annotations)
    return out


def wrapper_source(spec_abs: str, function: str, props: dict[str, list[str]]) -> str:
    lines = [
        "# Generated by qedseal-python for T4; lives only in a temporary directory.",
        "import warnings",
        "",
        "from hypothesis.errors import HypothesisDeprecationWarning, UnsatisfiedAssumption",
        "",
        "from qedseal_python.t4 import load_properties",
        "",
        'warnings.filterwarnings("ignore", category=HypothesisDeprecationWarning)',
        f"_qedseal_t4_props = load_properties({spec_abs!r}, {function!r}, {list(props)!r})",
    ]
    for prop, names in props.items():
        params = ", ".join(names)
        call = ", ".join(f"{n}={n}" for n in names)
        lines += [
            "",
            "",
            f"def {WRAPPER_PREFIX}{prop}({params}) -> None:",
            "    assert True",
            "    try:",
            f"        _qedseal_t4_props[{prop!r}][0]({call})",
            "    except UnsatisfiedAssumption:",
            "        return",
            "",
            "",
            f"{WRAPPER_PREFIX}{prop}.__annotations__ = _qedseal_t4_props[{prop!r}][2]",
        ]
    return "\n".join(lines) + "\n"


def wrapper_ranges(source: str, props: list[str]) -> dict[str, tuple[int, int]]:
    """1-based line range of each wrapper function in the generated source."""
    lines = source.splitlines()
    starts = {}
    for i, line in enumerate(lines, start=1):
        for prop in props:
            if line.startswith(f"def {WRAPPER_PREFIX}{prop}("):
                starts[prop] = i
    return {prop: (start, start + 5) for prop, start in starts.items()}


def parse_messages(stdout: str) -> list[Message]:
    """CrossHair's ``<file>:<line>: info|error: <text>`` lines; a message may continue on later lines."""
    messages: list[Message] = []
    for raw in stdout.splitlines():
        m = MESSAGE.match(raw)
        if m:
            messages.append(Message(m["file"], int(m["line"]), m["level"], m["desc"]))
        elif messages and raw.strip():
            messages[-1].desc += "\n" + raw
    return messages


def exception_name(desc: str) -> str:
    desc = desc.removeprefix("Error while evaluating post condition: ")
    m = re.match(r"([A-Za-z_][\w.]*)", desc)
    return m.group(1).rpartition(".")[2] if m else ""


def classify(prop: str, messages: list[Message]) -> Outcome:
    if not messages:
        return Outcome(prop, "missing", "CrossHair reported nothing for it")
    errors = [m for m in messages if m.level == "error"]
    for m in errors:
        name = exception_name(m.desc)
        before, sep, call = m.desc.rpartition(" when calling ")
        if sep and name not in NOT_A_FINDING:
            call = " ".join(call.split())
            call = re.sub(rf"\b{re.escape(WRAPPER_PREFIX + prop)}\(", f"{prop}(", call)
            return Outcome(prop, "counterexample", " ".join(before.split()), call)
    if errors:
        return Outcome(prop, "problem", " ".join(errors[0].desc.split()))
    descs = [m.desc.strip() for m in messages]
    if all(d == CONFIRMED for d in descs):
        return Outcome(prop, "confirmed")
    if NOT_CONFIRMED in descs:
        return Outcome(prop, "not-confirmed")
    return Outcome(prop, "problem", " ".join(descs[0].split()))


def _result(verdict: Verdict, summary: str, details: Details) -> StepResult:
    return {"tier": "T4", "step": "crosshair", "verdict": verdict, "summary": summary, "details": details}


def check(
    root: Path,
    spec_file: str,
    function: str,
    properties: list[str],
    per_condition_s: float,
    timeout_ms: int,
    python_path: list[str],
) -> StepResult:
    started = time.monotonic()
    details: Details = {
        "perConditionTimeoutS": _num(per_condition_s),
        "propertiesChecked": 0,
        "propertiesConfirmed": 0,
        "crosshairVersion": crosshair_version(),
    }
    if importlib.util.find_spec("crosshair") is None:
        details["toolMissing"] = "crosshair-tool"
        return _result(
            "could-not-tell", "crosshair-tool is not installed; run: python -m pip install crosshair-tool", details
        )

    from qedseal_python.props_runner import CannotRun, SpecProblem, load_spec, select_properties, setup_path

    setup_path(root, python_path)
    try:
        spec = load_spec(root / spec_file)
        props = select_properties(spec, spec_file, function, properties)
        params = {p.name: wrapper_parameters(p.name, p.function)[0] for p in props}
    except (CannotRun, SpecProblem, _Problem) as e:
        return _result("could-not-tell", str(e), details)

    work = tempfile.mkdtemp(prefix="qedseal-t4-")
    try:
        module = "qedseal_t4_wrappers"
        source = wrapper_source(str(root / spec_file), function, params)
        Path(work, module + ".py").write_text(source, "utf-8")
        ranges = wrapper_ranges(source, list(params))
        targets = [f"{module}.{WRAPPER_PREFIX}{p}" for p in params]
        argv = [
            sys.executable,
            "-P",
            "-m",
            "crosshair",
            "check",
            "--analysis_kind=asserts",
            "--report_all",
            f"--per_condition_timeout={per_condition_s:g}",
            *targets,
        ]
        entries = [work, *(os.path.abspath(root / p) for p in python_path)]
        env = {
            "PYTHONPATH": os.pathsep.join(entries),
            "HYPOTHESIS_STORAGE_DIRECTORY": os.path.join(work, "hypothesis"),
        }
        left = timeout_ms - round((time.monotonic() - started) * 1000) - REPORT_MARGIN_MS
        r = run_process(argv, str(root), max(1_000, left), env)
        details["exitCode"] = r.exit_code
        output = "\n".join(s for s in (r.stdout, r.stderr) if s.strip())
        shown = f":\n{tail(output, SUMMARY_LINES)}" if output else ""
        if r.spawn_error is not None:
            return _result("could-not-tell", f"crosshair could not start: {r.spawn_error}", details)
        if r.timed_out:
            details["timedOut"] = True
            return _result("could-not-tell", f"crosshair timed out after {timeout_ms} ms", details)
        if r.exit_code is None:
            return _result("could-not-tell", f"crosshair was killed by {r.signal or 'a signal'}", details)
        if r.exit_code not in (0, 1):
            return _result("could-not-tell", f"crosshair did not finish (exit {r.exit_code}){shown}", details)

        wrapper_file = str(Path(work, module + ".py").resolve())
        messages = [m for m in parse_messages(r.stdout) if str(Path(m.file).resolve()) == wrapper_file]
        outcomes = [
            classify(prop, [m for m in messages if ranges[prop][0] <= m.line <= ranges[prop][1]]) for prop in params
        ]
    finally:
        shutil.rmtree(work, ignore_errors=True)

    details["propertiesChecked"] = sum(o.status != "missing" for o in outcomes)
    details["propertiesConfirmed"] = sum(o.status == "confirmed" for o in outcomes)
    n = len(outcomes)
    found = [o for o in outcomes if o.status == "counterexample"]
    if found and r.exit_code == 1:
        first = found[0]
        details["counterexample"] = first.counterexample
        summary = f'CrossHair found a counterexample to property "{first.prop}" of {function}: {first.counterexample}'
        if first.detail:
            summary += f" raises {first.detail}"
        if len(found) > 1:
            summary += f" ({len(found)} of {n} properties have counterexamples)"
        return _result("refused", summary, details)
    if all(o.status == "confirmed" for o in outcomes) and r.exit_code == 0:
        noun = "property" if n == 1 else "properties"
        return _result(
            "accepted",
            f"CrossHair confirmed {n} approved {noun} of {function} over all paths "
            f"(budget {per_condition_s:g} s per property)",
            details,
        )
    open_ = [o for o in outcomes if o.status != "confirmed"]
    pending = open_[0] if open_ else None
    if pending is not None and pending.status == "not-confirmed":
        summary = (
            f'CrossHair could not explore every path of property "{pending.prop}" of {function} '
            f"within {per_condition_s:g} s"
        )
    elif pending is not None:
        summary = f'CrossHair could not check property "{pending.prop}" of {function}: {pending.detail}'
    else:
        summary = f"CrossHair did not confirm the properties of {function} (exit {r.exit_code}){shown}"
    summary += f" ({details['propertiesConfirmed']} of {n} confirmed)"
    return _result("could-not-tell", summary, details)


def _parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(prog="qedseal_python.t4")
    parser.add_argument("--root", required=True)
    parser.add_argument("--spec", required=True)
    parser.add_argument("--function", required=True)
    parser.add_argument("--per-condition-timeout", type=float, default=DEFAULT_T4_TIMEOUT_S)
    parser.add_argument("--timeout-ms", type=int, default=300_000)
    parser.add_argument("--python-path", action="append", default=[])
    parser.add_argument("--property", action="append", default=[])
    return parser.parse_args(argv)


def main(argv: list[str] | None = None, out: TextIO | None = None) -> int:
    real_out = out or sys.stdout
    # Anything the spec or the code under test prints goes to stderr.
    sys.stdout = sys.stderr
    args = _parse_args(sys.argv[1:] if argv is None else argv)
    root = Path(args.root).resolve()
    os.chdir(root)
    step = check(
        root,
        args.spec,
        args.function,
        args.property,
        args.per_condition_timeout,
        args.timeout_ms,
        args.python_path or ["."],
    )
    real_out.write(json.dumps(step, ensure_ascii=False) + "\n")
    real_out.flush()
    return {"accepted": 0, "refused": 1}.get(step["verdict"], 3)


# ---------------------------------------------------------------------------
# The adapter side
# ---------------------------------------------------------------------------


def runner_args(params: T2Params, python_path: list[str], per_condition_s: float) -> list[str]:
    args = [
        "--root",
        ".",
        "--spec",
        params.spec.file,
        "--function",
        params.function.name,
        "--per-condition-timeout",
        f"{per_condition_s:g}",
        "--timeout-ms",
        str(int(params.settings.stepTimeoutMs)),
    ]
    for entry in python_path:
        args += ["--python-path", entry]
    for prop in params.spec.properties:
        args += ["--property", prop]
    return args


def run_t4(params: T2Params) -> list[StepResult]:
    cfg = resolve_config(params.root, params.adapterConfig)
    per_condition_s = t4_timeout_s(params.adapterConfig)
    timeout_ms = int(params.settings.stepTimeoutMs)
    args = runner_args(params, cfg.python_path, per_condition_s)
    command: RunCommand = {
        "argv": [python_command(params.root), "-P", "-m", "qedseal_python.t4", *args],
        "cwd": ".",
        "timeoutMs": timeout_ms,
    }
    base: Details = {
        "perConditionTimeoutS": _num(per_condition_s),
        "propertiesChecked": 0,
        "propertiesConfirmed": 0,
        "crosshairVersion": crosshair_version(),
    }

    def failed(summary: str, extra: Details, duration: int | None = None) -> list[StepResult]:
        step = _result("could-not-tell", summary, {**base, **extra})
        step["command"] = command
        if duration is not None:
            step["durationMs"] = duration
        return [step]

    if importlib.util.find_spec("crosshair") is None:
        return failed(
            "crosshair-tool is not installed; run: python -m pip install crosshair-tool",
            {"toolMissing": "crosshair-tool"},
        )
    work = tempfile.mkdtemp(prefix="qedseal-t4-run-")
    try:
        env = {"HYPOTHESIS_STORAGE_DIRECTORY": os.path.join(work, "hypothesis")}
        r = run_process([sys.executable, "-P", "-m", "qedseal_python.t4", *args], params.root, timeout_ms, env)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    if r.spawn_error is not None:
        return failed(f"the T4 runner could not start: {r.spawn_error}", {}, r.duration_ms)
    if r.timed_out:
        return failed(f"T4 timed out after {timeout_ms} ms", {"timedOut": True}, r.duration_ms)
    step: StepResult | None = None
    for raw in reversed(r.stdout.splitlines()):
        try:
            obj = json.loads(raw)
        except ValueError:
            continue
        if isinstance(obj, dict) and obj.get("step") == "crosshair":
            step = typing.cast(StepResult, obj)
            break
    if step is None:
        stderr = f":\n{tail(r.stderr, SUMMARY_LINES)}" if r.stderr.strip() else ""
        how = f"exit {r.exit_code}" if r.exit_code is not None else f"killed by {r.signal or 'a signal'}"
        return failed(f"the T4 runner did not finish ({how}){stderr}", {"exitCode": r.exit_code}, r.duration_ms)
    step["tier"] = "T4"
    step["step"] = "crosshair"
    step["command"] = command
    step["durationMs"] = r.duration_ms
    return [step]


if __name__ == "__main__":
    sys.exit(main())
