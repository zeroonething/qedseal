// The adapter protocol: request dispatch. See docs/adapter-protocol.md.

import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { ConfigError, detect, findPackageDir, packageVersion, resolveConfig } from "./detect.js";
import { runT0 } from "./t0.js";
import { runT1 } from "./t1.js";
import { runT2 } from "./t2.js";
import { runDifferential } from "./differential.js";
import type {
  AdapterConfig,
  ErrorKind,
  FunctionRef,
  ProtocolErrorBody,
  RequestId,
  Response,
  RunSettings,
  SpecRef,
  StepParams,
  T2Params,
  DifferentialParams,
  ToolVersion,
} from "./types.js";

export const ADAPTER_NAME = "@qedseal/typescript";

const moduleDir = path.dirname(fileURLToPath(import.meta.url));

export const DEFAULT_SETTINGS: RunSettings = {
  seed: 42,
  numRuns: 200,
  mutationThreshold: 80,
  stepTimeoutMs: 300_000,
};

export class ProtocolError extends Error {
  constructor(
    readonly kind: ErrorKind,
    message: string,
    readonly next?: string,
  ) {
    super(message);
  }

  toBody(): ProtocolErrorBody {
    const body: ProtocolErrorBody = { kind: this.kind, message: this.message };
    if (this.next !== undefined) body.next = this.next;
    return body;
  }
}

export function adapterVersion(): string {
  const parsed = JSON.parse(readFileSync(path.join(moduleDir, "..", "package.json"), "utf8")) as { version: string };
  return parsed.version;
}

// ---------------------------------------------------------------------------
// Param validation
// ---------------------------------------------------------------------------

type Obj = Record<string, unknown>;

function asObject(value: unknown, what: string): Obj {
  if (value === null || typeof value !== "object" || Array.isArray(value)) {
    throw new ProtocolError("usage", `${what} must be an object`);
  }
  return value as Obj;
}

function rootOf(params: Obj): string {
  if (typeof params.root !== "string" || params.root === "") {
    throw new ProtocolError("usage", "params.root must be a non-empty string (the repository root)");
  }
  return path.resolve(params.root);
}

function adapterConfigOf(params: Obj): AdapterConfig {
  if (params.adapterConfig === undefined || params.adapterConfig === null) return {};
  return asObject(params.adapterConfig, "params.adapterConfig") as AdapterConfig;
}

function settingsOf(params: Obj): RunSettings {
  if (params.settings === undefined || params.settings === null) return { ...DEFAULT_SETTINGS };
  const s = asObject(params.settings, "params.settings");
  const out: RunSettings = { ...DEFAULT_SETTINGS };
  for (const key of Object.keys(DEFAULT_SETTINGS) as Array<keyof RunSettings>) {
    const v = s[key];
    if (v === undefined) continue;
    if (typeof v !== "number" || !Number.isFinite(v) || v < 0) {
      throw new ProtocolError("usage", `params.settings.${key} must be a non-negative number`);
    }
    out[key] = v;
  }
  return out;
}

function stringsOf(params: Obj, key: string): string[] {
  const v = params[key];
  if (v === undefined || v === null) return [];
  if (!Array.isArray(v) || !v.every((x) => typeof x === "string")) {
    throw new ProtocolError("usage", `params.${key} must be an array of strings`);
  }
  return v as string[];
}

function stepParams(params: Obj): StepParams {
  const functions = params.functions ?? [];
  if (!Array.isArray(functions)) throw new ProtocolError("usage", "params.functions must be an array");
  return {
    root: rootOf(params),
    adapterConfig: adapterConfigOf(params),
    settings: settingsOf(params),
    changedFiles: stringsOf(params, "changedFiles"),
    functions: functions as FunctionRef[],
  };
}

function t2Params(params: Obj): T2Params {
  return {
    root: rootOf(params),
    adapterConfig: adapterConfigOf(params),
    settings: settingsOf(params),
    function: asObject(params.function, "params.function") as unknown as FunctionRef,
    spec: asObject(params.spec, "params.spec") as unknown as SpecRef,
  };
}

function differentialParams(params: Obj): DifferentialParams {
  const model = asObject(params.model, "params.model");
  for (const key of ["file", "name", "path"] as const) {
    if (typeof model[key] !== "string" || model[key] === "") {
      throw new ProtocolError("usage", `params.model.${key} must be a non-empty string`);
    }
  }
  return { ...t2Params(params), model: model as unknown as DifferentialParams["model"] };
}

// ---------------------------------------------------------------------------
// Methods
// ---------------------------------------------------------------------------

function testRunnerOf(testCommand: string[]): "vitest" | "jest" | undefined {
  const joined = testCommand.join(" ");
  if (/\bvitest\b/.test(joined)) return "vitest";
  if (/\bjest\b/.test(joined)) return "jest";
  return undefined;
}

export function toolVersions(root: string, adapterConfig: AdapterConfig): ToolVersion[] {
  const cfg = resolveConfig(root, adapterConfig);
  const tools: ToolVersion[] = [
    { name: "node", version: process.version },
    { name: ADAPTER_NAME, version: adapterVersion() },
  ];
  const names = ["typescript", "eslint"];
  const runner = testRunnerOf(cfg.testCommand);
  if (runner !== undefined) names.push(runner);
  names.push("fast-check", "@stryker-mutator/core", "bignumber.js");
  for (const name of names) {
    // The project's own copy first; the adapter's own dependency otherwise.
    const dir = findPackageDir(name, root) ?? findPackageDir(name, moduleDir);
    const version = dir === undefined ? undefined : packageVersion(dir);
    if (version !== undefined) tools.push({ name, version });
  }
  return tools;
}

export async function dispatch(method: string, rawParams: unknown): Promise<unknown> {
  const params = rawParams === undefined || rawParams === null ? {} : asObject(rawParams, "params");
  switch (method) {
    case "detect":
      return detect(rootOf(params));
    case "toolVersions":
      return toolVersions(rootOf(params), adapterConfigOf(params));
    case "t0":
      return runT0(stepParams(params));
    case "t1":
      return runT1(stepParams(params));
    case "t2":
      return runT2(t2Params(params));
    case "differential":
      return runDifferential(differentialParams(params));
    case "shutdown":
      return {};
    default:
      throw new ProtocolError(
        "usage",
        `unknown method: ${method}`,
        "methods are detect, toolVersions, t0, t1, t2, differential, shutdown",
      );
  }
}

/** Handle one request line. Never throws; always returns a response. */
export async function handleLine(line: string): Promise<{ response: Response; shutdown: boolean }> {
  let id: RequestId = null;
  let req: unknown;
  try {
    req = JSON.parse(line);
  } catch (e) {
    const message = e instanceof Error ? e.message : String(e);
    return { response: { id: null, error: { kind: "usage", message: `invalid JSON: ${message}` } }, shutdown: false };
  }
  try {
    const obj = asObject(req, "request");
    if (typeof obj.id === "number" || typeof obj.id === "string") id = obj.id;
    if (typeof obj.method !== "string") throw new ProtocolError("usage", "request.method must be a string");
    const result = await dispatch(obj.method, obj.params);
    return { response: { id, result }, shutdown: obj.method === "shutdown" };
  } catch (e) {
    if (e instanceof ProtocolError) return { response: { id, error: e.toBody() }, shutdown: false };
    if (e instanceof ConfigError) {
      return {
        response: { id, error: { kind: "usage", message: e.message, next: "fix adapterConfig in qedseal.config.json" } },
        shutdown: false,
      };
    }
    const message = e instanceof Error ? (e.stack ?? e.message) : String(e);
    return { response: { id, error: { kind: "internal", message } }, shutdown: false };
  }
}
