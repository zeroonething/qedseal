// T3 for T5: the shipped function against its proven Dafny model, translated
// to JavaScript by the core. props-runner does the work in its own process;
// this turns its output into the `differential` step.

import path from "node:path";
import { runProcess, tail } from "./exec.js";
import { locateRunner } from "./t2.js";
import type { DifferentialParams, StepResult } from "./types.js";

const EXIT_FAILED = 1;
const EXIT_CANNOT_RUN = 2;

interface Line {
  differential?: boolean;
  ok?: boolean;
  numRuns?: number;
  counterexample?: string;
  error?: string;
  summary?: string;
}

function parse(stdout: string): { result?: Line; summary?: string } {
  let result: Line | undefined;
  let summary: string | undefined;
  for (const raw of stdout.split(/\r?\n/)) {
    if (raw.trim() === "") continue;
    try {
      const o = JSON.parse(raw) as Line;
      if (o.differential === true) result = o;
      else if (typeof o.summary === "string") summary = o.summary;
    } catch {
      // Something in the code under test wrote to stdout.
    }
  }
  return { result, summary };
}

export async function runDifferential(params: DifferentialParams): Promise<StepResult[]> {
  const { root, settings } = params;
  const runner = locateRunner(root);
  const modelPath = path.isAbsolute(params.model.path) ? params.model.path : path.resolve(root, params.model.path);
  const args = [
    "--root",
    ".",
    "--spec",
    params.spec.file,
    "--function",
    params.function.name,
    "--seed",
    String(settings.seed),
    "--num-runs",
    String(settings.numRuns),
    "--differential",
    modelPath,
    "--source",
    params.function.file,
  ];
  const r = await runProcess([process.execPath, runner.abs, ...args], root, settings.stepTimeoutMs);
  const { result, summary } = parse(r.stdout);
  const details: Record<string, string | number | boolean | null> = {
    seed: settings.seed,
    numRuns: result?.numRuns ?? settings.numRuns,
    model: params.model.file,
  };
  const base = { tier: "T3" as const, step: "differential", details, durationMs: r.durationMs };
  const what = `${params.function.name} against the proven model ${params.model.file}`;
  const stderr = r.stderr.trim() === "" ? "" : `:\n${tail(r.stderr, 10)}`;
  if (r.spawnError !== undefined) {
    return [{ ...base, verdict: "could-not-tell", summary: `props-runner could not start: ${r.spawnError}` }];
  }
  if (r.timedOut) {
    return [{ ...base, verdict: "could-not-tell", summary: `the differential test of ${what} timed out after ${settings.stepTimeoutMs} ms` }];
  }
  if (r.exitCode === 0 && result?.ok === true) {
    return [
      {
        ...base,
        verdict: "accepted",
        summary: `${params.function.name} matched the proven model on ${String(details.numRuns)} generated inputs (seed ${settings.seed})`,
      },
    ];
  }
  if (r.exitCode === EXIT_FAILED && result !== undefined) {
    if (result.counterexample !== undefined) details.counterexample = result.counterexample;
    const at = result.counterexample === undefined ? "" : ` for arguments ${result.counterexample}`;
    return [
      {
        ...base,
        verdict: "refused",
        summary: `${params.function.name} disagrees with the proven model${at}: ${result.error ?? "mismatch"} (seed ${settings.seed})`,
      },
    ];
  }
  if (r.exitCode === EXIT_FAILED) {
    return [{ ...base, verdict: "refused", summary: summary ?? `the differential test of ${what} failed${stderr}` }];
  }
  if (r.exitCode === EXIT_CANNOT_RUN) {
    return [{ ...base, verdict: "could-not-tell", summary: summary ?? `the differential test of ${what} could not run${stderr}` }];
  }
  return [
    { ...base, verdict: "could-not-tell", summary: `the differential test of ${what} did not finish (exit ${String(r.exitCode)})${stderr}` },
  ];
}
