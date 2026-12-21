"""Protocol types, mirroring docs/adapter-protocol.md. All keys on the wire are camelCase."""

from __future__ import annotations

from dataclasses import dataclass, field
from typing import Any, Literal, TypedDict

Tier = Literal["T0", "T1", "T2", "T3", "T4", "T5", "T6"]
Verdict = Literal["accepted", "refused", "could-not-tell", "skipped"]
DetailValue = str | int | float | bool | None
Details = dict[str, DetailValue]

# The closed set of error kinds from crates/qedseal/src/core/errors.rs.
ErrorKind = Literal[
    "usage",
    "not-initialized",
    "not-a-git-repo",
    "git-ref-not-found",
    "unsupported-project",
    "adapter-failed",
    "spec-not-found",
    "spec-invalid",
    "approval-requires-tty",
    "approval-failed",
    "key-not-found",
    "receipt-invalid",
    "signature-invalid",
    "digest-mismatch",
    "untrusted-signer",
    "tool-missing",
    "signing-failed",
    "not-implemented",
    "io",
    "internal",
]


class RunCommand(TypedDict):
    argv: list[str]
    cwd: str
    timeoutMs: int


class StepResult(TypedDict, total=False):
    tier: Tier
    step: str
    verdict: Verdict
    summary: str
    details: Details
    command: RunCommand
    durationMs: int


class ToolVersion(TypedDict):
    name: str
    version: str


@dataclass(frozen=True)
class RunSettings:
    seed: int = 42
    numRuns: int = 200
    mutationThreshold: float = 80
    stepTimeoutMs: int = 300_000


@dataclass(frozen=True)
class FunctionRef:
    file: str
    name: str
    startLine: int
    endLine: int
    sourceHash: str = ""


@dataclass(frozen=True)
class SpecRef:
    file: str
    hash: str = ""
    label: str = ""
    properties: list[str] = field(default_factory=list)


@dataclass(frozen=True)
class StepParams:
    """Params of ``t0`` and ``t1``."""

    root: str
    adapterConfig: dict[str, Any]
    settings: RunSettings
    changedFiles: list[str]
    functions: list[dict[str, Any]]


@dataclass(frozen=True)
class T2Params:
    root: str
    adapterConfig: dict[str, Any]
    settings: RunSettings
    function: FunctionRef
    spec: SpecRef


@dataclass(frozen=True)
class ModelRef:
    """A T5 Dafny model and the core's Python translation of it."""

    # The repo-relative model, e.g. ``src/shop/pricing.qed.dfy``.
    file: str
    # The function's name in the model (the bare name for a method).
    name: str
    # The absolute path of the translated directory (``module_.py``, ``_dafny/``, ``System_/``).
    path: str


@dataclass(frozen=True)
class DifferentialParams:
    root: str
    adapterConfig: dict[str, Any]
    settings: RunSettings
    function: FunctionRef
    spec: SpecRef
    model: ModelRef
