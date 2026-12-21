// defineSpec: how a `*.qed.ts` spec file declares properties.
//
//   // src/pricing.qed.ts covers functions in src/pricing.ts
//   import fc from "fast-check";
//   import { defineSpec } from "@qedseal/typescript";
//   import { applyDiscount } from "./pricing.js";
//
//   export default defineSpec({
//     applyDiscount: {
//       neverNegative: fc.property(fc.nat(), fc.nat(100), (p, d) => applyDiscount(p, d) >= 0),
//     },
//   });
//
// The Rust core finds specs statically, so keep this object-literal shape:
// outer keys are function names in the sibling source file, inner keys are
// property names, values are fast-check properties built with the project's
// own fast-check. Options may opt functions in to T5:
//
//   defineSpec({ ... }, { t5: { clamp: fc.tuple(fc.integer(), fc.integer(), fc.integer()) } })

export const SPEC_VERSION = "spec/v0" as const;

export interface SpecOptions {
  /** Runs per property; the run's settings.numRuns applies when absent. */
  numRuns?: number;
  /**
   * Functions opted in to T5, each with a fast-check arbitrary of argument
   * tuples. The function's Dafny model lives beside the source as
   * `<source>.qed.dfy`; the shipped function is compared with the proven
   * model on these arguments. Generate only arguments the model's `requires`
   * accepts.
   */
  t5?: Record<string, unknown>;
}

export interface Spec<F extends Record<string, Record<string, unknown>> = Record<string, Record<string, unknown>>> {
  __qedseal: typeof SPEC_VERSION;
  functions: F;
  options: SpecOptions | undefined;
}

export function defineSpec<F extends Record<string, Record<string, unknown>>>(functions: F, options?: SpecOptions): Spec<F> {
  return { __qedseal: SPEC_VERSION, functions, options };
}

export function isSpec(value: unknown): value is Spec {
  return (
    value !== null &&
    typeof value === "object" &&
    (value as { __qedseal?: unknown }).__qedseal === SPEC_VERSION &&
    typeof (value as { functions?: unknown }).functions === "object"
  );
}
