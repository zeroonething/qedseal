// Runs T2 (approved fast-check properties, then Stryker mutation testing on
// the changed function's lines) against tiny TypeScript projects in temp dirs.
// Each project gets a symlink to the repo root's node_modules, which holds
// fast-check, tsx, @stryker-mutator/core and @qedseal/typescript (workspace).

import { spawn, spawnSync } from "node:child_process";
import { existsSync, mkdirSync, mkdtempSync, readdirSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, describe, expect, test } from "vitest";
import { runT2 } from "../src/t2.js";
import type { FunctionRef, RunSettings, SpecRef, StepResult } from "../src/types.js";

const pkgDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const repoRoot = path.resolve(pkgDir, "..", "..");
const rootModules = path.join(repoRoot, "node_modules");
const mainJs = path.join(pkgDir, "dist", "main.js");

const settings: RunSettings = { seed: 42, numRuns: 50, mutationThreshold: 80, stepTimeoutMs: 120_000 };

const SOURCE = [
  "export function add(a: number, b: number): number {", // 1
  "  return a + b;", // 2
  "}", // 3
  "", // 4
  "export class Cart {", // 5
  "  constructor(private readonly prices: number[]) {}", // 6
  "  total(): number {", // 7
  "    let sum = 0;", // 8
  "    for (const p of this.prices) sum += p;", // 9
  "    return sum;", // 10
  "  }", // 11
  "}", // 12
  "",
].join("\n");

const ADD: FunctionRef = { file: "src/x.ts", name: "add", startLine: 1, endLine: 3, sourceHash: "h-add" };
const TOTAL: FunctionRef = { file: "src/x.ts", name: "Cart.total", startLine: 7, endLine: 11, sourceHash: "h-total" };

function spec(properties: string[]): SpecRef {
  return { file: "src/x.qed.ts", hash: "h-spec", label: "S2", properties };
}

const SPEC_HEADER = [
  'import fc from "fast-check";',
  'import { defineSpec } from "@qedseal/typescript";',
  'import { add, Cart } from "./x.js";',
  "",
].join("\n");

function specFile(body: string, options?: string): string {
  return `${SPEC_HEADER}export default defineSpec({\n${body}\n}${options ? `, ${options}` : ""});\n`;
}

const STRONG = specFile(
  [
    "  add: {",
    '    "adds exactly": fc.property(fc.integer(), fc.integer(), (a, b) => add(a, b) === a + b),',
    '    "zero is neutral": fc.property(fc.integer(), (a) => add(a, 0) === a),',
    "  },",
    "  total: {",
    '    "sums the prices": fc.property(fc.array(fc.integer({ min: -1000, max: 1000 })), (xs) =>',
    "      new Cart(xs).total() === xs.reduce((s, x) => s + x, 0)),",
    "  },",
  ].join("\n"),
);

const WEAK = specFile(
  ["  add: {", '    "returns a number": fc.property(fc.integer(), fc.integer(), (a, b) => typeof add(a, b) === "number"),', "  },"].join(
    "\n",
  ),
);

const FAILING = specFile(
  [
    "  add: {",
    '    "adds exactly": fc.property(fc.integer(), fc.integer(), (a, b) => add(a, b) === a + b),',
    '    "always small": fc.property(fc.integer(), fc.integer(), (a, b) => add(a, b) < 100),',
    "  },",
  ].join("\n"),
);

const DRAFT = specFile(
  [
    "  add: {",
    '    "todo": fc.property(fc.constant(null), () => {',
    '      throw new Error("spec for add is not written yet");',
    "    }),",
    "  },",
  ].join("\n"),
);

const FOREVER = specFile(
  ["  add: {", '    "never ends": fc.property(fc.integer(), () => {', "      for (;;) {}", "    }),", "  },"].join("\n"),
);

const WITH_OPTIONS = specFile(
  ["  add: {", '    "adds exactly": fc.property(fc.integer(), fc.integer(), (a, b) => add(a, b) === a + b),', "  },"].join("\n"),
  "{ numRuns: 7 }",
);

const BASE_FILES: Record<string, string> = {
  "package.json": JSON.stringify({ name: "fixture", private: true, type: "module" }),
  "tsconfig.json": JSON.stringify({
    compilerOptions: {
      target: "ES2023",
      module: "NodeNext",
      moduleResolution: "NodeNext",
      strict: true,
      noEmit: true,
      skipLibCheck: true,
      types: [],
    },
    include: ["src"],
  }),
  "src/x.ts": SOURCE,
};

const dirs: string[] = [];

function makeProject(specText: string | undefined): string {
  const dir = mkdtempSync(path.join(tmpdir(), "qedseal-t2-"));
  dirs.push(dir);
  const files: Record<string, string> = { ...BASE_FILES };
  if (specText !== undefined) files["src/x.qed.ts"] = specText;
  for (const [rel, text] of Object.entries(files)) {
    const file = path.join(dir, rel);
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, text);
  }
  symlinkSync(rootModules, path.join(dir, "node_modules"), "dir");
  return dir;
}

function step(results: StepResult[], name: string): StepResult {
  const s = results.find((r) => r.step === name);
  if (!s) throw new Error(`no ${name} step in ${JSON.stringify(results)}`);
  return s;
}

/** The project tree must hold only what the fixture wrote: no Stryker leftovers. */
function expectClean(dir: string): void {
  expect(readdirSync(dir).sort()).toEqual(["node_modules", "package.json", "src", "tsconfig.json"]);
  expect(readdirSync(path.join(dir, "src")).sort()).toEqual(["x.qed.ts", "x.ts"]);
}

beforeAll(() => {
  const built = spawnSync("npm", ["run", "build"], { cwd: pkgDir, encoding: "utf8" });
  if (built.status !== 0) throw new Error(`build failed:\n${built.stdout}\n${built.stderr}`);
});

afterAll(() => {
  for (const d of dirs) rmSync(d, { recursive: true, force: true });
});

describe("T2 properties", () => {
  test("a failing property is refused with its counterexample; mutation is skipped", async () => {
    const dir = makeProject(FAILING);
    const results = await runT2({ root: dir, adapterConfig: {}, settings, function: ADD, spec: spec(["adds exactly", "always small"]) });
    expect(results.map((r) => r.tier)).toEqual(["T2", "T2"]);
    const props = step(results, "properties");
    expect(props.verdict).toBe("refused");
    expect(props.summary).toMatch(/always small/);
    expect(props.summary).toMatch(/counterexample/i);
    expect(props.details).toMatchObject({ seed: 42, numRuns: 50, propertiesRun: 2, propertiesFailed: 1 });
    expect(props.command?.cwd).toBe(".");
    expect(props.command?.argv).toEqual([
      "node",
      "node_modules/@qedseal/typescript/dist/props-runner.js",
      "--root",
      ".",
      "--spec",
      "src/x.qed.ts",
      "--function",
      "add",
      "--seed",
      "42",
      "--num-runs",
      "50",
      "--property",
      "adds exactly",
      "--property",
      "always small",
    ]);
    const mutation = step(results, "mutation");
    expect(mutation.verdict).toBe("skipped");
    expect(mutation.summary).toMatch(/properties must pass first/);
  });

  test("only the approved properties run", async () => {
    const dir = makeProject(FAILING);
    const results = await runT2({
      root: dir,
      adapterConfig: {},
      settings: { ...settings, mutationThreshold: 0 },
      function: ADD,
      spec: spec(["adds exactly"]),
    });
    const props = step(results, "properties");
    expect(props.verdict).toBe("accepted");
    expect(props.details).toMatchObject({ propertiesRun: 1, propertiesFailed: 0 });
  });

  test("the draft placeholder is refused", async () => {
    const dir = makeProject(DRAFT);
    const results = await runT2({ root: dir, adapterConfig: {}, settings, function: ADD, spec: spec(["todo"]) });
    const props = step(results, "properties");
    expect(props.verdict).toBe("refused");
    expect(props.summary).toMatch(/todo/);
    expect(props.summary).toMatch(/not written yet/);
    expect(step(results, "mutation").verdict).toBe("skipped");
  });

  test("a property that never ends is could-not-tell, not refused", async () => {
    const dir = makeProject(FOREVER);
    const results = await runT2({
      root: dir,
      adapterConfig: {},
      settings: { ...settings, stepTimeoutMs: 3_000 },
      function: ADD,
      spec: spec(["never ends"]),
    });
    const props = step(results, "properties");
    expect(props.verdict).toBe("could-not-tell");
    expect(props.summary).toMatch(/timed out/);
    expect(step(results, "mutation").verdict).toBe("skipped");
  });

  test("a spec with no entry for the function is refused, naming the problem", async () => {
    const dir = makeProject(WEAK);
    const results = await runT2({
      root: dir,
      adapterConfig: {},
      settings,
      function: { ...ADD, name: "subtract" },
      spec: spec(["returns a number"]),
    });
    const props = step(results, "properties");
    expect(props.verdict).toBe("refused");
    expect(props.summary).toMatch(/no entry for subtract/);
  });

  test("an approved property missing from the spec is refused, naming it", async () => {
    const dir = makeProject(WEAK);
    const results = await runT2({ root: dir, adapterConfig: {}, settings, function: ADD, spec: spec(["returns a number", "gone"]) });
    const props = step(results, "properties");
    expect(props.verdict).toBe("refused");
    expect(props.summary).toMatch(/"gone"/);
  });

  test("a missing spec file is could-not-tell", async () => {
    const dir = makeProject(undefined);
    const results = await runT2({ root: dir, adapterConfig: {}, settings, function: ADD, spec: spec(["p"]) });
    const props = step(results, "properties");
    expect(props.verdict).toBe("could-not-tell");
    expect(props.summary).toMatch(/src\/x\.qed\.ts/);
  });
});

describe("T2 mutation", () => {
  test("a strong spec: properties and mutation accepted, nothing left behind", async () => {
    const dir = makeProject(STRONG);
    const started = Date.now();
    const results = await runT2({ root: dir, adapterConfig: {}, settings, function: ADD, spec: spec(["adds exactly", "zero is neutral"]) });
    console.error(`strong-spec T2 took ${Date.now() - started} ms`);
    const props = step(results, "properties");
    expect(props.verdict).toBe("accepted");
    expect(props.details).toMatchObject({ seed: 42, numRuns: 50, propertiesRun: 2, propertiesFailed: 0 });
    const mutation = step(results, "mutation");
    expect(mutation.verdict, mutation.summary).toBe("accepted");
    expect(mutation.details?.mutationScore).toBe(100);
    expect(mutation.details?.threshold).toBe(80);
    expect(Number(mutation.details?.total)).toBeGreaterThan(0);
    expect(mutation.details?.survived).toBe(0);
    expect(mutation.command?.cwd).toBe(".");
    expect(mutation.command?.argv.join(" ")).toMatch(/stryker/);
    expectClean(dir);
  });

  test("a class method's spec entry is keyed by the method name", async () => {
    const dir = makeProject(STRONG);
    const results = await runT2({ root: dir, adapterConfig: {}, settings, function: TOTAL, spec: spec(["sums the prices"]) });
    expect(step(results, "properties").verdict).toBe("accepted");
    const mutation = step(results, "mutation");
    expect(mutation.verdict, mutation.summary).toBe("accepted");
    expectClean(dir);
  });

  test("a weak spec: the surviving mutant puts the score below threshold and T2 is refused", async () => {
    const dir = makeProject(WEAK);
    const results = await runT2({ root: dir, adapterConfig: {}, settings, function: ADD, spec: spec(["returns a number"]) });
    expect(step(results, "properties").verdict).toBe("accepted");
    const mutation = step(results, "mutation");
    expect(mutation.verdict).toBe("refused");
    expect(Number(mutation.details?.mutationScore)).toBeLessThan(80);
    expect(Number(mutation.details?.survived)).toBeGreaterThan(0);
    expect(mutation.summary).toMatch(/below the threshold of 80/);
    expect(mutation.summary).toMatch(/2:\d+ ArithmeticOperator/);
    expectClean(dir);
  });

  test("spec options.numRuns overrides settings.numRuns", async () => {
    const dir = makeProject(WITH_OPTIONS);
    const results = await runT2({
      root: dir,
      adapterConfig: {},
      settings: { ...settings, mutationThreshold: 0 },
      function: ADD,
      spec: spec(["adds exactly"]),
    });
    expect(step(results, "properties").details).toMatchObject({ numRuns: 7 });
  });

  test("the same T2 twice gives identical verdicts and details", async () => {
    const dir = makeProject(WEAK);
    const params = { root: dir, adapterConfig: {}, settings, function: ADD, spec: spec(["returns a number"]) };
    const strip = (rs: StepResult[]) => rs.map(({ durationMs: _d, ...rest }) => rest);
    const first = strip(await runT2(params));
    const second = strip(await runT2(params));
    expect(second).toEqual(first);
    expect(first.map((r) => r.verdict)).toEqual(["accepted", "refused"]);
  });

  test("an unreachable mutation threshold refuses even a strong spec", async () => {
    const dir = makeProject(STRONG);
    const results = await runT2({
      root: dir,
      adapterConfig: {},
      settings: { ...settings, mutationThreshold: 101 },
      function: ADD,
      spec: spec(["adds exactly"]),
    });
    expect(step(results, "mutation").verdict).toBe("refused");
  });
});

describe("T2 over the protocol", () => {
  test("a t2 request through dist/main.js", async () => {
    expect(existsSync(mainJs)).toBe(true);
    const dir = makeProject(FAILING);
    const proc = spawn(process.execPath, [mainJs], { cwd: dir, stdio: "pipe" });
    let out = "";
    proc.stdout.setEncoding("utf8");
    proc.stdout.on("data", (c: string) => (out += c));
    const exited = new Promise<number | null>((resolve) => proc.on("exit", (code) => resolve(code)));
    proc.stdin.write(
      JSON.stringify({
        id: 9,
        method: "t2",
        params: { root: dir, adapterConfig: {}, settings, function: ADD, spec: spec(["always small"]) },
      }) + "\n",
    );
    proc.stdin.end();
    expect(await exited).toBe(0);
    const lines = out.trim().split("\n");
    expect(lines.length).toBe(1);
    const response = JSON.parse(lines[0]!) as { id: number; result: StepResult[] };
    expect(response.id).toBe(9);
    expect(response.result.map((r) => [r.step, r.verdict])).toEqual([
      ["properties", "refused"],
      ["mutation", "skipped"],
    ]);
  });
});
