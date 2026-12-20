"""Runs a spec's approved Hypothesis properties for one function.

T2 runs this in its own process, so a hang or crash cannot take the adapter
down::

    python -P -m qedseal_python.props_runner --root <dir> --spec <file>
        --function <name> --seed <n> --num-runs <n>
        [--python-path <dir>]... [--property <name>]...

stdout: one JSON line per property run::

    {"property", "ok", "outcome", "numRuns", "seed", "counterexample"?, "error"?}

then a final ``{"summary": ...}`` line when the run stopped early. ``outcome`` is
``passed``, ``failed`` or ``could-not-tell`` (Hypothesis found the property
flaky, so it cannot say either way).

Exit codes: 0 every property passed; 1 a property failed, or the spec is not
usable for this function (refused); 2 the spec or Hypothesis could not be
loaded at all (could-not-tell); 3 nothing failed but at least one property was
flaky (could-not-tell).

Mutation testing calls :func:`check_properties` from a generated pytest test
instead, so a failing property fails that test.
"""

from __future__ import annotations

import argparse
import hashlib
import importlib.util
import inspect
import json
import os
import sys
import typing
from collections.abc import Callable
from pathlib import Path
from typing import Any, TextIO

from qedseal_python.spec import Property, Spec, SpecError, is_spec

EXIT_FAILED = 1
EXIT_CANNOT_RUN = 2
EXIT_FLAKY = 3


class SpecProblem(Exception):
    """The spec cannot be used for this function: a refusal, like a failing property."""


class CannotRun(Exception):
    """The spec or Hypothesis could not be loaded at all: could-not-tell."""


def _message(e: BaseException) -> str:
    text = str(e).strip()
    name = type(e).__name__
    return f"{name}: {text}" if text else name


def load_spec(spec_path: Path) -> Spec:
    """Import a ``*.qed.py`` file (not importable by name: it has dots) and return its spec."""
    if not spec_path.is_file():
        raise CannotRun(f"spec file {spec_path.name} not found")
    digest = hashlib.sha1(str(spec_path.resolve()).encode("utf-8"), usedforsecurity=False).hexdigest()[:12]
    module_name = f"_qedseal_spec_{digest}"
    loader_spec = importlib.util.spec_from_file_location(module_name, spec_path)
    if loader_spec is None or loader_spec.loader is None:
        raise CannotRun(f"spec {spec_path.name} could not be loaded")
    module = importlib.util.module_from_spec(loader_spec)
    sys.modules[module_name] = module
    try:
        loader_spec.loader.exec_module(module)
    except SpecError as e:
        raise SpecProblem(f"spec {spec_path.name} is invalid: {e}") from e
    except Exception as e:
        raise CannotRun(f"spec {spec_path.name} could not be loaded: {_message(e)}") from e
    candidate = getattr(module, "spec", None)
    if is_spec(candidate):
        return typing.cast(Spec, candidate)
    found = [v for v in vars(module).values() if is_spec(v)]
    if len(found) == 1:
        return typing.cast(Spec, found[0])
    raise SpecProblem(f"spec {spec_path.name} does not define spec = define_spec(...)")


def select_properties(spec: Spec, spec_file: str, function: str, names: list[str]) -> list[Property]:
    available = spec.properties_for(function)
    if not available:
        raise SpecProblem(f"spec {spec_file} has no properties for {function}")
    by_name = {p.name: p for p in available}
    missing = [n for n in names if n not in by_name]
    if missing:
        plural = "property" if len(missing) == 1 else "properties"
        listed = ", ".join(json.dumps(m) for m in missing)
        raise SpecProblem(f"spec {spec_file} is missing approved {plural} for {function}: {listed}")
    if not names:
        raise SpecProblem(f"no approved properties for {function}")
    return [by_name[n] for n in names]


def strategies_for(prop: Property) -> dict[str, Any]:
    """One strategy per parameter: the spec's, or ``st.from_type`` of the annotation."""
    from hypothesis import strategies as st

    try:
        signature = inspect.signature(prop.function)
    except (TypeError, ValueError) as e:
        raise SpecProblem(f"property {prop.name!r} has no inspectable signature: {e}") from e
    try:
        hints = typing.get_type_hints(prop.function)
    except Exception:
        hints = {}
    params = [
        p for p in signature.parameters.values() if p.kind not in (p.VAR_POSITIONAL, p.VAR_KEYWORD, p.POSITIONAL_ONLY)
    ]
    names = {p.name for p in params}
    extra = sorted(set(prop.strategies) - names)
    if extra:
        raise SpecProblem(f"property {prop.name!r} has strategies for unknown parameters: {', '.join(extra)}")
    out: dict[str, Any] = {}
    for p in params:
        if p.name in prop.strategies:
            out[p.name] = prop.strategies[p.name]
        elif p.name in hints:
            out[p.name] = st.from_type(hints[p.name])
        elif p.default is not inspect.Parameter.empty:
            continue
        else:
            raise SpecProblem(f"parameter {p.name!r} of property {prop.name!r} has neither a strategy nor a type")
    return out


def build_test(prop: Property, seed: int, num_runs: int, last_example: list[str]) -> Callable[[], None]:
    """The property wrapped in ``@given`` with pinned, deterministic settings.

    Determinism: an explicit ``@seed`` (it takes precedence over derandomize),
    no example database, no deadline, the only time-based health check
    suppressed, and the explain phase (which only adds notes) left out.
    """
    from hypothesis import HealthCheck, Phase, Verbosity, given, settings
    from hypothesis import seed as hypothesis_seed

    strategies = strategies_for(prop)
    fn = prop.function

    def body(**kwargs: Any) -> None:
        # Hypothesis replays the shrunk example last, so this ends as the counterexample.
        last_example[:] = [", ".join(f"{k}={v!r}" for k, v in kwargs.items())]
        result = fn(**kwargs)
        if result is False:
            raise AssertionError("property returned False")

    if not strategies:
        # Nothing to generate (Hypothesis's @given needs at least one argument):
        # the property is a plain check, run once.
        def run_once() -> None:
            body()

        return run_once

    body.__signature__ = inspect.Signature(  # type: ignore[attr-defined]
        [inspect.Parameter(name, inspect.Parameter.KEYWORD_ONLY) for name in strategies]
    )
    body.__name__ = prop.name
    body.__qualname__ = prop.name
    test = given(**strategies)(body)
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


def run_property(prop: Property, seed: int, num_runs: int) -> dict[str, Any]:
    from hypothesis.errors import Flaky

    line: dict[str, Any] = {"property": prop.name, "ok": False, "outcome": "failed", "numRuns": num_runs, "seed": seed}
    last_example: list[str] = []
    try:
        test = build_test(prop, seed, num_runs, last_example)
    except SpecProblem as e:
        line["error"] = str(e)
        return line
    try:
        test()
    except Flaky as e:
        line["outcome"] = "could-not-tell"
        line["error"] = f"Hypothesis found this property flaky: {_message(e)}"
    except Exception as e:
        if last_example:
            line["counterexample"] = f"{prop.name}({last_example[0]})"
        line["error"] = _message(e)
    else:
        line["ok"] = True
        line["outcome"] = "passed"
    return line


def effective_num_runs(spec: Spec, num_runs: int) -> int:
    return spec.num_runs if spec.num_runs is not None else num_runs


def setup_path(root: Path, python_path: list[str]) -> None:
    for entry in reversed([str((root / p).resolve()) for p in python_path]):
        if entry in sys.path:
            sys.path.remove(entry)
        sys.path.insert(0, entry)


def check_properties(spec_file: str, function: str, properties: list[str], seed: int, num_runs: int) -> None:
    """For a generated pytest test: run the properties and fail on the first failure."""
    spec = load_spec(Path(spec_file))
    runs = effective_num_runs(spec, num_runs)
    for prop in select_properties(spec, spec_file, function, properties):
        build_test(prop, seed, runs, [])()


def _parse_args(argv: list[str]) -> argparse.Namespace:
    parser = argparse.ArgumentParser(prog="qedseal_python.props_runner", exit_on_error=False, add_help=False)
    parser.add_argument("--root", required=True)
    parser.add_argument("--spec", required=True)
    parser.add_argument("--function", required=True)
    parser.add_argument("--seed", required=True, type=int)
    parser.add_argument("--num-runs", required=True, type=int)
    parser.add_argument("--python-path", action="append", default=[])
    parser.add_argument("--property", action="append", default=[])
    return parser.parse_args(argv)


def main(argv: list[str] | None = None, out: TextIO | None = None) -> int:
    real_out = out or sys.stdout
    # Anything the spec or the code under test prints goes to stderr.
    sys.stdout = sys.stderr

    def emit(obj: dict[str, Any]) -> None:
        real_out.write(json.dumps(obj) + "\n")
        real_out.flush()

    try:
        args = _parse_args(sys.argv[1:] if argv is None else argv)
    except (argparse.ArgumentError, SystemExit) as e:
        emit({"summary": f"props-runner: {e}"})
        return EXIT_CANNOT_RUN
    if args.num_runs < 1:
        emit({"summary": "props-runner: --num-runs must be a positive integer"})
        return EXIT_CANNOT_RUN

    root = Path(args.root).resolve()
    os.chdir(root)
    setup_path(root, args.python_path or ["."])
    try:
        import hypothesis  # noqa: F401
    except ImportError as e:
        emit({"summary": f"hypothesis could not be loaded ({e}); run: python -m pip install hypothesis"})
        return EXIT_CANNOT_RUN

    try:
        spec = load_spec(root / args.spec)
        props = select_properties(spec, args.spec, args.function, args.property)
    except CannotRun as e:
        emit({"summary": str(e)})
        return EXIT_CANNOT_RUN
    except SpecProblem as e:
        emit({"summary": str(e)})
        return EXIT_FAILED

    runs = effective_num_runs(spec, args.num_runs)
    failed = flaky = 0
    for prop in props:
        line = run_property(prop, args.seed, runs)
        emit(line)
        if line["outcome"] == "failed":
            failed += 1
        elif line["outcome"] == "could-not-tell":
            flaky += 1
    if failed:
        return EXIT_FAILED
    return EXIT_FLAKY if flaky else 0


if __name__ == "__main__":
    sys.exit(main())
