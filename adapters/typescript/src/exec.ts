// Running external tools with a hard timeout and a scrubbed environment.
// Mirrors crates/qedseal/src/core/exec.rs.

import { spawn } from "node:child_process";
import type { Verdict } from "./types.js";

export interface ExecResult {
  exitCode: number | null;
  signal: string | null;
  stdout: string;
  stderr: string;
  timedOut: boolean;
  /** Set when the process could not be started (e.g. command not found). */
  spawnError?: string;
  durationMs: number;
}

const MAX_OUTPUT = 1_000_000;

/** How long to wait for pipes to close after the tool exits or is killed. */
const DRAIN_GRACE_MS = 2_000;

/**
 * Environment variables forwarded to child tools. Everything else in the
 * parent environment (tokens, cloud credentials) is dropped.
 */
export const PASSTHROUGH_ENV = [
  "PATH",
  "HOME",
  "USER",
  "LANG",
  "LC_ALL",
  "TMPDIR",
  "TEMP",
  "TMP",
  "SystemRoot",
  "ComSpec",
  "PATHEXT",
  "APPDATA",
  "LOCALAPPDATA",
  "npm_config_cache",
] as const;

export function childEnv(extra: Record<string, string> = {}): Record<string, string> {
  const env: Record<string, string> = {};
  for (const key of PASSTHROUGH_ENV) {
    const value = process.env[key];
    if (value !== undefined) env[key] = value;
  }
  env.CI = "1";
  env.FORCE_COLOR = "0";
  env.NO_COLOR = "1";
  return { ...env, ...extra };
}

function killTree(pid: number | undefined): void {
  if (pid === undefined) return;
  if (process.platform !== "win32") {
    // The child leads its own process group; kill the whole group.
    try {
      process.kill(-pid, "SIGKILL");
    } catch {
      // Already gone.
    }
  }
  try {
    process.kill(pid, "SIGKILL");
  } catch {
    // Already gone.
  }
}

export interface RunOptions {
  extraEnv?: Record<string, string>;
  input?: string;
}

/** Run `argv` in `cwd`, killing it (and its process group) after `timeoutMs`. */
export function runProcess(argv: string[], cwd: string, timeoutMs: number, opts: RunOptions = {}): Promise<ExecResult> {
  const started = Date.now();
  const [program, ...args] = argv;
  if (program === undefined || program === "") {
    return Promise.resolve({
      exitCode: null,
      signal: null,
      stdout: "",
      stderr: "",
      timedOut: false,
      spawnError: "empty command",
      durationMs: 0,
    });
  }

  return new Promise((resolve) => {
    let stdout = "";
    let stderr = "";
    let timedOut = false;
    let exitCode: number | null = null;
    let signal: string | null = null;
    let settled = false;
    let timer: NodeJS.Timeout | undefined;
    let grace: NodeJS.Timeout | undefined;

    const child = spawn(program, args, {
      cwd,
      env: childEnv(opts.extraEnv),
      stdio: ["pipe", "pipe", "pipe"],
      detached: process.platform !== "win32",
      windowsHide: true,
    });

    const finish = (spawnError?: string): void => {
      if (settled) return;
      settled = true;
      if (timer) clearTimeout(timer);
      if (grace) clearTimeout(grace);
      child.stdout?.destroy();
      child.stderr?.destroy();
      const result: ExecResult = {
        exitCode,
        signal,
        stdout,
        stderr,
        timedOut,
        durationMs: Date.now() - started,
      };
      if (spawnError !== undefined) result.spawnError = spawnError;
      resolve(result);
    };

    child.stdout?.setEncoding("utf8");
    child.stderr?.setEncoding("utf8");
    child.stdout?.on("data", (chunk: string) => {
      if (stdout.length < MAX_OUTPUT) stdout += chunk;
    });
    child.stderr?.on("data", (chunk: string) => {
      if (stderr.length < MAX_OUTPUT) stderr += chunk;
    });
    // Ignore EPIPE on stdin when the tool exits without reading it.
    child.stdin?.on("error", () => {});
    if (opts.input !== undefined) child.stdin?.write(opts.input);
    // Closing stdin lets tools that read input see EOF.
    child.stdin?.end();

    child.on("error", (err: NodeJS.ErrnoException) => {
      // Spawn failure (ENOENT, EACCES, ...): the tool never ran.
      if (child.pid === undefined) finish(`${program}: ${err.message}`);
    });

    child.on("exit", (code, sig) => {
      exitCode = code;
      signal = sig;
      // A grandchild may still hold the pipes open; do not wait on it forever.
      if (grace) clearTimeout(grace);
      grace = setTimeout(() => {
        killTree(child.pid);
        finish();
      }, DRAIN_GRACE_MS);
    });

    child.on("close", () => finish());

    timer = setTimeout(() => {
      timedOut = true;
      killTree(child.pid);
      // If the group is gone but a pipe is somehow still held, stop waiting.
      if (grace) clearTimeout(grace);
      grace = setTimeout(() => finish(), DRAIN_GRACE_MS);
    }, Math.max(0, timeoutMs));
  });
}

/**
 * Exit 0 is accepted, a normal non-zero exit is refused, and anything that
 * kept the tool from finishing (timeout, spawn failure, killed by a signal)
 * is could-not-tell. A limit is never reported as a refusal.
 */
export function toolVerdict(r: ExecResult): Verdict {
  if (r.timedOut || r.spawnError !== undefined) return "could-not-tell";
  if (r.exitCode === 0) return "accepted";
  if (r.exitCode !== null) return "refused";
  return "could-not-tell";
}

/** The last `n` lines of some output, for summaries. */
export function tail(text: string, n: number): string {
  const lines = text.trimEnd().split(/\r?\n/);
  return lines.slice(Math.max(0, lines.length - n)).join("\n");
}
