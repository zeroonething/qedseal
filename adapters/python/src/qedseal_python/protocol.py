"""The adapter protocol: request dispatch. See docs/adapter-protocol.md."""

from __future__ import annotations

import json
import math
import os
import platform
import traceback
from collections.abc import Callable
from dataclasses import fields
from importlib import metadata
from typing import Any

from qedseal_python import __version__
from qedseal_python.detect import ConfigError, detect, resolve_config
from qedseal_python.differential import run_differential
from qedseal_python.models import (
    DifferentialParams,
    ErrorKind,
    FunctionRef,
    ModelRef,
    RunSettings,
    SpecRef,
    StepParams,
    T2Params,
    ToolVersion,
)
from qedseal_python.t0 import run_t0, tool_name
from qedseal_python.t1 import run_t1
from qedseal_python.t2 import run_t2
from qedseal_python.t4 import run_t4

ADAPTER_NAME = "qedseal-python"


class ProtocolError(Exception):
    def __init__(self, kind: ErrorKind, message: str, next_step: str | None = None) -> None:
        super().__init__(message)
        self.kind: ErrorKind = kind
        self.message = message
        self.next_step = next_step

    def body(self) -> dict[str, str]:
        out = {"kind": self.kind, "message": self.message}
        if self.next_step is not None:
            out["next"] = self.next_step
        return out


# ---------------------------------------------------------------------------
# Param validation
# ---------------------------------------------------------------------------

Obj = dict[str, Any]


def as_object(value: Any, what: str) -> Obj:
    if not isinstance(value, dict):
        raise ProtocolError("usage", f"{what} must be an object")
    return value


def root_of(params: Obj) -> str:
    root = params.get("root")
    if not isinstance(root, str) or root == "":
        raise ProtocolError("usage", "params.root must be a non-empty string (the repository root)")
    return os.path.abspath(root)


def adapter_config_of(params: Obj) -> Obj:
    value = params.get("adapterConfig")
    if value is None:
        return {}
    return as_object(value, "params.adapterConfig")


def _number(value: Any) -> bool:
    return isinstance(value, int | float) and not isinstance(value, bool) and math.isfinite(value) and value >= 0


def settings_of(params: Obj) -> RunSettings:
    value = params.get("settings")
    if value is None:
        return RunSettings()
    s = as_object(value, "params.settings")
    out: dict[str, Any] = {}
    for f in fields(RunSettings):
        v = s.get(f.name)
        if v is None:
            continue
        if not _number(v):
            raise ProtocolError("usage", f"params.settings.{f.name} must be a non-negative number")
        if f.name in ("seed", "numRuns", "stepTimeoutMs"):
            if v != int(v):
                raise ProtocolError("usage", f"params.settings.{f.name} must be an integer")
            v = int(v)
        out[f.name] = v
    return RunSettings(**out)


def strings_of(params: Obj, key: str) -> list[str]:
    value = params.get(key)
    if value is None:
        return []
    if not isinstance(value, list) or not all(isinstance(v, str) for v in value):
        raise ProtocolError("usage", f"params.{key} must be an array of strings")
    return list(value)


def step_params(params: Obj) -> StepParams:
    functions = params.get("functions") or []
    if not isinstance(functions, list):
        raise ProtocolError("usage", "params.functions must be an array")
    return StepParams(
        root=root_of(params),
        adapterConfig=adapter_config_of(params),
        settings=settings_of(params),
        changedFiles=strings_of(params, "changedFiles"),
        functions=functions,
    )


def function_of(value: Any) -> FunctionRef:
    fn = as_object(value, "params.function")
    file, name = fn.get("file"), fn.get("name")
    if not isinstance(file, str) or not isinstance(name, str) or not file or not name:
        raise ProtocolError("usage", "params.function needs string file and name")
    start, end = fn.get("startLine", 0), fn.get("endLine", 0)
    if not isinstance(start, int) or not isinstance(end, int):
        raise ProtocolError("usage", "params.function.startLine and endLine must be integers")
    source_hash = fn.get("sourceHash", "")
    return FunctionRef(file, name, start, end, source_hash if isinstance(source_hash, str) else "")


def spec_of(value: Any) -> SpecRef:
    spec = as_object(value, "params.spec")
    file = spec.get("file")
    if not isinstance(file, str) or not file:
        raise ProtocolError("usage", "params.spec.file must be a non-empty string")
    props = spec.get("properties", [])
    if not isinstance(props, list) or not all(isinstance(p, str) for p in props):
        raise ProtocolError("usage", "params.spec.properties must be an array of strings")
    return SpecRef(
        file=file,
        hash=str(spec.get("hash", "")),
        label=str(spec.get("label", "")),
        properties=list(props),
    )


def t2_params(params: Obj) -> T2Params:
    return T2Params(
        root=root_of(params),
        adapterConfig=adapter_config_of(params),
        settings=settings_of(params),
        function=function_of(params.get("function")),
        spec=spec_of(params.get("spec")),
    )


def model_of(value: Any) -> ModelRef:
    model = as_object(value, "params.model")
    file, name, path = model.get("file"), model.get("name"), model.get("path")
    if not all(isinstance(v, str) and v for v in (file, name, path)):
        raise ProtocolError("usage", "params.model needs non-empty string file, name and path")
    return ModelRef(file=str(file), name=str(name), path=str(path))


def differential_params(params: Obj) -> DifferentialParams:
    return DifferentialParams(
        root=root_of(params),
        adapterConfig=adapter_config_of(params),
        settings=settings_of(params),
        function=function_of(params.get("function")),
        spec=spec_of(params.get("spec")),
        model=model_of(params.get("model")),
    )


# ---------------------------------------------------------------------------
# Methods
# ---------------------------------------------------------------------------


def _version(dist: str) -> str | None:
    try:
        return metadata.version(dist)
    except metadata.PackageNotFoundError:
        return None


def tool_versions(root: str, adapter_config: Obj) -> list[ToolVersion]:
    cfg = resolve_config(root, adapter_config)
    tools: list[ToolVersion] = [
        {"name": "python", "version": platform.python_version()},
        {"name": ADAPTER_NAME, "version": __version__},
    ]
    names = ["mypy"]
    lint = tool_name(cfg.lint_command) if cfg.lint_command else None
    if lint in ("ruff", "flake8"):
        names.append(lint)
    names += ["pytest", "hypothesis", "mutmut", "crosshair-tool"]
    for name in names:
        version = _version(name)
        # A tool that is not installed is left out, as the TypeScript adapter does.
        if version is not None:
            tools.append({"name": name, "version": version})
    return tools


def _shutdown(_params: Obj) -> Obj:
    return {}


# The dispatch table. A new method is one more entry.
METHODS: dict[str, Callable[[Obj], Any]] = {
    "detect": lambda p: detect(root_of(p)),
    "toolVersions": lambda p: tool_versions(root_of(p), adapter_config_of(p)),
    "t0": lambda p: run_t0(step_params(p)),
    "t1": lambda p: run_t1(step_params(p)),
    "t2": lambda p: run_t2(t2_params(p)),
    "t4": lambda p: run_t4(t2_params(p)),
    "differential": lambda p: run_differential(differential_params(p)),
    "shutdown": _shutdown,
}


def dispatch(method: str, raw_params: Any) -> Any:
    params = {} if raw_params is None else as_object(raw_params, "params")
    handler = METHODS.get(method)
    if handler is None:
        raise ProtocolError(
            "usage",
            f"unknown method: {method}",
            f"methods are {', '.join(METHODS)}",
        )
    return handler(params)


def handle_line(line: str) -> tuple[Obj, bool]:
    """Handle one request line. Never raises; always returns (response, shutdown)."""
    request_id: Any = None
    try:
        req = json.loads(line)
    except ValueError as e:
        return {"id": None, "error": {"kind": "usage", "message": f"invalid JSON: {e}"}}, False
    try:
        obj = as_object(req, "request")
        rid = obj.get("id")
        if isinstance(rid, str) or (isinstance(rid, int) and not isinstance(rid, bool)):
            request_id = rid
        method = obj.get("method")
        if not isinstance(method, str):
            raise ProtocolError("usage", "request.method must be a string")
        result = dispatch(method, obj.get("params"))
        return {"id": request_id, "result": result}, method == "shutdown"
    except ProtocolError as e:
        return {"id": request_id, "error": e.body()}, False
    except ConfigError as e:
        return {
            "id": request_id,
            "error": {"kind": "usage", "message": str(e), "next": "fix adapterConfig in qedseal.config.json"},
        }, False
    except Exception:
        return {"id": request_id, "error": {"kind": "internal", "message": traceback.format_exc()}}, False
