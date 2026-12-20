"""Project detection and adapterConfig resolution."""

from __future__ import annotations

import configparser
import glob
import importlib.util
import os
import sys
import tomllib
from dataclasses import dataclass
from pathlib import Path
from typing import Any


class ConfigError(Exception):
    """adapterConfig holds a value of the wrong shape."""


PROJECT_FILES = ("pyproject.toml", "setup.cfg", "setup.py")
MYPY_CONFIG_FILES = ("mypy.ini", ".mypy.ini")
RUFF_CONFIG_FILES = ("ruff.toml", ".ruff.toml")


def display(p: str | Path) -> str:
    return str(p).replace(os.sep, "/")


def recorded_path(root: str, abs_path: str) -> str:
    """A path as recorded in a command: repo-relative when inside the root, absolute otherwise."""
    try:
        rel = os.path.relpath(abs_path, root)
    except ValueError:  # Another drive on Windows.
        return display(abs_path)
    if rel != "." and not rel.startswith("..") and not os.path.isabs(rel):
        return display(rel)
    return display(abs_path)


def python_command(root: str) -> str:
    """The adapter's own interpreter (it runs inside the project's environment), as recorded.

    Not resolved through symlinks: a virtualenv's ``python`` is a symlink, and
    resolving it would leave the virtualenv.
    """
    return recorded_path(root, os.path.abspath(sys.executable))


def _read_pyproject(root: str) -> dict[str, Any]:
    path = Path(root, "pyproject.toml")
    if not path.is_file():
        return {}
    try:
        return tomllib.loads(path.read_text("utf-8"))
    except (OSError, tomllib.TOMLDecodeError, UnicodeDecodeError):
        return {}


def _ini_sections(root: str, name: str) -> list[str]:
    path = Path(root, name)
    if not path.is_file():
        return []
    parser = configparser.ConfigParser(interpolation=None)
    try:
        parser.read(path, encoding="utf-8")
    except (configparser.Error, OSError, UnicodeDecodeError):
        return []
    return parser.sections()


def _ini_option(root: str, name: str, section: str, option: str) -> str | None:
    path = Path(root, name)
    if not path.is_file():
        return None
    parser = configparser.ConfigParser(interpolation=None)
    try:
        parser.read(path, encoding="utf-8")
        return parser.get(section, option)
    except (configparser.Error, OSError, UnicodeDecodeError):
        return None


def _tool(pyproject: dict[str, Any], name: str) -> dict[str, Any] | None:
    tool = pyproject.get("tool")
    if not isinstance(tool, dict):
        return None
    value = tool.get(name)
    return value if isinstance(value, dict) else None


def mypy_has_files(root: str) -> tuple[bool, str | None]:
    """Whether the project's mypy config names what to check, and which config was found."""
    for name in MYPY_CONFIG_FILES:
        if Path(root, name).is_file():
            return _ini_option(root, name, "mypy", "files") is not None, name
    mypy = _tool(_read_pyproject(root), "mypy")
    if mypy is not None:
        return "files" in mypy, "pyproject.toml [tool.mypy]"
    if "mypy" in _ini_sections(root, "setup.cfg"):
        return _ini_option(root, "setup.cfg", "mypy", "files") is not None, "setup.cfg [mypy]"
    return False, None


def lint_tool(root: str) -> tuple[str | None, str | None]:
    """("ruff" | "flake8" | None, why)."""
    for name in RUFF_CONFIG_FILES:
        if Path(root, name).is_file():
            return "ruff", f"ruff config: {name}"
    if _tool(_read_pyproject(root), "ruff") is not None:
        return "ruff", "ruff config: pyproject.toml [tool.ruff]"
    if Path(root, ".flake8").is_file():
        return "flake8", "flake8 config: .flake8"
    for name in ("setup.cfg", "tox.ini"):
        if "flake8" in _ini_sections(root, name):
            return "flake8", f"flake8 config: {name} [flake8]"
    return None, None


def default_python_path(root: str) -> list[str]:
    return ["src", "."] if Path(root, "src").is_dir() else ["."]


def detect(root: str) -> dict[str, Any]:
    reasons: list[str] = []
    suggested: dict[str, Any] = {}
    if not Path(root).is_dir():
        return {"supported": False, "reasons": [f"{root} is not a directory"], "suggested": suggested}

    found = [name for name in PROJECT_FILES if Path(root, name).is_file()]
    requirements = sorted(Path(p).name for p in glob.glob(os.path.join(glob.escape(root), "requirements*.txt")))
    for name in found + requirements:
        reasons.append(f"{name} found")
    supported = bool(found or requirements)
    if not supported:
        reasons.append("no pyproject.toml, setup.cfg, setup.py or requirements*.txt")

    python = python_command(root)
    suggested["pythonPath"] = default_python_path(root)

    has_files, mypy_config = mypy_has_files(root)
    if mypy_config is not None:
        reasons.append(f"mypy config: {mypy_config}")
    if has_files:
        suggested["typeCommand"] = [python, "-m", "mypy"]
    else:
        suggested["typeCommand"] = [python, "-m", "mypy", "src" if Path(root, "src").is_dir() else "."]

    tool, why = lint_tool(root)
    if tool == "ruff":
        suggested["lintCommand"] = [python, "-m", "ruff", "check"]
    elif tool == "flake8":
        suggested["lintCommand"] = [python, "-m", "flake8"]
    else:
        suggested["lintCommand"] = []
    if why is not None:
        reasons.append(why)

    suggested["testCommand"] = [python, "-m", "pytest", "-q"]
    return {"supported": supported, "reasons": reasons, "suggested": suggested}


@dataclass(frozen=True)
class ResolvedConfig:
    type_command: list[str]
    lint_command: list[str]
    test_command: list[str]
    python_path: list[str]


def _string_list(cfg: dict[str, Any], key: str) -> list[str] | None:
    value = cfg.get(key)
    if value is None:
        return None
    if not isinstance(value, list) or not all(isinstance(v, str) for v in value):
        raise ConfigError(f"adapterConfig.{key} must be an array of strings")
    return list(value)


def resolve_config(root: str, adapter_config: dict[str, Any] | None) -> ResolvedConfig:
    """adapterConfig with every field filled in, from detect's suggestions where absent."""
    cfg = adapter_config or {}
    type_command = _string_list(cfg, "typeCommand")
    lint_command = _string_list(cfg, "lintCommand")
    test_command = _string_list(cfg, "testCommand")
    python_path = _string_list(cfg, "pythonPath")
    suggested: dict[str, Any] = {}
    if None in (type_command, lint_command, test_command, python_path):
        suggested = detect(root)["suggested"]
    return ResolvedConfig(
        type_command=type_command if type_command is not None else list(suggested.get("typeCommand", [])),
        lint_command=lint_command if lint_command is not None else list(suggested.get("lintCommand", [])),
        test_command=test_command if test_command is not None else list(suggested.get("testCommand", [])),
        python_path=python_path if python_path is not None else list(suggested.get("pythonPath", ["."])),
    )


def python_path_env(root: str, python_path: list[str]) -> dict[str, str]:
    """PYTHONPATH for child tools: the configured entries, absolute."""
    entries = [os.path.abspath(os.path.join(root, p)) for p in python_path]
    return {"PYTHONPATH": os.pathsep.join(entries)} if entries else {}


def same_interpreter(program: str, root: str) -> bool:
    """Whether ``program`` (as configured) is the adapter's own interpreter."""
    candidate = program if os.path.isabs(program) else os.path.join(root, program)
    if not ("/" in program or os.sep in program or os.path.isabs(program)):
        return False
    try:
        return os.path.samefile(candidate, sys.executable)
    except OSError:
        return False


def module_missing(argv: list[str], root: str) -> str | None:
    """For ``<this python> -m <module> ...``, the module's name when it is not installed."""
    if len(argv) >= 3 and argv[1] == "-m" and same_interpreter(argv[0], root):
        module = argv[2]
        try:
            if importlib.util.find_spec(module) is None:
                return module
        except (ImportError, ValueError):
            return module
    return None
