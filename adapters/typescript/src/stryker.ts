// Stryker mutation testing limited to one function's lines, with the spec's
// approved properties (props-runner) as Stryker's `command` test runner.

import { existsSync, mkdtempSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { findPackageDir } from "./detect.js";
import { runProcess, tail } from "./exec.js";
import type { FunctionRef, RunCommand, RunSettings, StepResult } from "./types.js";

/** Fixed worker count: results must not depend on the machine's core count. */
export const STRYKER_CONCURRENCY = 2;
/** Stryker's sandbox lives under the repo root so Node resolves the project's node_modules from it. */
export const STRYKER_TEMP_DIR = ".stryker-tmp";
const SURVIVORS_SHOWN = 5;
const SUMMARY_LINES = 20;

type Details = Record<string, string | number | boolean | null>;

export interface MutationInput {
  root: string;
  settings: RunSettings;
  fn: FunctionRef;
  /** props-runner argv after `node <props-runner.js>`, with `--root .` (Stryker runs it inside its sandbox). */
  runnerArgs: string[];
  /** Absolute path of props-runner.js, run by Stryker. */
  runnerAbs: string;
  /** props-runner.js as recorded for a re-run (repo-relative where possible). */
  runnerRecorded: string;
}

/** Quote one argument for the shell Stryker's command runner uses (sh, or cmd.exe on Windows). */
export function shellQuote(arg: string, platform: NodeJS.Platform = process.platform): string {
  if (/^[A-Za-z0-9_./:=@%+,-]+$/.test(arg)) return arg;
  if (platform === "win32") return quoteWindows(arg);
  return `'${arg.replace(/'/g, "'\\''")}'`;
}

/**
 * Quote for the Windows argument parser (CommandLineToArgvW): backslashes are
 * literal unless they precede a quote, so those runs and any trailing run are
 * doubled, and quotes are escaped.
 */
function quoteWindows(arg: string): string {
  let out = '"';
  let backslashes = 0;
  for (const ch of arg) {
    if (ch === "\\") {
      backslashes++;
      continue;
    }
    if (ch === '"') {
      out += "\\".repeat(backslashes * 2 + 1) + '"';
    } else {
      out += "\\".repeat(backslashes) + ch;
    }
    backslashes = 0;
  }
  return out + "\\".repeat(backslashes * 2) + '"';
}

function display(p: string): string {
  return p.split(path.sep).join("/");
}

/** bin/stryker.js of @stryker-mutator/core: the project's copy first, the adapter's own otherwise. */
export function strykerBin(root: string, adapterDir: string): string | undefined {
  for (const from of [root, adapterDir]) {
    const dir = findPackageDir("@stryker-mutator/core", from);
    if (dir === undefined) continue;
    try {
      const pkg = JSON.parse(readFileSync(path.join(dir, "package.json"), "utf8")) as { bin?: unknown };
      const rel = typeof pkg.bin === "string" ? pkg.bin : (pkg.bin as Record<string, string> | undefined)?.stryker;
      if (typeof rel === "string" && existsSync(path.join(dir, rel))) return path.join(dir, rel);
    } catch {
      // Unreadable package.json: try the next location.
    }
  }
  return undefined;
}

/** A path as recorded in a command: repo-relative when inside the root, absolute otherwise. */
export function recordedPath(root: string, abs: string): string {
  const rel = path.relative(root, abs);
  return rel !== "" && !rel.startsWith("..") && !path.isAbsolute(rel) ? display(rel) : display(abs);
}

interface ReportMutant {
  mutatorName?: string;
  replacement?: string;
  status?: string;
  location?: { start?: { line?: number; column?: number } };
}

interface Survivor {
  line: number;
  column: number;
  mutatorName: string;
  replacement: string;
  status: string;
}

export interface MutationCounts {
  killed: number;
  survived: number;
  timedOut: number;
  noCoverage: number;
  errors: number;
  total: number;
  survivors: Survivor[];
}

/** Count a Stryker JSON report (mutation-testing-report-schema) for one file. */
export function countReport(report: unknown, file: string): MutationCounts {
  const counts: MutationCounts = { killed: 0, survived: 0, timedOut: 0, noCoverage: 0, errors: 0, total: 0, survivors: [] };
  const files = (report as { files?: Record<string, { mutants?: ReportMutant[] }> } | null)?.files ?? {};
  for (const [name, entry] of Object.entries(files)) {
    if (display(name) !== file) continue;
    for (const m of entry.mutants ?? []) {
      counts.total++;
      switch (m.status) {
        case "Killed":
          counts.killed++;
          break;
        case "Timeout":
          counts.timedOut++;
          break;
        case "Survived":
          counts.survived++;
          break;
        case "NoCoverage":
          counts.noCoverage++;
          break;
        default:
          // CompileError, RuntimeError, Ignored, Pending: neither detected nor undetected.
          counts.errors++;
          continue;
      }
      if (m.status === "Survived" || m.status === "NoCoverage") {
        counts.survivors.push({
          line: m.location?.start?.line ?? 0,
          column: m.location?.start?.column ?? 0,
          mutatorName: m.mutatorName ?? "?",
          replacement: m.replacement ?? "",
          status: m.status,
        });
      }
    }
  }
  counts.survivors.sort(
    (a, b) =>
      a.line - b.line ||
      a.column - b.column ||
      a.mutatorName.localeCompare(b.mutatorName) ||
      a.replacement.localeCompare(b.replacement),
  );
  return counts;
}

function oneLine(s: string): string {
  const flat = s.replace(/\s+/g, " ").trim();
  return flat.length > 60 ? `${flat.slice(0, 57)}...` : flat;
}

/** Remove what Stryker left under the root's temp dir; never touch what was there before. */
function cleanTempDir(root: string, before: string[] | undefined): void {
  const dir = path.join(root, STRYKER_TEMP_DIR);
  if (!existsSync(dir)) return;
  if (before === undefined) {
    rmSync(dir, { recursive: true, force: true });
    return;
  }
  for (const entry of readdirSync(dir)) {
    if (!before.includes(entry)) rmSync(path.join(dir, entry), { recursive: true, force: true });
  }
}

export async function mutationStep(input: MutationInput): Promise<StepResult> {
  const { root, settings, fn } = input;
  const timeoutMs = settings.stepTimeoutMs;
  const threshold = settings.mutationThreshold;
  const range = `${fn.file}:${fn.startLine}-${fn.endLine}`;
  const base = { tier: "T2" as const, step: "mutation" };

  const bin = strykerBin(root, path.dirname(input.runnerAbs));
  if (bin === undefined) {
    return {
      ...base,
      verdict: "could-not-tell",
      summary: "@stryker-mutator/core is not installed; run: npm install --save-dev @stryker-mutator/core",
      details: { toolMissing: "@stryker-mutator/core", threshold },
    };
  }

  const runnerCommand = (runner: string) => [runner, ...input.runnerArgs].map((a) => shellQuote(a)).join(" ");

  // What a person re-runs by hand: the same settings as CLI flags, no temp files.
  const command: RunCommand = {
    argv: [
      "node",
      recordedPath(root, bin),
      "run",
      "--mutate",
      range,
      "--testRunner",
      "command",
      "--commandRunner.command",
      `node ${runnerCommand(input.runnerRecorded)}`,
      "--coverageAnalysis",
      "off",
      "--checkers",
      "",
      "--concurrency",
      String(STRYKER_CONCURRENCY),
      "--reporters",
      "clear-text",
      "--tempDirName",
      STRYKER_TEMP_DIR,
      "--cleanTempDir",
      "always",
    ],
    cwd: ".",
    timeoutMs,
  };

  // The run itself uses a generated config file outside the repo, so a
  // stryker.config.* in the project (which could exclude mutators) is not read.
  const work = mkdtempSync(path.join(tmpdir(), "qedseal-stryker-"));
  const reportFile = path.join(work, "mutation.json");
  const configFile = path.join(work, "stryker.config.json");
  const config = {
    mutate: [range],
    testRunner: "command",
    commandRunner: { command: `${shellQuote(process.execPath)} ${runnerCommand(input.runnerAbs)}` },
    coverageAnalysis: "off",
    checkers: [],
    plugins: [],
    reporters: ["json"],
    jsonReporter: { fileName: reportFile },
    tempDirName: STRYKER_TEMP_DIR,
    cleanTempDir: "always",
    // The sandbox sits under the root; Node finds the project's node_modules by walking up.
    symlinkNodeModules: false,
    concurrency: STRYKER_CONCURRENCY,
    incremental: false,
    disableTypeChecks: true,
    allowEmpty: true,
    logLevel: "error",
    fileLogLevel: "off",
    allowConsoleColors: false,
  };
  writeFileSync(configFile, JSON.stringify(config, null, 2));

  const tempDir = path.join(root, STRYKER_TEMP_DIR);
  const before = existsSync(tempDir) ? readdirSync(tempDir) : undefined;
  try {
    const r = await runProcess([process.execPath, bin, "run", configFile], root, timeoutMs);
    const output = [r.stdout, r.stderr].filter((s) => s.trim() !== "").join("\n");
    const failed = (why: string): StepResult => ({
      ...base,
      verdict: "could-not-tell",
      summary: why + (output ? `:\n${tail(output, SUMMARY_LINES)}` : ""),
      details: { exitCode: r.exitCode, timedOut: r.timedOut, threshold },
      command,
      durationMs: r.durationMs,
    });
    if (r.spawnError !== undefined) return failed(`stryker could not start: ${r.spawnError}`);
    if (r.timedOut) return failed(`stryker timed out after ${timeoutMs} ms`);
    if (r.exitCode === null) return failed(`stryker was killed by ${r.signal ?? "a signal"}`);
    if (r.exitCode !== 0) return failed(`stryker did not finish (exit ${r.exitCode})`);

    let report: unknown = undefined;
    if (existsSync(reportFile)) {
      try {
        report = JSON.parse(readFileSync(reportFile, "utf8"));
      } catch {
        return failed("stryker wrote an unreadable report");
      }
    }
    const c = countReport(report, fn.file);
    const detected = c.killed + c.timedOut;
    const undetected = c.survived + c.noCoverage;
    const scored = detected + undetected;
    const score = scored === 0 ? null : Math.round((detected / scored) * 10000) / 100;
    const details: Details = {
      mutationScore: score,
      killed: c.killed,
      survived: c.survived,
      timedOut: c.timedOut,
      noCoverage: c.noCoverage,
      errors: c.errors,
      total: c.total,
      threshold,
    };
    const done = { ...base, details, command, durationMs: r.durationMs };
    if (score === null) {
      return {
        ...done,
        verdict: "skipped",
        summary: `no mutants generated in ${range}, so mutation testing says nothing about this function`,
      };
    }
    const counted = `mutation score ${score}% (${detected} of ${scored} mutants detected)`;
    if (score >= threshold) {
      return { ...done, verdict: "accepted", summary: `${counted} meets the threshold of ${threshold}%` };
    }
    const shown = c.survivors.slice(0, SURVIVORS_SHOWN).map((s) => {
      const what = `${s.line}:${s.column} ${s.mutatorName} \`${oneLine(s.replacement)}\``;
      return `  ${what}${s.status === "NoCoverage" ? " (not covered)" : ""}`;
    });
    const more = c.survivors.length > SURVIVORS_SHOWN ? [`  ... and ${c.survivors.length - SURVIVORS_SHOWN} more`] : [];
    return {
      ...done,
      verdict: "refused",
      summary: [
        `${counted} is below the threshold of ${threshold}%; the approved properties pass on these mutants of ${fn.file}:`,
        ...shown,
        ...more,
      ].join("\n"),
    };
  } finally {
    cleanTempDir(root, before);
    rmSync(work, { recursive: true, force: true });
  }
}
