// Project detection and adapterConfig resolution.

import { existsSync, readFileSync, statSync } from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import type { AdapterConfig, DetectResult } from "./types.js";

export const ESLINT_CONFIG_FILES = [
  "eslint.config.js",
  "eslint.config.mjs",
  "eslint.config.cjs",
  "eslint.config.ts",
  "eslint.config.mts",
  "eslint.config.cts",
  ".eslintrc",
  ".eslintrc.js",
  ".eslintrc.cjs",
  ".eslintrc.json",
  ".eslintrc.yml",
  ".eslintrc.yaml",
];

interface PackageJson {
  dependencies?: Record<string, string>;
  devDependencies?: Record<string, string>;
  scripts?: Record<string, string>;
}

function readPackageJson(root: string): PackageJson | undefined {
  const file = path.join(root, "package.json");
  if (!existsSync(file)) return undefined;
  try {
    const parsed: unknown = JSON.parse(readFileSync(file, "utf8"));
    return parsed !== null && typeof parsed === "object" ? (parsed as PackageJson) : undefined;
  } catch {
    return undefined;
  }
}

function hasDep(pkg: PackageJson | undefined, name: string): boolean {
  return Boolean(pkg?.dependencies?.[name] ?? pkg?.devDependencies?.[name]);
}

export function detect(root: string): DetectResult {
  const reasons: string[] = [];
  const suggested: DetectResult["suggested"] = {};
  let isDir = false;
  try {
    isDir = statSync(root).isDirectory();
  } catch {
    isDir = false;
  }
  if (!isDir) {
    return { supported: false, reasons: [`${root} is not a directory`], suggested };
  }

  const pkg = readPackageJson(root);
  const hasTsconfig = existsSync(path.join(root, "tsconfig.json"));
  const tsInDeps = hasDep(pkg, "typescript");

  if (hasTsconfig) {
    reasons.push("tsconfig.json found");
    suggested.tsconfig = "tsconfig.json";
  }
  if (tsInDeps) reasons.push("package.json lists typescript");
  const supported = hasTsconfig || tsInDeps;
  if (!supported) {
    reasons.push("no tsconfig.json, and package.json does not list typescript");
  }

  if (hasDep(pkg, "vitest")) {
    suggested.testCommand = ["npx", "vitest", "run"];
    reasons.push("test runner: vitest");
  } else if (hasDep(pkg, "jest")) {
    suggested.testCommand = ["npx", "jest"];
    reasons.push("test runner: jest");
  } else if (typeof pkg?.scripts?.test === "string") {
    suggested.testCommand = ["npm", "test", "--silent"];
    reasons.push("test runner: npm test script");
  }

  const eslintConfig = ESLINT_CONFIG_FILES.find((f) => existsSync(path.join(root, f)));
  if (eslintConfig !== undefined || hasDep(pkg, "eslint")) {
    suggested.lintCommand = ["npx", "eslint"];
    reasons.push(eslintConfig !== undefined ? `eslint config: ${eslintConfig}` : "package.json lists eslint");
  } else {
    suggested.lintCommand = [];
  }

  return { supported, reasons, suggested };
}

/** adapterConfig with every field filled in, from detect's suggestions where absent. */
export interface ResolvedConfig {
  tsconfig: string;
  testCommand: string[];
  lintCommand: string[];
}

export class ConfigError extends Error {}

function stringArray(value: unknown, key: string): string[] | undefined {
  if (value === undefined || value === null) return undefined;
  if (!Array.isArray(value) || !value.every((v) => typeof v === "string")) {
    throw new ConfigError(`adapterConfig.${key} must be an array of strings`);
  }
  return value as string[];
}

export function resolveConfig(root: string, adapterConfig: AdapterConfig | undefined): ResolvedConfig {
  const cfg = adapterConfig ?? {};
  if (cfg.tsconfig !== undefined && cfg.tsconfig !== null && typeof cfg.tsconfig !== "string") {
    throw new ConfigError("adapterConfig.tsconfig must be a string");
  }
  const testCommand = stringArray(cfg.testCommand, "testCommand");
  const lintCommand = stringArray(cfg.lintCommand, "lintCommand");
  const tsconfig = typeof cfg.tsconfig === "string" ? cfg.tsconfig : undefined;
  // Only run detection when something is missing.
  const suggested =
    tsconfig === undefined || testCommand === undefined || lintCommand === undefined ? detect(root).suggested : {};
  return {
    tsconfig: tsconfig ?? suggested.tsconfig ?? "tsconfig.json",
    testCommand: testCommand ?? suggested.testCommand ?? [],
    lintCommand: lintCommand ?? suggested.lintCommand ?? [],
  };
}

/**
 * Find an installed package's directory the way Node would from `fromDir`:
 * a walk up through node_modules first (keeps symlinked paths as they are, so
 * recorded commands stay repo-relative), then createRequire.
 */
export function findPackageDir(name: string, fromDir: string): string | undefined {
  let dir = path.resolve(fromDir);
  for (;;) {
    const candidate = path.join(dir, "node_modules", name);
    if (existsSync(path.join(candidate, "package.json"))) return candidate;
    const parent = path.dirname(dir);
    if (parent === dir) break;
    dir = parent;
  }
  try {
    const req = createRequire(path.join(fromDir, "package.json"));
    return path.dirname(req.resolve(`${name}/package.json`));
  } catch {
    return undefined;
  }
}

export function packageVersion(dir: string): string | undefined {
  try {
    const parsed = JSON.parse(readFileSync(path.join(dir, "package.json"), "utf8")) as { version?: unknown };
    return typeof parsed.version === "string" ? parsed.version : undefined;
  } catch {
    return undefined;
  }
}
