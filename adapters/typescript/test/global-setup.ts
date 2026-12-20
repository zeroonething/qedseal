// Builds dist/ once, before any test file runs. Test files run in parallel
// workers; building from each file's beforeAll let one file's tsc rewrite
// dist/main.js while another file was starting it, so the adapter could load a
// half-written module and exit without answering.

import { spawnSync } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

export default function setup(): void {
  const pkgDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
  const built = spawnSync("npm", ["run", "build"], { cwd: pkgDir, encoding: "utf8" });
  if (built.status !== 0) throw new Error(`build failed:\n${built.stdout}\n${built.stderr}`);
}
