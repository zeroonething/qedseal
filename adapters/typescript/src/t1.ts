// T1: the project's own test runner.

import { resolveConfig } from "./detect.js";
import { runToolStep } from "./t0.js";
import type { StepParams, StepResult } from "./types.js";

export async function runT1(params: StepParams): Promise<StepResult[]> {
  const cfg = resolveConfig(params.root, params.adapterConfig);
  if (cfg.testCommand.length === 0) {
    return [
      {
        tier: "T1",
        step: "tests",
        verdict: "could-not-tell",
        summary: "no test command found; set adapterConfig.testCommand in qedseal.config.json",
      },
    ];
  }
  const label = cfg.testCommand.join(" ");
  return [await runToolStep("T1", "tests", params.root, cfg.testCommand, params.settings.stepTimeoutMs, label)];
}
