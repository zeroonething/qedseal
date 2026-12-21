#!/usr/bin/env node
// Runs a spec's approved fast-check properties for one function, in its own
// process so a hang or crash cannot take the adapter down. T2 runs it
// directly, and Stryker runs it as its `command` test runner on every mutant.
//
//   node props-runner.js --root <dir> --spec <file> --function <name>
//        --seed <n> --num-runs <n> [--property <name>]...
//
// With `--differential <model.js> --source <file>` it runs T5's differential
// test instead: the spec's `t5[<function>]` arbitrary generates argument
// tuples, and the shipped function and the Dafny model translated to
// JavaScript must agree on each (see differential.ts).
//
// stdout: one JSON line per property run:
//   {"property", "ok", "numRuns", "seed", "counterexample"?, "error"?}
// then a final {"summary": ...} line when the run stopped early.
// Exit codes: 0 every property passed; 1 a property failed or threw, or the
// spec is not usable for this function (refused); 2 the spec or fast-check
// could not be loaded at all (could-not-tell).

import { existsSync, readFileSync } from "node:fs";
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
  /** The translated Dafny model (a .js file), for a differential run. */
  model?: string;
  /** The source file holding the shipped function, for a differential run. */
  source?: string;
}

class UsageError extends Error {}

function parseArgs(argv: string[]): Args {
  let root: string | undefined;
  let spec: string | undefined;
  let fn: string | undefined;
  let seed: number | undefined;
  let numRuns: number | undefined;
  const properties: string[] = [];
  let model: string | undefined;
  let source: string | undefined;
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
      case "--differential":
        model = value;
        break;
      case "--source":
        source = value;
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
  if ((model === undefined) !== (source === undefined)) {
    throw new UsageError("--differential and --source go together");
  }
  return { root: path.resolve(root), spec, fn, seed, numRuns, properties, model, source };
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
  property(arb: unknown, predicate: (value: unknown) => boolean): unknown;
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
  const { functions, options } = spec as {
    functions: Record<string, unknown>;
    options?: { numRuns?: unknown; t5?: Record<string, unknown> };
  };
  if (args.model !== undefined && args.source !== undefined) {
    return differential(args, fc, options, args.model, args.source);
  }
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

// ---------------------------------------------------------------------------
// Differential test against a Dafny model translated to JavaScript.
// ---------------------------------------------------------------------------

/** A value the model's types cannot express (reals, strings, records). */
class Unsupported extends Error {}

interface DafnyModel {
  fn: (...args: unknown[]) => unknown;
  toDafny: (v: unknown) => unknown;
  fromDafny: (v: unknown) => unknown;
}

interface BigNumberLike {
  isInteger(): boolean;
  toFixed(): string;
}

/** Load `dafny translate js` output. It has no exports and requires bignumber.js, which this adapter ships. */
function loadModel(file: string, name: string): DafnyModel {
  const src = readFileSync(file, "utf8");
  const req = createRequire(import.meta.url);
  const BigNumber = req("bignumber.js") as {
    (v: string | number): unknown;
    new (v: string | number): unknown;
    isBigNumber(v: unknown): v is BigNumberLike;
  };
  const make = new Function("require", `${src}\nreturn { _module: typeof _module === "undefined" ? undefined : _module, _dafny };`) as (
    r: NodeJS.Require,
  ) => { _module?: { __default?: Record<string, unknown> }; _dafny: { Seq: { of(...xs: unknown[]): unknown } } };
  const loaded = make(((id: string) => (id === "bignumber.js" ? BigNumber : req(id))) as NodeJS.Require);
  const fn = loaded._module?.__default?.[name];
  if (typeof fn !== "function") {
    throw new Error(`the model has no top-level function or method \`${name}\` (declare it outside any module)`);
  }
  const seq = loaded._dafny.Seq;
  const toDafny = (v: unknown): unknown => {
    if (typeof v === "boolean") return v;
    if (typeof v === "number") {
      if (!Number.isSafeInteger(v)) throw new Unsupported(`${String(v)} is not a safe integer`);
      return new BigNumber(v);
    }
    if (typeof v === "bigint") return new BigNumber(v.toString());
    if (Array.isArray(v)) return seq.of(...v.map(toDafny));
    throw new Unsupported(`a ${typeof v} argument has no supported Dafny type (int, nat, bool, seq)`);
  };
  const fromDafny = (v: unknown): unknown => {
    if (BigNumber.isBigNumber(v)) {
      if (!v.isInteger()) throw new Unsupported(`the model returned ${v.toFixed()}, which is not an integer`);
      const n = Number(v.toFixed());
      return Number.isSafeInteger(n) ? n : BigInt(v.toFixed());
    }
    if (Array.isArray(v)) return Array.from(v, fromDafny);
    if (typeof v === "boolean") return v;
    throw new Unsupported(`the model returned a value of an unsupported type`);
  };
  return { fn: fn as (...args: unknown[]) => unknown, toDafny, fromDafny };
}

/** The shipped value in the same shape as `fromDafny`'s, so the two compare with ===. */
function normalize(v: unknown): unknown {
  if (typeof v === "bigint") return Number.isSafeInteger(Number(v)) ? Number(v) : v;
  if (Array.isArray(v)) return v.map(normalize);
  return v;
}

function same(a: unknown, b: unknown): boolean {
  if (Array.isArray(a) && Array.isArray(b)) return a.length === b.length && a.every((x, i) => same(x, b[i]));
  return a === b;
}

async function differential(
  args: Args,
  fc: FastCheck,
  options: { numRuns?: unknown; t5?: Record<string, unknown> } | undefined,
  modelFile: string,
  sourceFile: string,
): Promise<number> {
  const key = args.fn.includes(".") ? args.fn.slice(args.fn.lastIndexOf(".") + 1) : args.fn;
  const arb = options?.t5?.[key];
  if (arb === undefined || arb === null) {
    out({ summary: `spec ${args.spec} has no t5 entry for ${key}: add \`t5: { ${key}: fc.tuple(...) }\` to defineSpec's options` });
    return EXIT_FAILED;
  }
  if (args.fn.includes(".")) {
    out({ summary: `differential testing of a method (${args.fn}) is not supported yet; T5 covers top-level functions` });
    return EXIT_CANNOT_RUN;
  }
  let model: DafnyModel;
  try {
    model = loadModel(path.resolve(args.root, modelFile), key);
  } catch (e) {
    out({ summary: `the translated model could not be loaded: ${message(e)}` });
    return EXIT_FAILED;
  }
  let shipped: (...a: unknown[]) => unknown;
  try {
    const mod = (await tsImport(
      pathToFileURL(path.resolve(args.root, sourceFile)).href,
      pathToFileURL(path.join(args.root, "package.json")).href,
    )) as Record<string, unknown>;
    const f = mod[args.fn];
    if (typeof f !== "function") throw new Error(`${sourceFile} does not export a function ${args.fn}`);
    shipped = f as (...a: unknown[]) => unknown;
  } catch (e) {
    out({ summary: `the shipped function could not be loaded: ${message(e)}` });
    return EXIT_CANNOT_RUN;
  }
  const optRuns = options?.numRuns;
  const numRuns = typeof optRuns === "number" && Number.isSafeInteger(optRuns) && optRuns > 0 ? optRuns : args.numRuns;
  let unsupported: string | undefined;
  let mismatch: string | undefined;
  const prop = fc.property(arb, (value: unknown) => {
    const tuple = Array.isArray(value) ? value : [value];
    let expected: unknown;
    try {
      expected = model.fromDafny(model.fn(...tuple.map(model.toDafny)));
    } catch (e) {
      if (e instanceof Unsupported) {
        unsupported = e.message;
        return true; // Stop judging; reported as could-not-tell below.
      }
      throw e;
    }
    let actual: unknown;
    try {
      actual = normalize(shipped(...tuple));
    } catch (e) {
      mismatch = `the shipped function threw (${message(e)}) where the model returns ${fc.stringify(expected)}`;
      return false;
    }
    if (!same(actual, expected)) {
      mismatch = `the shipped function returned ${fc.stringify(actual)} where the model returns ${fc.stringify(expected)}`;
      return false;
    }
    return true;
  });
  const line: Record<string, unknown> = { differential: true, ok: false, numRuns, seed: args.seed };
  try {
    const details = (await fc.check(prop, { seed: args.seed, numRuns })) as RunDetails;
    if (unsupported !== undefined) {
      out({ summary: `the differential test cannot compare these values: ${unsupported}` });
      return EXIT_CANNOT_RUN;
    }
    if (!details.failed && details.interrupted !== true) {
      line.ok = true;
    } else {
      if (details.counterexample !== null && details.counterexample !== undefined) {
        const ce = details.counterexample as unknown[];
        line.counterexample = fc.stringify(ce.length === 1 ? ce[0] : ce);
      }
      const err = details.errorInstance ?? details.error;
      line.error = mismatch ?? (err === undefined || err === null ? "the property failed" : message(err));
    }
  } catch (e) {
    line.error = message(e);
  }
  out(line);
  return line.ok === true ? 0 : EXIT_FAILED;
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
