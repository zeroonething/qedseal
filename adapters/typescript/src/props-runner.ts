#!/usr/bin/env node
// Runs a spec's approved fast-check properties for one function, in its own
// process so a hang or crash cannot take the adapter down. T2 runs it
// directly, and Stryker runs it as its `command` test runner on every mutant.
//
//   node props-runner.js --root <dir> --spec <file> --function <name>
//        --seed <n> --num-runs <n> [--property <name>]...
//
// stdout: one JSON line per property run:
//   {"property", "ok", "numRuns", "seed", "counterexample"?, "error"?}
// then a final {"summary": ...} line when the run stopped early.
// Exit codes: 0 every property passed; 1 a property failed or threw, or the
// spec is not usable for this function (refused); 2 the spec or fast-check
// could not be loaded at all (could-not-tell).

import { existsSync } from "node:fs";
import { createRequire } from "node:module";
import path from "node:path";
import { pathToFileURL } from "node:url";
import { tsImport } from "tsx/esm/api";

const EXIT_FAILED = 1;
const EXIT_CANNOT_RUN = 2;

interface Args {
  root: string;
  spec: string;
  fn: string;
  seed: number;
  numRuns: number;
  properties: string[];
}

class UsageError extends Error {}

function parseArgs(argv: string[]): Args {
  let root: string | undefined;
  let spec: string | undefined;
  let fn: string | undefined;
  let seed: number | undefined;
  let numRuns: number | undefined;
  const properties: string[] = [];
  for (let i = 0; i < argv.length; i++) {
    const flag = argv[i];
    const value = argv[i + 1];
    if (value === undefined) throw new UsageError(`${flag} needs a value`);
    i++;
    switch (flag) {
      case "--root":
        root = value;
        break;
      case "--spec":
        spec = value;
        break;
      case "--function":
        fn = value;
        break;
      case "--seed":
        seed = Number(value);
        break;
      case "--num-runs":
        numRuns = Number(value);
        break;
      case "--property":
        properties.push(value);
        break;
      default:
        throw new UsageError(`unknown argument ${flag}`);
    }
  }
  if (root === undefined || spec === undefined || fn === undefined) {
    throw new UsageError("--root, --spec and --function are required");
  }
  if (seed === undefined || !Number.isSafeInteger(seed)) throw new UsageError("--seed must be an integer");
  if (numRuns === undefined || !Number.isSafeInteger(numRuns) || numRuns < 1) {
    throw new UsageError("--num-runs must be a positive integer");
  }
  return { root: path.resolve(root), spec, fn, seed, numRuns, properties };
}

function out(obj: unknown): void {
  process.stdout.write(JSON.stringify(obj) + "\n");
}

function message(e: unknown): string {
  return e instanceof Error ? e.message : String(e);
}

/** The subset of fast-check this runner uses. */
interface FastCheck {
  check(property: unknown, params: { seed: number; numRuns: number }): unknown;
  stringify(value: unknown): string;
}

interface RunDetails {
  failed: boolean;
  interrupted?: boolean;
  numRuns: number;
  seed: number;
  counterexample: unknown;
  errorInstance?: unknown;
  error?: unknown;
}

/** The project's own fast-check: the instance its spec built the properties with. */
async function loadFastCheck(root: string): Promise<FastCheck> {
  const req = createRequire(path.join(root, "package.json"));
  const mod = (await import(pathToFileURL(req.resolve("fast-check")).href)) as { default?: FastCheck } & FastCheck;
  const fc = typeof mod.check === "function" ? mod : mod.default;
  if (fc === undefined || typeof fc.check !== "function") throw new Error("fast-check has no check()");
  return fc;
}

/** The spec key for a function: its name, or a method's own name for `Class.method`. */
function entryFor(functions: Record<string, unknown>, name: string): Record<string, unknown> | undefined {
  const keys = [name];
  const dot = name.lastIndexOf(".");
  if (dot >= 0) keys.push(name.slice(dot + 1));
  for (const key of keys) {
    const entry = Object.prototype.hasOwnProperty.call(functions, key) ? functions[key] : undefined;
    if (entry !== null && typeof entry === "object") return entry as Record<string, unknown>;
  }
  return undefined;
}

async function main(): Promise<number> {
  let args: Args;
  try {
    args = parseArgs(process.argv.slice(2));
  } catch (e) {
    out({ summary: `props-runner: ${message(e)}` });
    return EXIT_CANNOT_RUN;
  }

  const specPath = path.resolve(args.root, args.spec);
  if (!existsSync(specPath)) {
    out({ summary: `spec file ${args.spec} not found` });
    return EXIT_CANNOT_RUN;
  }

  let fc: FastCheck;
  try {
    fc = await loadFastCheck(args.root);
  } catch (e) {
    out({ summary: `fast-check could not be loaded from the project (${message(e)}); run: npm install --save-dev fast-check` });
    return EXIT_CANNOT_RUN;
  }

  let spec: unknown;
  try {
    const mod = (await tsImport(pathToFileURL(specPath).href, pathToFileURL(path.join(args.root, "package.json")).href)) as {
      default?: unknown;
    };
    spec = mod.default;
    // A CommonJS-compiled spec puts module.exports.default under default.
    if (spec !== null && typeof spec === "object" && (spec as { __qedseal?: unknown }).__qedseal === undefined) {
      const inner = (spec as { default?: unknown }).default;
      if (inner !== undefined) spec = inner;
    }
  } catch (e) {
    out({ summary: `spec ${args.spec} could not be loaded: ${message(e)}` });
    return EXIT_CANNOT_RUN;
  }

  if (
    spec === null ||
    typeof spec !== "object" ||
    (spec as { __qedseal?: unknown }).__qedseal !== "spec/v0" ||
    typeof (spec as { functions?: unknown }).functions !== "object"
  ) {
    out({ summary: `spec ${args.spec} does not export default defineSpec({...}) (no spec/v0 marker)` });
    return EXIT_FAILED;
  }
  const { functions, options } = spec as { functions: Record<string, unknown>; options?: { numRuns?: unknown } };
  const entry = entryFor(functions, args.fn);
  if (entry === undefined) {
    out({ summary: `spec ${args.spec} has no entry for ${args.fn}` });
    return EXIT_FAILED;
  }
  const missing = args.properties.filter((p) => !Object.prototype.hasOwnProperty.call(entry, p));
  if (missing.length > 0) {
    out({
      summary: `spec ${args.spec} is missing approved propert${missing.length === 1 ? "y" : "ies"} for ${args.fn}: ${missing.map((m) => JSON.stringify(m)).join(", ")}`,
    });
    return EXIT_FAILED;
  }
  if (args.properties.length === 0) {
    out({ summary: `no approved properties for ${args.fn}` });
    return EXIT_FAILED;
  }

  const optRuns = options?.numRuns;
  const numRuns = typeof optRuns === "number" && Number.isSafeInteger(optRuns) && optRuns > 0 ? optRuns : args.numRuns;

  let failed = 0;
  for (const name of args.properties) {
    const line: Record<string, unknown> = { property: name, ok: false, numRuns, seed: args.seed };
    try {
      const details = (await fc.check(entry[name], { seed: args.seed, numRuns })) as RunDetails;
      if (!details.failed && details.interrupted !== true) {
        line.ok = true;
      } else {
        if (details.counterexample !== null && details.counterexample !== undefined) {
          line.counterexample = fc.stringify(details.counterexample);
        }
        const err = details.errorInstance ?? details.error;
        if (err !== undefined && err !== null) line.error = message(err);
      }
    } catch (e) {
      // Not a property, or fast-check refused it outright.
      line.error = message(e);
    }
    out(line);
    if (line.ok !== true) failed++;
  }
  return failed === 0 ? 0 : EXIT_FAILED;
}

main().then(
  (code) => {
    process.exitCode = code;
  },
  (e: unknown) => {
    out({ summary: `props-runner crashed: ${message(e)}` });
    process.exitCode = EXIT_CANNOT_RUN;
  },
);
