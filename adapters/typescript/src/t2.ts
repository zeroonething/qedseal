// T2: the spec's approved fast-check properties with a pinned seed and run
// count, then Stryker mutation testing limited to the function's lines. The
// mutation score shows whether the approved spec actually constrains the code.

import { existsSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { findPackageDir } from "./detect.js";
import { runProcess, tail } from "./exec.js";
import { mutationStep, recordedPath } from "./stryker.js";
import type { RunCommand, StepResult, T2Params } from "./types.js";

const ADAPTER_NAME = "@qedseal/typescript";
const RUNNER_FILE = "props-runner.js";
/** props-runner exit codes. */
const EXIT_CANNOT_RUN = 2;
const SUMMARY_LINES = 20;

const moduleDir = path.dirname(fileURLToPath(import.meta.url));

/** The compiled props-runner next to this module (dist/), or dist/ when running from src/ in tests. */
function ownRunner(): string {
  const sibling = path.join(moduleDir, RUNNER_FILE);
  if (existsSync(sibling)) return sibling;
  return path.join(moduleDir, "..", "dist", RUNNER_FILE);
}

/**
 * The props-runner to run, and how to record it. When the project has this
 * adapter in its own node_modules, that copy is used and recorded
 * repo-relative, so a verifier's checkout re-runs the same command.
 */
export function locateRunner(root: string): { abs: string; recorded: string } {
  const installed = findPackageDir(ADAPTER_NAME, root);
  if (installed !== undefined) {
    const candidate = path.join(installed, "dist", RUNNER_FILE);
    const recorded = recordedPath(root, candidate);
    if (existsSync(candidate) && !path.isAbsolute(recorded)) return { abs: candidate, recorded };
  }
  const abs = ownRunner();
  return { abs, recorded: recordedPath(root, abs) };
}

interface PropertyLine {
  property: string;
  ok: boolean;
  numRuns: number;
  seed: number;
  counterexample?: string;
  error?: string;
}

function parseLines(stdout: string): { props: PropertyLine[]; summary?: string } {
  const props: PropertyLine[] = [];
  let summary: string | undefined;
  for (const raw of stdout.split(/\r?\n/)) {
    if (raw.trim() === "") continue;
    let obj: unknown;
    try {
      obj = JSON.parse(raw);
    } catch {
      continue; // Something in the spec wrote to stdout.
    }
    if (obj === null || typeof obj !== "object") continue;
    const o = obj as Record<string, unknown>;
    if (typeof o.property === "string" && typeof o.ok === "boolean") props.push(o as unknown as PropertyLine);
    else if (typeof o.summary === "string") summary = o.summary;
  }
  return { props, summary };
}

/** props-runner argv after the runner path. */
function runnerArgs(root: string, params: T2Params): string[] {
  const args = [
    "--root",
    root,
    "--spec",
    params.spec.file,
    "--function",
    params.function.name,
    "--seed",
    String(params.settings.seed),
    "--num-runs",
    String(params.settings.numRuns),
  ];
  for (const p of params.spec.properties) args.push("--property", p);
  return args;
}

async function propertiesStep(
  params: T2Params,
  runner: { abs: string; recorded: string },
): Promise<{ step: StepResult; cannotRun: boolean }> {
  const { root, settings } = params;
  const timeoutMs = settings.stepTimeoutMs;
  const command: RunCommand = { argv: ["node", runner.recorded, ...runnerArgs(".", params)], cwd: ".", timeoutMs };
  const r = await runProcess([process.execPath, runner.abs, ...runnerArgs(".", params)], root, timeoutMs);
  const { props, summary: runnerSummary } = parseLines(r.stdout);
  const failedProps = props.filter((p) => !p.ok);
  const details: Record<string, string | number | boolean | null> = {
    seed: settings.seed,
    numRuns: props[0]?.numRuns ?? settings.numRuns,
    propertiesRun: props.length,
    propertiesFailed: failedProps.length,
  };
  const base = { tier: "T2" as const, step: "properties", details, command, durationMs: r.durationMs };
  const label = `properties of ${params.function.name} (${params.spec.file})`;
  const stderr = r.stderr.trim() === "" ? "" : `:\n${tail(r.stderr, SUMMARY_LINES)}`;

  if (r.spawnError !== undefined) {
    return { step: { ...base, verdict: "could-not-tell", summary: `props-runner could not start: ${r.spawnError}` }, cannotRun: true };
  }
  if (r.timedOut) {
    details.timedOut = true;
    return { step: { ...base, verdict: "could-not-tell", summary: `${label} timed out after ${timeoutMs} ms` }, cannotRun: false };
  }
  if (r.exitCode === null) {
    return {
      step: { ...base, verdict: "could-not-tell", summary: `${label}: props-runner was killed by ${r.signal ?? "a signal"}` },
      cannotRun: false,
    };
  }
  if (r.exitCode === 0 && failedProps.length === 0 && props.length > 0) {
    const n = props.length;
    return {
      step: {
        ...base,
        verdict: "accepted",
        summary: `${n} approved propert${n === 1 ? "y" : "ies"} of ${params.function.name} passed (seed ${settings.seed}, ${String(details.numRuns)} runs each)`,
      },
      cannotRun: false,
    };
  }
  if (r.exitCode === EXIT_CANNOT_RUN) {
    return {
      step: { ...base, verdict: "could-not-tell", summary: `${runnerSummary ?? `${label} could not run`}${runnerSummary ? "" : stderr}` },
      cannotRun: true,
    };
  }
  if (r.exitCode !== 0 && r.exitCode !== 1) {
    // Not one of props-runner's own outcomes: Node itself failed.
    return {
      step: { ...base, verdict: "could-not-tell", summary: `${label}: props-runner did not finish (exit ${r.exitCode})${stderr}` },
      cannotRun: false,
    };
  }
  const first = failedProps[0];
  let summary: string;
  if (first !== undefined) {
    summary = `property "${first.property}" of ${params.function.name} failed`;
    if (first.counterexample !== undefined) summary += ` with counterexample ${first.counterexample}`;
    if (first.error !== undefined) summary += `: ${first.error}`;
    if (failedProps.length > 1) summary += ` (${failedProps.length} of ${props.length} properties failed)`;
    summary += ` (seed ${settings.seed})`;
  } else {
    summary = runnerSummary ?? `${label} failed (exit ${r.exitCode})${stderr}`;
  }
  return { step: { ...base, verdict: "refused", summary }, cannotRun: false };
}

export async function runT2(params: T2Params): Promise<StepResult[]> {
  const runner = locateRunner(params.root);
  const { step: properties, cannotRun } = await propertiesStep(params, runner);
  // The spec or fast-check could not even be loaded: T2 as a whole could not run.
  if (cannotRun) return [properties];
  if (properties.verdict !== "accepted") {
    return [
      properties,
      {
        tier: "T2",
        step: "mutation",
        verdict: "skipped",
        summary: "the approved properties must pass first; mutation testing runs only on a passing spec",
      },
    ];
  }
  const mutation = await mutationStep({
    root: params.root,
    settings: params.settings,
    fn: params.function,
    runnerArgs: runnerArgs(".", params),
    runnerAbs: runner.abs,
    runnerRecorded: runner.recorded,
  });
  return [properties, mutation];
}
