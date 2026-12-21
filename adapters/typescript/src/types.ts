// Protocol types, mirroring crates/qedseal/src/core/types.rs and
// docs/adapter-protocol.md. All keys are camelCase.

export type Tier = "T0" | "T1" | "T2" | "T3" | "T4" | "T5" | "T6";
export type SpecLabel = "S0" | "S1" | "S2" | "S3";
export type Verdict = "accepted" | "refused" | "could-not-tell" | "skipped";

/** A changed function. Paths are repo-relative with `/`; lines are 1-based, inclusive. */
export interface FunctionRef {
  file: string;
  name: string;
  startLine: number;
  endLine: number;
  sourceHash: string;
}

export interface SpecRef {
  file: string;
  hash: string;
  label: SpecLabel;
  properties: string[];
}

/** A command a verifier can re-run. `cwd` is repo-relative ("." = repo root). */
export interface RunCommand {
  argv: string[];
  cwd: string;
  timeoutMs: number;
}

export interface RunSettings {
  seed: number;
  numRuns: number;
  mutationThreshold: number;
  stepTimeoutMs: number;
}

export interface StepResult {
  tier: Tier;
  /** Stable step id: "tsc", "eslint", "tests", "properties", "mutation". */
  step: string;
  verdict: Verdict;
  summary: string;
  details?: Record<string, string | number | boolean | null>;
  command?: RunCommand;
  durationMs?: number;
}

export interface ToolVersion {
  name: string;
  version: string;
}

/** What `adapterConfig` in qedseal.config.json may hold for this adapter. */
export interface AdapterConfig {
  tsconfig?: string;
  testCommand?: string[];
  lintCommand?: string[];
  [key: string]: unknown;
}

export interface DetectResult {
  supported: boolean;
  reasons: string[];
  suggested: { tsconfig?: string; testCommand?: string[]; lintCommand?: string[] };
}

/** Params of `t0` and `t1`. */
export interface StepParams {
  root: string;
  adapterConfig: AdapterConfig;
  settings: RunSettings;
  changedFiles: string[];
  functions: FunctionRef[];
}

/** Params of `t2`. */
export interface T2Params {
  root: string;
  adapterConfig: AdapterConfig;
  settings: RunSettings;
  function: FunctionRef;
  spec: SpecRef;
}

/** The Dafny model the core proved and translated to JavaScript. */
export interface ModelRef {
  /** Repo-relative path of the `.qed.dfy` model. */
  file: string;
  /** The function or method in the model. */
  name: string;
  /** Absolute path of the translated `.js` file. */
  path: string;
}

export interface DifferentialParams extends T2Params {
  model: ModelRef;
}

/** Error kinds: the closed set from crates/qedseal/src/core/errors.rs. */
export type ErrorKind =
  | "usage"
  | "not-initialized"
  | "not-a-git-repo"
  | "git-ref-not-found"
  | "unsupported-project"
  | "adapter-failed"
  | "spec-not-found"
  | "spec-invalid"
  | "approval-requires-tty"
  | "approval-failed"
  | "key-not-found"
  | "receipt-invalid"
  | "signature-invalid"
  | "digest-mismatch"
  | "untrusted-signer"
  | "tool-missing"
  | "not-implemented"
  | "io"
  | "internal";

export interface ProtocolErrorBody {
  kind: ErrorKind;
  message: string;
  next?: string;
}

export type RequestId = number | string | null;

export interface Request {
  id: RequestId;
  method: string;
  params?: unknown;
}

export type Response =
  | { id: RequestId; result: unknown }
  | { id: RequestId; error: ProtocolErrorBody };
