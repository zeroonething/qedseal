"""T2: the spec's approved Hypothesis properties with a pinned seed and run
count, then mutmut mutation testing limited to the function. The mutation score
shows whether the approved spec actually constrains the code."""

from __future__ import annotations

import json
import os
import shutil
import sys
import tempfile
from typing import Any

from qedseal_python.detect import python_command, resolve_config
from qedseal_python.models import Details, RunCommand, StepResult, T2Params
from qedseal_python.mutation import MutationInput, mutation_step
from qedseal_python.process import run_process, tail

# props_runner exit codes.
EXIT_FAILED = 1
EXIT_CANNOT_RUN = 2
EXIT_FLAKY = 3
SUMMARY_LINES = 20


def runner_args(params: T2Params, python_path: list[str]) -> list[str]:
    args = [
        "--root",
        ".",
        "--spec",
        params.spec.file,
        "--function",
        params.function.name,
        "--seed",
        str(params.settings.seed),
        "--num-runs",
        str(params.settings.numRuns),
    ]
    for entry in python_path:
        args += ["--python-path", entry]
    for prop in params.spec.properties:
        args += ["--property", prop]
    return args


def parse_lines(stdout: str) -> tuple[list[dict[str, Any]], str | None]:
    props: list[dict[str, Any]] = []
    summary: str | None = None
    for raw in stdout.splitlines():
        if not raw.strip():
            continue
        try:
            obj = json.loads(raw)
        except ValueError:
            continue  # Something wrote to stdout.
        if not isinstance(obj, dict):
            continue
        if isinstance(obj.get("property"), str) and isinstance(obj.get("ok"), bool):
            props.append(obj)
        elif isinstance(obj.get("summary"), str):
            summary = obj["summary"]
    return props, summary


def properties_step(params: T2Params, python_path: list[str]) -> tuple[StepResult, bool]:
    """The properties step, and whether T2 could not run at all."""
    root, settings = params.root, params.settings
    timeout_ms = int(settings.stepTimeoutMs)
    args = runner_args(params, python_path)
    command: RunCommand = {
        "argv": [python_command(root), "-P", "-m", "qedseal_python.props_runner", *args],
        "cwd": ".",
        "timeoutMs": timeout_ms,
    }
    work = tempfile.mkdtemp(prefix="qedseal-props-")
    try:
        env = {"HYPOTHESIS_STORAGE_DIRECTORY": os.path.join(work, "hypothesis")}
        r = run_process([sys.executable, "-P", "-m", "qedseal_python.props_runner", *args], root, timeout_ms, env)
    finally:
        shutil.rmtree(work, ignore_errors=True)
    props, runner_summary = parse_lines(r.stdout)
    failed = [p for p in props if p.get("outcome", "failed" if not p["ok"] else "passed") == "failed"]
    flaky = [p for p in props if p.get("outcome") == "could-not-tell"]
    details: Details = {
        "seed": settings.seed,
        "numRuns": props[0].get("numRuns", settings.numRuns) if props else settings.numRuns,
        "propertiesRun": len(props),
        "propertiesFailed": len(failed),
    }
    if flaky:
        details["propertiesFlaky"] = len(flaky)
    fn = params.function.name
    label = f"properties of {fn} ({params.spec.file})"
    stderr = f":\n{tail(r.stderr, SUMMARY_LINES)}" if r.stderr.strip() else ""

    def step(verdict: str, summary: str) -> StepResult:
        return {
            "tier": "T2",
            "step": "properties",
            "verdict": verdict,  # type: ignore[typeddict-item]
            "summary": summary,
            "details": details,
            "command": command,
            "durationMs": r.duration_ms,
        }

    if r.spawn_error is not None:
        return step("could-not-tell", f"props-runner could not start: {r.spawn_error}"), True
    if r.timed_out:
        details["timedOut"] = True
        return step("could-not-tell", f"{label} timed out after {timeout_ms} ms"), False
    if r.exit_code is None:
        return step("could-not-tell", f"{label}: props-runner was killed by {r.signal or 'a signal'}"), False
    if r.exit_code == 0 and not failed and not flaky and props:
        n = len(props)
        noun = "property" if n == 1 else "properties"
        return step(
            "accepted",
            f"{n} approved {noun} of {fn} passed (seed {settings.seed}, {details['numRuns']} runs each)",
        ), False
    if r.exit_code == EXIT_CANNOT_RUN:
        return step("could-not-tell", runner_summary or f"{label} could not run{stderr}"), True
    if r.exit_code == EXIT_FLAKY and not failed:
        first = flaky[0] if flaky else {}
        return step(
            "could-not-tell",
            f'property "{first.get("property", "?")}" of {fn} is flaky, so Hypothesis cannot tell'
            + (f": {first['error']}" if first.get("error") else ""),
        ), False
    if r.exit_code not in (0, EXIT_FAILED):
        return step("could-not-tell", f"{label}: props-runner did not finish (exit {r.exit_code}){stderr}"), False
    if failed:
        first = failed[0]
        summary = f'property "{first["property"]}" of {fn} failed'
        if first.get("counterexample") is not None:
            summary += f" with counterexample {first['counterexample']}"
        if first.get("error") is not None:
            summary += f": {first['error']}"
        if len(failed) > 1:
            summary += f" ({len(failed)} of {len(props)} properties failed)"
        summary += f" (seed {settings.seed})"
        details["counterexample"] = first.get("counterexample")
    else:
        summary = runner_summary or f"{label} failed (exit {r.exit_code}){stderr}"
    return step("refused", summary), False


def run_t2(params: T2Params) -> list[StepResult]:
    cfg = resolve_config(params.root, params.adapterConfig)
    properties, cannot_run = properties_step(params, cfg.python_path)
    # The spec or Hypothesis could not even be loaded: T2 as a whole could not run.
    if cannot_run:
        return [properties]
    if properties["verdict"] != "accepted":
        return [
            properties,
            {
                "tier": "T2",
                "step": "mutation",
                "verdict": "skipped",
                "summary": "the approved properties must pass first; mutation testing runs only on a passing spec",
            },
        ]
    mutation = mutation_step(
        MutationInput(
            root=params.root,
            settings=params.settings,
            fn=params.function,
            spec_file=params.spec.file,
            properties=list(params.spec.properties),
            python_path=cfg.python_path,
        )
    )
    return [properties, mutation]
