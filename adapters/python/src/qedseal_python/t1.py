"""T1: the project's own test runner."""

from __future__ import annotations

from qedseal_python.detect import resolve_config
from qedseal_python.models import StepParams, StepResult
from qedseal_python.t0 import run_tool_step


def run_t1(params: StepParams) -> list[StepResult]:
    cfg = resolve_config(params.root, params.adapterConfig)
    if not cfg.test_command:
        return [
            {
                "tier": "T1",
                "step": "tests",
                "verdict": "could-not-tell",
                "summary": "no test command found; set adapterConfig.testCommand in qedseal.config.json",
            }
        ]
    label = " ".join(cfg.test_command)
    return [
        run_tool_step(
            "T1", "tests", params.root, cfg.test_command, params.settings.stepTimeoutMs, label, cfg.python_path
        )
    ]
