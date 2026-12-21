from __future__ import annotations

import subprocess
import sys

from qedseal_python.protocol import METHODS, handle_line


def test_round_trip_over_a_real_subprocess(project, run_adapter):
    responses, proc = run_adapter(
        [
            {"id": 1, "method": "detect", "params": {"root": str(project)}},
            {"id": "two", "method": "toolVersions", "params": {"root": str(project)}},
            {"id": 3, "method": "t5", "params": {}},
            {"id": 4, "method": "shutdown", "params": {}},
            {"id": 5, "method": "detect", "params": {"root": str(project)}},
        ],
        project,
    )
    assert proc.returncode == 0
    # Responses only, one per request up to shutdown; nothing else on stdout.
    assert [r["id"] for r in responses] == [1, "two", 3, 4]
    assert responses[0]["result"]["supported"] is True
    names = [t["name"] for t in responses[1]["result"]]
    assert names[:2] == ["python", "qedseal-python"]
    assert {"mypy", "ruff", "pytest", "hypothesis", "mutmut", "crosshair-tool"} <= set(names)
    assert "flake8" not in names
    assert responses[2]["error"]["kind"] == "usage"
    assert responses[2]["error"]["message"] == "unknown method: t5"
    assert responses[3] == {"id": 4, "result": {}}


def test_exits_zero_when_stdin_closes(project):
    proc = subprocess.run(
        [sys.executable, "-P", "-m", "qedseal_python"],
        input="",
        capture_output=True,
        text=True,
        cwd=project,
        timeout=60,
    )
    assert proc.returncode == 0
    assert proc.stdout == ""


def test_unknown_method_and_bad_requests():
    unknown, _ = handle_line('{"id": 9, "method": "frobnicate"}')
    assert unknown == {
        "id": 9,
        "error": {
            "kind": "usage",
            "message": "unknown method: frobnicate",
            "next": "methods are detect, toolVersions, t0, t1, t2, t4, differential, shutdown",
        },
    }
    bad_json, _ = handle_line("{not json")
    assert bad_json["id"] is None
    assert bad_json["error"]["kind"] == "usage"
    no_root, _ = handle_line('{"id": 1, "method": "detect", "params": {}}')
    assert no_root["error"]["kind"] == "usage"
    bad_settings, _ = handle_line('{"id": 2, "method": "t1", "params": {"root": "/", "settings": {"seed": -1}}}')
    assert bad_settings["error"]["kind"] == "usage"
    bad_config, _ = handle_line(
        '{"id": 3, "method": "t1", "params": {"root": "/", "adapterConfig": {"testCommand": 1}}}'
    )
    assert bad_config["error"] == {
        "kind": "usage",
        "message": "adapterConfig.testCommand must be an array of strings",
        "next": "fix adapterConfig in qedseal.config.json",
    }


def test_dispatch_table_is_extensible():
    assert set(METHODS) == {"detect", "toolVersions", "t0", "t1", "t2", "t4", "differential", "shutdown"}
    METHODS["t9"] = lambda params: {"ok": True}
    try:
        response, _ = handle_line('{"id": 1, "method": "t9", "params": {}}')
        assert response == {"id": 1, "result": {"ok": True}}
    finally:
        del METHODS["t9"]
