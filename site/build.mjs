// Build the hosted viewer into site/dist: bundle src/main.ts, copy the page and
// its stylesheet, and fail if the whole site is over 300 KB gzipped.

import { build } from "esbuild";
import { copyFile, mkdir, readdir, readFile, rm, stat } from "node:fs/promises";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { gzipSync } from "node:zlib";

const root = fileURLToPath(new URL(".", import.meta.url));
const dist = join(root, "dist");
const LIMIT = 300 * 1024;

await rm(dist, { recursive: true, force: true });
await mkdir(dist, { recursive: true });
await build({
  entryPoints: [join(root, "src/main.ts")],
  outfile: join(dist, "app.js"),
  bundle: true,
  minify: true,
  format: "esm",
  target: ["es2022"],
  platform: "browser",
  legalComments: "none",
  logLevel: "warning",
});
await copyFile(join(root, "index.html"), join(dist, "index.html"));
await copyFile(join(root, "src/style.css"), join(dist, "style.css"));

let raw = 0;
let gz = 0;
for (const name of (await readdir(dist)).sort()) {
  const data = await readFile(join(dist, name));
  const g = gzipSync(data, { level: 9 }).length;
  raw += (await stat(join(dist, name))).size;
  gz += g;
  console.log(`${name.padEnd(12)} ${String(data.length).padStart(8)} B  ${String(g).padStart(7)} B gzipped`);
}
console.log(`site/dist total ${raw} B, ${gz} B gzipped (${(gz / 1024).toFixed(1)} KB of the ${LIMIT / 1024} KB limit)`);
if (gz > LIMIT) {
  console.error(`site/dist is ${gz} B gzipped, over the ${LIMIT} B limit`);
  process.exit(1);
}
