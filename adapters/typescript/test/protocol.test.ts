// Spawns the built adapter (dist/main.js) and talks the protocol to it over
// stdin/stdout, the way the Rust core does.

import { spawn, spawnSync, type ChildProcessWithoutNullStreams } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import { afterAll, beforeAll, describe, expect, test } from "vitest";

const pkgDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const mainJs = path.join(pkgDir, "dist", "main.js");
// The typescript the adapter itself resolves, so the test follows dependency bumps.
const typescriptVersion = (createRequire(import.meta.url)("typescript/package.json") as { version: string }).version;

class Client {
  readonly proc: ChildProcessWithoutNullStreams;
  readonly lines: string[] = [];
  stderr = "";
  private buf = "";
  private waiters: Array<() => void> = [];
  readonly exited: Promise<number | null>;

  constructor(cwd: string) {
    this.proc = spawn(process.execPath, [mainJs], { cwd, stdio: "pipe" });
    this.proc.stdout.setEncoding("utf8");
    this.proc.stdout.on("data", (chunk: string) => {
      this.buf += chunk;
      let nl: number;
      while ((nl = this.buf.indexOf("\n")) >= 0) {
        this.lines.push(this.buf.slice(0, nl));
        this.buf = this.buf.slice(nl + 1);
      }
      for (const w of this.waiters.splice(0)) w();
    });
    this.proc.stderr.on("data", (c: Buffer) => (this.stderr += c.toString()));
    this.exited = new Promise((resolve) => this.proc.on("exit", (code) => resolve(code)));
  }

  /** Send a raw line and wait for the next response line. */
  async sendRaw(line: string): Promise<Record<string, unknown>> {
    const want = this.lines.length + 1;
    this.proc.stdin.write(line + "\n");
    while (this.lines.length < want) {
      await new Promise<void>((resolve, reject) => {
        const t = setTimeout(() => reject(new Error(`no response; stderr: ${this.stderr}`)), 30_000);
        this.waiters.push(() => {
          clearTimeout(t);
          resolve();
        });
      });
    }
    return JSON.parse(this.lines[want - 1]!) as Record<string, unknown>;
  }

  send(id: unknown, method: string, params: unknown): Promise<Record<string, unknown>> {
    return this.sendRaw(JSON.stringify({ id, method, params }));
  }
}

let projectDir: string;

beforeAll(() => {
  const built = spawnSync("npm", ["run", "build"], { cwd: pkgDir, encoding: "utf8" });
  if (built.status !== 0) throw new Error(`build failed:\n${built.stdout}\n${built.stderr}`);
  projectDir = mkdtempSync(path.join(tmpdir(), "qedseal-proto-"));
  writeFileSync(path.join(projectDir, "tsconfig.json"), "{}\n");
  writeFileSync(
    path.join(projectDir, "package.json"),
    JSON.stringify({ devDependencies: { typescript: "*", vitest: "*", eslint: "*" } }),
  );
});

afterAll(() => {
  rmSync(projectDir, { recursive: true, force: true });
});

describe("protocol server", () => {
  test("detect, toolVersions, errors and shutdown", async () => {
    const c = new Client(projectDir);

    const det = await c.send(1, "detect", { root: projectDir });
    expect(det.id).toBe(1);
    expect(det.error).toBeUndefined();
    const result = det.result as { supported: boolean; reasons: string[]; suggested: Record<string, unknown> };
    expect(result.supported).toBe(true);
    expect(result.reasons.join(" ")).toMatch(/tsconfig\.json/);
    expect(result.suggested).toEqual({
      tsconfig: "tsconfig.json",
      testCommand: ["npx", "vitest", "run"],
      lintCommand: ["npx", "eslint"],
    });

    const tv = await c.send("two", "toolVersions", { root: projectDir, adapterConfig: {} });
    expect(tv.id).toBe("two");
    const tools = tv.result as Array<{ name: string; version: string }>;
    expect(Array.isArray(tools)).toBe(true);
    for (const t of tools) {
      expect(typeof t.name).toBe("string");
      expect(typeof t.version).toBe("string");
    }
    const names = tools.map((t) => t.name);
    expect(names).toContain("node");
    expect(names).toContain("@qedseal/typescript");
    expect(names).toContain("typescript");
    expect(names).toContain("vitest");
    expect(tools.find((t) => t.name === "typescript")!.version).toBe(typescriptVersion);

    const unknown = await c.send(3, "frobnicate", {});
    expect(unknown).toMatchObject({ id: 3, error: { kind: "usage" } });
    expect(unknown.result).toBeUndefined();

    const bad = await c.sendRaw("{not json");
    expect(bad).toMatchObject({ id: null, error: { kind: "usage" } });

    const t2 = await c.send(4, "t2", {
      root: projectDir,
      adapterConfig: {},
      settings: { seed: 1, numRuns: 10, mutationThreshold: 80, stepTimeoutMs: 1000 },
      function: { file: "src/a.ts", name: "f", startLine: 1, endLine: 2, sourceHash: "x" },
      spec: { file: "src/a.qed.ts", hash: "y", label: "S2", properties: ["p"] },
    });
    expect(t2).toMatchObject({
      id: 4,
      result: [{ tier: "T2", step: "properties", verdict: "could-not-tell" }],
    });

    const missing = await c.send(5, "t0", { adapterConfig: {} });
    expect(missing).toMatchObject({ id: 5, error: { kind: "usage" } });

    const bye = await c.send(6, "shutdown", {});
    expect(bye).toEqual({ id: 6, result: {} });
    expect(await c.exited).toBe(0);

    // Every stdout line is a JSON response; nothing else leaked.
    expect(c.lines.length).toBe(7);
    for (const line of c.lines) {
      const obj = JSON.parse(line) as Record<string, unknown>;
      expect("id" in obj).toBe(true);
      expect("result" in obj || "error" in obj).toBe(true);
    }
  });

  test("stdin EOF exits 0", async () => {
    const c = new Client(projectDir);
    const det = await c.send(1, "detect", { root: path.join(projectDir, "nope") });
    expect((det.result as { supported: boolean }).supported).toBe(false);
    c.proc.stdin.end();
    expect(await c.exited).toBe(0);
    expect(c.lines.length).toBe(1);
  });
});
