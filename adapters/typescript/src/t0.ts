// T0: types (tsc --noEmit) and lint (eslint on the changed files).

import { existsSync } from "node:fs";
import path from "node:path";
import { findPackageDir, resolveConfig, type ResolvedConfig } from "./detect.js";
import { runProcess, tail, toolVerdict, type ExecResult } from "./exec.js";
import type { RunCommand, StepParams, StepResult, Tier, Verdict } from "./types.js";

const LINTABLE = [".ts", ".tsx", ".js", ".jsx", ".mts", ".cts", ".mjs", ".cjs"];
const SUMMARY_LINES = 20;

/** Run one tool step and turn the outcome into a StepResult. */
export async function runToolStep(
  tier: Tier,
  step: string,
  root: string,
  argv: string[],
  timeoutMs: number,
  label: string,
  verdictOf: (r: ExecResult) => Verdict = toolVerdict,
): Promise<StepResult> {
  const command: RunCommand = { argv, cwd: ".", timeoutMs };
  const r = await runProcess(argv, root, timeoutMs);
  const verdict = verdictOf(r);
  const output = [r.stdout, r.stderr].filter((s) => s.trim() !== "").join("\n");
  let summary: string;
  if (r.spawnError !== undefined) {
    summary = `${label} could not start: ${r.spawnError}`;
  } else if (r.timedOut) {
    summary = `${label} timed out after ${timeoutMs} ms`;
  } else if (verdict === "accepted") {
    summary = `${label} passed`;
  } else if (r.exitCode === null) {
    summary = `${label} was killed by ${r.signal ?? "a signal"}`;
  } else if (verdict === "refused") {
    summary = `${label} failed (exit ${r.exitCode})` + (output ? `:\n${tail(output, SUMMARY_LINES)}` : "");
  } else {
    summary = `${label} did not finish (exit ${r.exitCode})` + (output ? `:\n${tail(output, SUMMARY_LINES)}` : "");
  }
  const details: Record<string, string | number | boolean | null> = { exitCode: r.exitCode };
  if (r.timedOut) details.timedOut = true;
  return { tier, step, verdict, summary, details, command, durationMs: r.durationMs };
}

function display(p: string): string {
  return p.split(path.sep).join("/");
}

export async function tscStep(root: string, cfg: ResolvedConfig, timeoutMs: number): Promise<StepResult> {
  const tsDir = findPackageDir("typescript", root);
  const tscJs = tsDir === undefined ? undefined : path.join(tsDir, "bin", "tsc");
  if (tscJs === undefined || !existsSync(tscJs)) {
    return {
      tier: "T0",
      step: "tsc",
      verdict: "could-not-tell",
      summary: "typescript is not installed in this project; run: npm install --save-dev typescript",
      details: { toolMissing: "typescript" },
    };
  }
  if (!existsSync(path.join(root, cfg.tsconfig))) {
    return {
      tier: "T0",
      step: "tsc",
      verdict: "could-not-tell",
      summary: `${cfg.tsconfig} not found; set adapterConfig.tsconfig in qedseal.config.json`,
    };
  }
  // Record the tsc path relative to the repo root, so a verifier's checkout
  // re-runs the same command (absolute only across drives on Windows).
  const rel = path.relative(root, tscJs);
  const tscArg = path.isAbsolute(rel) ? tscJs : rel;
  const argv = ["node", display(tscArg), "--noEmit", "-p", cfg.tsconfig];
  return runToolStep("T0", "tsc", root, argv, timeoutMs, "tsc --noEmit");
}

export function lintableFiles(root: string, changedFiles: string[]): string[] {
  return changedFiles.filter(
    (f) =>
      !f.endsWith(".d.ts") &&
      !f.endsWith(".d.mts") &&
      !f.endsWith(".d.cts") &&
      LINTABLE.includes(path.extname(f)) &&
      existsSync(path.join(root, f)),
  );
}

/** ESLint exits 2 on a configuration problem or crash: that is not a finding. */
function lintVerdict(argv: string[]) {
  const isEslint = argv.some((a) => /(^|[/\\])eslint(\.js|\.cmd)?$/.test(a));
  return (r: ExecResult): Verdict => {
    const v = toolVerdict(r);
    return isEslint && v === "refused" && r.exitCode === 2 ? "could-not-tell" : v;
  };
}

export async function eslintStep(
  root: string,
  cfg: ResolvedConfig,
  changedFiles: string[],
  timeoutMs: number,
): Promise<StepResult> {
  if (cfg.lintCommand.length === 0) {
    return { tier: "T0", step: "eslint", verdict: "skipped", summary: "no lint command configured" };
  }
  const files = lintableFiles(root, changedFiles);
  if (files.length === 0) {
    return { tier: "T0", step: "eslint", verdict: "skipped", summary: "no changed files to lint" };
  }
  const argv = [...cfg.lintCommand, ...files];
  return runToolStep("T0", "eslint", root, argv, timeoutMs, "eslint", lintVerdict(cfg.lintCommand));
}

export async function runT0(params: StepParams): Promise<StepResult[]> {
  const cfg = resolveConfig(params.root, params.adapterConfig);
  const timeoutMs = params.settings.stepTimeoutMs;
  const tsc = await tscStep(params.root, cfg, timeoutMs);
  const eslint = await eslintStep(params.root, cfg, params.changedFiles, timeoutMs);
  return [tsc, eslint];
}
