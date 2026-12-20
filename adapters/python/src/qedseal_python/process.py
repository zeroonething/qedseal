"""Running external tools with a hard timeout and a scrubbed environment.

Mirrors crates/qedseal/src/core/exec.rs and the TypeScript adapter's exec.ts.
"""

from __future__ import annotations

import contextlib
import os
import signal
import subprocess
import sys
import threading
import time
from dataclasses import dataclass
from pathlib import Path

from qedseal_python.models import Verdict

MAX_OUTPUT = 1_000_000
# How long to wait for pipes to close after the tool exits or is killed.
DRAIN_GRACE_S = 2.0

# Environment variables forwarded to child tools. Everything else in the parent
# environment (tokens, cloud credentials, the parent's PYTHONPATH) is dropped.
PASSTHROUGH_ENV = (
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TMPDIR",
    "TEMP",
    "TMP",
    "SystemRoot",
    "SYSTEMROOT",
    "ComSpec",
    "PATHEXT",
    "APPDATA",
    "LOCALAPPDATA",
    "USERPROFILE",
    "VIRTUAL_ENV",
)


def child_env(extra: dict[str, str] | None = None) -> dict[str, str]:
    env: dict[str, str] = {}
    wanted = {k.upper() for k in PASSTHROUGH_ENV} if sys.platform == "win32" else set(PASSTHROUGH_ENV)
    for key, value in os.environ.items():
        if (key.upper() if sys.platform == "win32" else key) in wanted:
            env[key] = value
    env["CI"] = "1"
    env["FORCE_COLOR"] = "0"
    env["NO_COLOR"] = "1"
    # Deterministic hashing, UTF-8 I/O, and no .pyc files written into the project.
    env["PYTHONHASHSEED"] = "0"
    env["PYTHONUTF8"] = "1"
    env["PYTHONIOENCODING"] = "utf-8"
    env["PYTHONDONTWRITEBYTECODE"] = "1"
    if extra:
        env.update(extra)
    return env


@dataclass
class ExecResult:
    exit_code: int | None
    signal: str | None
    stdout: str
    stderr: str
    timed_out: bool
    duration_ms: int
    # Set when the process could not be started (e.g. command not found).
    spawn_error: str | None = None


def _kill_tree(proc: subprocess.Popen[bytes]) -> None:
    if sys.platform == "win32":
        with contextlib.suppress(OSError):
            subprocess.run(
                ["taskkill", "/F", "/T", "/PID", str(proc.pid)],
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                check=False,
            )
    else:
        # The child leads its own process group; kill the whole group.
        with contextlib.suppress(ProcessLookupError, PermissionError):
            os.killpg(proc.pid, signal.SIGKILL)
    with contextlib.suppress(ProcessLookupError):
        proc.kill()


def _resolve_program(program: str, cwd: str) -> str:
    """``python`` is the adapter's own interpreter (see ``detect.python_command``);
    a relative program path with a separator is relative to cwd."""
    if program == "python":
        return sys.executable
    if ("/" in program or os.sep in program) and not os.path.isabs(program):
        return str(Path(cwd, program))
    return program


def run_process(
    argv: list[str],
    cwd: str,
    timeout_ms: int,
    extra_env: dict[str, str] | None = None,
) -> ExecResult:
    """Run ``argv`` in ``cwd``, killing it (and its process group) after ``timeout_ms``."""
    started = time.monotonic()

    def elapsed() -> int:
        return round((time.monotonic() - started) * 1000)

    if not argv or argv[0] == "":
        return ExecResult(None, None, "", "", False, 0, spawn_error="empty command")

    program = _resolve_program(argv[0], cwd)
    kwargs: dict[str, object] = {}
    if sys.platform == "win32":
        kwargs["creationflags"] = subprocess.CREATE_NEW_PROCESS_GROUP | subprocess.CREATE_NO_WINDOW
    else:
        kwargs["start_new_session"] = True
    try:
        proc = subprocess.Popen(
            [program, *argv[1:]],
            cwd=cwd,
            env=child_env(extra_env),
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            **kwargs,  # type: ignore[call-overload]
        )
    except OSError as e:
        return ExecResult(None, None, "", "", False, elapsed(), spawn_error=f"{argv[0]}: {e.strerror or e}")

    chunks: dict[str, list[bytes]] = {"stdout": [], "stderr": []}

    def reader(name: str, stream: object) -> None:
        size = 0
        read = getattr(stream, "read1", None) or stream.read  # type: ignore[attr-defined]
        while True:
            try:
                data = read(65536)
            except (OSError, ValueError):
                break
            if not data:
                break
            if size < MAX_OUTPUT:
                chunks[name].append(data)
                size += len(data)

    threads = [
        threading.Thread(target=reader, args=("stdout", proc.stdout), daemon=True),
        threading.Thread(target=reader, args=("stderr", proc.stderr), daemon=True),
    ]
    for t in threads:
        t.start()

    timed_out = False
    try:
        proc.wait(timeout=max(0.0, timeout_ms / 1000))
    except subprocess.TimeoutExpired:
        timed_out = True
        _kill_tree(proc)
        with contextlib.suppress(subprocess.TimeoutExpired):
            proc.wait(timeout=DRAIN_GRACE_S)

    # A grandchild may still hold the pipes open; do not wait on it forever.
    deadline = time.monotonic() + DRAIN_GRACE_S
    for t in threads:
        t.join(timeout=max(0.0, deadline - time.monotonic()))
    if any(t.is_alive() for t in threads):
        _kill_tree(proc)
        for t in threads:
            t.join(timeout=DRAIN_GRACE_S)
    for stream in (proc.stdout, proc.stderr):
        try:
            if stream is not None:
                stream.close()
        except OSError:
            pass

    code = proc.returncode
    exit_code: int | None = None
    sig: str | None = None
    if code is not None and code < 0 and sys.platform != "win32":
        try:
            sig = signal.Signals(-code).name
        except ValueError:
            sig = f"signal {-code}"
    else:
        exit_code = code

    def text(name: str) -> str:
        return b"".join(chunks[name]).decode("utf-8", errors="replace")

    return ExecResult(exit_code, sig, text("stdout"), text("stderr"), timed_out, elapsed())


def tool_verdict(r: ExecResult) -> Verdict:
    """Exit 0 is accepted, a normal non-zero exit is refused, and anything that kept
    the tool from finishing (timeout, spawn failure, killed by a signal) is
    could-not-tell. A limit is never reported as a refusal."""
    if r.timed_out or r.spawn_error is not None:
        return "could-not-tell"
    if r.exit_code == 0:
        return "accepted"
    if r.exit_code is not None:
        return "refused"
    return "could-not-tell"


def tail(text: str, n: int) -> str:
    """The last ``n`` lines of some output, for summaries."""
    lines = text.rstrip().splitlines()
    return "\n".join(lines[-n:])
