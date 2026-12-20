"""The adapter process: newline-delimited JSON requests on stdin, responses on
stdout, logs on stderr. See docs/adapter-protocol.md.

Run it as ``qedseal-adapter-python`` or ``python -P -m qedseal_python``. ``-P``
keeps the repository root (the working directory) off ``sys.path``, so a file
in the project named like a standard module cannot shadow it in the adapter.
"""

from __future__ import annotations

import io
import json
import os
import sys


def _drop_cwd_from_path() -> None:
    cwd = os.getcwd()
    sys.path[:] = [p for p in sys.path if p not in ("", cwd)]


def main() -> int:
    _drop_cwd_from_path()
    from qedseal_python.protocol import handle_line

    stdin = io.TextIOWrapper(sys.stdin.buffer, encoding="utf-8", errors="replace", newline=None)
    stdout = io.TextIOWrapper(sys.stdout.buffer, encoding="utf-8", newline="\n", write_through=True)
    # stdout carries protocol responses only. Anything else printed goes to stderr.
    sys.stdout = sys.stderr

    # One request at a time: the next line is not read until this one is answered.
    while True:
        line = stdin.readline()
        if line == "":
            return 0  # stdin closed.
        if not line.strip():
            continue
        response, shutdown = handle_line(line)
        stdout.write(json.dumps(response, ensure_ascii=False) + "\n")
        stdout.flush()
        if shutdown:
            return 0


if __name__ == "__main__":
    sys.exit(main())
