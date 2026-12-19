// Runs T0 and T1 against tiny TypeScript projects in temp dirs. Each project
// gets a symlink to the repo root's node_modules so tsc, eslint and vitest are
// the ones this workspace installed.

import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { afterAll, describe, expect, test } from "vitest";
import { runT0 } from "../src/t0.js";
import { runT1 } from "../src/t1.js";
import type { RunSettings, StepResult } from "../src/types.js";

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..", "..", "..");
const rootModules = path.join(repoRoot, "node_modules");

const settings: RunSettings = { seed: 42, numRuns: 50, mutationThreshold: 80, stepTimeoutMs: 90_000 };
const changedFiles = ["src/a.ts", "src/a.test.ts", "README.md", "src/gone.ts"];

const BASE_FILES: Record<string, string> = {
  "package.json": JSON.stringify({
    name: "fixture",
    private: true,
    type: "module",
    devDependencies: { typescript: "*", vitest: "*", eslint: "*" },
  }),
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
  "eslint.config.js": [
    'import js from "@eslint/js";',
    'import tseslint from "typescript-eslint";',
    "export default [js.configs.recommended, ...tseslint.configs.recommended];",
    "",
  ].join("\n"),
  "src/a.ts": "export function add(a: number, b: number): number {\n  return a + b;\n}\n",
  "src/a.test.ts": [
    'import { expect, test } from "vitest";',
    'import { add } from "./a.js";',
    'test("adds", () => {',
    "  expect(add(2, 3)).toBe(5);",
    "});",
    "",
  ].join("\n"),
};

const dirs: string[] = [];

function makeProject(overrides: Record<string, string> = {}, opts: { modules?: boolean } = {}): string {
  const dir = mkdtempSync(path.join(tmpdir(), "qedseal-t0t1-"));
  dirs.push(dir);
  for (const [rel, text] of Object.entries({ ...BASE_FILES, ...overrides })) {
    const file = path.join(dir, rel);
    mkdirSync(path.dirname(file), { recursive: true });
    writeFileSync(file, text);
  }
  if (opts.modules !== false) symlinkSync(rootModules, path.join(dir, "node_modules"), "dir");
  return dir;
}

function step(results: StepResult[], name: string): StepResult {
  const s = results.find((r) => r.step === name);
  if (!s) throw new Error(`no ${name} step in ${JSON.stringify(results)}`);
  return s;
}

afterAll(() => {
  for (const d of dirs) rmSync(d, { recursive: true, force: true });
});

describe("T0", () => {
  test("clean project: tsc and eslint accepted, with re-runnable commands", async () => {
    const root = makeProject();
    const results = await runT0({ root, adapterConfig: {}, settings, changedFiles, functions: [] });
    expect(results.map((r) => r.tier)).toEqual(["T0", "T0"]);

    const tsc = step(results, "tsc");
    expect(tsc.verdict, tsc.summary).toBe("accepted");
    expect(tsc.command?.cwd).toBe(".");
    expect(tsc.command?.timeoutMs).toBe(settings.stepTimeoutMs);
    expect(tsc.command?.argv).toEqual(["node", "node_modules/typescript/bin/tsc", "--noEmit", "-p", "tsconfig.json"]);
    expect(typeof tsc.durationMs).toBe("number");

    const eslint = step(results, "eslint");
    expect(eslint.verdict, eslint.summary).toBe("accepted");
    // Only changed files that exist and are lintable.
    expect(eslint.command?.argv).toEqual(["npx", "eslint", "src/a.ts", "src/a.test.ts"]);
  });

  test("a type error is refused", async () => {
    const root = makeProject({ "src/a.ts": 'export function add(a: number, b: number): number {\n  return "x";\n}\n' });
    const results = await runT0({ root, adapterConfig: {}, settings, changedFiles, functions: [] });
    const tsc = step(results, "tsc");
    expect(tsc.verdict).toBe("refused");
    expect(tsc.summary).toMatch(/TS2322/);
  });

  test("a lint error is refused", async () => {
    const root = makeProject({
      "src/a.ts": "export function add(a: number, b: number): number {\n  const unused: any = 1;\n  return a + b;\n}\n",
    });
    const results = await runT0({ root, adapterConfig: {}, settings, changedFiles, functions: [] });
    expect(step(results, "eslint").verdict).toBe("refused");
  });

  test("no lint command or no lintable files: eslint skipped", async () => {
    const root = makeProject();
    const noLint = await runT0({ root, adapterConfig: { lintCommand: [] }, settings, changedFiles, functions: [] });
    expect(step(noLint, "eslint").verdict).toBe("skipped");
    const noFiles = await runT0({ root, adapterConfig: {}, settings, changedFiles: ["README.md", "src/x.d.ts"], functions: [] });
    expect(step(noFiles, "eslint").verdict).toBe("skipped");
  });

  test("typescript not installed: tsc could-not-tell, naming the fix", async () => {
    const root = makeProject({}, { modules: false });
    const results = await runT0({ root, adapterConfig: { lintCommand: [] }, settings, changedFiles, functions: [] });
    const tsc = step(results, "tsc");
    expect(tsc.verdict).toBe("could-not-tell");
    expect(tsc.summary).toMatch(/npm install --save-dev typescript/);
  });
});

describe("T1", () => {
  test("passing tests accepted", async () => {
    const root = makeProject();
    const results = await runT1({ root, adapterConfig: {}, settings, changedFiles, functions: [] });
    expect(results).toHaveLength(1);
    const tests = step(results, "tests");
    expect(tests.tier).toBe("T1");
    expect(tests.verdict, tests.summary).toBe("accepted");
    expect(tests.command).toEqual({ argv: ["npx", "vitest", "run"], cwd: ".", timeoutMs: settings.stepTimeoutMs });
  });

  test("a failing test is refused", async () => {
    const root = makeProject({
      "src/a.test.ts": 'import { expect, test } from "vitest";\nimport { add } from "./a.js";\ntest("adds", () => {\n  expect(add(2, 3)).toBe(6);\n});\n',
    });
    const results = await runT1({ root, adapterConfig: {}, settings, changedFiles, functions: [] });
    const tests = step(results, "tests");
    expect(tests.verdict).toBe("refused");
    expect(tests.summary.length).toBeGreaterThan(0);
  });

  test("a test that outlives stepTimeoutMs is could-not-tell, and is killed promptly", async () => {
    const root = makeProject({
      "src/a.test.ts": [
        'import { test } from "vitest";',
        'test("sleeps", async () => {',
        "  await new Promise((r) => setTimeout(r, 120_000));",
        "}, 300_000);",
        "",
      ].join("\n"),
    });
    const short = { ...settings, stepTimeoutMs: 4_000 };
    const started = Date.now();
    const results = await runT1({ root, adapterConfig: {}, settings: short, changedFiles, functions: [] });
    const tests = step(results, "tests");
    expect(tests.verdict).toBe("could-not-tell");
    expect(tests.summary).toMatch(/timed out/);
    expect(Date.now() - started).toBeLessThan(20_000);
  });

  test("a missing test tool binary is could-not-tell", async () => {
    const root = makeProject();
    const results = await runT1({
      root,
      adapterConfig: { testCommand: ["qedseal-no-such-test-runner-xyz", "run"] },
      settings,
      changedFiles,
      functions: [],
    });
    expect(step(results, "tests").verdict).toBe("could-not-tell");
  });

  test("the child environment carries no secrets", async () => {
    const root = makeProject();
    process.env.QEDSEAL_TEST_SECRET = "hunter2";
    try {
      const results = await runT1({
        root,
        adapterConfig: { testCommand: ["node", "-e", "process.exit(process.env.QEDSEAL_TEST_SECRET ? 1 : 0)"] },
        settings,
        changedFiles,
        functions: [],
      });
      expect(step(results, "tests").verdict).toBe("accepted");
    } finally {
      delete process.env.QEDSEAL_TEST_SECRET;
    }
  });
});
