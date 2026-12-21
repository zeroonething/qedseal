// Public API of @qedseal/typescript: defineSpec for `*.qed.ts` files, and the
// protocol types for anyone building on the adapter.

export { defineSpec, isSpec, SPEC_VERSION } from "./spec.js";
export type { Spec, SpecOptions } from "./spec.js";
export type {
  AdapterConfig,
  DetectResult,
  ErrorKind,
  FunctionRef,
  ProtocolErrorBody,
  Request,
  RequestId,
  Response,
  RunCommand,
  RunSettings,
  SpecLabel,
  SpecRef,
  StepParams,
  StepResult,
  T2Params,
  DifferentialParams,
  ModelRef,
  Tier,
  ToolVersion,
  Verdict,
} from "./types.js";
